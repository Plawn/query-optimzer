#[cfg(feature = "clickhouse")]
pub mod clickhouse;
#[cfg(feature = "postgres")]
pub mod postgres;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Serialize, de::DeserializeOwned};
use std::fmt::Debug;

use crate::config::SqlConfig;
use crate::types::{LlmCandidate, ProblemDiagnosis, SqlMetrics, SqlPhase};
use optimization_framework::EvalResult;

/// Trait abstracting database-specific operations.
///
/// Each backend (PostgreSQL, ClickHouse, etc.) implements this trait
/// to provide schema introspection, benchmarking, EXPLAIN parsing,
/// and LLM prompt customization.
#[async_trait]
pub trait DatabaseBackend: Send + Sync + 'static {
    /// Connection pool / client type for this backend.
    type Pool: Clone + Send + Sync + 'static;

    /// Schema representation — each backend defines its own structure.
    type SchemaInfo: Clone + Serialize + DeserializeOwned + Send + Sync + Debug + Default;

    /// Parsed execution plan — each backend has its own EXPLAIN format.
    type PlanRepr: Clone + Serialize + DeserializeOwned + Send + Sync + Debug;

    /// Human-readable backend name.
    fn backend_name() -> &'static str;

    // --- Schema introspection ---

    /// Collect schema information for all tables referenced by the query.
    async fn get_schema(pool: &Self::Pool, query: &str) -> Result<Self::SchemaInfo>;

    /// Convert schema info into a text context for LLM prompts.
    fn schema_to_llm_context(schema: &Self::SchemaInfo) -> String;

    // --- Benchmarking ---

    /// Run the baseline benchmark on the original query.
    async fn run_baseline(
        pool: &Self::Pool,
        config: &SqlConfig,
    ) -> Result<(EvalResult<SqlMetrics<Self::PlanRepr>>, (i64, i64))>;

    /// Benchmark a candidate optimization.
    async fn benchmark_candidate(
        pool: &Self::Pool,
        config: &SqlConfig,
        candidate: &LlmCandidate,
        baseline_targets: Option<(i64, i64)>,
        baseline_time: Option<f64>,
        attempt_id: usize,
    ) -> Result<EvalResult<SqlMetrics<Self::PlanRepr>>>;

    // --- EXPLAIN parsing ---

    /// Parse raw EXPLAIN output into a structured plan.
    fn parse_explain(raw: &str) -> Self::PlanRepr;

    /// Diagnose performance problems from a parsed plan.
    fn diagnose_problems(plan: &Self::PlanRepr) -> Vec<ProblemDiagnosis>;

    /// Generate a human-readable bottleneck summary from a parsed plan.
    fn bottleneck_summary(plan: &Self::PlanRepr) -> String;

    // --- LLM prompt customization ---

    /// Expert role description for system prompt.
    fn expert_role() -> &'static str;

    /// Few-shot examples for the LLM.
    fn few_shot_examples() -> &'static str;

    /// Phase-specific guidance text.
    fn phase_guidance(phase: &SqlPhase) -> &'static str;

    /// List of valid optimization types for this backend.
    fn optimization_type_list() -> &'static str;
}
