pub mod backend;
pub mod config;
pub mod domain;
pub mod llm;
pub mod progress;
pub mod report;
pub mod types;
pub mod utils;

pub use config::{load_config, BackendConfig, ClickHouseConfig, PostgresConfig, SqlConfig};
pub use domain::SqlDomain;
pub use progress::ConsoleProgress;
pub use report::{print_summary, ReportGenerator};
pub use types::{
    LlmCandidate, LlmProposal, OptimizationCategory, OptimizationType, ProblemDiagnosis,
    SqlMetrics, SqlPhase, SqlState,
};
pub use utils::{clean_sql, extract_json, extract_tables_from_sql};

// Re-export backend types for convenience
pub use backend::DatabaseBackend;
pub use backend::postgres::PostgresBackend;
#[cfg(feature = "clickhouse")]
pub use backend::clickhouse::ClickHouseBackend;

// Re-export framework types used in the public API
pub use optimization_framework::{
    Domain, EngineResult, EvalResult, FailureReason, InMemorySessionStore, NoopProgress,
    OptimizationEngine, OptimizationHistory, ProgressCallback, RoundResult, Session, SessionId,
    SessionStatus, SessionStore, Strategy,
};
