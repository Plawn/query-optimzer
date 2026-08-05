use anyhow::Result;
use chrono::Local;
use optimization_framework::types::FailureReason;
use optimization_framework::EvalResult;
use serde::Serialize;
use serde_json::json;
use sqlformat::{format, FormatOptions, QueryParams};
use std::fmt::Debug;
use std::fs::File;
use std::io::Write;
use tracing::info;

use crate::types::SqlMetrics;

#[derive(Clone, Copy)]
struct MarkdownStyle {
    use_emojis: bool,
}

impl MarkdownStyle {
    fn with_emojis() -> Self {
        Self { use_emojis: true }
    }

    fn plain() -> Self {
        Self { use_emojis: false }
    }

    fn title(&self) -> &'static str {
        if self.use_emojis {
            "# ⚡ SQL Optimization Report"
        } else {
            "# SQL Optimization Report"
        }
    }

    fn best_section(&self) -> &'static str {
        if self.use_emojis {
            "## 🏆 Best Optimization Strategy"
        } else {
            "## Best Optimization Strategy"
        }
    }

    fn schema_section(&self) -> &'static str {
        if self.use_emojis {
            "## 🗄️ Database Context"
        } else {
            "## Database Context"
        }
    }

    fn baseline_section(&self) -> &'static str {
        if self.use_emojis {
            "## 🏁 Baseline"
        } else {
            "## Baseline"
        }
    }

    fn iteration_section(&self) -> &'static str {
        if self.use_emojis {
            "## 📝 Iteration Log"
        } else {
            "## Iteration Log"
        }
    }

    fn json_section(&self) -> &'static str {
        if self.use_emojis {
            "## 📊 Performance Timeline (JSON)"
        } else {
            "## Performance Timeline (JSON)"
        }
    }

    fn analysis_label(&self) -> &'static str {
        if self.use_emojis {
            "**🧠 LLM Analysis:**"
        } else {
            "**LLM Analysis:**"
        }
    }

    fn attempt_icon(&self, is_valid: bool, is_improvement: bool) -> &'static str {
        if self.use_emojis {
            if is_valid {
                if is_improvement {
                    "✅"
                } else {
                    "⚠️"
                }
            } else {
                "❌"
            }
        } else if is_valid {
            if is_improvement {
                "[OK]"
            } else {
                "[SLOW]"
            }
        } else {
            "[FAIL]"
        }
    }
}

pub fn print_summary<P: Clone + Serialize + Debug>(
    baseline_time: f64,
    best_result: &EvalResult<SqlMetrics<P>>,
) {
    let final_time = best_result.metrics.as_ref().unwrap().average_time_ms;
    let total_improvement = ((baseline_time - final_time) / baseline_time) * 100.0;

    info!("=== OPTIMIZATION COMPLETE ===");
    info!("Baseline:    {:.2}ms", baseline_time);
    info!("Optimized:   {:.2}ms", final_time);
    info!("Improvement: {:.1}%", total_improvement);
    info!("Best strategy: {}", best_result.name);
    info!("Report saved to: optimization_report.md");
}

pub struct ReportGenerator<P: Clone + Serialize + Debug> {
    baseline: Option<EvalResult<SqlMetrics<P>>>,
    best_candidate: Option<EvalResult<SqlMetrics<P>>>,
    attempts: Vec<EvalResult<SqlMetrics<P>>>,
    start_time: chrono::DateTime<Local>,
    schema_snapshot: String,
    sql_map: std::collections::HashMap<usize, (String, Vec<String>)>,
}

impl<P: Clone + Serialize + Debug> ReportGenerator<P> {
    pub fn baseline(&self) -> Option<&EvalResult<SqlMetrics<P>>> {
        self.baseline.as_ref()
    }

    pub fn best_candidate(&self) -> Option<&EvalResult<SqlMetrics<P>>> {
        self.best_candidate.as_ref()
    }

    pub fn attempts(&self) -> &[EvalResult<SqlMetrics<P>>] {
        &self.attempts
    }

    pub fn schema_snapshot(&self) -> &str {
        &self.schema_snapshot
    }

    pub fn start_time(&self) -> chrono::DateTime<Local> {
        self.start_time
    }
}

impl<P: Clone + Serialize + Debug> ReportGenerator<P> {
    pub fn new(schema: String) -> Self {
        Self {
            baseline: None,
            best_candidate: None,
            attempts: Vec::new(),
            start_time: Local::now(),
            schema_snapshot: schema,
            sql_map: std::collections::HashMap::new(),
        }
    }

    pub fn set_baseline(&mut self, res: EvalResult<SqlMetrics<P>>, sql: &str, indexes: &[String]) {
        self.sql_map
            .insert(res.id, (sql.to_string(), indexes.to_vec()));
        self.baseline = Some(res.clone());
        self.best_candidate = Some(res);
    }

    pub fn add_attempt(
        &mut self,
        res: EvalResult<SqlMetrics<P>>,
        sql: &str,
        indexes: &[String],
    ) {
        self.sql_map
            .insert(res.id, (sql.to_string(), indexes.to_vec()));
        if res.is_valid {
            if let Some(current_best) = &self.best_candidate {
                let current_time = current_best
                    .metrics
                    .as_ref()
                    .map(|m| m.average_time_ms)
                    .unwrap_or(f64::MAX);
                let new_time = res.metrics.as_ref().unwrap().average_time_ms;

                if new_time < current_time {
                    self.best_candidate = Some(res.clone());
                }
            } else {
                self.best_candidate = Some(res.clone());
            }
        }
        self.attempts.push(res);
    }

    fn format_sql_display(sql: &str) -> String {
        format(
            sql,
            &QueryParams::None,
            FormatOptions {
                indent: sqlformat::Indent::Spaces(2),
                uppercase: true,
                lines_between_queries: 1,
            },
        )
    }

    fn generate_markdown_content(&self, style: MarkdownStyle) -> String {
        let mut output = String::new();
        let baseline_time = self
            .baseline
            .as_ref()
            .and_then(|b| b.metrics.as_ref())
            .map(|m| m.average_time_ms);

        output.push_str(style.title());
        output.push('\n');
        output.push_str(&format!(
            "**Date:** {}\n",
            self.start_time.format("%Y-%m-%d %H:%M:%S")
        ));
        output.push_str(&format!("**Total Iterations:** {}\n\n", self.attempts.len()));

        // Best result
        if let Some(best) = &self.best_candidate {
            output.push_str(style.best_section());
            output.push('\n');
            output.push_str(&format!("**Strategy Name:** {}\n", best.name));

            if let Some(m) = &best.metrics {
                output.push_str(&format!("- **Average Time:** `{:.4} ms`\n", m.average_time_ms));
                if let Some(base_ms) = baseline_time {
                    let speedup = base_ms / m.average_time_ms;
                    output.push_str(&format!("- **Speedup:** `{:.2}x` faster\n", speedup));
                }
            }

            if let Some((sql, indexes)) = self.sql_map.get(&best.id) {
                output.push_str("\n### Optimized SQL\n");
                output.push_str(&format!(
                    "```sql\n{}\n```\n",
                    Self::format_sql_display(sql)
                ));

                if !indexes.is_empty() {
                    output.push_str("### Required Indexes\n```sql\n");
                    for idx in indexes {
                        output.push_str(&format!("{};\n", idx));
                    }
                    output.push_str("```\n");
                }
            }
            output.push_str("\n---\n");
        }

        // Schema
        output.push_str(style.schema_section());
        output.push('\n');
        output.push_str(&format!(
            "<details><summary>Click to view Schema</summary>\n\n```\n{}\n```\n</details>\n\n",
            self.schema_snapshot
        ));

        // Baseline
        if let Some(base) = &self.baseline {
            output.push_str(style.baseline_section());
            output.push('\n');
            if let Some(m) = &base.metrics {
                output.push_str(&format!("- **Time:** {:.2} ms\n", m.average_time_ms));
                output.push_str(&format!(
                    "<details><summary>Baseline Plan</summary>\n\n```text\n{}\n```\n</details>\n\n",
                    m.execution_plan
                ));
            }
        }

        // Timeline
        output.push_str(style.iteration_section());
        output.push('\n');

        for attempt in &self.attempts {
            let is_improvement = attempt.is_valid
                && baseline_time.map_or(false, |base_ms| {
                    attempt
                        .metrics
                        .as_ref()
                        .map_or(false, |m| m.average_time_ms < base_ms)
                });
            let icon = style.attempt_icon(attempt.is_valid, is_improvement);

            output.push_str(&format!(
                "### {} Round {}: {}\n",
                icon, attempt.id, attempt.name
            ));

            output.push_str(&format!("\n{}\n", style.analysis_label()));
            output.push_str(&format!(
                "> {}\n\n",
                attempt.analysis.replace('\n', "\n> ")
            ));

            output.push_str("**Proposed Strategy:**\n");
            output.push_str("<details><summary>Show SQL & Indexes</summary>\n\n");

            if let Some((sql, indexes)) = self.sql_map.get(&attempt.id) {
                output.push_str("**SQL:**\n");
                output.push_str(&format!(
                    "```sql\n{}\n```\n",
                    Self::format_sql_display(sql)
                ));

                if !indexes.is_empty() {
                    output.push_str("\n**Indexes:**\n```sql\n");
                    for idx in indexes {
                        output.push_str(&format!("{};\n", idx));
                    }
                    output.push_str("```\n");
                }
            }
            output.push_str("</details>\n\n");

            match &attempt.failure_reason {
                FailureReason::None => {
                    let m = attempt.metrics.as_ref().unwrap();
                    let improvement = attempt.improvement_pct.unwrap_or(0.0);
                    if style.use_emojis {
                        let color = if improvement > 0.0 { "green" } else { "orange" };
                        output.push_str(&format!(
                            "**Result:** <span style='color:{}'>Avg: {:.2}ms (Improvement: {:+.2}%)</span>\n",
                            color, m.average_time_ms, improvement
                        ));
                    } else {
                        output.push_str(&format!(
                            "**Result:** Avg: {:.2}ms (Improvement: {:+.2}%)\n",
                            m.average_time_ms, improvement
                        ));
                    }

                    output.push_str(&format!(
                        "<details><summary>Execution Plan</summary>\n\n```text\n{}\n```\n</details>\n",
                        m.execution_plan
                    ));
                }
                reason => {
                    output.push_str(&format!("**Failed:** {}\n", reason));
                    if style.use_emojis && matches!(reason, FailureReason::Syntax(_)) {
                        output.push_str("> *SQL failed to parse or execute.*\n");
                    }
                }
            }
            output.push_str("\n---\n\n");
        }

        // JSON Data
        output.push_str(style.json_section());
        output.push('\n');
        output.push_str("Raw data for visualization tools.\n");

        let json_data: Vec<_> = self
            .attempts
            .iter()
            .map(|a| {
                json!({
                    "round": a.id,
                    "name": a.name,
                    "valid": a.is_valid,
                    "average_time_ms": a.metrics.as_ref().map(|m| m.average_time_ms),
                    "improvement_pct": a.improvement_pct,
                    "analysis": a.analysis
                })
            })
            .collect();

        if let Ok(json_str) = serde_json::to_string_pretty(&json_data) {
            output.push_str(&format!("```json\n{}\n```\n", json_str));
        }

        output
    }

    pub fn generate_markdown(&self) -> Result<()> {
        let content = self.generate_markdown_content(MarkdownStyle::with_emojis());
        let mut file = File::create("optimization_report.md")?;
        file.write_all(content.as_bytes())?;
        info!("Report generated: optimization_report.md");
        Ok(())
    }

    pub fn to_markdown(&self) -> String {
        self.generate_markdown_content(MarkdownStyle::plain())
    }
}
