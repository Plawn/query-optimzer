pub mod domain;
pub mod engine;
pub mod history;
pub mod progress;
pub mod session;
pub mod strategy;
pub mod types;

pub use domain::{Domain, RoundContext};
pub use engine::{OptimizationEngine, RoundResult};
pub use history::{HistoryEntry, OptimizationHistory};
pub use progress::{EngineResult, NoopProgress, ProgressCallback};
pub use session::{
    InMemorySessionStore, OptimizationState, Session, SessionId, SessionStatus, SessionStore,
};
pub use strategy::Strategy;
pub use types::{EvalResult, FailureReason};
