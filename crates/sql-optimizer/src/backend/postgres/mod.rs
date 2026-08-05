pub mod benchmark;
pub mod db;
pub mod explain;
pub mod prompts;
pub mod types;

use anyhow::Result;
use async_trait::async_trait;
use optimization_framework::EvalResult;

use crate::backend::DatabaseBackend;
use crate::config::SqlConfig;
use crate::types::{LlmCandidate, ProblemDiagnosis, SqlMetrics, SqlPhase};

pub use types::{
    ColumnStats, EnrichedSchema, ForeignKey, IndexStats, ParsedPlan, PlanNode, PlanNodeType,
    TableConstraint, TableSchema,
};

/// PostgreSQL backend implementation.
pub struct PostgresBackend;

#[async_trait]
impl DatabaseBackend for PostgresBackend {
    type Pool = sqlx::PgPool;
    type SchemaInfo = EnrichedSchema;
    type PlanRepr = ParsedPlan;

    fn backend_name() -> &'static str {
        "postgres"
    }

    async fn get_schema(pool: &Self::Pool, query: &str) -> Result<Self::SchemaInfo> {
        db::get_enriched_schema(pool, query).await
    }

    fn schema_to_llm_context(schema: &Self::SchemaInfo) -> String {
        schema.to_llm_context()
    }

    async fn run_baseline(
        pool: &Self::Pool,
        config: &SqlConfig,
    ) -> Result<(EvalResult<SqlMetrics<Self::PlanRepr>>, (i64, i64))> {
        benchmark::run_baseline(pool, config).await
    }

    async fn benchmark_candidate(
        pool: &Self::Pool,
        config: &SqlConfig,
        candidate: &LlmCandidate,
        baseline_targets: Option<(i64, i64)>,
        baseline_time: Option<f64>,
        attempt_id: usize,
    ) -> Result<EvalResult<SqlMetrics<Self::PlanRepr>>> {
        benchmark::benchmark_candidate(
            pool,
            config,
            candidate,
            baseline_targets,
            baseline_time,
            attempt_id,
        )
        .await
    }

    fn parse_explain(raw: &str) -> Self::PlanRepr {
        explain::parse_explain_text(raw)
    }

    fn diagnose_problems(plan: &Self::PlanRepr) -> Vec<ProblemDiagnosis> {
        explain::diagnose_problems(plan)
    }

    fn bottleneck_summary(plan: &Self::PlanRepr) -> String {
        explain::generate_bottleneck_summary(plan)
    }

    fn expert_role() -> &'static str {
        prompts::EXPERT_ROLE
    }

    fn few_shot_examples() -> &'static str {
        prompts::FEW_SHOT_EXAMPLES
    }

    fn phase_guidance(phase: &SqlPhase) -> &'static str {
        prompts::phase_guidance(phase)
    }

    fn optimization_type_list() -> &'static str {
        prompts::OPTIMIZATION_TYPE_LIST
    }
}
