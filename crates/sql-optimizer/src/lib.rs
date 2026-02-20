pub mod benchmark;
pub mod config;
pub mod db;
pub mod domain;
pub mod explain_parser;
pub mod llm;
pub mod progress;
pub mod report;
pub mod types;
pub mod utils;

pub use config::{load_config, SqlConfig};
pub use domain::SqlDomain;
pub use progress::ConsoleProgress;
pub use report::{print_summary, ReportGenerator};
pub use types::{
    ColumnStats, EnrichedSchema, ForeignKey, IndexStats, LlmCandidate, LlmProposal,
    OptimizationCategory, OptimizationType, ParsedPlan, PlanNode, PlanNodeType, ProblemDiagnosis,
    SqlContext, SqlMetrics, SqlPhase, SqlState, TableConstraint, TableSchema,
};
pub use utils::{clean_sql, extract_json, extract_tables_from_sql};

// Re-export framework types used in the public API
pub use optimization_framework::{
    Domain, EngineResult, EvalResult, FailureReason, InMemorySessionStore, NoopProgress,
    OptimizationEngine, OptimizationHistory, ProgressCallback, RoundResult, Session, SessionId,
    SessionStatus, SessionStore, Strategy,
};
