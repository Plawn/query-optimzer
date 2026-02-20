use anyhow::{anyhow, Result};
use chrono::Utc;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::domain::{Domain, RoundContext};
use crate::history::HistoryEntry;
use crate::progress::{EngineResult, ProgressCallback};
use crate::session::{Session, SessionId, SessionStatus, SessionStore};

/// Result of a single optimization round.
#[derive(Debug, Clone)]
pub struct RoundResult {
    pub round: usize,
    pub candidates_tested: usize,
    pub improvement_found: bool,
    pub finished: bool,
    /// If the domain signalled early stop, this contains the reason.
    pub stop_reason: Option<String>,
}

/// The main generic optimization engine, parameterized by Domain and SessionStore.
pub struct OptimizationEngine<D: Domain, S: SessionStore<D>> {
    domain: Arc<D>,
    store: Arc<S>,
}

impl<D: Domain, S: SessionStore<D>> OptimizationEngine<D, S> {
    pub fn new(domain: D, store: S) -> Self {
        Self {
            domain: Arc::new(domain),
            store: Arc::new(store),
        }
    }

    pub fn with_shared(domain: Arc<D>, store: Arc<S>) -> Self {
        Self { domain, store }
    }

    pub fn domain(&self) -> &Arc<D> {
        &self.domain
    }

    pub fn store(&self) -> &Arc<S> {
        &self.store
    }

    /// Start a new optimization session.
    ///
    /// Initializes domain state and runs baseline evaluation.
    pub async fn start(
        &self,
        config: D::Config,
        progress: Option<Arc<dyn ProgressCallback<D>>>,
    ) -> Result<SessionId> {
        let session_id = Uuid::new_v4().to_string();
        info!("Starting new optimization session: {}", session_id);

        let initial_phase = self.domain.initial_phase();
        let mut session = Session::<D>::new(session_id.clone(), config.clone(), initial_phase);
        session.status = SessionStatus::Running;
        self.store.create(session.clone()).await?;

        // Initialize domain and get baseline
        info!("Initializing domain...");
        let (domain_state, baseline_result) = self.domain.initialize(&config).await?;

        let baseline_metric = baseline_result
            .metrics
            .as_ref()
            .map(|m| D::primary_metric(m))
            .ok_or_else(|| anyhow!("Baseline has no metrics"))?;
        info!("Baseline metric: {:.2}", baseline_metric);

        // Update session state
        session.state.domain_state = domain_state;
        session.state.best_result = Some(baseline_result.clone());
        session.state.current_round = 0;
        session.updated_at = Utc::now();

        if let Some(p) = &progress {
            p.on_round_complete(0, &baseline_result);
        }

        session.state.baseline = Some(baseline_result);
        self.store.update(&session_id, session).await?;

        Ok(session_id)
    }

    /// Run a single optimization round.
    pub async fn run_round(
        &self,
        session_id: &SessionId,
        progress: Option<Arc<dyn ProgressCallback<D>>>,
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
        let max_rounds = self.domain.max_rounds(config);
        let min_threshold = self.domain.min_improvement_threshold(config);

        let mut best_result = session
            .state
            .best_result
            .clone()
            .ok_or_else(|| anyhow!("Session has no best result"))?;

        let baseline_metric = session
            .state
            .baseline
            .as_ref()
            .and_then(|b| b.metrics.as_ref())
            .map(|m| D::primary_metric(m))
            .ok_or_else(|| anyhow!("Session has no baseline metrics"))?;

        session.state.current_round += 1;
        let round = session.state.current_round;

        if round > max_rounds {
            session.status = SessionStatus::Completed;
            session.updated_at = Utc::now();
            self.store.update(session_id, session).await?;
            return Ok(RoundResult {
                round: round - 1,
                candidates_tested: 0,
                improvement_found: false,
                finished: true,
                stop_reason: None,
            });
        }

        info!(
            "--- Round {}/{} [Phase: {:?}] ---",
            round, max_rounds, session.state.strategy.phase
        );

        if let Some(p) = &progress {
            p.on_round_start(round, max_rounds);
        }

        // Build round context
        let round_ctx = RoundContext {
            config: &session.config,
            state: &session.state.domain_state,
            current_best: &best_result,
            history: &session.state.history,
            strategy: &session.state.strategy,
            previous_attempts: &session.state.attempts,
            round,
        };

        // Check domain-level convergence before generating candidates
        if let Some(reason) = self.domain.should_stop(&round_ctx) {
            info!("Domain signalled early stop: {}", reason);
            session.status = SessionStatus::Completed;
            session.updated_at = Utc::now();
            self.store.update(session_id, session).await?;
            return Ok(RoundResult {
                round,
                candidates_tested: 0,
                improvement_found: false,
                finished: true,
                stop_reason: Some(reason),
            });
        }

        // Generate candidates with retry
        let retries = self.domain.generation_retries();
        let mut candidates = Vec::new();
        for retry in 0..retries {
            match self.domain.generate_candidates(&round_ctx).await {
                Ok(c) if !c.is_empty() => {
                    candidates = c;
                    break;
                }
                Ok(_) => {
                    if retry < retries - 1 {
                        warn!("No candidates generated, retrying ({}/{})...", retry + 1, retries);
                    }
                }
                Err(e) => {
                    if retry < retries - 1 {
                        warn!("Generation error: {}, retrying ({}/{})...", e, retry + 1, retries);
                    } else {
                        error!("Generation error after {} attempts: {}", retries, e);
                    }
                }
            }
        }

        if candidates.is_empty() {
            warn!("No candidates generated after retries, skipping round");
            let domain = self.domain.clone();
            session.state.strategy.update(
                None,
                self.domain.phase_transition_threshold(),
                |p| domain.next_phase(p),
            );
            session.updated_at = Utc::now();
            self.store.update(session_id, session).await?;

            return Ok(RoundResult {
                round,
                candidates_tested: 0,
                improvement_found: false,
                finished: false,
                stop_reason: None,
            });
        }

        let mut round_improvement: Option<f64> = None;
        let mut candidates_tested = 0;

        let current_best_metric = best_result
            .metrics
            .as_ref()
            .map(|m| D::primary_metric(m))
            .unwrap_or(f64::MAX);

        for cand in candidates {
            let attempt_id = session.state.attempts.len() + 1;
            let (cand_name, _) = D::candidate_info(&cand);
            info!("  Evaluating [{}]: {}", attempt_id, cand_name);

            let result = self
                .domain
                .evaluate(
                    &session.config,
                    &session.state.domain_state,
                    &cand,
                    current_best_metric,
                    attempt_id,
                )
                .await?;

            candidates_tested += 1;

            // Record in history (use result.category which is normalized by the domain)
            if let Some(ref cat) = result.category {
                session.state.history.record(HistoryEntry {
                    category: cat.clone(),
                    description: cand_name.clone(),
                    improvement_pct: result.improvement_pct.unwrap_or(0.0),
                    success: result.is_valid && result.improvement_pct.unwrap_or(0.0) > 0.0,
                });
            }

            if let Some(p) = &progress {
                p.on_candidate_evaluated(&result);
            }

            if result.is_valid {
                if let Some(ref m) = result.metrics {
                    let candidate_metric = D::primary_metric(m);
                    let improvement_vs_baseline =
                        ((baseline_metric - candidate_metric) / baseline_metric) * 100.0;
                    let improvement_vs_current =
                        ((current_best_metric - candidate_metric) / current_best_metric) * 100.0;

                    if candidate_metric < current_best_metric
                        && improvement_vs_current >= min_threshold
                    {
                        info!(
                            "    NEW BEST: {:.2} ({:+.1}% vs baseline, {:+.1}% vs previous best)",
                            candidate_metric, improvement_vs_baseline, improvement_vs_current
                        );
                        best_result = result.clone();
                        round_improvement = Some(improvement_vs_baseline);
                    } else if candidate_metric < current_best_metric {
                        info!(
                            "    Marginal: {:.2} ({:+.1}% - below {}% threshold)",
                            candidate_metric, improvement_vs_current, min_threshold
                        );
                    } else {
                        info!("    Worse: {:.2}", candidate_metric);
                    }
                }
            } else {
                warn!("    Failed: {}", result.failure_reason);
            }

            session.state.attempts.push(result);
        }

        // Update strategy
        let old_phase = session.state.strategy.phase.clone();
        let domain = self.domain.clone();
        let transitioned = session.state.strategy.update(
            round_improvement,
            self.domain.phase_transition_threshold(),
            |p| domain.next_phase(p),
        );

        if transitioned {
            info!(
                "Transitioning from {:?} to {:?}",
                old_phase, session.state.strategy.phase
            );
            if let Some(p) = &progress {
                p.on_phase_transition(&session.state.strategy.phase);
            }
        }

        // Update session
        let finished = round >= max_rounds;
        if finished {
            session.status = SessionStatus::Completed;
        }

        if let Some(p) = &progress {
            p.on_round_complete(round, &best_result);
        }

        session.state.best_result = Some(best_result);
        session.updated_at = Utc::now();
        self.store.update(session_id, session).await?;

        Ok(RoundResult {
            round,
            candidates_tested,
            improvement_found: round_improvement.is_some(),
            finished,
            stop_reason: None,
        })
    }

    /// Run all rounds until completion.
    pub async fn run_to_completion(
        &self,
        session_id: &SessionId,
        progress: Option<Arc<dyn ProgressCallback<D>>>,
        cancel_token: Option<CancellationToken>,
    ) -> Result<EngineResult<D>> {
        loop {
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

            let round_result = self.run_round(session_id, progress.clone()).await?;

            if round_result.finished {
                let session = self
                    .store
                    .get(session_id)
                    .await?
                    .ok_or_else(|| anyhow!("Session not found"))?;
                return self.build_result(session, progress).await;
            }
        }
    }

    async fn build_result(
        &self,
        session: Session<D>,
        progress: Option<Arc<dyn ProgressCallback<D>>>,
    ) -> Result<EngineResult<D>> {
        let baseline = session
            .state
            .baseline
            .ok_or_else(|| anyhow!("No baseline"))?;
        let best = session
            .state
            .best_result
            .ok_or_else(|| anyhow!("No best result"))?;

        let baseline_metric = D::primary_metric(baseline.metrics.as_ref().unwrap());
        let best_metric = D::primary_metric(best.metrics.as_ref().unwrap());
        let improvement_pct = ((baseline_metric - best_metric) / baseline_metric) * 100.0;

        let result = EngineResult {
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
    pub async fn get_session(&self, session_id: &SessionId) -> Result<Option<Session<D>>> {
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

    /// Generate a report for a session.
    pub async fn generate_report(&self, session_id: &SessionId) -> Result<String> {
        let session = self
            .store
            .get(session_id)
            .await?
            .ok_or_else(|| anyhow!("Session not found: {}", session_id))?;

        let baseline = session
            .state
            .baseline
            .as_ref()
            .ok_or_else(|| anyhow!("Session has no baseline"))?;

        let best = session
            .state
            .best_result
            .as_ref()
            .ok_or_else(|| anyhow!("Session has no best result"))?;

        self.domain.generate_report(
            &session.config,
            &session.state.domain_state,
            baseline,
            best,
            &session.state.attempts,
        )
    }
}
