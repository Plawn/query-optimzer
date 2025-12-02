use anyhow::{anyhow, Result};
use sqlx::{PgPool, Row};
use std::sync::Arc;

use crate::types::AppContext;
use crate::utils::extract_tables_from_sql;

pub async fn get_filtered_schema_summary(pool: &PgPool, query: &str) -> Result<String> {
    let relevant_tables = extract_tables_from_sql(query);
    let mut schema = String::from("DATABASE SCHEMA:\n");

    let tables_to_scan: Vec<String> = if relevant_tables.is_empty() {
        sqlx::query_scalar(
            "SELECT relname FROM pg_stat_user_tables ORDER BY n_tup_ins + n_tup_upd DESC LIMIT 5",
        )
        .fetch_all(pool)
        .await
        .unwrap_or_default()
    } else {
        relevant_tables.into_iter().collect()
    };

    for table in tables_to_scan {
        let row_est: Option<i64> =
            sqlx::query_scalar("SELECT reltuples::bigint FROM pg_class WHERE relname = $1")
                .bind(&table)
                .fetch_optional(pool)
                .await
                .unwrap_or(None);

        if let Some(rows) = row_est {
            schema.push_str(&format!("TABLE: {} (Rows: ~{})\n", table, rows));

            let cols = sqlx::query(
                "SELECT column_name, data_type FROM information_schema.columns \
                 WHERE table_name = $1 AND table_schema = 'public'",
            )
            .bind(&table)
            .fetch_all(pool)
            .await?;

            schema.push_str("  Columns: ");
            let col_strs: Vec<String> = cols
                .iter()
                .map(|r| {
                    format!(
                        "{} {}",
                        r.get::<String, _>("column_name"),
                        r.get::<String, _>("data_type")
                    )
                })
                .collect();
            schema.push_str(&col_strs.join(", "));
            schema.push('\n');

            let indexes = sqlx::query(
                "SELECT indexdef FROM pg_indexes \
                 WHERE schemaname = 'public' AND tablename = $1",
            )
            .bind(&table)
            .fetch_all(pool)
            .await?;

            if !indexes.is_empty() {
                schema.push_str("  Indexes:\n");
                for idx in indexes {
                    schema.push_str(&format!("    - {}\n", idx.get::<String, _>("indexdef")));
                }
            }
            schema.push('\n');
        }
    }
    Ok(schema)
}

pub async fn get_query_plan(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    sql: &str,
) -> Result<String> {
    let explain_sql = format!("EXPLAIN (ANALYZE, BUFFERS, FORMAT TEXT) {}", sql);
    let rows = sqlx::query(&explain_sql).fetch_all(&mut **tx).await?;
    let plan = rows
        .iter()
        .map(|r| r.get::<String, _>(0))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(plan)
}

pub async fn get_checksum(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    query: &str,
) -> Result<(i64, i64)> {
    let upper = query.trim().to_uppercase();
    if upper.starts_with("DROP") || upper.starts_with("ALTER") || upper.starts_with("TRUNCATE") {
        return Err(anyhow!("Unsafe DDL detected"));
    }
    let wrapper = format!(
        "SELECT count(*) as cnt, COALESCE(bit_xor(hashtext(sub_q::text)::bigint), 0) as chk \
         FROM ({}) as sub_q",
        query
    );
    let row = sqlx::query(&wrapper).fetch_one(&mut **tx).await?;
    Ok((row.get("cnt"), row.get("chk")))
}

pub async fn check_hypothetical_utility(
    ctx: &Arc<AppContext>,
    sql: &str,
    index_def: &str,
) -> Result<bool> {
    if !ctx.config.use_hypopg {
        return Ok(true);
    }
    let mut tx = ctx.pool.begin().await?;
    let _ = sqlx::query("CREATE EXTENSION IF NOT EXISTS hypopg")
        .execute(&mut *tx)
        .await;

    let safe_def = index_def.replace("'", "''");
    if let Err(e) = sqlx::query(&format!(
        "SELECT * FROM hypopg_create_index('{}')",
        safe_def
    ))
    .execute(&mut *tx)
    .await
    {
        return Err(anyhow!("HypoPG Error: {}", e));
    }

    let explain = get_query_plan(&mut tx, sql).await?;
    tx.rollback().await?;
    Ok(explain.contains("Index Scan")
        || explain.contains("Index Only Scan")
        || explain.contains("Bitmap Index Scan"))
}
