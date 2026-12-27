use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Workspace {
    pub root: PathBuf,
}

#[derive(Deserialize)]
struct Assets {
    version: String,
    download: String,
    architectures: BTreeMap<String, Architecture>,
}

#[derive(Deserialize)]
struct Architecture {
    target: String,
    machine: u16,
    runtime: String,
    deps: String,
}

pub struct Settings {
    pub target: String,
    pub arch: String,
    pub version: String,
    pub machine: u16,
    pub runtime: String,
    pub deps: String,
    pub download: String,
    pub base: PathBuf,
    pub dist: PathBuf,
}

#[derive(Deserialize)]
struct Prepared {
    target: String,
    version: String,
    runtime: String,
    deps: String,
}

impl Workspace {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn cargo(&self) -> Command {
        let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo.exe".into()));
        command.current_dir(&self.root);
        command
    }

    pub fn settings(&self, target: Option<String>) -> Result<Settings> {
        let target = match target {
            Some(target) => target,
            None => {
                let info = self.rustc(&["-vV"])?;
                info.lines()
                    .find_map(|line| line.strip_prefix("host: "))
                    .context("rustc did not report its host target")?
                    .to_string()
            }
        };
        let manifest: Assets = read_json(&self.root.join("scripts/librime-assets.json"))?;
        let (arch, architecture) = manifest
            .architectures
            .into_iter()
            .find(|(_, entry)| entry.target == target)
            .with_context(|| format!("Unsupported Windows MSVC target '{target}'"))?;
        let base = self
            .root
            .join("third_party/librime")
            .join(&manifest.version)
            .join(&arch);
        Ok(Settings {
            target,
            arch,
            version: manifest.version,
            machine: architecture.machine,
            runtime: architecture.runtime,
            deps: architecture.deps,
            download: manifest.download,
            dist: base.join("dist"),
            base,
        })
    }

    pub fn prepare(&self, settings: &Settings) -> Result<()> {
        crate::librime::prepare(self, settings, None)
    }

    pub fn rustc(&self, args: &[&str]) -> Result<String> {
        let output = Command::new("rustc.exe")
            .current_dir(&self.root)
            .args(args)
            .output()
            .context("Cannot execute rustc.exe")?;
        ensure!(
            output.status.success(),
            "rustc.exe failed: {}",
            output.status
        );
        String::from_utf8(output.stdout).context("rustc output is not UTF-8")
    }

    pub fn output(&self, target: &str, profile: &str) -> PathBuf {
        self.root.join("target").join(target).join(profile)
    }
}

impl Settings {
    pub fn prepared(&self) -> Result<bool> {
        for name in ["include/rime_api.h", "lib/rime.lib", "lib/rime.dll"] {
            if !self.dist.join(name).is_file() {
                return Ok(false);
            }
        }
        let stamp = self.base.join("prepared.json");
        if !stamp.is_file() {
            return Ok(false);
        }
        let stamp: Prepared = read_json(&stamp)?;
        if stamp.target != self.target
            || stamp.version != self.version
            || stamp.runtime != self.runtime
            || stamp.deps != self.deps
        {
            return Ok(false);
        }
        assert_machine(&self.dist.join("lib/rime.dll"), self.machine)?;
        Ok(true)
    }

    pub fn configure(&self, command: &mut Command) -> Result<()> {
        command
            .env("LIBRIME_INCLUDE_DIR", self.dist.join("include"))
            .env("LIBRIME_LIB_DIR", self.dist.join("lib"));
        let mut paths = vec![self.dist.join("lib"), self.dist.join("bin")];
        paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        command.env("PATH", env::join_paths(paths)?);
        Ok(())
    }
}

pub fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let source = fs::read_to_string(path).with_context(|| format!("Read {}", path.display()))?;
    // Windows PowerShell 5.1 writes UTF-8 with a BOM.
    serde_json::from_str(source.trim_start_matches('\u{feff}'))
        .with_context(|| format!("Parse {}", path.display()))
}

pub fn run(command: &mut Command) -> Result<()> {
    eprintln!(
        "> {:?} {:?}",
        command.get_program(),
        command.get_args().collect::<Vec<_>>()
    );
    let status = command.status().context("Cannot start command")?;
    if !status.success() {
        return Err(CommandFailure(status).into());
    }
    Ok(())
}

pub fn capture(command: &mut Command) -> Result<String> {
    let output = command
        .stderr(std::process::Stdio::inherit())
        .output()
        .context("Cannot start command")?;
    if !output.status.success() {
        return Err(CommandFailure(output.status).into());
    }
    String::from_utf8(output.stdout).context("Command output is not UTF-8")
}

#[derive(Debug)]
pub struct CommandFailure(pub std::process::ExitStatus);

impl std::fmt::Display for CommandFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Command failed: {}", self.0)
    }
}

impl std::error::Error for CommandFailure {}

pub fn assert_machine(path: &Path, expected: u16) -> Result<()> {
    let mut file = fs::File::open(path).with_context(|| format!("Open PE {}", path.display()))?;
    let mut dos = [0; 64];
    file.read_exact(&mut dos)?;
    ensure!(
        &dos[..2] == b"MZ",
        "Invalid DOS signature: {}",
        path.display()
    );
    let offset = u32::from_le_bytes(dos[60..64].try_into().unwrap());
    file.seek(SeekFrom::Start(offset.into()))?;
    let mut pe = [0; 6];
    file.read_exact(&mut pe)?;
    ensure!(
        &pe[..4] == b"PE\0\0",
        "Invalid PE signature: {}",
        path.display()
    );
    let actual = u16::from_le_bytes(pe[4..6].try_into().unwrap());
    ensure!(
        actual == expected,
        "Wrong PE architecture: {}; got {actual:#06x}, expected {expected:#06x}",
        path.display()
    );
    Ok(())
}

pub fn copy_file(source: &Path, destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(source, destination)
        .with_context(|| format!("Copy {} to {}", source.display(), destination.display()))?;
    Ok(())
}

pub fn copy_tree(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source).with_context(|| format!("Read {}", source.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &destination.join(entry.file_name()))?;
        } else if kind.is_file() {
            copy_file(&entry.path(), &destination.join(entry.file_name()))?;
        } else {
            bail!("Unsupported file type: {}", entry.path().display());
        }
    }
    Ok(())
}

pub fn copy_config(root: &Path, output: &Path, name: &str) -> Result<()> {
    let destination = output.join(name);
    let mut source = fs::File::open(root.join(format!("{name}.example")))?;
    // create_new prevents replacing an existing configuration, even in a race.
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&destination)
    {
        Ok(mut file) => {
            std::io::copy(&mut source, &mut file)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => {
            return Err(error).with_context(|| format!("Create {}", destination.display()));
        }
    }
    Ok(())
}

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(parent: &Path) -> Result<Self> {
        fs::create_dir_all(parent)?;
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path = parent.join(format!("xtask-stage-{}-{nonce}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Only remove the unique staging directory created by this invocation.
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!(
                "Cannot remove staging directory {}: {error}",
                self.0.display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> Scratch {
        Scratch::new(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/xtask-tests"))
            .unwrap()
    }

    #[test]
    fn preserve_user_configuration_and_copy_directory_contents() {
        let temp = scratch();
        let root = temp.0.join("source");
        let out = temp.0.join("output");
        fs::create_dir_all(root.join("shared/sub")).unwrap();
        fs::create_dir_all(&out).unwrap();
        fs::write(root.join("ui.toml.example"), "default").unwrap();
        fs::write(root.join("shared/sub/data"), "data").unwrap();
        copy_config(&root, &out, "ui.toml").unwrap();
        fs::write(out.join("ui.toml"), "user setting").unwrap();
        copy_config(&root, &out, "ui.toml").unwrap();
        assert_eq!(
            fs::read_to_string(out.join("ui.toml")).unwrap(),
            "user setting"
        );
        for _ in 0..2 {
            copy_tree(&root.join("shared"), &out.join("shared")).unwrap();
        }
        assert!(out.join("shared/sub/data").is_file());
        assert!(!out.join("shared/shared").exists());
    }

    #[test]
    fn reject_wrong_or_malformed_pe() {
        let temp = scratch();
        let path = temp.0.join("example.dll");
        let mut data = vec![0u8; 70];
        data[..2].copy_from_slice(b"MZ");
        data[60..64].copy_from_slice(&64u32.to_le_bytes());
        data[64..68].copy_from_slice(b"PE\0\0");
        data[68..70].copy_from_slice(&0x014cu16.to_le_bytes());
        fs::write(&path, &data).unwrap();
        assert_machine(&path, 0x014c).unwrap();
        assert!(assert_machine(&path, 0x8664).is_err());
        data[64] = 0;
        fs::write(&path, data).unwrap();
        assert!(assert_machine(&path, 0x014c).is_err());
        fs::write(&path, [0u8]).unwrap();
        assert!(assert_machine(&path, 0x014c).is_err());
    }

    #[test]
    fn prepared_stamp_checks_target_and_hashes_and_accepts_powershell_bom() {
        let temp = scratch();
        let settings = Settings {
            target: "i686-pc-windows-msvc".into(),
            arch: "x86".into(),
            version: "1.19.0".into(),
            machine: 0x014c,
            runtime: "runtime-hash".into(),
            deps: "deps-hash".into(),
            download: "https://example.invalid".into(),
            base: temp.0.clone(),
            dist: temp.0.join("dist"),
        };
        fs::create_dir_all(settings.dist.join("include")).unwrap();
        fs::create_dir_all(settings.dist.join("lib")).unwrap();
        fs::write(settings.dist.join("include/rime_api.h"), "").unwrap();
        fs::write(settings.dist.join("lib/rime.lib"), "").unwrap();
        let mut pe = vec![0u8; 70];
        pe[..2].copy_from_slice(b"MZ");
        pe[60..64].copy_from_slice(&64u32.to_le_bytes());
        pe[64..68].copy_from_slice(b"PE\0\0");
        pe[68..70].copy_from_slice(&0x014cu16.to_le_bytes());
        fs::write(settings.dist.join("lib/rime.dll"), pe).unwrap();
        assert!(!settings.prepared().unwrap());
        let mut stamp = serde_json::json!({
            "target": settings.target,
            "version": settings.version,
            "runtime": settings.runtime,
            "deps": settings.deps,
        });
        let write_stamp = |stamp: &serde_json::Value| {
            fs::write(
                settings.base.join("prepared.json"),
                format!("\u{feff}{stamp}"),
            )
            .unwrap();
        };
        write_stamp(&stamp);
        assert!(settings.prepared().unwrap());
        stamp["target"] = "x86_64-pc-windows-msvc".into();
        write_stamp(&stamp);
        assert!(!settings.prepared().unwrap());
        stamp["target"] = settings.target.clone().into();
        stamp["runtime"] = "old-hash".into();
        write_stamp(&stamp);
        assert!(!settings.prepared().unwrap());
    }
}
