use anyhow::Result;
use regex::Regex;
use std::sync::Arc;
use std::time::Instant;
use tracing::instrument;

use crate::db::{check_hypothetical_utility, get_checksum, get_query_plan};
use crate::types::{AppContext, BenchmarkMetrics, CandidateResult, FailureReason, LlmCandidate};
use crate::utils::clean_sql;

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
        if let Some(caps) = Regex::new(r"(?i)ON\s+([a-zA-Z0-9_.\x22]+)")
            .unwrap()
            .captures(idx_sql)
        {
            let _ = sqlx::query(&format!("ANALYZE {}", &caps[1]))
                .execute(&mut *tx)
                .await;
        }
    }

    // 3. Logic Check
    let (cnt, hash) = match get_checksum(&mut tx, &clean_sql_str).await {
        Ok(v) => v,
        Err(e) => {
            res.failure_reason = if e.to_string().contains("syntax") {
                FailureReason::Syntax(e.to_string())
            } else {
                FailureReason::Runtime(e.to_string())
            };
            return Ok(res);
        }
    };

    if let Some((base_cnt, base_hash)) = baseline_targets {
        if cnt != base_cnt || hash != base_hash {
            res.failure_reason = FailureReason::Logic(format!(
                "Data Mismatch! Got {} rows, expected {}",
                cnt, base_cnt
            ));
            return Ok(res);
        }
    }

    // 4. Plan & Benchmark
    let plan = get_query_plan(&mut tx, &clean_sql_str)
        .await
        .unwrap_or_else(|_| "Plan Failed".into());

    for _ in 0..ctx.config.warmup_runs {
        let _ = sqlx::query(&clean_sql_str).fetch_all(&mut *tx).await;
    }

    let mut durations = Vec::new();
    for _ in 0..ctx.config.measure_runs {
        let t0 = Instant::now();
        if let Err(e) = sqlx::query(&clean_sql_str).fetch_all(&mut *tx).await {
            res.failure_reason = FailureReason::Runtime(e.to_string());
            return Ok(res);
        }
        durations.push(t0.elapsed().as_secs_f64() * 1000.0);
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
        rows_returned: cnt,
    });

    Ok(res)
}
