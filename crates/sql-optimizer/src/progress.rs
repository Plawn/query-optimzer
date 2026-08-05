use optimization_framework::{EngineResult, EvalResult, ProgressCallback};

use crate::backend::DatabaseBackend;
use crate::domain::SqlDomain;
use crate::types::{SqlMetrics, SqlPhase};

/// Console progress reporter that logs updates via `tracing::info!`.
pub struct ConsoleProgress;

impl<B: DatabaseBackend> ProgressCallback<SqlDomain<B>> for ConsoleProgress {
    fn on_round_start(&self, round: usize, total: usize) {
        tracing::info!("Starting round {}/{}", round, total);
    }

    fn on_candidate_evaluated(&self, result: &EvalResult<SqlMetrics<B::PlanRepr>>) {
        if result.is_valid {
            if let Some(improvement) = result.improvement_pct {
                tracing::info!(
                    "  Candidate '{}': {:.2}ms ({:+.1}%)",
                    result.name,
                    result.metrics.as_ref().unwrap().average_time_ms,
                    improvement
                );
            }
        } else {
            tracing::info!(
                "  Candidate '{}': FAILED - {}",
                result.name,
                result.failure_reason
            );
        }
    }

    fn on_round_complete(&self, round: usize, best: &EvalResult<SqlMetrics<B::PlanRepr>>) {
        tracing::info!(
            "Round {} complete. Best: {} ({:.2}ms)",
            round,
            best.name,
            best.metrics.as_ref().unwrap().average_time_ms
        );
    }

    fn on_phase_transition(&self, new_phase: &SqlPhase) {
        tracing::info!("Phase transition: {:?}", new_phase);
    }

    fn on_complete(&self, result: &EngineResult<SqlDomain<B>>) {
        tracing::info!(
            "Optimization complete! {:.1}% improvement ({} candidates tested)",
            result.improvement_pct,
            result.total_candidates
        );
    }
}
