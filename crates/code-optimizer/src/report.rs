use anyhow::Result;
use optimization_framework::EvalResult;

use crate::types::CodeMetrics;

/// Generate a markdown report from optimization results.
pub fn generate_report(
    baseline: &EvalResult<CodeMetrics>,
    best: &EvalResult<CodeMetrics>,
    attempts: &[EvalResult<CodeMetrics>],
) -> Result<String> {
    let mut report = String::new();

    report.push_str("# Code Optimization Report\n\n");

    // Summary
    let baseline_metrics = baseline.metrics.as_ref();
    let best_metrics = best.metrics.as_ref();

    report.push_str("## Summary\n\n");
    report.push_str("| Metric | Baseline | Best | Change |\n");
    report.push_str("|--------|----------|------|--------|\n");

    if let (Some(bm), Some(bst)) = (baseline_metrics, best_metrics) {
        let issue_change = bm.issue_count - bst.issue_count;
        let quality_change = bst.quality_score - bm.quality_score;

        report.push_str(&format!(
            "| Weighted Issues | {:.1} | {:.1} | {:.1} |\n",
            bm.issue_count, bst.issue_count, -issue_change,
        ));
        report.push_str(&format!(
            "| Quality Score | {:.0} | {:.0} | {:+.0} |\n",
            bm.quality_score, bst.quality_score, quality_change,
        ));
        report.push_str(&format!(
            "| Total Issues | {} | {} | {} |\n",
            bm.issues.len(),
            bst.issues.len(),
            bm.issues.len() as i64 - bst.issues.len() as i64,
        ));

        // Severity breakdown
        report.push_str("\n## Issue Breakdown\n\n");
        report.push_str("| Severity | Baseline | Best |\n");
        report.push_str("|----------|----------|------|\n");
        report.push_str(&format!(
            "| Critical | {} | {} |\n",
            bm.issues_by_severity.critical, bst.issues_by_severity.critical,
        ));
        report.push_str(&format!(
            "| High | {} | {} |\n",
            bm.issues_by_severity.high, bst.issues_by_severity.high,
        ));
        report.push_str(&format!(
            "| Medium | {} | {} |\n",
            bm.issues_by_severity.medium, bst.issues_by_severity.medium,
        ));
        report.push_str(&format!(
            "| Low | {} | {} |\n",
            bm.issues_by_severity.low, bst.issues_by_severity.low,
        ));
        report.push_str(&format!(
            "| Info | {} | {} |\n",
            bm.issues_by_severity.info, bst.issues_by_severity.info,
        ));
    }

    // Attempts summary
    report.push_str("\n## Optimization Attempts\n\n");
    report.push_str("| # | Name | Valid | Issues | Improvement |\n");
    report.push_str("|---|------|-------|--------|-------------|\n");

    for attempt in attempts {
        let issues = attempt
            .metrics
            .as_ref()
            .map(|m| format!("{:.1}", m.issue_count))
            .unwrap_or_else(|| "N/A".to_string());
        let improvement = attempt
            .improvement_pct
            .map(|p| format!("{:+.1}%", p))
            .unwrap_or_else(|| "N/A".to_string());

        report.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            attempt.id,
            attempt.name,
            if attempt.is_valid { "Yes" } else { "No" },
            issues,
            improvement,
        ));
    }

    // Best diff
    if let Some(ref metrics) = best.metrics {
        if !metrics.applied_diff.is_empty() {
            report.push_str("\n## Best Diff\n\n");
            report.push_str("```diff\n");
            report.push_str(&metrics.applied_diff);
            if !metrics.applied_diff.ends_with('\n') {
                report.push('\n');
            }
            report.push_str("```\n");
        }
    }

    // Remaining issues
    if let Some(ref metrics) = best.metrics {
        if !metrics.issues.is_empty() {
            report.push_str("\n## Remaining Issues\n\n");
            for issue in &metrics.issues {
                let location = match (&issue.file, issue.line) {
                    (Some(f), Some(l)) => format!(" ({}:{})", f, l),
                    (Some(f), None) => format!(" ({})", f),
                    _ => String::new(),
                };
                report.push_str(&format!(
                    "- **[{:?}]** {}: {}{}\n",
                    issue.severity, issue.category, issue.message, location,
                ));
            }
        }
    }

    Ok(report)
}
