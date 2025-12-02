# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

This is a Rust-based SQL query optimization tool that uses Azure OpenAI to iteratively improve PostgreSQL query performance. It benchmarks queries against a live database, validates semantic correctness via checksums, and generates markdown reports.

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

Modular Rust application with clear separation of concerns:

```
src/
├── main.rs      # Entry point and orchestration
├── config.rs    # AppConfig struct and defaults
├── types.rs     # Data structures (BenchmarkMetrics, CandidateResult, LlmCandidate, AppContext)
├── db.rs        # Database operations (schema extraction, query plans, checksums, HypoPG)
├── benchmark.rs # Benchmark engine - executes queries, validates results, measures timing
├── llm.rs       # Azure OpenAI integration - generates optimization candidates
├── report.rs    # ReportGenerator - produces optimization_report.md
└── utils.rs     # Utilities (JSON extraction, SQL cleaning, table name parsing)
```

Key flows:
- **Benchmark Engine** (`benchmark.rs`) - Executes queries in rolled-back transactions, validates via row count + hash checksums, measures timing with warmup/measurement phases
- **LLM Generator** (`llm.rs`) - Sends schema + current plan to Azure OpenAI, receives optimization proposals as JSON
- **Schema Extractor** (`db.rs`) - Uses `sqlparser` AST to extract table names, fetches relevant schema/indexes from PostgreSQL

## Key Dependencies

- `sqlx` - Async PostgreSQL driver
- `sqlparser` - SQL AST parsing for table extraction
- `sqlformat` - SQL pretty-printing
- `async-openai` - Azure OpenAI client
- `tokio` - Async runtime
- `tracing` - Structured logging

## Notes

- All optimization attempts run inside rolled-back transactions to avoid side effects
- Candidate SQL is validated for semantic equivalence using `count(*)` + `bit_xor(hashtext(...))` checksums
- The `edition = "2024"` in Cargo.toml requires Rust nightly or a recent stable version
