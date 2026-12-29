use crate::{
    support::{Workspace, capture, run},
    tasks::{build_wasm, cargo},
};
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, path::PathBuf, process::Command};

pub fn generate(workspace: &Workspace) -> Result<()> {
    run(workspace
        .cargo()
        .args(["run", "--locked", "--manifest-path"])
        .arg(workspace.root.join("tools/ui-protocol-codegen/Cargo.toml"))
        .arg("--target-dir")
        .arg(workspace.root.join("target/ui-protocol-codegen")))
}

pub fn test(workspace: &Workspace, targets: Vec<String>, reuse: bool) -> Result<()> {
    let mut fixtures = BTreeMap::new();
    let mut host_fixtures = BTreeMap::new();
    // Build the guest modules once, then copy them alongside each native UI.
    build_wasm(workspace, true, reuse, None)?;
    for target in &targets {
        workspace.settings(Some(target.clone()))?;
        let output = workspace.output(target, "release");
        build_wasm(workspace, true, true, Some(&output))?;
        let mut ui = cargo(workspace, "build", target);
        ui.args([
            "--release",
            "--no-default-features",
            "--features",
            "lua-ui",
            "--bin",
            "rime-toy-ui",
            "--package",
            "rime-toy-ui",
        ]);
        run(&mut ui)?;
        let mut fixture = cargo(workspace, "test", target);
        fixture.args([
            "--no-default-features",
            "--features",
            "lua-ui",
            "--lib",
            "--package",
            "rime-toy",
            "--package",
            "rime-toy-transport",
            "--no-run",
            "--message-format=json",
        ]);
        let messages = capture(&mut fixture)?;
        let mut executables = BTreeMap::new();
        for line in messages.lines() {
            let message: serde_json::Value = serde_json::from_str(line)?;
            if message["reason"] == "compiler-artifact"
                && matches!(
                    message["target"]["name"].as_str(),
                    Some("rime_toy" | "rime_toy_transport")
                )
                && let Some(executable) = message["executable"].as_str()
            {
                executables.insert(
                    message["target"]["name"].as_str().unwrap().to_owned(),
                    PathBuf::from(executable),
                );
            }
        }
        ensure!(
            executables.len() == 2,
            "Expected host and transport library test executables: {target}"
        );
        fixtures.insert(
            target.clone(),
            executables.remove("rime_toy_transport").unwrap(),
        );
        host_fixtures.insert(target.clone(), executables.remove("rime_toy").unwrap());
    }
    for target in &targets {
        let fixture = fixtures.get(target).context("Missing protocol fixture")?;
        run(Command::new(fixture)
            .current_dir(&workspace.root)
            .env_remove("RIME_TEST_PEER_EXE")
            .env_remove("RIME_TEST_UI_EXE")
            .args(["--nocapture", "--test-threads=1"]))?;
        run(Command::new(&host_fixtures[target])
            .current_dir(&workspace.root)
            .env_remove("RIME_TEST_PEER_EXE")
            .env(
                "RIME_TEST_UI_EXE",
                workspace.output(target, "release").join("rime-toy-ui.exe"),
            )
            .args([
                "--exact",
                "host::ui_process::tests::standalone_ui_snapshot_reload_switch_and_shutdown",
                "--ignored",
                "--nocapture",
            ]))?;
        for peer in &targets {
            if peer == target {
                continue;
            }
            run(Command::new(fixture)
                .current_dir(&workspace.root)
                .env("RIME_TEST_PEER_EXE", &fixtures[peer])
                .env_remove("RIME_TEST_UI_EXE")
                .args([
                    "--exact",
                    "named_pipe::tests::named_pipe_roundtrip_across_processes",
                    "--nocapture",
                ]))?;
        }
    }
    Ok(())
}
