use optimization_framework::{EngineResult, EvalResult, ProgressCallback};
use tracing::info;

use crate::domain::CodeDomain;
use crate::types::{CodeMetrics, CodePhase};

pub struct ConsoleProgress;

impl ProgressCallback<CodeDomain> for ConsoleProgress {
    fn on_round_start(&self, round: usize, total: usize) {
        info!("=== Round {}/{} ===", round, total);
    }

    fn on_candidate_evaluated(&self, result: &EvalResult<CodeMetrics>) {
        if result.is_valid {
            if let Some(ref metrics) = result.metrics {
                let improvement = result.improvement_pct.unwrap_or(0.0);
                info!(
                    "  Candidate '{}': issues={:.1}, quality={:.0}, improvement={:+.1}%",
                    result.name, metrics.issue_count, metrics.quality_score, improvement,
                );
            }
        } else {
            info!(
                "  Candidate '{}': FAILED - {}",
                result.name, result.failure_reason
            );
        }
    }

    fn on_round_complete(&self, round: usize, best: &EvalResult<CodeMetrics>) {
        if let Some(ref metrics) = best.metrics {
            info!(
                "Round {} complete. Best: '{}' (issues={:.1}, quality={:.0})",
                round, best.name, metrics.issue_count, metrics.quality_score,
            );
        } else {
            info!("Round {} complete. Best: '{}'", round, best.name);
        }
    }

    fn on_phase_transition(&self, new_phase: &CodePhase) {
        info!("Phase transition -> {:?}", new_phase);
    }

    fn on_complete(&self, result: &EngineResult<CodeDomain>) {
        info!(
            "Optimization complete! {:.1}% improvement over {} rounds ({} candidates tested)",
            result.improvement_pct, result.total_rounds, result.total_candidates,
        );
        if let Some(ref metrics) = result.best.metrics {
            info!(
                "  Final: issues={:.1}, quality={:.0}",
                metrics.issue_count, metrics.quality_score,
            );
        }
    }
}
