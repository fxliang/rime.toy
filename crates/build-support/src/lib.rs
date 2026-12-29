mod caret;
mod resources;

use anyhow::{Context, Result};
pub use caret::build_caret_probes;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

pub fn embed_manifest(root: &Path) {
    let manifest = root.join("resource/ui.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
}

pub fn embed_application(root: &Path, binary: &str) {
    let resource = resources::compile_resource(root);
    println!("cargo:rustc-link-arg-bin={binary}={}", resource.display());
    embed_manifest(root);
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn hash_file(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("Open {}", path.display()))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(format!("{hash:x}", hash = hash.finalize()))
}
