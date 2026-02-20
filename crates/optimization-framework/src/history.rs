use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A single recorded optimization attempt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub category: String,
    pub description: String,
    pub improvement_pct: f64,
    pub success: bool,
}

/// String-keyed optimization history.
///
/// Domain implementations convert their typed categories to strings
/// when recording history entries.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OptimizationHistory {
    pub attempts: Vec<HistoryEntry>,
    pub successful_categories: HashMap<String, Vec<f64>>,
    pub failed_categories: HashMap<String, usize>,
}

impl OptimizationHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, entry: HistoryEntry) {
        if entry.success && entry.improvement_pct > 0.0 {
            self.successful_categories
                .entry(entry.category.clone())
                .or_default()
                .push(entry.improvement_pct);
        } else {
            *self
                .failed_categories
                .entry(entry.category.clone())
                .or_default() += 1;
        }
        self.attempts.push(entry);
    }

    pub fn get_best_strategies(&self) -> Vec<(String, f64)> {
        let mut results: Vec<_> = self
            .successful_categories
            .iter()
            .map(|(cat, improvements)| {
                let avg = improvements.iter().sum::<f64>() / improvements.len() as f64;
                (cat.clone(), avg)
            })
            .collect();
        results.sort_by(|a, b| b.1.total_cmp(&a.1));
        results
    }

    pub fn should_skip(&self, category: &str) -> bool {
        let failures = self.failed_categories.get(category).unwrap_or(&0);
        let successes = self
            .successful_categories
            .get(category)
            .map(|v| v.len())
            .unwrap_or(0);
        *failures > 3 && successes == 0
    }

    pub fn to_context_string(&self) -> String {
        let mut output = String::new();

        if !self.successful_categories.is_empty() {
            output.push_str("SUCCESSFUL STRATEGIES:\n");
            for (cat, avg) in self.get_best_strategies().iter().take(5) {
                output.push_str(&format!("  - {}: avg {:.1}% improvement\n", cat, avg));
            }
        }

        if !self.failed_categories.is_empty() {
            output.push_str("AVOID (repeatedly failed):\n");
            for (cat, count) in &self.failed_categories {
                if *count > 1 {
                    output.push_str(&format!("  - {}: failed {} times\n", cat, count));
                }
            }
        }

        output
    }
}
