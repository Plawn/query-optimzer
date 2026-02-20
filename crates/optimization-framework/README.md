# optimization-framework

A generic, domain-agnostic optimization engine for iterative improvement tasks. It provides the scaffolding for running optimization loops — session management, phased strategies, history tracking, and progress reporting — while delegating all domain-specific logic to an implementor of the `Domain` trait.

## Overview

The framework models optimization as a loop:

1. **Initialize** — Compute a baseline evaluation
2. **Generate** — Produce candidate solutions for the current round
3. **Evaluate** — Benchmark each candidate against the baseline
4. **Update** — Track history, update the best result, and potentially transition to a new phase
5. **Repeat** until max rounds or exhaustion of phases

All domain-specific concerns (how to generate candidates, how to evaluate them, what metrics matter) are expressed through the `Domain` trait's associated types and methods.

## Core Abstractions

### `Domain` trait

The central abstraction. Implement it to define a new optimization domain.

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

    fn generate_report(&self, config: &Self::Config, state: &Self::State,
                       baseline: &EvalResult<Self::Metrics>,
                       best: &EvalResult<Self::Metrics>,
                       attempts: &[EvalResult<Self::Metrics>]) -> Result<String>;

    fn primary_metric(metrics: &Self::Metrics) -> f64;
    fn initial_phase(&self) -> Self::Phase;
    fn next_phase(&self, current: &Self::Phase) -> Option<Self::Phase>;
    fn max_rounds(&self, config: &Self::Config) -> usize;
    fn min_improvement_threshold(&self, config: &Self::Config) -> f64;
    fn candidate_info(candidate: &Self::Candidate) -> (String, Option<String>);

    // Optional overrides
    fn generation_retries(&self) -> usize { 3 }
    fn phase_transition_threshold(&self) -> usize { 2 }
}
```

**Associated types:**

| Type | Purpose | Example (SQL domain) |
|---|---|---|
| `Config` | Session configuration | `SqlConfig` (query, DB URL, rounds) |
| `State` | Persistent state across rounds | `SqlState` (schema, baseline targets) |
| `Candidate` | A proposed improvement | `LlmCandidate` (SQL + indexes) |
| `Metrics` | Evaluation measurements | `SqlMetrics` (avg time, plan, rows) |
| `Phase` | Optimization phases | `SqlPhase` (Index, Rewrite, Combined, Aggressive) |

### `OptimizationEngine<D, S>`

The generic engine that drives the optimization loop.

```rust
let engine = OptimizationEngine::new(domain, store);

// Start a session (initializes domain + runs baseline)
let session_id = engine.start(config, Some(progress)).await?;

// Run all rounds
let result = engine.run_to_completion(&session_id, Some(progress), None).await?;

// Or run round-by-round
let round_result = engine.run_round(&session_id, Some(progress)).await?;

// Session control
engine.pause(&session_id).await?;
engine.resume(&session_id).await?;
engine.cancel(&session_id).await?;

// Report
let report = engine.generate_report(&session_id).await?;
```

### `SessionStore<D>` trait

Async session persistence. The framework provides `InMemorySessionStore<D>` for in-process use. Implement `SessionStore` for database-backed or distributed storage.

```rust
#[async_trait]
pub trait SessionStore<D: Domain>: Send + Sync {
    async fn create(&self, session: Session<D>) -> Result<SessionId>;
    async fn get(&self, id: &SessionId) -> Result<Option<Session<D>>>;
    async fn update(&self, id: &SessionId, session: Session<D>) -> Result<()>;
    async fn delete(&self, id: &SessionId) -> Result<()>;
    async fn list(&self) -> Result<Vec<SessionId>>;
}
```

### `Strategy<P>`

Manages phase transitions. Tracks rounds without improvement and automatically transitions to the next phase (via `Domain::next_phase()`) after a configurable threshold.

### `OptimizationHistory`

String-keyed tracking of past attempts. Records which optimization categories succeeded or failed, enabling the domain's candidate generator to avoid repeating failures and double down on successes.

### `EvalResult<M>`

Generic evaluation result carrying optional metrics, validation status, failure reason, and improvement percentage.

### `ProgressCallback<D>`

Trait for receiving real-time progress updates (round start, candidate evaluated, phase transition, completion).

## Implementing a New Domain

See the [Tutorial](TUTORIAL.md) for a complete step-by-step guide covering all 5 associated types, each `Domain` trait method, common pitfalls, and a reference to the SQL implementation as a concrete example.

## Dependencies

Minimal — no domain-specific dependencies:

- `tokio`, `tokio-util` — Async runtime + `CancellationToken`
- `serde`, `serde_json` — Serialization
- `async-trait` — Async trait methods
- `anyhow` — Error handling
- `chrono` — Timestamps
- `uuid` — Session ID generation
- `tracing` — Structured logging
