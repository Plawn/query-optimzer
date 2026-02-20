use serde::{Deserialize, Serialize};

use crate::config::SqlConfig;

// --- Schema Types ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnStats {
    pub column_name: String,
    pub data_type: String,
    pub is_nullable: bool,
    pub null_fraction: f64,
    pub n_distinct: f64,
    pub most_common_vals: Option<String>,
    pub correlation: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexStats {
    pub index_name: String,
    pub index_def: String,
    pub idx_scan: i64,
    pub idx_tup_read: i64,
    pub idx_tup_fetch: i64,
    pub size_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForeignKey {
    pub constraint_name: String,
    pub column_name: String,
    pub foreign_table: String,
    pub foreign_column: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableConstraint {
    pub constraint_name: String,
    pub constraint_type: String,
    pub definition: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableSchema {
    pub table_name: String,
    pub row_estimate: i64,
    pub total_size_bytes: i64,
    pub columns: Vec<ColumnStats>,
    pub indexes: Vec<IndexStats>,
    pub foreign_keys: Vec<ForeignKey>,
    pub constraints: Vec<TableConstraint>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EnrichedSchema {
    pub tables: Vec<TableSchema>,
}

impl EnrichedSchema {
    pub fn to_llm_context(&self) -> String {
        let mut output = String::from("DATABASE SCHEMA:\n\n");

        for table in &self.tables {
            output.push_str(&format!(
                "TABLE: {} (Rows: ~{}, Size: {} MB)\n",
                table.table_name,
                table.row_estimate,
                table.total_size_bytes / 1024 / 1024
            ));

            output.push_str("  Columns:\n");
            for col in &table.columns {
                let nullable = if col.is_nullable { "NULL" } else { "NOT NULL" };
                let distinct = if col.n_distinct < 0.0 {
                    format!("{:.1}% unique", -col.n_distinct * 100.0)
                } else {
                    format!("{} distinct", col.n_distinct as i64)
                };
                let null_pct = if col.null_fraction > 0.0 {
                    format!(", {:.1}% nulls", col.null_fraction * 100.0)
                } else {
                    String::new()
                };
                output.push_str(&format!(
                    "    - {} {} {} ({}{}))\n",
                    col.column_name, col.data_type, nullable, distinct, null_pct
                ));
            }

            if !table.indexes.is_empty() {
                output.push_str("  Indexes:\n");
                for idx in &table.indexes {
                    let usage = if idx.idx_scan > 0 {
                        format!("scans: {}, tuples: {}", idx.idx_scan, idx.idx_tup_read)
                    } else {
                        "UNUSED".to_string()
                    };
                    output.push_str(&format!(
                        "    - {} [{}]\n      {}\n",
                        idx.index_name, usage, idx.index_def
                    ));
                }
            }

            if !table.foreign_keys.is_empty() {
                output.push_str("  Foreign Keys:\n");
                for fk in &table.foreign_keys {
                    output.push_str(&format!(
                        "    - {}.{} -> {}.{}\n",
                        table.table_name, fk.column_name, fk.foreign_table, fk.foreign_column
                    ));
                }
            }

            if !table.constraints.is_empty() {
                output.push_str("  Constraints:\n");
                for c in &table.constraints {
                    output.push_str(&format!(
                        "    - {} ({}): {}\n",
                        c.constraint_name, c.constraint_type, c.definition
                    ));
                }
            }

            output.push('\n');
        }

        output
    }
}

// --- EXPLAIN Parsing Types ---

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum PlanNodeType {
    SeqScan,
    IndexScan,
    IndexOnlyScan,
    BitmapIndexScan,
    BitmapHeapScan,
    NestedLoop,
    HashJoin,
    MergeJoin,
    Sort,
    Hash,
    Aggregate,
    GroupAggregate,
    HashAggregate,
    Limit,
    Materialize,
    Gather,
    GatherMerge,
    Unique,
    Append,
    Result,
    SubqueryScan,
    CTE,
    Other(String),
}

impl PlanNodeType {
    pub fn from_str(s: &str) -> Self {
        match s {
            s if s.contains("Seq Scan") => PlanNodeType::SeqScan,
            s if s.contains("Index Only Scan") => PlanNodeType::IndexOnlyScan,
            s if s.contains("Index Scan") => PlanNodeType::IndexScan,
            s if s.contains("Bitmap Index Scan") => PlanNodeType::BitmapIndexScan,
            s if s.contains("Bitmap Heap Scan") => PlanNodeType::BitmapHeapScan,
            s if s.contains("Nested Loop") => PlanNodeType::NestedLoop,
            s if s.contains("Hash Join") => PlanNodeType::HashJoin,
            s if s.contains("Merge Join") => PlanNodeType::MergeJoin,
            s if s.contains("Sort") => PlanNodeType::Sort,
            s if s.contains("Hash") => PlanNodeType::Hash,
            s if s.contains("GroupAggregate") => PlanNodeType::GroupAggregate,
            s if s.contains("HashAggregate") => PlanNodeType::HashAggregate,
            s if s.contains("Aggregate") => PlanNodeType::Aggregate,
            s if s.contains("Limit") => PlanNodeType::Limit,
            s if s.contains("Materialize") => PlanNodeType::Materialize,
            s if s.contains("Gather Merge") => PlanNodeType::GatherMerge,
            s if s.contains("Gather") => PlanNodeType::Gather,
            s if s.contains("Unique") => PlanNodeType::Unique,
            s if s.contains("Append") => PlanNodeType::Append,
            s if s.contains("Result") => PlanNodeType::Result,
            s if s.contains("Subquery Scan") => PlanNodeType::SubqueryScan,
            s if s.contains("CTE") => PlanNodeType::CTE,
            _ => PlanNodeType::Other(s.to_string()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanNode {
    pub node_type: PlanNodeType,
    pub table_name: Option<String>,
    pub index_name: Option<String>,
    pub filter: Option<String>,
    pub join_condition: Option<String>,
    pub estimated_cost: f64,
    pub estimated_rows: f64,
    pub actual_time_ms: f64,
    pub actual_rows: i64,
    pub loops: i64,
    pub rows_removed_by_filter: Option<i64>,
    pub shared_hit_blocks: i64,
    pub shared_read_blocks: i64,
    pub depth: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedPlan {
    pub nodes: Vec<PlanNode>,
    pub total_cost: f64,
    pub total_time_ms: f64,
    pub planning_time_ms: f64,
    pub execution_time_ms: f64,
}

impl ParsedPlan {
    pub fn get_bottlenecks(&self, top_n: usize) -> Vec<&PlanNode> {
        let mut sorted: Vec<_> = self.nodes.iter().collect();
        sorted.sort_by(|a, b| {
            let a_total = a.actual_time_ms * a.loops as f64;
            let b_total = b.actual_time_ms * b.loops as f64;
            b_total.total_cmp(&a_total)
        });
        sorted.into_iter().take(top_n).collect()
    }

    pub fn has_seq_scan_on_large_table(&self, threshold_rows: i64) -> Vec<&PlanNode> {
        self.nodes
            .iter()
            .filter(|n| n.node_type == PlanNodeType::SeqScan && n.actual_rows > threshold_rows)
            .collect()
    }

    pub fn has_high_filter_ratio(&self, threshold: f64) -> Vec<&PlanNode> {
        self.nodes
            .iter()
            .filter(|n| {
                if let Some(removed) = n.rows_removed_by_filter {
                    let total = n.actual_rows + removed;
                    if total > 0 {
                        return (removed as f64 / total as f64) > threshold;
                    }
                }
                false
            })
            .collect()
    }
}

// --- Problem Categorization ---

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum OptimizationCategory {
    MissingIndex,
    IneffectiveIndex,
    BadJoinOrder,
    ExpensiveSort,
    SuboptimalAggregation,
    HighFilterRatio,
    TooManyRows,
    NestedLoopOnLargeSet,
    MissingStatistics,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProblemDiagnosis {
    pub category: OptimizationCategory,
    pub severity: f64,
    pub description: String,
    pub affected_tables: Vec<String>,
    pub suggested_approach: String,
}

// --- Optimization Tracking ---

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum OptimizationType {
    AddIndex,
    AddCoveringIndex,
    AddCompositeIndex,
    AddPartialIndex,
    RewriteSubquery,
    RewriteJoin,
    AddMaterialization,
    ChangeJoinOrder,
    AddLimit,
    UseExists,
    Other(String),
}

impl std::fmt::Display for OptimizationType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OptimizationType::AddIndex => write!(f, "AddIndex"),
            OptimizationType::AddCoveringIndex => write!(f, "AddCoveringIndex"),
            OptimizationType::AddCompositeIndex => write!(f, "AddCompositeIndex"),
            OptimizationType::AddPartialIndex => write!(f, "AddPartialIndex"),
            OptimizationType::RewriteSubquery => write!(f, "RewriteSubquery"),
            OptimizationType::RewriteJoin => write!(f, "RewriteJoin"),
            OptimizationType::AddMaterialization => write!(f, "AddMaterialization"),
            OptimizationType::ChangeJoinOrder => write!(f, "ChangeJoinOrder"),
            OptimizationType::AddLimit => write!(f, "AddLimit"),
            OptimizationType::UseExists => write!(f, "UseExists"),
            OptimizationType::Other(s) => write!(f, "{}", s),
        }
    }
}

// --- SQL Optimization Phase ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SqlPhase {
    IndexFocused,
    QueryRewrite,
    Combined,
    Aggressive,
}

impl SqlPhase {
    pub fn get_phase_guidance(&self) -> &'static str {
        match self {
            SqlPhase::IndexFocused => {
                "Focus on INDEX optimizations: composite indexes, covering indexes, partial indexes."
            }
            SqlPhase::QueryRewrite => {
                "Focus on QUERY REWRITES: subquery to JOIN, EXISTS vs IN, CTE optimization."
            }
            SqlPhase::Combined => {
                "Combine BOTH index and query changes. Try the best performing strategies together."
            }
            SqlPhase::Aggressive => {
                "Try AGGRESSIVE changes: denormalization hints, materialized expressions, major restructuring."
            }
        }
    }
}

// --- Benchmark Metrics ---

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SqlMetrics {
    pub average_time_ms: f64,
    pub min_time_ms: f64,
    pub max_time_ms: f64,
    pub execution_plan: String,
    pub parsed_plan: Option<ParsedPlan>,
    pub rows_returned: i64,
    pub sql: String,
    pub indexes: Vec<String>,
}

// --- SQL Candidate ---

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct LlmCandidate {
    pub name: String,
    #[serde(default)]
    pub analysis: String,
    pub sql: String,
    pub indexes: Vec<String>,
    #[serde(default)]
    pub optimization_type: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LlmProposal {
    pub candidates: Vec<LlmCandidate>,
}

// --- SQL Domain State ---

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SqlState {
    pub schema: Option<EnrichedSchema>,
    pub baseline_targets: Option<(i64, i64)>,
}

// --- Context (internal, not part of Domain) ---

pub struct SqlContext {
    pub pool: sqlx::PgPool,
    pub llm_client: async_openai::Client<async_openai::config::AzureConfig>,
    pub config: SqlConfig,
}
