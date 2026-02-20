mod memory;
mod store;

pub use memory::InMemorySessionStore;
pub use store::SessionStore;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::domain::Domain;
use crate::history::OptimizationHistory;
use crate::strategy::Strategy;
use crate::types::EvalResult;

/// Unique identifier for a session.
pub type SessionId = String;

/// Status of an optimization session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SessionStatus {
    Pending,
    Running,
    Paused,
    Completed,
    Failed(String),
    Cancelled,
}

/// Domain-specific optimization state persisted across rounds.
#[derive(Serialize, Deserialize)]
#[serde(bound(
    serialize = "D::Metrics: Serialize, D::Phase: Serialize, D::State: Serialize",
    deserialize = "D::Metrics: Deserialize<'de>, D::Phase: Deserialize<'de>, D::State: Deserialize<'de>"
))]
pub struct OptimizationState<D: Domain> {
    pub baseline: Option<EvalResult<D::Metrics>>,
    pub best_result: Option<EvalResult<D::Metrics>>,
    pub history: OptimizationHistory,
    pub strategy: Strategy<D::Phase>,
    pub attempts: Vec<EvalResult<D::Metrics>>,
    pub current_round: usize,
    pub domain_state: D::State,
}

impl<D: Domain> Clone for OptimizationState<D> {
    fn clone(&self) -> Self {
        Self {
            baseline: self.baseline.clone(),
            best_result: self.best_result.clone(),
            history: self.history.clone(),
            strategy: self.strategy.clone(),
            attempts: self.attempts.clone(),
            current_round: self.current_round,
            domain_state: self.domain_state.clone(),
        }
    }
}

impl<D: Domain> std::fmt::Debug for OptimizationState<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OptimizationState")
            .field("baseline", &self.baseline)
            .field("best_result", &self.best_result)
            .field("history", &self.history)
            .field("strategy", &self.strategy)
            .field("attempts", &self.attempts)
            .field("current_round", &self.current_round)
            .field("domain_state", &self.domain_state)
            .finish()
    }
}

/// A complete optimization session, parameterized by the Domain.
#[derive(Serialize, Deserialize)]
#[serde(bound(
    serialize = "D::Config: Serialize, D::Metrics: Serialize, D::Phase: Serialize, D::State: Serialize",
    deserialize = "D::Config: Deserialize<'de>, D::Metrics: Deserialize<'de>, D::Phase: Deserialize<'de>, D::State: Deserialize<'de>"
))]
pub struct Session<D: Domain> {
    pub id: SessionId,
    pub status: SessionStatus,
    pub config: D::Config,
    pub state: OptimizationState<D>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl<D: Domain> Clone for Session<D> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            status: self.status.clone(),
            config: self.config.clone(),
            state: self.state.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

impl<D: Domain> std::fmt::Debug for Session<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.id)
            .field("status", &self.status)
            .field("config", &self.config)
            .field("state", &self.state)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

impl<D: Domain> Session<D> {
    pub fn new(id: SessionId, config: D::Config, initial_phase: D::Phase) -> Self {
        let now = Utc::now();
        Self {
            id,
            status: SessionStatus::Pending,
            config,
            state: OptimizationState {
                baseline: None,
                best_result: None,
                history: OptimizationHistory::new(),
                strategy: Strategy::new(initial_phase),
                attempts: Vec::new(),
                current_round: 0,
                domain_state: D::State::default(),
            },
            created_at: now,
            updated_at: now,
        }
    }

    pub fn can_resume(&self) -> bool {
        matches!(self.status, SessionStatus::Paused | SessionStatus::Pending)
    }

    pub fn is_finished(&self) -> bool {
        matches!(
            self.status,
            SessionStatus::Completed | SessionStatus::Failed(_) | SessionStatus::Cancelled
        )
    }
}
