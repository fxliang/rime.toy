use crate::support::{Scratch, Settings, Workspace, assert_machine, copy_tree, run};
use anyhow::{Result, ensure};
use rime_toy_build_support::hash_file;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn prepare(workspace: &Workspace, settings: &Settings, proxy: Option<&str>) -> Result<()> {
    let ci = env::var("GITHUB_ACTIONS").is_ok_and(|value| value.eq_ignore_ascii_case("true"))
        || env::var("CI")
            .is_ok_and(|value| !value.is_empty() && !value.eq_ignore_ascii_case("false"));
    let environment_proxy = env::var("RIME_TOY_GITHUB_PROXY").ok();
    let base = download_url(&settings.download, proxy, environment_proxy.as_deref(), ci)?;
    if settings.prepared()? {
        return Ok(());
    }
    let seven_zip = seven_zip()?;
    let cache = workspace
        .root
        .join(".cache")
        .join(format!("librime-{}", settings.version))
        .join(&settings.arch);
    fs::create_dir_all(&cache)?;
    let scratch = Scratch::new(&cache)?;
    for (kind, prefix, expected) in [
        ("deps", "rime-deps", &settings.deps),
        ("runtime", "rime", &settings.runtime),
    ] {
        let name = format!(
            "{prefix}-{}-Windows-msvc-{}.7z",
            settings.version, settings.arch
        );
        let archive = cache.join(&name);
        if !archive.is_file() {
            let partial = scratch.0.join(format!("{name}.partial"));
            download(&format!("{base}/{name}"), &partial)?;
            verify(&partial, expected)?;
            fs::rename(&partial, &archive)?;
        }
        verify(&archive, expected)?;
        let extract = scratch.0.join(kind);
        fs::create_dir(&extract)?;
        run(Command::new(&seven_zip)
            .args(["x", "-y", "-bso0", "-bsp0"])
            .arg(&archive)
            .arg(format!("-o{}", extract.display())))?;
        let source = if kind == "runtime" {
            extract.join("dist")
        } else {
            extract
        };
        for directory in ["bin", "include", "lib"] {
            if source.join(directory).is_dir() {
                copy_tree(&source.join(directory), &settings.dist.join(directory))?;
            }
        }
    }
    for name in ["include/rime_api.h", "lib/rime.lib", "lib/rime.dll"] {
        ensure!(
            settings.dist.join(name).is_file(),
            "librime release did not contain {name}"
        );
    }
    assert_machine(&settings.dist.join("lib/rime.dll"), settings.machine)?;
    fs::write(
        settings.base.join("prepared.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "version": settings.version, "target": settings.target,
            "runtime": settings.runtime, "deps": settings.deps,
        }))?,
    )?;
    ensure!(settings.prepared()?, "librime preparation incomplete");
    println!(
        "Prepared official librime {} for {}",
        settings.version, settings.target
    );
    Ok(())
}

fn download_url(
    official: &str,
    explicit: Option<&str>,
    environment: Option<&str>,
    ci: bool,
) -> Result<String> {
    if ci {
        ensure!(
            explicit.is_none(),
            "--proxy is only supported for local downloads"
        );
        return Ok(official.into());
    }
    let Some(proxy) = explicit.or(environment).filter(|value| !value.is_empty()) else {
        return Ok(official.into());
    };
    ensure!(
        (proxy.starts_with("https://") || proxy.starts_with("http://"))
            && !proxy.chars().any(char::is_whitespace),
        "Proxy must be an HTTP(S) URL prefix"
    );
    Ok(format!("{}/{}", proxy.trim_end_matches('/'), official))
}

fn verify(path: &Path, expected: &str) -> Result<()> {
    ensure!(
        hash_file(path)? == expected,
        "SHA256 mismatch: {}",
        path.display()
    );
    Ok(())
}

fn download(url: &str, destination: &Path) -> Result<()> {
    // Use Windows' HTTPS client; no PowerShell and no persisted proxy settings.
    let curl = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .map(|root| root.join("System32/curl.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("curl.exe"));
    run(Command::new(curl)
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--retry",
            "2",
            "--connect-timeout",
            "30",
            "--max-time",
            "120",
            "--noproxy",
            "localhost,127.0.0.1,::1",
            "--output",
        ])
        .arg(destination)
        .arg(url))
}

fn seven_zip() -> Result<PathBuf> {
    for directory in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        let candidate = directory.join("7z.exe");
        if !candidate.is_file() {
            continue;
        }
        let output = Command::new(&candidate).arg("i").output()?;
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let major = text.lines().find_map(|line| {
            line.strip_prefix("7-Zip ")?
                .split_whitespace()
                .next()?
                .split('.')
                .next()?
                .parse::<u32>()
                .ok()
        });
        if major.is_some_and(|major| major >= 24) {
            return Ok(candidate);
        }
    }
    Err(anyhow::anyhow!(
        "7-Zip 24 or newer is required; add a current 7z.exe to PATH"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_ignores_environment_proxy_and_rejects_explicit_proxy() {
        let official = "https://github.com/rime/librime/releases/download/1.19.0";
        assert_eq!(
            download_url(official, None, Some("invalid"), true).unwrap(),
            official
        );
        assert!(download_url(official, Some("https://proxy"), None, true).is_err());
        assert!(download_url(official, Some("invalid"), None, false).is_err());
        assert_eq!(
            download_url(official, None, Some("https://proxy/"), false).unwrap(),
            format!("https://proxy/{official}")
        );
    }

    #[test]
    #[cfg(windows)]
    fn downloader_fetches_bytes_and_hash_verification_rejects_corruption() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\npayload",
                )
                .unwrap();
        });
        let scratch =
            Scratch::new(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/xtask-tests"))
                .unwrap();
        let output = scratch.0.join("download");
        download(&format!("http://{address}/archive"), &output).unwrap();
        server.join().unwrap();
        verify(&output, &rime_toy_build_support::sha256(b"payload")).unwrap();
        assert!(verify(&output, "wrong").is_err());
    }

    #[test]
    #[ignore = "requires Windows, 7-Zip 24+ and cached official x86/x64 librime archives"]
    fn prepare_official_cached_archives_in_isolated_directory() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let scratch = Scratch::new(&root.join("target/xtask-tests")).unwrap();
        let isolated = Workspace::new(scratch.0.clone());
        fs::create_dir_all(isolated.root.join("scripts")).unwrap();
        fs::copy(
            root.join("scripts/librime-assets.json"),
            isolated.root.join("scripts/librime-assets.json"),
        )
        .unwrap();
        for target in ["i686-pc-windows-msvc", "x86_64-pc-windows-msvc"] {
            let settings = isolated.settings(Some(target.into())).unwrap();
            let relative = PathBuf::from(".cache")
                .join(format!("librime-{}", settings.version))
                .join(&settings.arch);
            let cache = isolated.root.join(&relative);
            fs::create_dir_all(&cache).unwrap();
            for prefix in ["rime", "rime-deps"] {
                let name = format!(
                    "{prefix}-{}-Windows-msvc-{}.7z",
                    settings.version, settings.arch
                );
                fs::hard_link(root.join(&relative).join(&name), cache.join(&name)).unwrap();
            }
            prepare(&isolated, &settings, None).unwrap();
            assert!(settings.prepared().unwrap());
        }
    }
}
