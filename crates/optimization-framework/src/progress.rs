use crate::domain::Domain;
use crate::types::EvalResult;

/// Trait for receiving progress updates during optimization.
pub trait ProgressCallback<D: Domain>: Send + Sync {
    fn on_round_start(&self, round: usize, total: usize);
    fn on_candidate_evaluated(&self, result: &EvalResult<D::Metrics>);
    fn on_round_complete(&self, round: usize, best: &EvalResult<D::Metrics>);
    fn on_phase_transition(&self, new_phase: &D::Phase);
    fn on_complete(&self, result: &EngineResult<D>);
    fn on_live_output(&self, _source: &str, _line: &str) {}
}

/// Result of a complete optimization run.
#[derive(Debug, Clone)]
pub struct EngineResult<D: Domain> {
    pub baseline: EvalResult<D::Metrics>,
    pub best: EvalResult<D::Metrics>,
    pub total_rounds: usize,
    pub total_candidates: usize,
    pub improvement_pct: f64,
}

/// A no-op progress callback.
pub struct NoopProgress;

impl<D: Domain> ProgressCallback<D> for NoopProgress {
    fn on_round_start(&self, _round: usize, _total: usize) {}
    fn on_candidate_evaluated(&self, _result: &EvalResult<D::Metrics>) {}
    fn on_round_complete(&self, _round: usize, _best: &EvalResult<D::Metrics>) {}
    fn on_phase_transition(&self, _new_phase: &D::Phase) {}
    fn on_complete(&self, _result: &EngineResult<D>) {}
}
