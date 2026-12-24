//! Compile Windows icon resources and the opt-in x86/x64 caret probes.
//!
//! The icon must be part of the published `rime.toy.exe` so Explorer, shortcuts and
//! the main window class can display it without reading a file next to the EXE.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    compile_caret_probes();
    let resource = compile_resource();
    println!("cargo:rustc-link-arg-bin=rime-toy={}", resource.display());
}

fn compile_caret_probes() {
    for file in [
        "scripts/build-caret-probes.ps1",
        "resource/caret-probe-x86.asm",
        "resource/caret-probe-x64.asm",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    if env::var_os("CARGO_FEATURE_LIBRIME").is_none()
        || !matches!(
            env::var("CARGO_CFG_TARGET_ARCH").as_deref(),
            Ok("x86" | "x86_64")
        )
    {
        return; // UI-only and ARM64 builds do not need MASM or probe binaries.
    }
    println!("cargo:rerun-if-env-changed=VCToolsInstallDir");
    let host = env::var("HOST").unwrap();
    let host_arch = match host.split('-').next().unwrap() {
        "x86_64" => "x64",
        "i686" | "i586" => "x86",
        "aarch64" => "arm64",
        other => panic!("unsupported caret build host: {other}"),
    };
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg("scripts/build-caret-probes.ps1")
        .arg("-Output")
        .arg(env::var_os("OUT_DIR").unwrap())
        .args(["-HostArch", host_arch])
        .status()
        .expect("failed to run the caret probe assembler script");
    assert!(status.success(), "caret probe generation failed: {status}");
}

fn compile_resource() -> PathBuf {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        panic!("Windows icon resources require a Windows target");
    }
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let resource_dir = manifest_dir.join("resource");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let output = out_dir.join("rime.toy.res");

    for file in [
        resource_dir.join("rime.toy.rc"),
        resource_dir.join("resource.h"),
        resource_dir.join("rime.toy.ico"),
        manifest_dir.join("build.rs"),
    ] {
        println!("cargo:rerun-if-changed={}", file.display());
    }

    let rc = find_resource_compiler().expect(
        "Windows resource compiler not found; install the Windows SDK (rc.exe) or LLVM (llvm-rc.exe)",
    );
    let status = Command::new(&rc)
        .current_dir(&resource_dir)
        .arg("/nologo")
        .arg("/fo")
        .arg(&output)
        .arg("rime.toy.rc")
        .status()
        .unwrap_or_else(|error| panic!("failed to run {}: {error}", rc.display()));
    if !status.success() {
        panic!("resource compiler {} failed with {status}", rc.display());
    }
    if !output.is_file() {
        panic!("resource compiler did not create {}", output.display());
    }
    output
}

fn find_resource_compiler() -> Option<PathBuf> {
    if let Some(path) = env::var_os("RC").map(PathBuf::from) {
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(path) = find_on_path(&["rc.exe", "llvm-rc.exe"]) {
        return Some(path);
    }
    find_windows_sdk_rc()
}

fn find_on_path(names: &[&str]) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for directory in env::split_paths(&path) {
        for name in names {
            let candidate = directory.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_windows_sdk_rc() -> Option<PathBuf> {
    // rc.exe runs on the build host; .res output is architecture independent.
    let host = env::var("HOST").ok()?;
    let host_arch = match host.split('-').next() {
        Some("x86_64") => "x64",
        Some("aarch64") => "arm64",
        Some("i686" | "i586") => "x86",
        _ => return None,
    };
    let mut roots = Vec::new();
    if let Some(root) = env::var_os("WindowsSdkDir") {
        roots.push(PathBuf::from(root));
    }
    if let Some(root) = env::var_os("ProgramFiles(x86)") {
        roots.push(PathBuf::from(root).join("Windows Kits").join("10"));
    }
    if let Some(root) = env::var_os("ProgramFiles") {
        roots.push(PathBuf::from(root).join("Windows Kits").join("10"));
    }
    for root in roots {
        let bin = root.join("bin");
        let Ok(entries) = std::fs::read_dir(&bin) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        versions.sort();
        for version in versions.into_iter().rev() {
            let candidate = version.join(host_arch).join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
