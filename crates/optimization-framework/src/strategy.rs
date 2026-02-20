use serde::{Deserialize, Serialize};
use std::fmt::Debug;

/// Generic optimization strategy that manages phase transitions.
///
/// The type parameter `P` represents the domain-specific phase enum.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Strategy<P> {
    pub phase: P,
    pub rounds_in_phase: usize,
    pub rounds_without_improvement: usize,
    pub best_improvement_pct: f64,
}

impl<P: Clone> Strategy<P> {
    pub fn new(initial_phase: P) -> Self {
        Self {
            phase: initial_phase,
            rounds_in_phase: 0,
            rounds_without_improvement: 0,
            best_improvement_pct: 0.0,
        }
    }

    /// Update strategy after a round. Returns true if phase transitioned.
    pub fn update(
        &mut self,
        improvement: Option<f64>,
        transition_threshold: usize,
        next_phase: impl FnOnce(&P) -> Option<P>,
    ) -> bool {
        self.rounds_in_phase += 1;

        if let Some(imp) = improvement {
            if imp > self.best_improvement_pct {
                self.best_improvement_pct = imp;
                self.rounds_without_improvement = 0;
            } else {
                self.rounds_without_improvement += 1;
            }
        } else {
            self.rounds_without_improvement += 1;
        }

        if self.rounds_without_improvement >= transition_threshold {
            if let Some(new_phase) = next_phase(&self.phase) {
                self.phase = new_phase;
                self.rounds_in_phase = 0;
                self.rounds_without_improvement = 0;
                return true;
            }
        }

        false
    }
}
