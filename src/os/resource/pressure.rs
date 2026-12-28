//! Current CPU, memory, and accelerator pressure.

use crate::os::monitor::UtilizationSnapshot;
use serde::{Deserialize, Serialize};

/// Utilization below this stays `Normal`.
const ELEVATED_THRESHOLD_PERCENT: f64 = 70.0;
/// Utilization at or above this is `Critical`.
const CRITICAL_THRESHOLD_PERCENT: f64 = 90.0;

/// Ordered by declaration (`Unknown` < `Normal` < `Elevated` < `Critical`)
/// so `PartialOrd`/`Ord` give the exact severity ranking `worst_of` and
/// `placement.rs`'s pressure-tolerance check both rely on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PressureLevel {
    /// No utilization reading was available — never conflated with
    /// `Normal`; a caller that needs to know current load cannot trust
    /// this dimension right now.
    Unknown,
    Normal,
    Elevated,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceleratorPressure {
    pub name: String,
    pub level: PressureLevel,
    pub utilization_percent: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourcePressure {
    pub schema_version: u32,
    pub captured_at: String,
    pub cpu: PressureLevel,
    pub cpu_utilization_percent: Option<f64>,
    pub memory: PressureLevel,
    pub memory_used_percent: Option<f64>,
    pub accelerators: Vec<AcceleratorPressure>,
    /// Worst level among dimensions that actually produced a reading.
    /// `Unknown` only when EVERY dimension is `Unknown` — one real
    /// `Critical` reading must never be masked by two `Unknown` ones.
    pub overall: PressureLevel,
}

fn classify(utilization_percent: Option<f64>) -> PressureLevel {
    match valid_percent(utilization_percent) {
        None => PressureLevel::Unknown,
        Some(value) if value >= CRITICAL_THRESHOLD_PERCENT => PressureLevel::Critical,
        Some(value) if value >= ELEVATED_THRESHOLD_PERCENT => PressureLevel::Elevated,
        Some(_) => PressureLevel::Normal,
    }
}

fn worst_of(levels: impl Iterator<Item = PressureLevel>) -> PressureLevel {
    levels.max().unwrap_or(PressureLevel::Unknown)
}

fn valid_percent(percent: Option<f64>) -> Option<f64> {
    percent.filter(|value| (0.0..=100.0).contains(value))
}

/// Collect current host pressure. The project path is retained for existing callers.
pub fn collect(_root: &std::path::Path) -> ResourcePressure {
    derive(&crate::os::monitor::collect())
}

fn derive(snapshot: &UtilizationSnapshot) -> ResourcePressure {
    let cpu_utilization_percent = valid_percent(snapshot.cpu_percent);
    let cpu = classify(cpu_utilization_percent);
    let memory_used_percent = snapshot
        .memory_total
        .zip(snapshot.memory_used)
        .filter(|(total, used)| *total > 0 && used <= total)
        .map(|(total, used)| (used as f64 / total as f64) * 100.0);
    let memory = classify(memory_used_percent);
    let accelerators: Vec<_> = snapshot
        .accelerators
        .iter()
        .map(|(name, percent)| AcceleratorPressure {
            name: name.clone(),
            level: classify(*percent),
            utilization_percent: valid_percent(*percent),
        })
        .collect();
    let overall = worst_of(
        [cpu, memory]
            .into_iter()
            .chain(accelerators.iter().map(|a| a.level)),
    );
    ResourcePressure {
        schema_version: 1,
        captured_at: snapshot.captured_at.clone(),
        cpu,
        cpu_utilization_percent,
        memory,
        memory_used_percent,
        accelerators,
        overall,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot(
        cpu_percent: Option<f64>,
        memory_total: Option<u64>,
        memory_used: Option<u64>,
    ) -> UtilizationSnapshot {
        UtilizationSnapshot {
            captured_at: "2026-01-01T00:00:00Z".into(),
            cpu_percent,
            memory_total,
            memory_used,
            accelerators: Vec::new(),
        }
    }

    #[test]
    fn invalid_samples_remain_unknown_and_are_not_serialized_as_readings() {
        for value in [f64::NAN, f64::INFINITY, -1.0, 101.0] {
            let mut input = snapshot(Some(value), Some(1000), Some(1001));
            input.accelerators.push(("GPU".into(), Some(value)));
            let pressure = derive(&input);
            assert_eq!(pressure.overall, PressureLevel::Unknown);
            assert_eq!(pressure.cpu_utilization_percent, None);
            assert_eq!(pressure.memory_used_percent, None);
            assert_eq!(pressure.accelerators[0].utilization_percent, None);
        }
    }

    #[test]
    fn classifies_the_three_deterministic_bands() {
        assert_eq!(classify(Some(10.0)), PressureLevel::Normal);
        assert_eq!(classify(Some(70.0)), PressureLevel::Elevated);
        assert_eq!(classify(Some(90.0)), PressureLevel::Critical);
        assert_eq!(classify(Some(99.9)), PressureLevel::Critical);
    }

    #[test]
    fn missing_utilization_stays_unknown_not_normal() {
        assert_eq!(classify(None), PressureLevel::Unknown);
        let pressure = derive(&snapshot(None, None, None));
        assert_eq!(pressure.cpu, PressureLevel::Unknown);
        assert_eq!(pressure.memory, PressureLevel::Unknown);
        assert_eq!(pressure.overall, PressureLevel::Unknown);
    }

    #[test]
    fn one_real_critical_reading_is_never_masked_by_unknown_dimensions() {
        let pressure = derive(&snapshot(Some(95.0), None, None));
        assert_eq!(pressure.cpu, PressureLevel::Critical);
        assert_eq!(pressure.memory, PressureLevel::Unknown);
        assert_eq!(pressure.overall, PressureLevel::Critical);
    }

    #[test]
    fn memory_percent_is_derived_from_used_over_total() {
        let pressure = derive(&snapshot(None, Some(1000), Some(950)));
        assert_eq!(pressure.memory, PressureLevel::Critical);
        assert!((pressure.memory_used_percent.unwrap() - 95.0).abs() < 0.01);
    }

    #[test]
    fn accelerator_pressure_contributes_to_overall() {
        let mut snap = snapshot(Some(10.0), Some(1000), Some(100));
        snap.accelerators.push(("Test GPU".into(), Some(92.0)));
        let pressure = derive(&snap);
        assert_eq!(pressure.accelerators[0].level, PressureLevel::Critical);
        assert_eq!(pressure.overall, PressureLevel::Critical);
    }
}
