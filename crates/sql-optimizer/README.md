# sql-optimizer

A SQL query optimization domain built on top of [`optimization-framework`](../optimization-framework/). Uses Azure OpenAI to iteratively generate query and index improvements, benchmarks them against a live PostgreSQL database, validates semantic correctness via checksums, and produces markdown reports.

## Quick Start

### Prerequisites

- Rust (edition 2024)
- A running PostgreSQL database
- An Azure OpenAI deployment

### Environment Variables

```bash
export AZURE_OPENAI_ENDPOINT="https://your-instance.openai.azure.com"
export AZURE_OPENAI_API_KEY="your-key"
export AZURE_DEPLOYMENT_ID="your-deployment"
export DATABASE_URL="postgres://user:pass@localhost/mydb"
```

### Configuration

Edit `config.yaml` at the workspace root:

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

| Key | Description | Default |
|---|---|---|
| `database_url` | PostgreSQL connection string | — |
| `query` | The SQL query to optimize | — |
| `warmup_runs` | Warmup iterations before measuring | `2` |
| `measure_runs` | Measurement iterations | `7` |
| `max_rounds` | Maximum optimization rounds | `7` |
| `bench_timeout_sec` | Query timeout in seconds | `30` |
| `use_hypopg` | Enable HypoPG hypothetical index testing | `false` |

You can also override the query via the `TARGET_QUERY` environment variable.

### Run (CLI)

From the workspace root:

```bash
cargo build
cargo run
```

The optimizer will:
1. Collect schema information (column stats, indexes, foreign keys, constraints)
2. Run a baseline benchmark of your query
3. Iterate through optimization phases, generating and evaluating candidates
4. Write a markdown report to `optimization_report.md`

## Overview

This crate implements `Domain` for SQL optimization via the `SqlDomain` struct, wiring together:

- **Schema collection** — Enriched schema with column stats, index usage, foreign keys, constraints
- **EXPLAIN parsing** — Extracts plan nodes, costs, rows, identifies bottlenecks
- **LLM-based candidate generation** — Phased prompts (index-focused, query rewrite, combined, aggressive)
- **Benchmarking** — Timed execution inside rolled-back transactions with checksum validation
- **Reporting** — Markdown reports with before/after comparison

## Library Usage

```rust
use sql_optimizer::{
    SqlConfig, SqlDomain, OptimizationEngine, InMemorySessionStore,
    ConsoleProgress, ProgressCallback,
};
use std::sync::Arc;

// Create domain with a PostgreSQL pool and Azure OpenAI client
let domain = SqlDomain::new(pool, llm_client);
let store = InMemorySessionStore::new();
let engine = OptimizationEngine::new(domain, store);

// Start a session (collects schema + runs baseline benchmark)
let progress: Arc<dyn ProgressCallback<SqlDomain>> = Arc::new(ConsoleProgress);
let session_id = engine.start(config, Some(progress.clone())).await?;

// Run all optimization rounds
let result = engine.run_to_completion(&session_id, Some(progress), None).await?;

// Generate markdown report
let report = engine.generate_report(&session_id).await?;
```

## Domain Implementation

`SqlDomain` maps the generic `Domain` trait to SQL-specific types:

| Domain Type | SQL Type | Description |
|---|---|---|
| `Config` | `SqlConfig` | Query, DB URL, warmup/measure runs, max rounds, timeout |
| `State` | `SqlState` | Enriched schema + baseline target checksums |
| `Candidate` | `LlmCandidate` | Name, SQL, indexes, analysis, optimization type |
| `Metrics` | `SqlMetrics` | Average/min/max time, execution plan, parsed plan, rows |
| `Phase` | `SqlPhase` | IndexFocused, QueryRewrite, Combined, Aggressive |

## Optimization Phases

| Phase | Focus |
|---|---|
| **IndexFocused** | Composite indexes, covering indexes, partial indexes |
| **QueryRewrite** | Subquery to JOIN, EXISTS vs IN, CTE optimization |
| **Combined** | Combines the best strategies from previous phases |
| **Aggressive** | Denormalization hints, materialized expressions, major restructuring |

The strategy automatically transitions after 2 consecutive rounds without improvement.

## Modules

| Module | Description |
|---|---|
| `domain` | `SqlDomain` — `impl Domain for SqlDomain` |
| `config` | `SqlConfig` — Configuration loading from YAML/env |
| `types` | SQL-specific types (schema, plan nodes, metrics, phases) |
| `benchmark` | Query benchmarking with transaction rollback and checksum validation |
| `llm` | Azure OpenAI prompt engineering for candidate generation |
| `db` | PostgreSQL operations (schema collection, EXPLAIN ANALYZE, checksums) |
| `explain_parser` | EXPLAIN plan parsing and problem diagnosis |
| `report` | Markdown report generation |
| `progress` | `ConsoleProgress` — CLI progress reporter via `tracing::info!` |
| `utils` | JSON extraction, SQL cleaning, table name parsing |

## Re-exports

This crate re-exports all key types from `optimization-framework` for convenience:

```rust
pub use optimization_framework::{
    Domain, EngineResult, EvalResult, FailureReason, InMemorySessionStore, NoopProgress,
    OptimizationEngine, OptimizationHistory, ProgressCallback, RoundResult, Session, SessionId,
    SessionStatus, SessionStore, Strategy,
};
```

## Dependencies

- `optimization-framework` — Generic optimization engine
- `sqlx` — Async PostgreSQL driver
- `async-openai` — Azure OpenAI client
- `sqlparser` — SQL AST parsing for table extraction
- `sqlformat` — SQL pretty-printing
- `regex`, `once_cell` — EXPLAIN plan parsing
- `serde`, `serde_json`, `serde_yaml` — Serialization
- `anyhow` — Error handling
- `tracing` — Structured logging
