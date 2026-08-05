use anyhow::{Result, anyhow};
use clickhouse::Client;
use optimization_framework::EvalResult;
use optimization_framework::types::FailureReason;
use std::time::Instant;
use tracing::{info, instrument, warn};

use super::db::{get_checksum, get_query_plan};
use super::explain::parse_explain_json;
use super::types::ClickHousePlan;
use crate::config::SqlConfig;
use crate::types::{LlmCandidate, SqlMetrics};
use crate::utils::{categorize_db_error, clean_sql, parse_optimization_type};

// ---------------------------------------------------------------------------
// ReversibleDdl — the core invariant
// ---------------------------------------------------------------------------

/// A DDL operation paired with its rollback. This is the only way to execute
/// DDL during benchmarking: you cannot construct a `ReversibleDdl` without
/// providing both the forward and rollback SQL.
struct ReversibleDdl {
    forward: String,
    rollback: String,
    materialize: Option<String>,
}

impl ReversibleDdl {
    /// Build a reversible DDL pair from raw SQL.
    /// Returns `Err` if the DDL cannot be classified or its rollback cannot
    /// be determined — the caller must refuse to execute it.
    fn parse(sql: &str) -> Result<Self> {
        let statement = sql.trim().trim_end_matches(';').trim_end();
        if statement.contains(';') {
            return Err(anyhow!("Multiple DDL statements are not allowed"));
        }

        let upper = statement.to_uppercase();
        let parts: Vec<&str> = statement.split_whitespace().collect();

        // ALTER TABLE <table> ADD INDEX <name> ...
        if upper.starts_with("ALTER TABLE ") && upper.contains(" ADD INDEX ") {
            let table = require_word_after(&parts, "TABLE", statement)?;
            let name = require_word_after(&parts, "INDEX", statement)?;
            return Ok(Self {
                forward: statement.to_string(),
                rollback: format!("ALTER TABLE {} DROP INDEX IF EXISTS {}", table, name),
                materialize: Some(format!("ALTER TABLE {} MATERIALIZE INDEX {}", table, name)),
            });
        }

        // ALTER TABLE <table> ADD PROJECTION <name> ...
        if upper.starts_with("ALTER TABLE ") && upper.contains(" ADD PROJECTION ") {
            let table = require_word_after(&parts, "TABLE", statement)?;
            let name = require_word_after(&parts, "PROJECTION", statement)?;
            return Ok(Self {
                forward: statement.to_string(),
                rollback: format!("ALTER TABLE {} DROP PROJECTION IF EXISTS {}", table, name),
                materialize: Some(format!(
                    "ALTER TABLE {} MATERIALIZE PROJECTION {}",
                    table, name
                )),
            });
        }

        // CREATE [MATERIALIZED] VIEW [IF NOT EXISTS] <name> ...
        if upper.starts_with("CREATE MATERIALIZED VIEW ") || upper.starts_with("CREATE VIEW ") {
            if upper.starts_with("CREATE MATERIALIZED VIEW ") && upper.contains(" TO ") {
                return Err(anyhow!(
                    "Materialized views targeting an existing table are not reversible"
                ));
            }
            let view_name = parse_view_name(&parts)
                .ok_or_else(|| anyhow!("Cannot parse view name from DDL: {}", statement))?;
            validate_identifier(&view_name, statement)?;
            return Ok(Self {
                forward: statement.to_string(),
                rollback: format!("DROP VIEW IF EXISTS {}", view_name),
                materialize: None,
            });
        }

        Err(anyhow!(
            "Unrecognized or non-reversible DDL, refusing to execute: {}",
            statement
        ))
    }
}

// ---------------------------------------------------------------------------
// DdlTransaction — execute forward, guarantee rollback
// ---------------------------------------------------------------------------

/// Collects executed DDL operations and rolls them all back on `rollback()`.
/// No DDL can be executed outside of this struct during benchmarking.
struct DdlTransaction<'a> {
    client: &'a Client,
    /// Only operations whose forward SQL succeeded are stored here,
    /// so rollback only undoes what was actually applied.
    applied: Vec<ReversibleDdl>,
}

impl<'a> DdlTransaction<'a> {
    fn new(client: &'a Client) -> Self {
        Self {
            client,
            applied: Vec::new(),
        }
    }

    /// Parse, validate rollback, execute the forward DDL, and track it.
    /// Returns `Err` if the DDL is unrecognized or if execution fails
    /// Existing objects are rejected so cleanup can never remove an object
    /// that predates this benchmark.
    async fn execute(&mut self, sql: &str) -> Result<(), DdlError> {
        let op = ReversibleDdl::parse(sql).map_err(DdlError::Unrecognized)?;

        match self.client.query(&op.forward).execute().await {
            Ok(_) => {
                let materialize = op.materialize.clone();
                self.applied.push(op);
                if let Some(materialize_sql) = materialize {
                    self.client
                        .query(&materialize_sql)
                        .with_option("mutations_sync", "2")
                        .execute()
                        .await
                        .map_err(|e| DdlError::ExecutionFailed(e.to_string()))?;
                }
                Ok(())
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.to_lowercase().contains("already exists") {
                    Err(DdlError::AlreadyExists(msg))
                } else {
                    Err(DdlError::ExecutionFailed(msg))
                }
            }
        }
    }

    /// Roll back all applied operations in reverse order.
    async fn rollback(self) -> Result<()> {
        let mut failures = Vec::new();
        for op in self.applied.iter().rev() {
            if let Err(e) = self.client.query(&op.rollback).execute().await {
                warn!("DDL rollback failed [{}]: {}", op.rollback, e);
                failures.push(format!("{}: {}", op.rollback, e));
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(anyhow!("{}", failures.join("; ")))
        }
    }
}

enum DdlError {
    /// DDL was not recognized — we refused to execute it.
    Unrecognized(anyhow::Error),
    /// The object predates this benchmark and must never be cleaned up by it.
    AlreadyExists(String),
    /// DDL was recognized but execution failed.
    ExecutionFailed(String),
}

fn validate_ddl_config(config: &SqlConfig, sql: &str) -> Result<()> {
    let crate::config::BackendConfig::ClickHouse(ch) = &config.backend else {
        return Err(anyhow!(
            "ClickHouse backend received non-ClickHouse configuration"
        ));
    };
    if !ch.allow_ddl {
        return Err(anyhow!(
            "ClickHouse DDL is disabled; set allow_ddl: true to opt in"
        ));
    }

    let upper = sql.to_uppercase();
    if upper.contains("PROJECTION") && !ch.use_projections {
        return Err(anyhow!(
            "ClickHouse projections are disabled by configuration"
        ));
    }
    if upper.contains("MATERIALIZED VIEW") && !ch.use_materialized_views {
        return Err(anyhow!(
            "ClickHouse materialized views are disabled by configuration"
        ));
    }
    Ok(())
}

async fn rollback_and_record(
    txn: DdlTransaction<'_>,
    result: &mut EvalResult<SqlMetrics<ClickHousePlan>>,
) {
    if let Err(e) = txn.rollback().await {
        let prior_failure = result.failure_reason.to_string();
        result.failure_reason = FailureReason::Runtime(format!(
            "{}; ClickHouse DDL cleanup failed: {}",
            prior_failure, e
        ));
        result.is_valid = false;
    }
}

// ---------------------------------------------------------------------------
// DDL parsing helpers
// ---------------------------------------------------------------------------

/// Extract the word after `keyword` or return an error referencing the DDL.
fn require_word_after(parts: &[&str], keyword: &str, ddl: &str) -> Result<String> {
    let identifier = parts
        .iter()
        .position(|p| p.to_uppercase() == keyword)
        .and_then(|i| parts.get(i + 1))
        .map(|s| s.to_string())
        .ok_or_else(|| anyhow!("Cannot find {} target in DDL: {}", keyword, ddl))?;
    validate_identifier(&identifier, ddl)?;
    Ok(identifier)
}

fn validate_identifier(identifier: &str, ddl: &str) -> Result<()> {
    if identifier.is_empty()
        || !identifier
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '`' | '"'))
    {
        return Err(anyhow!(
            "Unsupported identifier '{}' in DDL: {}",
            identifier,
            ddl
        ));
    }
    Ok(())
}

/// Parse view name from CREATE [MATERIALIZED] VIEW [IF NOT EXISTS] <name>.
fn parse_view_name(parts: &[&str]) -> Option<String> {
    let pos = parts.iter().position(|p| p.to_uppercase() == "VIEW")?;
    let mut idx = pos + 1;
    // Skip optional IF NOT EXISTS
    if idx + 2 < parts.len()
        && parts[idx].to_uppercase() == "IF"
        && parts[idx + 1].to_uppercase() == "NOT"
        && parts[idx + 2].to_uppercase() == "EXISTS"
    {
        idx += 3;
    }
    parts.get(idx).map(|s| s.to_string())
}

// ---------------------------------------------------------------------------
// Benchmark functions
// ---------------------------------------------------------------------------

#[instrument(skip(client, config, candidate), fields(candidate = %candidate.name))]
pub async fn benchmark_candidate(
    client: &Client,
    config: &SqlConfig,
    candidate: &LlmCandidate,
    baseline_targets: Option<(i64, i64)>,
    baseline_time: Option<f64>,
    attempt_id: usize,
) -> Result<EvalResult<SqlMetrics<ClickHousePlan>>> {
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

    let client = client
        .clone()
        .with_option("max_execution_time", config.bench_timeout_sec.to_string());
    let mut txn = DdlTransaction::new(&client);

    // 1. Execute DDL changes — each one must be reversible or we reject it
    for ddl_sql in &candidate.indexes {
        if let Err(e) = validate_ddl_config(config, ddl_sql) {
            res.failure_reason = FailureReason::DomainSpecific(e.to_string());
            rollback_and_record(txn, &mut res).await;
            return Ok(res);
        }
        match txn.execute(ddl_sql).await {
            Ok(()) => {}
            Err(DdlError::Unrecognized(e)) => {
                res.failure_reason = FailureReason::Runtime(format!("Rejected: {}", e));
                rollback_and_record(txn, &mut res).await;
                return Ok(res);
            }
            Err(DdlError::AlreadyExists(msg)) => {
                res.failure_reason = FailureReason::DomainSpecific(format!(
                    "DDL target already exists; refusing to clean up a pre-existing object: {}",
                    msg
                ));
                rollback_and_record(txn, &mut res).await;
                return Ok(res);
            }
            Err(DdlError::ExecutionFailed(msg)) => {
                res.failure_reason = FailureReason::Runtime(format!("DDL Failed: {}", msg));
                rollback_and_record(txn, &mut res).await;
                return Ok(res);
            }
        }
    }

    // 2. Logic check
    let (cnt, hash) = match get_checksum(&client, &clean_sql_str).await {
        Ok(v) => v,
        Err(e) => {
            res.failure_reason = categorize_db_error(&e.to_string());
            rollback_and_record(txn, &mut res).await;
            return Ok(res);
        }
    };

    if let Some((base_cnt, base_hash)) = baseline_targets
        && (cnt != base_cnt || hash != base_hash)
    {
        res.failure_reason = FailureReason::Logic(format!(
            "Data Mismatch! Got {} rows (expected {}), hash differs",
            cnt, base_cnt
        ));
        rollback_and_record(txn, &mut res).await;
        return Ok(res);
    }

    // 3. Get execution plan
    let plan = get_query_plan(&client, &clean_sql_str)
        .await
        .unwrap_or_else(|_| "Plan Failed".into());
    let parsed_plan = parse_explain_json(&plan);

    // 4. Warmup runs
    for _ in 0..config.warmup_runs {
        let _ = client.query(&clean_sql_str).execute().await;
    }

    // 5. Measurement runs
    let mut durations = Vec::new();
    for _ in 0..config.measure_runs {
        let t0 = Instant::now();
        match client.query(&clean_sql_str).execute().await {
            Ok(_) => {
                durations.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            Err(e) => {
                res.failure_reason = categorize_db_error(&e.to_string());
                rollback_and_record(txn, &mut res).await;
                return Ok(res);
            }
        }
    }

    // 6. Roll back all DDL changes
    rollback_and_record(txn, &mut res).await;
    if !matches!(res.failure_reason, FailureReason::None) {
        return Ok(res);
    }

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
    client: &Client,
    config: &SqlConfig,
) -> Result<(EvalResult<SqlMetrics<ClickHousePlan>>, (i64, i64))> {
    info!("Running baseline...");
    let baseline_cand = LlmCandidate {
        name: "Baseline".into(),
        analysis: "Initial baseline execution".into(),
        sql: config.query.clone(),
        indexes: vec![],
        optimization_type: None,
    };

    let result = benchmark_candidate(client, config, &baseline_cand, None, None, 0).await?;

    if !result.is_valid {
        return Err(anyhow!("Baseline query failed: {}", result.failure_reason));
    }

    let baseline_time = result.metrics.as_ref().unwrap().average_time_ms;
    info!("Baseline: {:.2}ms", baseline_time);

    let timed_client = client
        .clone()
        .with_option("max_execution_time", config.bench_timeout_sec.to_string());
    let (cnt, checksum) = get_checksum(&timed_client, &config.query).await?;
    let _ = cnt;
    let baseline_targets = (result.metrics.as_ref().unwrap().rows_returned, checksum);

    Ok((result, baseline_targets))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_require_word_after() {
        let parts = vec!["ALTER", "TABLE", "events", "ADD", "INDEX", "idx_foo"];
        assert_eq!(require_word_after(&parts, "TABLE", "").unwrap(), "events");
        assert_eq!(require_word_after(&parts, "INDEX", "").unwrap(), "idx_foo");
        assert!(require_word_after(&parts, "MISSING", "test").is_err());
    }

    #[test]
    fn test_parse_view_name_simple() {
        let parts = vec!["CREATE", "MATERIALIZED", "VIEW", "mv_daily"];
        assert_eq!(parse_view_name(&parts).unwrap(), "mv_daily");
    }

    #[test]
    fn test_parse_view_name_if_not_exists() {
        let parts = vec![
            "CREATE",
            "MATERIALIZED",
            "VIEW",
            "IF",
            "NOT",
            "EXISTS",
            "mv_daily",
        ];
        assert_eq!(parse_view_name(&parts).unwrap(), "mv_daily");
    }

    #[test]
    fn index_ddl_has_materialization_and_cleanup() {
        let ddl = ReversibleDdl::parse(
            "ALTER TABLE analytics.events ADD INDEX idx_status status TYPE set(10) GRANULARITY 1",
        )
        .unwrap();
        assert_eq!(
            ddl.materialize.as_deref(),
            Some("ALTER TABLE analytics.events MATERIALIZE INDEX idx_status")
        );
        assert_eq!(
            ddl.rollback,
            "ALTER TABLE analytics.events DROP INDEX IF EXISTS idx_status"
        );
    }

    #[test]
    fn rejects_multiple_statements() {
        assert!(
            ReversibleDdl::parse(
                "ALTER TABLE events ADD INDEX idx_status status TYPE set(10); DROP TABLE events"
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_materialized_view_with_external_target() {
        assert!(
            ReversibleDdl::parse(
                "CREATE MATERIALIZED VIEW mv_events TO existing_target AS SELECT * FROM events"
            )
            .is_err()
        );
    }
}
