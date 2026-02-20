use sqlparser::{
    ast::{SetExpr, Statement, TableFactor},
    dialect::PostgreSqlDialect,
    parser::Parser,
};
use std::collections::HashSet;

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
                .last()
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
