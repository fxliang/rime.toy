fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    rime_toy_build_support::embed_application(&root, "rime-toy-settings");
    let controls = root.join("apps/settings/resource/controls.manifest");
    println!("cargo:rerun-if-changed={}", controls.display());
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", controls.display());
}
