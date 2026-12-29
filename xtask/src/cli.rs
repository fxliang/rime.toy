use anyhow::{Result, bail};
use std::{ffi::OsString, path::PathBuf};

pub const HELP: &str = "\
Usage:
  cargo xtask build [--release] [--target TRIPLE]
                    [--use-existing-wasm | --skip-wasm] [--ui-features FEATURES]
  cargo xtask test [--target TRIPLE] [CARGO TEST OPTIONS] [-- TEST OPTIONS]
  cargo xtask package --target TRIPLE [--version VERSION]
  cargo xtask prepare-librime [--target TRIPLE] [--proxy URL]
  cargo xtask check [--target TRIPLE]
  cargo xtask check-licenses
  cargo xtask build-wasm [--release] [--use-existing-wasm] [--output PATH]
  cargo xtask test-wasm [--target TRIPLE] [--use-existing-wasm]
  cargo xtask generate-ui-protocol
  cargo xtask test-ui-protocol [--targets TRIPLE,TRIPLE] [--use-existing-wasm]
  cargo xtask build-caret-probes --output PATH [--host-arch x64|x86|arm64]

Build includes host, UI and settings; enables lua-ui by default.
Outputs: target/<target>/{debug,release}/.
Test selects all native application/library packages by default; use -p to select one.
Test passes Cargo options through, including --no-run and --features.
WASM reuse requires artifacts for the selected profile; skip preserves plugins.
PowerShell scripts remain available during migration.";

#[derive(Debug, PartialEq)]
pub enum Task {
    Help,
    Build(BuildOptions),
    Test {
        target: Option<String>,
        args: Vec<OsString>,
    },
    Package {
        target: String,
        version: String,
    },
    Prepare {
        target: Option<String>,
        proxy: Option<String>,
    },
    Check {
        target: Option<String>,
    },
    CheckLicenses,
    BuildWasm {
        release: bool,
        reuse: bool,
        output: Option<PathBuf>,
    },
    TestWasm {
        target: Option<String>,
        reuse: bool,
    },
    GenerateProtocol,
    TestProtocol {
        targets: Vec<String>,
        reuse: bool,
    },
    Caret {
        output: PathBuf,
        host_arch: Option<String>,
    },
}

#[derive(Debug, PartialEq)]
pub struct BuildOptions {
    pub release: bool,
    pub target: Option<String>,
    pub use_existing_wasm: bool,
    pub skip_wasm: bool,
    pub ui_features: String,
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Task> {
    let mut args = args.into_iter();
    let Some(command) = args.next() else {
        return Ok(Task::Help);
    };
    let command = command
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("Invalid command"))?;
    if matches!(command, "help" | "--help" | "-h") {
        return Ok(Task::Help);
    }
    if !matches!(
        command,
        "build"
            | "test"
            | "package"
            | "prepare-librime"
            | "check"
            | "check-licenses"
            | "build-wasm"
            | "test-wasm"
            | "generate-ui-protocol"
            | "test-ui-protocol"
            | "build-caret-probes"
    ) {
        bail!("Unknown task '{command}'. Run cargo xtask --help.");
    }
    let mut options = BuildOptions {
        release: false,
        target: None,
        use_existing_wasm: false,
        skip_wasm: false,
        ui_features: "lua-ui".into(),
    };
    let mut version = "dev".to_string();
    let mut proxy = None;
    let mut output = None;
    let mut host_arch = None;
    let mut targets = vec![
        "x86_64-pc-windows-msvc".to_string(),
        "i686-pc-windows-msvc".to_string(),
    ];
    let mut forwarded = Vec::new();
    while let Some(arg) = args.next() {
        let text = arg.to_str().unwrap_or("");
        if matches!(text, "--help" | "-h") {
            return Ok(Task::Help);
        }
        if command == "test" && text == "--" {
            forwarded.push(arg);
            forwarded.extend(args);
            break;
        }
        if text == "--target" || text.starts_with("--target=") {
            if !matches!(
                command,
                "build" | "test" | "package" | "prepare-librime" | "check" | "test-wasm"
            ) {
                bail!("--target is not supported by {command}");
            }
            if options.target.is_some() {
                bail!("Specify --target only once.");
            }
            options.target = Some(value(&arg, &mut args)?);
        } else {
            match (command, text) {
                ("build" | "build-wasm", "--release") => options.release = true,
                (
                    "build" | "build-wasm" | "test-wasm" | "test-ui-protocol",
                    "--use-existing-wasm",
                ) => options.use_existing_wasm = true,
                ("build", "--skip-wasm") => options.skip_wasm = true,
                ("build", "--ui-features") => options.ui_features = value(&arg, &mut args)?,
                ("package", "--version") => version = value(&arg, &mut args)?,
                ("prepare-librime", "--proxy") => proxy = Some(value(&arg, &mut args)?),
                ("build-wasm" | "build-caret-probes", "--output") => {
                    output = Some(PathBuf::from(value(&arg, &mut args)?))
                }
                ("build-caret-probes", "--host-arch") => {
                    let arch = value(&arg, &mut args)?;
                    if !matches!(arch.as_str(), "x86" | "x64" | "arm64") {
                        bail!("--host-arch must be x86, x64, or arm64");
                    }
                    host_arch = Some(arch);
                }
                ("test-ui-protocol", "--targets") => {
                    targets = value(&arg, &mut args)?
                        .split(',')
                        .map(str::to_string)
                        .collect();
                    if targets.iter().any(String::is_empty) {
                        bail!("--targets requires a comma-separated list of triples");
                    }
                    let mut unique = targets.clone();
                    unique.sort();
                    unique.dedup();
                    if unique.len() != targets.len() {
                        bail!("--targets must not contain duplicates");
                    }
                }
                // These alter the target or artifact root managed by xtask.
                ("test", "--target-dir" | "--manifest-path" | "--config") => {
                    bail!("{text} is managed by xtask and cannot be overridden.");
                }
                ("test", _)
                    if ["--target-dir=", "--manifest-path=", "--config="]
                        .iter()
                        .any(|prefix| text.starts_with(prefix)) =>
                {
                    bail!("{text} is managed by xtask and cannot be overridden.");
                }
                ("test", _) => forwarded.push(arg),
                _ => bail!("Unknown option {arg:?} for {command}. Run cargo xtask --help."),
            }
        }
    }
    if options.use_existing_wasm && options.skip_wasm {
        bail!("Choose either --skip-wasm or --use-existing-wasm.");
    }
    Ok(match command {
        "build" => Task::Build(options),
        "test" => Task::Test {
            target: options.target,
            args: forwarded,
        },
        "package" => {
            validate_version(&version)?;
            Task::Package {
                target: options
                    .target
                    .ok_or_else(|| anyhow::anyhow!("package requires --target TRIPLE"))?,
                version,
            }
        }
        "prepare-librime" => Task::Prepare {
            target: options.target,
            proxy,
        },
        "check" => Task::Check {
            target: options.target,
        },
        "check-licenses" => Task::CheckLicenses,
        "build-wasm" => Task::BuildWasm {
            release: options.release,
            reuse: options.use_existing_wasm,
            output,
        },
        "test-wasm" => Task::TestWasm {
            target: options.target,
            reuse: options.use_existing_wasm,
        },
        "generate-ui-protocol" => Task::GenerateProtocol,
        "test-ui-protocol" => Task::TestProtocol {
            targets,
            reuse: options.use_existing_wasm,
        },
        "build-caret-probes" => Task::Caret {
            output: output
                .ok_or_else(|| anyhow::anyhow!("build-caret-probes requires --output PATH"))?,
            host_arch,
        },
        _ => unreachable!(),
    })
}

fn value(arg: &OsString, args: &mut impl Iterator<Item = OsString>) -> Result<String> {
    let value: String = if let Some((_, value)) = arg.to_str().and_then(|arg| arg.split_once('=')) {
        value.into()
    } else {
        args.next()
            .ok_or_else(|| anyhow::anyhow!("{arg:?} requires a value"))?
            .into_string()
            .map_err(|_| anyhow::anyhow!("{arg:?} requires a UTF-8 value"))?
    };
    if value.is_empty() || value.starts_with('-') {
        bail!("{arg:?} requires a nonempty value");
    }
    Ok(value)
}

pub fn validate_version(version: &str) -> Result<()> {
    if version.is_empty()
        || !version.as_bytes()[0].is_ascii_alphanumeric()
        || !version
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
    {
        bail!("Version must be a safe archive name component.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(args: &[&str]) -> Result<Task> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn test_options_preserve_separator_and_test_target_argument() {
        let Task::Test { target, args } = parse_words(&[
            "test",
            "--target=i686-pc-windows-msvc",
            "--no-run",
            "--features",
            "lua-ui",
            "--",
            "--exact",
            "--target",
        ])
        .unwrap() else {
            panic!("expected test task")
        };
        assert_eq!(target.as_deref(), Some("i686-pc-windows-msvc"));
        assert_eq!(
            args,
            [
                "--no-run",
                "--features",
                "lua-ui",
                "--",
                "--exact",
                "--target"
            ]
            .map(OsString::from)
        );
    }

    #[test]
    fn reject_ambiguous_or_unsafe_options_before_work() {
        for args in [
            vec!["build", "--skip-wasm", "--use-existing-wasm"],
            vec!["build", "--target"],
            vec!["test", "--target=x", "--target=y"],
            vec!["test", "--target-dir=elsewhere"],
            vec!["package"],
            vec!["package", "--target=x", "--version", "../escape"],
            vec!["build", "--typo"],
        ] {
            assert!(parse_words(&args).is_err(), "{args:?}");
        }
    }
}
