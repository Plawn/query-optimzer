# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

A Rust-based SQL query optimization tool built on a **generic optimization framework**. The project is split into a reusable framework crate and a SQL-specific domain crate, allowing the optimization engine to be reused for other domains (code optimization, prompt optimization, etc.).

## Build & Run Commands

```bash
# Build the project
cargo build

# Run the optimizer
cargo run

# Run with specific log level
RUST_LOG=debug cargo run

# Run tests
cargo test

# Check framework has no SQL deps
cargo tree -p optimization-framework
```

## Required Environment Variables

- `AZURE_OPENAI_ENDPOINT` - Azure OpenAI API endpoint
- `AZURE_OPENAI_API_KEY` - Azure OpenAI API key
- `AZURE_DEPLOYMENT_ID` - Azure OpenAI deployment ID
- `DATABASE_URL` - PostgreSQL connection string (can also be set in config.yaml)
- `TARGET_QUERY` - Optional: override the query from config.yaml

## Configuration

Edit `config.yaml` to configure:
- `database_url` - PostgreSQL connection string
- `query` - The SQL query to optimize
- `warmup_runs` - Warmup iterations before measuring (default: 2)
- `measure_runs` - Measurement iterations (default: 7)
- `max_rounds` - Maximum optimization rounds (default: 7)
- `bench_timeout_sec` - Query timeout in seconds (default: 30)
- `use_hypopg` - Enable HypoPG hypothetical index testing (default: false)

## Architecture

Cargo workspace with 3 targets: a generic framework crate, a SQL domain crate, and a CLI binary.

```
sql-optimizer/                      (workspace root)
├── Cargo.toml                      (workspace + [[bin]])
├── config.yaml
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
│   └── sql-optimizer/              (SQL domain)
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs              # Re-exports + framework re-exports
│           ├── domain.rs           # SqlDomain implementing Domain trait
│           ├── config.rs           # SqlConfig (database_url, query, etc.)
│           ├── progress.rs         # ConsoleProgress for CLI
│           ├── types.rs            # SQL types: EnrichedSchema, SqlMetrics, LlmCandidate,
│           │                       #   SqlPhase, SqlState, SqlContext, PlanNode, etc.
│           ├── benchmark.rs        # SQL benchmarking (transactions, checksums, timing)
│           ├── llm.rs              # Azure OpenAI prompt engineering
│           ├── db.rs               # PostgreSQL operations (schema, EXPLAIN, checksums)
│           ├── explain_parser.rs   # EXPLAIN plan parsing + problem diagnosis
│           ├── report.rs           # Markdown report generation
│           └── utils.rs            # JSON extraction, SQL cleaning, table parsing
│
└── src/
    └── main.rs                     (CLI binary)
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

```rust
use sql_optimizer::{
    SqlConfig, SqlDomain, OptimizationEngine, InMemorySessionStore, ProgressCallback,
};

// 1. Create domain + engine
let domain = SqlDomain::new(pool, llm_client);
let store = InMemorySessionStore::new();
let engine = OptimizationEngine::new(domain, store);

// 2. Start a session (collects schema + runs baseline)
let session_id = engine.start(config, None).await?;

// 3. Run to completion (or use run_round() for step-by-step control)
let result = engine.run_to_completion(&session_id, None, None).await?;

// 4. Generate report
let report = engine.generate_report(&session_id).await?;
```

## Optimization Strategy

The optimizer uses a phased approach (defined in `SqlPhase`):

1. **IndexFocused** - Start with index optimizations (composite, covering, partial)
2. **QueryRewrite** - Move to query restructuring (subquery->JOIN, EXISTS vs IN)
3. **Combined** - Combine successful strategies together
4. **Aggressive** - Try more exotic optimizations

Strategy automatically transitions after 2 rounds without improvement.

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

## Development Guidelines

When proposing updates or upgrades to the codebase, always run `cargo run` with the current setup to verify that changes work properly before considering them complete. This ensures:
- The optimizer still achieves meaningful improvements (e.g., ~90% on the test query)
- No regressions in optimization quality
- LLM prompts produce correct index/query suggestions

## Implementing a New Domain

See `crates/optimization-framework/TUTORIAL.md` for a step-by-step guide on implementing a new optimization domain. It covers all 5 associated types, each `Domain` trait method, common pitfalls, and references the SQL implementation as a concrete example.

## Notes

- All optimization attempts run inside rolled-back transactions to avoid side effects
- The `edition = "2024"` in Cargo.toml requires Rust nightly or recent stable
- The framework crate has **zero** SQL/LLM dependencies - verify with `cargo tree -p optimization-framework`
