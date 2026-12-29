fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut config = prost_build::Config::new();
    config.protoc_executable(protoc_bin_vendored::protoc_bin_path().unwrap());
    config.out_dir(root.join("crates/transport/src/generated"));
    config
        .compile_protos(&[root.join("proto/ui.proto")], &[root.join("proto")])
        .unwrap();
}
