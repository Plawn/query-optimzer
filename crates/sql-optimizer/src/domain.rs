use anyhow::Result;
use async_openai::{Client, config::AzureConfig};
use async_trait::async_trait;
use optimization_framework::{Domain, EvalResult, RoundContext};
use tracing::info;

use crate::backend::DatabaseBackend;
use crate::config::SqlConfig;
use crate::report::ReportGenerator;
use crate::types::{LlmCandidate, SqlMetrics, SqlPhase, SqlState};

/// SQL optimization domain, generic over the database backend.
pub struct SqlDomain<B: DatabaseBackend> {
    pool: B::Pool,
    llm_client: Client<AzureConfig>,
}

impl<B: DatabaseBackend> SqlDomain<B> {
    pub fn new(pool: B::Pool, llm_client: Client<AzureConfig>) -> Self {
        Self { pool, llm_client }
    }

    pub fn pool(&self) -> &B::Pool {
        &self.pool
    }
}

#[async_trait]
impl<B: DatabaseBackend> Domain for SqlDomain<B> {
    type Config = SqlConfig;
    type State = SqlState<B>;
    type Candidate = LlmCandidate;
    type Metrics = SqlMetrics<B::PlanRepr>;
    type Phase = SqlPhase;

    async fn initialize(
        &self,
        config: &SqlConfig,
    ) -> Result<(SqlState<B>, EvalResult<SqlMetrics<B::PlanRepr>>)> {
        info!("Collecting schema information ({})...", B::backend_name());
        let schema = B::get_schema(&self.pool, &config.query).await?;
        info!("Schema collected");

        info!("Running baseline benchmark...");
        let (baseline_result, baseline_targets) = B::run_baseline(&self.pool, config).await?;
        let baseline_time = baseline_result.metrics.as_ref().unwrap().average_time_ms;
        info!("Baseline: {:.2}ms", baseline_time);

        let state = SqlState {
            schema: Some(schema),
            baseline_targets: Some(baseline_targets),
        };

        Ok((state, baseline_result))
    }

    async fn generate_candidates(&self, ctx: &RoundContext<'_, Self>) -> Result<Vec<LlmCandidate>> {
        let schema = ctx
            .state
            .schema
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No schema available"))?;

        let parsed_plan = ctx
            .current_best
            .metrics
            .as_ref()
            .and_then(|m| m.parsed_plan.as_ref());

        let mut phase_guidance = B::phase_guidance(&ctx.strategy.phase).to_string();
        if let crate::config::BackendConfig::ClickHouse(ch) = &ctx.config.backend {
            if !ch.allow_ddl {
                phase_guidance.push_str(
                    " DDL is disabled by configuration. Propose query rewrites only and leave indexes empty.",
                );
            } else {
                if !ch.use_projections {
                    phase_guidance.push_str(" Do not propose projections.");
                }
                if !ch.use_materialized_views {
                    phase_guidance.push_str(" Do not propose materialized views.");
                }
            }
        }

        crate::llm::generate_candidates::<B>(
            &self.llm_client,
            schema,
            ctx.current_best,
            ctx.previous_attempts,
            parsed_plan,
            ctx.history,
            &phase_guidance,
        )
        .await
    }

    async fn evaluate(
        &self,
        config: &SqlConfig,
        state: &SqlState<B>,
        candidate: &LlmCandidate,
        baseline_metric: f64,
        attempt_id: usize,
    ) -> Result<EvalResult<SqlMetrics<B::PlanRepr>>> {
        B::benchmark_candidate(
            &self.pool,
            config,
            candidate,
            state.baseline_targets,
            Some(baseline_metric),
            attempt_id,
        )
        .await
    }

    fn generate_report(
        &self,
        _config: &SqlConfig,
        state: &SqlState<B>,
        baseline: &EvalResult<SqlMetrics<B::PlanRepr>>,
        _best: &EvalResult<SqlMetrics<B::PlanRepr>>,
        attempts: &[EvalResult<SqlMetrics<B::PlanRepr>>],
    ) -> Result<String> {
        let schema = state
            .schema
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No schema available"))?;

        let schema_context = B::schema_to_llm_context(schema);
        let mut report = ReportGenerator::new(schema_context);

        let baseline_metrics = baseline.metrics.as_ref().unwrap();
        report.set_baseline(
            baseline.clone(),
            &baseline_metrics.sql,
            &baseline_metrics.indexes,
        );

        for attempt in attempts {
            if let Some(m) = &attempt.metrics {
                report.add_attempt(attempt.clone(), &m.sql, &m.indexes);
            } else {
                report.add_attempt(attempt.clone(), "", &[]);
            }
        }

        Ok(report.to_markdown())
    }

    fn primary_metric(metrics: &SqlMetrics<B::PlanRepr>) -> f64 {
        metrics.average_time_ms
    }

    fn initial_phase(&self) -> SqlPhase {
        SqlPhase::IndexFocused
    }

    fn next_phase(&self, current: &SqlPhase) -> Option<SqlPhase> {
        match current {
            SqlPhase::IndexFocused => Some(SqlPhase::QueryRewrite),
            SqlPhase::QueryRewrite => Some(SqlPhase::Combined),
            SqlPhase::Combined => Some(SqlPhase::Aggressive),
            SqlPhase::Aggressive => None,
        }
    }

    fn max_rounds(&self, config: &SqlConfig) -> usize {
        config.max_rounds
    }

    fn min_improvement_threshold(&self, config: &SqlConfig) -> f64 {
        config.min_improvement_threshold
    }

    fn candidate_info(candidate: &LlmCandidate) -> (String, Option<String>) {
        (candidate.name.clone(), candidate.optimization_type.clone())
    }
}
