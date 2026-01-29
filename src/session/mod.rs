//! Session management for optimization workflows.
//!
//! This module provides types and traits for managing optimization sessions,
//! allowing stateful operations that can be paused, resumed, and tracked.

mod memory;
mod store;

pub use memory::InMemorySessionStore;
pub use store::SessionStore;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::AppConfig;
use crate::types::{
    CandidateResult, EnrichedSchema, OptimizationHistory, OptimizationStrategy,
};

/// Unique identifier for a session.
pub type SessionId = String;

/// Status of an optimization session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SessionStatus {
    /// Session created but not yet started.
    Pending,
    /// Optimization is currently running.
    Running,
    /// Optimization was paused and can be resumed.
    Paused,
    /// Optimization completed successfully.
    Completed,
    /// Optimization failed with an error message.
    Failed(String),
    /// Optimization was cancelled by the user.
    Cancelled,
}

/// Serializable state of an optimization session.
///
/// This contains all the data needed to resume an optimization from any point.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationState {
    /// The baseline query result.
    pub baseline: Option<CandidateResult>,
    /// Checksum targets for validating query correctness (row_count, hash).
    pub baseline_targets: Option<(i64, i64)>,
    /// The best result found so far.
    pub best_result: Option<CandidateResult>,
    /// History of optimization attempts and their outcomes.
    pub history: OptimizationHistory,
    /// Current optimization strategy/phase.
    pub strategy: OptimizationStrategy,
    /// All optimization attempts made.
    pub attempts: Vec<CandidateResult>,
    /// Current optimization round (1-indexed).
    pub current_round: usize,
    /// Enriched database schema information.
    pub schema: Option<EnrichedSchema>,
}

impl Default for OptimizationState {
    fn default() -> Self {
        Self {
            baseline: None,
            baseline_targets: None,
            best_result: None,
            history: OptimizationHistory::default(),
            strategy: OptimizationStrategy::default(),
            attempts: Vec::new(),
            current_round: 0,
            schema: None,
        }
    }
}

/// A complete optimization session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    /// Unique session identifier.
    pub id: SessionId,
    /// Current status of the session.
    pub status: SessionStatus,
    /// Configuration used for this optimization.
    pub config: AppConfig,
    /// Current optimization state.
    pub state: OptimizationState,
    /// When the session was created.
    pub created_at: DateTime<Utc>,
    /// When the session was last updated.
    pub updated_at: DateTime<Utc>,
}

impl Session {
    /// Create a new session with the given ID and configuration.
    pub fn new(id: SessionId, config: AppConfig) -> Self {
        let now = Utc::now();
        Self {
            id,
            status: SessionStatus::Pending,
            config,
            state: OptimizationState::default(),
            created_at: now,
            updated_at: now,
        }
    }

    /// Check if the session can be resumed.
    pub fn can_resume(&self) -> bool {
        matches!(self.status, SessionStatus::Paused | SessionStatus::Pending)
    }

    /// Check if the session is finished (completed, failed, or cancelled).
    pub fn is_finished(&self) -> bool {
        matches!(
            self.status,
            SessionStatus::Completed | SessionStatus::Failed(_) | SessionStatus::Cancelled
        )
    }

    /// Get the improvement percentage achieved so far.
    pub fn improvement_pct(&self) -> Option<f64> {
        let baseline_time = self.state.baseline.as_ref()?.metrics.as_ref()?.average_time_ms;
        let best_time = self.state.best_result.as_ref()?.metrics.as_ref()?.average_time_ms;
        Some(((baseline_time - best_time) / baseline_time) * 100.0)
    }
}
