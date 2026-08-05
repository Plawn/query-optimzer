use optimization_framework::types::FailureReason;
use sqlparser::{
    ast::{SetExpr, Statement, TableFactor},
    dialect::PostgreSqlDialect,
    parser::Parser,
};
use std::collections::HashSet;

use crate::types::OptimizationType;

// Re-export from llm-utils for backwards compatibility
pub use llm_utils::extract_json;

pub fn clean_sql(sql: &str) -> String {
    let mut cleaned = sql.trim().to_string();
    while cleaned.ends_with(';') {
        cleaned.pop();
    }
    cleaned
        .replace("```sql", "")
        .replace("```", "")
        .replace("...", "")
}

fn visit_table_factor(factor: &TableFactor, tables: &mut HashSet<String>) {
    match factor {
        TableFactor::Table { name, .. } => {
            let t = name.to_string();
            let clean = t
                .replace('"', "")
                .split('.')
                .next_back()
                .unwrap_or(&t)
                .to_string();
            tables.insert(clean);
        }
        TableFactor::Derived { subquery, .. } => visit_query(subquery, tables),
        TableFactor::NestedJoin {
            table_with_joins, ..
        } => {
            visit_table_factor(&table_with_joins.relation, tables);
            for join in &table_with_joins.joins {
                visit_table_factor(&join.relation, tables);
            }
        }
        _ => {}
    }
}

fn visit_query(query: &sqlparser::ast::Query, tables: &mut HashSet<String>) {
    if let SetExpr::Select(select) = &*query.body {
        for table in &select.from {
            visit_table_factor(&table.relation, tables);
            for join in &table.joins {
                visit_table_factor(&join.relation, tables);
            }
        }
    }
}

pub fn extract_tables_from_sql(sql: &str) -> HashSet<String> {
    let dialect = PostgreSqlDialect {};
    let mut tables = HashSet::new();
    if let Ok(ast) = Parser::parse_sql(&dialect, sql) {
        for statement in ast {
            if let Statement::Query(q) = statement {
                visit_query(&q, &mut tables);
            }
        }
    }
    tables
}

pub fn categorize_db_error(err: &str) -> FailureReason {
    if err.contains("syntax") {
        FailureReason::Syntax(err.to_string())
    } else if err.contains("timeout") || err.contains("canceling statement") {
        FailureReason::Timeout
    } else {
        FailureReason::Runtime(err.to_string())
    }
}

pub fn parse_optimization_type(s: Option<&str>) -> Option<OptimizationType> {
    match s?.to_lowercase().as_str() {
        "addindex" | "add_index" => Some(OptimizationType::AddIndex),
        "addcoveringindex" | "add_covering_index" => Some(OptimizationType::AddCoveringIndex),
        "addcompositeindex" | "add_composite_index" => Some(OptimizationType::AddCompositeIndex),
        "addpartialindex" | "add_partial_index" => Some(OptimizationType::AddPartialIndex),
        "rewritesubquery" | "rewrite_subquery" => Some(OptimizationType::RewriteSubquery),
        "rewritejoin" | "rewrite_join" => Some(OptimizationType::RewriteJoin),
        "changejoinorder" | "change_join_order" => Some(OptimizationType::ChangeJoinOrder),
        "addlimit" | "add_limit" => Some(OptimizationType::AddLimit),
        "useexists" | "use_exists" => Some(OptimizationType::UseExists),
        "addmaterialization" | "add_materialization" => Some(OptimizationType::AddMaterialization),
        other => Some(OptimizationType::Other(other.to_string())),
    }
}
