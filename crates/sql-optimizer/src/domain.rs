use anyhow::Result;
use async_openai::{config::AzureConfig, Client};
use async_trait::async_trait;
use optimization_framework::{Domain, EvalResult, RoundContext};
use sqlx::PgPool;
use std::sync::Arc;
use tracing::info;

use crate::benchmark::{benchmark_candidate, run_baseline};
use crate::config::SqlConfig;
use crate::db::get_enriched_schema;
use crate::report::ReportGenerator;
use crate::types::{LlmCandidate, SqlContext, SqlMetrics, SqlPhase, SqlState};

/// SQL optimization domain implementing the generic Domain trait.
pub struct SqlDomain {
    pool: PgPool,
    llm_client: Client<AzureConfig>,
}

impl SqlDomain {
    pub fn new(pool: PgPool, llm_client: Client<AzureConfig>) -> Self {
        Self { pool, llm_client }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    fn make_context(&self, config: &SqlConfig) -> Arc<SqlContext> {
        Arc::new(SqlContext {
            pool: self.pool.clone(),
            llm_client: self.llm_client.clone(),
            config: config.clone(),
        })
    }
}

#[async_trait]
impl Domain for SqlDomain {
    type Config = SqlConfig;
    type State = SqlState;
    type Candidate = LlmCandidate;
    type Metrics = SqlMetrics;
    type Phase = SqlPhase;

    async fn initialize(
        &self,
        config: &SqlConfig,
    ) -> Result<(SqlState, EvalResult<SqlMetrics>)> {
        info!("Collecting schema information...");
        let schema = get_enriched_schema(&self.pool, &config.query).await?;
        info!("Found {} relevant tables", schema.tables.len());

        info!("Running baseline benchmark...");
        let ctx = self.make_context(config);
        let (baseline_result, baseline_targets) = run_baseline(&ctx).await?;
        let baseline_time = baseline_result.metrics.as_ref().unwrap().average_time_ms;
        info!("Baseline: {:.2}ms", baseline_time);

        let state = SqlState {
            schema: Some(schema),
            baseline_targets: Some(baseline_targets),
        };

        Ok((state, baseline_result))
    }

    async fn generate_candidates(
        &self,
        ctx: &RoundContext<'_, Self>,
    ) -> Result<Vec<LlmCandidate>> {
        let sql_ctx = self.make_context(ctx.config);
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

        let phase_guidance = ctx.strategy.phase.get_phase_guidance();

        crate::llm::generate_candidates(
            &sql_ctx,
            schema,
            ctx.current_best,
            ctx.previous_attempts,
            parsed_plan,
            ctx.history,
            phase_guidance,
        )
        .await
    }

    async fn evaluate(
        &self,
        config: &SqlConfig,
        state: &SqlState,
        candidate: &LlmCandidate,
        baseline_metric: f64,
        attempt_id: usize,
    ) -> Result<EvalResult<SqlMetrics>> {
        let ctx = self.make_context(config);
        benchmark_candidate(
            &ctx,
            candidate,
            state.baseline_targets,
            Some(baseline_metric),
            attempt_id,
            None,
        )
        .await
    }

    fn generate_report(
        &self,
        _config: &SqlConfig,
        state: &SqlState,
        baseline: &EvalResult<SqlMetrics>,
        _best: &EvalResult<SqlMetrics>,
        attempts: &[EvalResult<SqlMetrics>],
    ) -> Result<String> {
        let schema = state
            .schema
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No schema available"))?;

        let mut report = ReportGenerator::new(schema.to_llm_context());

        let baseline_metrics = baseline.metrics.as_ref().unwrap();
        report.set_baseline(baseline.clone(), &baseline_metrics.sql, &baseline_metrics.indexes);

        for attempt in attempts {
            if let Some(m) = &attempt.metrics {
                report.add_attempt(attempt.clone(), &m.sql, &m.indexes);
            } else {
                report.add_attempt(attempt.clone(), "", &[]);
            }
        }

        Ok(report.to_markdown())
    }

    fn primary_metric(metrics: &SqlMetrics) -> f64 {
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
        (
            candidate.name.clone(),
            candidate.optimization_type.clone(),
        )
    }
}
