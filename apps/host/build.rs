use std::{env, path::PathBuf};
fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    rime_toy_build_support::embed_application(&root, "rime-toy");
    compile_caret_probes();
}

fn compile_caret_probes() {
    for file in [
        "../../crates/build-support/src/caret.rs",
        "../../resource/caret-probe-x86.asm",
        "../../resource/caret-probe-x64.asm",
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
        &PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../.."),
        &PathBuf::from(env::var_os("OUT_DIR").unwrap()),
        host_arch,
    )
    .expect("caret probe generation failed");
}
