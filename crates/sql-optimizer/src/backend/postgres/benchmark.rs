use anyhow::{anyhow, Result};
use once_cell::sync::Lazy;
use optimization_framework::types::FailureReason;
use optimization_framework::EvalResult;
use regex::Regex;
use std::time::Instant;
use tracing::{info, instrument, warn};

use super::db::{check_hypothetical_utility, get_checksum, get_query_plan};
use super::explain::parse_explain_text;
use crate::config::SqlConfig;
use crate::types::{LlmCandidate, SqlMetrics};
use crate::utils::{categorize_db_error, clean_sql, parse_optimization_type};

use super::types::ParsedPlan;

static TABLE_FROM_INDEX: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)ON\s+([a-zA-Z0-9_.\x22]+)").unwrap()
});

#[instrument(skip(pool, config, candidate), fields(candidate = %candidate.name))]
pub async fn benchmark_candidate(
    pool: &sqlx::PgPool,
    config: &SqlConfig,
    candidate: &LlmCandidate,
    baseline_targets: Option<(i64, i64)>,
    baseline_time: Option<f64>,
    attempt_id: usize,
) -> Result<EvalResult<SqlMetrics<ParsedPlan>>> {
    let timeout = config.bench_timeout_sec;
    let clean_sql_str = clean_sql(&candidate.sql);

    let optimization_type = parse_optimization_type(candidate.optimization_type.as_deref());
    let category = optimization_type.as_ref().map(|t| t.to_string());

    let mut res = EvalResult {
        id: attempt_id,
        name: candidate.name.clone(),
        analysis: candidate.analysis.clone(),
        metrics: None,
        is_valid: false,
        failure_reason: FailureReason::None,
        improvement_pct: None,
        category,
    };

    // 1. HypoPG Check
    let use_hypopg = match &config.backend {
        crate::config::BackendConfig::Postgres(pg) => pg.use_hypopg,
        _ => false,
    };
    if !candidate.indexes.is_empty() && use_hypopg {
        for idx in &candidate.indexes {
            match check_hypothetical_utility(pool, config, &clean_sql_str, idx).await {
                Ok(used) => {
                    if !used {
                        res.failure_reason = FailureReason::DomainSpecific("Planner Rejected Index (HypoPG)".to_string());
                        return Ok(res);
                    }
                }
                Err(e) => {
                    res.failure_reason =
                        FailureReason::Syntax(format!("HypoPG check failed: {}", e));
                    return Ok(res);
                }
            }
        }
    }

    // 2. Real Execution
    let mut tx = pool.begin().await?;
    let _ = sqlx::query(&format!(
        "SET LOCAL statement_timeout = '{}'",
        timeout.saturating_mul(1000)
    ))
    .execute(&mut *tx)
    .await;

    // Create Indexes
    for idx_sql in &candidate.indexes {
        if let Err(e) = sqlx::query(idx_sql).execute(&mut *tx).await {
            let err_msg = e.to_string();
            if !err_msg.contains("already exists") && !err_msg.contains("42P07") {
                res.failure_reason =
                    FailureReason::Runtime(format!("Index Creation Failed: {}", err_msg));
                if let Err(e) = tx.rollback().await {
                    warn!("Failed to rollback transaction: {}", e);
                }
                return Ok(res);
            }
        }
        if let Some(caps) = TABLE_FROM_INDEX.captures(idx_sql) {
            let _ = sqlx::query(&format!("ANALYZE {}", &caps[1]))
                .execute(&mut *tx)
                .await;
        }
    }

    // 3. Logic Check
    let (cnt, hash) = match get_checksum(&mut tx, &clean_sql_str).await {
        Ok(v) => v,
        Err(e) => {
            res.failure_reason = categorize_db_error(&e.to_string());
            let _ = tx.rollback().await;
            return Ok(res);
        }
    };

    if let Some((base_cnt, base_hash)) = baseline_targets {
        if cnt != base_cnt || hash != base_hash {
            res.failure_reason = FailureReason::Logic(format!(
                "Data Mismatch! Got {} rows (expected {}), hash differs",
                cnt, base_cnt
            ));
            let _ = tx.rollback().await;
            return Ok(res);
        }
    }

    // 4. Plan & Benchmark
    let plan = get_query_plan(&mut tx, &clean_sql_str)
        .await
        .unwrap_or_else(|_| "Plan Failed".into());

    let parsed_plan = parse_explain_text(&plan);

    // Warmup runs
    for _ in 0..config.warmup_runs {
        let _ = sqlx::query(&clean_sql_str).fetch_all(&mut *tx).await;
    }

    // Measurement runs
    let mut durations = Vec::new();
    for _ in 0..config.measure_runs {
        let t0 = Instant::now();
        match sqlx::query(&clean_sql_str).fetch_all(&mut *tx).await {
            Ok(_) => {
                durations.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            Err(e) => {
                res.failure_reason = categorize_db_error(&e.to_string());
                if let Err(e) = tx.rollback().await {
                    warn!("Failed to rollback transaction: {}", e);
                }
                return Ok(res);
            }
        }
    }

    tx.rollback().await?;

    durations.sort_by(|a, b| a.total_cmp(b));

    let trimmed_avg = if durations.len() >= 4 {
        let trimmed: Vec<f64> = durations[1..durations.len() - 1].to_vec();
        trimmed.iter().sum::<f64>() / trimmed.len() as f64
    } else {
        durations.iter().sum::<f64>() / durations.len() as f64
    };

    let median = if durations.len() % 2 == 0 {
        (durations[durations.len() / 2 - 1] + durations[durations.len() / 2]) / 2.0
    } else {
        durations[durations.len() / 2]
    };

    let stable_time = trimmed_avg.max(median);

    if let Some(base_ms) = baseline_time {
        res.improvement_pct = Some((base_ms - stable_time) / base_ms * 100.0);
    }

    res.is_valid = true;
    res.metrics = Some(SqlMetrics {
        average_time_ms: stable_time,
        min_time_ms: *durations.first().unwrap_or(&0.0),
        max_time_ms: *durations.last().unwrap_or(&0.0),
        execution_plan: plan,
        parsed_plan: Some(parsed_plan),
        rows_returned: cnt,
        sql: clean_sql_str,
        indexes: candidate.indexes.clone(),
    });

    Ok(res)
}

pub async fn run_baseline(
    pool: &sqlx::PgPool,
    config: &SqlConfig,
) -> Result<(EvalResult<SqlMetrics<ParsedPlan>>, (i64, i64))> {
    info!("Running baseline...");
    let baseline_cand = LlmCandidate {
        name: "Baseline".into(),
        analysis: "Initial baseline execution".into(),
        sql: config.query.clone(),
        indexes: vec![],
        optimization_type: None,
    };

    let result = benchmark_candidate(pool, config, &baseline_cand, None, None, 0).await?;

    if !result.is_valid {
        return Err(anyhow!("Baseline query failed: {}", result.failure_reason));
    }

    let baseline_time = result.metrics.as_ref().unwrap().average_time_ms;
    info!("Baseline: {:.2}ms", baseline_time);

    let mut tx = pool.begin().await?;
    let (_, checksum) = get_checksum(&mut tx, &config.query).await?;
    tx.rollback().await?;
    let baseline_targets = (result.metrics.as_ref().unwrap().rows_returned, checksum);

    Ok((result, baseline_targets))
}

pub async fn test_parameter_variations(
    pool: &sqlx::PgPool,
    config: &SqlConfig,
    best_sql: &str,
) {
    if best_sql == config.query {
        return;
    }

    if !best_sql.contains("$1") {
        return;
    }

    if config.param_variations.is_empty() {
        info!("Skipping parameter variation test (no param_variations configured)");
        return;
    }

    info!(
        "Testing query stability with {} parameter variations...",
        config.param_variations.len()
    );

    let mut times: Vec<f64> = Vec::new();

    for (i, params) in config.param_variations.iter().enumerate() {
        let varied_sql = substitute_params(best_sql, params);

        let mut tx = match pool.begin().await {
            Ok(tx) => tx,
            Err(e) => {
                warn!("  Variation {}: failed to begin transaction: {}", i + 1, e);
                continue;
            }
        };
        let _ = sqlx::query(&format!(
            "SET LOCAL statement_timeout = '{}'",
            config.bench_timeout_sec.saturating_mul(1000)
        ))
        .execute(&mut *tx)
        .await;

        let start = Instant::now();
        match sqlx::query(&varied_sql).fetch_all(&mut *tx).await {
            Ok(_) => {
                let elapsed = start.elapsed().as_secs_f64() * 1000.0;
                info!("  Variation {}: {:.2}ms", i + 1, elapsed);
                times.push(elapsed);
            }
            Err(e) => {
                warn!("  Variation {} failed: {}", i + 1, e);
            }
        }

        if let Err(e) = tx.rollback().await {
            warn!("  Variation {}: failed to rollback: {}", i + 1, e);
        }
    }

    if times.len() >= 2 {
        let max_time = times.iter().cloned().fold(0.0, f64::max);
        let min_time = times.iter().cloned().fold(f64::MAX, f64::min);
        let variance = (max_time - min_time) / min_time * 100.0;

        if variance > 50.0 {
            warn!(
                "Query performance varies significantly across parameters ({:.1}% variance)",
                variance
            );
        } else {
            info!(
                "Query performance is stable across parameter variations ({:.1}% variance)",
                variance
            );
        }
    }
}

fn substitute_params(sql: &str, params: &[String]) -> String {
    let mut result = sql.to_string();
    for (i, param) in params.iter().enumerate() {
        let placeholder = format!("${}", i + 1);
        result = result.replace(&placeholder, param);
    }
    result
}
