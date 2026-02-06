use anyhow::Result;
use async_openai::{config::AzureConfig, Client};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use std::collections::HashMap;
use std::env;

use crate::config::AppConfig;

// --- Schema Types ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnStats {
    pub column_name: String,
    pub data_type: String,
    pub is_nullable: bool,
    pub null_fraction: f64,
    pub n_distinct: f64, // negative = fraction of rows, positive = actual count
    pub most_common_vals: Option<String>,
    pub correlation: Option<f64>, // physical vs logical ordering correlation
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexStats {
    pub index_name: String,
    pub index_def: String,
    pub idx_scan: i64,      // number of index scans
    pub idx_tup_read: i64,  // tuples read via index
    pub idx_tup_fetch: i64, // tuples fetched via index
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
    pub constraint_type: String, // PRIMARY KEY, UNIQUE, CHECK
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrichedSchema {
    pub tables: Vec<TableSchema>,
}

impl EnrichedSchema {
    pub fn to_llm_context(&self) -> String {
        let mut output = String::from("DATABASE SCHEMA:\n\n");

        for table in &self.tables {
            output.push_str(&format!("TABLE: {} (Rows: ~{}, Size: {} MB)\n",
                table.table_name,
                table.row_estimate,
                table.total_size_bytes / 1024 / 1024
            ));

            // Columns with stats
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
                output.push_str(&format!("    - {} {} {} ({}{}))\n",
                    col.column_name, col.data_type, nullable, distinct, null_pct
                ));
            }

            // Indexes with usage stats
            if !table.indexes.is_empty() {
                output.push_str("  Indexes:\n");
                for idx in &table.indexes {
                    let usage = if idx.idx_scan > 0 {
                        format!("scans: {}, tuples: {}", idx.idx_scan, idx.idx_tup_read)
                    } else {
                        "UNUSED".to_string()
                    };
                    output.push_str(&format!("    - {} [{}]\n      {}\n",
                        idx.index_name, usage, idx.index_def
                    ));
                }
            }

            // Foreign keys
            if !table.foreign_keys.is_empty() {
                output.push_str("  Foreign Keys:\n");
                for fk in &table.foreign_keys {
                    output.push_str(&format!("    - {}.{} -> {}.{}\n",
                        table.table_name, fk.column_name, fk.foreign_table, fk.foreign_column
                    ));
                }
            }

            // Constraints
            if !table.constraints.is_empty() {
                output.push_str("  Constraints:\n");
                for c in &table.constraints {
                    output.push_str(&format!("    - {} ({}): {}\n",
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
        self.nodes.iter()
            .filter(|n| n.node_type == PlanNodeType::SeqScan && n.actual_rows > threshold_rows)
            .collect()
    }

    pub fn has_high_filter_ratio(&self, threshold: f64) -> Vec<&PlanNode> {
        self.nodes.iter()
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
    pub severity: f64, // 0.0 - 1.0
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationAttempt {
    pub optimization_type: OptimizationType,
    pub description: String,
    pub improvement_pct: f64,
    pub success: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OptimizationHistory {
    pub attempts: Vec<OptimizationAttempt>,
    pub successful_types: HashMap<OptimizationType, Vec<f64>>, // type -> improvements
    pub failed_types: HashMap<OptimizationType, usize>,
}

impl OptimizationHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, attempt: OptimizationAttempt) {
        if attempt.success && attempt.improvement_pct > 0.0 {
            self.successful_types
                .entry(attempt.optimization_type.clone())
                .or_default()
                .push(attempt.improvement_pct);
        } else {
            *self.failed_types
                .entry(attempt.optimization_type.clone())
                .or_default() += 1;
        }
        self.attempts.push(attempt);
    }

    pub fn get_best_strategies(&self) -> Vec<(OptimizationType, f64)> {
        let mut results: Vec<_> = self.successful_types.iter()
            .map(|(t, improvements)| {
                let avg = improvements.iter().sum::<f64>() / improvements.len() as f64;
                (t.clone(), avg)
            })
            .collect();
        results.sort_by(|a, b| b.1.total_cmp(&a.1));
        results
    }

    pub fn should_skip(&self, opt_type: &OptimizationType) -> bool {
        // Skip if failed more than 3 times without success
        let failures = self.failed_types.get(opt_type).unwrap_or(&0);
        let successes = self.successful_types.get(opt_type).map(|v| v.len()).unwrap_or(0);
        *failures > 3 && successes == 0
    }

    pub fn to_llm_context(&self) -> String {
        let mut output = String::new();

        if !self.successful_types.is_empty() {
            output.push_str("SUCCESSFUL STRATEGIES:\n");
            for (opt_type, improvements) in self.get_best_strategies().iter().take(5) {
                output.push_str(&format!("  - {:?}: avg {:.1}% improvement\n", opt_type, improvements));
            }
        }

        if !self.failed_types.is_empty() {
            output.push_str("AVOID (repeatedly failed):\n");
            for (opt_type, count) in &self.failed_types {
                if *count > 1 {
                    output.push_str(&format!("  - {:?}: failed {} times\n", opt_type, count));
                }
            }
        }

        output
    }
}

// --- Strategy Adjustment ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OptimizationPhase {
    IndexFocused,      // Start with index optimizations
    QueryRewrite,      // Move to query restructuring
    Combined,          // Try combinations
    Aggressive,        // Try more exotic optimizations
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationStrategy {
    pub phase: OptimizationPhase,
    pub rounds_in_phase: usize,
    pub rounds_without_improvement: usize,
    pub best_improvement_pct: f64,
}

impl Default for OptimizationStrategy {
    fn default() -> Self {
        Self {
            phase: OptimizationPhase::IndexFocused,
            rounds_in_phase: 0,
            rounds_without_improvement: 0,
            best_improvement_pct: 0.0,
        }
    }
}

impl OptimizationStrategy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, improvement: Option<f64>) {
        self.rounds_in_phase += 1;

        if let Some(imp) = improvement {
            if imp > self.best_improvement_pct {
                self.best_improvement_pct = imp;
                self.rounds_without_improvement = 0;
            } else {
                self.rounds_without_improvement += 1;
            }
        } else {
            self.rounds_without_improvement += 1;
        }

        // Transition phases based on progress
        if self.rounds_without_improvement >= 2 {
            self.phase = match self.phase {
                OptimizationPhase::IndexFocused => OptimizationPhase::QueryRewrite,
                OptimizationPhase::QueryRewrite => OptimizationPhase::Combined,
                OptimizationPhase::Combined => OptimizationPhase::Aggressive,
                OptimizationPhase::Aggressive => OptimizationPhase::Aggressive,
            };
            self.rounds_in_phase = 0;
            self.rounds_without_improvement = 0;
        }
    }

    pub fn get_phase_guidance(&self) -> &'static str {
        match self.phase {
            OptimizationPhase::IndexFocused =>
                "Focus on INDEX optimizations: composite indexes, covering indexes, partial indexes.",
            OptimizationPhase::QueryRewrite =>
                "Focus on QUERY REWRITES: subquery to JOIN, EXISTS vs IN, CTE optimization.",
            OptimizationPhase::Combined =>
                "Combine BOTH index and query changes. Try the best performing strategies together.",
            OptimizationPhase::Aggressive =>
                "Try AGGRESSIVE changes: denormalization hints, materialized expressions, major restructuring.",
        }
    }
}

// --- Original Types ---

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct BenchmarkMetrics {
    pub average_time_ms: f64,
    pub min_time_ms: f64,
    pub max_time_ms: f64,
    pub execution_plan: String,
    pub parsed_plan: Option<ParsedPlan>,
    pub rows_returned: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub enum FailureReason {
    None,
    Syntax(String),
    Logic(String),
    Runtime(String),
    HypotheticalReject,
    Timeout,
}

impl std::fmt::Display for FailureReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FailureReason::None => write!(f, "Success"),
            FailureReason::Syntax(s) => write!(f, "Syntax Error: {}", s),
            FailureReason::Logic(s) => write!(f, "Logic Error: {}", s),
            FailureReason::Runtime(s) => write!(f, "Runtime Error: {}", s),
            FailureReason::HypotheticalReject => write!(f, "Planner Rejected Index (HypoPG)"),
            FailureReason::Timeout => write!(f, "Query Timeout"),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CandidateResult {
    pub id: usize,
    pub name: String,
    pub analysis: String,
    pub sql: String,
    pub indexes: Vec<String>,
    pub metrics: Option<BenchmarkMetrics>,
    pub is_valid: bool,
    pub failure_reason: FailureReason,
    pub improvement_pct: Option<f64>,
    pub optimization_type: Option<OptimizationType>,
}

#[derive(Debug, Deserialize)]
pub struct LlmProposal {
    pub candidates: Vec<LlmCandidate>,
}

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

pub struct AppContext {
    pub pool: PgPool,
    pub llm_client: Client<AzureConfig>,
    pub config: AppConfig,
}

impl AppContext {
    /// Create the application context with database pool and LLM client.
    pub async fn new(config: AppConfig) -> Result<Self> {
        use anyhow::Context;

        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect(&config.database_url)
            .await?;

        let azure_config = AzureConfig::new()
            .with_api_base(
                env::var("AZURE_OPENAI_ENDPOINT").context("AZURE_OPENAI_ENDPOINT not set")?,
            )
            .with_api_version("2024-02-15-preview")
            .with_deployment_id(
                env::var("AZURE_DEPLOYMENT_ID").context("AZURE_DEPLOYMENT_ID not set")?,
            )
            .with_api_key(
                env::var("AZURE_OPENAI_API_KEY").context("AZURE_OPENAI_API_KEY not set")?,
            );

        Ok(Self {
            pool,
            llm_client: Client::with_config(azure_config),
            config,
        })
    }
}
