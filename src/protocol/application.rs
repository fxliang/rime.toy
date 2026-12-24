//! Shared application identity. No paths, HWNDs or backend settings.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationInfo {
    pub executable: String,
}

pub fn normalize_executable(name: &str) -> Result<String, String> {
    if name.trim() != name
        || name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        || !name.to_ascii_lowercase().ends_with(".exe")
        || name.len() <= 4
    {
        return Err(format!(
            "application must be an EXE filename without paths or wildcards: {name:?}"
        ));
    }
    Ok(name.to_lowercase())
}
