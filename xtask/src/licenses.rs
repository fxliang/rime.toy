use crate::support::read_json;
use anyhow::{Context, Result, ensure};
use rime_toy_build_support::{hash_file, sha256};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path},
};

#[derive(Deserialize)]
struct Inventory {
    format: u32,
    inputs: BTreeMap<String, String>,
    files: BTreeMap<String, String>,
}

pub fn check(root: &Path) -> Result<()> {
    let inventory: Inventory = read_json(&root.join("licenses/inventory.json"))?;
    ensure!(
        inventory.format == 1,
        "Unsupported license inventory format"
    );
    ensure!(
        !inventory.inputs.is_empty() && !inventory.files.is_empty(),
        "License inventory must contain inputs and notice files"
    );
    for (name, expected) in inventory.inputs.iter().chain(&inventory.files) {
        ensure!(
            Path::new(name)
                .components()
                .all(|component| matches!(component, Component::Normal(_)))
                && !name.contains('\\'),
            "Invalid inventory path: {name}"
        );
        let path = root.join(name);
        let actual = input_hash(&path)
            .with_context(|| format!("Missing licensed input or notice: {name}"))?;
        ensure!(
            &actual == expected,
            "License inventory is stale: {name}. Review notices and run scripts/update-third-party.py."
        );
    }
    let expected: BTreeSet<_> = inventory
        .inputs
        .keys()
        .filter(|name| name.starts_with("shared/"))
        .cloned()
        .collect();
    let mut actual = BTreeSet::new();
    collect_shared(&root.join("shared"), "shared/", &mut actual)?;
    ensure!(
        actual == expected,
        "Shared data inventory changed. Review attribution and run scripts/update-third-party.py."
    );
    println!("Third-party license inventory verified.");
    Ok(())
}

fn input_hash(path: &Path) -> Result<String> {
    let extension = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if matches!(
        extension.as_str(),
        "toml" | "lock" | "json" | "yaml" | "md" | "txt"
    ) {
        Ok(sha256(
            fs::read_to_string(path)?.replace("\r\n", "\n").as_bytes(),
        ))
    } else {
        hash_file(path)
    }
}

fn collect_shared(directory: &Path, prefix: &str, result: &mut BTreeSet<String>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = format!(
            "{prefix}{}",
            entry
                .file_name()
                .to_str()
                .context("Invalid shared data path")?
        );
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect_shared(&entry.path(), &format!("{name}/"), result)?;
        } else {
            ensure!(kind.is_file(), "Unsupported shared data file");
            result.insert(name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::Scratch;
    use std::path::PathBuf;

    #[test]
    fn license_check_handles_crlf_and_rejects_changed_new_and_missing_files() {
        let scratch =
            Scratch::new(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/xtask-tests"))
                .unwrap();
        let root = &scratch.0;
        fs::create_dir_all(root.join("shared")).unwrap();
        fs::create_dir_all(root.join("licenses")).unwrap();
        fs::write(root.join("shared/data.yaml"), "data\r\n").unwrap();
        fs::write(root.join("notice.txt"), "notice\n").unwrap();
        let manifest = serde_json::json!({
            "format": 1, "inputs": {"shared/data.yaml": sha256(b"data\n")},
            "files": {"notice.txt": sha256(b"notice\n")},
        });
        fs::write(root.join("licenses/inventory.json"), manifest.to_string()).unwrap();
        check(root).unwrap();
        fs::write(root.join("shared/data.yaml"), "changed").unwrap();
        assert!(check(root).is_err());
        fs::write(root.join("shared/data.yaml"), "data\n").unwrap();
        fs::write(root.join("shared/new.yaml"), "").unwrap();
        assert!(check(root).is_err());
        fs::remove_file(root.join("shared/new.yaml")).unwrap();
        fs::remove_file(root.join("notice.txt")).unwrap();
        assert!(check(root).is_err());
    }
}
