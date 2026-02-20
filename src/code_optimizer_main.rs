use anyhow::Result;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use code_optimizer::{
    CodeDomain, ConsoleProgress, InMemorySessionStore, OptimizationEngine, ProgressCallback,
    load_config,
};

fn init_logging() {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with(tracing_subscriber::fmt::layer().compact())
        .init();
}

#[tokio::main]
async fn main() -> Result<()> {
    init_logging();

    let config = load_config()?;
    info!("Starting Code Optimizer");
    info!("Targets: {:?}", config.target);
    info!("Providers: audit={}, remediation={}", config.audit_provider, config.remediation_provider);
    info!("Phases: {:?}", config.phases);

    let progress: Arc<dyn ProgressCallback<CodeDomain>> = Arc::new(ConsoleProgress);
    let domain = Arc::new(CodeDomain::new(&config, Some(progress.clone())).await?);
    let store = Arc::new(InMemorySessionStore::new());
    let engine = OptimizationEngine::with_shared(domain.clone(), store);

    // Set up Ctrl+C cancellation
    let cancel_token = CancellationToken::new();
    let cancel_token_clone = cancel_token.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            warn!("Ctrl+C received, shutting down...");
            cancel_token_clone.cancel();
        }
    });

    // Run optimization, capture report content before cleanup
    let (result, report_content) =
        run_optimization(&engine, &config, progress, cancel_token).await;

    // Always restore original branch on exit (this runs git clean, so do it
    // BEFORE writing the report file to avoid it being deleted)
    info!("Cleaning up...");
    domain.cleanup().await;

    // Write report after cleanup so git clean doesn't delete it
    if let Some(report) = report_content {
        std::fs::write("code_optimization_report.md", &report)?;
        info!("Report written to code_optimization_report.md");
    }

    result
}

/// Run the optimization loop. Returns (final result, optional report content).
/// The report is returned as a String so the caller can write it AFTER cleanup.
async fn run_optimization(
    engine: &OptimizationEngine<CodeDomain, InMemorySessionStore<CodeDomain>>,
    config: &code_optimizer::CodeConfig,
    progress: Arc<dyn ProgressCallback<CodeDomain>>,
    cancel_token: CancellationToken,
) -> (Result<()>, Option<String>) {
    let session_id = match engine.start(config.clone(), Some(progress.clone())).await {
        Ok(id) => id,
        Err(e) => return (Err(e), None),
    };
    info!("Session started: {}", session_id);

    let result = match engine
        .run_to_completion(&session_id, Some(progress), Some(cancel_token))
        .await
    {
        Ok(r) => r,
        Err(e) => return (Err(e), None),
    };

    info!("Generating report...");
    let report_content = match engine.generate_report(&session_id).await {
        Ok(r) => Some(r),
        Err(e) => {
            warn!("Failed to generate report: {}", e);
            None
        }
    };

    // Print final summary
    if let (Some(baseline_metrics), Some(best_metrics)) =
        (result.baseline.metrics.as_ref(), result.best.metrics.as_ref())
    {
        info!("=== Final Summary ===");
        info!(
            "Baseline: {:.1} weighted issues, quality={:.0}",
            baseline_metrics.issue_count, baseline_metrics.quality_score,
        );
        info!(
            "Best:     {:.1} weighted issues, quality={:.0}",
            best_metrics.issue_count, best_metrics.quality_score,
        );
        info!("Improvement: {:.1}%", result.improvement_pct);
        info!("Rounds: {}, Candidates: {}", result.total_rounds, result.total_candidates);

        // Apply best result and commit to work branch
        if !best_metrics.applied_diff.is_empty() && result.improvement_pct > 0.0 {
            let summary = format!(
                "Improvement: {:.1}%, issues: {:.1} -> {:.1}, quality: {:.0} -> {:.0}",
                result.improvement_pct,
                baseline_metrics.issue_count,
                best_metrics.issue_count,
                baseline_metrics.quality_score,
                best_metrics.quality_score,
            );
            match engine.domain().apply_best_result(&best_metrics.applied_diff, &summary).await {
                Ok((branch, commit)) => {
                    info!("Best result committed on branch '{}': {}", branch, commit);
                    info!("Create a PR with: gh pr create");
                }
                Err(e) => {
                    info!("Could not commit best result: {}", e);
                    info!("Best diff available in report. Apply with: git apply <diff-file>");
                }
            }
        }
    }

    (Ok(()), report_content)
}
