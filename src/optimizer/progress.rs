//! Progress callback traits for observing optimization progress.

use crate::types::{CandidateResult, OptimizationPhase};

/// Trait for receiving progress updates during optimization.
///
/// Implement this trait to receive callbacks as the optimization progresses.
/// Useful for updating UIs, logging, or sending notifications.
pub trait ProgressCallback: Send + Sync {
    /// Called when a new optimization round starts.
    fn on_round_start(&self, round: usize, total: usize);

    /// Called when a candidate has been tested.
    fn on_candidate_tested(&self, candidate: &CandidateResult);

    /// Called when a round completes.
    fn on_round_complete(&self, round: usize, best: &CandidateResult);

    /// Called when the optimization phase transitions.
    fn on_phase_transition(&self, new_phase: &OptimizationPhase);

    /// Called when optimization completes.
    fn on_complete(&self, result: &OptimizationEngineResult);
}

/// Result of an optimization run.
#[derive(Debug, Clone)]
pub struct OptimizationEngineResult {
    /// The baseline result.
    pub baseline: CandidateResult,
    /// The best optimization found.
    pub best: CandidateResult,
    /// Total number of rounds executed.
    pub total_rounds: usize,
    /// Total number of candidates tested.
    pub total_candidates: usize,
    /// Improvement percentage achieved.
    pub improvement_pct: f64,
}

/// A no-op progress callback that does nothing.
///
/// Use this when you don't need progress updates.
pub struct NoopProgress;

impl ProgressCallback for NoopProgress {
    fn on_round_start(&self, _round: usize, _total: usize) {}
    fn on_candidate_tested(&self, _candidate: &CandidateResult) {}
    fn on_round_complete(&self, _round: usize, _best: &CandidateResult) {}
    fn on_phase_transition(&self, _new_phase: &OptimizationPhase) {}
    fn on_complete(&self, _result: &OptimizationEngineResult) {}
}

/// Console progress reporter that logs updates via `tracing::info!`.
///
/// This is the default progress callback for CLI usage.
pub struct ConsoleProgress;

impl ProgressCallback for ConsoleProgress {
    fn on_round_start(&self, round: usize, total: usize) {
        tracing::info!("Starting round {}/{}", round, total);
    }

    fn on_candidate_tested(&self, candidate: &CandidateResult) {
        if candidate.is_valid {
            if let Some(improvement) = candidate.improvement_pct {
                tracing::info!(
                    "  Candidate '{}': {:.2}ms ({:+.1}%)",
                    candidate.name,
                    candidate.metrics.as_ref().unwrap().average_time_ms,
                    improvement
                );
            }
        } else {
            tracing::info!(
                "  Candidate '{}': FAILED - {}",
                candidate.name,
                candidate.failure_reason
            );
        }
    }

    fn on_round_complete(&self, round: usize, best: &CandidateResult) {
        tracing::info!(
            "Round {} complete. Best: {} ({:.2}ms)",
            round,
            best.name,
            best.metrics.as_ref().unwrap().average_time_ms
        );
    }

    fn on_phase_transition(&self, new_phase: &OptimizationPhase) {
        tracing::info!("Phase transition: {:?}", new_phase);
    }

    fn on_complete(&self, result: &OptimizationEngineResult) {
        tracing::info!(
            "Optimization complete! {:.1}% improvement ({} candidates tested)",
            result.improvement_pct,
            result.total_candidates
        );
    }
}
