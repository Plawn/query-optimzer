# SQL Optimizer

An LLM-powered SQL query optimization engine that supports multiple database backends. It iteratively generates, benchmarks, and refines optimization candidates using Azure OpenAI, with full semantic validation to ensure correctness.

## Overview

The SQL optimizer works by:

1. **Collecting schema** information from the target database (tables, indexes, columns, statistics)
2. **Running a baseline** benchmark of the original query
3. **Generating optimization candidates** via LLM, using schema context, EXPLAIN plan analysis, and diagnosed bottlenecks
4. **Benchmarking each candidate** in isolation, verifying that results match the baseline
5. **Iterating** across optimization phases, learning from successes and failures

The optimizer is generic over database backends via the `DatabaseBackend` trait. Currently supported:

- **PostgreSQL** (default) — B-tree indexes, query rewrites, HypoPG support
- **ClickHouse** — skip indexes, projections, materialized views, ORDER BY tuning

## Quick Start

### Prerequisites

- Rust (edition 2024)
- A running PostgreSQL or ClickHouse database
- An Azure OpenAI deployment

### Environment Variables

```bash
export AZURE_OPENAI_ENDPOINT="https://your-instance.openai.azure.com"
export AZURE_OPENAI_API_KEY="your-key"
export AZURE_DEPLOYMENT_ID="your-deployment"
```

### PostgreSQL

```yaml
# config.yaml
backend: postgres
database_url: "postgres://user:pass@localhost/mydb"
query: |
  SELECT count(*) FROM orders
  WHERE status = 'pending' AND created_at > '2024-01-01'
max_rounds: 7
```

```bash
cargo run --bin sql-optimizer
```

### ClickHouse

```yaml
# clickhouse-config.yaml
backend: clickhouse
database_url: "http://localhost:8123"
# Explicit opt-in: ClickHouse DDL is not transactional.
allow_ddl: true
query: |
  SELECT count(*), status
  FROM events
  WHERE created_at >= '2024-01-01'
  GROUP BY status
max_rounds: 7
```

```bash
cargo run --bin sql-optimizer -- --config clickhouse-config.yaml
```

## Configuration

### Common Fields

| Field | Default | Description |
|-------|---------|-------------|
| `backend` | **required** | `postgres` or `clickhouse` |
| `query` | `SELECT 1` | The SQL query to optimize |
| `warmup_runs` | `2` | Warmup iterations before measuring |
| `measure_runs` | `7` | Measurement iterations for timing |
| `max_rounds` | `7` | Maximum optimization rounds |
| `bench_timeout_sec` | `30` | Per-query timeout in seconds |
| `min_improvement_threshold` | `2.0` | Minimum % improvement to accept a candidate |
| `params` | `[]` | Parameter values for parameterized queries |
| `param_variations` | `[]` | Multiple parameter sets for stability testing |

### PostgreSQL-Specific Fields

| Field | Default | Description |
|-------|---------|-------------|
| `database_url` | **required** | PostgreSQL connection string |
| `use_hypopg` | `false` | Validate hypothetical indexes via HypoPG extension |

### ClickHouse-Specific Fields

| Field | Default | Description |
|-------|---------|-------------|
| `database_url` | **required** | ClickHouse HTTP endpoint |
| `allow_ddl` | `false` | Explicitly allow non-transactional DDL during benchmarks |
| `use_projections` | `false` | Enable projection suggestions |
| `use_materialized_views` | `false` | Enable materialized view suggestions |

You can also override the query via the `TARGET_QUERY` environment variable.

## Architecture

### The `DatabaseBackend` Trait

All database-specific operations are abstracted through the `DatabaseBackend` trait. This trait defines three associated types and a set of methods that each backend implements:

```
SqlDomain<B: DatabaseBackend>
    │
    ├── B::get_schema()           → Schema introspection
    ├── B::run_baseline()         → Baseline benchmark
    ├── B::benchmark_candidate()  → Candidate evaluation
    ├── B::parse_explain()        → EXPLAIN parsing
    ├── B::diagnose_problems()    → Bottleneck detection
    ├── B::bottleneck_summary()   → Human-readable analysis
    ├── B::expert_role()          → LLM system prompt
    ├── B::few_shot_examples()    → LLM few-shot examples
    └── B::phase_guidance()       → Phase-specific LLM guidance
```

**Associated Types:**

| Type | PostgreSQL | ClickHouse |
|------|-----------|-----------|
| `Pool` | `sqlx::PgPool` | `clickhouse::Client` |
| `SchemaInfo` | `EnrichedSchema` (tables, columns, indexes, FKs) | `ClickHouseSchema` (tables, engines, sorting keys, skip indexes) |
| `PlanRepr` | `ParsedPlan` (node tree with timing) | `ClickHousePlan` (JSON tree) |

### Domain Implementation

`SqlDomain<B>` implements the framework's `Domain` trait, mapping to SQL-specific types:

| Domain Type | SQL Type | Description |
|---|---|---|
| `Config` | `SqlConfig` | Query, backend config, warmup/measure runs, max rounds, timeout |
| `State` | `SqlState<B>` | Backend-specific schema + baseline target checksums |
| `Candidate` | `LlmCandidate` | Name, SQL, indexes, analysis, optimization type |
| `Metrics` | `SqlMetrics<B::PlanRepr>` | Average/min/max time, execution plan, parsed plan, rows |
| `Phase` | `SqlPhase` | IndexFocused, QueryRewrite, Combined, Aggressive |

### Optimization Loop

```
┌─────────────────────────────────────────────────────────┐
│                    Optimization Loop                     │
│                                                          │
│  ┌──────────┐   ┌───────────┐   ┌──────────┐           │
│  │ Generate  │──>│ Benchmark │──>│ Compare  │           │
│  │ Candidates│   │ Each One  │   │ vs Best  │           │
│  └──────────┘   └───────────┘   └──────────┘           │
│       ▲                              │                   │
│       │         ┌──────────┐         │                   │
│       └─────────│  Update  │<────────┘                   │
│                 │ Strategy │                             │
│                 └──────────┘                             │
│                      │                                   │
│              Phase transition if                         │
│              2 rounds without                            │
│              improvement                                 │
└─────────────────────────────────────────────────────────┘
```

**Per Round:**

1. Load session state (schema, current best, history)
2. Generate 3-4 candidates via LLM, with plan analysis and failure context
3. Benchmark each candidate (create DDL, validate correctness, time execution)
4. Compare against current best; accept if improvement >= threshold
5. Update optimization history (successes, failures, categories to skip)
6. Check phase transition (2 rounds without improvement triggers next phase)

### Optimization Phases

| Phase | PostgreSQL Focus | ClickHouse Focus |
|-------|-----------------|-----------------|
| **IndexFocused** | Composite, covering, partial B-tree indexes | minmax, bloom_filter, set, ngrambf_v1 skip indexes |
| **QueryRewrite** | Subquery to JOIN, EXISTS vs IN, CTE optimization | PREWHERE, ARRAY JOIN, FINAL optimization |
| **Combined** | Best indexes + rewrites together | Skip indexes + PREWHERE + ORDER BY tuning |
| **Aggressive** | Denormalization, materialized expressions | Projections, materialized views, sorting key changes, codecs |

Phases auto-advance after 2 consecutive rounds without meeting the improvement threshold.

## Benchmarking Methodology

### Timing

1. Run `warmup_runs` iterations (default 2) to stabilize caches
2. Run `measure_runs` iterations (default 7), recording elapsed time
3. Sort measurements: `[t1, t2, ..., tn]`
4. Compute **trimmed average** (drop min and max) and **median**
5. Use `max(trimmed_avg, median)` as the stable result

### Validation

Every candidate is validated before timing:

- **Checksum**: row count and hash of results must match the baseline
- **Semantic equivalence**: prevents optimizations that change query behavior
- **DDL safety**: ClickHouse DDL is disabled by default, limited to recognized reversible forms when enabled, and cleaned up after each completed evaluation

### Improvement Calculation

```
improvement_pct = ((baseline_ms - candidate_ms) / baseline_ms) * 100
```

A candidate becomes the new best only if `improvement_pct >= min_improvement_threshold`.

## LLM Prompt Engineering

The LLM receives rich, backend-aware context:

1. **Expert role** — backend-specific (e.g., "PostgreSQL Performance Expert")
2. **Schema context** — formatted table/column/index information
3. **Few-shot examples** — 8 backend-specific optimization examples
4. **Plan analysis** — bottleneck summary from parsed EXPLAIN output
5. **Diagnosed issues** — top 3 problems ranked by severity with suggestions
6. **Failure log** — recent failures with reasons (syntax, logic, slower)
7. **Skip guidance** — categories to avoid (repeatedly failed in history)
8. **Phase guidance** — current phase focus

The LLM outputs structured JSON with candidate name, analysis, SQL, indexes, and optimization type.

## Library Usage

### PostgreSQL

```rust
use sql_optimizer::{
    SqlConfig, SqlDomain, PostgresBackend, OptimizationEngine,
    InMemorySessionStore, ConsoleProgress, ProgressCallback,
};
use std::sync::Arc;

let config: SqlConfig = sql_optimizer::load_config(None)?;
let domain = SqlDomain::<PostgresBackend>::new(pool, llm_client);
let store = InMemorySessionStore::new();
let engine = OptimizationEngine::new(domain, store);

let progress: Arc<dyn ProgressCallback<SqlDomain<PostgresBackend>>> =
    Arc::new(ConsoleProgress);
let session_id = engine.start(config, Some(progress.clone())).await?;
let result = engine.run_to_completion(&session_id, Some(progress), None).await?;
let report = engine.generate_report(&session_id).await?;
```

### ClickHouse

```rust
use sql_optimizer::{
    SqlConfig, SqlDomain, ClickHouseBackend, OptimizationEngine,
    InMemorySessionStore, ConsoleProgress, ProgressCallback,
};
use std::sync::Arc;

let client = clickhouse::Client::default().with_url("http://localhost:8123");
let config: SqlConfig = sql_optimizer::load_config(Some("clickhouse-config.yaml"))?;
let domain = SqlDomain::<ClickHouseBackend>::new(client, llm_client);
let store = InMemorySessionStore::new();
let engine = OptimizationEngine::new(domain, store);

let progress: Arc<dyn ProgressCallback<SqlDomain<ClickHouseBackend>>> =
    Arc::new(ConsoleProgress);
let session_id = engine.start(config, Some(progress.clone())).await?;
let result = engine.run_to_completion(&session_id, Some(progress), None).await?;
let report = engine.generate_report(&session_id).await?;
```

## Modules

| Module | Description |
|---|---|
| `backend` | `DatabaseBackend` trait and backend implementations |
| `backend::postgres` | PostgreSQL backend (schema, EXPLAIN, benchmarking, prompts) |
| `backend::clickhouse` | ClickHouse backend (schema, EXPLAIN JSON, DDL cleanup, prompts) |
| `domain` | `SqlDomain<B>` implementing the framework's `Domain` trait |
| `config` | `SqlConfig` + `BackendConfig` — configuration loading from YAML/env |
| `types` | Shared types (SqlMetrics, SqlState, LlmCandidate, SqlPhase, etc.) |
| `llm` | Azure OpenAI prompt engineering for candidate generation |
| `report` | Markdown report generation |
| `progress` | `ConsoleProgress` — CLI progress reporter |
| `utils` | SQL cleaning, table name parsing, error categorization |

## Feature Flags

| Feature | Default | Description |
|---------|---------|-------------|
| `postgres` | yes | PostgreSQL backend via `sqlx` |
| `clickhouse` | no | ClickHouse backend via `clickhouse` crate |

Build with both:
```bash
cargo build -p sql-optimizer --features postgres,clickhouse
```

Build ClickHouse without PostgreSQL dependencies:
```bash
cargo build -p sql-optimizer --no-default-features --features clickhouse
```

## Dependencies

- `optimization-framework` — Generic optimization engine
- `llm-utils` — Azure OpenAI request utilities
- `sqlx` (optional) — Async PostgreSQL driver
- `clickhouse` (optional) — ClickHouse HTTP client
- `async-openai` — Azure OpenAI client
- `sqlparser` — SQL AST parsing for table extraction
- `sqlformat` — SQL pretty-printing
- `regex`, `once_cell` — EXPLAIN plan parsing
- `serde`, `serde_json`, `serde_yaml` — Serialization
- `anyhow` — Error handling
- `tracing` — Structured logging

## Re-exports

This crate re-exports key types from `optimization-framework` for convenience:

```rust
pub use optimization_framework::{
    Domain, EngineResult, EvalResult, FailureReason, InMemorySessionStore, NoopProgress,
    OptimizationEngine, OptimizationHistory, ProgressCallback, RoundResult, Session, SessionId,
    SessionStatus, SessionStore, Strategy,
};
```

## Output

The optimizer produces an `optimization_report.md` with:

- Best optimization strategy with speedup multiplier
- Database schema snapshot
- Baseline performance and execution plan
- Detailed iteration log with LLM analysis, proposed SQL/indexes, results, and execution plans
- Performance timeline data in JSON format
