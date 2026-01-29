//! Optimization engine and related types.
//!
//! This module provides the core optimization functionality through the
//! [`OptimizationEngine`] struct, which orchestrates the entire optimization process.
//!
//! # Usage
//!
//! ```rust,no_run
//! use sql_optimizer::{
//!     AppConfig, OptimizationEngine, InMemorySessionStore,
//! };
//!
//! # async fn example(pool: sqlx::PgPool, llm_client: async_openai::Client<async_openai::config::AzureConfig>) -> anyhow::Result<()> {
//! let store = InMemorySessionStore::new();
//! let engine = OptimizationEngine::new(store, pool, llm_client);
//!
//! let config = AppConfig::default();
//! let session_id = engine.start(config, None).await?;
//! let result = engine.run_to_completion(&session_id, None, None).await?;
//!
//! println!("Improvement: {:.1}%", result.improvement_pct);
//! # Ok(())
//! # }
//! ```

mod engine;
mod progress;

pub use engine::{OptimizationEngine, RoundResult};
pub use progress::{ConsoleProgress, NoopProgress, OptimizationEngineResult, ProgressCallback};
