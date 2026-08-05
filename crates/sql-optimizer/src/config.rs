use serde::{Deserialize, Serialize};
use std::{env, fs};

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct SqlConfig {
    #[serde(default = "default_query")]
    pub query: String,
    #[serde(default = "default_warmup")]
    pub warmup_runs: usize,
    #[serde(default = "default_measure")]
    pub measure_runs: usize,
    #[serde(default = "default_rounds")]
    pub max_rounds: usize,
    #[serde(default = "default_timeout_sec")]
    pub bench_timeout_sec: u64,
    #[serde(default = "default_min_improvement_threshold")]
    pub min_improvement_threshold: f64,
    #[serde(default)]
    pub params: Vec<String>,
    #[serde(default)]
    pub param_variations: Vec<Vec<String>>,

    /// Backend-specific configuration, discriminated by the "backend" field in YAML.
    #[serde(flatten)]
    pub backend: BackendConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "backend")]
pub enum BackendConfig {
    #[serde(rename = "postgres")]
    Postgres(PostgresConfig),
    #[serde(rename = "clickhouse")]
    ClickHouse(ClickHouseConfig),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostgresConfig {
    pub database_url: String,
    #[serde(default)]
    pub use_hypopg: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClickHouseConfig {
    pub database_url: String,
    #[serde(default)]
    pub use_projections: bool,
    #[serde(default)]
    pub use_materialized_views: bool,
}

pub fn default_query() -> String {
    "SELECT 1".to_string()
}

pub fn default_warmup() -> usize {
    2
}

pub fn default_measure() -> usize {
    7
}

pub fn default_rounds() -> usize {
    7
}

pub fn default_timeout_sec() -> u64 {
    30
}

pub fn default_min_improvement_threshold() -> f64 {
    2.0
}

/// Load configuration from a YAML file and environment variables.
pub fn load_config(path: Option<&str>) -> SqlConfig {
    let config_path = path.unwrap_or("config.yaml");
    let config_content = fs::read_to_string(config_path).unwrap_or_default();
    let mut config: SqlConfig = serde_yaml::from_str(&config_content).unwrap_or_else(|_| {
        SqlConfig {
            query: default_query(),
            warmup_runs: default_warmup(),
            measure_runs: default_measure(),
            max_rounds: default_rounds(),
            bench_timeout_sec: default_timeout_sec(),
            min_improvement_threshold: default_min_improvement_threshold(),
            params: Vec::new(),
            param_variations: Vec::new(),
            backend: BackendConfig::Postgres(PostgresConfig {
                database_url: env::var("DATABASE_URL").expect("DATABASE_URL required"),
                use_hypopg: false,
            }),
        }
    });
    if let Ok(q) = env::var("TARGET_QUERY") {
        config.query = q;
    }
    config
}
