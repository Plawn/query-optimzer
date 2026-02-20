use anyhow::{Context, Result};
use async_openai::config::AzureConfig;
use async_openai::Client;
use sqlx::postgres::PgPoolOptions;
use std::env;
use std::sync::Arc;
use tracing::info;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use optimization_framework::{InMemorySessionStore, OptimizationEngine, ProgressCallback};
use sql_optimizer::{load_config, print_summary, ConsoleProgress, SqlDomain};

fn init_logging() {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with(tracing_subscriber::fmt::layer().compact())
        .init();
}

fn create_llm_client() -> Result<Client<AzureConfig>> {
    let azure_config = AzureConfig::new()
        .with_api_base(env::var("AZURE_OPENAI_ENDPOINT").context("AZURE_OPENAI_ENDPOINT not set")?)
        .with_api_version("2024-02-15-preview")
        .with_deployment_id(
            env::var("AZURE_DEPLOYMENT_ID").context("AZURE_DEPLOYMENT_ID not set")?,
        )
        .with_api_key(env::var("AZURE_OPENAI_API_KEY").context("AZURE_OPENAI_API_KEY not set")?);

    Ok(Client::with_config(azure_config))
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv::dotenv().ok();
    init_logging();

    let config = load_config();
    info!("Starting SQL Optimizer");
    info!("Query: {:.80}...", config.query);

    let llm_client = create_llm_client()?;

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&config.database_url)
        .await?;

    let domain = SqlDomain::new(pool, llm_client);
    let store = InMemorySessionStore::new();
    let engine = OptimizationEngine::new(domain, store);

    let progress: Arc<dyn ProgressCallback<SqlDomain>> = Arc::new(ConsoleProgress);
    let session_id = engine.start(config, Some(progress.clone())).await?;

    info!("Session started: {}", session_id);

    let result = engine
        .run_to_completion(&session_id, Some(progress), None)
        .await?;

    info!("Generating report...");
    let report_content = engine.generate_report(&session_id).await?;
    std::fs::write("optimization_report.md", &report_content)?;

    print_summary(
        result.baseline.metrics.as_ref().unwrap().average_time_ms,
        &result.best,
    );

    Ok(())
}
