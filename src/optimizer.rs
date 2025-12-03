use anyhow::Result;
use std::sync::Arc;
use tracing::{error, info, warn};

use crate::benchmark::benchmark_candidate;
use crate::llm::generate_candidates;
use crate::report::ReportGenerator;
use crate::types::{
    AppContext, CandidateResult, EnrichedSchema, OptimizationAttempt, OptimizationHistory,
    OptimizationStrategy,
};

/// Minimum improvement percentage to consider a result "better"
/// This avoids noise from timing variance
const MIN_IMPROVEMENT_THRESHOLD: f64 = 2.0;

/// Run the main optimization loop.
pub async fn run_optimization_loop(
    ctx: &Arc<AppContext>,
    schema: &EnrichedSchema,
    mut best_result: CandidateResult,
    baseline_targets: (i64, i64),
    report: &mut ReportGenerator,
) -> Result<CandidateResult> {
    let mut history = OptimizationHistory::new();
    let mut strategy = OptimizationStrategy::new();
    let mut attempts_history: Vec<CandidateResult> = Vec::new();
    let mut attempt_counter = 0;
    let baseline_time = best_result.metrics.as_ref().unwrap().average_time_ms;

    for round in 1..=ctx.config.max_rounds {
        info!(
            "--- Round {}/{} [Phase: {:?}] ---",
            round, ctx.config.max_rounds, strategy.phase
        );

        let parsed_plan = best_result
            .metrics
            .as_ref()
            .and_then(|m| m.parsed_plan.as_ref());

        // Retry LLM generation up to 3 times on failure or empty results
        let mut candidates = Vec::new();
        for retry in 0..3 {
            match generate_candidates(
                ctx,
                schema,
                &best_result,
                &attempts_history,
                parsed_plan,
                &history,
                &strategy,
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
            continue;
        }

        let mut round_improvement: Option<f64> = None;

        for cand in candidates {
            attempt_counter += 1;
            info!("  Evaluating [{}]: {}", attempt_counter, cand.name);

            let current_best_time = best_result.metrics.as_ref().unwrap().average_time_ms;
            let result = benchmark_candidate(
                ctx,
                &cand,
                Some(baseline_targets.clone()),
                Some(current_best_time),
                attempt_counter,
                None,
            )
            .await?;

            // Record in history
            if let Some(ref opt_type) = result.optimization_type {
                history.record(OptimizationAttempt {
                    optimization_type: opt_type.clone(),
                    description: cand.name.clone(),
                    improvement_pct: result.improvement_pct.unwrap_or(0.0),
                    success: result.is_valid && result.improvement_pct.unwrap_or(0.0) > 0.0,
                });
            }

            report.add_attempt(result.clone());
            attempts_history.push(result.clone());

            if result.is_valid {
                let m = result.metrics.as_ref().unwrap();
                let improvement_vs_baseline =
                    ((baseline_time - m.average_time_ms) / baseline_time) * 100.0;
                let improvement_vs_current =
                    ((current_best_time - m.average_time_ms) / current_best_time) * 100.0;

                // Require meaningful improvement over current best (not just noise)
                if m.average_time_ms < current_best_time
                    && improvement_vs_current >= MIN_IMPROVEMENT_THRESHOLD
                {
                    info!(
                        "    NEW BEST: {:.2}ms ({:+.1}% vs baseline, {:+.1}% vs previous best)",
                        m.average_time_ms, improvement_vs_baseline, improvement_vs_current
                    );
                    best_result = result;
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

        strategy.update(round_improvement);

        if strategy.rounds_in_phase == 0 {
            info!("Transitioning to phase: {:?}", strategy.phase);
        }
    }

    Ok(best_result)
}
