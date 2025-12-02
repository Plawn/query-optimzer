use anyhow::{anyhow, Result};
use sqlx::{PgPool, Row};
use std::sync::Arc;

use crate::types::{
    AppContext, ColumnStats, EnrichedSchema, ForeignKey, IndexStats, TableConstraint, TableSchema,
};
use crate::utils::extract_tables_from_sql;

/// Collects enriched schema information including column statistics, index usage, foreign keys, and constraints
pub async fn get_enriched_schema(pool: &PgPool, query: &str) -> Result<EnrichedSchema> {
    let relevant_tables = extract_tables_from_sql(query);

    let tables_to_scan: Vec<String> = if relevant_tables.is_empty() {
        sqlx::query_scalar(
            "SELECT relname::text FROM pg_stat_user_tables ORDER BY n_tup_ins + n_tup_upd DESC LIMIT 5",
        )
        .fetch_all(pool)
        .await
        .unwrap_or_default()
    } else {
        relevant_tables.into_iter().collect()
    };

    let mut tables = Vec::new();

    for table_name in tables_to_scan {
        if let Some(table_schema) = get_table_schema(pool, &table_name).await? {
            tables.push(table_schema);
        }
    }

    Ok(EnrichedSchema { tables })
}

async fn get_table_schema(pool: &PgPool, table_name: &str) -> Result<Option<TableSchema>> {
    // Get basic table info
    let table_info = sqlx::query(
        r#"
        SELECT
            c.reltuples::bigint as row_estimate,
            pg_total_relation_size(c.oid) as total_size_bytes
        FROM pg_class c
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE c.relname = $1 AND n.nspname = 'public'
        "#,
    )
    .bind(table_name)
    .fetch_optional(pool)
    .await?;

    let Some(info) = table_info else {
        return Ok(None);
    };

    let row_estimate: i64 = info.get("row_estimate");
    let total_size_bytes: i64 = info.get("total_size_bytes");

    // Get column statistics from pg_stats and information_schema
    let columns = get_column_stats(pool, table_name).await?;

    // Get index statistics
    let indexes = get_index_stats(pool, table_name).await?;

    // Get foreign keys
    let foreign_keys = get_foreign_keys(pool, table_name).await?;

    // Get constraints
    let constraints = get_constraints(pool, table_name).await?;

    Ok(Some(TableSchema {
        table_name: table_name.to_string(),
        row_estimate,
        total_size_bytes,
        columns,
        indexes,
        foreign_keys,
        constraints,
    }))
}

async fn get_column_stats(pool: &PgPool, table_name: &str) -> Result<Vec<ColumnStats>> {
    let rows = sqlx::query(
        r#"
        SELECT
            c.column_name,
            c.data_type,
            c.is_nullable = 'YES' as is_nullable,
            COALESCE(s.null_frac, 0) as null_fraction,
            COALESCE(s.n_distinct, 0) as n_distinct,
            s.most_common_vals::text as most_common_vals,
            s.correlation
        FROM information_schema.columns c
        LEFT JOIN pg_stats s ON s.tablename = c.table_name
            AND s.attname = c.column_name
            AND s.schemaname = 'public'
        WHERE c.table_name = $1 AND c.table_schema = 'public'
        ORDER BY c.ordinal_position
        "#,
    )
    .bind(table_name)
    .fetch_all(pool)
    .await?;

    let columns = rows
        .iter()
        .map(|r| ColumnStats {
            column_name: r.get("column_name"),
            data_type: r.get("data_type"),
            is_nullable: r.get("is_nullable"),
            null_fraction: r.get::<f32, _>("null_fraction") as f64,
            n_distinct: r.get::<f32, _>("n_distinct") as f64,
            most_common_vals: r.get("most_common_vals"),
            correlation: r.get::<Option<f32>, _>("correlation").map(|v| v as f64),
        })
        .collect();

    Ok(columns)
}

async fn get_index_stats(pool: &PgPool, table_name: &str) -> Result<Vec<IndexStats>> {
    let rows = sqlx::query(
        r#"
        SELECT
            i.indexrelname as index_name,
            pg_get_indexdef(i.indexrelid) as index_def,
            COALESCE(i.idx_scan, 0) as idx_scan,
            COALESCE(i.idx_tup_read, 0) as idx_tup_read,
            COALESCE(i.idx_tup_fetch, 0) as idx_tup_fetch,
            pg_relation_size(i.indexrelid) as size_bytes
        FROM pg_stat_user_indexes i
        WHERE i.relname = $1 AND i.schemaname = 'public'
        ORDER BY i.idx_scan DESC
        "#,
    )
    .bind(table_name)
    .fetch_all(pool)
    .await?;

    let indexes = rows
        .iter()
        .map(|r| IndexStats {
            index_name: r.get("index_name"),
            index_def: r.get("index_def"),
            idx_scan: r.get("idx_scan"),
            idx_tup_read: r.get("idx_tup_read"),
            idx_tup_fetch: r.get("idx_tup_fetch"),
            size_bytes: r.get("size_bytes"),
        })
        .collect();

    Ok(indexes)
}

async fn get_foreign_keys(pool: &PgPool, table_name: &str) -> Result<Vec<ForeignKey>> {
    let rows = sqlx::query(
        r#"
        SELECT
            tc.constraint_name,
            kcu.column_name,
            ccu.table_name AS foreign_table,
            ccu.column_name AS foreign_column
        FROM information_schema.table_constraints AS tc
        JOIN information_schema.key_column_usage AS kcu
            ON tc.constraint_name = kcu.constraint_name
            AND tc.table_schema = kcu.table_schema
        JOIN information_schema.constraint_column_usage AS ccu
            ON ccu.constraint_name = tc.constraint_name
            AND ccu.table_schema = tc.table_schema
        WHERE tc.constraint_type = 'FOREIGN KEY'
            AND tc.table_name = $1
            AND tc.table_schema = 'public'
        "#,
    )
    .bind(table_name)
    .fetch_all(pool)
    .await?;

    let fks = rows
        .iter()
        .map(|r| ForeignKey {
            constraint_name: r.get("constraint_name"),
            column_name: r.get("column_name"),
            foreign_table: r.get("foreign_table"),
            foreign_column: r.get("foreign_column"),
        })
        .collect();

    Ok(fks)
}

async fn get_constraints(pool: &PgPool, table_name: &str) -> Result<Vec<TableConstraint>> {
    let rows = sqlx::query(
        r#"
        SELECT
            tc.constraint_name,
            tc.constraint_type,
            pg_get_constraintdef(pgc.oid) as definition
        FROM information_schema.table_constraints tc
        JOIN pg_constraint pgc ON pgc.conname = tc.constraint_name
        WHERE tc.table_name = $1
            AND tc.table_schema = 'public'
            AND tc.constraint_type IN ('PRIMARY KEY', 'UNIQUE', 'CHECK')
        "#,
    )
    .bind(table_name)
    .fetch_all(pool)
    .await?;

    let constraints = rows
        .iter()
        .map(|r| TableConstraint {
            constraint_name: r.get("constraint_name"),
            constraint_type: r.get("constraint_type"),
            definition: r.get("definition"),
        })
        .collect();

    Ok(constraints)
}

// --- Original functions ---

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

#[allow(dead_code)]
pub async fn get_query_plan_json(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    sql: &str,
) -> Result<String> {
    let explain_sql = format!("EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) {}", sql);
    let rows = sqlx::query(&explain_sql).fetch_all(&mut **tx).await?;
    let plan = rows
        .first()
        .map(|r| r.get::<String, _>(0))
        .unwrap_or_default();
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
