pub mod config;
pub mod domain;
pub mod evaluator;
pub mod git;
pub mod progress;
pub mod prompts;
pub mod report;
pub mod runner;
pub mod types;

// Re-export framework types
pub use optimization_framework::{
    Domain, EngineResult, EvalResult, FailureReason, InMemorySessionStore, NoopProgress,
    OptimizationEngine, OptimizationHistory, ProgressCallback, RoundResult, Session, SessionId,
    SessionStatus, SessionStore, Strategy,
};

// Re-export domain types
pub use config::load_config;
pub use domain::CodeDomain;
pub use progress::ConsoleProgress;
pub use types::{CodeCandidate, CodeConfig, CodeMetrics, CodePhase, CodeState};
