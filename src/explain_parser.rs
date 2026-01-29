use regex::Regex;
use once_cell::sync::Lazy;

use crate::types::{
    OptimizationCategory, ParsedPlan, PlanNode, PlanNodeType, ProblemDiagnosis,
};

// Pre-compiled regexes for parsing EXPLAIN output
static NODE_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(\s*)->\s*(.+?)\s+\(cost=([0-9.]+)\.\.([0-9.]+)\s+rows=(\d+)").unwrap()
});

static ROOT_NODE_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(\s*)([A-Z][a-zA-Z\s]+)\s+\(cost=([0-9.]+)\.\.([0-9.]+)\s+rows=(\d+)").unwrap()
});

static ACTUAL_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"actual time=([0-9.]+)\.\.([0-9.]+)\s+rows=(\d+)\s+loops=(\d+)").unwrap()
});

static TABLE_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:on|Scan on)\s+(\w+)").unwrap()
});

static INDEX_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:using|Index)\s+(\w+)").unwrap()
});

static FILTER_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"Filter:\s+(.+)$").unwrap()
});

static ROWS_REMOVED_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"Rows Removed by Filter:\s+(\d+)").unwrap()
});

static BUFFERS_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"Buffers:\s+shared hit=(\d+)(?:\s+read=(\d+))?").unwrap()
});

static JOIN_COND_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:Hash Cond|Join Filter|Merge Cond):\s+(.+)$").unwrap()
});

static PLANNING_TIME_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"Planning Time:\s+([0-9.]+)\s+ms").unwrap()
});

static EXECUTION_TIME_PATTERN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"Execution Time:\s+([0-9.]+)\s+ms").unwrap()
});

pub fn parse_explain_text(explain_output: &str) -> ParsedPlan {
    let mut nodes = Vec::new();
    let mut current_node: Option<PlanNode> = None;
    let mut planning_time_ms = 0.0;
    let mut execution_time_ms = 0.0;
    let lines: Vec<&str> = explain_output.lines().collect();

    for line in &lines {
        // Check for planning/execution time
        if let Some(caps) = PLANNING_TIME_PATTERN.captures(line) {
            planning_time_ms = caps[1].parse().unwrap_or(0.0);
            continue;
        }
        if let Some(caps) = EXECUTION_TIME_PATTERN.captures(line) {
            execution_time_ms = caps[1].parse().unwrap_or(0.0);
            continue;
        }

        // Try to match a plan node (either root or child)
        let node_match = NODE_PATTERN.captures(line)
            .or_else(|| ROOT_NODE_PATTERN.captures(line));

        if let Some(caps) = node_match {
            // Save previous node if exists
            if let Some(node) = current_node.take() {
                nodes.push(node);
            }

            let indent = caps[1].len();
            let depth = indent / 2; // Typically 2 spaces per level
            let node_text = &caps[2];
            let start_cost: f64 = caps[3].parse().unwrap_or(0.0);
            let end_cost: f64 = caps[4].parse().unwrap_or(0.0);
            let estimated_rows: f64 = caps[5].parse().unwrap_or(0.0);

            let node_type = PlanNodeType::from_str(node_text);
            let table_name = TABLE_PATTERN.captures(node_text).map(|c| c[1].to_string());
            let index_name = INDEX_PATTERN.captures(node_text).map(|c| c[1].to_string());

            current_node = Some(PlanNode {
                node_type,
                table_name,
                index_name,
                filter: None,
                join_condition: None,
                estimated_cost: end_cost - start_cost,
                estimated_rows,
                actual_time_ms: 0.0,
                actual_rows: 0,
                loops: 1,
                rows_removed_by_filter: None,
                shared_hit_blocks: 0,
                shared_read_blocks: 0,
                depth,
            });
            continue;
        }

        // Parse additional info for current node
        if let Some(ref mut node) = current_node {
            // Actual time and rows
            if let Some(caps) = ACTUAL_PATTERN.captures(line) {
                node.actual_time_ms = caps[2].parse().unwrap_or(0.0);
                node.actual_rows = caps[3].parse().unwrap_or(0);
                node.loops = caps[4].parse().unwrap_or(1);
            }

            // Filter
            if let Some(caps) = FILTER_PATTERN.captures(line) {
                node.filter = Some(caps[1].to_string());
            }

            // Rows removed by filter
            if let Some(caps) = ROWS_REMOVED_PATTERN.captures(line) {
                node.rows_removed_by_filter = Some(caps[1].parse().unwrap_or(0));
            }

            // Buffers
            if let Some(caps) = BUFFERS_PATTERN.captures(line) {
                node.shared_hit_blocks = caps[1].parse().unwrap_or(0);
                node.shared_read_blocks = caps.get(2)
                    .map(|m| m.as_str().parse().unwrap_or(0))
                    .unwrap_or(0);
            }

            // Join condition
            if let Some(caps) = JOIN_COND_PATTERN.captures(line) {
                node.join_condition = Some(caps[1].to_string());
            }
        }
    }

    // Don't forget the last node
    if let Some(node) = current_node {
        nodes.push(node);
    }

    // Calculate totals
    let total_cost = nodes.first().map(|n| n.estimated_cost).unwrap_or(0.0);
    let total_time_ms = nodes.first()
        .map(|n| n.actual_time_ms * n.loops as f64)
        .unwrap_or(0.0);

    ParsedPlan {
        nodes,
        total_cost,
        total_time_ms,
        planning_time_ms,
        execution_time_ms,
    }
}

/// Check for sequential scans on large tables
fn diagnose_seq_scans(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    for (idx, node) in plan.nodes.iter().enumerate() {
        if node.node_type != PlanNodeType::SeqScan || node.actual_rows <= 1000 {
            continue;
        }

        let severity = (node.actual_time_ms * node.loops as f64) / plan.total_time_ms.max(1.0);
        if severity <= 0.1 {
            continue;
        }

        let table_name = node.table_name.as_deref().unwrap_or("unknown");
        let mut suggested_column: Option<String> = None;
        let mut join_context = String::new();

        // Find parent join condition
        for parent_idx in (0..idx).rev() {
            let parent = &plan.nodes[parent_idx];
            if parent.depth < node.depth {
                if let Some(ref cond) = parent.join_condition {
                    join_context = format!(" (Join condition: {})", cond);
                    let cond_clean = cond.trim_matches(|c| c == '(' || c == ')');
                    if let Some((left, right)) = cond_clean.split_once('=') {
                        for part in [left.trim(), right.trim()] {
                            if part.contains('.') {
                                let parts: Vec<&str> = part.split('.').collect();
                                if parts.len() == 2 {
                                    let alias = parts[0].to_lowercase();
                                    let col = parts[1];
                                    let table_lower = table_name.to_lowercase();
                                    if table_lower.starts_with(&alias)
                                        || alias.starts_with(&table_lower[..table_lower.len().min(3)])
                                    {
                                        suggested_column = Some(col.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
                break;
            }
        }

        let suggestion = if let Some(ref col) = suggested_column {
            format!("CREATE INDEX idx_{table}_{col} ON {table}({col})", table = table_name, col = col)
        } else if let Some(ref filter) = node.filter {
            format!("Add an index on the filter column: {}", filter)
        } else {
            "Add an index on the joined column".to_string()
        };

        problems.push(ProblemDiagnosis {
            category: OptimizationCategory::MissingIndex,
            severity,
            description: format!(
                "Sequential scan on '{}' reading {} rows ({}% of query time){}",
                table_name,
                node.actual_rows,
                (severity * 100.0) as i32,
                join_context
            ),
            affected_tables: node.table_name.iter().cloned().collect(),
            suggested_approach: suggestion,
        });
    }

    problems
}

/// Check for high filter ratios (index not selective enough)
fn diagnose_high_filter_ratios(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    for node in &plan.nodes {
        let Some(removed) = node.rows_removed_by_filter else { continue };
        let total = node.actual_rows + removed;
        if total == 0 {
            continue;
        }

        let filter_ratio = removed as f64 / total as f64;
        if filter_ratio > 0.5 && removed > 100 {
            let severity = (node.actual_time_ms * node.loops as f64) / plan.total_time_ms.max(1.0);
            problems.push(ProblemDiagnosis {
                category: OptimizationCategory::HighFilterRatio,
                severity,
                description: format!(
                    "Filter removed {:.1}% of rows ({} rows) on '{}'",
                    filter_ratio * 100.0,
                    removed,
                    node.table_name.as_deref().unwrap_or("unknown")
                ),
                affected_tables: node.table_name.iter().cloned().collect(),
                suggested_approach: "Consider a more selective index or partial index".to_string(),
            });
        }
    }

    problems
}

/// Check for nested loops with many iterations
fn diagnose_nested_loops(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    for node in &plan.nodes {
        if node.node_type != PlanNodeType::NestedLoop || node.loops <= 100 {
            continue;
        }

        let inner_time: f64 = plan.nodes.iter()
            .filter(|n| n.depth > node.depth)
            .map(|n| n.actual_time_ms * n.loops as f64)
            .sum();

        if inner_time > plan.total_time_ms * 0.3 {
            problems.push(ProblemDiagnosis {
                category: OptimizationCategory::NestedLoopOnLargeSet,
                severity: inner_time / plan.total_time_ms.max(1.0),
                description: format!(
                    "Nested loop with {} iterations consuming significant time",
                    node.loops
                ),
                affected_tables: vec![],
                suggested_approach: "Consider hash join or add index to enable index nested loop".to_string(),
            });
        }
    }

    problems
}

/// Check for expensive sorts
fn diagnose_expensive_sorts(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    for node in &plan.nodes {
        if node.node_type != PlanNodeType::Sort {
            continue;
        }

        let sort_time = node.actual_time_ms * node.loops as f64;
        if sort_time > plan.total_time_ms * 0.2 {
            problems.push(ProblemDiagnosis {
                category: OptimizationCategory::ExpensiveSort,
                severity: sort_time / plan.total_time_ms.max(1.0),
                description: format!(
                    "Sort operation taking {:.1}ms ({:.1}% of query time)",
                    sort_time,
                    (sort_time / plan.total_time_ms.max(1.0)) * 100.0
                ),
                affected_tables: vec![],
                suggested_approach: "Add index matching ORDER BY columns".to_string(),
            });
        }
    }

    problems
}

/// Check for expensive aggregations
fn diagnose_aggregations(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    for node in &plan.nodes {
        if !matches!(node.node_type, PlanNodeType::HashAggregate | PlanNodeType::GroupAggregate) {
            continue;
        }

        let agg_time = node.actual_time_ms * node.loops as f64;
        if agg_time > plan.total_time_ms * 0.3 && node.actual_rows > 10000 {
            problems.push(ProblemDiagnosis {
                category: OptimizationCategory::SuboptimalAggregation,
                severity: agg_time / plan.total_time_ms.max(1.0),
                description: format!(
                    "Aggregation producing {} groups taking {:.1}ms",
                    node.actual_rows, agg_time
                ),
                affected_tables: vec![],
                suggested_approach: "Consider pre-aggregation or index on GROUP BY columns".to_string(),
            });
        }
    }

    problems
}

/// Check for ineffective index usage
fn diagnose_ineffective_indexes(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    for node in &plan.nodes {
        if !matches!(node.node_type, PlanNodeType::IndexScan | PlanNodeType::BitmapHeapScan) {
            continue;
        }

        if let Some(removed) = node.rows_removed_by_filter {
            if removed > node.actual_rows * 2 {
                problems.push(ProblemDiagnosis {
                    category: OptimizationCategory::IneffectiveIndex,
                    severity: 0.5,
                    description: format!(
                        "Index on '{}' not selective enough - {} rows filtered after index scan",
                        node.table_name.as_deref().unwrap_or("unknown"),
                        removed
                    ),
                    affected_tables: node.table_name.iter().cloned().collect(),
                    suggested_approach: "Use a more selective composite index or partial index".to_string(),
                });
            }
        }
    }

    problems
}

/// Check for bad join order
fn diagnose_bad_join_order(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    for node in &plan.nodes {
        if node.node_type == PlanNodeType::NestedLoop && node.actual_rows > 0 && node.loops > 1000 {
            problems.push(ProblemDiagnosis {
                category: OptimizationCategory::BadJoinOrder,
                severity: 0.6,
                description: format!(
                    "Nested loop with {} iterations suggests suboptimal join order",
                    node.loops
                ),
                affected_tables: vec![],
                suggested_approach: "Consider rewriting JOIN order or adding index to enable hash join".to_string(),
            });
        }
    }

    problems
}

/// Check for too many rows being processed
fn diagnose_too_many_rows(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    for node in &plan.nodes {
        if node.actual_rows > 100000 && node.depth == 0 {
            problems.push(ProblemDiagnosis {
                category: OptimizationCategory::TooManyRows,
                severity: 0.4,
                description: format!(
                    "Query processing {} rows - consider adding LIMIT or more selective filters",
                    node.actual_rows
                ),
                affected_tables: vec![],
                suggested_approach: "Add LIMIT clause or more restrictive WHERE conditions".to_string(),
            });
        }
    }

    problems
}

/// Check for missing statistics (estimated vs actual rows way off)
fn diagnose_missing_statistics(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    for node in &plan.nodes {
        if node.estimated_rows > 0.0 && node.actual_rows > 0 {
            let ratio = (node.actual_rows as f64) / node.estimated_rows;
            if ratio > 10.0 || ratio < 0.1 {
                return vec![ProblemDiagnosis {
                    category: OptimizationCategory::MissingStatistics,
                    severity: 0.3,
                    description: format!(
                        "Row estimate way off for {:?}: estimated {:.0}, actual {} ({:.1}x difference)",
                        node.node_type, node.estimated_rows, node.actual_rows, ratio
                    ),
                    affected_tables: node.table_name.iter().cloned().collect(),
                    suggested_approach: "Run ANALYZE on affected tables to update statistics".to_string(),
                }];
            }
        }
    }
    vec![]
}

/// Diagnose problems from a parsed plan
pub fn diagnose_problems(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    problems.extend(diagnose_seq_scans(plan));
    problems.extend(diagnose_high_filter_ratios(plan));
    problems.extend(diagnose_nested_loops(plan));
    problems.extend(diagnose_expensive_sorts(plan));
    problems.extend(diagnose_aggregations(plan));
    problems.extend(diagnose_ineffective_indexes(plan));
    problems.extend(diagnose_bad_join_order(plan));
    problems.extend(diagnose_too_many_rows(plan));
    problems.extend(diagnose_missing_statistics(plan));

    // If no specific problems found but query is slow, add generic diagnosis
    if problems.is_empty() && plan.total_time_ms > 100.0 {
        problems.push(ProblemDiagnosis {
            category: OptimizationCategory::Unknown,
            severity: 0.2,
            description: format!(
                "Query takes {:.1}ms but no obvious bottleneck identified",
                plan.total_time_ms
            ),
            affected_tables: vec![],
            suggested_approach: "Review query structure and consider index coverage".to_string(),
        });
    }

    // Sort by severity
    problems.sort_by(|a, b| b.severity.partial_cmp(&a.severity).unwrap());
    problems
}

/// Generate a concise bottleneck summary for the LLM
pub fn generate_bottleneck_summary(plan: &ParsedPlan) -> String {
    let mut summary = String::new();

    summary.push_str("QUERY PLAN ANALYSIS:\n");
    summary.push_str(&format!("  Total Time: {:.2}ms (Planning: {:.2}ms, Execution: {:.2}ms)\n",
        plan.total_time_ms, plan.planning_time_ms, plan.execution_time_ms));

    // Check for large sequential scans
    let large_seq_scans = plan.has_seq_scan_on_large_table(1000);
    if !large_seq_scans.is_empty() {
        summary.push_str(&format!("\n  WARNING: {} sequential scan(s) on large tables detected!\n",
            large_seq_scans.len()));
    }

    // Check for high filter ratios
    let high_filter_nodes = plan.has_high_filter_ratio(0.5);
    if !high_filter_nodes.is_empty() {
        summary.push_str(&format!("  WARNING: {} node(s) with high filter ratio (>50% rows discarded)\n",
            high_filter_nodes.len()));
    }

    // Top 3 most expensive nodes
    let bottlenecks = plan.get_bottlenecks(3);
    if !bottlenecks.is_empty() {
        summary.push_str("\nTOP BOTTLENECKS:\n");
        for (i, node) in bottlenecks.iter().enumerate() {
            let node_time = node.actual_time_ms * node.loops as f64;
            let pct = (node_time / plan.total_time_ms.max(1.0)) * 100.0;

            summary.push_str(&format!("  {}. {:?}", i + 1, node.node_type));
            if let Some(ref table) = node.table_name {
                summary.push_str(&format!(" on {}", table));
            }
            summary.push_str(&format!(": {:.2}ms ({:.1}%)", node_time, pct));

            if let Some(removed) = node.rows_removed_by_filter {
                let total = node.actual_rows + removed;
                let ratio = if total > 0 { (removed as f64 / total as f64) * 100.0 } else { 0.0 };
                summary.push_str(&format!(" [filtered {} rows, {:.1}% discarded]", removed, ratio));
            }
            summary.push('\n');

            if let Some(ref filter) = node.filter {
                summary.push_str(&format!("     Filter: {}\n", filter));
            }
            if let Some(ref join_cond) = node.join_condition {
                summary.push_str(&format!("     Join Cond: {}\n", join_cond));
            }
        }
    }

    // Also explicitly highlight any seq scans in joins
    let seq_scan_in_joins: Vec<_> = plan.nodes.iter().enumerate()
        .filter(|(_, n)| n.node_type == PlanNodeType::SeqScan && n.actual_rows > 10000)
        .collect();

    if !seq_scan_in_joins.is_empty() {
        summary.push_str("\nCRITICAL - SEQUENTIAL SCANS IN JOINS:\n");
        for (idx, node) in seq_scan_in_joins {
            let table = node.table_name.as_deref().unwrap_or("unknown");
            summary.push_str(&format!("  - Seq Scan on {} ({} rows)\n", table, node.actual_rows));

            // Find parent join condition
            for parent_idx in (0..idx).rev() {
                let parent = &plan.nodes[parent_idx];
                if parent.depth < node.depth {
                    if let Some(ref cond) = parent.join_condition {
                        summary.push_str(&format!("    Join Cond: {}\n", cond));
                        summary.push_str(&format!("    SUGGESTION: Add index on join column for table '{}'\n", table));
                    }
                    break;
                }
            }
        }
    }

    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_simple_plan() {
        let plan_text = r#"
Seq Scan on users  (cost=0.00..1.50 rows=50 width=100) (actual time=0.010..0.150 rows=50 loops=1)
  Filter: (age > 25)
  Rows Removed by Filter: 25
  Buffers: shared hit=10
Planning Time: 0.100 ms
Execution Time: 0.200 ms
"#;

        let parsed = parse_explain_text(plan_text);
        assert_eq!(parsed.nodes.len(), 1);
        assert_eq!(parsed.nodes[0].node_type, PlanNodeType::SeqScan);
        assert_eq!(parsed.nodes[0].actual_rows, 50);
        assert_eq!(parsed.nodes[0].rows_removed_by_filter, Some(25));
    }
}
