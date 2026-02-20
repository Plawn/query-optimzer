# SQL Optimizer Workspace

A Cargo workspace containing a **generic optimization framework** and domain implementations for **SQL query optimization** and **code optimization**.

## Crates

### [`optimization-framework`](crates/optimization-framework/)

A domain-agnostic, iterative optimization engine. Provides session management, phased strategies, history tracking, and progress reporting. Zero SQL or LLM dependencies.

- [README](crates/optimization-framework/README.md) — Core abstractions and API
- [Tutorial](crates/optimization-framework/TUTORIAL.md) — Step-by-step guide to implement a new domain

### [`sql-optimizer`](crates/sql-optimizer/)

An LLM-powered SQL query optimization domain for PostgreSQL. Uses Azure OpenAI to iteratively generate and benchmark query improvements.

- [README](crates/sql-optimizer/README.md) — Quick start, configuration, and usage

### [`code-optimizer`](crates/code-optimizer/)

A code optimization domain using CLI-based LLMs (Claude Code or Codex) to iteratively audit and remediate code in a git repository. Evaluates via static analysis and/or LLM audit.

- [README](crates/code-optimizer/README.md) — Quick start, configuration, and usage

### CLI binaries

- `sql-optimizer` (`src/main.rs`) — SQL query optimization CLI
- `code-optimizer` (`src/code_optimizer_main.rs`) — Code optimization CLI

## Project Structure

```
sql-optimizer/                      (workspace root)
├── Cargo.toml                      (workspace + [[bin]])
├── config.yaml                     (SQL optimizer settings)
├── code-config.yaml                (Code optimizer settings)
├── src/
│   ├── main.rs                     (SQL optimizer CLI)
│   └── code_optimizer_main.rs      (Code optimizer CLI)
└── crates/
    ├── optimization-framework/     (generic engine, 0 SQL deps)
    │   ├── README.md
    │   ├── TUTORIAL.md
    │   └── src/
    │       ├── lib.rs
    │       ├── domain.rs           # Domain trait with associated types
    │       ├── engine.rs           # OptimizationEngine<D, S>
    │       ├── session/            # Session, SessionStore, InMemorySessionStore
    │       ├── strategy.rs         # Phase transition management
    │       ├── history.rs          # Optimization history tracking
    │       ├── progress.rs         # ProgressCallback trait
    │       └── types.rs            # EvalResult<M>, FailureReason
    ├── sql-optimizer/              (SQL domain)
    │   ├── README.md
    │   └── src/
    │       ├── lib.rs
    │       ├── domain.rs           # SqlDomain implementing Domain
    │       ├── config.rs           # SqlConfig (YAML/env loading)
    │       ├── benchmark.rs        # Query benchmarking
    │       ├── llm.rs              # Azure OpenAI prompt engineering
    │       ├── db.rs               # PostgreSQL schema & EXPLAIN
    │       ├── explain_parser.rs   # EXPLAIN plan parsing
    │       ├── report.rs           # Markdown report generation
    │       └── types.rs            # SQL-specific types
    └── code-optimizer/             (Code domain)
        ├── README.md
        └── src/
            ├── lib.rs
            ├── domain.rs           # CodeDomain implementing Domain
            ├── config.rs           # CodeConfig (YAML/env loading)
            ├── git.rs              # Git operations (branch, diff, apply, revert)
            ├── runner.rs           # CLI runner (Claude Code, Codex)
            ├── evaluator.rs        # Static analysis + LLM audit evaluators
            ├── prompts.rs          # Audit & remediation prompt templates
            ├── progress.rs         # ConsoleProgress for CLI
            ├── report.rs           # Markdown report generation
            └── types.rs            # Code-specific types
```

## Building

```bash
cargo build
cargo test
```

## License

See individual crate READMEs for details.
