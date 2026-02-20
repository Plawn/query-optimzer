use anyhow::{Context, Result};
use std::env;
use tracing::{info, warn};

use crate::types::{CodeConfig, CodePhase};

const DEFAULT_CONFIG_PATH: &str = "code-config.yaml";

/// Load configuration from YAML file with environment variable overrides.
pub fn load_config() -> Result<CodeConfig> {
    let config_path =
        env::var("CODE_OPTIMIZER_CONFIG").unwrap_or_else(|_| DEFAULT_CONFIG_PATH.to_string());

    let mut config: CodeConfig = if std::path::Path::new(&config_path).exists() {
        let content = std::fs::read_to_string(&config_path)
            .context(format!("Failed to read config file: {}", config_path))?;
        serde_yaml::from_str(&content)
            .context(format!("Failed to parse config file: {}", config_path))?
    } else {
        info!(
            "Config file '{}' not found, using defaults + env vars",
            config_path
        );
        serde_yaml::from_str("target: ['**/*.rs']").context("Failed to parse default config")?
    };

    // Environment variable overrides
    if let Ok(target) = env::var("CODE_TARGET") {
        config.target = target.split(',').map(|s| s.trim().to_string()).collect();
    }

    if let Ok(provider) = env::var("AUDIT_PROVIDER") {
        config.audit_provider = provider;
    }

    if let Ok(provider) = env::var("REMEDIATION_PROVIDER") {
        config.remediation_provider = provider;
    }

    if let Ok(workdir) = env::var("CODE_WORKDIR") {
        config.workdir = workdir;
    }

    if let Ok(branch) = env::var("CODE_BRANCH") {
        config.branch = branch;
    }

    if let Ok(rounds) = env::var("CODE_MAX_ROUNDS") {
        if let Ok(n) = rounds.parse() {
            config.max_rounds = n;
        }
    }

    if let Ok(timeout) = env::var("CODE_CLI_TIMEOUT") {
        if let Ok(n) = timeout.parse() {
            config.cli_timeout_sec = n;
        }
    }

    if let Ok(phases_str) = env::var("CODE_PHASES") {
        let mut phases = Vec::new();
        for name in phases_str.split(',') {
            let name = name.trim();
            if let Some(phase) = CodePhase::from_name(name) {
                phases.push(phase);
            } else {
                warn!("Unknown phase '{}', skipping", name);
            }
        }
        if !phases.is_empty() {
            config.phases = phases;
        }
    }

    info!("Config loaded: {} target patterns, provider={}/{}, max_rounds={}, phases={:?}",
        config.target.len(),
        config.audit_provider,
        config.remediation_provider,
        config.max_rounds,
        config.phases,
    );

    Ok(config)
}
