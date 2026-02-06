//! SQL Optimizer CLI
//!
//! This is the command-line interface for the SQL optimizer library.

use anyhow::{Context, Result};
use async_openai::config::AzureConfig;
use async_openai::Client;
use dotenv::dotenv;
use sqlx::postgres::PgPoolOptions;
use std::env;
use std::sync::Arc;
use tracing::info;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use sql_optimizer::{
    load_config, print_summary, ConsoleProgress, InMemorySessionStore, OptimizationEngine,
    ProgressCallback,
};

/// Initialize the tracing/logging subsystem.
fn init_logging() {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with(tracing_subscriber::fmt::layer().compact())
        .init();
}

/// Create the Azure OpenAI client from environment variables.
fn create_llm_client() -> Result<Client<AzureConfig>> {
    let azure_config = AzureConfig::new()
        .with_api_base(env::var("AZURE_OPENAI_ENDPOINT").context("AZURE_OPENAI_ENDPOINT not set")?)
        .with_api_version("2024-02-15-preview")
        .with_deployment_id(env::var("AZURE_DEPLOYMENT_ID").context("AZURE_DEPLOYMENT_ID not set")?)
        .with_api_key(env::var("AZURE_OPENAI_API_KEY").context("AZURE_OPENAI_API_KEY not set")?);

    Ok(Client::with_config(azure_config))
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv().ok();
    init_logging();

    let config = load_config();
    info!("Starting SQL Optimizer");
    info!("Query: {:.80}...", config.query);

    let llm_client = create_llm_client()?;

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&config.database_url)
        .await?;
    let store = InMemorySessionStore::new();
    let engine = OptimizationEngine::new(store, pool, llm_client);

    let progress: Arc<dyn ProgressCallback> = Arc::new(ConsoleProgress);
    let session_id = engine.start(config, Some(progress.clone())).await?;

    info!("Session started: {}", session_id);

    let result = engine
        .run_to_completion(&session_id, Some(progress), None)
        .await?;

    // Generate and save the report
    info!("Generating report...");
    let report_content = engine.generate_report(&session_id).await?;
    std::fs::write("optimization_report.md", &report_content)?;

    print_summary(
        result.baseline.metrics.as_ref().unwrap().average_time_ms,
        &result.best,
    );

    Ok(())
}
