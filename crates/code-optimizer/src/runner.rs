use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tracing::{debug, info, warn};

use crate::types::{AuditResult, RemediationResult};

/// Callback invoked for each line of CLI output during remediation.
pub type LineCallback = Arc<dyn Fn(&str) + Send + Sync>;

/// Trait for CLI-based LLM runners (audit and remediation).
#[async_trait]
pub trait CliRunner: Send + Sync {
    /// Run an audit pass: analyze files and return structured issues.
    async fn run_audit(
        &self,
        workdir: &Path,
        prompt: &str,
        files: &[String],
        timeout: Duration,
        max_turns: usize,
    ) -> Result<AuditResult>;

    /// Run a remediation pass: the LLM writes/edits files directly.
    async fn run_remediation(
        &self,
        workdir: &Path,
        prompt: &str,
        files: &[String],
        timeout: Duration,
        on_output: Option<&LineCallback>,
        resume_session_id: Option<&str>,
    ) -> Result<RemediationResult>;

    fn name(&self) -> &str;
}

// --- Claude Code runner ---
//
// Uses `claude -p` (print/non-interactive mode).
// Prompt is piped via stdin to avoid shell argument size limits.
//
// Audit:       claude -p --output-format json --max-turns 1
// Remediation: claude -p --allowedTools "Edit,Write,Read,Glob,Grep" --max-turns 10

pub struct ClaudeRunner;

impl ClaudeRunner {
    /// Spawn `claude -p`, write prompt to stdin, and stream stdout line-by-line.
    /// Each line is logged at DEBUG level as it arrives.
    async fn spawn_claude(
        workdir: &Path,
        prompt: &str,
        extra_args: &[&str],
        timeout: Duration,
        on_output: Option<&LineCallback>,
    ) -> Result<std::process::Output> {
        let mut cmd = Command::new("claude");
        cmd.arg("-p")
            .args(extra_args)
            .current_dir(workdir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        debug!(
            "Executing: claude -p {} (workdir={}, timeout={}s, prompt={} bytes)",
            extra_args.join(" "),
            workdir.display(),
            timeout.as_secs(),
            prompt.len(),
        );

        let mut child = cmd.spawn().context("Failed to spawn claude CLI")?;

        // Write prompt to stdin
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(prompt.as_bytes())
                .await
                .context("Failed to write prompt to claude stdin")?;
        }

        let stdout_pipe = child.stdout.take().context("Failed to capture claude stdout")?;
        let stderr_pipe = child.stderr.take().context("Failed to capture claude stderr")?;

        let stderr_handle = tokio::spawn(async move {
            let mut buf = String::new();
            let mut reader = BufReader::new(stderr_pipe);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line).await {
                    Ok(0) => break,
                    Ok(_) => buf.push_str(&line),
                    Err(_) => break,
                }
            }
            buf
        });

        let cb = on_output.cloned();
        let stdout_handle = tokio::spawn(async move {
            let mut buf = String::new();
            let mut reader = BufReader::new(stdout_pipe);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line).await {
                    Ok(0) => break,
                    Ok(_) => {
                        debug!("[claude] {}", line.trim_end());
                        if let Some(ref cb) = cb {
                            cb(line.trim_end());
                        }
                        buf.push_str(&line);
                    }
                    Err(_) => break,
                }
            }
            buf
        });

        let work = async {
            let stdout = stdout_handle.await.unwrap_or_default();
            let stderr = stderr_handle.await.unwrap_or_default();
            let status = child.wait().await.context("Failed to wait for claude")?;
            Ok::<_, anyhow::Error>(std::process::Output {
                status,
                stdout: stdout.into_bytes(),
                stderr: stderr.into_bytes(),
            })
        };

        tokio::time::timeout(timeout, work)
            .await
            .context("Claude CLI timed out")?
    }
}

#[async_trait]
impl CliRunner for ClaudeRunner {
    async fn run_audit(
        &self,
        workdir: &Path,
        prompt: &str,
        files: &[String],
        timeout: Duration,
        max_turns: usize,
    ) -> Result<AuditResult> {
        info!("Running Claude Code audit (max_turns={})...", max_turns);

        // Include file list in the prompt
        let full_prompt = if files.is_empty() {
            prompt.to_string()
        } else {
            format!("{}\n\nTarget files:\n{}", prompt, files.join("\n"))
        };

        let max_turns_str = max_turns.to_string();
        let output = Self::spawn_claude(
            workdir,
            &full_prompt,
            &["--output-format", "json", "--max-turns", &max_turns_str],
            timeout,
            None,
        )
        .await?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        debug!("Claude audit raw output ({} bytes):\n{}", stdout.len(), stdout);

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            warn!("Claude audit exited with non-zero status: {}", stderr);
        }

        parse_claude_json_output(&stdout)
    }

    async fn run_remediation(
        &self,
        workdir: &Path,
        prompt: &str,
        files: &[String],
        timeout: Duration,
        on_output: Option<&LineCallback>,
        resume_session_id: Option<&str>,
    ) -> Result<RemediationResult> {
        info!("Running Claude Code remediation...");

        let full_prompt = if files.is_empty() {
            prompt.to_string()
        } else {
            format!("{}\n\nTarget files:\n{}", prompt, files.join("\n"))
        };

        let mut args: Vec<&str> = vec![
            "--output-format", "json",
            "--allowedTools", "Edit,Write,Read,Glob,Grep",
            "--max-turns", "10",
        ];

        // Resume from previous session if available
        if let Some(sid) = resume_session_id {
            args.push("--resume");
            args.push(sid);
            info!("Resuming Claude session: {}", sid);
        }

        // With --output-format json, output is buffered (no real-time streaming).
        // We fire the callback post-hoc after parsing the result.
        let output = Self::spawn_claude(
            workdir,
            &full_prompt,
            &args,
            timeout,
            None, // no streaming callback — output is JSON
        )
        .await?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if !output.status.success() {
            warn!("Claude remediation non-zero exit: {}", stderr);
        }

        debug!(
            "Claude remediation complete ({} bytes output)",
            stdout.len()
        );

        // Parse JSON envelope for result text and session_id
        let (result_text, session_id) = parse_claude_remediation_output(&stdout);

        // Fire callback post-hoc with lines from the result
        if let Some(cb) = on_output {
            for line in result_text.lines() {
                cb(line);
            }
        }

        Ok(RemediationResult {
            output: result_text,
            session_id,
        })
    }

    fn name(&self) -> &str {
        "claude"
    }
}

// --- Codex runner ---
//
// Uses `codex exec` (non-interactive mode).
// Prompt is piped via stdin (using `-` as the PROMPT argument).
//
// Audit:       codex exec --full-auto --json -
// Remediation: codex exec --full-auto -

pub struct CodexRunner;

impl CodexRunner {
    /// Spawn `codex exec`, write prompt to stdin, and stream stdout line-by-line.
    /// Each line is logged at DEBUG level as it arrives.
    async fn spawn_codex(
        workdir: &Path,
        prompt: &str,
        extra_args: &[&str],
        timeout: Duration,
        on_output: Option<&LineCallback>,
    ) -> Result<std::process::Output> {
        let mut cmd = Command::new("codex");
        cmd.arg("exec")
            .args(extra_args)
            .arg("-") // read prompt from stdin
            .current_dir(workdir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        debug!(
            "Executing: codex exec {} - (workdir={}, timeout={}s, prompt={} bytes)",
            extra_args.join(" "),
            workdir.display(),
            timeout.as_secs(),
            prompt.len(),
        );

        let mut child = cmd.spawn().context("Failed to spawn codex CLI")?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(prompt.as_bytes())
                .await
                .context("Failed to write prompt to codex stdin")?;
        }

        let stdout_pipe = child.stdout.take().context("Failed to capture codex stdout")?;
        let stderr_pipe = child.stderr.take().context("Failed to capture codex stderr")?;

        // Collect stderr in background
        let stderr_handle = tokio::spawn(async move {
            let mut buf = String::new();
            let mut reader = BufReader::new(stderr_pipe);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line).await {
                    Ok(0) => break,
                    Ok(_) => buf.push_str(&line),
                    Err(_) => break,
                }
            }
            buf
        });

        // Stream stdout line-by-line, logging each at debug level
        let cb = on_output.cloned();
        let stdout_handle = tokio::spawn(async move {
            let mut buf = String::new();
            let mut reader = BufReader::new(stdout_pipe);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line).await {
                    Ok(0) => break,
                    Ok(_) => {
                        debug!("[codex] {}", line.trim_end());
                        if let Some(ref cb) = cb {
                            cb(line.trim_end());
                        }
                        buf.push_str(&line);
                    }
                    Err(_) => break,
                }
            }
            buf
        });

        let work = async {
            let stdout = stdout_handle.await.unwrap_or_default();
            let stderr = stderr_handle.await.unwrap_or_default();
            let status = child.wait().await.context("Failed to wait for codex")?;
            Ok::<_, anyhow::Error>(std::process::Output {
                status,
                stdout: stdout.into_bytes(),
                stderr: stderr.into_bytes(),
            })
        };

        tokio::time::timeout(timeout, work)
            .await
            .context("Codex CLI timed out")?
    }
}

#[async_trait]
impl CliRunner for CodexRunner {
    async fn run_audit(
        &self,
        workdir: &Path,
        prompt: &str,
        files: &[String],
        timeout: Duration,
        _max_turns: usize,
    ) -> Result<AuditResult> {
        info!("Running Codex audit...");

        let full_prompt = if files.is_empty() {
            prompt.to_string()
        } else {
            format!("{}\n\nTarget files:\n{}", prompt, files.join("\n"))
        };

        let output =
            Self::spawn_codex(workdir, &full_prompt, &["--full-auto", "--json"], timeout, None).await?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        debug!("Codex audit raw output ({} bytes):\n{}", stdout.len(), stdout);

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            warn!("Codex audit exited with non-zero status: {}", stderr);
        }

        parse_audit_output(&stdout)
    }

    async fn run_remediation(
        &self,
        workdir: &Path,
        prompt: &str,
        files: &[String],
        timeout: Duration,
        on_output: Option<&LineCallback>,
        _resume_session_id: Option<&str>,
    ) -> Result<RemediationResult> {
        info!("Running Codex remediation...");

        let full_prompt = if files.is_empty() {
            prompt.to_string()
        } else {
            format!("{}\n\nTarget files:\n{}", prompt, files.join("\n"))
        };

        let output =
            Self::spawn_codex(workdir, &full_prompt, &["--full-auto"], timeout, on_output).await?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        debug!("Codex remediation complete ({} bytes output)", stdout.len());
        Ok(RemediationResult {
            output: stdout.to_string(),
            session_id: None, // Codex does not support session resume
        })
    }

    fn name(&self) -> &str {
        "codex"
    }
}

// --- Factory ---

pub fn create_runner(provider: &str) -> Result<Box<dyn CliRunner>> {
    match provider {
        "claude" => {
            which::which("claude")
                .context("'claude' CLI not found in PATH. Install Claude Code first.")?;
            Ok(Box::new(ClaudeRunner))
        }
        "codex" => {
            which::which("codex")
                .context("'codex' CLI not found in PATH. Install Codex CLI first.")?;
            Ok(Box::new(CodexRunner))
        }
        other => bail!("Unknown provider '{}'. Supported: claude, codex", other),
    }
}

// --- Output parsing ---

/// Parse Claude `--output-format json` remediation output.
///
/// Extracts the `result` text and `session_id` from the JSON envelope.
/// Falls back to raw text with no session_id if JSON parsing fails.
fn parse_claude_remediation_output(raw: &str) -> (String, Option<String>) {
    if let Ok(envelope) = serde_json::from_str::<serde_json::Value>(raw) {
        let result_text = envelope
            .get("result")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let session_id = envelope
            .get("session_id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        (result_text, session_id)
    } else {
        // JSON parsing failed — return raw text, no session_id
        debug!("Failed to parse Claude JSON envelope, using raw output");
        (raw.to_string(), None)
    }
}

/// Parse Claude `--output-format json` output.
///
/// Claude returns `{"result": "<text>", "session_id": "...", ...}`.
/// The audit prompt asks the LLM to produce JSON, so `result` contains
/// either raw JSON or JSON wrapped in markdown fences.
fn parse_claude_json_output(raw: &str) -> Result<AuditResult> {
    // First, try to extract the "result" field from Claude's JSON envelope
    if let Ok(envelope) = serde_json::from_str::<serde_json::Value>(raw) {
        // Check for error conditions in the envelope (e.g. max_turns hit)
        let subtype = envelope.get("subtype").and_then(|v| v.as_str()).unwrap_or("");
        if subtype == "error_max_turns" {
            let result_text = envelope.get("result").and_then(|v| v.as_str()).unwrap_or("");
            if result_text.is_empty() {
                bail!(
                    "Claude audit hit max_turns limit before producing a result. \
                     Increase --max-turns or simplify the audit prompt."
                );
            }
        }

        if let Some(result_text) = envelope.get("result").and_then(|v| v.as_str()) {
            if result_text.is_empty() {
                bail!("Claude returned an empty result field");
            }
            // The result field contains the LLM's text response — parse it
            if let Some(audit) = try_parse_json_audit(result_text) {
                return Ok(audit);
            }
            // If JSON parsing fails, fall back to text parsing of the result
            return Ok(text_to_audit_result(result_text));
        }

        // Envelope parsed but no result field — don't fall through to text-parsing
        // the raw JSON metadata as if it were audit findings
        bail!(
            "Claude JSON envelope has no 'result' field (subtype={})",
            subtype
        );
    }

    // If it's not a Claude JSON envelope, try parsing directly
    parse_audit_output(raw)
}

/// Parse generic audit output (for Codex or fallback).
/// Tries JSON first, then falls back to text parsing.
fn parse_audit_output(raw: &str) -> Result<AuditResult> {
    if let Some(result) = try_parse_json_audit(raw) {
        return Ok(result);
    }

    Ok(text_to_audit_result(raw))
}

fn text_to_audit_result(raw: &str) -> AuditResult {
    let issues = parse_text_issues(raw);
    let quality_score = if raw.trim().is_empty() {
        0.0
    } else if issues.is_empty() {
        100.0
    } else {
        let weighted: f64 = issues.iter().map(|i| i.severity.weight()).sum();
        (100.0 - weighted * 2.0).max(0.0)
    };

    AuditResult {
        quality_score,
        issues,
        summary: truncate(raw, 500),
    }
}

fn try_parse_json_audit(raw: &str) -> Option<AuditResult> {
    let trimmed = raw.trim();

    // Try the whole thing as-is
    if let Ok(result) = serde_json::from_str::<AuditResult>(trimmed) {
        return Some(result);
    }

    // Try to find JSON inside markdown code fences
    for start_marker in ["```json\n", "```\n"] {
        if let Some(start) = trimmed.find(start_marker) {
            let json_start = start + start_marker.len();
            if let Some(end) = trimmed[json_start..].find("```") {
                let json_str = &trimmed[json_start..json_start + end];
                if let Ok(result) = serde_json::from_str::<AuditResult>(json_str.trim()) {
                    return Some(result);
                }
            }
        }
    }

    // Try to find a top-level JSON object
    if let Some(start) = trimmed.find('{') {
        // Find matching closing brace
        let mut depth = 0;
        let mut end = start;
        for (i, ch) in trimmed[start..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = start + i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        if depth == 0 && end > start {
            let json_str = &trimmed[start..end];
            if let Ok(result) = serde_json::from_str::<AuditResult>(json_str) {
                return Some(result);
            }
        }
    }

    None
}

fn parse_text_issues(raw: &str) -> Vec<crate::types::Issue> {
    use crate::types::{Issue, IssueSeverity};

    let mut issues = Vec::new();
    let severity_keywords = [
        ("critical", IssueSeverity::Critical),
        ("security vulnerability", IssueSeverity::Critical),
        ("injection", IssueSeverity::Critical),
        ("high severity", IssueSeverity::High),
        ("warning", IssueSeverity::Medium),
        ("error", IssueSeverity::High),
        ("suggestion", IssueSeverity::Low),
        ("info", IssueSeverity::Info),
    ];

    for line in raw.lines() {
        let line_lower = line.to_lowercase().trim().to_string();
        if line_lower.is_empty() {
            continue;
        }
        for (keyword, severity) in &severity_keywords {
            if line_lower.contains(keyword) {
                issues.push(Issue {
                    severity: severity.clone(),
                    category: keyword.to_string(),
                    message: line.trim().to_string(),
                    rationale: None,
                    file: None,
                    line: None,
                    source: Some("text-parse".to_string()),
                });
                break;
            }
        }
    }

    issues
}

pub(crate) fn truncate(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len])
    }
}
