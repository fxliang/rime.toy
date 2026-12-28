//! Compile Windows icon resources, the opt-in x86/x64 caret probes and XAML host
//! bindings.
//!
//! The icon must be part of the published `rime.toy.exe` so Explorer, shortcuts and
//! the main window class can display it without reading a file next to the EXE.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    #[cfg(feature = "ui-runtime")]
    generate_xaml_bindings();
    compile_caret_probes();
    let resource = compile_resource();
    println!("cargo:rustc-link-arg-bin=rime-toy={}", resource.display());
    // The standalone UI and settings windows use the same application icon as
    // the host. Keep the resource embedded in every published executable so
    // Explorer, the taskbar and the window caption agree.
    println!(
        "cargo:rustc-link-arg-bin=rime-toy-ui={}",
        resource.display()
    );
    println!(
        "cargo:rustc-link-arg-bin=rime-toy-settings={}",
        resource.display()
    );
    let manifest =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("resource/ui.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    // Native XAML tests need the same compatibility declaration as the UI EXE.
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
}

#[cfg(feature = "ui-runtime")]
fn generate_xaml_bindings() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let metadata = manifest_dir.join("metadata/xaml_host_native.rdl");
    let winmd = out_dir.join("xaml-host-native.winmd");
    for file in [
        manifest_dir.join("build.rs"),
        metadata.clone(),
        manifest_dir.join("scripts/xaml-bindings.rs"),
    ] {
        println!("cargo:rerun-if-changed={}", file.display());
    }
    windows_rdl::reader()
        .input(&metadata)
        .reference_default()
        .output(&winmd)
        .write()
        .expect("failed to compile XAML host native metadata");
    let filter_source = std::fs::read_to_string(manifest_dir.join("scripts/xaml-bindings.rs"))
        .expect("failed to read XAML binding filters");
    let filters = filter_source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect::<Vec<_>>();
    windows_bindgen::builder()
        .output(out_dir.join("xaml_bindings.rs"))
        .input(&winmd)
        .input_default()
        .filters(filters)
        .write();
}

fn compile_caret_probes() {
    for file in [
        "crates/build-support/src/caret.rs",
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
    rime_toy_build_support::build_caret_probes(
        &PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()),
        &PathBuf::from(env::var_os("OUT_DIR").unwrap()),
        host_arch,
    )
    .expect("caret probe generation failed");
}

fn compile_resource() -> PathBuf {
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-env-changed=WindowsSdkDir");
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
    if let Some(path) = find_on_path(&["rc.exe"]) {
        return Some(path);
    }
    find_windows_sdk_rc().or_else(|| find_on_path(&["llvm-rc.exe"]))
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
