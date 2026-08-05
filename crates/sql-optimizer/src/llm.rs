use anyhow::Result;
use async_openai::{config::AzureConfig, Client};
use optimization_framework::types::FailureReason;
use optimization_framework::EvalResult;

use crate::backend::DatabaseBackend;
use crate::types::{LlmCandidate, LlmProposal, SqlMetrics};
use optimization_framework::OptimizationHistory;

async fn send_llm_request(
    llm_client: &Client<AzureConfig>,
    system_prompt: String,
    user_content: String,
) -> Result<Vec<LlmCandidate>> {
    let proposal: LlmProposal =
        llm_utils::send_chat_completion_json(llm_client, system_prompt, user_content).await?;
    Ok(proposal.candidates)
}

fn build_plan_analysis<B: DatabaseBackend>(
    parsed_plan: Option<&B::PlanRepr>,
    current_best: &EvalResult<SqlMetrics<B::PlanRepr>>,
) -> String {
    if let Some(plan) = parsed_plan {
        B::bottleneck_summary(plan)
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

fn build_failure_log<P>(previous_attempts: &[EvalResult<SqlMetrics<P>>]) -> String {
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

fn generate_diagnosis_context<B: DatabaseBackend>(plan: &B::PlanRepr) -> String {
    let problems = B::diagnose_problems(plan);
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

pub async fn generate_candidates<B: DatabaseBackend>(
    llm_client: &Client<AzureConfig>,
    schema: &B::SchemaInfo,
    current_best: &EvalResult<SqlMetrics<B::PlanRepr>>,
    previous_attempts: &[EvalResult<SqlMetrics<B::PlanRepr>>],
    parsed_plan: Option<&B::PlanRepr>,
    history: &OptimizationHistory,
    phase_guidance: &str,
) -> Result<Vec<LlmCandidate>> {
    let schema_context = B::schema_to_llm_context(schema);
    let history_context = history.to_context_string();

    let failure_log = build_failure_log(previous_attempts);
    let plan_analysis = build_plan_analysis::<B>(parsed_plan, current_best);
    let diagnosis = parsed_plan
        .map(generate_diagnosis_context::<B>)
        .unwrap_or_default();
    let skip_guidance = build_skip_guidance(history);

    let system_prompt = format!(
        r#"You are a {expert_role}.

{schema_context}

{few_shot}

{history_context}

CURRENT PHASE: {phase}

{json_rules}
5. "analysis" MUST include:
   - The specific bottleneck you identified (node type, table, time)
   - WHY your solution addresses it
   - Expected improvement rationale
6. "optimization_type": One of: {opt_types}

CRITICAL: Do NOT repeat failed approaches. Study the failures below.
"#,
        expert_role = B::expert_role(),
        schema_context = schema_context,
        few_shot = B::few_shot_examples(),
        history_context = history_context,
        phase = phase_guidance,
        json_rules = JSON_OUTPUT_RULES,
        opt_types = B::optimization_type_list(),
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

    send_llm_request(llm_client, system_prompt, user_content).await
}

pub async fn generate_incremental_candidates<B: DatabaseBackend>(
    llm_client: &Client<AzureConfig>,
    schema: &B::SchemaInfo,
    current_best: &EvalResult<SqlMetrics<B::PlanRepr>>,
    parsed_plan: Option<&B::PlanRepr>,
) -> Result<Vec<LlmCandidate>> {
    let schema_context = B::schema_to_llm_context(schema);
    let plan_analysis = build_plan_analysis::<B>(parsed_plan, current_best);

    let system_prompt = format!(
        r#"You are a {expert_role}.

{schema_context}

TASK: Generate SINGLE, ISOLATED optimizations to test individually.

{json_rules}
5. Each candidate should have EXACTLY ONE change from the original:
   - Either ONE new index (no SQL changes)
   - Or ONE SQL rewrite (no new indexes)
6. This isolates the impact of each optimization

Generate 3 candidates, each testing ONE specific optimization.
"#,
        expert_role = B::expert_role(),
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

    send_llm_request(llm_client, system_prompt, user_content).await
}

pub async fn generate_combined_candidates<B: DatabaseBackend>(
    llm_client: &Client<AzureConfig>,
    schema: &B::SchemaInfo,
    original_sql: &str,
    successful_attempts: &[&EvalResult<SqlMetrics<B::PlanRepr>>],
) -> Result<Vec<LlmCandidate>> {
    if successful_attempts.is_empty() {
        return Ok(vec![]);
    }

    let schema_context = B::schema_to_llm_context(schema);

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
        r#"You are a {expert_role}.

{schema_context}

TASK: Combine the most successful optimizations into unified solutions.

{json_rules}
5. Combine indexes and SQL changes that worked well together
6. Each combined solution should include ALL beneficial changes
"#,
        expert_role = B::expert_role(),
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

    send_llm_request(llm_client, system_prompt, user_content).await
}
