# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

A Rust-based optimization toolkit built on a **generic optimization framework**. The project contains a reusable framework crate and two domain implementations: **SQL query optimization** and **code optimization**. The framework can be extended with additional domains (prompt optimization, etc.).

## Build & Run Commands

```bash
# Build the project
cargo build

# Run the SQL optimizer
cargo run --bin sql-optimizer

# Run the code optimizer
cargo run --bin code-optimizer

# Run with specific log level
RUST_LOG=debug cargo run --bin code-optimizer

# Run the code optimizer on itself (self-optimize)
# Uses code-config.yaml which targets crates/code-optimizer/src/**/*.rs
RUST_LOG=debug cargo run --bin code-optimizer

# Run the code optimizer on an external repo
cargo run --bin code-optimizer -- -w /path/to/repo -t "src/**/*.rs"

# Run tests
cargo test

# Check framework has no SQL deps
cargo tree -p optimization-framework

# Check code-optimizer has no SQL deps
cargo tree -p code-optimizer
```

## Required Environment Variables

### SQL Optimizer
- `AZURE_OPENAI_ENDPOINT` - Azure OpenAI API endpoint
- `AZURE_OPENAI_API_KEY` - Azure OpenAI API key
- `AZURE_DEPLOYMENT_ID` - Azure OpenAI deployment ID
- `DATABASE_URL` - PostgreSQL connection string (can also be set in config.yaml)
- `TARGET_QUERY` - Optional: override the query from config.yaml

### Code Optimizer
- No API keys required — uses locally installed CLI tools (`claude` or `codex`)
- All configuration via `code-config.yaml` + CLI args (run `code-optimizer --help` for full list)

#### CLI Arguments

```
code-optimizer [OPTIONS]

Options:
  -c, --config <PATH>                Config file path [default: code-config.yaml]
  -t, --target <GLOB,...>            Target file globs (comma-separated)
  -w, --workdir <PATH>              Working directory (git repo)
  -b, --branch <NAME>               Git branch for work
      --phases <PHASE,...>           Phases to run (comma-separated)
      --max-rounds <N>              Maximum optimization rounds
      --cli-timeout <SECS>          CLI subprocess timeout
      --audit-provider <NAME>       Audit provider (claude|codex)
      --remediation-provider <NAME> Remediation provider (claude|codex)
      --application-goal <TEXT>     What the app should do (for correctness_audit)
```

CLI args override values from the config file.

## Configuration

### SQL Optimizer (`config.yaml`)

- `database_url` - PostgreSQL connection string
- `query` - The SQL query to optimize
- `warmup_runs` - Warmup iterations before measuring (default: 2)
- `measure_runs` - Measurement iterations (default: 7)
- `max_rounds` - Maximum optimization rounds (default: 7)
- `bench_timeout_sec` - Query timeout in seconds (default: 30)
- `use_hypopg` - Enable HypoPG hypothetical index testing (default: false)

### Code Optimizer (`code-config.yaml`)

- `target` - Glob patterns for files to analyze (e.g., `["src/**/*.rs"]`)
- `exclude` - Glob patterns for files to exclude
- `audit_provider` - CLI for audit: `claude` or `codex` (default: `claude`)
- `remediation_provider` - CLI for remediation: `claude` or `codex` (default: `claude`)
- `evaluator` - Evaluation mode: `llm`, `static_analysis`, or `combined` (default: `llm`)
- `static_analysis_commands` - Static analysis tools to run (for `static_analysis`/`combined` mode)
- `max_rounds` - Maximum optimization rounds (default: 7)
- `cli_timeout_sec` - Timeout for CLI calls in seconds (default: 120)
- `workdir` - Path to the git repo (default: `.`)
- `branch` - Git branch for work (default: `code-optimizer/work`)
- `application_goal` - Description of what the app should do (used by `correctness_audit` phase)

## Architecture

Cargo workspace with a generic framework crate, two domain crates, and two CLI binaries.

```
sql-optimizer/                      (workspace root)
├── Cargo.toml                      (workspace + [[bin]])
├── config.yaml                     (SQL optimizer settings)
├── code-config.yaml                (Code optimizer settings)
├── crates/
│   ├── optimization-framework/     (generic framework, 0 SQL deps)
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs              # Re-exports
│   │       ├── domain.rs           # Domain trait with associated types + RoundContext
│   │       ├── engine.rs           # OptimizationEngine<D, S> - generic engine
│   │       ├── session/
│   │       │   ├── mod.rs          # Session<D>, OptimizationState<D>, SessionStatus
│   │       │   ├── store.rs        # SessionStore<D> trait
│   │       │   └── memory.rs       # InMemorySessionStore<D>
│   │       ├── progress.rs         # ProgressCallback<D>, EngineResult<D>, NoopProgress
│   │       ├── strategy.rs         # Strategy<P> with phase transitions
│   │       ├── history.rs          # OptimizationHistory (String-keyed)
│   │       └── types.rs            # EvalResult<M>, FailureReason
│   │
│   ├── sql-optimizer/              (SQL domain)
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs              # Re-exports + framework re-exports
│   │       ├── domain.rs           # SqlDomain implementing Domain trait
│   │       ├── config.rs           # SqlConfig (database_url, query, etc.)
│   │       ├── progress.rs         # ConsoleProgress for CLI
│   │       ├── types.rs            # SQL types: EnrichedSchema, SqlMetrics, LlmCandidate,
│   │       │                       #   SqlPhase, SqlState, SqlContext, PlanNode, etc.
│   │       ├── benchmark.rs        # SQL benchmarking (transactions, checksums, timing)
│   │       ├── llm.rs              # Azure OpenAI prompt engineering
│   │       ├── db.rs               # PostgreSQL operations (schema, EXPLAIN, checksums)
│   │       ├── explain_parser.rs   # EXPLAIN plan parsing + problem diagnosis
│   │       ├── report.rs           # Markdown report generation
│   │       └── utils.rs            # JSON extraction, SQL cleaning, table parsing
│   │
│   └── code-optimizer/             (Code domain, 0 SQL deps)
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs              # Re-exports + framework re-exports
│           ├── domain.rs           # CodeDomain implementing Domain trait
│           ├── config.rs           # CodeConfig (target globs, providers, etc.)
│           ├── types.rs            # Code types: CodeMetrics, CodeCandidate, Issue, etc.
│           ├── git.rs              # GitManager: branch, diff, apply, revert
│           ├── runner.rs           # CliRunner trait + ClaudeRunner / CodexRunner
│           ├── evaluator.rs        # Evaluator trait + StaticAnalysis / LlmAudit / Combined
│           ├── prompts.rs          # Audit & remediation prompt templates
│           ├── progress.rs         # ConsoleProgress for CLI
│           └── report.rs           # Markdown report generation
│
└── src/
    ├── main.rs                     (SQL optimizer CLI binary)
    └── code_optimizer_main.rs      (Code optimizer CLI binary)
```

## Domain Trait (Framework Core)

The `Domain` trait defines the interface for any optimization domain:

```rust
#[async_trait]
pub trait Domain: Send + Sync + 'static {
    type Config: Clone + Serialize + DeserializeOwned + Send + Sync + Debug;
    type State: Clone + Serialize + DeserializeOwned + Send + Sync + Debug + Default;
    type Candidate: Clone + Serialize + DeserializeOwned + Send + Sync + Debug;
    type Metrics: Clone + Serialize + DeserializeOwned + Send + Sync + Debug;
    type Phase: Clone + Serialize + DeserializeOwned + Send + Sync + Debug + PartialEq;

    async fn initialize(&self, config: &Self::Config)
        -> Result<(Self::State, EvalResult<Self::Metrics>)>;
    async fn generate_candidates(&self, ctx: &RoundContext<'_, Self>)
        -> Result<Vec<Self::Candidate>>;
    async fn evaluate(&self, config: &Self::Config, state: &Self::State,
                      candidate: &Self::Candidate, baseline_metric: f64,
                      attempt_id: usize) -> Result<EvalResult<Self::Metrics>>;
    fn generate_report(&self, ...) -> Result<String>;
    fn primary_metric(metrics: &Self::Metrics) -> f64;
    fn initial_phase(&self) -> Self::Phase;
    fn next_phase(&self, current: &Self::Phase) -> Option<Self::Phase>;
    fn max_rounds(&self, config: &Self::Config) -> usize;
    fn min_improvement_threshold(&self, config: &Self::Config) -> f64;
    fn candidate_info(candidate: &Self::Candidate) -> (String, Option<String>);
}
```

## Library Usage

### SQL Optimizer

```rust
use sql_optimizer::{
    SqlConfig, SqlDomain, OptimizationEngine, InMemorySessionStore, ProgressCallback,
};

let domain = SqlDomain::new(pool, llm_client);
let store = InMemorySessionStore::new();
let engine = OptimizationEngine::new(domain, store);
let session_id = engine.start(config, None).await?;
let result = engine.run_to_completion(&session_id, None, None).await?;
let report = engine.generate_report(&session_id).await?;
```

### Code Optimizer

```rust
use code_optimizer::{
    CodeConfig, CodeDomain, OptimizationEngine, InMemorySessionStore, ProgressCallback,
};

let config: CodeConfig = code_optimizer::load_config("code-config.yaml")?;
let domain = CodeDomain::new(&config).await?;
let store = InMemorySessionStore::new();
let engine = OptimizationEngine::new(domain, store);
let session_id = engine.start(config, None).await?;
let result = engine.run_to_completion(&session_id, None, None).await?;
let report = engine.generate_report(&session_id).await?;
```

## Optimization Strategies

### SQL Optimizer (defined in `SqlPhase`)

1. **IndexFocused** - Start with index optimizations (composite, covering, partial)
2. **QueryRewrite** - Move to query restructuring (subquery->JOIN, EXISTS vs IN)
3. **Combined** - Combine successful strategies together
4. **Aggressive** - Try more exotic optimizations

### Code Optimizer (defined in `CodePhase`)

1. **SecurityAudit** - Injection flaws, auth issues, data exposure, hardcoded secrets
2. **CodeQuality** - Dead code, duplication, missing error handling, complexity
3. **Performance** - Allocations, N+1 patterns, blocking in async, resource leaks
4. **BugDetection** - Off-by-one errors, race conditions, null dereferences, state corruption
5. **CorrectnessAudit** - Algorithmic correctness, formula accuracy, spec compliance
6. **Combined** - Most impactful remaining issues across all categories

Both strategies automatically transition after 2 rounds without improvement.

## Key Dependencies

### Framework (`optimization-framework`)
- `tokio`, `tokio-util` - Async runtime + CancellationToken
- `serde`, `serde_json` - Serialization
- `async-trait` - Async trait support
- `anyhow` - Error handling
- `chrono` - Timestamps
- `uuid` - Session IDs
- `tracing` - Structured logging

### SQL Domain (`sql-optimizer`)
- All framework deps plus:
- `sqlx` - Async PostgreSQL driver
- `sqlparser` - SQL AST parsing
- `sqlformat` - SQL pretty-printing
- `async-openai` - Azure OpenAI client
- `regex`, `once_cell` - EXPLAIN plan parsing

### Code Domain (`code-optimizer`)
- All framework deps plus:
- `glob` - File pattern matching
- `which` - CLI tool detection
- `sha2`, `hex` - File hashing
- `tempfile` - Temp files for diff application
- `regex` - Static analysis output parsing

## Development Guidelines

When proposing updates or upgrades to the codebase, always run `cargo run` with the current setup to verify that changes work properly before considering them complete. This ensures:
- The optimizer still achieves meaningful improvements (e.g., ~90% on the test query)
- No regressions in optimization quality
- LLM prompts produce correct index/query suggestions

## Implementing a New Domain

See `crates/optimization-framework/TUTORIAL.md` for a step-by-step guide on implementing a new optimization domain. It covers all 5 associated types, each `Domain` trait method, common pitfalls, and references the SQL implementation as a concrete example.

## Notes

- SQL optimizer: all attempts run inside rolled-back transactions to avoid side effects
- Code optimizer: all diffs are reverted after each evaluation; the working tree always returns to baseline
- The `edition = "2024"` in Cargo.toml requires Rust nightly or recent stable
- The framework crate has **zero** SQL/LLM dependencies - verify with `cargo tree -p optimization-framework`
- The code-optimizer crate has **zero** SQL dependencies - verify with `cargo tree -p code-optimizer`
