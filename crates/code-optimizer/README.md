# code-optimizer

A code optimization domain built on top of [`optimization-framework`](../optimization-framework/). Uses CLI-based LLMs (**Claude Code** or **Codex**) to iteratively audit and remediate code in a git repository, evaluating improvements via static analysis and/or LLM-based audit.

## How It Works

```
┌─────────────┐     ┌──────────────┐     ┌────────────┐     ┌──────────┐
│  Initialize  │────▶│   Audit/     │────▶│ Remediate  │────▶│ Evaluate │──┐
│  (baseline)  │     │  Evaluate    │     │ (LLM edits │     │ (score   │  │
│              │     │  baseline    │     │  files)     │     │  change) │  │
└─────────────┘     └──────────────┘     └────────────┘     └──────────┘  │
                          ▲                                                │
                          └──────── next round (if improved) ◀─────────────┘
```

1. **Initialize** — Record baseline commit, resolve target files, run initial evaluation
2. **Generate** — Run the LLM (Claude Code/Codex) to fix issues, capture the diff
3. **Evaluate** — Apply the diff, re-run evaluation (static analysis and/or LLM audit), revert
4. **Loop** — Repeat through phases (Security → Quality → Performance → Combined)

All changes are captured as diffs and reverted after each step. The working tree always returns to baseline between operations.

## Quick Start

### Prerequisites

- Rust (edition 2024)
- A git repository to optimize (with a clean working tree)
- **Claude Code** (`claude` CLI) or **Codex** (`codex` CLI) installed and on PATH

### Configuration

Create a `code-config.yaml` at the workspace root (or wherever you run the binary):

```yaml
# Files to analyze (glob patterns)
target:
  - "src/**/*.rs"
  - "lib/**/*.rs"

# Files to exclude
exclude:
  - "src/generated/**"
  - "**/*_test.rs"

# LLM providers: "claude" or "codex"
audit_provider: claude
remediation_provider: claude

# Evaluation mode: "llm", "static_analysis", or "combined"
evaluator: llm

# Static analysis commands (used when evaluator is "static_analysis" or "combined")
# Any CLI tool that outputs diagnostics can be used — see examples below.
static_analysis_commands:
  - name: clippy
    command: cargo
    args: ["clippy", "--message-format=short", "--quiet"]
    read_stderr: true
    issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: (?P<severity>warning|error)[^:]*: (?P<message>.+)'
    severity_map:
      error: high
      warning: medium

# Optimization settings
max_rounds: 7
min_improvement_threshold: 2.0
cli_timeout_sec: 120

# Git settings
workdir: "."
branch: "code-optimizer/work"

# Optional: custom prompts (appended to built-in prompts)
audit_prompt: ""
remediation_prompt: ""
```

### Configuration Reference

| Key | Description | Default |
|-----|-------------|---------|
| `target` | Glob patterns for files to analyze | — (required) |
| `exclude` | Glob patterns for files to exclude | `[]` |
| `audit_provider` | CLI for audit: `claude` or `codex` | `claude` |
| `remediation_provider` | CLI for remediation: `claude` or `codex` | `claude` |
| `evaluator` | Evaluation mode: `llm`, `static_analysis`, or `combined` | `llm` |
| `static_analysis_commands` | Static analysis tools to run | `[]` |
| `max_rounds` | Maximum optimization rounds | `7` |
| `min_improvement_threshold` | Minimum improvement % to accept | `2.0` |
| `cli_timeout_sec` | Timeout for CLI calls (seconds) | `120` |
| `workdir` | Path to the git repo to optimize | `.` |
| `branch` | Git branch for optimization work | `code-optimizer/work` |
| `audit_prompt` | Custom audit instructions (appended) | `""` |
| `remediation_prompt` | Custom remediation instructions (appended) | `""` |
| `quality_target` | Stop early if quality score >= this (0-100) | `90.0` |
| `stagnation_window` | Recent scores to check for convergence | `3` |
| `stagnation_tolerance` | Max spread in scores to consider "stable" | `5.0` |

### Environment Variable Overrides

| Variable | Overrides |
|----------|-----------|
| `CODE_OPTIMIZER_CONFIG` | Path to config file (default: `code-config.yaml`) |
| `CODE_TARGET` | Comma-separated target globs |
| `AUDIT_PROVIDER` | `audit_provider` |
| `REMEDIATION_PROVIDER` | `remediation_provider` |
| `CODE_WORKDIR` | `workdir` |
| `CODE_BRANCH` | `branch` |
| `CODE_MAX_ROUNDS` | `max_rounds` |
| `CODE_CLI_TIMEOUT` | `cli_timeout_sec` |

### Run (CLI)

From the workspace root:

```bash
# Build
cargo build

# Run against the current directory
cargo run --bin code-optimizer

# Run against a specific repo
CODE_WORKDIR=/path/to/repo cargo run --bin code-optimizer

# Run with debug logging
RUST_LOG=debug cargo run --bin code-optimizer

# Quick run with env overrides (no config file needed)
CODE_TARGET="src/**/*.rs" CODE_WORKDIR=/path/to/repo cargo run --bin code-optimizer
```

The optimizer will:
1. Create a work branch (`code-optimizer/work`) from HEAD
2. Run a baseline evaluation of your code
3. Iterate through optimization phases, generating fixes and evaluating them
4. Write a markdown report to `code_optimization_report.md`

## Optimization Phases

| Phase | Focus |
|-------|-------|
| **SecurityAudit** | Injection flaws, auth issues, data exposure, OWASP Top 10, hardcoded secrets |
| **CodeQuality** | Dead code, duplication, missing error handling, complex functions, unused imports |
| **Performance** | Unnecessary allocations, N+1 patterns, blocking in async, resource leaks |
| **Combined** | Address the most impactful remaining issues across all categories |

The strategy automatically transitions after 2 consecutive rounds without improvement.

## Evaluation Modes

### `llm` (default)

Uses the audit CLI (Claude Code or Codex) to analyze code and return structured issue reports. Best for comprehensive analysis but uses LLM calls for each evaluation.

### `static_analysis`

Runs configured static analysis commands and parses their output for issues. Fast and deterministic, but limited to what the tools can detect. **Language-agnostic** — any CLI tool that outputs diagnostics works.

Use the `issue_regex` field with named capture groups to extract structured data:
- `(?P<file>...)` — file path
- `(?P<line>...)` — line number
- `(?P<severity>...)` — severity (mapped via `severity_map`)
- `(?P<message>...)` — issue description

If no named groups are present, the full regex match is used as the message.

Set `read_stderr: true` for tools that write diagnostics to stderr (e.g., `cargo clippy`).

#### Example configs by language

```yaml
# Rust
- name: clippy
  command: cargo
  args: ["clippy", "--message-format=short", "--quiet"]
  read_stderr: true
  issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: (?P<severity>warning|error)[^:]*: (?P<message>.+)'
  severity_map:
    error: high
    warning: medium

# Python
- name: ruff
  command: ruff
  args: ["check", "--output-format=text", "."]
  issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: \w+ (?P<message>.+)'

# TypeScript / JavaScript
- name: eslint
  command: npx
  args: ["eslint", "--format=unix", "src/"]
  issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: (?P<message>.+) \[(?P<severity>Error|Warning)\]'
  severity_map:
    Error: high
    Warning: medium

# Go
- name: golangci-lint
  command: golangci-lint
  args: ["run", "--out-format=line-number"]
  issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: (?P<message>.+)'

# Ruby
- name: rubocop
  command: rubocop
  args: ["--format=emacs"]
  issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: (?P<severity>[CWEF]): (?P<message>.+)'
  severity_map:
    F: critical
    E: high
    W: medium
    C: low

# Shell
- name: shellcheck
  command: shellcheck
  args: ["--format=gcc", "-x"]
  issue_regex: '(?P<file>[^:]+):(?P<line>\d+):\d+: (?P<severity>error|warning|note): (?P<message>.+)'
  severity_map:
    error: high
    warning: medium
    note: low
```

### `combined`

Runs both static analysis and LLM audit in parallel, merges the results. Most thorough but slowest.

## Library Usage

```rust
use code_optimizer::{
    CodeConfig, CodeDomain, OptimizationEngine, InMemorySessionStore,
    ConsoleProgress, ProgressCallback,
};
use std::sync::Arc;

let config: CodeConfig = serde_yaml::from_str(&config_yaml)?;

// Create domain (initializes git, verifies CLI tools)
let domain = CodeDomain::new(&config).await?;
let store = InMemorySessionStore::new();
let engine = OptimizationEngine::new(domain, store);

// Start a session (resolves files, runs baseline evaluation)
let progress: Arc<dyn ProgressCallback<CodeDomain>> = Arc::new(ConsoleProgress);
let session_id = engine.start(config, Some(progress.clone())).await?;

// Run all optimization rounds
let result = engine.run_to_completion(&session_id, Some(progress), None).await?;

// Generate markdown report
let report = engine.generate_report(&session_id).await?;
```

## Domain Implementation

`CodeDomain` maps the generic `Domain` trait to code-specific types:

| Domain Type | Code Type | Description |
|-------------|-----------|-------------|
| `Config` | `CodeConfig` | Target globs, providers, evaluator mode, rounds, timeout |
| `State` | `CodeState` | Resolved file list, baseline file hashes, baseline commit |
| `Candidate` | `CodeCandidate` | Name, analysis, unified diff, files modified |
| `Metrics` | `CodeMetrics` | Weighted issue count, quality score, issues list, diff |
| `Phase` | `CodePhase` | SecurityAudit, CodeQuality, Performance, Combined |

**Primary metric:** Weighted issue count (lower = better). Issues are weighted by severity: Critical=10, High=5, Medium=2, Low=1, Info=0.1.

## Modules

| Module | Description |
|--------|-------------|
| `domain` | `CodeDomain` — `impl Domain for CodeDomain` |
| `config` | Configuration loading from YAML + env overrides |
| `types` | Code-specific types (config, state, candidate, metrics, phases, issues) |
| `git` | `GitManager` — branch creation, diff capture/apply/revert, file hashing |
| `runner` | `CliRunner` trait + `ClaudeRunner` / `CodexRunner` implementations |
| `evaluator` | `Evaluator` trait + Static / LLM / Combined evaluator implementations |
| `prompts` | Prompt templates for audit and remediation |
| `progress` | `ConsoleProgress` — CLI progress via `tracing::info!` |
| `report` | Markdown report generation |

## Design Decisions

- **Cumulative diffs** — Each candidate's diff is relative to the baseline commit, not the previous round. This simplifies apply/revert logic.
- **1 candidate per round** — The LLM writes files directly; we capture the diff. No parallel candidates since the LLM needs exclusive write access.
- **domain_state is immutable** — The best diff is stored in `CodeMetrics.applied_diff` and read via `ctx.current_best.metrics`, not in `CodeState`.
- **Git safety** — The working tree always reverts to baseline between steps. No permanent changes until the user explicitly applies the best diff.
- **No API keys needed** — Uses locally installed CLI tools (Claude Code, Codex) instead of direct API calls.

## Dependencies

- `optimization-framework` — Generic optimization engine
- `tokio` — Async runtime + process spawning
- `glob` — File pattern matching
- `which` — CLI tool detection
- `sha2`, `hex` — File hashing
- `tempfile` — Temporary files for diff application
- `regex` — Static analysis output parsing
- `serde`, `serde_json`, `serde_yaml` — Serialization
- `anyhow` — Error handling
- `tracing` — Structured logging

**Zero SQL dependencies** — verify with `cargo tree -p code-optimizer`.
