use anyhow::Result;
use async_trait::async_trait;
use serde::{de::DeserializeOwned, Serialize};
use std::fmt::Debug;

use crate::history::OptimizationHistory;
use crate::strategy::Strategy;
use crate::types::EvalResult;

/// Context provided to `generate_candidates` for each round.
pub struct RoundContext<'a, D: Domain + ?Sized> {
    pub config: &'a D::Config,
    pub state: &'a D::State,
    pub current_best: &'a EvalResult<D::Metrics>,
    pub history: &'a OptimizationHistory,
    pub strategy: &'a Strategy<D::Phase>,
    pub previous_attempts: &'a [EvalResult<D::Metrics>],
    pub round: usize,
}

/// The core Domain trait that defines an optimization domain.
///
/// Implement this trait to create a new optimization domain (SQL, prompt, code, etc.).
/// The associated types provide full type safety while keeping the engine generic.
#[async_trait]
pub trait Domain: Send + Sync + 'static {
    /// Configuration for this domain (e.g., SqlConfig, PromptConfig).
    type Config: Clone + Serialize + DeserializeOwned + Send + Sync + Debug;

    /// Persistent state across rounds (e.g., enriched schema, profiling data).
    type State: Clone + Serialize + DeserializeOwned + Send + Sync + Debug + Default;

    /// A candidate proposed by the generator (e.g., LlmCandidate).
    type Candidate: Clone + Serialize + DeserializeOwned + Send + Sync + Debug;

    /// Benchmark/evaluation metrics (e.g., BenchmarkMetrics).
    type Metrics: Clone + Serialize + DeserializeOwned + Send + Sync + Debug;

    /// Optimization phases (e.g., IndexFocused, QueryRewrite).
    type Phase: Clone + Serialize + DeserializeOwned + Send + Sync + Debug + PartialEq;

    // --- Lifecycle ---

    /// Initialize domain state and compute baseline evaluation.
    async fn initialize(
        &self,
        config: &Self::Config,
    ) -> Result<(Self::State, EvalResult<Self::Metrics>)>;

    /// Generate candidates for a round.
    async fn generate_candidates(
        &self,
        ctx: &RoundContext<'_, Self>,
    ) -> Result<Vec<Self::Candidate>>;

    /// Evaluate a single candidate.
    async fn evaluate(
        &self,
        config: &Self::Config,
        state: &Self::State,
        candidate: &Self::Candidate,
        baseline_metric: f64,
        attempt_id: usize,
    ) -> Result<EvalResult<Self::Metrics>>;

    /// Generate a report from the session data.
    fn generate_report(
        &self,
        config: &Self::Config,
        state: &Self::State,
        baseline: &EvalResult<Self::Metrics>,
        best: &EvalResult<Self::Metrics>,
        attempts: &[EvalResult<Self::Metrics>],
    ) -> Result<String>;

    // --- Metrics ---

    /// Extract the primary metric (lower = better) for comparison.
    fn primary_metric(metrics: &Self::Metrics) -> f64;

    // --- Phases ---

    fn initial_phase(&self) -> Self::Phase;
    fn next_phase(&self, current: &Self::Phase) -> Option<Self::Phase>;

    // --- Config ---

    fn max_rounds(&self, config: &Self::Config) -> usize;
    fn min_improvement_threshold(&self, config: &Self::Config) -> f64;

    fn generation_retries(&self) -> usize {
        3
    }

    fn phase_transition_threshold(&self) -> usize {
        2
    }

    /// Check whether the optimization has converged and should stop early.
    ///
    /// Called by the engine at the start of each round, before generating candidates.
    /// Return `Some("reason")` to stop, `None` to continue.
    ///
    /// The default implementation never stops early (relies on max_rounds).
    /// Domains can override this to implement convergence detection, e.g.:
    /// - Quality score reached a "good enough" threshold
    /// - Scores are stagnating (oscillating within noise)
    /// - Only low-priority issues remain
    fn should_stop(&self, _ctx: &RoundContext<'_, Self>) -> Option<String> {
        None
    }

    /// Extract name and category from a candidate for history tracking.
    fn candidate_info(candidate: &Self::Candidate) -> (String, Option<String>);
}
