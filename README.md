# SQL Optimizer

An LLM-powered SQL query optimization tool for PostgreSQL. Uses Azure OpenAI to iteratively generate and benchmark query improvements, then reports the results.

Built on a **generic optimization framework** that can be reused for other domains (prompt optimization, code optimization, etc.).

## Quick Start

### Prerequisites

- Rust (edition 2024)
- A running PostgreSQL database
- An Azure OpenAI deployment

### Configuration

1. Set environment variables (or use a `.env` file):

```bash
export AZURE_OPENAI_ENDPOINT="https://your-instance.openai.azure.com"
export AZURE_OPENAI_API_KEY="your-key"
export AZURE_DEPLOYMENT_ID="your-deployment"
export DATABASE_URL="postgres://user:pass@localhost/mydb"
```

2. Edit `config.yaml`:

```yaml
database_url: postgres://user:pass@localhost/mydb
query: |
  SELECT ...
warmup_runs: 2
measure_runs: 7
max_rounds: 7
bench_timeout_sec: 30
use_hypopg: false
```

### Run

```bash
cargo build
cargo run
```

The optimizer will:
1. Collect schema information (column stats, indexes, foreign keys, constraints)
2. Run a baseline benchmark of your query
3. Iterate through optimization phases, generating and evaluating candidates
4. Write a markdown report to `optimization_report.md`

## Project Structure

```
sql-optimizer/
├── Cargo.toml                          # Workspace + CLI binary
├── config.yaml                         # Query and settings
├── src/
│   └── main.rs                         # CLI entry point
└── crates/
    ├── optimization-framework/         # Generic optimization engine (0 SQL deps)
    │   └── src/
    │       ├── domain.rs               # Domain trait with associated types
    │       ├── engine.rs               # OptimizationEngine<D, S>
    │       ├── session/                # Session, SessionStore, InMemorySessionStore
    │       ├── strategy.rs             # Phase transition management
    │       ├── history.rs              # Optimization history tracking
    │       ├── progress.rs             # ProgressCallback trait
    │       └── types.rs               # EvalResult<M>, FailureReason
    └── sql-optimizer/                  # SQL optimization domain
        └── src/
            ├── domain.rs               # SqlDomain implementing Domain
            ├── config.rs               # SqlConfig (YAML/env loading)
            ├── benchmark.rs            # Query benchmarking
            ├── llm.rs                  # Azure OpenAI prompt engineering
            ├── db.rs                   # PostgreSQL schema & EXPLAIN
            ├── explain_parser.rs       # EXPLAIN plan parsing
            ├── report.rs              # Markdown report generation
            └── types.rs               # SQL-specific types
```

## Architecture

The project is organized as a Cargo workspace with two library crates and one binary:

### `optimization-framework`

A domain-agnostic optimization engine. Provides:

- **`Domain` trait** — Implement this to define any optimization domain with full type safety via associated types (`Config`, `State`, `Candidate`, `Metrics`, `Phase`)
- **`OptimizationEngine<D, S>`** — Runs the optimization loop: generate candidates, evaluate, track history, transition phases
- **Session management** — `Session<D>`, `SessionStore<D>` trait, `InMemorySessionStore<D>`
- **Phase strategy** — `Strategy<P>` with automatic phase transitions after stagnation
- **History tracking** — `OptimizationHistory` records successes/failures to guide future rounds

Zero SQL or LLM dependencies. Verify with `cargo tree -p optimization-framework`.

### `sql-optimizer`

The SQL optimization domain. Implements `Domain` via `SqlDomain`:

- Collects enriched schema from PostgreSQL (column cardinality, null fractions, index usage stats)
- Parses EXPLAIN ANALYZE output to identify bottlenecks
- Uses Azure OpenAI with phased prompts to generate query/index candidates
- Benchmarks inside rolled-back transactions with checksum validation
- Generates markdown reports

### CLI binary (`sql-optimizer-cli`)

A thin wrapper that loads config, creates the domain and engine, runs optimization, and writes the report.

## Optimization Phases

| Phase | Focus |
|---|---|
| **IndexFocused** | Composite indexes, covering indexes, partial indexes |
| **QueryRewrite** | Subquery to JOIN, EXISTS vs IN, CTE optimization |
| **Combined** | Combines successful strategies from previous phases |
| **Aggressive** | Denormalization, materialized expressions, major restructuring |

The strategy automatically transitions after 2 rounds without improvement.

## Extending to Other Domains

To create a new optimization domain, implement the `Domain` trait:

```rust
use optimization_framework::{Domain, EvalResult, RoundContext};

struct MyDomain { /* ... */ }

#[async_trait]
impl Domain for MyDomain {
    type Config = MyConfig;
    type State = MyState;
    type Candidate = MyCandidate;
    type Metrics = MyMetrics;
    type Phase = MyPhase;

    async fn initialize(&self, config: &MyConfig)
        -> Result<(MyState, EvalResult<MyMetrics>)> { /* ... */ }

    async fn generate_candidates(&self, ctx: &RoundContext<'_, Self>)
        -> Result<Vec<MyCandidate>> { /* ... */ }

    async fn evaluate(&self, config: &MyConfig, state: &MyState,
                      candidate: &MyCandidate, baseline_metric: f64,
                      attempt_id: usize) -> Result<EvalResult<MyMetrics>> { /* ... */ }

    fn generate_report(&self, /* ... */) -> Result<String> { /* ... */ }
    fn primary_metric(metrics: &MyMetrics) -> f64 { /* lower is better */ }
    fn initial_phase(&self) -> MyPhase { /* ... */ }
    fn next_phase(&self, current: &MyPhase) -> Option<MyPhase> { /* ... */ }
    fn max_rounds(&self, config: &MyConfig) -> usize { /* ... */ }
    fn min_improvement_threshold(&self, config: &MyConfig) -> f64 { /* ... */ }
    fn candidate_info(candidate: &MyCandidate) -> (String, Option<String>) { /* ... */ }
}

// Then use it:
let engine = OptimizationEngine::new(MyDomain::new(), InMemorySessionStore::new());
let session_id = engine.start(my_config, None).await?;
let result = engine.run_to_completion(&session_id, None, None).await?;
```
