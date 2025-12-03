use anyhow::Result;
use dotenv::dotenv;
use std::sync::Arc;
use tracing::info;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use sql_optimizer::{
    get_enriched_schema, load_config, print_summary, run_baseline, run_optimization_loop,
    test_parameter_variations, AppContext, ReportGenerator,
};

/// Initialize the tracing/logging subsystem.
fn init_logging() {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with(tracing_subscriber::fmt::layer().compact())
        .init();
}

#[tokio::main]
async fn main() -> Result<()> {
    init_logging();
    dotenv().ok();

    let config = load_config();
    info!("Starting SQL Optimizer");
    info!("Query: {:.80}...", config.query);

    let ctx = Arc::new(AppContext::new(config).await?);

    // Collect enriched schema
    info!("Collecting schema information...");
    let schema = get_enriched_schema(&ctx.pool, &ctx.config.query).await?;
    info!("Found {} relevant tables", schema.tables.len());

    let mut report = ReportGenerator::new(schema.to_llm_context());

    // Run baseline
    let (baseline_result, baseline_targets) = run_baseline(&ctx).await?;
    let baseline_time = baseline_result.metrics.as_ref().unwrap().average_time_ms;
    report.set_baseline(baseline_result.clone());

    // Run optimization loop
    let best_result = run_optimization_loop(
        &ctx,
        &schema,
        baseline_result,
        baseline_targets,
        &mut report,
    )
    .await?;

    // Test parameter variations
    test_parameter_variations(&ctx, &best_result).await;

    // Generate report and print summary
    info!("Generating report...");
    report.generate_markdown()?;
    print_summary(baseline_time, &best_result);

    Ok(())
}
