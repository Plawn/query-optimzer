use serde::{Deserialize, Serialize};

use crate::backend::DatabaseBackend;

// --- Problem Categorization (shared across backends) ---

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum OptimizationCategory {
    MissingIndex,
    IneffectiveIndex,
    BadJoinOrder,
    ExpensiveSort,
    SuboptimalAggregation,
    HighFilterRatio,
    TooManyRows,
    NestedLoopOnLargeSet,
    MissingStatistics,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProblemDiagnosis {
    pub category: OptimizationCategory,
    pub severity: f64,
    pub description: String,
    pub affected_tables: Vec<String>,
    pub suggested_approach: String,
}

// --- Optimization Tracking (shared) ---

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum OptimizationType {
    AddIndex,
    AddCoveringIndex,
    AddCompositeIndex,
    AddPartialIndex,
    RewriteSubquery,
    RewriteJoin,
    AddMaterialization,
    ChangeJoinOrder,
    AddLimit,
    UseExists,
    Other(String),
}

impl std::fmt::Display for OptimizationType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OptimizationType::AddIndex => write!(f, "AddIndex"),
            OptimizationType::AddCoveringIndex => write!(f, "AddCoveringIndex"),
            OptimizationType::AddCompositeIndex => write!(f, "AddCompositeIndex"),
            OptimizationType::AddPartialIndex => write!(f, "AddPartialIndex"),
            OptimizationType::RewriteSubquery => write!(f, "RewriteSubquery"),
            OptimizationType::RewriteJoin => write!(f, "RewriteJoin"),
            OptimizationType::AddMaterialization => write!(f, "AddMaterialization"),
            OptimizationType::ChangeJoinOrder => write!(f, "ChangeJoinOrder"),
            OptimizationType::AddLimit => write!(f, "AddLimit"),
            OptimizationType::UseExists => write!(f, "UseExists"),
            OptimizationType::Other(s) => write!(f, "{}", s),
        }
    }
}

// --- SQL Optimization Phase (shared enum, guidance varies per backend) ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SqlPhase {
    IndexFocused,
    QueryRewrite,
    Combined,
    Aggressive,
}

// --- Benchmark Metrics (generic on plan representation) ---

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SqlMetrics<P> {
    pub average_time_ms: f64,
    pub min_time_ms: f64,
    pub max_time_ms: f64,
    pub execution_plan: String,
    pub parsed_plan: Option<P>,
    pub rows_returned: i64,
    pub sql: String,
    pub indexes: Vec<String>,
}

// --- SQL Candidate (shared across backends) ---

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct LlmCandidate {
    pub name: String,
    #[serde(default)]
    pub analysis: String,
    pub sql: String,
    pub indexes: Vec<String>,
    #[serde(default)]
    pub optimization_type: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LlmProposal {
    pub candidates: Vec<LlmCandidate>,
}

// --- SQL Domain State (generic on backend) ---

#[derive(Serialize, Deserialize)]
#[serde(bound = "")]
pub struct SqlState<B: DatabaseBackend> {
    pub schema: Option<B::SchemaInfo>,
    pub baseline_targets: Option<(i64, i64)>,
}

impl<B: DatabaseBackend> Clone for SqlState<B> {
    fn clone(&self) -> Self {
        Self {
            schema: self.schema.clone(),
            baseline_targets: self.baseline_targets,
        }
    }
}

impl<B: DatabaseBackend> std::fmt::Debug for SqlState<B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqlState")
            .field("schema", &self.schema)
            .field("baseline_targets", &self.baseline_targets)
            .finish()
    }
}

impl<B: DatabaseBackend> Default for SqlState<B> {
    fn default() -> Self {
        Self {
            schema: None,
            baseline_targets: None,
        }
    }
}
