use anyhow::Result;
use chrono::Local;
use serde_json::json;
use sqlformat::{format, FormatOptions, QueryParams};
use std::fs::File;
use std::io::Write;
use tracing::info;

use crate::types::{CandidateResult, FailureReason};

/// Print final optimization summary to logs.
pub fn print_summary(baseline_time: f64, best_result: &CandidateResult) {
    let final_time = best_result.metrics.as_ref().unwrap().average_time_ms;
    let total_improvement = ((baseline_time - final_time) / baseline_time) * 100.0;

    info!("=== OPTIMIZATION COMPLETE ===");
    info!("Baseline:    {:.2}ms", baseline_time);
    info!("Optimized:   {:.2}ms", final_time);
    info!("Improvement: {:.1}%", total_improvement);
    info!("Best strategy: {}", best_result.name);

    if !best_result.indexes.is_empty() {
        info!("Required indexes:");
        for idx in &best_result.indexes {
            info!("  {}", idx);
        }
    }

    info!("Report saved to: optimization_report.md");
}

pub struct ReportGenerator {
    baseline: Option<CandidateResult>,
    best_candidate: Option<CandidateResult>,
    attempts: Vec<CandidateResult>,
    start_time: chrono::DateTime<Local>,
    schema_snapshot: String,
}

impl ReportGenerator {
    /// Get the baseline result
    pub fn baseline(&self) -> Option<&CandidateResult> {
        self.baseline.as_ref()
    }

    /// Get the best candidate result
    pub fn best_candidate(&self) -> Option<&CandidateResult> {
        self.best_candidate.as_ref()
    }

    /// Get all optimization attempts
    pub fn attempts(&self) -> &[CandidateResult] {
        &self.attempts
    }

    /// Get the schema snapshot
    pub fn schema_snapshot(&self) -> &str {
        &self.schema_snapshot
    }

    /// Get the start time
    pub fn start_time(&self) -> chrono::DateTime<Local> {
        self.start_time
    }
}

impl ReportGenerator {
    pub fn new(schema: String) -> Self {
        Self {
            baseline: None,
            best_candidate: None,
            attempts: Vec::new(),
            start_time: Local::now(),
            schema_snapshot: schema,
        }
    }

    pub fn set_baseline(&mut self, res: CandidateResult) {
        self.baseline = Some(res.clone());
        self.best_candidate = Some(res);
    }

    pub fn add_attempt(&mut self, res: CandidateResult) {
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

    pub fn generate_markdown(&self) -> Result<()> {
        let mut file = File::create("optimization_report.md")?;

        writeln!(file, "# ⚡ SQL Optimization Report")?;
        writeln!(
            file,
            "**Date:** {}",
            self.start_time.format("%Y-%m-%d %H:%M:%S")
        )?;
        writeln!(file, "**Total Iterations:** {}\n", self.attempts.len())?;

        // 1. BEST RESULT SECTION
        if let Some(best) = &self.best_candidate {
            writeln!(file, "## 🏆 Best Optimization Strategy")?;
            writeln!(file, "**Strategy Name:** {}", best.name)?;

            if let Some(m) = &best.metrics {
                writeln!(file, "- **Average Time:** `{:.4} ms`", m.average_time_ms)?;
                if let Some(base) = &self.baseline {
                    let base_time = base.metrics.as_ref().unwrap().average_time_ms;
                    let speedup = base_time / m.average_time_ms;
                    writeln!(file, "- **Speedup:** `{:.2}x` faster", speedup)?;
                }
            }

            writeln!(file, "\n### Optimized SQL")?;
            writeln!(
                file,
                "```sql\n{}\n```",
                Self::format_sql_display(&best.sql)
            )?;

            if !best.indexes.is_empty() {
                writeln!(file, "### Required Indexes")?;
                writeln!(file, "```sql")?;
                for idx in &best.indexes {
                    writeln!(file, "{};", idx)?;
                }
                writeln!(file, "```")?;
            }
            writeln!(file, "\n---")?;
        }

        // 2. SCHEMA
        writeln!(file, "## 🗄️ Database Context")?;
        writeln!(
            file,
            "<details><summary>Click to view Schema</summary>\n\n```\n{}\n```\n</details>\n",
            self.schema_snapshot
        )?;

        // 3. BASELINE
        if let Some(base) = &self.baseline {
            writeln!(file, "## 🏁 Baseline")?;
            if let Some(m) = &base.metrics {
                writeln!(file, "- **Time:** {:.2} ms", m.average_time_ms)?;
                writeln!(
                    file,
                    "<details><summary>Baseline Plan</summary>\n\n```text\n{}\n```\n</details>\n",
                    m.execution_plan
                )?;
            }
        }

        // 4. TIMELINE
        writeln!(file, "## 📝 Iteration Log")?;

        for attempt in &self.attempts {
            let icon = if attempt.is_valid {
                if attempt.metrics.as_ref().unwrap().average_time_ms
                    < self
                        .baseline
                        .as_ref()
                        .unwrap()
                        .metrics
                        .as_ref()
                        .unwrap()
                        .average_time_ms
                {
                    "✅"
                } else {
                    "⚠️"
                }
            } else {
                "❌"
            };

            writeln!(
                file,
                "### {} Round {}: {}",
                icon, attempt.id, attempt.name
            )?;

            // Analysis
            writeln!(file, "\n**🧠 LLM Analysis:**")?;
            writeln!(file, "> {}", attempt.analysis.replace('\n', "\n> "))?;
            writeln!(file)?;

            // Proposed SQL & Indexes
            writeln!(file, "**Proposed Strategy:**")?;
            writeln!(file, "<details><summary>Show SQL & Indexes</summary>\n")?;

            writeln!(file, "**SQL:**")?;
            writeln!(
                file,
                "```sql\n{}\n```",
                Self::format_sql_display(&attempt.sql)
            )?;

            if !attempt.indexes.is_empty() {
                writeln!(file, "\n**Indexes:**")?;
                writeln!(file, "```sql")?;
                for idx in &attempt.indexes {
                    writeln!(file, "{};", idx)?;
                }
                writeln!(file, "```")?;
            }
            writeln!(file, "</details>\n")?;

            // Result
            match &attempt.failure_reason {
                FailureReason::None => {
                    let m = attempt.metrics.as_ref().unwrap();
                    let color = if attempt.improvement_pct.unwrap_or(0.0) > 0.0 {
                        "green"
                    } else {
                        "orange"
                    };
                    writeln!(
                        file,
                        "**Result:** <span style='color:{}'>Avg: {:.2}ms (Improvement: {:+.2}%)</span>",
                        color,
                        m.average_time_ms,
                        attempt.improvement_pct.unwrap_or(0.0)
                    )?;

                    writeln!(
                        file,
                        "<details><summary>Execution Plan</summary>\n\n```text\n{}\n```\n</details>",
                        m.execution_plan
                    )?;
                }
                reason => {
                    writeln!(file, "**Failed:** {}", reason)?;
                    if matches!(reason, FailureReason::Syntax(_)) {
                        writeln!(file, "> *SQL failed to parse or execute.*")?;
                    }
                }
            }
            writeln!(file, "\n---\n")?;
        }

        // 5. JSON DATA SECTION
        writeln!(file, "## 📊 Performance Timeline (JSON)")?;
        writeln!(file, "Raw data for visualization tools.")?;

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
                    "indexes_count": a.indexes.len(),
                    "analysis": a.analysis
                })
            })
            .collect();

        writeln!(
            file,
            "```json\n{}\n```",
            serde_json::to_string_pretty(&json_data)?
        )?;

        info!("Report generated: optimization_report.md");
        Ok(())
    }

    /// Generate the markdown report as a String (without writing to file)
    pub fn to_markdown(&self) -> String {
        let mut output = String::new();

        output.push_str("# SQL Optimization Report\n");
        output.push_str(&format!(
            "**Date:** {}\n",
            self.start_time.format("%Y-%m-%d %H:%M:%S")
        ));
        output.push_str(&format!("**Total Iterations:** {}\n\n", self.attempts.len()));

        // 1. BEST RESULT SECTION
        if let Some(best) = &self.best_candidate {
            output.push_str("## Best Optimization Strategy\n");
            output.push_str(&format!("**Strategy Name:** {}\n", best.name));

            if let Some(m) = &best.metrics {
                output.push_str(&format!("- **Average Time:** `{:.4} ms`\n", m.average_time_ms));
                if let Some(base) = &self.baseline {
                    let base_time = base.metrics.as_ref().unwrap().average_time_ms;
                    let speedup = base_time / m.average_time_ms;
                    output.push_str(&format!("- **Speedup:** `{:.2}x` faster\n", speedup));
                }
            }

            output.push_str("\n### Optimized SQL\n");
            output.push_str(&format!(
                "```sql\n{}\n```\n",
                Self::format_sql_display(&best.sql)
            ));

            if !best.indexes.is_empty() {
                output.push_str("### Required Indexes\n");
                output.push_str("```sql\n");
                for idx in &best.indexes {
                    output.push_str(&format!("{};\n", idx));
                }
                output.push_str("```\n");
            }
            output.push_str("\n---\n");
        }

        // 2. SCHEMA
        output.push_str("## Database Context\n");
        output.push_str(&format!(
            "<details><summary>Click to view Schema</summary>\n\n```\n{}\n```\n</details>\n\n",
            self.schema_snapshot
        ));

        // 3. BASELINE
        if let Some(base) = &self.baseline {
            output.push_str("## Baseline\n");
            if let Some(m) = &base.metrics {
                output.push_str(&format!("- **Time:** {:.2} ms\n", m.average_time_ms));
                output.push_str(&format!(
                    "<details><summary>Baseline Plan</summary>\n\n```text\n{}\n```\n</details>\n\n",
                    m.execution_plan
                ));
            }
        }

        // 4. TIMELINE
        output.push_str("## Iteration Log\n");

        for attempt in &self.attempts {
            let icon = if attempt.is_valid {
                if attempt.metrics.as_ref().unwrap().average_time_ms
                    < self.baseline.as_ref().unwrap().metrics.as_ref().unwrap().average_time_ms
                {
                    "[OK]"
                } else {
                    "[SLOW]"
                }
            } else {
                "[FAIL]"
            };

            output.push_str(&format!(
                "### {} Round {}: {}\n",
                icon, attempt.id, attempt.name
            ));

            // Analysis
            output.push_str("\n**LLM Analysis:**\n");
            output.push_str(&format!("> {}\n\n", attempt.analysis.replace('\n', "\n> ")));

            // Proposed SQL & Indexes
            output.push_str("**Proposed Strategy:**\n");
            output.push_str("<details><summary>Show SQL & Indexes</summary>\n\n");

            output.push_str("**SQL:**\n");
            output.push_str(&format!(
                "```sql\n{}\n```\n",
                Self::format_sql_display(&attempt.sql)
            ));

            if !attempt.indexes.is_empty() {
                output.push_str("\n**Indexes:**\n");
                output.push_str("```sql\n");
                for idx in &attempt.indexes {
                    output.push_str(&format!("{};\n", idx));
                }
                output.push_str("```\n");
            }
            output.push_str("</details>\n\n");

            // Result
            match &attempt.failure_reason {
                FailureReason::None => {
                    let m = attempt.metrics.as_ref().unwrap();
                    output.push_str(&format!(
                        "**Result:** Avg: {:.2}ms (Improvement: {:+.2}%)\n",
                        m.average_time_ms,
                        attempt.improvement_pct.unwrap_or(0.0)
                    ));

                    output.push_str(&format!(
                        "<details><summary>Execution Plan</summary>\n\n```text\n{}\n```\n</details>\n",
                        m.execution_plan
                    ));
                }
                reason => {
                    output.push_str(&format!("**Failed:** {}\n", reason));
                }
            }
            output.push_str("\n---\n\n");
        }

        // 5. JSON DATA SECTION
        output.push_str("## Performance Timeline (JSON)\n");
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
                    "indexes_count": a.indexes.len(),
                    "analysis": a.analysis
                })
            })
            .collect();

        if let Ok(json_str) = serde_json::to_string_pretty(&json_data) {
            output.push_str(&format!("```json\n{}\n```\n", json_str));
        }

        output
    }
}
