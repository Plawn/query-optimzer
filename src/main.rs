use anyhow::{Context, Result};
use async_openai::Client;
use async_openai::config::AzureConfig;
use clap::Parser;
use std::env;
use std::sync::Arc;
use tracing::info;
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

use optimization_framework::{InMemorySessionStore, OptimizationEngine, ProgressCallback};
use sql_optimizer::{
    BackendConfig, ClickHouseBackend, ConsoleProgress, PostgresBackend, SqlDomain, load_config,
    print_summary,
};

/// LLM-powered SQL optimizer.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// YAML configuration file.
    #[arg(short, long, default_value = "config.yaml")]
    config: String,
}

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
        .with_deployment_id(env::var("AZURE_DEPLOYMENT_ID").context("AZURE_DEPLOYMENT_ID not set")?)
        .with_api_key(env::var("AZURE_OPENAI_API_KEY").context("AZURE_OPENAI_API_KEY not set")?);

    Ok(Client::with_config(azure_config))
}

async fn run_postgres(
    config: sql_optimizer::SqlConfig,
    llm_client: Client<AzureConfig>,
    database_url: &str,
) -> Result<()> {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(database_url)
        .await?;

    let domain = SqlDomain::<PostgresBackend>::new(pool, llm_client);
    let store = InMemorySessionStore::new();
    let engine = OptimizationEngine::new(domain, store);

    let progress: Arc<dyn ProgressCallback<SqlDomain<PostgresBackend>>> = Arc::new(ConsoleProgress);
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

async fn run_clickhouse(
    config: sql_optimizer::SqlConfig,
    llm_client: Client<AzureConfig>,
    database_url: &str,
) -> Result<()> {
    let client = clickhouse::Client::default().with_url(database_url);

    let domain = SqlDomain::<ClickHouseBackend>::new(client, llm_client);
    let store = InMemorySessionStore::new();
    let engine = OptimizationEngine::new(domain, store);

    let progress: Arc<dyn ProgressCallback<SqlDomain<ClickHouseBackend>>> =
        Arc::new(ConsoleProgress);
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

#[tokio::main]
async fn main() -> Result<()> {
    dotenv::dotenv().ok();
    init_logging();

    let cli = Cli::parse();
    let config = load_config(Some(&cli.config))?;
    info!("Starting SQL Optimizer");
    info!("Query: {:.80}...", config.query);

    let llm_client = create_llm_client()?;

    match &config.backend {
        BackendConfig::Postgres(pg) => {
            info!("Backend: PostgreSQL");
            let db_url = pg.database_url.clone();
            run_postgres(config, llm_client, &db_url).await
        }
        BackendConfig::ClickHouse(ch) => {
            info!("Backend: ClickHouse");
            let db_url = ch.database_url.clone();
            run_clickhouse(config, llm_client, &db_url).await
        }
    }
}
