use crate::sha256;
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Probe {
    arch: &'static str,
    assembler: &'static str,
    machine: u16,
    length: usize,
    bits: u32,
    hash: &'static str,
}

const PROBES: [Probe; 2] = [
    Probe {
        arch: "x86",
        assembler: "ml.exe",
        machine: 0x014c,
        length: 1266,
        bits: 32,
        hash: "30777e599b8323eb17812dc90c4b2a279f3499bbb5b7f2755a818619ed2366bc",
    },
    Probe {
        arch: "x64",
        assembler: "ml64.exe",
        machine: 0x8664,
        length: 1472,
        bits: 64,
        hash: "4ee4050c212c8c1fbb60fcf3023965f48b43e418361b8b1ad612dbbb5c1fcab7",
    },
];

pub fn build_caret_probes(root: &Path, output: &Path, host_arch: &str) -> Result<()> {
    let tools = find_tools(host_arch)?;
    fs::create_dir_all(output)?;
    for (probe, tools) in PROBES.iter().zip(tools) {
        let object = output.join(format!("caret-probe-{}.obj", probe.arch));
        let image = output.join(format!("caret-probe-{}.dll", probe.arch));
        run(Command::new(tools.join(probe.assembler))
            .args(["/nologo", "/c"])
            .arg(format!("/Fo{}", object.display()))
            .arg(root.join(format!("resource/caret-probe-{}.asm", probe.arch))))?;
        let mut linker = Command::new(tools.join("link.exe"));
        linker
            .args([
                "/nologo",
                "/dll",
                "/noentry",
                "/fixed",
                "/nodefaultlib",
                "/incremental:no",
                "/opt:noref",
                "/opt:noicf",
            ])
            .arg(format!("/machine:{}", probe.arch))
            .arg(format!("/out:{}", image.display()))
            .arg(&object);
        if probe.arch == "x86" {
            linker.arg("/safeseh:no");
        }
        run(&mut linker)?;
        let bytes = fs::read(&image)?;
        let payload = extract(&bytes, probe.machine, probe.length)?;
        ensure!(
            sha256(payload) == probe.hash,
            "Caret {} does not match original bytes",
            probe.arch
        );
        fs::write(
            output.join(format!("caret-hook-{}.bin", probe.bits)),
            payload,
        )?;
        println!(
            "Caret {} verified: {} bytes, SHA-256 {}",
            probe.arch,
            payload.len(),
            probe.hash
        );
    }
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("Start {:?}", command.get_program()))?;
    ensure!(
        status.success(),
        "{:?} failed: {status}",
        command.get_program()
    );
    Ok(())
}

fn find_tools(host_arch: &str) -> Result<[PathBuf; 2]> {
    let mut roots = Vec::new();
    if let Some(root) = env::var_os("VCToolsInstallDir") {
        roots.push(PathBuf::from(root));
    }
    if let Some(program_files) = env::var_os("ProgramFiles(x86)") {
        let vswhere =
            PathBuf::from(program_files).join("Microsoft Visual Studio/Installer/vswhere.exe");
        if vswhere.is_file() {
            let output = Command::new(vswhere)
                .args([
                    "-all",
                    "-prerelease",
                    "-products",
                    "*",
                    "-property",
                    "installationPath",
                    "-utf8",
                ])
                .output()?;
            ensure!(output.status.success(), "vswhere.exe failed");
            for installation in String::from_utf8(output.stdout)?.lines() {
                let path = Path::new(installation).join("VC/Tools/MSVC");
                if path.is_dir() {
                    let mut versions = fs::read_dir(path)?
                        .map(|entry| entry.map(|entry| entry.path()))
                        .collect::<std::io::Result<Vec<_>>>()?;
                    versions.sort_by_key(|path| {
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .split('.')
                            .map(|part| part.parse::<u32>().unwrap_or(0))
                            .collect::<Vec<_>>()
                    });
                    roots.extend(versions.into_iter().rev());
                }
            }
        }
    }
    for root in roots {
        for host in [host_arch, "x64", "x86"] {
            let x86 = root.join(format!("bin/Host{host}/x86"));
            let x64 = root.join(format!("bin/Host{host}/x64"));
            if x86.join("ml.exe").is_file()
                && x86.join("link.exe").is_file()
                && x64.join("ml64.exe").is_file()
                && x64.join("link.exe").is_file()
            {
                return Ok([x86, x64]);
            }
        }
    }
    bail!("Caret assemblers not found; install MSVC x64/x86 tools (ml.exe, ml64.exe and link.exe).")
}

fn word(bytes: &[u8], at: usize) -> Result<u16> {
    let end = at.checked_add(2).context("Invalid probe offset")?;
    Ok(u16::from_le_bytes(
        bytes
            .get(at..end)
            .context("Truncated probe PE")?
            .try_into()?,
    ))
}

fn dword(bytes: &[u8], at: usize) -> Result<usize> {
    let end = at.checked_add(4).context("Invalid probe offset")?;
    Ok(u32::from_le_bytes(
        bytes
            .get(at..end)
            .context("Truncated probe PE")?
            .try_into()?,
    ) as usize)
}

fn extract(bytes: &[u8], machine: u16, length: usize) -> Result<&[u8]> {
    ensure!(word(bytes, 0)? == 0x5a4d, "Invalid probe DOS signature");
    let pe = dword(bytes, 0x3c)?;
    ensure!(
        pe <= bytes.len().saturating_sub(24),
        "Truncated probe PE header"
    );
    ensure!(
        dword(bytes, pe)? == 0x4550 && word(bytes, pe + 4)? == machine,
        "Wrong probe PE signature/machine"
    );
    let optional = pe + 24;
    ensure!(
        optional <= bytes.len().saturating_sub(160),
        "Truncated probe optional header"
    );
    let directories = optional
        + match word(bytes, optional)? {
            0x20b => 112,
            0x10b => 96,
            _ => bail!("Unknown probe optional header"),
        };
    for directory in [1, 5] {
        ensure!(
            dword(bytes, directories + 8 * directory)? == 0
                && dword(bytes, directories + 8 * directory + 4)? == 0,
            "Probe has imports or base relocations"
        );
    }
    let sections = optional + word(bytes, pe + 20)? as usize;
    ensure!(sections <= bytes.len(), "Truncated probe section table");
    let mut result = None;
    for index in 0..word(bytes, pe + 6)? as usize {
        let section = sections + 40 * index;
        let name = bytes
            .get(section..section + 8)
            .context("Truncated probe section")?;
        let size = dword(bytes, section + 8)?;
        if size == 0 || name != b".text\0\0\0" {
            continue;
        }
        ensure!(
            result.is_none() && size == length,
            "Unexpected probe section or length"
        );
        let raw_size = dword(bytes, section + 16)?;
        let offset = dword(bytes, section + 20)?;
        ensure!(raw_size >= size, "Truncated probe section");
        let end = offset
            .checked_add(size)
            .context("Invalid probe payload offset")?;
        result = Some(bytes.get(offset..end).context("Truncated probe payload")?);
    }
    result.context("Probe has no .text section")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_validation_rejects_imports_relocations_and_truncation() {
        let mut bytes = vec![0; 512];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60..64].copy_from_slice(&64u32.to_le_bytes());
        bytes[64..68].copy_from_slice(b"PE\0\0");
        bytes[68..70].copy_from_slice(&0x014cu16.to_le_bytes());
        bytes[70..72].copy_from_slice(&1u16.to_le_bytes());
        bytes[84..86].copy_from_slice(&224u16.to_le_bytes());
        bytes[88..90].copy_from_slice(&0x10bu16.to_le_bytes());
        let section = 88 + 224;
        bytes[section..section + 8].copy_from_slice(b".text\0\0\0");
        bytes[section + 8..section + 12].copy_from_slice(&4u32.to_le_bytes());
        bytes[section + 16..section + 20].copy_from_slice(&4u32.to_le_bytes());
        bytes[section + 20..section + 24].copy_from_slice(&400u32.to_le_bytes());
        assert_eq!(extract(&bytes, 0x014c, 4).unwrap(), &[0; 4]);
        assert!(extract(&bytes, 0x8664, 4).is_err());
        assert!(extract(&bytes[..402], 0x014c, 4).is_err());
        for directory in [1, 5] {
            let at = 88 + 96 + 8 * directory;
            bytes[at] = 1;
            assert!(extract(&bytes, 0x014c, 4).is_err());
            bytes[at] = 0;
        }
        assert!(extract(&bytes, 0x014c, 5).is_err());
    }
}
