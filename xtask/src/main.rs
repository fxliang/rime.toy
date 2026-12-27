mod archive;
mod cli;
mod librime;
mod licenses;
mod protocol;
mod support;
mod tasks;

use anyhow::{Result, bail};
use cli::Task;
use std::{env, path::PathBuf, process::ExitCode};
use support::Workspace;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error:#}");
            let code = error
                .downcast_ref::<support::CommandFailure>()
                .and_then(|failure| failure.0.code())
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(1);
            ExitCode::from(code)
        }
    }
}

fn run() -> Result<()> {
    let task = cli::parse(env::args_os().skip(1))?;
    if matches!(task, Task::Help) {
        println!("{}", cli::HELP);
        return Ok(());
    }
    if !cfg!(windows) {
        bail!("Application tasks require Windows with Rust MSVC and the Windows SDK.");
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask is inside the workspace")
        .to_path_buf();
    let workspace = Workspace::new(root);
    match task {
        Task::Build(options) => tasks::build(&workspace, options),
        Task::Test { target, args } => tasks::test(&workspace, target, args),
        Task::Package { target, version } => tasks::package(&workspace, target, &version),
        Task::Prepare { target, proxy } => {
            let settings = workspace.settings(target)?;
            librime::prepare(&workspace, &settings, proxy.as_deref())
        }
        Task::Check { target } => tasks::check(&workspace, target),
        Task::CheckLicenses => licenses::check(&workspace.root),
        Task::BuildWasm {
            release,
            reuse,
            output,
        } => tasks::build_wasm(&workspace, release, reuse, output.as_deref()),
        Task::TestWasm { target, reuse } => tasks::test_wasm(&workspace, target, reuse),
        Task::GenerateProtocol => protocol::generate(&workspace),
        Task::TestProtocol { targets, reuse } => protocol::test(&workspace, targets, reuse),
        Task::Caret { output, host_arch } => {
            let arch = match std::env::consts::ARCH {
                "x86_64" => "x64",
                "x86" => "x86",
                "aarch64" => "arm64",
                _ => bail!("Unsupported assembler host"),
            };
            rime_toy_build_support::build_caret_probes(
                &workspace.root,
                &workspace.root.join(output),
                host_arch.as_deref().unwrap_or(arch),
            )
        }
        Task::Help => unreachable!(),
    }
}
