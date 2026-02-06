use serde::{Deserialize, Serialize};
use std::{env, fs};

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct AppConfig {
    #[serde(default = "default_query")]
    pub query: String,
    pub database_url: String,
    #[serde(default = "default_warmup")]
    pub warmup_runs: usize,
    #[serde(default = "default_measure")]
    pub measure_runs: usize,
    #[serde(default = "default_rounds")]
    pub max_rounds: usize,
    #[serde(default = "default_timeout_sec")]
    pub bench_timeout_sec: u64,
    #[serde(default = "default_use_hypopg")]
    pub use_hypopg: bool,
    /// Minimum improvement percentage to consider a result "better" (avoids timing noise)
    #[serde(default = "default_min_improvement_threshold")]
    pub min_improvement_threshold: f64,
    /// Base parameter values for $1, $2, etc. placeholders in the query
    #[serde(default)]
    pub params: Vec<String>,
    /// Alternative parameter sets for stability testing
    #[serde(default)]
    pub param_variations: Vec<Vec<String>>,
}

pub fn default_query() -> String {
    "SELECT 1".to_string()
}

pub fn default_warmup() -> usize {
    2
}

pub fn default_measure() -> usize {
    7 // Needs at least 4 for trimmed mean
}

pub fn default_rounds() -> usize {
    7 // More rounds for better chance of finding optimal solution
}

pub fn default_timeout_sec() -> u64 {
    30
}

pub fn default_use_hypopg() -> bool {
    false
}

pub fn default_min_improvement_threshold() -> f64 {
    2.0
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            query: default_query(),
            database_url: String::new(),
            warmup_runs: default_warmup(),
            measure_runs: default_measure(),
            max_rounds: default_rounds(),
            bench_timeout_sec: default_timeout_sec(),
            use_hypopg: default_use_hypopg(),
            min_improvement_threshold: default_min_improvement_threshold(),
            params: Vec::new(),
            param_variations: Vec::new(),
        }
    }
}

/// Load configuration from config.yaml and environment variables.
pub fn load_config() -> AppConfig {
    let config_content = fs::read_to_string("config.yaml").unwrap_or_default();
    let mut config: AppConfig = serde_yaml::from_str(&config_content).unwrap_or_else(|_| {
        AppConfig {
            database_url: env::var("DATABASE_URL").expect("DATABASE_URL required"),
            ..Default::default()
        }
    });
    if let Ok(q) = env::var("TARGET_QUERY") {
        config.query = q;
    }
    config
}
