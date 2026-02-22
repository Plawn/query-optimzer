use anyhow::{Result, Context};
use async_trait::async_trait;
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;
use tracing::{debug, info, warn};

use crate::runner::CliRunner;
use crate::types::{
    CodeConfig, CodeMetrics, EvaluatorMode, Issue, IssueSeverity,
    IssueSeverityBreakdown, StaticAnalysisCommand, ToolResult,
};

/// Trait for evaluating code quality.
#[async_trait]
pub trait Evaluator: Send + Sync {
    async fn evaluate(
        &self,
        workdir: &Path,
        target_files: &[String],
        current_diff: &str,
    ) -> Result<CodeMetrics>;
}

// --- Static Analysis Evaluator ---

pub struct StaticAnalysisEvaluator {
    commands: Vec<StaticAnalysisCommand>,
    timeout: Duration,
}

impl StaticAnalysisEvaluator {
    pub fn new(commands: Vec<StaticAnalysisCommand>, timeout: Duration) -> Self {
        Self { commands, timeout }
    }

    async fn run_command(
        &self,
        workdir: &Path,
        cmd: &StaticAnalysisCommand,
    ) -> Result<ToolResult> {
        info!("Running static analysis: {}", cmd.name);

        let output = tokio::time::timeout(
            self.timeout,
            Command::new(&cmd.command)
                .args(&cmd.args)
                .current_dir(workdir)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .context(format!("{} timed out", cmd.name))?
        .context(format!("Failed to run {}", cmd.name))?;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let exit_code = output.status.code().unwrap_or(-1);

        // Use stderr if configured (e.g. cargo clippy writes diagnostics to stderr),
        // otherwise use stdout. Combine both if read_stderr is set and stdout also has content.
        let diagnostic_output = if cmd.read_stderr {
            if stdout.trim().is_empty() {
                stderr.clone()
            } else {
                format!("{}\n{}", stdout, stderr)
            }
        } else {
            stdout
        };

        let issues_found = if let Some(ref pattern) = cmd.issue_regex {
            if let Ok(re) = Regex::new(pattern) {
                re.find_iter(&diagnostic_output).count()
            } else {
                0
            }
        } else {
            diagnostic_output.lines().filter(|l| !l.trim().is_empty()).count()
        };

        debug!("{}: exit_code={}, issues={}", cmd.name, exit_code, issues_found);

        Ok(ToolResult {
            tool_name: cmd.name.clone(),
            exit_code,
            issues_found,
            raw_output: diagnostic_output,
        })
    }

    fn parse_issues(&self, results: &[ToolResult], commands: &[StaticAnalysisCommand]) -> Vec<Issue> {
        let mut issues = Vec::new();

        for (result, cmd) in results.iter().zip(commands.iter()) {
            if cmd.use_json {
                issues.extend(self.parse_json_issues(result, cmd));
            } else if let Some(ref pattern) = cmd.issue_regex {
                if let Ok(re) = Regex::new(pattern) {
                    for cap in re.captures_iter(&result.raw_output) {
                        // Extract named groups if present, fall back to full match
                        let file = cap.name("file").map(|m| m.as_str().to_string());
                        let line = cap
                            .name("line")
                            .and_then(|m| m.as_str().parse::<usize>().ok());
                        let message = cap
                            .name("message")
                            .map(|m| m.as_str().to_string())
                            .unwrap_or_else(|| {
                                cap.get(0).map_or(String::new(), |m| m.as_str().to_string())
                            });
                        let severity = cap
                            .name("severity")
                            .map(|m| map_severity(m.as_str(), &cmd.severity_map))
                            .unwrap_or_else(|| infer_severity(&message, &cmd.severity_map));

                        issues.push(Issue {
                            severity,
                            category: cmd.name.clone(),
                            message,
                            rationale: None,
                            file,
                            line,
                            source: Some(cmd.name.clone()),
                        });
                    }
                }
            } else if result.exit_code != 0 {
                // If no regex and no JSON, treat non-zero exit as issues
                for line in result.raw_output.lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        issues.push(Issue {
                            severity: IssueSeverity::Medium,
                            category: cmd.name.clone(),
                            message: trimmed.to_string(),
                            rationale: None,
                            file: None,
                            line: None,
                            source: Some(cmd.name.clone()),
                        });
                    }
                }
            }
        }

        issues
    }

    /// Parse JSON output from tools. Currently supports 'cargo clippy --message-format=json'.
    fn parse_json_issues(&self, result: &ToolResult, cmd: &StaticAnalysisCommand) -> Vec<Issue> {
        let mut issues = Vec::new();

        for line in result.raw_output.lines() {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(line) {
                // Handle Cargo/Clippy JSON
                if val.get("reason").and_then(|r| r.as_str()) == Some("compiler-message") {
                    if let Some(message) = val.get("message") {
                        let level = message.get("level").and_then(|l| l.as_str()).unwrap_or("");
                        let msg_text = message.get("message").and_then(|m| m.as_str()).unwrap_or("");

                        // Skip purely informational levels if needed, or map them
                        let severity = map_severity(level, &cmd.severity_map);

                        let mut file = None;
                        let mut line_num = None;

                        if let Some(spans) = message.get("spans").and_then(|s| s.as_array()) {
                            if let Some(primary) = spans.iter().find(|s| s.get("is_primary").and_then(|b| b.as_bool()) == Some(true)) {
                                file = primary.get("file_name").and_then(|f| f.as_str()).map(|s| s.to_string());
                                line_num = primary.get("line_start").and_then(|l| l.as_u64()).map(|l| l as usize);
                            }
                        }

                        // Collect rendered output as rationale
                        let rationale = message.get("rendered").and_then(|r| r.as_str()).map(|s| s.to_string());

                        issues.push(Issue {
                            severity,
                            category: cmd.name.clone(),
                            message: msg_text.to_string(),
                            rationale,
                            file,
                            line: line_num,
                            source: Some(cmd.name.clone()),
                        });
                    }
                }
            }
        }

        issues
    }
}

#[async_trait]
impl Evaluator for StaticAnalysisEvaluator {
    async fn evaluate(
        &self,
        workdir: &Path,
        target_files: &[String],
        current_diff: &str,
    ) -> Result<CodeMetrics> {
        let mut tool_results = Vec::new();
        let mut succeeded_cmds = Vec::new();
        for cmd in &self.commands {
            match self.run_command(workdir, cmd).await {
                Ok(result) => {
                    tool_results.push(result);
                    succeeded_cmds.push(cmd.clone());
                }
                Err(e) => {
                    warn!("Static analysis '{}' failed: {}", cmd.name, e);
                }
            }
        }

        let mut issues = self.parse_issues(&tool_results, &succeeded_cmds);
        normalize_issue_files(workdir, &mut issues);
        let issues = filter_issues_to_targets(issues, workdir, target_files);
        let issues = dedup_issues(issues);
        let breakdown = IssueSeverityBreakdown::from_issues(&issues);
        let issue_count = breakdown.weighted_count();
        let quality_score = (100.0 - issue_count * 2.0).max(0.0).min(100.0);

        Ok(CodeMetrics {
            issue_count,
            quality_score,
            issues,
            issues_by_severity: breakdown,
            static_analysis_results: tool_results,
            applied_diff: current_diff.to_string(),
        })
    }
}

// --- LLM Audit Evaluator ---

pub struct LlmAuditEvaluator {
    runner: Box<dyn CliRunner>,
    audit_prompt: String,
    timeout: Duration,
    max_turns: usize,
}

impl LlmAuditEvaluator {
    pub fn new(runner: Box<dyn CliRunner>, audit_prompt: String, timeout: Duration, max_turns: usize) -> Self {
        Self {
            runner,
            audit_prompt,
            timeout,
            max_turns,
        }
    }
}

#[async_trait]
impl Evaluator for LlmAuditEvaluator {
    async fn evaluate(
        &self,
        workdir: &Path,
        target_files: &[String],
        current_diff: &str,
    ) -> Result<CodeMetrics> {
        let audit_result = self
            .runner
            .run_audit(workdir, &self.audit_prompt, target_files, self.timeout, self.max_turns)
            .await?;

        info!("Audit summary: {}", audit_result.summary);
        info!(
            "Audit found {} issues, quality_score={:.0}",
            audit_result.issues.len(),
            audit_result.quality_score,
        );

        let mut issues = audit_result.issues;
        normalize_issue_files(workdir, &mut issues);
        let issues = filter_issues_to_targets(issues, workdir, target_files);
        let issues = dedup_issues(issues);
        let breakdown = IssueSeverityBreakdown::from_issues(&issues);
        let issue_count = breakdown.weighted_count();

        Ok(CodeMetrics {
            issue_count,
            quality_score: audit_result.quality_score,
            issues,
            issues_by_severity: breakdown,
            static_analysis_results: Vec::new(),
            applied_diff: current_diff.to_string(),
        })
    }
}

// --- Combined Evaluator ---

pub struct CombinedEvaluator {
    static_eval: StaticAnalysisEvaluator,
    llm_eval: LlmAuditEvaluator,
}

impl CombinedEvaluator {
    pub fn new(static_eval: StaticAnalysisEvaluator, llm_eval: LlmAuditEvaluator) -> Self {
        Self {
            static_eval,
            llm_eval,
        }
    }
}

#[async_trait]
impl Evaluator for CombinedEvaluator {
    async fn evaluate(
        &self,
        workdir: &Path,
        target_files: &[String],
        current_diff: &str,
    ) -> Result<CodeMetrics> {
        let (static_result, llm_result) = tokio::try_join!(
            self.static_eval.evaluate(workdir, target_files, current_diff),
            self.llm_eval.evaluate(workdir, target_files, current_diff),
        )?;

        // Merge issues from both sources
        let mut all_issues = static_result.issues;
        all_issues.extend(llm_result.issues);
        let all_issues = dedup_issues(all_issues);

        let breakdown = IssueSeverityBreakdown::from_issues(&all_issues);
        let issue_count = breakdown.weighted_count();

        // Calculate a combined quality score.
        // If static analysis is significantly more pessimistic than the LLM, trust it more,
        // as it usually finds "hard" bugs that the LLM might hallucinate away or miss.
        let quality_score = if static_result.quality_score < llm_result.quality_score - 10.0 {
            // Static analysis is much more pessimistic — prioritize it.
            static_result.quality_score * 0.7 + llm_result.quality_score * 0.3
        } else {
            // Average them out.
            (static_result.quality_score + llm_result.quality_score) / 2.0
        };

        Ok(CodeMetrics {
            issue_count,
            quality_score,
            issues: all_issues,
            issues_by_severity: breakdown,
            static_analysis_results: static_result.static_analysis_results,
            applied_diff: current_diff.to_string(),
        })
    }
}

// --- Factory ---

pub fn create_evaluator(config: &CodeConfig) -> Result<Box<dyn Evaluator>> {
    let timeout = Duration::from_secs(config.cli_timeout_sec);

    match config.evaluator {
        EvaluatorMode::StaticAnalysis => {
            Ok(Box::new(StaticAnalysisEvaluator::new(
                config.static_analysis_commands.clone(),
                timeout,
            )))
        }
        EvaluatorMode::Llm => {
            let runner = crate::runner::create_runner(&config.audit_provider)?;
            let prompt = crate::prompts::build_audit_prompt(config, &[]);
            Ok(Box::new(LlmAuditEvaluator::new(runner, prompt, timeout, config.audit_max_turns)))
        }
        EvaluatorMode::Combined => {
            let static_eval = StaticAnalysisEvaluator::new(
                config.static_analysis_commands.clone(),
                timeout,
            );
            let runner = crate::runner::create_runner(&config.audit_provider)?;
            let prompt = crate::prompts::build_audit_prompt(config, &[]);
            let llm_eval = LlmAuditEvaluator::new(runner, prompt, timeout, config.audit_max_turns);
            Ok(Box::new(CombinedEvaluator::new(static_eval, llm_eval)))
        }
    }
}

// --- Helpers ---

/// Map an explicit severity string (from a named capture group) through the severity_map.
fn map_severity(
    captured: &str,
    severity_map: &std::collections::HashMap<String, String>,
) -> IssueSeverity {
    let captured_lower = captured.to_lowercase();

    // Check user-defined map first
    for (pattern, target) in severity_map {
        if captured_lower == pattern.to_lowercase() {
            return parse_severity_level(target);
        }
    }

    // Fall back to parsing the captured value directly
    parse_severity_level(captured)
}

/// Infer severity from the message text using the severity_map keywords or heuristics.
fn infer_severity(
    message: &str,
    severity_map: &std::collections::HashMap<String, String>,
) -> IssueSeverity {
    let msg_lower = message.to_lowercase();

    // Check user-defined severity map first
    for (pattern, severity) in severity_map {
        if msg_lower.contains(&pattern.to_lowercase()) {
            return parse_severity_level(severity);
        }
    }

    // Fallback heuristics
    if msg_lower.contains("error") || msg_lower.contains("critical") {
        IssueSeverity::High
    } else if msg_lower.contains("warning") || msg_lower.contains("warn") {
        IssueSeverity::Medium
    } else {
        IssueSeverity::Low
    }
}

fn parse_severity_level(s: &str) -> IssueSeverity {
    match s.to_lowercase().as_str() {
        "critical" => IssueSeverity::Critical,
        "high" | "error" => IssueSeverity::High,
        "medium" | "warning" | "warn" => IssueSeverity::Medium,
        "low" | "note" | "suggestion" => IssueSeverity::Low,
        _ => IssueSeverity::Info,
    }
}

// --- Issue normalization & dedup ---

fn normalize_issue_files(workdir: &Path, issues: &mut [Issue]) {
    for issue in issues.iter_mut() {
        if let Some(ref file) = issue.file {
            let normalized = normalize_issue_path(workdir, file);
            if !normalized.is_empty() {
                issue.file = Some(normalized);
            }
        }
    }
}

fn normalize_issue_path(workdir: &Path, file: &str) -> String {
    let trimmed = file.trim().trim_start_matches("./");
    if trimmed.is_empty() {
        return String::new();
    }

    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        if let Ok(rel) = path.strip_prefix(workdir) {
            return rel.to_string_lossy().to_string();
        }
    }

    // Normalize backslashes to forward slashes for consistent matching
    trimmed.replace('\\', "/")
}

fn filter_issues_to_targets(
    issues: Vec<Issue>,
    workdir: &Path,
    target_files: &[String],
) -> Vec<Issue> {
    if target_files.is_empty() {
        return issues;
    }

    let mut target_set = HashMap::new();
    for f in target_files {
        let norm = normalize_issue_path(workdir, f);
        target_set.insert(norm, true);
    }

    issues
        .into_iter()
        .filter(|issue| {
            if let Some(ref file) = issue.file {
                let norm = normalize_issue_path(workdir, file);
                target_set.contains_key(&norm)
            } else {
                true
            }
        })
        .collect()
}

fn dedup_issues(issues: Vec<Issue>) -> Vec<Issue> {
    let mut map: HashMap<(Option<String>, Option<usize>, String), Issue> = HashMap::new();

    for issue in issues {
        let key = (
            issue.file.clone(),
            issue.line,
            issue.message.to_lowercase(),
        );

        match map.get(&key) {
            None => {
                map.insert(key, issue);
            }
            Some(existing) => {
                if issue.severity.weight() > existing.severity.weight() {
                    // Prefer the higher-severity variant for the same issue
                    map.insert(key, issue);
                }
            }
        }
    }

    map.into_values().collect()
}
