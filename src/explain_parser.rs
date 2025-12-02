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

/// Diagnose problems from a parsed plan
pub fn diagnose_problems(plan: &ParsedPlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    // Check for sequential scans on large tables
    for node in &plan.nodes {
        if node.node_type == PlanNodeType::SeqScan && node.actual_rows > 1000 {
            let severity = (node.actual_time_ms * node.loops as f64) / plan.total_time_ms.max(1.0);
            if severity > 0.1 {
                problems.push(ProblemDiagnosis {
                    category: OptimizationCategory::MissingIndex,
                    severity,
                    description: format!(
                        "Sequential scan on '{}' reading {} rows ({}% of query time)",
                        node.table_name.as_deref().unwrap_or("unknown"),
                        node.actual_rows,
                        (severity * 100.0) as i32
                    ),
                    affected_tables: node.table_name.iter().cloned().collect(),
                    suggested_approach: "Add an index on the filtered/joined columns".to_string(),
                });
            }
        }

        // Check for high filter ratios (index not selective enough)
        if let Some(removed) = node.rows_removed_by_filter {
            let total = node.actual_rows + removed;
            if total > 0 {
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
        }

        // Check for nested loops with many iterations
        if node.node_type == PlanNodeType::NestedLoop && node.loops > 100 {
            let inner_time = plan.nodes.iter()
                .filter(|n| n.depth > node.depth)
                .map(|n| n.actual_time_ms * n.loops as f64)
                .sum::<f64>();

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

        // Check for expensive sorts
        if node.node_type == PlanNodeType::Sort {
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

        // Check for hash aggregations with many groups
        if matches!(node.node_type, PlanNodeType::HashAggregate | PlanNodeType::GroupAggregate) {
            let agg_time = node.actual_time_ms * node.loops as f64;
            if agg_time > plan.total_time_ms * 0.3 && node.actual_rows > 10000 {
                problems.push(ProblemDiagnosis {
                    category: OptimizationCategory::SuboptimalAggregation,
                    severity: agg_time / plan.total_time_ms.max(1.0),
                    description: format!(
                        "Aggregation producing {} groups taking {:.1}ms",
                        node.actual_rows,
                        agg_time
                    ),
                    affected_tables: vec![],
                    suggested_approach: "Consider pre-aggregation or index on GROUP BY columns".to_string(),
                });
            }
        }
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
                summary.push_str(&format!(" [filtered {} rows]", removed));
            }
            summary.push('\n');

            if let Some(ref filter) = node.filter {
                summary.push_str(&format!("     Filter: {}\n", filter));
            }
        }
    }

    // Diagnose specific problems
    let problems = diagnose_problems(plan);
    if !problems.is_empty() {
        summary.push_str("\nIDENTIFIED ISSUES:\n");
        for (i, prob) in problems.iter().take(3).enumerate() {
            summary.push_str(&format!("  {}. [{}] {}\n",
                i + 1,
                format!("{:?}", prob.category).to_uppercase(),
                prob.description
            ));
            summary.push_str(&format!("     -> {}\n", prob.suggested_approach));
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
