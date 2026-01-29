//! SQL Query Optimizer Library
//!
//! A Rust library for optimizing PostgreSQL queries using Azure OpenAI.
//! It benchmarks queries against a live database, validates semantic correctness,
//! and generates optimization suggestions.
//!
//! # Quick Start
//!
//! ```rust,no_run
//! use sql_optimizer::{
//!     AppConfig, OptimizationEngine, InMemorySessionStore,
//! };
//! use async_openai::config::AzureConfig;
//! use async_openai::Client;
//! use sqlx::postgres::PgPoolOptions;
//!
//! #[tokio::main]
//! async fn main() -> anyhow::Result<()> {
//!     let config = AppConfig {
//!         query: "SELECT * FROM users WHERE id = 1".to_string(),
//!         database_url: "postgres://user:pass@localhost/db".to_string(),
//!         ..Default::default()
//!     };
//!
//!     let pool = PgPoolOptions::new()
//!         .max_connections(5)
//!         .connect(&config.database_url)
//!         .await?;
//!
//!     let llm_client = Client::with_config(
//!         AzureConfig::new()
//!             .with_api_base("https://your-endpoint.openai.azure.com")
//!             .with_api_version("2024-02-15-preview")
//!             .with_deployment_id("your-deployment")
//!             .with_api_key("your-key"),
//!     );
//!
//!     let store = InMemorySessionStore::new();
//!     let engine = OptimizationEngine::new(store, pool, llm_client);
//!
//!     let session_id = engine.start(config, None).await?;
//!     let result = engine.run_to_completion(&session_id, None, None).await?;
//!
//!     println!("Improvement: {:.1}%", result.improvement_pct);
//!     println!("Best SQL: {}", result.best.sql);
//!
//!     let report = engine.generate_report(&session_id).await?;
//!     println!("{}", report);
//!
//!     Ok(())
//! }
//! ```
//!
//! # Architecture
//!
//! The library is organized around the [`OptimizationEngine`] which manages
//! optimization sessions through a [`SessionStore`] backend:
//!
//! - **[`OptimizationEngine`]** — Main API. Start sessions, run rounds, cancel, generate reports.
//! - **[`SessionStore`]** — Trait for session persistence. Use [`InMemorySessionStore`] for
//!   single-process use, or implement your own for database-backed storage.
//! - **[`ProgressCallback`]** — Trait for receiving real-time progress updates.
//! - **[`Session`]** — Serializable session state, can be inspected or persisted at any time.

pub mod benchmark;
pub mod config;
pub mod db;
pub mod explain_parser;
pub mod llm;
pub mod optimizer;
pub mod report;
pub mod session;
pub mod types;
pub mod utils;

// Re-export commonly used items at the crate root
pub use benchmark::{benchmark_candidate, run_baseline, test_parameter_variations};
pub use config::{load_config, AppConfig};
pub use db::{check_hypothetical_utility, get_checksum, get_enriched_schema, get_query_plan};
pub use explain_parser::{diagnose_problems, generate_bottleneck_summary, parse_explain_text};
pub use llm::generate_candidates;
pub use optimizer::{
    ConsoleProgress, NoopProgress, OptimizationEngine, OptimizationEngineResult, ProgressCallback,
    RoundResult,
};
pub use report::{print_summary, ReportGenerator};
pub use session::{
    InMemorySessionStore, OptimizationState, Session, SessionId, SessionStatus, SessionStore,
};
pub use types::{
    AppContext, BenchmarkMetrics, CandidateResult, ColumnStats, EnrichedSchema, FailureReason,
    ForeignKey, IndexStats, LlmCandidate, LlmProposal, OptimizationAttempt, OptimizationCategory,
    OptimizationHistory, OptimizationPhase, OptimizationStrategy, OptimizationType, ParsedPlan,
    PlanNode, PlanNodeType, ProblemDiagnosis, TableConstraint, TableSchema,
};
pub use utils::{clean_sql, extract_json, extract_tables_from_sql};
