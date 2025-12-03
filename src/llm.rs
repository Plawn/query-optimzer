use anyhow::{anyhow, Context, Result};
use async_openai::types::{
    ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
    ChatCompletionRequestUserMessageArgs, ChatCompletionResponseFormat,
    ChatCompletionResponseFormatType, CreateChatCompletionRequestArgs,
};
use std::sync::Arc;

use crate::explain_parser::{diagnose_problems, generate_bottleneck_summary};
use crate::types::{
    AppContext, CandidateResult, EnrichedSchema, FailureReason, LlmCandidate, LlmProposal,
    OptimizationHistory, OptimizationStrategy, ParsedPlan,
};
use crate::utils::extract_json;

/// Generate diagnosis context for LLM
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
    ctx: &Arc<AppContext>,
    schema: &EnrichedSchema,
    current_best: &CandidateResult,
    previous_attempts: &[CandidateResult],
    parsed_plan: Option<&ParsedPlan>,
    history: &OptimizationHistory,
    strategy: &OptimizationStrategy,
) -> Result<Vec<LlmCandidate>> {
    // Build context sections
    let schema_context = schema.to_llm_context();
    let history_context = history.to_llm_context();
    let phase_guidance = strategy.get_phase_guidance();

    // Build failure history
    let mut failure_log = String::new();
    for att in previous_attempts.iter().rev().take(4) {
        match &att.failure_reason {
            FailureReason::Syntax(s) => {
                failure_log.push_str(&format!(
                    "- SYNTAX ERROR: '{}' -> {}\n",
                    att.name, s
                ))
            }
            FailureReason::Logic(_) => {
                failure_log.push_str(&format!(
                    "- LOGIC ERROR: '{}' -> Results didn't match baseline\n",
                    att.name
                ))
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

    // Generate plan analysis with diagnosis
    let (plan_analysis, diagnosis) = if let Some(plan) = parsed_plan {
        (generate_bottleneck_summary(plan), generate_diagnosis_context(plan))
    } else if let Some(metrics) = &current_best.metrics {
        (format!("RAW PLAN:\n{}", &metrics.execution_plan[..metrics.execution_plan.len().min(3000)]), String::new())
    } else {
        ("Plan unavailable".to_string(), String::new())
    };

    // Build skip list from history
    let skip_types: Vec<String> = history.failed_types.iter()
        .filter(|(opt_type, _)| history.should_skip(opt_type))
        .map(|(opt_type, count)| format!("{:?} (failed {} times)", opt_type, count))
        .collect();

    let skip_guidance = if skip_types.is_empty() {
        String::new()
    } else {
        format!("\nSKIP THESE APPROACHES (repeatedly failed):\n  - {}\n", skip_types.join("\n  - "))
    };

    let system_prompt = format!(
        r#"You are a PostgreSQL Performance Expert specialized in query optimization.

{schema_context}

{few_shot}

{history_context}

CURRENT PHASE: {phase}

RULES:
1. OUTPUT JSON ONLY - no markdown, no explanation outside JSON
2. Format: {{ "candidates": [ {{ "name": "Short Name", "analysis": "Your reasoning", "sql": "Full SQL", "indexes": ["CREATE INDEX ..."], "optimization_type": "type" }} ] }}
3. "analysis" MUST include:
   - The specific bottleneck you identified (node type, table, time)
   - WHY your solution addresses it
   - Expected improvement rationale
4. "sql" must be SEMANTICALLY EQUIVALENT (same results)
5. "indexes": NO CONCURRENTLY keyword
6. "optimization_type": One of: AddIndex, AddCoveringIndex, AddCompositeIndex, AddPartialIndex, RewriteSubquery, RewriteJoin, ChangeJoinOrder, AddLimit, UseExists, Other

CRITICAL: Do NOT repeat failed approaches. Study the failures below.
"#,
        schema_context = schema_context,
        few_shot = FEW_SHOT_EXAMPLES,
        history_context = history_context,
        phase = phase_guidance,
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
        sql = current_best.sql,
        time = current_best.metrics.as_ref().map(|m| m.average_time_ms).unwrap_or(0.0),
        plan_analysis = plan_analysis,
        diagnosis = diagnosis,
        skip_guidance = skip_guidance,
        failures = if failure_log.is_empty() { "None yet".to_string() } else { failure_log },
    );

    let request = CreateChatCompletionRequestArgs::default()
        .messages(vec![
            ChatCompletionRequestMessage::System(
                ChatCompletionRequestSystemMessageArgs::default()
                    .content(system_prompt)
                    .build()?,
            ),
            ChatCompletionRequestMessage::User(
                ChatCompletionRequestUserMessageArgs::default()
                    .content(user_content)
                    .build()?,
            ),
        ])
        .response_format(ChatCompletionResponseFormat {
            r#type: ChatCompletionResponseFormatType::JsonObject,
        })
        .temperature(0.2) // Lower for more consistent results
        .build()?;

    let response = ctx
        .llm_client
        .chat()
        .create(request)
        .await
        .context("LLM API Error")?;

    let content = response
        .choices
        .first()
        .context("No response from LLM")?
        .message
        .content
        .clone()
        .unwrap_or_default();

    let clean = extract_json(&content)?;
    let proposal: LlmProposal =
        serde_json::from_str(&clean).map_err(|e| anyhow!("JSON Parse Error: {}. Raw: {}", e, content))?;

    Ok(proposal.candidates)
}

/// Generate incremental candidates - test one change at a time
pub async fn generate_incremental_candidates(
    ctx: &Arc<AppContext>,
    schema: &EnrichedSchema,
    current_best: &CandidateResult,
    parsed_plan: Option<&ParsedPlan>,
) -> Result<Vec<LlmCandidate>> {
    let schema_context = schema.to_llm_context();

    let plan_analysis = if let Some(plan) = parsed_plan {
        generate_bottleneck_summary(plan)
    } else {
        "Plan unavailable".to_string()
    };

    let system_prompt = format!(
        r#"You are a PostgreSQL Performance Expert.

{schema_context}

TASK: Generate SINGLE, ISOLATED optimizations to test individually.

RULES:
1. OUTPUT JSON ONLY
2. Format: {{ "candidates": [ {{ "name": "Specific Change", "analysis": "Why this helps", "sql": "Full SQL", "indexes": ["CREATE INDEX ..."], "optimization_type": "type" }} ] }}
3. Each candidate should have EXACTLY ONE change from the original:
   - Either ONE new index (no SQL changes)
   - Or ONE SQL rewrite (no new indexes)
4. This isolates the impact of each optimization

Generate 3 candidates, each testing ONE specific optimization.
"#,
        schema_context = schema_context,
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
        sql = current_best.sql,
        plan_analysis = plan_analysis,
    );

    let request = CreateChatCompletionRequestArgs::default()
        .messages(vec![
            ChatCompletionRequestMessage::System(
                ChatCompletionRequestSystemMessageArgs::default()
                    .content(system_prompt)
                    .build()?,
            ),
            ChatCompletionRequestMessage::User(
                ChatCompletionRequestUserMessageArgs::default()
                    .content(user_content)
                    .build()?,
            ),
        ])
        .response_format(ChatCompletionResponseFormat {
            r#type: ChatCompletionResponseFormatType::JsonObject,
        })
        .temperature(0.2)
        .build()?;

    let response = ctx
        .llm_client
        .chat()
        .create(request)
        .await
        .context("LLM API Error")?;

    let content = response
        .choices
        .first()
        .context("No response from LLM")?
        .message
        .content
        .clone()
        .unwrap_or_default();

    let clean = extract_json(&content)?;
    let proposal: LlmProposal = serde_json::from_str(&clean)
        .map_err(|e| anyhow!("JSON Parse Error: {}. Raw: {}", e, content))?;

    Ok(proposal.candidates)
}

/// Combine successful optimizations
pub async fn generate_combined_candidates(
    ctx: &Arc<AppContext>,
    schema: &EnrichedSchema,
    original_sql: &str,
    successful_attempts: &[&CandidateResult],
) -> Result<Vec<LlmCandidate>> {
    if successful_attempts.is_empty() {
        return Ok(vec![]);
    }

    let schema_context = schema.to_llm_context();

    let mut successful_summary = String::new();
    for att in successful_attempts.iter().take(5) {
        successful_summary.push_str(&format!(
            "- {}: {:.1}% improvement\n  Indexes: {:?}\n  SQL changes: {}\n",
            att.name,
            att.improvement_pct.unwrap_or(0.0),
            att.indexes,
            if att.sql != original_sql { "Yes" } else { "No" }
        ));
    }

    let system_prompt = format!(
        r#"You are a PostgreSQL Performance Expert.

{schema_context}

TASK: Combine the most successful optimizations into unified solutions.

RULES:
1. OUTPUT JSON ONLY
2. Combine indexes and SQL changes that worked well together
3. Each combined solution should include ALL beneficial changes
"#,
        schema_context = schema_context,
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

    let request = CreateChatCompletionRequestArgs::default()
        .messages(vec![
            ChatCompletionRequestMessage::System(
                ChatCompletionRequestSystemMessageArgs::default()
                    .content(system_prompt)
                    .build()?,
            ),
            ChatCompletionRequestMessage::User(
                ChatCompletionRequestUserMessageArgs::default()
                    .content(user_content)
                    .build()?,
            ),
        ])
        .response_format(ChatCompletionResponseFormat {
            r#type: ChatCompletionResponseFormatType::JsonObject,
        })
        .temperature(0.2)
        .build()?;

    let response = ctx
        .llm_client
        .chat()
        .create(request)
        .await
        .context("LLM API Error")?;

    let content = response
        .choices
        .first()
        .context("No response from LLM")?
        .message
        .content
        .clone()
        .unwrap_or_default();

    let clean = extract_json(&content)?;
    let proposal: LlmProposal = serde_json::from_str(&clean)
        .map_err(|e| anyhow!("JSON Parse Error: {}. Raw: {}", e, content))?;

    Ok(proposal.candidates)
}
