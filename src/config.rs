use serde::Deserialize;

#[derive(Debug, Deserialize, Clone)]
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
}

pub fn default_query() -> String {
    "SELECT 1".to_string()
}

pub fn default_warmup() -> usize {
    2
}

pub fn default_measure() -> usize {
    5
}

pub fn default_rounds() -> usize {
    5
}

pub fn default_timeout_sec() -> u64 {
    30
}

pub fn default_use_hypopg() -> bool {
    false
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
        }
    }
}
