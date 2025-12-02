use anyhow::Result;
use regex::Regex;
use once_cell::sync::Lazy;
use std::sync::Arc;
use std::time::Instant;
use tracing::instrument;

use crate::db::{check_hypothetical_utility, get_checksum, get_query_plan};
use crate::explain_parser::parse_explain_text;
use crate::types::{
    AppContext, BenchmarkMetrics, CandidateResult, FailureReason, LlmCandidate, OptimizationType,
};
use crate::utils::clean_sql;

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
        timeout * 1000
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
            let err_str = e.to_string();
            res.failure_reason = if err_str.contains("syntax") {
                FailureReason::Syntax(err_str)
            } else if err_str.contains("timeout") || err_str.contains("canceling statement") {
                FailureReason::Timeout
            } else {
                FailureReason::Runtime(err_str)
            };
            return Ok(res);
        }
    };

    if let Some((base_cnt, base_hash)) = baseline_targets {
        if cnt != base_cnt || hash != base_hash {
            res.failure_reason = FailureReason::Logic(format!(
                "Data Mismatch! Got {} rows (expected {}), hash differs",
                cnt, base_cnt
            ));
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
                let err_str = e.to_string();
                res.failure_reason = if err_str.contains("timeout") || err_str.contains("canceling") {
                    FailureReason::Timeout
                } else {
                    FailureReason::Runtime(err_str)
                };
                return Ok(res);
            }
        }
    }

    tx.rollback().await?;

    durations.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let avg = durations.iter().sum::<f64>() / durations.len() as f64;

    if let Some(base_ms) = baseline_time {
        res.improvement_pct = Some((base_ms - avg) / base_ms * 100.0);
    }

    res.is_valid = true;
    res.metrics = Some(BenchmarkMetrics {
        average_time_ms: avg,
        min_time_ms: *durations.first().unwrap_or(&0.0),
        max_time_ms: *durations.last().unwrap_or(&0.0),
        execution_plan: plan,
        parsed_plan: Some(parsed_plan),
        rows_returned: cnt,
    });

    Ok(res)
}

/// Benchmark with different parameter values to test plan stability
pub async fn benchmark_with_variations(
    ctx: &Arc<AppContext>,
    sql: &str,
    param_variations: &[(&str, &str)], // (placeholder, new_value)
    timeout_sec: u64,
) -> Result<Vec<(String, f64)>> {
    let mut results = Vec::new();

    for (placeholder, value) in param_variations {
        let varied_sql = sql.replace(placeholder, value);
        let mut tx = ctx.pool.begin().await?;

        let _ = sqlx::query(&format!("SET LOCAL statement_timeout = '{}'", timeout_sec * 1000))
            .execute(&mut *tx)
            .await;

        let start = Instant::now();
        match sqlx::query(&varied_sql).fetch_all(&mut *tx).await {
            Ok(_) => {
                let elapsed = start.elapsed().as_secs_f64() * 1000.0;
                results.push((value.to_string(), elapsed));
            }
            Err(_) => {
                results.push((value.to_string(), f64::MAX));
            }
        }

        tx.rollback().await?;
    }

    Ok(results)
}
