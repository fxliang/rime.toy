use crate::{
    cli::{BuildOptions, validate_version},
    support::{
        Scratch, Settings, Workspace, assert_machine, capture, copy_config, copy_file, copy_tree,
        run,
    },
};
use anyhow::{Context, Result, ensure};
use std::{ffi::OsString, fs, path::Path, process::Command};

pub(crate) fn cargo(workspace: &Workspace, action: &str, target: &str) -> Command {
    let mut command = workspace.cargo();
    command
        .args([action, "--locked", "--target", target, "--target-dir"])
        .arg(workspace.root.join("target"));
    command
}

pub fn build(workspace: &Workspace, options: BuildOptions) -> Result<()> {
    let settings = workspace.settings(options.target)?;
    workspace.prepare(&settings)?;
    let profile = if options.release { "release" } else { "debug" };
    let mut host = cargo(workspace, "build", &settings.target);
    host.args(["--package", "rime-toy", "--bin", "rime-toy"]);
    settings.configure(&mut host)?;
    if options.release {
        host.arg("--release");
    }
    run(&mut host)?;
    let mut ui = cargo(workspace, "build", &settings.target);
    ui.args([
        "--package",
        "rime-toy-ui",
        "--no-default-features",
        "--features",
        &options.ui_features,
        "--bin",
        "rime-toy-ui",
    ]);
    if options.release {
        ui.arg("--release");
    }
    run(&mut ui)?;
    let mut settings_ui = cargo(workspace, "build", &settings.target);
    let features = if options.ui_features.is_empty() {
        "settings-ui".to_string()
    } else {
        format!("settings-ui,{}", options.ui_features)
    };
    settings_ui.args([
        "--package",
        "rime-toy-settings",
        "--no-default-features",
        "--features",
        &features,
        "--bin",
        "rime-toy-settings",
    ]);
    if options.release {
        settings_ui.arg("--release");
    }
    run(&mut settings_ui)?;
    let output = workspace.output(&settings.target, profile);
    if options.skip_wasm {
        println!("WASM examples skipped; existing output plugins are preserved.");
    } else {
        build_wasm(
            workspace,
            options.release,
            options.use_existing_wasm,
            Some(&output),
        )?;
    }
    copy_lua(workspace, &output)?;
    copy_web(workspace, &output)?;
    for (source, destination) in [
        ("rime-toy.exe", "rime.toy.exe"),
        ("rime-toy-ui.exe", "rime.toy.ui.exe"),
        ("rime-toy-settings.exe", "rime.toy.settings.exe"),
    ] {
        assert_machine(&output.join(source), settings.machine)?;
        copy_file(&output.join(source), &output.join(destination))?;
    }
    copy_dlls(&settings, &output)?;
    copy_tree(&workspace.root.join("shared"), &output.join("shared"))?;
    for name in ["rime.toy.toml", "rime.toy.ui.toml"] {
        copy_config(&workspace.root, &output, name)?;
    }
    println!("Launch: {}", output.join("rime.toy.exe").display());
    println!(
        "UI config: {} (existing settings preserved)",
        output.join("rime.toy.ui.toml").display()
    );
    Ok(())
}

pub fn test(workspace: &Workspace, target: Option<String>, args: Vec<OsString>) -> Result<()> {
    let settings = workspace.settings(target)?;
    workspace.prepare(&settings)?;
    let mut command = cargo(workspace, "test", &settings.target);
    settings.configure(&mut command)?;
    let selected = args.iter().take_while(|arg| *arg != "--").any(|arg| {
        matches!(arg.to_str(), Some("-p" | "--package" | "--workspace"))
            || arg.to_string_lossy().starts_with("--package=")
    });
    if !selected {
        for package in [
            "rime-toy",
            "rime-toy-ui",
            "rime-toy-settings",
            "rime-toy-ui-core",
            "rime-toy-protocol",
            "rime-toy-transport",
            "rime-toy-platform",
            "rime-toy-ui-graphics",
            "rime-toy-ui-sdk",
        ] {
            command.args(["-p", package]);
        }
    }
    command.args(args);
    run(&mut command)
}

fn copy_wasm(workspace: &Workspace, profile: &str, output: &Path) -> Result<()> {
    // Check both before copying, so a missing second module cannot half-update the pair.
    for name in ["horizontal", "vertical"] {
        let source = workspace
            .output("wasm32-unknown-unknown", profile)
            .join(format!("rime_toy_wasm_{name}.wasm"));
        ensure!(
            source.is_file(),
            "Missing WASM example: {}. Reuse requires {profile} artifacts; build them or use --skip-wasm.",
            source.display()
        );
    }
    for name in ["horizontal", "vertical"] {
        let source = workspace
            .output("wasm32-unknown-unknown", profile)
            .join(format!("rime_toy_wasm_{name}.wasm"));
        let destination = output.join("backend").join(format!("example.{name}"));
        copy_file(&source, &destination.join("ui.wasm"))?;
        copy_file(
            &workspace
                .root
                .join("examples/wasm-backends")
                .join(name)
                .join("backend.toml"),
            &destination.join("backend.toml"),
        )?;
    }
    Ok(())
}

fn copy_web(workspace: &Workspace, output: &Path) -> Result<()> {
    for name in [
        "backend.toml",
        "index.html",
        "style.css",
        "main.js",
        "rime-toy.js",
    ] {
        copy_file(
            &workspace
                .root
                .join("examples/web-backends/example.web")
                .join(name),
            &output.join("backend/example.web").join(name),
        )?;
    }
    Ok(())
}

fn copy_lua(workspace: &Workspace, output: &Path) -> Result<()> {
    for package in ["example.lua", "abc.lua"] {
        for name in ["backend.toml", "backend.lua"] {
            copy_file(
                &workspace
                    .root
                    .join("examples/lua-backends")
                    .join(package)
                    .join(name),
                &output.join("backend").join(package).join(name),
            )?;
        }
    }
    Ok(())
}

fn copy_dlls(settings: &Settings, output: &Path) -> Result<()> {
    for directory in ["bin", "lib"] {
        let directory = settings.dist.join(directory);
        if !directory.is_dir() {
            continue;
        }
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("dll"))
            {
                assert_machine(&entry.path(), settings.machine)?;
                copy_file(&entry.path(), &output.join(entry.file_name()))?;
            }
        }
    }
    ensure!(
        output.join("rime.dll").is_file(),
        "Output is missing rime.dll"
    );
    Ok(())
}

pub fn package(workspace: &Workspace, target: String, version: &str) -> Result<()> {
    validate_version(version)?;
    let settings = workspace.settings(Some(target))?;
    ensure!(
        settings.prepared()?,
        "Prepare librime with cargo xtask prepare-librime --target {}",
        settings.target
    );
    crate::licenses::check(&workspace.root)?;
    let release = workspace.output(&settings.target, "release");
    let packages = workspace.root.join("target/packages");
    let name = format!("rime.toy-{version}-windows-{}", settings.arch);
    let archive = packages.join(format!("{name}.zip"));
    let scratch = Scratch::new(&packages)?;
    let stage = scratch.0.join(&name);
    fs::create_dir(&stage)?;
    for name in ["rime.toy.exe", "rime.toy.ui.exe", "rime.toy.settings.exe"] {
        assert_machine(&release.join(name), settings.machine)?;
        copy_file(&release.join(name), &stage.join(name))?;
    }
    copy_dlls(&settings, &stage)?;
    for name in ["rime.toy.toml", "rime.toy.ui.toml"] {
        let source = workspace.root.join(format!("{name}.example"));
        copy_file(&source, &stage.join(name))?;
        copy_file(&source, &stage.join(format!("{name}.example")))?;
    }
    for name in ["LICENSE.txt", "README.md", "THIRD-PARTY-NOTICES.md"] {
        copy_file(&workspace.root.join(name), &stage.join(name))?;
    }
    for name in ["shared", "docs", "licenses"] {
        copy_tree(&workspace.root.join(name), &stage.join(name))?;
    }
    copy_wasm(workspace, "release", &stage)?;
    copy_lua(workspace, &stage)?;
    copy_web(workspace, &stage)?;
    let sysroot = workspace.rustc(&["--print", "sysroot"])?;
    let copyright = Path::new(sysroot.trim()).join("share/doc/rust/COPYRIGHT-library.html");
    ensure!(
        copyright.is_file(),
        "Rust runtime notices are missing; install rust-docs."
    );
    let notices = stage.join("licenses/rust-runtime");
    copy_file(&copyright, &notices.join("COPYRIGHT-library.html"))?;
    fs::write(notices.join("toolchain.txt"), workspace.rustc(&["-vV"])?)?;

    crate::archive::package(&stage, &archive)?;
    println!("Package: {}", archive.display());
    Ok(())
}

pub fn build_wasm(
    workspace: &Workspace,
    release: bool,
    reuse: bool,
    output: Option<&Path>,
) -> Result<()> {
    let profile = if release { "release" } else { "debug" };
    if !reuse {
        let mut command = cargo(workspace, "build", "wasm32-unknown-unknown");
        command.args([
            "-p",
            "rime-toy-wasm-horizontal",
            "-p",
            "rime-toy-wasm-vertical",
        ]);
        if release {
            command.arg("--release");
        }
        run(&mut command).context(
            "WASM build failed; install wasm32-unknown-unknown or use --use-existing-wasm",
        )?;
    }
    if let Some(output) = output {
        copy_wasm(workspace, profile, &workspace.root.join(output))?;
    } else {
        for name in ["horizontal", "vertical"] {
            ensure!(
                workspace
                    .output("wasm32-unknown-unknown", profile)
                    .join(format!("rime_toy_wasm_{name}.wasm"))
                    .is_file(),
                "Missing {profile} WASM example: {name}"
            );
        }
    }
    Ok(())
}

pub fn test_wasm(workspace: &Workspace, target: Option<String>, reuse: bool) -> Result<()> {
    let settings = workspace.settings(target)?;
    let output = workspace.output(&settings.target, "release");
    build_wasm(workspace, true, reuse, Some(&output))?;
    let mut command = cargo(workspace, "test", &settings.target);
    command.env("RIME_TEST_WASM_DIR", output.join("backend"))
        .args(["-p", "rime-toy-ui-core", "--no-default-features", "--features", "lua-ui", "--lib", "--",
            "--exact", "shell::backend_host::tests::wasm_plugins_switch_render_click_reload_and_reject_faulty_modules",
            "--ignored", "--nocapture"]);
    run(&mut command)
}

pub fn check(workspace: &Workspace, target: Option<String>) -> Result<()> {
    run(workspace.cargo().args(["fmt", "--all", "--", "--check"]))?;
    let settings = workspace.settings(target)?;
    let graph = |package: &str, ui: bool| -> Result<String> {
        let mut command = workspace.cargo();
        command.args([
            "tree",
            "--locked",
            "--color",
            "never",
            "-p",
            package,
            "--target",
            &settings.target,
            "--edges",
            "normal,build",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ]);
        if ui {
            command.args(["--no-default-features", "--features", "lua-ui"]);
        }
        capture(&mut command)
    };
    let host = graph("rime-toy", false)?;
    for line in host.lines() {
        let name = line.split_whitespace().next().unwrap_or("");
        ensure!(
            !name.starts_with("wasmi")
                && !matches!(
                    name,
                    "rime-toy-ui-core"
                        | "cpui"
                        | "rime-toy-ui-sdk"
                        | "windows-bindgen"
                        | "windows-rdl"
                        | "mlua"
                        | "mlua-sys"
                        | "lua-src"
                        | "luajit-src"
                        | "webview2-com"
                        | "webview2-com-sys"
                        | "webview2-com-macros"
                ),
            "Host includes UI runtime dependency: {name}"
        );
    }
    let ui = graph("rime-toy-ui", true)?;
    let packages: std::collections::BTreeSet<_> = ui
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    ensure!(
        !packages.contains("librime-sys"),
        "UI includes the Rime engine"
    );
    ensure!(
        !packages.contains("cpui"),
        "Candidate UI includes the settings toolkit"
    );
    for required in ["wasmi", "rime-toy-ui-sdk", "mlua", "webview2-com"] {
        ensure!(packages.contains(required), "UI is missing {required}");
    }
    let settings_graph = graph("rime-toy-settings", true)?;
    let settings_packages: std::collections::BTreeSet<_> = settings_graph
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    for forbidden in ["librime-sys", "rime-toy", "rime-toy-ui"] {
        ensure!(
            !settings_packages.contains(forbidden),
            "Settings depends on {forbidden}"
        );
    }
    ensure!(
        settings_packages.contains("cpui"),
        "Settings toolkit is missing"
    );
    ensure!(
        settings_packages.contains("webview2-com"),
        "Settings Web preview runtime is missing"
    );
    crate::licenses::check(&workspace.root)?;
    run(workspace.cargo().args([
        "test",
        "--locked",
        "--package",
        "xtask",
        "--package",
        "rime-toy-build-support",
    ]))?;
    println!(
        "Build boundaries, licenses and tooling tests verified: {}",
        settings.target
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn lua_distribution_contains_both_source_packages() {
        let workspace = Workspace::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".."));
        let scratch = Scratch::new(&workspace.root.join("target/xtask-tests")).unwrap();
        copy_lua(&workspace, &scratch.0).unwrap();
        for package in ["example.lua", "abc.lua"] {
            for name in ["backend.toml", "backend.lua"] {
                assert_eq!(
                    fs::read(
                        workspace
                            .root
                            .join("examples/lua-backends")
                            .join(package)
                            .join(name)
                    )
                    .unwrap(),
                    fs::read(scratch.0.join("backend").join(package).join(name)).unwrap()
                );
            }
        }
    }

    #[test]
    fn missing_wasm_profile_does_not_modify_existing_plugins() {
        let scratch =
            Scratch::new(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/xtask-tests"))
                .unwrap();
        let workspace = Workspace::new(scratch.0.clone());
        let release = workspace.output("wasm32-unknown-unknown", "release");
        fs::create_dir_all(&release).unwrap();
        fs::write(release.join("rime_toy_wasm_horizontal.wasm"), "new").unwrap();
        let output = workspace.output("i686-pc-windows-msvc", "release");
        let previous = output.join("backend/example.horizontal/ui.wasm");
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::write(&previous, "previous").unwrap();
        // Release cannot be used implicitly for debug, and an incomplete pair
        // cannot replace the existing first plugin before reporting failure.
        assert!(copy_wasm(&workspace, "debug", &output).is_err());
        assert!(copy_wasm(&workspace, "release", &output).is_err());
        assert_eq!(fs::read_to_string(previous).unwrap(), "previous");
    }
}
