use anyhow::Result;
use optimization_framework::EvalResult;

use crate::git::GitManager;
use crate::types::{CodeMetrics, Issue, IssueSeverity, IssueSeverityBreakdown};

/// Generate a markdown report from optimization results.
pub fn generate_report(
    baseline: &EvalResult<CodeMetrics>,
    best: &EvalResult<CodeMetrics>,
    attempts: &[EvalResult<CodeMetrics>],
) -> Result<String> {
    let mut r = String::new();

    r.push_str("# Code Optimization Report\n\n");

    let baseline_metrics = baseline.metrics.as_ref();
    let best_metrics = best.metrics.as_ref();

    // --- Summary table ---
    r.push_str("## Summary\n\n");

    if let (Some(bm), Some(bst)) = (baseline_metrics, best_metrics) {
        let issue_delta = bm.issue_count - bst.issue_count;
        let quality_delta = bst.quality_score - bm.quality_score;
        let improvement_pct = if bm.issue_count > 0.0 {
            (issue_delta / bm.issue_count) * 100.0
        } else {
            0.0
        };

        r.push_str("| Metric | Baseline | Best | Delta |\n");
        r.push_str("|--------|----------|------|-------|\n");
        r.push_str(&format!(
            "| Weighted Issues | {:.1} | {:.1} | {:+.1} ({:+.0}%) |\n",
            bm.issue_count, bst.issue_count, -issue_delta, -improvement_pct,
        ));
        r.push_str(&format!(
            "| Quality Score | {:.0}/100 | {:.0}/100 | {:+.0} |\n",
            bm.quality_score, bst.quality_score, quality_delta,
        ));
        r.push_str(&format!(
            "| Total Issues | {} | {} | {:+} |\n",
            bm.issues.len(),
            bst.issues.len(),
            bst.issues.len() as i64 - bm.issues.len() as i64,
        ));
        r.push_str(&format!("| Rounds | {} |  |  |\n", attempts.len()));

        // --- Severity breakdown ---
        r.push_str("\n### Issue Breakdown by Severity\n\n");
        r.push_str("| Severity | Weight | Baseline | Best | Delta |\n");
        r.push_str("|----------|--------|----------|------|-------|\n");
        for (label, weight, b_count, best_count) in [
            ("Critical", 10.0, bm.issues_by_severity.critical, bst.issues_by_severity.critical),
            ("High", 5.0, bm.issues_by_severity.high, bst.issues_by_severity.high),
            ("Medium", 2.0, bm.issues_by_severity.medium, bst.issues_by_severity.medium),
            ("Low", 1.0, bm.issues_by_severity.low, bst.issues_by_severity.low),
            ("Info", 0.1, bm.issues_by_severity.info, bst.issues_by_severity.info),
        ] {
            let delta = best_count as i64 - b_count as i64;
            r.push_str(&format!(
                "| {} | x{} | {} | {} | {:+} |\n",
                label, weight, b_count, best_count, delta,
            ));
        }
    }

    // --- Baseline issues ---
    if let Some(ref bm) = baseline_metrics {
        if !bm.issues.is_empty() {
            r.push_str("\n## Baseline Issues\n\n");
            r.push_str(&format!(
                "The baseline had **{}** issues (weighted: **{:.1}**, quality: **{:.0}/100**).\n\n",
                bm.issues.len(), bm.issue_count, bm.quality_score,
            ));
            write_issues_table(&mut r, &bm.issues);
        }
    }

    // --- Optimization attempts ---
    r.push_str("\n## Optimization Rounds\n\n");

    if attempts.is_empty() {
        r.push_str("No optimization attempts were made.\n");
    } else {
        for attempt in attempts {
            let status_icon = if !attempt.is_valid {
                "FAILED"
            } else if attempt.improvement_pct.map_or(false, |p| p > 0.0) {
                "IMPROVED"
            } else if attempt.improvement_pct.map_or(false, |p| p < 0.0) {
                "REGRESSED"
            } else {
                "NO CHANGE"
            };

            let phase = attempt.category.as_deref().unwrap_or("unknown");

            r.push_str(&format!("### Round {} — {} ({})\n\n", attempt.id, attempt.name, status_icon));

            // Round stats
            if let Some(ref metrics) = attempt.metrics {
                let breakdown = format_breakdown(&metrics.issues_by_severity);
                let improvement = attempt.improvement_pct.unwrap_or(0.0);
                r.push_str(&format!(
                    "- **Phase**: {}\n- **Issues**: {:.1} weighted ({} total) — {}\n- **Quality**: {:.0}/100\n- **Improvement**: {:+.1}%\n",
                    phase, metrics.issue_count, metrics.issues.len(), breakdown, metrics.quality_score, improvement,
                ));

                // Files modified
                let files = GitManager::files_in_diff(&metrics.applied_diff);
                if !files.is_empty() {
                    r.push_str(&format!("- **Files modified**: {}\n", files.join(", ")));
                }

                // Diff stats
                if !metrics.applied_diff.is_empty() {
                    let (additions, deletions) = diff_stats(&metrics.applied_diff);
                    r.push_str(&format!("- **Diff**: +{} / -{} lines\n", additions, deletions));
                }
            } else {
                r.push_str(&format!("- **Phase**: {}\n- **Status**: {}\n", phase, attempt.failure_reason));
            }

            // Analysis summary
            if !attempt.analysis.is_empty() {
                r.push_str("\n<details>\n<summary>LLM analysis</summary>\n\n");
                r.push_str(&attempt.analysis);
                if !attempt.analysis.ends_with('\n') {
                    r.push('\n');
                }
                r.push_str("\n</details>\n");
            }

            // Issues found in this round
            if let Some(ref metrics) = attempt.metrics {
                if !metrics.issues.is_empty() {
                    r.push_str("\n**Issues found:**\n\n");
                    write_issues_table(&mut r, &metrics.issues);
                }
            }

            r.push('\n');
        }
    }

    // --- Remaining issues in best result ---
    if let Some(ref metrics) = best_metrics {
        if !metrics.issues.is_empty() {
            r.push_str("## Remaining Issues (Best Result)\n\n");
            r.push_str(&format!(
                "**{}** issues remain (weighted: **{:.1}**, quality: **{:.0}/100**).\n\n",
                metrics.issues.len(), metrics.issue_count, metrics.quality_score,
            ));
            write_issues_table(&mut r, &metrics.issues);
        } else {
            r.push_str("## Remaining Issues\n\nNo issues remain.\n\n");
        }
    }

    // --- Best diff ---
    if let Some(ref metrics) = best_metrics {
        if !metrics.applied_diff.is_empty() {
            let (additions, deletions) = diff_stats(&metrics.applied_diff);
            let files = GitManager::files_in_diff(&metrics.applied_diff);

            r.push_str("## Best Diff\n\n");
            r.push_str(&format!(
                "**{}** files changed, **+{}** / **-{}** lines.\n\n",
                files.len(), additions, deletions,
            ));

            r.push_str("```diff\n");
            r.push_str(&metrics.applied_diff);
            if !metrics.applied_diff.ends_with('\n') {
                r.push('\n');
            }
            r.push_str("```\n");
        }
    }

    Ok(r)
}

/// Write a markdown table of issues grouped by severity.
fn write_issues_table(r: &mut String, issues: &[Issue]) {
    r.push_str("| Severity | Category | Message | Location |\n");
    r.push_str("|----------|----------|---------|----------|\n");

    // Sort by severity (critical first)
    let mut sorted: Vec<&Issue> = issues.iter().collect();
    sorted.sort_by_key(|i| severity_order(&i.severity));

    for issue in sorted {
        let location = match (&issue.file, issue.line) {
            (Some(f), Some(l)) => format!("`{}:{}`", f, l),
            (Some(f), None) => format!("`{}`", f),
            _ => "—".to_string(),
        };
        // Escape pipes in message for markdown table
        let message = issue.message.replace('|', "\\|");
        r.push_str(&format!(
            "| **{}** | {} | {} | {} |\n",
            severity_label(&issue.severity),
            issue.category,
            message,
            location,
        ));
    }
}

fn severity_order(s: &IssueSeverity) -> u8 {
    match s {
        IssueSeverity::Critical => 0,
        IssueSeverity::High => 1,
        IssueSeverity::Medium => 2,
        IssueSeverity::Low => 3,
        IssueSeverity::Info => 4,
    }
}

fn severity_label(s: &IssueSeverity) -> &'static str {
    match s {
        IssueSeverity::Critical => "CRITICAL",
        IssueSeverity::High => "HIGH",
        IssueSeverity::Medium => "MEDIUM",
        IssueSeverity::Low => "LOW",
        IssueSeverity::Info => "INFO",
    }
}

fn format_breakdown(b: &IssueSeverityBreakdown) -> String {
    let mut parts = Vec::new();
    if b.critical > 0 { parts.push(format!("{} critical", b.critical)); }
    if b.high > 0 { parts.push(format!("{} high", b.high)); }
    if b.medium > 0 { parts.push(format!("{} medium", b.medium)); }
    if b.low > 0 { parts.push(format!("{} low", b.low)); }
    if b.info > 0 { parts.push(format!("{} info", b.info)); }
    if parts.is_empty() { "none".to_string() } else { parts.join(", ") }
}

/// Count additions and deletions in a unified diff.
fn diff_stats(diff: &str) -> (usize, usize) {
    let mut additions = 0;
    let mut deletions = 0;
    for line in diff.lines() {
        if line.starts_with('+') && !line.starts_with("+++") {
            additions += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            deletions += 1;
        }
    }
    (additions, deletions)
}
