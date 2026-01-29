# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

A Rust-based SQL query optimization tool that uses Azure OpenAI to iteratively improve PostgreSQL query performance. It benchmarks queries against a live database, validates semantic correctness via checksums, and generates markdown reports.

## Build & Run Commands

```bash
# Build the project
cargo build

# Run the optimizer
cargo run

# Run with specific log level
RUST_LOG=debug cargo run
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
- `measure_runs` - Measurement iterations (default: 5)
- `max_rounds` - Maximum optimization rounds (default: 5)
- `bench_timeout_sec` - Query timeout in seconds (default: 30)
- `use_hypopg` - Enable HypoPG hypothetical index testing (default: false)

## Architecture

Library + binary Rust application. The core logic lives in `lib.rs` as a reusable library, and `main.rs` is a thin CLI wrapper.

```
src/
├── lib.rs                    # Library entry point and public API re-exports
├── main.rs                   # CLI binary (uses the library)
├── session/
│   ├── mod.rs               # Session, SessionStatus, OptimizationState, SessionId
│   ├── store.rs             # SessionStore trait (async persistence abstraction)
│   └── memory.rs            # InMemorySessionStore implementation
├── optimizer/
│   ├── mod.rs               # Module re-exports
│   ├── engine.rs            # OptimizationEngine - main API:
│   │                        #   - start() - create session, collect schema, run baseline
│   │                        #   - run_round() - execute one optimization round
│   │                        #   - run_to_completion() - run all rounds with cancellation support
│   │                        #   - cancel(), pause(), resume() - session control
│   │                        #   - generate_report() - markdown report from session state
│   └── progress.rs          # ProgressCallback trait, NoopProgress, OptimizationEngineResult
├── config.rs                # AppConfig struct and defaults
├── types.rs                 # Data structures (all Serialize/Deserialize):
│                            #   - Schema types (ColumnStats, IndexStats, ForeignKey, etc.)
│                            #   - EXPLAIN types (ParsedPlan, PlanNode, PlanNodeType)
│                            #   - Problem diagnosis (OptimizationCategory, ProblemDiagnosis)
│                            #   - Optimization tracking (OptimizationHistory, OptimizationStrategy)
│                            #   - Core types (BenchmarkMetrics, CandidateResult, LlmCandidate)
├── db.rs                    # Database operations:
│                            #   - get_enriched_schema() - collects column stats, index usage, FKs, constraints
│                            #   - get_query_plan() - EXPLAIN ANALYZE
│                            #   - get_checksum() - semantic validation
│                            #   - check_hypothetical_utility() - HypoPG integration
├── explain_parser.rs        # EXPLAIN plan parsing:
│                            #   - parse_explain_text() - extracts PlanNodes with costs/rows
│                            #   - diagnose_problems() - identifies bottlenecks
│                            #   - generate_bottleneck_summary() - LLM-friendly analysis
├── benchmark.rs             # Benchmark engine - executes queries, validates results, measures timing
├── llm.rs                   # Azure OpenAI integration:
│                            #   - generate_candidates() - main optimization suggestions
│                            #   - generate_incremental_candidates() - isolated single-change tests
│                            #   - generate_combined_candidates() - combines successful strategies
├── report.rs                # Markdown report generation
└── utils.rs                 # Utilities (JSON extraction, SQL cleaning, table name parsing)
```

## Optimization Strategy

The optimizer uses a phased approach:

1. **IndexFocused** - Start with index optimizations (composite, covering, partial)
2. **QueryRewrite** - Move to query restructuring (subquery→JOIN, EXISTS vs IN)
3. **Combined** - Combine successful strategies together
4. **Aggressive** - Try more exotic optimizations

Strategy automatically transitions after 2 rounds without improvement.

## Key Features

- **Enriched Schema Context**: Collects column cardinality, null percentages, index usage stats, foreign keys, and constraints
- **EXPLAIN Parsing**: Extracts costs, actual times, rows, and identifies specific bottleneck nodes
- **Problem Diagnosis**: Categorizes issues (MissingIndex, HighFilterRatio, ExpensiveSort, etc.)
- **Few-Shot Examples**: Includes optimization patterns in LLM prompts
- **Optimization History**: Tracks successful/failed strategies to guide future attempts
- **Incremental Testing**: Tests isolated changes to identify which optimizations work
- **Semantic Validation**: Verifies optimized queries return identical results via checksum

## Library Usage

The crate is both a library (`sql_optimizer`) and a binary (`sql-optimizer`).

```rust
use sql_optimizer::{
    AppConfig, OptimizationEngine, InMemorySessionStore, ProgressCallback,
};

// 1. Create engine with a session store, DB pool, and LLM client
let store = InMemorySessionStore::new();
let engine = OptimizationEngine::new(store, pool, llm_client);

// 2. Start a session (collects schema + runs baseline)
let session_id = engine.start(config, None).await?;

// 3. Run to completion (or use run_round() for step-by-step control)
let result = engine.run_to_completion(&session_id, None, None).await?;

// 4. Generate report
let report = engine.generate_report(&session_id).await?;
```

For web integration, use `Arc<OptimizationEngine>` and spawn background tasks with `CancellationToken` support.

## Key Dependencies

- `sqlx` - Async PostgreSQL driver
- `sqlparser` - SQL AST parsing for table extraction
- `sqlformat` - SQL pretty-printing
- `async-openai` - Azure OpenAI client
- `tokio` - Async runtime
- `tokio-util` - CancellationToken for cooperative cancellation
- `async-trait` - Async trait support for SessionStore
- `uuid` - Session ID generation
- `chrono` - Timestamps with serde support
- `tracing` - Structured logging
- `once_cell` - Lazy static initialization
- `regex` - EXPLAIN plan parsing

## Development Guidelines

When proposing updates or upgrades to the codebase, always run `cargo run` with the current setup to verify that changes work properly before considering them complete. This ensures:
- The optimizer still achieves meaningful improvements (e.g., ~90% on the test query)
- No regressions in optimization quality
- LLM prompts produce correct index/query suggestions

## Notes

- All optimization attempts run inside rolled-back transactions to avoid side effects
- The `edition = "2024"` in Cargo.toml requires Rust nightly or recent stable
