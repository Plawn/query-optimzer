//! Core optimization engine implementation.

use anyhow::{anyhow, Result};
use async_openai::{config::AzureConfig, Client};
use chrono::Utc;
use sqlx::PgPool;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::benchmark::{benchmark_candidate, run_baseline};
use crate::config::AppConfig;
use crate::db::get_enriched_schema;
use crate::llm::generate_candidates;
use crate::report::ReportGenerator;
use crate::session::{Session, SessionId, SessionStatus, SessionStore};
use crate::types::{CandidateResult, OptimizationAttempt};

use super::progress::{OptimizationEngineResult, ProgressCallback};

/// Minimum improvement percentage to consider a result "better".
/// This avoids noise from timing variance.
const MIN_IMPROVEMENT_THRESHOLD: f64 = 2.0;

/// Result of a single optimization round.
#[derive(Debug, Clone)]
pub struct RoundResult {
    /// Round number (1-indexed).
    pub round: usize,
    /// Number of candidates tested in this round.
    pub candidates_tested: usize,
    /// Best result from this round (if any improvement was found).
    pub best_this_round: Option<CandidateResult>,
    /// Whether an improvement was found.
    pub improvement_found: bool,
}

/// The main optimization engine.
///
/// This struct provides the primary API for running optimizations.
/// It manages sessions, executes optimization rounds, and coordinates
/// between the database, LLM, and benchmarking components.
pub struct OptimizationEngine<S: SessionStore> {
    store: Arc<S>,
    pool: PgPool,
    llm_client: Client<AzureConfig>,
}

impl<S: SessionStore> OptimizationEngine<S> {
    /// Create a new optimization engine.
    pub fn new(store: S, pool: PgPool, llm_client: Client<AzureConfig>) -> Self {
        Self {
            store: Arc::new(store),
            pool,
            llm_client,
        }
    }

    /// Create a new optimization engine with an Arc-wrapped store.
    pub fn with_shared_store(store: Arc<S>, pool: PgPool, llm_client: Client<AzureConfig>) -> Self {
        Self {
            store,
            pool,
            llm_client,
        }
    }

    /// Get a reference to the session store.
    pub fn store(&self) -> &Arc<S> {
        &self.store
    }

    /// Get a reference to the database pool.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Start a new optimization session.
    ///
    /// This creates a new session, collects schema information, runs the baseline
    /// benchmark, and prepares the session for optimization rounds.
    pub async fn start(
        &self,
        config: AppConfig,
        progress: Option<Arc<dyn ProgressCallback>>,
    ) -> Result<SessionId> {
        let session_id = Uuid::new_v4().to_string();
        info!("Starting new optimization session: {}", session_id);

        // Create session
        let mut session = Session::new(session_id.clone(), config.clone());
        session.status = SessionStatus::Running;
        self.store.create(session.clone()).await?;

        // Collect schema
        info!("Collecting schema information...");
        let schema = get_enriched_schema(&self.pool, &config.query).await?;
        info!("Found {} relevant tables", schema.tables.len());

        // Run baseline
        info!("Running baseline benchmark...");
        let ctx = Arc::new(crate::types::AppContext {
            pool: self.pool.clone(),
            llm_client: self.llm_client.clone(),
            config: config.clone(),
        });

        let (baseline_result, baseline_targets) = run_baseline(&ctx).await?;
        let baseline_time = baseline_result.metrics.as_ref().unwrap().average_time_ms;
        info!("Baseline: {:.2}ms", baseline_time);

        // Update session state
        session.state.schema = Some(schema);
        session.state.baseline = Some(baseline_result.clone());
        session.state.baseline_targets = Some(baseline_targets);
        session.state.best_result = Some(baseline_result.clone());
        session.state.current_round = 0;
        session.updated_at = Utc::now();
        self.store.update(&session_id, session).await?;

        if let Some(p) = &progress {
            p.on_round_complete(0, &baseline_result);
        }

        Ok(session_id)
    }

    /// Run a single optimization round.
    ///
    /// Returns `RoundResult` with information about the round's progress.
    pub async fn run_round(
        &self,
        session_id: &SessionId,
        progress: Option<Arc<dyn ProgressCallback>>,
    ) -> Result<RoundResult> {
        let mut session = self
            .store
            .get(session_id)
            .await?
            .ok_or_else(|| anyhow!("Session not found: {}", session_id))?;

        if session.is_finished() {
            return Err(anyhow!("Session is already finished"));
        }

        let config = &session.config;
        let schema = session
            .state
            .schema
            .as_ref()
            .ok_or_else(|| anyhow!("Session has no schema"))?;
        let baseline_targets = session
            .state
            .baseline_targets
            .ok_or_else(|| anyhow!("Session has no baseline targets"))?;

        let mut best_result = session
            .state
            .best_result
            .clone()
            .ok_or_else(|| anyhow!("Session has no best result"))?;

        let baseline_time = session
            .state
            .baseline
            .as_ref()
            .and_then(|b| b.metrics.as_ref())
            .map(|m| m.average_time_ms)
            .ok_or_else(|| anyhow!("Session has no baseline metrics"))?;

        session.state.current_round += 1;
        let round = session.state.current_round;

        if round > config.max_rounds {
            session.status = SessionStatus::Completed;
            session.updated_at = Utc::now();
            self.store.update(session_id, session).await?;
            return Err(anyhow!("Max rounds reached"));
        }

        info!(
            "--- Round {}/{} [Phase: {:?}] ---",
            round, config.max_rounds, session.state.strategy.phase
        );

        if let Some(p) = &progress {
            p.on_round_start(round, config.max_rounds);
        }

        // Create context for LLM and benchmarking
        let ctx = Arc::new(crate::types::AppContext {
            pool: self.pool.clone(),
            llm_client: self.llm_client.clone(),
            config: config.clone(),
        });

        let parsed_plan = best_result
            .metrics
            .as_ref()
            .and_then(|m| m.parsed_plan.as_ref());

        // Generate candidates with retry
        let mut candidates = Vec::new();
        for retry in 0..3 {
            match generate_candidates(
                &ctx,
                schema,
                &best_result,
                &session.state.attempts,
                parsed_plan,
                &session.state.history,
                &session.state.strategy,
            )
            .await
            {
                Ok(c) if !c.is_empty() => {
                    candidates = c;
                    break;
                }
                Ok(_) => {
                    if retry < 2 {
                        warn!("No candidates generated, retrying ({}/3)...", retry + 1);
                    }
                }
                Err(e) => {
                    if retry < 2 {
                        warn!("LLM Error: {}, retrying ({}/3)...", e, retry + 1);
                    } else {
                        error!("LLM Error after 3 attempts: {}", e);
                    }
                }
            }
        }

        if candidates.is_empty() {
            warn!("No candidates generated after retries, skipping round");
            session.state.strategy.update(None);
            session.updated_at = Utc::now();
            self.store.update(session_id, session).await?;

            return Ok(RoundResult {
                round,
                candidates_tested: 0,
                best_this_round: None,
                improvement_found: false,
            });
        }

        let mut round_improvement: Option<f64> = None;
        let mut best_this_round: Option<CandidateResult> = None;
        let mut candidates_tested = 0;

        for cand in candidates {
            let attempt_id = session.state.attempts.len() + 1;
            info!("  Evaluating [{}]: {}", attempt_id, cand.name);

            let current_best_time = best_result.metrics.as_ref().unwrap().average_time_ms;
            let result = benchmark_candidate(
                &ctx,
                &cand,
                Some(baseline_targets),
                Some(current_best_time),
                attempt_id,
                None,
            )
            .await?;

            candidates_tested += 1;

            // Record in history
            if let Some(ref opt_type) = result.optimization_type {
                session.state.history.record(OptimizationAttempt {
                    optimization_type: opt_type.clone(),
                    description: cand.name.clone(),
                    improvement_pct: result.improvement_pct.unwrap_or(0.0),
                    success: result.is_valid && result.improvement_pct.unwrap_or(0.0) > 0.0,
                });
            }

            session.state.attempts.push(result.clone());

            if let Some(p) = &progress {
                p.on_candidate_tested(&result);
            }

            if result.is_valid {
                let m = result.metrics.as_ref().unwrap();
                let improvement_vs_baseline =
                    ((baseline_time - m.average_time_ms) / baseline_time) * 100.0;
                let improvement_vs_current =
                    ((current_best_time - m.average_time_ms) / current_best_time) * 100.0;

                if m.average_time_ms < current_best_time
                    && improvement_vs_current >= MIN_IMPROVEMENT_THRESHOLD
                {
                    info!(
                        "    NEW BEST: {:.2}ms ({:+.1}% vs baseline, {:+.1}% vs previous best)",
                        m.average_time_ms, improvement_vs_baseline, improvement_vs_current
                    );
                    best_result = result.clone();
                    best_this_round = Some(result);
                    round_improvement = Some(improvement_vs_baseline);
                } else if m.average_time_ms < current_best_time {
                    info!(
                        "    Marginal: {:.2}ms ({:+.1}% - below {}% threshold)",
                        m.average_time_ms, improvement_vs_current, MIN_IMPROVEMENT_THRESHOLD
                    );
                } else {
                    info!("    Slower: {:.2}ms", m.average_time_ms);
                }
            } else {
                warn!("    Failed: {}", result.failure_reason);
            }
        }

        // Update strategy
        let old_phase = session.state.strategy.phase.clone();
        session.state.strategy.update(round_improvement);

        if session.state.strategy.phase != old_phase {
            info!("Transitioning to phase: {:?}", session.state.strategy.phase);
            if let Some(p) = &progress {
                p.on_phase_transition(&session.state.strategy.phase);
            }
        }

        // Update session
        session.state.best_result = Some(best_result.clone());
        session.updated_at = Utc::now();

        if round >= config.max_rounds {
            session.status = SessionStatus::Completed;
        }

        self.store.update(session_id, session).await?;

        if let Some(p) = &progress {
            p.on_round_complete(round, &best_result);
        }

        Ok(RoundResult {
            round,
            candidates_tested,
            best_this_round,
            improvement_found: round_improvement.is_some(),
        })
    }

    /// Run all rounds until completion.
    ///
    /// This is a convenience method that runs `run_round` repeatedly until
    /// the session is complete or cancelled.
    pub async fn run_to_completion(
        &self,
        session_id: &SessionId,
        progress: Option<Arc<dyn ProgressCallback>>,
        cancel_token: Option<CancellationToken>,
    ) -> Result<OptimizationEngineResult> {
        loop {
            // Check for cancellation
            if let Some(ref token) = cancel_token {
                if token.is_cancelled() {
                    let mut session = self
                        .store
                        .get(session_id)
                        .await?
                        .ok_or_else(|| anyhow!("Session not found"))?;
                    session.status = SessionStatus::Cancelled;
                    session.updated_at = Utc::now();
                    self.store.update(session_id, session).await?;
                    return Err(anyhow!("Optimization cancelled"));
                }
            }

            match self.run_round(session_id, progress.clone()).await {
                Ok(_) => {
                    let session = self
                        .store
                        .get(session_id)
                        .await?
                        .ok_or_else(|| anyhow!("Session not found"))?;

                    if session.is_finished() {
                        return self.build_result(&session, progress).await;
                    }
                }
                Err(e) => {
                    let error_msg = e.to_string();
                    if error_msg.contains("Max rounds reached") {
                        let session = self
                            .store
                            .get(session_id)
                            .await?
                            .ok_or_else(|| anyhow!("Session not found"))?;
                        return self.build_result(&session, progress).await;
                    }
                    return Err(e);
                }
            }
        }
    }

    /// Build the final optimization result.
    async fn build_result(
        &self,
        session: &Session,
        progress: Option<Arc<dyn ProgressCallback>>,
    ) -> Result<OptimizationEngineResult> {
        let baseline = session
            .state
            .baseline
            .clone()
            .ok_or_else(|| anyhow!("No baseline"))?;
        let best = session
            .state
            .best_result
            .clone()
            .ok_or_else(|| anyhow!("No best result"))?;

        let baseline_time = baseline.metrics.as_ref().unwrap().average_time_ms;
        let best_time = best.metrics.as_ref().unwrap().average_time_ms;
        let improvement_pct = ((baseline_time - best_time) / baseline_time) * 100.0;

        let result = OptimizationEngineResult {
            baseline,
            best,
            total_rounds: session.state.current_round,
            total_candidates: session.state.attempts.len(),
            improvement_pct,
        };

        if let Some(p) = &progress {
            p.on_complete(&result);
        }

        Ok(result)
    }

    /// Get a session by ID.
    pub async fn get_session(&self, session_id: &SessionId) -> Result<Option<Session>> {
        self.store.get(session_id).await
    }

    /// Cancel an active session.
    pub async fn cancel(&self, session_id: &SessionId) -> Result<()> {
        let mut session = self
            .store
            .get(session_id)
            .await?
            .ok_or_else(|| anyhow!("Session not found: {}", session_id))?;

        if session.is_finished() {
            return Err(anyhow!("Session is already finished"));
        }

        session.status = SessionStatus::Cancelled;
        session.updated_at = Utc::now();
        self.store.update(session_id, session).await
    }

    /// Pause an active session.
    pub async fn pause(&self, session_id: &SessionId) -> Result<()> {
        let mut session = self
            .store
            .get(session_id)
            .await?
            .ok_or_else(|| anyhow!("Session not found: {}", session_id))?;

        if !matches!(session.status, SessionStatus::Running) {
            return Err(anyhow!("Session is not running"));
        }

        session.status = SessionStatus::Paused;
        session.updated_at = Utc::now();
        self.store.update(session_id, session).await
    }

    /// Resume a paused session.
    pub async fn resume(&self, session_id: &SessionId) -> Result<()> {
        let mut session = self
            .store
            .get(session_id)
            .await?
            .ok_or_else(|| anyhow!("Session not found: {}", session_id))?;

        if !session.can_resume() {
            return Err(anyhow!("Session cannot be resumed"));
        }

        session.status = SessionStatus::Running;
        session.updated_at = Utc::now();
        self.store.update(session_id, session).await
    }

    /// Generate a markdown report for a session.
    pub async fn generate_report(&self, session_id: &SessionId) -> Result<String> {
        let session = self
            .store
            .get(session_id)
            .await?
            .ok_or_else(|| anyhow!("Session not found: {}", session_id))?;

        let schema = session
            .state
            .schema
            .as_ref()
            .ok_or_else(|| anyhow!("Session has no schema"))?;

        let mut report = ReportGenerator::new(schema.to_llm_context());

        if let Some(baseline) = &session.state.baseline {
            report.set_baseline(baseline.clone());
        }

        for attempt in &session.state.attempts {
            report.add_attempt(attempt.clone());
        }

        Ok(report.to_markdown())
    }
}
