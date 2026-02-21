# Code Optimization Report

## Summary

| Metric | Baseline | Best | Delta |
|--------|----------|------|-------|
| Weighted Issues | 8.1 | 6.1 | -2.0 (-25%) |
| Quality Score | 82/100 | 87/100 | +5 |
| Total Issues | 6 | 6 | +0 |
| Rounds | 3 |  |  |

### Issue Breakdown by Severity

| Severity | Weight | Baseline | Best | Delta |
|----------|--------|----------|------|-------|
| Critical | x10 | 0 | 0 | +0 |
| High | x5 | 0 | 0 | +0 |
| Medium | x2 | 3 | 1 | -2 |
| Low | x1 | 2 | 4 | +2 |
| Info | x0.1 | 1 | 1 | +0 |

## Baseline Issues

The baseline had **6** issues (weighted: **8.1**, quality: **82/100**).

| Severity | Category | Message | Location |
|----------|----------|---------|----------|
| **MEDIUM** | performance | Claude/Codex child processes are spawned without `kill_on_drop(true)`. If the timeout in `tokio::time::timeout` fires, the child process is orphaned (not killed) because tokio's `Child::drop` does not kill by default. StaticAnalysisEvaluator correctly sets `kill_on_drop(true)` at evaluator.rs:51 but the CLI runners do not. This can leak long-running LLM processes. | `crates/code-optimizer/src/runner.rs:62` |
| **MEDIUM** | correctness | truncate_string uses byte-level slicing `&s[..max_len]` which will panic if max_len lands inside a multi-byte UTF-8 character. LLM output frequently contains em-dashes, smart quotes, or emoji. Use `s.char_indices()` to find a safe boundary or `s.chars().take(n).collect()`. | `crates/code-optimizer/src/domain.rs:606` |
| **MEDIUM** | correctness | Same byte-level UTF-8 slicing bug as domain.rs truncate_string. `&s[..max_len]` will panic on multi-byte characters. Called on LLM audit summary text which commonly contains non-ASCII. | `crates/code-optimizer/src/runner.rs:628` |
| **LOW** | correctness | `dedup_issues` collects results via `map.into_values().collect()` which produces non-deterministic ordering due to HashMap iteration order. This means reports and issue lists can vary between runs even for identical code, complicating reproducibility and diff-based comparisons. | `crates/code-optimizer/src/evaluator.rs:462` |
| **LOW** | quality | `filter_issues_to_targets` uses `HashMap<String, bool>` as a set. `HashSet<String>` would be semantically clearer and avoids the unused bool values. | `crates/code-optimizer/src/evaluator.rs:420` |
| **INFO** | correctness | The fallback JSON extraction in `try_parse_json_audit` uses brace-depth counting that doesn't account for braces inside JSON string literals. If LLM output contains `{` or `}` in string values outside the actual JSON object, the extraction may grab the wrong substring. This is a best-effort fallback so impact is low, but worth noting. | `crates/code-optimizer/src/runner.rs:558` |

## Optimization Rounds

### Round 1 — round-1-CodeQuality (IMPROVED)

- **Phase**: CodeQuality
- **Issues**: 7.1 weighted (6 total) — 2 medium, 3 low, 1 info
- **Quality**: 86/100
- **Improvement**: +12.3%
- **Files modified**: crates/code-optimizer/src/runner.rs
- **Diff**: +101 / -160 lines

<details>
<summary>LLM analysis</summary>

Compiles successfully. The only warning is pre-existing in `evaluator.rs`, not from my changes.

The change extracted a shared `spawn_cli_tool` free function that handles the common logic: configuring stdio, spawning the process, writing the prompt to stdin, streaming stdout/stderr via background tasks, waiting with timeout, and building the `Output`. Both `spawn_claude` and `spawn_codex` now delegate to it, each just configuring their specific command and args (3 lines each instead of ~50).

</details>

**Issues found:**

| Severity | Category | Message | Location |
|----------|----------|---------|----------|
| **MEDIUM** | correctness | Same UTF-8 byte-slicing panic as in domain.rs. `&s[..max_len]` will panic on multi-byte boundaries. This function is called on raw LLM output (text_to_audit_result → truncate), making it reachable in normal operation. | `crates/code-optimizer/src/runner.rs:569` |
| **MEDIUM** | correctness | truncate_string slices at byte offset `&s[..max_len]` which panics if max_len falls on a multi-byte UTF-8 char boundary. LLM outputs frequently contain non-ASCII characters. Use `s.char_indices().nth(max_len)` or `s.floor_char_boundary(max_len)` (nightly) to find a safe split point. | `crates/code-optimizer/src/domain.rs:606` |
| **LOW** | correctness | The fallback JSON extractor uses brace-depth counting to find the top-level object, but does not account for braces inside JSON string literals (e.g. `{"msg": "use { }"}`). This could extract a truncated or incorrect substring. Low severity because serde_json::from_str on the full input is tried first and this is only a last-resort fallback. | `crates/code-optimizer/src/runner.rs:499` |
| **LOW** | correctness | Git Command invocations do not set `kill_on_drop(true)`. If a future holding a git subprocess is cancelled (e.g. via CancellationToken or timeout), the child process continues running as an orphan. The static analysis evaluator correctly sets kill_on_drop(true) but git.rs does not. | `crates/code-optimizer/src/git.rs:26` |
| **LOW** | performance | resolve_globs performs synchronous filesystem I/O (glob::glob iteration, path.is_file()) inside a method called from an async context. For repos with thousands of files this can block the tokio runtime. Consider using tokio::task::spawn_blocking or an async glob. | `crates/code-optimizer/src/domain.rs:426` |
| **INFO** | quality | filter_issues_to_targets uses HashMap<String, bool> where a HashSet<String> would be simpler and more idiomatic — the bool value is never read. | `crates/code-optimizer/src/evaluator.rs:420` |

### Round 2 — round-2-CodeQuality (IMPROVED)

- **Phase**: CodeQuality
- **Issues**: 6.1 weighted (6 total) — 1 medium, 4 low, 1 info
- **Quality**: 87/100
- **Improvement**: +14.1%
- **Files modified**: crates/code-optimizer/src/domain.rs, crates/code-optimizer/src/evaluator.rs, crates/code-optimizer/src/runner.rs
- **Diff**: +119 / -166 lines

**Issues found:**

| Severity | Category | Message | Location |
|----------|----------|---------|----------|
| **MEDIUM** | correctness | JSON brace-matching fallback in try_parse_json_audit doesn't account for braces inside string literals. A JSON value like {"message": "missing }"} would cause early termination of the brace counter, missing the real closing brace. The extracted substring then fails serde_json::from_str, silently falling back to the lossy text_to_audit_result heuristic, degrading audit quality without any warning. | `crates/code-optimizer/src/runner.rs:499` |
| **LOW** | quality | spawn_cli_tool swallows JoinHandle panics via unwrap_or_default() on lines 120-121. If the stdout/stderr reader tasks panic (e.g. due to a bug in the callback), the error is silently replaced with empty strings and the CLI output is lost. Use unwrap_or_else with a warning log, or propagate the panic. | `crates/code-optimizer/src/runner.rs:120` |
| **LOW** | correctness | dedup_issues uses HashMap::into_values().collect() which produces non-deterministic ordering. The issue list order can vary between identical runs, making reports non-reproducible and diffs between runs harder to compare. Sort the output (e.g. by severity then file then message) before returning. | `crates/code-optimizer/src/evaluator.rs:462` |
| **LOW** | quality | Invalid environment variable values for CODE_MAX_ROUNDS and CODE_CLI_TIMEOUT are silently ignored (the inner parse().ok() discards the error). A user setting CODE_MAX_ROUNDS=abc would get the default with no indication. Consider logging a warning on parse failure. | `crates/code-optimizer/src/config.rs:49` |
| **LOW** | performance | StaticAnalysisEvaluator compiles issue_regex via Regex::new() on every run_command and parse_issues call rather than pre-compiling at construction time. For a multi-round optimization loop this creates unnecessary allocations. Compile once in StaticAnalysisEvaluator::new or lazily cache the compiled Regex. | `crates/code-optimizer/src/evaluator.rs:75` |
| **INFO** | quality | Unused `mut` on `for mut issue in issues` — the issue binding is never mutated (it is moved into the HashMap). The `mut` qualifier is unnecessary and may trigger a compiler warning. | `crates/code-optimizer/src/evaluator.rs:442` |

### Round 3 — round-3-CodeQuality (REGRESSED)

- **Phase**: CodeQuality
- **Issues**: 7.1 weighted (6 total) — 2 medium, 3 low, 1 info
- **Quality**: 83/100
- **Improvement**: -16.4%
- **Files modified**: crates/code-optimizer/src/domain.rs, crates/code-optimizer/src/evaluator.rs, crates/code-optimizer/src/runner.rs
- **Diff**: +120 / -167 lines

<details>
<summary>LLM analysis</summary>

Compiles cleanly — the pre-existing `unused_mut` warning is now gone too. The only change was removing the unnecessary `mut` from the `for` binding in `dedup_issues` at `evaluator.rs:442`.

</details>

**Issues found:**

| Severity | Category | Message | Location |
|----------|----------|---------|----------|
| **MEDIUM** | correctness | spawn_cli_tool does not set kill_on_drop(true) on the tokio Command. When tokio::time::timeout fires, the work future is dropped along with the Child handle, but without kill_on_drop the child process (claude/codex) continues running as an orphan. The two tokio::spawn reader tasks for stdout/stderr also leak since they block on the still-running process. Add .kill_on_drop(true) to the command configuration before spawning. | `crates/code-optimizer/src/runner.rs:49` |
| **MEDIUM** | correctness | git status --porcelain exit status is not checked in GitManager::initialize. If the command fails (e.g., corrupt index, permissions error), stdout will be empty and the code will treat the working tree as clean, proceeding to modify a repo in an unknown state. Add an output.status.success() check like the adjacent git rev-parse call. | `crates/code-optimizer/src/git.rs:40` |
| **LOW** | correctness | git add -A calls in capture_diff() and capture_and_revert() do not check exit status. If staging fails (disk full, permission denied), an empty diff is silently returned, causing the optimizer to conclude 'no changes were made' and discard potentially valid work. | `crates/code-optimizer/src/git.rs:221` |
| **LOW** | correctness | dedup_issues() returns map.into_values().collect() from a HashMap, which produces non-deterministic ordering. The same set of issues will appear in different order between runs, making reports harder to diff and audit scores less stable. Sort the result before returning. | `crates/code-optimizer/src/evaluator.rs:462` |
| **LOW** | correctness | try_parse_json_audit brace-matching fallback (the third parsing attempt) does not account for braces inside JSON string values. A JSON object like {"msg": "use { instead"} would match the inner } as the closing brace. Since this is the last-resort fallback after direct parse and code-fence extraction, impact is limited to edge cases in LLM output. | `crates/code-optimizer/src/runner.rs:499` |
| **INFO** | performance | generate_candidates() holds the git Mutex for the entire function including the long-running remediation CLI call (up to cli_timeout_sec, default 120s). The lock could be released before run_remediation and re-acquired after. Not a bug in the current single-threaded design, but prevents future concurrency. | `crates/code-optimizer/src/domain.rs:172` |

## Remaining Issues (Best Result)

**6** issues remain (weighted: **6.1**, quality: **87/100**).

| Severity | Category | Message | Location |
|----------|----------|---------|----------|
| **MEDIUM** | correctness | JSON brace-matching fallback in try_parse_json_audit doesn't account for braces inside string literals. A JSON value like {"message": "missing }"} would cause early termination of the brace counter, missing the real closing brace. The extracted substring then fails serde_json::from_str, silently falling back to the lossy text_to_audit_result heuristic, degrading audit quality without any warning. | `crates/code-optimizer/src/runner.rs:499` |
| **LOW** | quality | spawn_cli_tool swallows JoinHandle panics via unwrap_or_default() on lines 120-121. If the stdout/stderr reader tasks panic (e.g. due to a bug in the callback), the error is silently replaced with empty strings and the CLI output is lost. Use unwrap_or_else with a warning log, or propagate the panic. | `crates/code-optimizer/src/runner.rs:120` |
| **LOW** | correctness | dedup_issues uses HashMap::into_values().collect() which produces non-deterministic ordering. The issue list order can vary between identical runs, making reports non-reproducible and diffs between runs harder to compare. Sort the output (e.g. by severity then file then message) before returning. | `crates/code-optimizer/src/evaluator.rs:462` |
| **LOW** | quality | Invalid environment variable values for CODE_MAX_ROUNDS and CODE_CLI_TIMEOUT are silently ignored (the inner parse().ok() discards the error). A user setting CODE_MAX_ROUNDS=abc would get the default with no indication. Consider logging a warning on parse failure. | `crates/code-optimizer/src/config.rs:49` |
| **LOW** | performance | StaticAnalysisEvaluator compiles issue_regex via Regex::new() on every run_command and parse_issues call rather than pre-compiling at construction time. For a multi-round optimization loop this creates unnecessary allocations. Compile once in StaticAnalysisEvaluator::new or lazily cache the compiled Regex. | `crates/code-optimizer/src/evaluator.rs:75` |
| **INFO** | quality | Unused `mut` on `for mut issue in issues` — the issue binding is never mutated (it is moved into the HashMap). The `mut` qualifier is unnecessary and may trigger a compiler warning. | `crates/code-optimizer/src/evaluator.rs:442` |
## Best Diff

**3** files changed, **+119** / **-166** lines.

```diff
diff --git a/crates/code-optimizer/src/domain.rs b/crates/code-optimizer/src/domain.rs
index 39a114f..6f79b1c 100644
--- a/crates/code-optimizer/src/domain.rs
+++ b/crates/code-optimizer/src/domain.rs
@@ -603,7 +603,13 @@ fn truncate_string(s: &str, max_len: usize) -> String {
     if s.len() <= max_len {
         s.to_string()
     } else {
-        format!("{}...", &s[..max_len])
+        let end = s
+            .char_indices()
+            .map(|(i, c)| i + c.len_utf8())
+            .take_while(|&i| i <= max_len)
+            .last()
+            .unwrap_or(0);
+        format!("{}...", &s[..end])
     }
 }
 
diff --git a/crates/code-optimizer/src/evaluator.rs b/crates/code-optimizer/src/evaluator.rs
index 9a63cf8..c070d02 100644
--- a/crates/code-optimizer/src/evaluator.rs
+++ b/crates/code-optimizer/src/evaluator.rs
@@ -1,7 +1,7 @@
 use anyhow::{Result, Context};
 use async_trait::async_trait;
 use regex::Regex;
-use std::collections::HashMap;
+use std::collections::{HashMap, HashSet};
 use std::path::{Path, PathBuf};
 use std::time::Duration;
 use tokio::process::Command;
@@ -417,10 +417,10 @@ fn filter_issues_to_targets(
         return issues;
     }
 
-    let mut target_set = HashMap::new();
+    let mut target_set = HashSet::new();
     for f in target_files {
         let norm = normalize_issue_path(workdir, f);
-        target_set.insert(norm, true);
+        target_set.insert(norm);
     }
 
     issues
@@ -428,7 +428,7 @@ fn filter_issues_to_targets(
         .filter(|issue| {
             if let Some(ref file) = issue.file {
                 let norm = normalize_issue_path(workdir, file);
-                target_set.contains_key(&norm)
+                target_set.contains(&norm)
             } else {
                 true
             }
diff --git a/crates/code-optimizer/src/runner.rs b/crates/code-optimizer/src/runner.rs
index 2530698..72c25b2 100644
--- a/crates/code-optimizer/src/runner.rs
+++ b/crates/code-optimizer/src/runner.rs
@@ -38,6 +38,103 @@ pub trait CliRunner: Send + Sync {
     fn name(&self) -> &str;
 }
 
+async fn spawn_cli_tool(
+    mut cmd: Command,
+    tool_name: &str,
+    workdir: &Path,
+    prompt: &str,
+    timeout: Duration,
+    on_output: Option<&LineCallback>,
+) -> Result<std::process::Output> {
+    cmd.current_dir(workdir)
+        .stdin(std::process::Stdio::piped())
+        .stdout(std::process::Stdio::piped())
+        .stderr(std::process::Stdio::piped());
+
+    debug!(
+        "Executing: {} (workdir={}, timeout={}s, prompt={} bytes)",
+        tool_name,
+        workdir.display(),
+        timeout.as_secs(),
+        prompt.len(),
+    );
+
+    let mut child = cmd
+        .spawn()
+        .with_context(|| format!("Failed to spawn {} CLI", tool_name))?;
+
+    if let Some(mut stdin) = child.stdin.take() {
+        stdin
+            .write_all(prompt.as_bytes())
+            .await
+            .with_context(|| format!("Failed to write prompt to {} stdin", tool_name))?;
+    }
+
+    let stdout_pipe = child
+        .stdout
+        .take()
+        .with_context(|| format!("Failed to capture {} stdout", tool_name))?;
+    let stderr_pipe = child
+        .stderr
+        .take()
+        .with_context(|| format!("Failed to capture {} stderr", tool_name))?;
+
+    let stderr_handle = tokio::spawn(async move {
+        let mut buf = String::new();
+        let mut reader = BufReader::new(stderr_pipe);
+        loop {
+            let mut line = String::new();
+            match reader.read_line(&mut line).await {
+                Ok(0) => break,
+                Ok(_) => buf.push_str(&line),
+                Err(_) => break,
+            }
+        }
+        buf
+    });
+
+    let cb = on_output.cloned();
+    let tool_label = tool_name.to_string();
+    let stdout_handle = tokio::spawn(async move {
+        let mut buf = String::new();
+        let mut reader = BufReader::new(stdout_pipe);
+        loop {
+            let mut line = String::new();
+            match reader.read_line(&mut line).await {
+                Ok(0) => break,
+                Ok(_) => {
+                    debug!("[{}] {}", tool_label, line.trim_end());
+                    if let Some(ref cb) = cb {
+                        cb(line.trim_end());
+                    }
+                    buf.push_str(&line);
+                }
+                Err(_) => break,
+            }
+        }
+        buf
+    });
+
+    let tool_name_owned = tool_name.to_string();
+    let work = async {
+        let stdout = stdout_handle.await.unwrap_or_default();
+        let stderr = stderr_handle.await.unwrap_or_default();
+        let status = child
+            .wait()
+            .await
+            .with_context(|| format!("Failed to wait for {}", tool_name_owned))?;
+        Ok::<_, anyhow::Error>(std::process::Output {
+            status,
+            stdout: stdout.into_bytes(),
+            stderr: stderr.into_bytes(),
+        })
+    };
+
+    tokio::time::timeout(timeout, work)
+        .await
+        .with_context(|| format!("{} CLI timed out", tool_name))?
+}
+
 // --- Claude Code runner ---
 //
 // Uses `claude -p` (print/non-interactive mode).
@@ -49,8 +146,6 @@ pub trait CliRunner: Send + Sync {
 pub struct ClaudeRunner;
 
 impl ClaudeRunner {
-    /// Spawn `claude -p`, write prompt to stdin, and stream stdout line-by-line.
-    /// Each line is logged at DEBUG level as it arrives.
     async fn spawn_claude(
         workdir: &Path,
         prompt: &str,
@@ -59,83 +154,8 @@ impl ClaudeRunner {
         on_output: Option<&LineCallback>,
     ) -> Result<std::process::Output> {
         let mut cmd = Command::new("claude");
-        cmd.arg("-p")
-            .args(extra_args)
-            .current_dir(workdir)
-            .stdin(std::process::Stdio::piped())
-            .stdout(std::process::Stdio::piped())
-            .stderr(std::process::Stdio::piped());
-
-        debug!(
-            "Executing: claude -p {} (workdir={}, timeout={}s, prompt={} bytes)",
-            extra_args.join(" "),
-            workdir.display(),
-            timeout.as_secs(),
-            prompt.len(),
-        );
-
-        let mut child = cmd.spawn().context("Failed to spawn claude CLI")?;
-
-        // Write prompt to stdin
-        if let Some(mut stdin) = child.stdin.take() {
-            stdin
-                .write_all(prompt.as_bytes())
-                .await
-                .context("Failed to write prompt to claude stdin")?;
-        }
-
-        let stdout_pipe = child.stdout.take().context("Failed to capture claude stdout")?;
-        let stderr_pipe = child.stderr.take().context("Failed to capture claude stderr")?;
-
-        let stderr_handle = tokio::spawn(async move {
-            let mut buf = String::new();
-            let mut reader = BufReader::new(stderr_pipe);
-            loop {
-                let mut line = String::new();
-                match reader.read_line(&mut line).await {
-                    Ok(0) => break,
-                    Ok(_) => buf.push_str(&line),
-                    Err(_) => break,
-                }
-            }
-            buf
-        });
-
-        let cb = on_output.cloned();
-        let stdout_handle = tokio::spawn(async move {
-            let mut buf = String::new();
-            let mut reader = BufReader::new(stdout_pipe);
-            loop {
-                let mut line = String::new();
-                match reader.read_line(&mut line).await {
-                    Ok(0) => break,
-                    Ok(_) => {
-                        debug!("[claude] {}", line.trim_end());
-                        if let Some(ref cb) = cb {
-                            cb(line.trim_end());
-                        }
-                        buf.push_str(&line);
-                    }
-                    Err(_) => break,
-                }
-            }
-            buf
-        });
-
-        let work = async {
-            let stdout = stdout_handle.await.unwrap_or_default();
-            let stderr = stderr_handle.await.unwrap_or_default();
-            let status = child.wait().await.context("Failed to wait for claude")?;
-            Ok::<_, anyhow::Error>(std::process::Output {
-                status,
-                stdout: stdout.into_bytes(),
-                stderr: stderr.into_bytes(),
-            })
-        };
-
-        tokio::time::timeout(timeout, work)
-            .await
-            .context("Claude CLI timed out")?
+        cmd.arg("-p").args(extra_args);
+        spawn_cli_tool(cmd, "claude", workdir, prompt, timeout, on_output).await
     }
 }
 
@@ -262,8 +282,6 @@ impl CliRunner for ClaudeRunner {
 pub struct CodexRunner;
 
 impl CodexRunner {
-    /// Spawn `codex exec`, write prompt to stdin, and stream stdout line-by-line.
-    /// Each line is logged at DEBUG level as it arrives.
     async fn spawn_codex(
         workdir: &Path,
         prompt: &str,
@@ -272,85 +290,8 @@ impl CodexRunner {
         on_output: Option<&LineCallback>,
     ) -> Result<std::process::Output> {
         let mut cmd = Command::new("codex");
-        cmd.arg("exec")
-            .args(extra_args)
-            .arg("-") // read prompt from stdin
-            .current_dir(workdir)
-            .stdin(std::process::Stdio::piped())
-            .stdout(std::process::Stdio::piped())
-            .stderr(std::process::Stdio::piped());
-
-        debug!(
-            "Executing: codex exec {} - (workdir={}, timeout={}s, prompt={} bytes)",
-            extra_args.join(" "),
-            workdir.display(),
-            timeout.as_secs(),
-            prompt.len(),
-        );
-
-        let mut child = cmd.spawn().context("Failed to spawn codex CLI")?;
-
-        if let Some(mut stdin) = child.stdin.take() {
-            stdin
-                .write_all(prompt.as_bytes())
-                .await
-                .context("Failed to write prompt to codex stdin")?;
-        }
-
-        let stdout_pipe = child.stdout.take().context("Failed to capture codex stdout")?;
-        let stderr_pipe = child.stderr.take().context("Failed to capture codex stderr")?;
-
-        // Collect stderr in background
-        let stderr_handle = tokio::spawn(async move {
-            let mut buf = String::new();
-            let mut reader = BufReader::new(stderr_pipe);
-            loop {
-                let mut line = String::new();
-                match reader.read_line(&mut line).await {
-                    Ok(0) => break,
-                    Ok(_) => buf.push_str(&line),
-                    Err(_) => break,
-                }
-            }
-            buf
-        });
-
-        // Stream stdout line-by-line, logging each at debug level
-        let cb = on_output.cloned();
-        let stdout_handle = tokio::spawn(async move {
-            let mut buf = String::new();
-            let mut reader = BufReader::new(stdout_pipe);
-            loop {
-                let mut line = String::new();
-                match reader.read_line(&mut line).await {
-                    Ok(0) => break,
-                    Ok(_) => {
-                        debug!("[codex] {}", line.trim_end());
-                        if let Some(ref cb) = cb {
-                            cb(line.trim_end());
-                        }
-                        buf.push_str(&line);
-                    }
-                    Err(_) => break,
-                }
-            }
-            buf
-        });
-
-        let work = async {
-            let stdout = stdout_handle.await.unwrap_or_default();
-            let stderr = stderr_handle.await.unwrap_or_default();
-            let status = child.wait().await.context("Failed to wait for codex")?;
-            Ok::<_, anyhow::Error>(std::process::Output {
-                status,
-                stdout: stdout.into_bytes(),
-                stderr: stderr.into_bytes(),
-            })
-        };
-
-        tokio::time::timeout(timeout, work)
-            .await
-            .context("Codex CLI timed out")?
+        cmd.arg("exec").args(extra_args).arg("-");
+        spawn_cli_tool(cmd, "codex", workdir, prompt, timeout, on_output).await
     }
 }
 
@@ -625,6 +566,12 @@ fn truncate(s: &str, max_len: usize) -> String {
     if s.len() <= max_len {
         s.to_string()
     } else {
-        format!("{}...", &s[..max_len])
+        let end = s
+            .char_indices()
+            .map(|(i, c)| i + c.len_utf8())
+            .take_while(|&i| i <= max_len)
+            .last()
+            .unwrap_or(0);
+        format!("{}...", &s[..end])
     }
 }
```
