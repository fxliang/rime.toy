fn main() {
    println!("cargo:rerun-if-env-changed=IPC_LAB_GENERATE");
    println!("cargo:rerun-if-changed=schema");
    // Checked-in generated code makes Windows experiments independent of generators.
    if std::env::var_os("IPC_LAB_GENERATE").is_none() {
        return;
    }
    let output = std::path::Path::new("src/generated");
    std::fs::create_dir_all(output).unwrap();
    for version in ["v1", "v2"] {
        capnpc::CompilerCommand::new()
            .src_prefix("schema")
            .file(format!("schema/wire_{version}.capnp"))
            .output_path(output)
            .run()
            .unwrap();
    }
    let mut config = prost_build::Config::new();
    config.protoc_executable(protoc_bin_vendored::protoc_bin_path().unwrap());
    config.out_dir(output);
    config
        .compile_protos(&["schema/v1.proto", "schema/v2.proto"], &["schema"])
        .unwrap();
    let shared_output = output.join("shared");
    std::fs::create_dir_all(&shared_output).unwrap();
    let mut config = prost_build::Config::new();
    config.protoc_executable(protoc_bin_vendored::protoc_bin_path().unwrap());
    config.out_dir(shared_output).bytes(["."]);
    config
        .compile_protos(&["schema/v2.proto"], &["schema"])
        .unwrap();
    let fork_output = output.join("fork");
    std::fs::create_dir_all(&fork_output).unwrap();
    let mut config = prost_build::Config::new();
    config.protoc_executable(protoc_bin_vendored::protoc_bin_path().unwrap());
    config.out_dir(&fork_output);
    config
        .compile_protos(
            &["schema/fork-reference/input.proto"],
            &["schema/fork-reference"],
        )
        .unwrap();
    let mut config = prost_build::Config::new();
    config.protoc_executable(protoc_bin_vendored::protoc_bin_path().unwrap());
    config.out_dir(&fork_output).bytes(["."]);
    config
        .compile_protos(&["schema/fork-policy.proto"], &["schema"])
        .unwrap();
}
