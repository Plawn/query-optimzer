use anyhow::{anyhow, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use std::sync::Arc;
use std::time::Instant;
use tracing::{info, instrument, warn};

use crate::db::{check_hypothetical_utility, get_checksum, get_query_plan};
use crate::explain_parser::parse_explain_text;
use crate::types::{
    AppContext, BenchmarkMetrics, CandidateResult, FailureReason, LlmCandidate, OptimizationType,
};
use crate::utils::clean_sql;

/// Maximum acceptable variance (%) across parameter variations before warning.
const PARAM_VARIANCE_WARN_THRESHOLD: f64 = 50.0;

/// Categorize a database error into the appropriate FailureReason
fn categorize_db_error(err: &str) -> FailureReason {
    if err.contains("syntax") {
        FailureReason::Syntax(err.to_string())
    } else if err.contains("timeout") || err.contains("canceling statement") {
        FailureReason::Timeout
    } else {
        FailureReason::Runtime(err.to_string())
    }
}

// Pre-compiled regex for extracting table name from index definition
static TABLE_FROM_INDEX: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)ON\s+([a-zA-Z0-9_.\x22]+)").unwrap()
});

/// Parse optimization type from string
fn parse_optimization_type(s: Option<&str>) -> Option<OptimizationType> {
    match s?.to_lowercase().as_str() {
        "addindex" | "add_index" => Some(OptimizationType::AddIndex),
        "addcoveringindex" | "add_covering_index" => Some(OptimizationType::AddCoveringIndex),
        "addcompositeindex" | "add_composite_index" => Some(OptimizationType::AddCompositeIndex),
        "addpartialindex" | "add_partial_index" => Some(OptimizationType::AddPartialIndex),
        "rewritesubquery" | "rewrite_subquery" => Some(OptimizationType::RewriteSubquery),
        "rewritejoin" | "rewrite_join" => Some(OptimizationType::RewriteJoin),
        "changejoinorder" | "change_join_order" => Some(OptimizationType::ChangeJoinOrder),
        "addlimit" | "add_limit" => Some(OptimizationType::AddLimit),
        "useexists" | "use_exists" => Some(OptimizationType::UseExists),
        "addmaterialization" | "add_materialization" => Some(OptimizationType::AddMaterialization),
        other => Some(OptimizationType::Other(other.to_string())),
    }
}

#[instrument(skip(ctx, candidate), fields(candidate = %candidate.name))]
pub async fn benchmark_candidate(
    ctx: &Arc<AppContext>,
    candidate: &LlmCandidate,
    baseline_targets: Option<(i64, i64)>,
    baseline_time: Option<f64>,
    attempt_id: usize,
    timeout_sec: Option<u64>,
) -> Result<CandidateResult> {
    let timeout = timeout_sec.unwrap_or(ctx.config.bench_timeout_sec);
    let clean_sql_str = clean_sql(&candidate.sql);

    let optimization_type = parse_optimization_type(candidate.optimization_type.as_deref());

    let mut res = CandidateResult {
        id: attempt_id,
        name: candidate.name.clone(),
        analysis: candidate.analysis.clone(),
        sql: clean_sql_str.clone(),
        indexes: candidate.indexes.clone(),
        metrics: None,
        is_valid: false,
        failure_reason: FailureReason::None,
        improvement_pct: None,
        optimization_type,
    };

    // 1. HypoPG Check
    if !candidate.indexes.is_empty() && ctx.config.use_hypopg {
        for idx in &candidate.indexes {
            match check_hypothetical_utility(ctx, &clean_sql_str, idx).await {
                Ok(used) => {
                    if !used {
                        res.failure_reason = FailureReason::HypotheticalReject;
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
    let mut tx = ctx.pool.begin().await?;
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
                // Rollback failed transaction before returning
                if let Err(e) = tx.rollback().await {
                    warn!("Failed to rollback transaction: {}", e);
                }
                return Ok(res);
            }
        }
        // Try to analyze table for stats update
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

    // Parse the plan for analysis
    let parsed_plan = parse_explain_text(&plan);

    // Warmup runs
    for _ in 0..ctx.config.warmup_runs {
        let _ = sqlx::query(&clean_sql_str).fetch_all(&mut *tx).await;
    }

    // Measurement runs
    let mut durations = Vec::new();
    for _ in 0..ctx.config.measure_runs {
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

    // Use trimmed mean (remove min/max outliers) if we have enough samples
    let trimmed_avg = if durations.len() >= 4 {
        let trimmed: Vec<f64> = durations[1..durations.len() - 1].to_vec();
        trimmed.iter().sum::<f64>() / trimmed.len() as f64
    } else {
        durations.iter().sum::<f64>() / durations.len() as f64
    };

    // Use median for even more stability
    let median = if durations.len() % 2 == 0 {
        (durations[durations.len() / 2 - 1] + durations[durations.len() / 2]) / 2.0
    } else {
        durations[durations.len() / 2]
    };

    // Use the more conservative of trimmed mean and median
    let stable_time = trimmed_avg.max(median);

    if let Some(base_ms) = baseline_time {
        res.improvement_pct = Some((base_ms - stable_time) / base_ms * 100.0);
    }

    res.is_valid = true;
    res.metrics = Some(BenchmarkMetrics {
        average_time_ms: stable_time,
        min_time_ms: *durations.first().unwrap_or(&0.0),
        max_time_ms: *durations.last().unwrap_or(&0.0),
        execution_plan: plan,
        parsed_plan: Some(parsed_plan),
        rows_returned: cnt,
    });

    Ok(res)
}

/// Run baseline benchmark and return result with baseline targets for validation.
pub async fn run_baseline(ctx: &Arc<AppContext>) -> Result<(CandidateResult, (i64, i64))> {
    info!("Running baseline...");
    let baseline_cand = LlmCandidate {
        name: "Baseline".into(),
        analysis: "Initial baseline execution".into(),
        sql: ctx.config.query.clone(),
        indexes: vec![],
        optimization_type: None,
    };

    let result = benchmark_candidate(ctx, &baseline_cand, None, None, 0, None).await?;

    if !result.is_valid {
        return Err(anyhow!("Baseline query failed: {}", result.failure_reason));
    }

    let baseline_time = result.metrics.as_ref().unwrap().average_time_ms;
    info!("Baseline: {:.2}ms", baseline_time);

    // Get baseline targets for correctness verification
    let mut tx = ctx.pool.begin().await?;
    let (_, checksum) = get_checksum(&mut tx, &ctx.config.query).await?;
    tx.rollback().await?;
    let baseline_targets = (result.metrics.as_ref().unwrap().rows_returned, checksum);

    Ok((result, baseline_targets))
}


/// Check if query contains $N parameter placeholders.
fn has_param_placeholders(sql: &str) -> bool {
    sql.contains("$1")
}

/// Substitute $1, $2, etc. with provided parameter values.
fn substitute_params(sql: &str, params: &[String]) -> String {
    let mut result = sql.to_string();
    for (i, param) in params.iter().enumerate() {
        let placeholder = format!("${}", i + 1);
        result = result.replace(&placeholder, param);
    }
    result
}

/// Test query stability with parameter variations.
/// Only runs if:
/// 1. Query contains $N placeholders
/// 2. param_variations is configured in config.yaml
pub async fn test_parameter_variations(ctx: &Arc<AppContext>, best_result: &CandidateResult) {
    if best_result.name == "Baseline" {
        return;
    }

    // Skip if no parameter placeholders in query
    if !has_param_placeholders(&best_result.sql) {
        return;
    }

    // Skip if no variations configured
    if ctx.config.param_variations.is_empty() {
        info!("Skipping parameter variation test (no param_variations configured)");
        return;
    }

    info!("Testing query stability with {} parameter variations...", ctx.config.param_variations.len());

    let mut times: Vec<f64> = Vec::new();

    for (i, params) in ctx.config.param_variations.iter().enumerate() {
        let varied_sql = substitute_params(&best_result.sql, params);

        let mut tx = match ctx.pool.begin().await {
            Ok(tx) => tx,
            Err(e) => {
                warn!("  Variation {}: failed to begin transaction: {}", i + 1, e);
                continue;
            }
        };
        let _ = sqlx::query(&format!(
            "SET LOCAL statement_timeout = '{}'",
            ctx.config.bench_timeout_sec.saturating_mul(1000)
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

        if variance > PARAM_VARIANCE_WARN_THRESHOLD {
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
