mod benchmark;
mod config;
mod db;
mod explain_parser;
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
use crate::db::{get_checksum, get_enriched_schema};
use crate::llm::{generate_candidates, generate_combined_candidates, generate_incremental_candidates};
use crate::report::ReportGenerator;
use crate::types::{
    AppContext, CandidateResult, LlmCandidate, OptimizationAttempt, OptimizationHistory,
    OptimizationPhase, OptimizationStrategy,
};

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

    info!("Starting SQL Optimizer");
    info!("Query: {:.80}...", config.query);

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&config.database_url)
        .await?;

    let azure_config = AzureConfig::new()
        .with_api_base(env::var("AZURE_OPENAI_ENDPOINT").expect("AZURE_OPENAI_ENDPOINT not set"))
        .with_api_version("2024-02-15-preview")
        .with_deployment_id(env::var("AZURE_DEPLOYMENT_ID").expect("AZURE_DEPLOYMENT_ID not set"))
        .with_api_key(env::var("AZURE_OPENAI_API_KEY").expect("AZURE_OPENAI_API_KEY not set"));

    let ctx = Arc::new(AppContext {
        pool,
        llm_client: Client::with_config(azure_config),
        config: config.clone(),
    });

    // --- COLLECT ENRICHED SCHEMA ---
    info!("Collecting schema information...");
    let schema = get_enriched_schema(&ctx.pool, &ctx.config.query).await?;
    info!("Found {} relevant tables", schema.tables.len());

    let mut report = ReportGenerator::new(schema.to_llm_context());

    // --- BASELINE ---
    info!("Running baseline...");
    let baseline_cand = LlmCandidate {
        name: "Baseline".into(),
        analysis: "Initial baseline execution".into(),
        sql: config.query.clone(),
        indexes: vec![],
        optimization_type: None,
    };
    let mut best_result = benchmark_candidate(&ctx, &baseline_cand, None, None, 0, Some(1)).await?;

    if !best_result.is_valid {
        error!("Baseline failed: {}", best_result.failure_reason);
        return Err(anyhow!("Baseline query failed to execute"));
    }

    report.set_baseline(best_result.clone());

    let baseline_time = best_result.metrics.as_ref().unwrap().average_time_ms;
    info!("Baseline: {:.2}ms", baseline_time);

    // Baseline targets for correctness verification
    let baseline_targets = (
        best_result.metrics.as_ref().unwrap().rows_returned,
        {
            let mut tx = ctx.pool.begin().await?;
            let (_, h) = get_checksum(&mut tx, &config.query).await?;
            tx.rollback().await?;
            h
        },
    );

    // --- OPTIMIZATION STATE ---
    let mut history = OptimizationHistory::new();
    let mut strategy = OptimizationStrategy::new();
    let mut attempts_history: Vec<CandidateResult> = Vec::new();
    let mut successful_attempts: Vec<CandidateResult> = Vec::new();
    let mut attempt_counter = 0;
    let original_sql = config.query.clone();

    // --- OPTIMIZATION LOOP ---
    for round in 1..=config.max_rounds {
        info!("--- Round {}/{} [Phase: {:?}] ---", round, config.max_rounds, strategy.phase);

        // Get parsed plan from best result
        let parsed_plan = best_result.metrics.as_ref()
            .and_then(|m| m.parsed_plan.as_ref());

        // Generate candidates based on current phase
        let candidates = match strategy.phase {
            OptimizationPhase::IndexFocused | OptimizationPhase::QueryRewrite => {
                // First try incremental (isolated) optimizations
                if round <= 2 {
                    match generate_incremental_candidates(&ctx, &schema, &best_result, parsed_plan).await {
                        Ok(c) => c,
                        Err(e) => {
                            warn!("Incremental generation failed: {}", e);
                            vec![]
                        }
                    }
                } else {
                    match generate_candidates(
                        &ctx, &schema, &best_result, &attempts_history,
                        parsed_plan, &history, &strategy
                    ).await {
                        Ok(c) => c,
                        Err(e) => {
                            error!("LLM Error: {}", e);
                            continue;
                        }
                    }
                }
            }
            OptimizationPhase::Combined => {
                // Try combining successful optimizations
                let successful_refs: Vec<&CandidateResult> = successful_attempts.iter().collect();
                match generate_combined_candidates(&ctx, &schema, &original_sql, &successful_refs).await {
                    Ok(c) if !c.is_empty() => c,
                    _ => {
                        // Fall back to regular generation
                        match generate_candidates(
                            &ctx, &schema, &best_result, &attempts_history,
                            parsed_plan, &history, &strategy
                        ).await {
                            Ok(c) => c,
                            Err(e) => {
                                error!("LLM Error: {}", e);
                                continue;
                            }
                        }
                    }
                }
            }
            OptimizationPhase::Aggressive => {
                match generate_candidates(
                    &ctx, &schema, &best_result, &attempts_history,
                    parsed_plan, &history, &strategy
                ).await {
                    Ok(c) => c,
                    Err(e) => {
                        error!("LLM Error: {}", e);
                        continue;
                    }
                }
            }
        };

        if candidates.is_empty() {
            warn!("No candidates generated, skipping round");
            continue;
        }

        let mut round_improvement: Option<f64> = None;

        for cand in candidates {
            attempt_counter += 1;
            info!("  Evaluating [{}]: {}", attempt_counter, cand.name);

            let current_best_time = best_result.metrics.as_ref().unwrap().average_time_ms;
            let result = benchmark_candidate(
                &ctx, &cand, Some(baseline_targets), Some(current_best_time), attempt_counter, None
            ).await?;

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

                if m.average_time_ms < current_best_time {
                    let imp = result.improvement_pct.unwrap_or(0.0);
                    info!("    NEW BEST: {:.2}ms ({:+.1}% improvement)", m.average_time_ms, imp);
                    best_result = result.clone();
                    round_improvement = Some(imp);
                    successful_attempts.push(result);
                } else {
                    info!("    Slower: {:.2}ms", m.average_time_ms);
                    // Still track partially successful attempts
                    if result.improvement_pct.unwrap_or(0.0) > -10.0 {
                        successful_attempts.push(result);
                    }
                }
            } else {
                warn!("    Failed: {}", result.failure_reason);
            }
        }

        // Update strategy based on round results
        strategy.update(round_improvement);

        // Log strategy transition
        if strategy.rounds_in_phase == 0 {
            info!("Transitioning to phase: {:?}", strategy.phase);
        }
    }

    // --- FINAL REPORT ---
    info!("Generating report...");
    report.generate_markdown()?;

    // Summary
    let final_time = best_result.metrics.as_ref().unwrap().average_time_ms;
    let total_improvement = ((baseline_time - final_time) / baseline_time) * 100.0;

    info!("=== OPTIMIZATION COMPLETE ===");
    info!("Baseline:    {:.2}ms", baseline_time);
    info!("Optimized:   {:.2}ms", final_time);
    info!("Improvement: {:.1}%", total_improvement);
    info!("Best strategy: {}", best_result.name);

    if !best_result.indexes.is_empty() {
        info!("Required indexes:");
        for idx in &best_result.indexes {
            info!("  {}", idx);
        }
    }

    info!("Report saved to: optimization_report.md");

    Ok(())
}

