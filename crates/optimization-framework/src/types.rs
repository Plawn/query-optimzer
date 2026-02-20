use serde::{Deserialize, Serialize};
use std::fmt;

/// Generic result of evaluating a candidate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalResult<M> {
    pub id: usize,
    pub name: String,
    pub analysis: String,
    pub metrics: Option<M>,
    pub is_valid: bool,
    pub failure_reason: FailureReason,
    pub improvement_pct: Option<f64>,
    pub category: Option<String>,
}

/// Why a candidate evaluation failed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FailureReason {
    None,
    Syntax(String),
    Logic(String),
    Runtime(String),
    DomainSpecific(String),
    Timeout,
}

impl fmt::Display for FailureReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FailureReason::None => write!(f, "Success"),
            FailureReason::Syntax(s) => write!(f, "Syntax Error: {}", s),
            FailureReason::Logic(s) => write!(f, "Logic Error: {}", s),
            FailureReason::Runtime(s) => write!(f, "Runtime Error: {}", s),
            FailureReason::DomainSpecific(s) => write!(f, "Domain Error: {}", s),
            FailureReason::Timeout => write!(f, "Timeout"),
        }
    }
}
