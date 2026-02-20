use optimization_framework::{EngineResult, EvalResult, ProgressCallback};
use tracing::info;

use crate::domain::CodeDomain;
use crate::git::GitManager;
use crate::types::{CodeMetrics, CodePhase, IssueSeverityBreakdown};

pub struct ConsoleProgress;

impl ConsoleProgress {
    fn format_breakdown(b: &IssueSeverityBreakdown) -> String {
        let mut parts = Vec::new();
        if b.critical > 0 {
            parts.push(format!("{} critical", b.critical));
        }
        if b.high > 0 {
            parts.push(format!("{} high", b.high));
        }
        if b.medium > 0 {
            parts.push(format!("{} medium", b.medium));
        }
        if b.low > 0 {
            parts.push(format!("{} low", b.low));
        }
        if b.info > 0 {
            parts.push(format!("{} info", b.info));
        }
        if parts.is_empty() {
            "no issues".to_string()
        } else {
            parts.join(", ")
        }
    }
}

impl ProgressCallback<CodeDomain> for ConsoleProgress {
    fn on_round_start(&self, round: usize, total: usize) {
        info!("=== Round {}/{} ===", round, total);
    }

    fn on_candidate_evaluated(&self, result: &EvalResult<CodeMetrics>) {
        if result.is_valid {
            if let Some(ref metrics) = result.metrics {
                let improvement = result.improvement_pct.unwrap_or(0.0);
                let breakdown = Self::format_breakdown(&metrics.issues_by_severity);
                let files_modified = GitManager::files_in_diff(&metrics.applied_diff);
                info!(
                    "  Candidate '{}': issues={:.1}, quality={:.0}, improvement={:+.1}%",
                    result.name, metrics.issue_count, metrics.quality_score, improvement,
                );
                info!("    Issues: {}", breakdown);
                // Log each finding with severity and title
                for issue in &metrics.issues {
                    let location = match (&issue.file, issue.line) {
                        (Some(f), Some(l)) => format!(" ({}:{})", f, l),
                        (Some(f), None) => format!(" ({})", f),
                        _ => String::new(),
                    };
                    info!(
                        "      [{:?}] [{}] {}{}",
                        issue.severity, issue.category, issue.message, location,
                    );
                }
                if !files_modified.is_empty() {
                    info!(
                        "    Files modified: {} ({})",
                        files_modified.len(),
                        files_modified.join(", ")
                    );
                }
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
            let breakdown = Self::format_breakdown(&metrics.issues_by_severity);
            info!(
                "Round {} complete. Best: '{}' (issues={:.1}, quality={:.0})",
                round, best.name, metrics.issue_count, metrics.quality_score,
            );
            info!("  Severity breakdown: {}", breakdown);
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
            let breakdown = Self::format_breakdown(&metrics.issues_by_severity);
            info!(
                "  Final: issues={:.1}, quality={:.0}",
                metrics.issue_count, metrics.quality_score,
            );
            info!("  Final breakdown: {}", breakdown);
        }
    }

    fn on_live_output(&self, source: &str, line: &str) {
        info!("[{}] {}", source, line);
    }
}
