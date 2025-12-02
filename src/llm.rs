use anyhow::{anyhow, Context, Result};
use async_openai::types::{
    ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
    ChatCompletionRequestUserMessageArgs, ChatCompletionResponseFormat,
    ChatCompletionResponseFormatType, CreateChatCompletionRequestArgs,
};
use std::sync::Arc;

use crate::types::{AppContext, CandidateResult, FailureReason, LlmCandidate, LlmProposal};
use crate::utils::extract_json;

pub async fn generate_candidates(
    ctx: &Arc<AppContext>,
    schema: &str,
    current_best: &CandidateResult,
    previous_attempts: &[CandidateResult],
) -> Result<Vec<LlmCandidate>> {
    // Construct concise history focused on errors
    let mut history_log = String::new();
    for att in previous_attempts.iter().rev().take(4) {
        match &att.failure_reason {
            FailureReason::Syntax(s) => {
                history_log.push_str(&format!(
                    "- FAIL (Syntax): '{}' -> Error: {}\n",
                    att.name, s
                ))
            }
            FailureReason::Logic(_) => {
                history_log.push_str(&format!(
                    "- FAIL (Logic): '{}' -> Result mismatch.\n",
                    att.name
                ))
            }
            FailureReason::None => {
                if let Some(imp) = att.improvement_pct {
                    if imp < 0.0 {
                        history_log.push_str(&format!("- SLOWER: '{}' was slower.\n", att.name));
                    }
                }
            }
            _ => {}
        }
    }

    let best_plan_snippet = current_best
        .metrics
        .as_ref()
        .map(|m| &m.execution_plan[..m.execution_plan.len().min(4000)])
        .unwrap_or("N/A");

    let system_prompt = format!(
        r#"You are a PostgreSQL Performance Expert.

        SCHEMA:
        {}

        YOUR GOAL:
        Optimize the provided SQL query to reduce execution time.

        RULES:
        1. JSON OUTPUT ONLY.
        2. Format: {{ "candidates": [ {{ "name": "Short Descriptive Name", "analysis": "Detailed Chain of Thought", "sql": "Valid SQL", "indexes": ["CREATE INDEX ..."] }} ] }}
        3. "analysis": You MUST:
           - Identify specific costly nodes in the plan (e.g., "Sequential Scan on users filter=(age > 50)").
           - Explain WHY the optimization works (e.g., "Composite index allows Index Only Scan").
           - Mention trade-offs if any.
        4. "sql": Must be semantically equivalent (same result set). NO '...' placeholders.
        5. "indexes": Use `CONCURRENTLY` is FORBIDDEN inside this tool. Just `CREATE INDEX`.
        "#,
        schema
    );

    let user_content = format!(
        r#"CURRENT BEST SQL: {}
        AVG TIME: {:.2}ms

        CURRENT EXPLAIN PLAN:
        {}

        FAILURES TO AVOID:
        {}

        TASK:
        Identify the most expensive node in the plan.
        Propose 2 different strategies (e.g., composite index vs covering index vs rewrite).
        "#,
        current_best.sql,
        current_best
            .metrics
            .as_ref()
            .map(|m| m.average_time_ms)
            .unwrap_or(0.0),
        best_plan_snippet,
        history_log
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
        .context("No content")?
        .message
        .content
        .clone()
        .unwrap_or_default();

    let clean = extract_json(&content)?;
    let proposal: LlmProposal =
        serde_json::from_str(&clean).map_err(|e| anyhow!("JSON Error: {}. Raw: {}", e, content))?;
    Ok(proposal.candidates)
}
