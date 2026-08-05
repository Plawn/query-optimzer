use serde::{Deserialize, Serialize};

// --- ClickHouse Schema Types ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChColumnInfo {
    pub name: String,
    pub data_type: String,
    pub codec: Option<String>,
    pub default_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChSkipIndex {
    pub name: String,
    pub expr: String,
    pub index_type: String,
    pub granularity: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChTableSchema {
    pub table_name: String,
    pub engine: String,
    pub sorting_key: String,
    pub partition_key: Option<String>,
    pub primary_key: Option<String>,
    pub row_count: u64,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub parts_count: u64,
    pub columns: Vec<ChColumnInfo>,
    pub skip_indexes: Vec<ChSkipIndex>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ClickHouseSchema {
    pub tables: Vec<ChTableSchema>,
}

impl ClickHouseSchema {
    pub fn to_llm_context(&self) -> String {
        let mut output = String::from("DATABASE SCHEMA (ClickHouse):\n\n");

        for table in &self.tables {
            output.push_str(&format!(
                "TABLE: {} (Engine: {}, Rows: ~{}, Compressed: {} MB, Parts: {})\n",
                table.table_name,
                table.engine,
                table.row_count,
                table.compressed_size / 1024 / 1024,
                table.parts_count,
            ));
            output.push_str(&format!("  ORDER BY: {}\n", table.sorting_key));
            if let Some(ref pk) = table.primary_key {
                output.push_str(&format!("  PRIMARY KEY: {}\n", pk));
            }
            if let Some(ref part) = table.partition_key {
                output.push_str(&format!("  PARTITION BY: {}\n", part));
            }

            output.push_str("  Columns:\n");
            for col in &table.columns {
                let codec_info = col
                    .codec
                    .as_ref()
                    .map(|c| format!(" CODEC({})", c))
                    .unwrap_or_default();
                let default_info = col
                    .default_kind
                    .as_ref()
                    .map(|d| format!(" [{}]", d))
                    .unwrap_or_default();
                output.push_str(&format!(
                    "    - {} {}{}{}\n",
                    col.name, col.data_type, codec_info, default_info
                ));
            }

            if !table.skip_indexes.is_empty() {
                output.push_str("  Skip Indexes:\n");
                for idx in &table.skip_indexes {
                    output.push_str(&format!(
                        "    - {} TYPE {} GRANULARITY {} ({})\n",
                        idx.name, idx.index_type, idx.granularity, idx.expr
                    ));
                }
            }

            output.push('\n');
        }

        output
    }
}

// --- ClickHouse EXPLAIN Plan Types ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClickHousePlanNode {
    pub node_type: String,
    pub description: Option<String>,
    pub children: Vec<ClickHousePlanNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClickHousePlan {
    pub nodes: Vec<ClickHousePlanNode>,
    pub raw_json: String,
}
