use crate::support::Scratch;
use anyhow::{Context, Result, ensure};
use rime_toy_build_support::hash_file;
use std::{fs, io::Write, path::Path};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub fn package(stage: &Path, archive: &Path) -> Result<()> {
    let parent = archive.parent().context("Archive has no parent")?;
    let scratch = Scratch::new(parent)?;
    let temporary = scratch.0.join("package.zip");
    let mut zip = ZipWriter::new(fs::File::create(&temporary)?);
    let name = stage
        .file_name()
        .context("Stage has no name")?
        .to_str()
        .context("Invalid stage name")?;
    add_directory(&mut zip, stage, &format!("{name}/"))?;
    zip.finish()?.sync_all()?;
    let hash = hash_file(&temporary)?;
    fs::rename(&temporary, archive)?;
    fs::write(
        archive.with_extension("zip.sha256"),
        format!(
            "{hash}  {}\n",
            archive.file_name().unwrap().to_string_lossy()
        ),
    )?;
    Ok(())
}

fn add_directory(zip: &mut ZipWriter<fs::File>, directory: &Path, prefix: &str) -> Result<()> {
    zip.add_directory(prefix, SimpleFileOptions::default())?;
    let mut entries = fs::read_dir(directory)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("Non-UTF-8 archive path"))?;
        ensure!(!name.contains(['/', '\\']), "Invalid archive name");
        let name = format!("{prefix}{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            add_directory(zip, &entry.path(), &format!("{name}/"))?;
        } else {
            ensure!(
                kind.is_file(),
                "Unsupported archive file: {}",
                entry.path().display()
            );
            let options = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .large_file(entry.metadata()?.len() >= u32::MAX as u64);
            zip.start_file(name, options)?;
            std::io::copy(&mut fs::File::open(entry.path())?, zip)?;
        }
    }
    zip.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn archive_uses_portable_paths_and_contains_hidden_files() {
        let scratch =
            Scratch::new(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/xtask-tests"))
                .unwrap();
        let stage = scratch.0.join("example");
        fs::create_dir_all(stage.join("sub")).unwrap();
        fs::write(stage.join("sub/.hidden"), "payload").unwrap();
        let output = scratch.0.join("example.zip");
        package(&stage, &output).unwrap();
        // Repackaging the same version must replace the old ZIP on Windows.
        fs::write(stage.join("sub/.hidden"), "updated").unwrap();
        package(&stage, &output).unwrap();
        let mut archive = zip::ZipArchive::new(fs::File::open(&output).unwrap()).unwrap();
        let mut contents = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("example/sub/.hidden").unwrap(),
            &mut contents,
        )
        .unwrap();
        assert_eq!(contents, "updated");
        assert!(
            fs::read_to_string(output.with_extension("zip.sha256"))
                .unwrap()
                .starts_with(&hash_file(&output).unwrap())
        );
    }
}
