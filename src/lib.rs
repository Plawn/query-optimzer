//! SQL Query Optimizer Library
//!
//! A Rust library for optimizing PostgreSQL queries using Azure OpenAI.
//! It benchmarks queries against a live database, validates semantic correctness,
//! and generates optimization suggestions.
//!
//! # Quick Start
//!
//! ```rust,no_run
//! use sql_optimizer::{optimize_query, AppConfig};
//!
//! #[tokio::main]
//! async fn main() -> anyhow::Result<()> {
//!     let config = AppConfig {
//!         query: "SELECT * FROM users WHERE id = 1".to_string(),
//!         database_url: "postgres://user:pass@localhost/db".to_string(),
//!         ..Default::default()
//!     };
//!
//!     let result = optimize_query(config).await?;
//!
//!     println!("Improvement: {:.1}%", result.summary.improvement_pct);
//!     println!("Best SQL: {}", result.best_result.sql);
//!     println!("{}", result.markdown_report);
//!
//!     Ok(())
//! }
//! ```

pub mod benchmark;
pub mod config;
pub mod db;
pub mod explain_parser;
pub mod llm;
pub mod optimizer;
pub mod report;
pub mod types;
pub mod utils;

use anyhow::Result;
use serde::Serialize;
use std::sync::Arc;
use tracing::info;

/// Summary of the optimization results
#[derive(Debug, Clone, Serialize)]
pub struct OptimizationSummary {
    /// Baseline query execution time in milliseconds
    pub baseline_time_ms: f64,
    /// Best optimized query execution time in milliseconds
    pub optimized_time_ms: f64,
    /// Improvement percentage (positive = faster)
    pub improvement_pct: f64,
    /// Speedup factor (e.g., 2.0 = 2x faster)
    pub speedup: f64,
    /// Name of the winning optimization strategy
    pub strategy_name: String,
    /// Number of optimization attempts made
    pub total_attempts: usize,
    /// Number of successful (valid) attempts
    pub successful_attempts: usize,
}

/// Complete result of the optimization process
#[derive(Debug)]
pub struct OptimizationResult {
    /// Summary statistics of the optimization
    pub summary: OptimizationSummary,
    /// The best candidate result with full details
    pub best_result: types::CandidateResult,
    /// The baseline result for comparison
    pub baseline_result: types::CandidateResult,
    /// All optimization attempts made
    pub all_attempts: Vec<types::CandidateResult>,
    /// The enriched database schema that was analyzed
    pub schema: types::EnrichedSchema,
    /// Pre-generated markdown report
    pub markdown_report: String,
    /// Indexes required for the best optimization (if any)
    pub required_indexes: Vec<String>,
    /// The optimized SQL query
    pub optimized_sql: String,
}

impl OptimizationResult {
    /// Write the markdown report to a file
    pub fn write_report(&self, path: &str) -> Result<()> {
        std::fs::write(path, &self.markdown_report)?;
        Ok(())
    }

    /// Check if any improvement was achieved
    pub fn has_improvement(&self) -> bool {
        self.summary.improvement_pct > 0.0
    }

    /// Get the best result's execution plan
    pub fn execution_plan(&self) -> Option<&str> {
        self.best_result
            .metrics
            .as_ref()
            .map(|m| m.execution_plan.as_str())
    }
}

/// Main entry point: optimize a SQL query given configuration.
///
/// This function orchestrates the entire optimization process:
/// 1. Connects to the database
/// 2. Collects schema information
/// 3. Runs baseline benchmark
/// 4. Iteratively generates and tests optimizations using LLM
/// 5. Returns comprehensive results
///
/// # Arguments
/// * `config` - Application configuration including query, database URL, and optimization parameters
///
/// # Returns
/// * `OptimizationResult` containing the best optimization, all attempts, and a markdown report
///
/// # Example
/// ```rust,no_run
/// use sql_optimizer::{optimize_query, AppConfig};
///
/// #[tokio::main]
/// async fn main() -> anyhow::Result<()> {
///     let config = AppConfig {
///         query: "SELECT * FROM orders WHERE customer_id = 123".to_string(),
///         database_url: std::env::var("DATABASE_URL")?,
///         max_rounds: 5,
///         ..Default::default()
///     };
///
///     let result = optimize_query(config).await?;
///
///     if result.has_improvement() {
///         println!("Achieved {:.1}% improvement!", result.summary.improvement_pct);
///         println!("Optimized query:\n{}", result.optimized_sql);
///
///         if !result.required_indexes.is_empty() {
///             println!("\nRequired indexes:");
///             for idx in &result.required_indexes {
///                 println!("  {}", idx);
///             }
///         }
///     }
///
///     Ok(())
/// }
/// ```
pub async fn optimize_query(config: config::AppConfig) -> Result<OptimizationResult> {
    info!("Starting SQL Optimizer");
    info!("Query: {:.80}...", config.query);

    let ctx = Arc::new(types::AppContext::new(config).await?);

    // Collect enriched schema
    info!("Collecting schema information...");
    let schema = db::get_enriched_schema(&ctx.pool, &ctx.config.query).await?;
    info!("Found {} relevant tables", schema.tables.len());

    let mut report_gen = report::ReportGenerator::new(schema.to_llm_context());

    // Run baseline
    let (baseline_result, baseline_targets) = benchmark::run_baseline(&ctx).await?;
    let baseline_time = baseline_result.metrics.as_ref().unwrap().average_time_ms;
    report_gen.set_baseline(baseline_result.clone());

    // Run optimization loop
    let best_result = optimizer::run_optimization_loop(
        &ctx,
        &schema,
        baseline_result.clone(),
        baseline_targets,
        &mut report_gen,
    )
    .await?;

    // Test parameter variations if applicable
    benchmark::test_parameter_variations(&ctx, &best_result).await;

    // Calculate summary
    let optimized_time = best_result.metrics.as_ref().unwrap().average_time_ms;
    let improvement_pct = ((baseline_time - optimized_time) / baseline_time) * 100.0;
    let speedup = baseline_time / optimized_time;

    let all_attempts: Vec<types::CandidateResult> = report_gen.attempts().to_vec();
    let successful_attempts = all_attempts.iter().filter(|a| a.is_valid).count();

    let summary = OptimizationSummary {
        baseline_time_ms: baseline_time,
        optimized_time_ms: optimized_time,
        improvement_pct,
        speedup,
        strategy_name: best_result.name.clone(),
        total_attempts: all_attempts.len(),
        successful_attempts,
    };

    // Generate markdown report
    let markdown_report = report_gen.to_markdown();

    info!("Optimization complete: {:.1}% improvement", improvement_pct);

    Ok(OptimizationResult {
        summary,
        best_result: best_result.clone(),
        baseline_result,
        all_attempts,
        schema,
        markdown_report,
        required_indexes: best_result.indexes.clone(),
        optimized_sql: best_result.sql.clone(),
    })
}

// Re-export commonly used items at the crate root
pub use benchmark::{benchmark_candidate, run_baseline, test_parameter_variations};
pub use config::{load_config, AppConfig};
pub use db::{check_hypothetical_utility, get_enriched_schema, get_checksum, get_query_plan};
pub use explain_parser::{diagnose_problems, generate_bottleneck_summary, parse_explain_text};
pub use llm::generate_candidates;
pub use optimizer::run_optimization_loop;
pub use report::{print_summary, ReportGenerator};
pub use types::{
    AppContext, BenchmarkMetrics, CandidateResult, ColumnStats, EnrichedSchema, FailureReason,
    ForeignKey, IndexStats, LlmCandidate, LlmProposal, OptimizationAttempt, OptimizationCategory,
    OptimizationHistory, OptimizationPhase, OptimizationStrategy, OptimizationType, ParsedPlan,
    PlanNode, PlanNodeType, ProblemDiagnosis, TableConstraint, TableSchema,
};
pub use utils::{clean_sql, extract_json, extract_tables_from_sql};
