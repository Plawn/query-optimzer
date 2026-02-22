use anyhow::{Context, Result};

use crate::types::CodeConfig;

/// Load configuration from a YAML file.
pub fn load_config(path: &str) -> Result<CodeConfig> {
    let content = std::fs::read_to_string(path)
        .context(format!("Failed to read config file: {}", path))?;
    let config: CodeConfig = serde_yaml::from_str(&content)
        .context(format!("Failed to parse config file: {}", path))?;
    Ok(config)
}
