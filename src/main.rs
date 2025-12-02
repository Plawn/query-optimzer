mod benchmark;
mod config;
mod db;
mod llm;
mod report;
mod types;
mod utils;

use anyhow::{anyhow, Result};
use async_openai::config::AzureConfig;
use async_openai::Client;
use dotenv::dotenv;
use sqlx::postgres::PgPoolOptions;
use std::{env, fs, sync::Arc};
use tracing::{error, info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use crate::benchmark::benchmark_candidate;
use crate::config::{
    default_measure, default_rounds, default_timeout_sec, default_use_hypopg, default_warmup,
    AppConfig,
};
use crate::db::{get_checksum, get_filtered_schema_summary};
use crate::llm::generate_candidates;
use crate::report::ReportGenerator;
use crate::types::{AppContext, CandidateResult, LlmCandidate};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with(tracing_subscriber::fmt::layer().compact())
        .init();
    dotenv().ok();

    // Load Config
    let config_content = fs::read_to_string("config.yaml").unwrap_or_default();
    let mut config: AppConfig = serde_yaml::from_str(&config_content).unwrap_or_else(|_| {
        AppConfig {
            query: "SELECT 1".into(),
            database_url: env::var("DATABASE_URL").expect("DATABASE_URL required"),
            warmup_runs: default_warmup(),
            measure_runs: default_measure(),
            max_rounds: default_rounds(),
            bench_timeout_sec: default_timeout_sec(),
            use_hypopg: default_use_hypopg(),
        }
    });
    if let Ok(q) = env::var("TARGET_QUERY") {
        config.query = q;
    }

    info!("🚀 Starting Optimizer for: {:.50}...", config.query);

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&config.database_url)
        .await?;
    let azure_config = AzureConfig::new()
        .with_api_base(env::var("AZURE_OPENAI_ENDPOINT").expect("Endpoint Not Set"))
        .with_api_version("2024-02-15-preview")
        .with_deployment_id(env::var("AZURE_DEPLOYMENT_ID").expect("Deployment ID Not Set"))
        .with_api_key(env::var("AZURE_OPENAI_API_KEY").expect("API Key Not Set"));

    let ctx = Arc::new(AppContext {
        pool,
        llm_client: Client::with_config(azure_config),
        config: config.clone(),
    });

    // --- BASELINE ---
    let schema = get_filtered_schema_summary(&ctx.pool, &ctx.config.query).await?;
    let mut report = ReportGenerator::new(schema.clone());

    info!("Running Baseline...");
    let baseline_cand = LlmCandidate {
        name: "Baseline".into(),
        analysis: "Initial Baseline Execution".into(),
        sql: config.query.clone(),
        indexes: vec![],
    };
    let mut best_result = benchmark_candidate(&ctx, &baseline_cand, None, None, 0, Some(1)).await?;

    if !best_result.is_valid {
        error!("Baseline Failed: {}", best_result.failure_reason);
        return Err(anyhow!("Baseline failed"));
    }

    report.set_baseline(best_result.clone());

    // Baseline targets for logic verification
    let baseline_targets = (
        best_result.metrics.as_ref().unwrap().rows_returned,
        {
            let mut tx = ctx.pool.begin().await?;
            let (_, h) = get_checksum(&mut tx, &config.query).await?;
            tx.rollback().await?;
            h
        },
    );

    let mut attempts_history: Vec<CandidateResult> = Vec::new();
    let mut attempt_counter = 0;

    info!(
        "Baseline: {:.2}ms. Optimizing...",
        best_result.metrics.as_ref().unwrap().average_time_ms
    );

    // --- LOOP ---
    for round in 1..=config.max_rounds {
        info!("--- Round {}/{} ---", round, config.max_rounds);

        let candidates =
            match generate_candidates(&ctx, &schema, &best_result, &attempts_history).await {
                Ok(c) => c,
                Err(e) => {
                    error!("LLM Error: {}", e);
                    continue;
                }
            };

        for cand in candidates {
            attempt_counter += 1;
            info!("Evaluating: {}", cand.name);

            let best_time = best_result.metrics.as_ref().unwrap().average_time_ms;
            let result =
                benchmark_candidate(&ctx, &cand, Some(baseline_targets), Some(best_time), attempt_counter, None)
                    .await?;

            report.add_attempt(result.clone());
            attempts_history.push(result.clone());

            if result.is_valid {
                let m = result.metrics.as_ref().unwrap();
                if m.average_time_ms < best_time {
                    let imp = result.improvement_pct.unwrap_or(0.0);
                    info!(
                        ">>> ⚡ NEW BEST: {} ({:.2}ms, {:+.2}%)",
                        cand.name, m.average_time_ms, imp
                    );
                    best_result = result;
                } else {
                    info!("    Slower ({:.2}ms)", m.average_time_ms);
                }
            } else {
                warn!("    Failed: {}", result.failure_reason);
            }
        }
    }

    info!("Generating Report...");
    report.generate_markdown()?;
    info!("Done.");
    Ok(())
}
