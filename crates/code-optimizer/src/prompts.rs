use crate::types::{CodeConfig, CodePhase, Issue, IssueSeverity};

/// Build the audit prompt for the LLM evaluator.
///
/// This prompt is critical for convergence: it must produce consistent,
/// calibrated scores. An overly aggressive auditor will find phantom issues
/// and prevent the optimizer from converging.
pub fn build_audit_prompt(config: &CodeConfig, target_files: &[String]) -> String {
    let files_list = if target_files.is_empty() {
        "all files matching the configured target globs".to_string()
    } else {
        target_files.join(", ")
    };

    let mut prompt = format!(
        r#"You are a pragmatic code auditor. Analyze the following files for real, actionable issues.

Files to audit: {files_list}

## Severity calibration

Be strict about severity — only flag issues you are confident about:

- **critical**: Exploitable security vulnerabilities, data loss risks, crashes in production.
  NOT: theoretical issues, defense-in-depth suggestions, or "what if" scenarios.
- **high**: Bugs that will cause wrong behavior, resource leaks that will cause OOM,
  authentication bypasses. Must be a real defect, not a style preference.
- **medium**: Missing error handling that will cause bad UX, inefficient patterns that
  matter at actual scale (not micro-optimizations), real code duplication across files
  (identical or near-identical functions/blocks, even if short).
- **low**: Minor improvements that would help but aren't wrong: slightly unclear naming,
  missing early returns, suboptimal but correct algorithms.
- **info**: Suggestions and notes. Style preferences, "consider using X" recommendations.

## Scoring rules

- A codebase with no critical/high issues and only minor improvements starts at 85+.
- A perfect score (100) means "production-ready, no meaningful improvements possible".
  Do NOT give 100 only to trivial hello-world code — real projects can score 90-95.
- Do NOT invent issues to lower the score. If the code is solid, say so.
- Be consistent: the same code audited twice should get scores within ±5 points.

## Output format

Respond ONLY with a JSON object (no markdown fences, no extra text):

{{
  "quality_score": <number 0-100>,
  "issues": [
    {{
      "severity": "<critical|high|medium|low|info>",
      "category": "<security|quality|performance|maintainability|correctness|algorithm|logic|specification>",
      "message": "<specific, actionable description>",
      "rationale": "<briefly explain WHY this is an issue and how it impacts the code>",
      "file": "<file path or null>",
      "line": <line number or null>,
      "source": "llm-audit"
    }}
  ],
  "summary": "<1-2 sentence summary>"
}}

## What NOT to report

- Style-only issues (formatting, naming conventions) unless egregiously misleading
- "Consider adding tests" — that's a project management decision, not a code issue
- Theoretical vulnerabilities that require an already-compromised environment
- Missing documentation or comments
- "This could be refactored" without a concrete problem it causes
"#
    );

    if !config.application_goal.is_empty() {
        prompt.push_str("\n## Application Goal\n\n");
        prompt.push_str("The application being audited is intended to:\n\n");
        prompt.push_str(&config.application_goal);
        prompt.push_str("\n\nUse this context to judge whether the code correctly implements the intended behavior.\n");
    }

    if !config.audit_prompt.is_empty() {
        prompt.push_str("\n## Additional audit instructions\n");
        prompt.push_str(&config.audit_prompt);
        prompt.push('\n');
    }

    prompt
}

/// Build the remediation prompt for generate_candidates.
///
/// Key design: the prompt includes detailed history of past attempts so the LLM
/// doesn't redo/undo the same changes in a loop.
pub fn build_remediation_prompt(
    config: &CodeConfig,
    phase: &CodePhase,
    issues: &[Issue],
    history_context: &str,
    attempts_log: &str,
    target_files: &[String],
) -> String {
    let phase_guidance = phase.get_phase_guidance();

    let files_list = target_files.join("\n  - ");

    let issues_text = build_issues_section(issues);

    let mut prompt = format!(
        r#"You are a senior developer fixing real issues in a codebase. You make precise,
minimal changes that solve specific problems without introducing new ones.

## Current phase
{phase_guidance}

## Target files
  - {files_list}

## {issues_text}

## How to work
1. Read the files that contain the issues listed above
2. For each issue you fix, make the MINIMAL change needed
3. Verify your change doesn't break callers or dependents
4. Move on to the next issue — don't refactor surrounding code

## Rules
- Fix ONLY the issues listed above. Do not "improve" code that isn't broken.
- If an issue is ambiguous or you're not sure, SKIP it. A wrong fix is worse than no fix.
- Do NOT add comments like "// Fixed: ..." or "// SECURITY: ..."
- Do NOT add error handling, validation, or logging beyond what's needed for the fix
- Do NOT rename variables, reorganize imports, or reformat code you didn't change
- Do NOT create new files unless an issue specifically requires it
- Prefer the simplest correct fix over an elegant refactor
"#
    );

    if !config.application_goal.is_empty()
        && matches!(phase, CodePhase::CorrectnessAudit | CodePhase::Combined)
    {
        prompt.push_str("\n## Application Goal\n\n");
        prompt.push_str("The application is intended to:\n\n");
        prompt.push_str(&config.application_goal);
        prompt.push_str("\n\nEnsure fixes maintain correctness with respect to this goal.\n");
    }

    if !config.remediation_prompt.is_empty() {
        prompt.push_str("\n## Additional instructions\n");
        prompt.push_str(&config.remediation_prompt);
        prompt.push('\n');
    }

    // The attempts log is the critical anti-loop mechanism.
    if !attempts_log.is_empty() {
        prompt.push_str(
            r#"
## CRITICAL: Previous attempts — read carefully before making ANY changes

The following changes were already tried. DO NOT repeat approaches that regressed or had no effect.
If a file was already modified without improvement, try a DIFFERENT approach or skip it entirely.

"#,
        );
        prompt.push_str(attempts_log);
        prompt.push('\n');
    }

    if !history_context.is_empty() {
        prompt.push_str("\n## Strategy summary (what works vs. what doesn't)\n");
        prompt.push_str(history_context);
        prompt.push('\n');
    }

    prompt
}

/// Format the issues section with grouping by severity.
fn build_issues_section(issues: &[Issue]) -> String {
    if issues.is_empty() {
        return "Issues\nNo specific issues identified yet. Perform a general audit and fix what you find.".to_string();
    }

    let critical: Vec<_> = issues
        .iter()
        .filter(|i| matches!(i.severity, IssueSeverity::Critical))
        .collect();
    let high: Vec<_> = issues
        .iter()
        .filter(|i| matches!(i.severity, IssueSeverity::High))
        .collect();
    let medium: Vec<_> = issues
        .iter()
        .filter(|i| matches!(i.severity, IssueSeverity::Medium))
        .collect();
    let low_and_info: Vec<_> = issues
        .iter()
        .filter(|i| matches!(i.severity, IssueSeverity::Low | IssueSeverity::Info))
        .collect();

    let mut text = String::from("Issues to fix (ordered by priority)\n");

    let mut idx = 1;
    for (label, group) in [
        ("CRITICAL — fix these first", critical),
        ("HIGH", high),
        ("MEDIUM", medium),
        ("LOW/INFO — fix only if safe and easy", low_and_info),
    ] {
        if group.is_empty() {
            continue;
        }
        text.push_str(&format!("\n### {}\n", label));
        for issue in group.iter().take(15) {
            let location = match (&issue.file, issue.line) {
                (Some(f), Some(l)) => format!(" ({}:{})", f, l),
                (Some(f), None) => format!(" ({})", f),
                _ => String::new(),
            };
            text.push_str(&format!(
                "  {}. [{}] {}{}\n",
                idx, issue.category, issue.message, location,
            ));
            if let Some(ref rationale) = issue.rationale {
                text.push_str(&format!("     Rationale: {}\n", rationale));
            }
            idx += 1;
        }
        if group.len() > 15 {
            text.push_str(&format!("  ... and {} more\n", group.len() - 15));
        }
    }

    text
}
