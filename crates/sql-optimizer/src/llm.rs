use anyhow::Result;
use optimization_framework::types::FailureReason;
use optimization_framework::EvalResult;

use crate::explain_parser::{diagnose_problems, generate_bottleneck_summary};
use crate::types::{
    EnrichedSchema, LlmCandidate, LlmProposal, ParsedPlan, SqlContext, SqlMetrics,
};
use optimization_framework::OptimizationHistory;
use std::sync::Arc;

async fn send_llm_request(
    ctx: &SqlContext,
    system_prompt: String,
    user_content: String,
) -> Result<Vec<LlmCandidate>> {
    let proposal: LlmProposal =
        llm_utils::send_chat_completion_json(&ctx.llm_client, system_prompt, user_content).await?;
    Ok(proposal.candidates)
}

fn build_plan_analysis(
    parsed_plan: Option<&ParsedPlan>,
    current_best: &EvalResult<SqlMetrics>,
) -> String {
    if let Some(plan) = parsed_plan {
        generate_bottleneck_summary(plan)
    } else if let Some(metrics) = &current_best.metrics {
        format!(
            "RAW PLAN:\n{}",
            &metrics.execution_plan[..metrics.execution_plan.len().min(3000)]
        )
    } else {
        "Plan unavailable".to_string()
    }
}

const JSON_OUTPUT_RULES: &str = r#"RULES:
1. OUTPUT JSON ONLY - no markdown, no explanation outside JSON
2. Format: { "candidates": [ { "name": "Short Name", "analysis": "Your reasoning", "sql": "Full SQL", "indexes": ["CREATE INDEX ..."], "optimization_type": "type" } ] }
3. "sql" must be SEMANTICALLY EQUIVALENT (same results)
4. "indexes": NO CONCURRENTLY keyword"#;

fn build_failure_log(previous_attempts: &[EvalResult<SqlMetrics>]) -> String {
    let mut failure_log = String::new();
    for att in previous_attempts.iter().rev().take(4) {
        match &att.failure_reason {
            FailureReason::Syntax(s) => {
                failure_log.push_str(&format!("- SYNTAX ERROR: '{}' -> {}\n", att.name, s));
            }
            FailureReason::Logic(_) => {
                failure_log.push_str(&format!(
                    "- LOGIC ERROR: '{}' -> Results didn't match baseline\n",
                    att.name
                ));
            }
            FailureReason::None => {
                if let Some(imp) = att.improvement_pct {
                    if imp < 0.0 {
                        failure_log.push_str(&format!(
                            "- SLOWER: '{}' was {:.1}% slower\n",
                            att.name, -imp
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    failure_log
}

fn build_skip_guidance(history: &OptimizationHistory) -> String {
    let skip_types: Vec<String> = history
        .failed_categories
        .iter()
        .filter(|(cat, _)| history.should_skip(cat))
        .map(|(cat, count)| format!("{} (failed {} times)", cat, count))
        .collect();

    if skip_types.is_empty() {
        String::new()
    } else {
        format!(
            "\nSKIP THESE APPROACHES (repeatedly failed):\n  - {}\n",
            skip_types.join("\n  - ")
        )
    }
}

fn generate_diagnosis_context(plan: &ParsedPlan) -> String {
    let problems = diagnose_problems(plan);
    if problems.is_empty() {
        return String::new();
    }

    let mut output = String::from("\nDIAGNOSED ISSUES:\n");
    for (i, prob) in problems.iter().take(3).enumerate() {
        output.push_str(&format!(
            "{}. [{:?}] (severity: {:.0}%) {}\n   Suggested: {}\n",
            i + 1,
            prob.category,
            prob.severity * 100.0,
            prob.description,
            prob.suggested_approach
        ));
    }
    output
}

const FEW_SHOT_EXAMPLES: &str = r#"
EXAMPLE OPTIMIZATIONS:

1. MISSING INDEX - Sequential scan with filter
   Problem: Seq Scan on orders filtering on customer_id reading 1M rows
   Solution: CREATE INDEX idx_orders_customer_id ON orders(customer_id)
   Result: Index Scan, 100x faster

2. COMPOSITE INDEX - Multiple conditions
   Problem: Seq Scan on orders with WHERE status='pending' AND created_at > '2024-01-01'
   Solution: CREATE INDEX idx_orders_status_created ON orders(status, created_at)
   Result: Index Scan with both conditions, 50x faster

3. COVERING INDEX - Avoid heap fetches
   Problem: Index Scan on users but still fetching name from heap
   Query: SELECT id, name FROM users WHERE email = 'x@y.com'
   Solution: CREATE INDEX idx_users_email_covering ON users(email) INCLUDE (id, name)
   Result: Index Only Scan, 3x faster

4. PARTIAL INDEX - Selective conditions
   Problem: Index on status but 95% of rows are 'completed'
   Solution: CREATE INDEX idx_orders_pending ON orders(created_at) WHERE status = 'pending'
   Result: Much smaller index, faster scans on pending orders

5. SUBQUERY TO JOIN - Correlated subquery
   Problem: SELECT * FROM a WHERE id IN (SELECT a_id FROM b WHERE x=1)
   Solution: SELECT DISTINCT a.* FROM a JOIN b ON a.id = b.a_id WHERE b.x=1
   Result: Hash Join instead of nested loop, 10x faster

6. EXISTS vs IN - Large subquery results
   Problem: WHERE id IN (SELECT id FROM large_table WHERE ...)
   Solution: WHERE EXISTS (SELECT 1 FROM large_table WHERE large_table.id = main.id AND ...)
   Result: Early termination, faster for existence checks

7. JOIN INDEX - Sequential scan on join column
   Problem: Hash Join with Seq Scan on link_table (1M rows)
            Hash Cond: (link.foreign_id = main.id)
   Solution: CREATE INDEX idx_link_foreign_id ON link_table(foreign_id)
   Result: Index Scan or Nested Loop with Index, 10x faster

8. LARGE TABLE JOIN - Index on foreign key
   Problem: Seq Scan on tag_feedback_link with Hash Cond: (tfl.feedback_id = f.id)
   Solution: CREATE INDEX idx_tag_feedback_link_feedback_id ON tag_feedback_link(feedback_id)
   Result: Enables index-based join strategy, dramatic improvement
"#;

pub async fn generate_candidates(
    ctx: &Arc<SqlContext>,
    schema: &EnrichedSchema,
    current_best: &EvalResult<SqlMetrics>,
    previous_attempts: &[EvalResult<SqlMetrics>],
    parsed_plan: Option<&ParsedPlan>,
    history: &OptimizationHistory,
    phase_guidance: &str,
) -> Result<Vec<LlmCandidate>> {
    let schema_context = schema.to_llm_context();
    let history_context = history.to_context_string();

    let failure_log = build_failure_log(previous_attempts);
    let plan_analysis = build_plan_analysis(parsed_plan, current_best);
    let diagnosis = parsed_plan
        .map(generate_diagnosis_context)
        .unwrap_or_default();
    let skip_guidance = build_skip_guidance(history);

    let system_prompt = format!(
        r#"You are a PostgreSQL Performance Expert specialized in query optimization.

{schema_context}

{few_shot}

{history_context}

CURRENT PHASE: {phase}

{json_rules}
5. "analysis" MUST include:
   - The specific bottleneck you identified (node type, table, time)
   - WHY your solution addresses it
   - Expected improvement rationale
6. "optimization_type": One of: AddIndex, AddCoveringIndex, AddCompositeIndex, AddPartialIndex, RewriteSubquery, RewriteJoin, ChangeJoinOrder, AddLimit, UseExists, Other

CRITICAL: Do NOT repeat failed approaches. Study the failures below.
"#,
        schema_context = schema_context,
        few_shot = FEW_SHOT_EXAMPLES,
        history_context = history_context,
        phase = phase_guidance,
        json_rules = JSON_OUTPUT_RULES,
    );

    let user_content = format!(
        r#"CURRENT BEST SQL:
```sql
{sql}
```

PERFORMANCE: {time:.2}ms average

{plan_analysis}
{diagnosis}
{skip_guidance}
FAILURES TO AVOID:
{failures}

TASK:
Based on the bottleneck analysis and diagnosed issues above, propose 3-4 DIFFERENT optimization strategies.
Each should target a specific issue identified in the plan.
IMPORTANT: Always include at least one index on JOIN columns (foreign keys used in JOIN conditions).
If indexes haven't helped, try query rewrites. If rewrites haven't helped, try combined approaches.
"#,
        sql = current_best
            .metrics
            .as_ref()
            .map(|m| m.sql.as_str())
            .unwrap_or(""),
        time = current_best
            .metrics
            .as_ref()
            .map(|m| m.average_time_ms)
            .unwrap_or(0.0),
        plan_analysis = plan_analysis,
        diagnosis = diagnosis,
        skip_guidance = skip_guidance,
        failures = if failure_log.is_empty() {
            "None yet".to_string()
        } else {
            failure_log
        },
    );

    send_llm_request(&ctx, system_prompt, user_content).await
}

pub async fn generate_incremental_candidates(
    ctx: &Arc<SqlContext>,
    schema: &EnrichedSchema,
    current_best: &EvalResult<SqlMetrics>,
    parsed_plan: Option<&ParsedPlan>,
) -> Result<Vec<LlmCandidate>> {
    let schema_context = schema.to_llm_context();
    let plan_analysis = build_plan_analysis(parsed_plan, current_best);

    let system_prompt = format!(
        r#"You are a PostgreSQL Performance Expert.

{schema_context}

TASK: Generate SINGLE, ISOLATED optimizations to test individually.

{json_rules}
5. Each candidate should have EXACTLY ONE change from the original:
   - Either ONE new index (no SQL changes)
   - Or ONE SQL rewrite (no new indexes)
6. This isolates the impact of each optimization

Generate 3 candidates, each testing ONE specific optimization.
"#,
        schema_context = schema_context,
        json_rules = JSON_OUTPUT_RULES,
    );

    let user_content = format!(
        r#"ORIGINAL SQL:
```sql
{sql}
```

{plan_analysis}

Generate 3 isolated optimizations:
1. One index-only solution (no SQL changes)
2. One SQL-rewrite-only solution (no new indexes)
3. One different index approach
"#,
        sql = current_best
            .metrics
            .as_ref()
            .map(|m| m.sql.as_str())
            .unwrap_or(""),
        plan_analysis = plan_analysis,
    );

    send_llm_request(&ctx, system_prompt, user_content).await
}

pub async fn generate_combined_candidates(
    ctx: &Arc<SqlContext>,
    schema: &EnrichedSchema,
    original_sql: &str,
    successful_attempts: &[&EvalResult<SqlMetrics>],
) -> Result<Vec<LlmCandidate>> {
    if successful_attempts.is_empty() {
        return Ok(vec![]);
    }

    let schema_context = schema.to_llm_context();

    let successful_summary: String = successful_attempts
        .iter()
        .take(5)
        .map(|att| {
            format!(
                "- {}: {:.1}% improvement\n",
                att.name,
                att.improvement_pct.unwrap_or(0.0),
            )
        })
        .collect();

    let system_prompt = format!(
        r#"You are a PostgreSQL Performance Expert.

{schema_context}

TASK: Combine the most successful optimizations into unified solutions.

{json_rules}
5. Combine indexes and SQL changes that worked well together
6. Each combined solution should include ALL beneficial changes
"#,
        schema_context = schema_context,
        json_rules = JSON_OUTPUT_RULES,
    );

    let user_content = format!(
        r#"ORIGINAL SQL:
```sql
{original_sql}
```

SUCCESSFUL OPTIMIZATIONS:
{successful}

Combine compatible optimizations into 1-2 unified solutions that apply multiple improvements together.
"#,
        original_sql = original_sql,
        successful = successful_summary,
    );

    send_llm_request(&ctx, system_prompt, user_content).await
}
