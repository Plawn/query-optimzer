use anyhow::{Result, bail};
use async_trait::async_trait;
use optimization_framework::{Domain, EvalResult, FailureReason, ProgressCallback, RoundContext};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::evaluator::{self, Evaluator};
use crate::git::GitManager;
use crate::prompts;
use crate::runner::{self, CliRunner, LineCallback};
use crate::types::*;

/// The code optimization domain.
///
/// Uses CLI-based LLMs (Claude Code / Codex) to audit and remediate code,
/// with evaluation via static analysis and/or LLM audit.
pub struct CodeDomain {
    git: Arc<Mutex<GitManager>>,
    remediation_runner: Box<dyn CliRunner>,
    evaluator: Box<dyn Evaluator>,
    cli_timeout: Duration,
    progress: Option<Arc<dyn ProgressCallback<CodeDomain>>>,
    phases: Vec<CodePhase>,
    /// Claude session ID for resuming context across rounds.
    last_session_id: Mutex<Option<String>>,
}

impl CodeDomain {
    pub async fn new(
        config: &CodeConfig,
        progress: Option<Arc<dyn ProgressCallback<CodeDomain>>>,
    ) -> Result<Self> {
        if config.phases.is_empty() {
            bail!("'phases' must not be empty. Specify at least one phase (e.g. security_audit, code_quality, performance, bug_detection, correctness_audit, combined).");
        }

        let git = GitManager::initialize(&config.workdir, &config.branch).await?;
        let remediation_runner = runner::create_runner(&config.remediation_provider)?;
        let evaluator = evaluator::create_evaluator(config)?;

        Ok(Self {
            git: Arc::new(Mutex::new(git)),
            remediation_runner,
            evaluator,
            cli_timeout: Duration::from_secs(config.cli_timeout_sec),
            progress,
            phases: config.phases.clone(),
            last_session_id: Mutex::new(None),
        })
    }

    /// Clean up and restore the original branch.
    /// Should be called on exit (normal completion, error, or Ctrl+C).
    pub async fn cleanup(&self) {
        let git = self.git.lock().await;
        if let Err(e) = git.restore_original_branch().await {
            warn!("Cleanup failed: {}", e);
        }
    }

    /// Apply the best optimization result and commit it on the work branch.
    /// If `report` is provided, it is written as `code_optimization_report.md`
    /// in the workdir and included in the commit.
    /// Returns (branch_name, commit_hash).
    pub async fn apply_best_result(
        &self,
        diff: &str,
        summary: &str,
        report: Option<&str>,
    ) -> Result<(String, String)> {
        let git = self.git.lock().await;

        if diff.is_empty() {
            bail!("No diff to apply");
        }

        // Tree may be dirty from evaluate() (no-revert optimization).
        // Revert to baseline before applying the best cumulative diff.
        git.revert_to_baseline().await?;
        git.apply_diff(diff).await?;

        // Write the report into the workdir so it gets included in the commit
        if let Some(report_content) = report {
            let report_path = git.workdir().join("code_optimization_report.md");
            tokio::fs::write(&report_path, report_content).await?;
            info!("Report written to {}", report_path.display());
        }

        let message = format!(
            "code-optimizer: apply best optimization result\n\n{}",
            summary
        );
        let commit_hash = git.commit_changes(&message).await?;
        let branch = git.current_branch().await?;

        info!("Committed best result on branch '{}': {}", branch, commit_hash);
        Ok((branch, commit_hash))
    }
}

#[async_trait]
impl Domain for CodeDomain {
    type Config = CodeConfig;
    type State = CodeState;
    type Candidate = CodeCandidate;
    type Metrics = CodeMetrics;
    type Phase = CodePhase;

    async fn initialize(
        &self,
        config: &Self::Config,
    ) -> Result<(Self::State, EvalResult<Self::Metrics>)> {
        info!("Initializing code optimizer...");

        let git = self.git.lock().await;

        // Resolve target globs
        let target_files = resolve_globs(&config.target, &config.exclude, git.workdir())?;
        if target_files.is_empty() {
            bail!("No files matched the target globs: {:?}", config.target);
        }
        info!("Found {} target files", target_files.len());

        // Hash baseline files
        let baseline_file_hashes =
            GitManager::hash_files(git.workdir(), &target_files).await?;

        let baseline_commit = git.baseline_commit().map(|s| s.to_string());

        let state = CodeState {
            target_files: target_files.clone(),
            baseline_file_hashes,
            baseline_commit,
        };

        // Run baseline evaluation
        info!("Running baseline evaluation...");
        let baseline_metrics = self
            .evaluator
            .evaluate(git.workdir(), &target_files, "")
            .await?;

        info!(
            "Baseline: weighted_issues={:.1}, quality_score={:.1}, issues={}",
            baseline_metrics.issue_count,
            baseline_metrics.quality_score,
            baseline_metrics.issues.len(),
        );
        for issue in &baseline_metrics.issues {
            let location = match (&issue.file, issue.line) {
                (Some(f), Some(l)) => format!(" ({}:{})", f, l),
                (Some(f), None) => format!(" ({})", f),
                _ => String::new(),
            };
            info!(
                "  [{:?}] [{}] {}{}",
                issue.severity, issue.category, issue.message, location,
            );
        }

        let baseline_result = EvalResult {
            id: 0,
            name: "baseline".to_string(),
            analysis: format!(
                "Baseline: {} issues found (weighted: {:.1})",
                baseline_metrics.issues.len(),
                baseline_metrics.issue_count,
            ),
            metrics: Some(baseline_metrics),
            is_valid: true,
            failure_reason: FailureReason::None,
            improvement_pct: None,
            category: None,
        };

        Ok((state, baseline_result))
    }

    async fn generate_candidates(
        &self,
        ctx: &RoundContext<'_, Self>,
    ) -> Result<Vec<Self::Candidate>> {
        let git = self.git.lock().await;

        let best_diff = ctx
            .current_best
            .metrics
            .as_ref()
            .map(|m| m.applied_diff.as_str())
            .unwrap_or("");

        // [A] Ensure tree is at best state (clean slate, then apply best)
        git.revert_to_baseline().await?;
        if !best_diff.is_empty() {
            if let Err(e) = git.apply_diff(best_diff).await {
                warn!("Failed to apply best diff, starting from baseline: {}", e);
            }
        }

        // [C] FRESH AUDIT on current best state
        let fresh_issues = match self
            .evaluator
            .evaluate(git.workdir(), &ctx.state.target_files, best_diff)
            .await
        {
            Ok(metrics) => {
                info!(
                    "Pre-audit: {} issues, quality={:.0}",
                    metrics.issues.len(),
                    metrics.quality_score
                );
                if let Some(ref p) = self.progress {
                    for issue in &metrics.issues {
                        p.on_live_output(
                            "pre-audit",
                            &format!(
                                "[{:?}] [{}] {}",
                                issue.severity, issue.category, issue.message
                            ),
                        );
                    }
                }
                metrics.issues
            }
            Err(e) => {
                warn!("Pre-audit failed, using stale issues: {}", e);
                ctx.current_best
                    .metrics
                    .as_ref()
                    .map(|m| m.issues.clone())
                    .unwrap_or_default()
            }
        };

        // Focus issues based on phase guidance (avoid distracting the LLM)
        let phase_issues = filter_issues_for_phase(&ctx.strategy.phase, &fresh_issues);
        let issues_for_prompt = if phase_issues.is_empty() {
            fresh_issues.clone()
        } else {
            phase_issues
        };

        // Narrow remediation context to files that actually contain issues
        let remediation_files = derive_focus_files(&issues_for_prompt, &ctx.state.target_files);

        // Build the remediation prompt with focused issues
        let history_context = ctx.history.to_context_string();
        let attempts_log = build_attempts_log(ctx.previous_attempts);

        let prompt = prompts::build_remediation_prompt(
            ctx.config,
            &ctx.strategy.phase,
            &issues_for_prompt,
            &history_context,
            &attempts_log,
            &remediation_files,
        );

        // Build a line callback from progress for live output streaming
        let line_cb: Option<LineCallback> = self.progress.as_ref().map(|p| {
            let p = p.clone();
            Arc::new(move |line: &str| p.on_live_output("remediation", line)) as LineCallback
        });

        // [B] Get session_id for resume
        let session_id = self.last_session_id.lock().await.clone();

        // Run remediation with resume
        let result = self
            .remediation_runner
            .run_remediation(
                git.workdir(),
                &prompt,
                &remediation_files,
                self.cli_timeout,
                line_cb.as_ref(),
                session_id.as_deref(),
            )
            .await;

        // [A] Capture diff WITHOUT reverting — tree stays dirty for evaluate()
        let cumulative_diff = git.capture_diff().await?;

        if cumulative_diff.trim().is_empty() {
            // Don't update session_id on empty results — retry should not
            // resume a session whose context assumed edits that didn't stick.
            match result {
                Ok(_) => {
                    warn!("Remediation produced no file changes");
                    return Ok(Vec::new());
                }
                Err(e) => {
                    warn!("Remediation failed: {}", e);
                    return Ok(Vec::new());
                }
            }
        }

        // [B] Store new session_id only after confirming we have a real diff
        if let Ok(ref rem) = result {
            if let Some(ref sid) = rem.session_id {
                *self.last_session_id.lock().await = Some(sid.clone());
            }
        }

        let files_modified = GitManager::files_in_diff(&cumulative_diff);
        let analysis = result
            .map(|r| r.output)
            .unwrap_or_else(|e| format!("Remediation error: {}", e));

        let candidate = CodeCandidate {
            name: format!("round-{}-{:?}", ctx.round, ctx.strategy.phase),
            analysis: crate::runner::truncate(&analysis, 1000),
            diff: cumulative_diff,
            optimization_type: Some(format!("{:?}", ctx.strategy.phase)),
            files_modified,
        };

        Ok(vec![candidate])
    }

    async fn evaluate(
        &self,
        _config: &Self::Config,
        state: &Self::State,
        candidate: &Self::Candidate,
        baseline_metric: f64,
        attempt_id: usize,
    ) -> Result<EvalResult<Self::Metrics>> {
        let git = self.git.lock().await;

        // [A] Tree already has candidate changes from generate_candidates().
        // No apply_diff needed — just evaluate the current state.

        let eval_result = self
            .evaluator
            .evaluate(git.workdir(), &state.target_files, &candidate.diff)
            .await;

        // [A] DON'T revert — next generate_candidates() handles cleanup via
        // revert_to_baseline() at the start.

        match eval_result {
            Ok(metrics) => {
                let candidate_metric = metrics.issue_count;
                let improvement_pct = if baseline_metric > 0.0 {
                    ((baseline_metric - candidate_metric) / baseline_metric) * 100.0
                } else if candidate_metric == 0.0 {
                    0.0
                } else {
                    -100.0
                };

                info!(
                    "Candidate '{}': issues={:.1} (was {:.1}), improvement={:+.1}%",
                    candidate.name, candidate_metric, baseline_metric, improvement_pct,
                );

                Ok(EvalResult {
                    id: attempt_id,
                    name: candidate.name.clone(),
                    analysis: candidate.analysis.clone(),
                    metrics: Some(metrics),
                    is_valid: true,
                    failure_reason: FailureReason::None,
                    improvement_pct: Some(improvement_pct),
                    category: candidate.optimization_type.clone(),
                })
            }
            Err(e) => {
                warn!("Evaluation failed for '{}': {}", candidate.name, e);
                Ok(EvalResult {
                    id: attempt_id,
                    name: candidate.name.clone(),
                    analysis: format!("Evaluation error: {}", e),
                    metrics: None,
                    is_valid: false,
                    failure_reason: FailureReason::Runtime(e.to_string()),
                    improvement_pct: None,
                    category: candidate.optimization_type.clone(),
                })
            }
        }
    }

    fn generate_report(
        &self,
        _config: &Self::Config,
        _state: &Self::State,
        baseline: &EvalResult<Self::Metrics>,
        best: &EvalResult<Self::Metrics>,
        attempts: &[EvalResult<Self::Metrics>],
    ) -> Result<String> {
        crate::report::generate_report(baseline, best, attempts)
    }

    fn primary_metric(metrics: &Self::Metrics) -> f64 {
        metrics.issue_count
    }

    fn initial_phase(&self) -> Self::Phase {
        self.phases[0].clone()
    }

    fn next_phase(&self, current: &Self::Phase) -> Option<Self::Phase> {
        let idx = self.phases.iter().position(|p| p == current)?;
        self.phases.get(idx + 1).cloned()
    }

    fn max_rounds(&self, config: &Self::Config) -> usize {
        config.max_rounds
    }

    fn min_improvement_threshold(&self, config: &Self::Config) -> f64 {
        config.min_improvement_threshold
    }

    fn generation_retries(&self) -> usize {
        2
    }

    fn phase_transition_threshold(&self) -> usize {
        2
    }

    fn should_stop(&self, ctx: &RoundContext<'_, Self>) -> Option<String> {
        check_convergence(ctx)
    }

    fn candidate_info(candidate: &Self::Candidate) -> (String, Option<String>) {
        (candidate.name.clone(), candidate.optimization_type.clone())
    }
}

// --- Helpers ---

fn resolve_globs(
    targets: &[String],
    excludes: &[String],
    workdir: &std::path::Path,
) -> Result<Vec<String>> {
    let mut files = Vec::new();

    for pattern in targets {
        let full_pattern = workdir.join(pattern).to_string_lossy().to_string();
        for entry in glob::glob(&full_pattern)? {
            if let Ok(path) = entry {
                if path.is_file() {
                    // Get relative path from workdir
                    if let Ok(rel) = path.strip_prefix(workdir) {
                        let rel_str = rel.to_string_lossy().to_string();

                        // Check excludes
                        let excluded = excludes.iter().any(|ex| {
                            let ex_pattern =
                                workdir.join(ex).to_string_lossy().to_string();
                            glob::Pattern::new(&ex_pattern)
                                .map(|p| p.matches_path(&path))
                                .unwrap_or(false)
                        });

                        if !excluded {
                            files.push(rel_str);
                        }
                    }
                }
            }
        }
    }

    files.sort();
    files.dedup();
    Ok(files)
}

/// Filter issues to align with the current phase.
/// Keep all critical/high issues regardless of category.
fn filter_issues_for_phase(phase: &CodePhase, issues: &[Issue]) -> Vec<Issue> {
    if matches!(phase, CodePhase::Combined) {
        return issues.to_vec();
    }

    let allowed = phase_allowed_categories(phase);
    issues
        .iter()
        .filter(|issue| issue_matches_phase(issue, &allowed))
        .cloned()
        .collect()
}

fn phase_allowed_categories(phase: &CodePhase) -> &'static [&'static str] {
    match phase {
        CodePhase::SecurityAudit => &["security", "auth", "secret"],
        CodePhase::CodeQuality => &["quality", "maintainability"],
        CodePhase::Performance => &["performance"],
        CodePhase::BugDetection => &["bug", "race_condition", "null_safety"],
        CodePhase::CorrectnessAudit => &["correctness", "algorithm", "logic", "specification"],
        CodePhase::Combined => &[],
    }
}

fn issue_matches_phase(issue: &Issue, allowed: &[&str]) -> bool {
    // Always include critical/high issues
    if matches!(issue.severity, IssueSeverity::Critical | IssueSeverity::High) {
        return true;
    }

    // Static analysis categories are tool names; don't filter them out
    if let Some(ref source) = issue.source {
        if source != "llm-audit" {
            return true;
        }
    }

    if allowed.is_empty() {
        return true;
    }

    let cat = issue.category.to_lowercase();
    allowed.iter().any(|k| cat.contains(k))
}

/// Prefer a focused set of files for remediation to reduce LLM drift,
/// but keep all targets if the total set is small enough to provide full context.
fn derive_focus_files(issues: &[Issue], target_files: &[String]) -> Vec<String> {
    if target_files.is_empty() {
        return Vec::new();
    }

    // Threshold for "small project": if it's small, just give full context.
    const SMALL_PROJECT_THRESHOLD: usize = 20;
    if target_files.len() <= SMALL_PROJECT_THRESHOLD {
        return target_files.to_vec();
    }

    let target_set: HashSet<&str> = target_files.iter().map(|s| s.as_str()).collect();
    let mut seen = HashSet::new();
    let mut focus = Vec::new();

    for issue in issues {
        if let Some(ref file) = issue.file {
            if target_set.contains(file.as_str()) && seen.insert(file.clone()) {
                focus.push(file.clone());
            }
        }
    }

    if focus.is_empty() {
        target_files.to_vec()
    } else {
        focus
    }
}

/// Check whether the optimization has converged and should stop.
///
/// Returns `Some(reason)` if converged, `None` if we should keep going.
///
/// Three convergence conditions:
/// 1. **Quality target reached** — quality_score >= quality_target (default 90)
/// 2. **Score stagnation** — the last N scores are within tolerance of each other,
///    meaning the LLM is finding roughly the same issues every time
/// 3. **Only low-severity issues remain** — no critical/high/medium issues left,
///    further optimization would be chasing noise
fn check_convergence(ctx: &RoundContext<'_, CodeDomain>) -> Option<String> {
    let config = ctx.config;

    // Check 1: quality target reached
    if let Some(ref metrics) = ctx.current_best.metrics {
        if metrics.quality_score >= config.quality_target {
            return Some(format!(
                "quality score {:.0} >= target {:.0}",
                metrics.quality_score, config.quality_target
            ));
        }

        // Check 3: only low-severity issues remain
        let has_actionable = metrics.issues.iter().any(|i| {
            matches!(
                i.severity,
                IssueSeverity::Critical | IssueSeverity::High | IssueSeverity::Medium
            )
        });
        if !has_actionable && !metrics.issues.is_empty() {
            return Some(format!(
                "only {0} low/info issues remain — not worth chasing",
                metrics.issues.len()
            ));
        }
    }

    // Check 2: best-score stagnation
    //
    // Compute the running-best (cumulative minimum) at each attempt.
    // Stagnation = the running best hasn't improved by more than `tolerance`%
    // (relative to the oldest best in the window) over the last `window` attempts.
    //
    // Example (NOT stagnation): scores [8.1, 9.1, 6.1]
    //   running best = [8.1, 8.1, 6.1]
    //   oldest=8.1, current=6.1, improvement=24.7% > 5% → continue
    //
    // Example (stagnation): scores [6.1, 7.0, 6.5, 6.0]
    //   running best = [6.1, 6.1, 6.1, 6.0]
    //   oldest=6.1, current=6.0, improvement=1.6% ≤ 5% → stop
    let window = config.stagnation_window;
    let tolerance = config.stagnation_tolerance;
    if ctx.previous_attempts.len() >= window {
        let mut running_best = f64::MAX;
        let running_bests: Vec<f64> = ctx
            .previous_attempts
            .iter()
            .filter_map(|a| a.metrics.as_ref().map(|m| m.issue_count))
            .map(|score| {
                running_best = running_best.min(score);
                running_best
            })
            .collect();

        if running_bests.len() >= window {
            let current_best = running_bests[running_bests.len() - 1];
            let oldest_best = running_bests[running_bests.len() - window];
            let improvement_pct = if oldest_best > 0.0 {
                ((oldest_best - current_best) / oldest_best) * 100.0
            } else {
                0.0
            };

            if improvement_pct <= tolerance {
                return Some(format!(
                    "best score stagnated (last {} attempts: {:.1} → {:.1}, improvement {:.1}% ≤ {:.1}% threshold)",
                    window, oldest_best, current_best, improvement_pct, tolerance,
                ));
            }
        }
    }

    None
}

/// Build a detailed log of ALL past attempts for the LLM prompt.
///
/// This is the key anti-loop mechanism: the LLM sees exactly what was tried,
/// what files were changed, whether it improved or regressed, and why failures happened.
fn build_attempts_log(attempts: &[EvalResult<CodeMetrics>]) -> String {
    if attempts.is_empty() {
        return String::new();
    }

    let mut log = String::new();

    for attempt in attempts {
        let status = if !attempt.is_valid {
            format!("FAILED ({})", attempt.failure_reason)
        } else if let Some(pct) = attempt.improvement_pct {
            if pct > 0.0 {
                format!("IMPROVED by {:.1}%", pct)
            } else if pct < 0.0 {
                format!("REGRESSED by {:.1}%", pct.abs())
            } else {
                "NO CHANGE".to_string()
            }
        } else {
            "EVALUATED".to_string()
        };

        log.push_str(&format!("- Round '{}': {}\n", attempt.name, status));

        // Show what files were modified (from the diff in metrics)
        if let Some(ref metrics) = attempt.metrics {
            let files = crate::git::GitManager::files_in_diff(&metrics.applied_diff);
            if !files.is_empty() {
                log.push_str(&format!(
                    "  Files changed: {}\n",
                    files.join(", ")
                ));
            }
            log.push_str(&format!(
                "  Result: {:.1} weighted issues (quality={:.0})\n",
                metrics.issue_count, metrics.quality_score,
            ));
        }

        // Show a summary of what was attempted
        if !attempt.analysis.is_empty() {
            let summary = crate::runner::truncate(&attempt.analysis, 200);
            log.push_str(&format!("  What was tried: {}\n", summary));
        }
    }

    log
}
