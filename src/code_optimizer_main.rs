use anyhow::Result;
use clap::Parser;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use code_optimizer::{
    CodeDomain, ConsoleProgress, InMemorySessionStore, OptimizationEngine, ProgressCallback,
    load_config,
    types::CodePhase,
};

/// LLM-powered code optimizer
#[derive(Parser)]
#[command(name = "code-optimizer")]
struct Cli {
    /// Config file path
    #[arg(short, long, default_value = "code-config.yaml")]
    config: String,

    /// Target file globs (comma-separated)
    #[arg(short, long)]
    target: Option<String>,

    /// Working directory (git repo)
    #[arg(short, long)]
    workdir: Option<String>,

    /// Git branch for work
    #[arg(short, long)]
    branch: Option<String>,

    /// Phases to run (comma-separated, e.g. security_audit,performance)
    #[arg(long)]
    phases: Option<String>,

    /// Maximum optimization rounds
    #[arg(long)]
    max_rounds: Option<usize>,

    /// CLI subprocess timeout in seconds
    #[arg(long)]
    cli_timeout: Option<u64>,

    /// Audit provider (claude or codex)
    #[arg(long)]
    audit_provider: Option<String>,

    /// Remediation provider (claude or codex)
    #[arg(long)]
    remediation_provider: Option<String>,

    /// What the app should do (for correctness_audit phase)
    #[arg(long)]
    application_goal: Option<String>,
}

fn init_logging() {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with(tracing_subscriber::fmt::layer().compact())
        .init();
}

#[tokio::main]
async fn main() -> Result<()> {
    init_logging();

    let cli = Cli::parse();

    let mut config = load_config(&cli.config)?;

    // Apply CLI overrides
    if let Some(target) = cli.target {
        config.target = target.split(',').map(|s| s.trim().to_string()).collect();
    }
    if let Some(workdir) = cli.workdir {
        config.workdir = workdir;
    }
    if let Some(branch) = cli.branch {
        config.branch = branch;
    }
    if let Some(max_rounds) = cli.max_rounds {
        config.max_rounds = max_rounds;
    }
    if let Some(timeout) = cli.cli_timeout {
        config.cli_timeout_sec = timeout;
    }
    if let Some(provider) = cli.audit_provider {
        config.audit_provider = provider;
    }
    if let Some(provider) = cli.remediation_provider {
        config.remediation_provider = provider;
    }
    if let Some(goal) = cli.application_goal {
        config.application_goal = goal;
    }
    if let Some(phases_str) = cli.phases {
        let mut phases = Vec::new();
        for name in phases_str.split(',') {
            let name = name.trim();
            if let Some(phase) = CodePhase::from_name(name) {
                phases.push(phase);
            } else {
                warn!("Unknown phase '{}', skipping", name);
            }
        }
        if !phases.is_empty() {
            config.phases = phases;
        }
    }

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

    // Run optimization (report is committed on the work branch)
    let result = run_optimization(&engine, &config, progress, cancel_token).await;

    // Always restore original branch on exit
    info!("Cleaning up...");
    domain.cleanup().await;

    result
}

/// Run the optimization loop. Commits best result + report on the work branch.
async fn run_optimization(
    engine: &OptimizationEngine<CodeDomain, InMemorySessionStore<CodeDomain>>,
    config: &code_optimizer::CodeConfig,
    progress: Arc<dyn ProgressCallback<CodeDomain>>,
    cancel_token: CancellationToken,
) -> Result<()> {
    let session_id = engine.start(config.clone(), Some(progress.clone())).await?;
    info!("Session started: {}", session_id);

    let result = engine
        .run_to_completion(&session_id, Some(progress), Some(cancel_token))
        .await?;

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

        // Apply best result and commit to work branch (include report in commit)
        if !best_metrics.applied_diff.is_empty() && result.improvement_pct > 0.0 {
            let summary = format!(
                "Improvement: {:.1}%, issues: {:.1} -> {:.1}, quality: {:.0} -> {:.0}",
                result.improvement_pct,
                baseline_metrics.issue_count,
                best_metrics.issue_count,
                baseline_metrics.quality_score,
                best_metrics.quality_score,
            );
            match engine
                .domain()
                .apply_best_result(
                    &best_metrics.applied_diff,
                    &summary,
                    report_content.as_deref(),
                )
                .await
            {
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

    Ok(())
}
