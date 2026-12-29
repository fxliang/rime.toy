#[cfg(feature = "ui-runtime")]
use std::env;
use std::path::PathBuf;
fn main() {
    #[cfg(feature = "ui-runtime")]
    generate_xaml_bindings();
    rime_toy_build_support::embed_manifest(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
    );
}

#[cfg(feature = "ui-runtime")]
fn generate_xaml_bindings() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let metadata = manifest_dir.join("../../resource/xaml/xaml_host_native.rdl");
    let winmd = out_dir.join("xaml-host-native.winmd");
    for file in [
        manifest_dir.join("build.rs"),
        metadata.clone(),
        manifest_dir.join("../../resource/xaml/bindings-filter.txt"),
    ] {
        println!("cargo:rerun-if-changed={}", file.display());
    }
    windows_rdl::reader()
        .input(&metadata)
        .reference_default()
        .output(&winmd)
        .write()
        .expect("failed to compile XAML host native metadata");
    let filter_source =
        std::fs::read_to_string(manifest_dir.join("../../resource/xaml/bindings-filter.txt"))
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
