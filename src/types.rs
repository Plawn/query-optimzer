use async_openai::{config::AzureConfig, Client};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::config::AppConfig;

#[derive(Debug, Serialize, Clone)]
pub struct BenchmarkMetrics {
    pub average_time_ms: f64,
    pub min_time_ms: f64,
    pub max_time_ms: f64,
    pub execution_plan: String,
    pub rows_returned: i64,
}

#[derive(Debug, Serialize, Clone)]
pub enum FailureReason {
    None,
    Syntax(String),
    Logic(String),
    Runtime(String),
    HypotheticalReject,
}

impl std::fmt::Display for FailureReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FailureReason::None => write!(f, "Success"),
            FailureReason::Syntax(s) => write!(f, "Syntax Error: {}", s),
            FailureReason::Logic(s) => write!(f, "Logic Error: {}", s),
            FailureReason::Runtime(s) => write!(f, "Runtime Error: {}", s),
            FailureReason::HypotheticalReject => write!(f, "Planner Rejected Index (HypoPG)"),
        }
    }
}

#[derive(Debug, Serialize, Clone)]
pub struct CandidateResult {
    pub id: usize,
    pub name: String,
    pub analysis: String,
    pub sql: String,
    pub indexes: Vec<String>,
    pub metrics: Option<BenchmarkMetrics>,
    pub is_valid: bool,
    pub failure_reason: FailureReason,
    pub improvement_pct: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct LlmProposal {
    pub candidates: Vec<LlmCandidate>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct LlmCandidate {
    pub name: String,
    #[serde(default)]
    pub analysis: String,
    pub sql: String,
    pub indexes: Vec<String>,
}

pub struct AppContext {
    pub pool: PgPool,
    pub llm_client: Client<AzureConfig>,
    pub config: AppConfig,
}
