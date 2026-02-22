use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// --- Phases ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodePhase {
    SecurityAudit,
    CodeQuality,
    Performance,
    BugDetection,
    CorrectnessAudit,
    Combined,
}

impl CodePhase {
    pub fn get_phase_guidance(&self) -> &'static str {
        match self {
            CodePhase::SecurityAudit => {
                "You are an expert security researcher. Focus EXCLUSIVELY on identifying and fixing security vulnerabilities. \
                 Prioritize: injection flaws (SQL, command, etc.), broken authentication, sensitive data exposure (secrets in logs, \
                 unencrypted storage), insecure direct object references, and CSRF/XSS if applicable. \
                 Your goal is to make the code resilient against malicious actors."
            }
            CodePhase::CodeQuality => {
                "You are a senior staff engineer focusing on maintainability and long-term health. \
                 Focus on: reducing cognitive complexity, removing dead code, improving error handling (avoid unwrap/expect), \
                 ensuring consistent naming, and deduplicating logic. \
                 Your goal is to make the code highly readable and easy to modify for other developers."
            }
            CodePhase::Performance => {
                "You are a performance engineer specializing in low-latency systems. \
                 Focus on: reducing unnecessary allocations (especially in hot loops), optimizing algorithmic complexity, \
                 minimizing lock contention, improving cache locality, and using more efficient data structures. \
                 Your goal is to make the code as fast and resource-efficient as possible without sacrificing correctness."
            }
            CodePhase::BugDetection => {
                "You are a QA automation expert and debugger. \
                 Focus on: edge cases, boundary conditions, race conditions, potential panics (null derefs, index out of bounds), \
                 and logic errors where the implementation doesn't match the intent. \
                 Your goal is to eliminate all functional defects and ensure the code is robust under all conditions."
            }
            CodePhase::CorrectnessAudit => {
                "You are a formal verification engineer. \
                 Focus on: verifying that the implementation strictly adheres to the stated application goal and domain logic. \
                 Check invariants, state transitions, and business rules. \
                 Your goal is to ensure the code is 100% correct with respect to its intended purpose."
            }
            CodePhase::Combined => {
                "You are the lead architect overseeing the entire project. \
                 Apply a holistic approach to address the most critical issues across all categories. \
                 Prioritize fixes that have the highest impact on overall system stability, security, and performance. \
                 Your goal is to bring the codebase to a production-ready state."
            }
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "security_audit" => Some(Self::SecurityAudit),
            "code_quality" => Some(Self::CodeQuality),
            "performance" => Some(Self::Performance),
            "bug_detection" => Some(Self::BugDetection),
            "correctness_audit" => Some(Self::CorrectnessAudit),
            "combined" => Some(Self::Combined),
            _ => None,
        }
    }
}

// --- Evaluator mode ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvaluatorMode {
    StaticAnalysis,
    Llm,
    Combined,
}

impl Default for EvaluatorMode {
    fn default() -> Self {
        Self::Llm
    }
}

// --- Static analysis command ---

/// A configurable static analysis command.
///
/// The tool is language-agnostic: any command that writes diagnostics to
/// stdout/stderr can be used (clippy, eslint, ruff, pylint, golangci-lint, etc.).
///
/// ## Parsing modes
///
/// **With `issue_regex`**: Each regex match becomes one issue.
/// Use named capture groups to extract structured fields:
///   - `(?P<file>...)` — file path
///   - `(?P<line>...)` — line number
///   - `(?P<severity>...)` — severity string (mapped via `severity_map`)
///   - `(?P<message>...)` — issue message
///
/// If no named groups are present, the full match is used as the message.
///
/// **Without `issue_regex`**: If the command exits non-zero, every non-empty
/// stdout line is treated as a medium-severity issue.
///
/// ## Example configs
///
/// ```yaml
/// # Rust
/// - name: clippy
///   command: cargo
///   args: ["clippy", "--message-format=short", "--quiet"]
///   read_stderr: true
///   issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: (?P<severity>warning|error).*: (?P<message>.+)'
///   severity_map:
///     error: high
///     warning: medium
///
/// # Python
/// - name: ruff
///   command: ruff
///   args: ["check", "--output-format=text", "."]
///   issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: \w+ (?P<message>.+)'
///
/// # TypeScript
/// - name: eslint
///   command: eslint
///   args: ["--format=unix", "src/"]
///   issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: (?P<message>.+) \[(?P<severity>Error|Warning)\]'
///   severity_map:
///     Error: high
///     Warning: medium
///
/// # Go
/// - name: golangci-lint
///   command: golangci-lint
///   args: ["run", "--out-format=line-number"]
///   issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: (?P<message>.+)'
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticAnalysisCommand {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    /// Regex to extract issues from output. Supports named groups:
    /// `file`, `line`, `severity`, `message`. See struct-level docs for examples.
    #[serde(default)]
    pub issue_regex: Option<String>,
    /// Whether to expect JSON output from the tool.
    /// If true, 'issue_regex' is ignored and the output is parsed as JSON.
    /// Currently supports cargo clippy --message-format=json.
    #[serde(default)]
    pub use_json: bool,
    /// Map captured severity strings to issue severity levels.
    /// Keys are matched case-insensitively. Values: critical, high, medium, low, info.
    #[serde(default)]
    pub severity_map: HashMap<String, String>,
    /// Read from stderr instead of (or in addition to) stdout. Default: false.
    /// Useful for tools like `cargo clippy` that write diagnostics to stderr.
    #[serde(default)]
    pub read_stderr: bool,
}

// --- Config ---

fn default_max_rounds() -> usize {
    7
}
fn default_min_improvement_threshold() -> f64 {
    2.0
}
fn default_cli_timeout_sec() -> u64 {
    120
}
fn default_quality_target() -> f64 {
    90.0
}
fn default_stagnation_window() -> usize {
    3
}
fn default_stagnation_tolerance() -> f64 {
    5.0
}
fn default_audit_max_turns() -> usize {
    5
}
fn default_audit_provider() -> String {
    "claude".to_string()
}
fn default_remediation_provider() -> String {
    "claude".to_string()
}
fn default_branch() -> String {
    "code-optimizer/work".to_string()
}
fn default_workdir() -> String {
    ".".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeConfig {
    /// Glob patterns for files to analyze
    pub target: Vec<String>,

    /// Glob patterns for files to exclude
    #[serde(default)]
    pub exclude: Vec<String>,

    /// Analysis phases to run, in order. Required (error if empty).
    /// Valid values: security_audit, code_quality, performance, bug_detection, combined
    pub phases: Vec<CodePhase>,

    /// Description of what the application should do (used by CorrectnessAudit phase)
    #[serde(default)]
    pub application_goal: String,

    /// Custom audit prompt (appended to the built-in prompt)
    #[serde(default)]
    pub audit_prompt: String,

    /// Custom remediation prompt (appended to the built-in prompt)
    #[serde(default)]
    pub remediation_prompt: String,

    /// CLI tool for audit: "claude" or "codex"
    #[serde(default = "default_audit_provider")]
    pub audit_provider: String,

    /// CLI tool for remediation: "claude" or "codex"
    #[serde(default = "default_remediation_provider")]
    pub remediation_provider: String,

    /// How to evaluate: static_analysis, llm, or combined
    #[serde(default)]
    pub evaluator: EvaluatorMode,

    /// Static analysis commands to run
    #[serde(default)]
    pub static_analysis_commands: Vec<StaticAnalysisCommand>,

    /// Maximum optimization rounds
    #[serde(default = "default_max_rounds")]
    pub max_rounds: usize,

    /// Minimum improvement % to accept a candidate
    #[serde(default = "default_min_improvement_threshold")]
    pub min_improvement_threshold: f64,

    /// Timeout for CLI subprocess calls (seconds)
    #[serde(default = "default_cli_timeout_sec")]
    pub cli_timeout_sec: u64,

    /// Working directory (the repo to optimize)
    #[serde(default = "default_workdir")]
    pub workdir: String,

    /// Git branch name for optimization work
    #[serde(default = "default_branch")]
    pub branch: String,

    // --- Convergence settings ---

    /// Stop early if quality_score >= this value (0-100). Default: 90.
    /// When the code is "good enough", don't keep chasing phantom issues.
    #[serde(default = "default_quality_target")]
    pub quality_target: f64,

    /// Number of recent attempts to check for stagnation. Default: 3.
    /// If the best score hasn't improved by more than `stagnation_tolerance`%
    /// over the last N attempts, the optimizer stops.
    #[serde(default = "default_stagnation_window")]
    pub stagnation_window: usize,

    /// Minimum improvement percentage within the stagnation window to keep going.
    /// Default: 5.0 (%). If the best score hasn't improved by more than this
    /// percentage over the last `stagnation_window` attempts, the optimizer stops.
    #[serde(default = "default_stagnation_tolerance")]
    pub stagnation_tolerance: f64,

    /// Max turns for the LLM audit pass. Default: 5.
    /// Higher values give the LLM more turns to read files and detect
    /// cross-file issues (e.g. duplication between modules).
    #[serde(default = "default_audit_max_turns")]
    pub audit_max_turns: usize,
}

// --- State ---

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CodeState {
    /// Resolved target file paths
    pub target_files: Vec<String>,

    /// SHA256 hashes of files at baseline
    pub baseline_file_hashes: HashMap<String, String>,

    /// Git commit hash at baseline
    pub baseline_commit: Option<String>,
}

// --- Candidate ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeCandidate {
    /// Human-readable name for this candidate
    pub name: String,

    /// LLM analysis summary
    pub analysis: String,

    /// Unified diff from baseline
    pub diff: String,

    /// Category of optimization
    pub optimization_type: Option<String>,

    /// Files modified by this candidate
    pub files_modified: Vec<String>,
}

// --- Issue ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSeverity {
    Critical,
    High,
    Medium,
    Low,
    Info,
}

impl IssueSeverity {
    pub fn weight(&self) -> f64 {
        match self {
            IssueSeverity::Critical => 10.0,
            IssueSeverity::High => 5.0,
            IssueSeverity::Medium => 2.0,
            IssueSeverity::Low => 1.0,
            IssueSeverity::Info => 0.1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Issue {
    pub severity: IssueSeverity,
    pub category: String,
    pub message: String,
    /// Detailed reason why this is an issue and how it might be fixed.
    #[serde(default)]
    pub rationale: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub line: Option<usize>,
    #[serde(default)]
    pub source: Option<String>,
}

// --- Severity breakdown ---

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IssueSeverityBreakdown {
    pub critical: usize,
    pub high: usize,
    pub medium: usize,
    pub low: usize,
    pub info: usize,
}

impl IssueSeverityBreakdown {
    pub fn weighted_count(&self) -> f64 {
        self.critical as f64 * 10.0
            + self.high as f64 * 5.0
            + self.medium as f64 * 2.0
            + self.low as f64 * 1.0
            + self.info as f64 * 0.1
    }

    pub fn from_issues(issues: &[Issue]) -> Self {
        let mut breakdown = Self::default();
        for issue in issues {
            match issue.severity {
                IssueSeverity::Critical => breakdown.critical += 1,
                IssueSeverity::High => breakdown.high += 1,
                IssueSeverity::Medium => breakdown.medium += 1,
                IssueSeverity::Low => breakdown.low += 1,
                IssueSeverity::Info => breakdown.info += 1,
            }
        }
        breakdown
    }
}

// --- Tool result (static analysis) ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResult {
    pub tool_name: String,
    pub exit_code: i32,
    pub issues_found: usize,
    pub raw_output: String,
}

// --- Metrics ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeMetrics {
    /// Weighted issue count (primary metric, lower = better)
    pub issue_count: f64,

    /// Quality score 0-100 (higher = better, informational)
    pub quality_score: f64,

    /// All issues found
    pub issues: Vec<Issue>,

    /// Breakdown by severity
    pub issues_by_severity: IssueSeverityBreakdown,

    /// Static analysis tool results
    pub static_analysis_results: Vec<ToolResult>,

    /// The diff that produced these metrics (cumulative from baseline)
    pub applied_diff: String,
}

// --- Remediation result ---

/// Result from a remediation CLI run, including the LLM session ID for resume support.
#[derive(Debug, Clone)]
pub struct RemediationResult {
    /// The text output from the remediation run.
    pub output: String,
    /// Session ID for resuming context (Claude only; None for Codex).
    pub session_id: Option<String>,
}

// --- Audit result (from LLM) ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditResult {
    pub quality_score: f64,
    pub issues: Vec<Issue>,
    pub summary: String,
}

impl Default for AuditResult {
    fn default() -> Self {
        Self {
            quality_score: 0.0,
            issues: Vec::new(),
            summary: String::new(),
        }
    }
}
