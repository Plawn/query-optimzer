use anyhow::Result;
use clickhouse::Client;

use super::types::{ChColumnInfo, ChSkipIndex, ChTableSchema, ClickHouseSchema};
use crate::utils::extract_tables_from_sql;

pub async fn get_schema(client: &Client, query: &str) -> Result<ClickHouseSchema> {
    let relevant_tables = extract_tables_from_sql(query);

    let tables_to_scan: Vec<String> = if relevant_tables.is_empty() {
        // Fallback: get most active tables
        let rows = client
            .query(
                "SELECT name FROM system.tables WHERE database = currentDatabase() ORDER BY total_bytes DESC LIMIT 5",
            )
            .fetch_all::<String>()
            .await
            .unwrap_or_default();
        rows
    } else {
        relevant_tables.into_iter().collect()
    };

    let mut tables = Vec::new();

    for table_name in tables_to_scan {
        if let Ok(Some(schema)) = get_table_schema(client, &table_name).await {
            tables.push(schema);
        }
    }

    Ok(ClickHouseSchema { tables })
}

async fn get_table_schema(client: &Client, table_name: &str) -> Result<Option<ChTableSchema>> {
    // Get table metadata
    #[derive(clickhouse::Row, serde::Deserialize)]
    struct TableMeta {
        engine: String,
        sorting_key: String,
        partition_key: String,
        primary_key: String,
        total_rows: u64,
        compressed: u64,
        uncompressed: u64,
        parts: u64,
    }

    let meta = client
        .query(
            "SELECT
                engine,
                sorting_key,
                partition_key,
                primary_key,
                total_rows,
                total_bytes as compressed,
                total_bytes_uncompressed as uncompressed,
                parts_count as parts
            FROM system.tables
            WHERE database = currentDatabase() AND name = ?",
        )
        .bind(table_name)
        .fetch_optional::<TableMeta>()
        .await?;

    let Some(meta) = meta else {
        return Ok(None);
    };

    // Get columns
    #[derive(clickhouse::Row, serde::Deserialize)]
    struct ColumnRow {
        name: String,
        #[serde(rename = "type")]
        data_type: String,
        codec: String,
        default_kind: String,
    }

    let column_rows = client
        .query(
            "SELECT name, type, compression_codec as codec, default_kind
             FROM system.columns
             WHERE database = currentDatabase() AND table = ?
             ORDER BY position",
        )
        .bind(table_name)
        .fetch_all::<ColumnRow>()
        .await?;

    let columns: Vec<ChColumnInfo> = column_rows
        .into_iter()
        .map(|r| ChColumnInfo {
            name: r.name,
            data_type: r.data_type,
            codec: if r.codec.is_empty() {
                None
            } else {
                Some(r.codec)
            },
            default_kind: if r.default_kind.is_empty() {
                None
            } else {
                Some(r.default_kind)
            },
        })
        .collect();

    // Get skip indexes
    #[derive(clickhouse::Row, serde::Deserialize)]
    struct SkipIndexRow {
        name: String,
        expr: String,
        #[serde(rename = "type")]
        index_type: String,
        granularity: u64,
    }

    let skip_index_rows = client
        .query(
            "SELECT name, expr, type, granularity
             FROM system.data_skipping_indices
             WHERE database = currentDatabase() AND table = ?",
        )
        .bind(table_name)
        .fetch_all::<SkipIndexRow>()
        .await
        .unwrap_or_default();

    let skip_indexes: Vec<ChSkipIndex> = skip_index_rows
        .into_iter()
        .map(|r| ChSkipIndex {
            name: r.name,
            expr: r.expr,
            index_type: r.index_type,
            granularity: r.granularity,
        })
        .collect();

    Ok(Some(ChTableSchema {
        table_name: table_name.to_string(),
        engine: meta.engine,
        sorting_key: meta.sorting_key,
        partition_key: if meta.partition_key.is_empty() {
            None
        } else {
            Some(meta.partition_key)
        },
        primary_key: if meta.primary_key.is_empty() {
            None
        } else {
            Some(meta.primary_key)
        },
        row_count: meta.total_rows,
        compressed_size: meta.compressed,
        uncompressed_size: meta.uncompressed,
        parts_count: meta.parts,
        columns,
        skip_indexes,
    }))
}

pub async fn get_query_plan(client: &Client, sql: &str) -> Result<String> {
    let explain_sql = format!("EXPLAIN json = 1 {}", sql);
    let plan = client
        .query(&explain_sql)
        .fetch_one::<String>()
        .await?;
    Ok(plan)
}

pub async fn get_checksum(client: &Client, query: &str) -> Result<(i64, i64)> {
    let upper = query.trim().to_uppercase();
    if upper.starts_with("DROP") || upper.starts_with("ALTER") || upper.starts_with("TRUNCATE") {
        return Err(anyhow::anyhow!("Unsafe DDL detected"));
    }
    let wrapper = format!(
        "SELECT count() as cnt, sipHash64(toString(groupArray(sub_q))) as chk FROM ({}) as sub_q",
        query
    );

    #[derive(clickhouse::Row, serde::Deserialize)]
    struct ChecksumRow {
        cnt: i64,
        chk: i64,
    }

    let row = client
        .query(&wrapper)
        .fetch_one::<ChecksumRow>()
        .await?;
    Ok((row.cnt, row.chk))
}
