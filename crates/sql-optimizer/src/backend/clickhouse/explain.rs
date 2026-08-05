use super::types::{ClickHousePlan, ClickHousePlanNode};
use crate::types::{OptimizationCategory, ProblemDiagnosis};

pub fn parse_explain_json(raw: &str) -> ClickHousePlan {
    let nodes = match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(value) => parse_plan_value(&value),
        Err(_) => vec![],
    };

    ClickHousePlan {
        nodes,
        raw_json: raw.to_string(),
    }
}

fn parse_plan_value(value: &serde_json::Value) -> Vec<ClickHousePlanNode> {
    match value {
        serde_json::Value::Object(map) => {
            let node_type = map
                .get("Node Type")
                .or_else(|| map.get("type"))
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown")
                .to_string();

            let description = map
                .get("Description")
                .or_else(|| map.get("description"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let children = map
                .get("Plans")
                .or_else(|| map.get("plans"))
                .map(|v| parse_plan_value(v))
                .unwrap_or_default();

            vec![ClickHousePlanNode {
                node_type,
                description,
                children,
            }]
        }
        serde_json::Value::Array(arr) => arr.iter().flat_map(parse_plan_value).collect(),
        _ => vec![],
    }
}

pub fn diagnose_problems(plan: &ClickHousePlan) -> Vec<ProblemDiagnosis> {
    let mut problems = Vec::new();

    // Check for full scans in the plan
    check_full_scans(&plan.nodes, &mut problems);

    if problems.is_empty() {
        problems.push(ProblemDiagnosis {
            category: OptimizationCategory::Unknown,
            severity: 0.2,
            description: "No obvious bottleneck identified from EXPLAIN plan".to_string(),
            affected_tables: vec![],
            suggested_approach: "Consider adding skip indexes or reviewing ORDER BY key alignment"
                .to_string(),
        });
    }

    problems.sort_by(|a, b| b.severity.partial_cmp(&a.severity).unwrap());
    problems
}

fn check_full_scans(nodes: &[ClickHousePlanNode], problems: &mut Vec<ProblemDiagnosis>) {
    for node in nodes {
        let nt_lower = node.node_type.to_lowercase();
        if nt_lower.contains("readfrommergetree") || nt_lower.contains("read from") {
            if let Some(ref desc) = node.description {
                if desc.contains("granules") {
                    problems.push(ProblemDiagnosis {
                        category: OptimizationCategory::MissingIndex,
                        severity: 0.7,
                        description: format!(
                            "Full granule read detected: {}",
                            desc
                        ),
                        affected_tables: vec![],
                        suggested_approach:
                            "Add a skip index (minmax, bloom_filter, or set) to reduce granule reads"
                                .to_string(),
                    });
                }
            }
        }
        check_full_scans(&node.children, problems);
    }
}

pub fn generate_bottleneck_summary(plan: &ClickHousePlan) -> String {
    let mut summary = String::from("CLICKHOUSE QUERY PLAN ANALYSIS:\n");

    if plan.nodes.is_empty() {
        summary.push_str("  No plan nodes parsed.\n");
        return summary;
    }

    fn summarize_nodes(nodes: &[ClickHousePlanNode], depth: usize, output: &mut String) {
        for node in nodes {
            let indent = "  ".repeat(depth + 1);
            output.push_str(&format!("{}{}", indent, node.node_type));
            if let Some(ref desc) = node.description {
                output.push_str(&format!(": {}", desc));
            }
            output.push('\n');
            summarize_nodes(&node.children, depth + 1, output);
        }
    }

    summarize_nodes(&plan.nodes, 0, &mut summary);
    summary
}
