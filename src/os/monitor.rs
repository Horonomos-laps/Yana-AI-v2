//! The utilization sample used by resource pressure.

use chrono::{DateTime, Utc};
use std::time::Instant;

#[cfg(target_os = "linux")]
use super::platform::host::linux as platform;
#[cfg(target_os = "macos")]
use super::platform::host::macos as platform;
#[cfg(target_os = "windows")]
use super::platform::host::windows as platform;
use super::platform::host::PROBE_TIMEOUT;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use super::platform::host::{gpu::GpuSnapshot, program::probe_stdout};

pub(crate) struct UtilizationSnapshot {
    pub(crate) captured_at: String,
    pub(crate) cpu_percent: Option<f64>,
    pub(crate) memory_total: Option<u64>,
    pub(crate) memory_used: Option<u64>,
    pub(crate) accelerators: Vec<(String, Option<f64>)>,
}

pub(crate) fn collect_at(now: DateTime<Utc>, deadline: Instant) -> UtilizationSnapshot {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    let (cpu_percent, (memory_total, memory_used), gpus) = std::thread::scope(|scope| {
        let cpu = scope.spawn(|| cpu_percent(deadline));
        let memory = scope.spawn(|| memory(deadline));
        let gpus = scope.spawn(|| platform::accelerator_gpus(deadline, &probe_stdout));
        (
            cpu.join().unwrap(),
            memory.join().unwrap(),
            gpus.join().unwrap(),
        )
    });
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let (cpu_percent, (memory_total, memory_used), accelerators) = {
        let _ = deadline;
        (None, (None, None), Vec::new())
    };
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    let accelerators = accelerator_usage(gpus);
    UtilizationSnapshot {
        captured_at: now.to_rfc3339(),
        cpu_percent,
        memory_total,
        memory_used,
        accelerators,
    }
}

pub(crate) fn collect() -> UtilizationSnapshot {
    collect_at(Utc::now(), Instant::now() + PROBE_TIMEOUT)
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn accelerator_usage(gpus: Vec<GpuSnapshot>) -> Vec<(String, Option<f64>)> {
    gpus.into_iter()
        .map(|gpu| (gpu.name, gpu.utilization_percent))
        .collect()
}

#[cfg(target_os = "linux")]
fn cpu_percent(deadline: Instant) -> Option<f64> {
    let interval = std::time::Duration::from_millis(100);
    if deadline.checked_duration_since(Instant::now())? < interval {
        return None;
    }
    sample_linux_cpu(
        || std::fs::read_to_string("/proc/stat").ok(),
        || std::thread::sleep(interval),
    )
}

#[cfg(any(test, target_os = "linux"))]
fn sample_linux_cpu(mut read: impl FnMut() -> Option<String>, pause: impl FnOnce()) -> Option<f64> {
    let first = linux_cpu_ticks(&read()?)?;
    pause();
    let second = linux_cpu_ticks(&read()?)?;
    let total = second.0.checked_sub(first.0)?;
    let idle = second.1.checked_sub(first.1)?;
    let busy = total.checked_sub(idle)?;
    (total > 0).then_some(busy as f64 / total as f64 * 100.0)
}

#[cfg(any(test, target_os = "linux"))]
fn linux_cpu_ticks(text: &str) -> Option<(u64, u64)> {
    let row = text.lines().next()?.strip_prefix("cpu ")?;
    // guest/guest_nice are already included in user/nice.
    let fields: Vec<u64> = row
        .split_whitespace()
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let idle = fields
        .get(3)?
        .checked_add(fields.get(4).copied().unwrap_or(0))?;
    let total = fields.into_iter().try_fold(0u64, u64::checked_add)?;
    Some((total, idle))
}

#[cfg(target_os = "linux")]
fn memory(_deadline: Instant) -> (Option<u64>, Option<u64>) {
    platform::memory_stats().map_or((None, None), |(total, available)| {
        (Some(total), total.checked_sub(available))
    })
}

#[cfg(target_os = "macos")]
fn cpu_percent(deadline: Instant) -> Option<f64> {
    use super::platform::host::{logical_cores, program::fixed_stdout};
    use std::path::Path;

    let cores = platform::sysctl("hw.logicalcpu", deadline, &probe_stdout)
        .and_then(|output| output.trim().parse::<usize>().ok())
        .filter(|count| *count != 0)
        .unwrap_or_else(logical_cores);
    let output = fixed_stdout(
        Path::new("/bin/ps"),
        Path::new("/"),
        &["-A", "-o", "%cpu="],
        deadline,
    )?;
    let mut values = output.split_whitespace().peekable();
    values.peek()?;
    let total = values.try_fold(0.0, |sum, value| {
        let value = value.parse::<f64>().ok()?;
        (value.is_finite() && value >= 0.0).then_some(sum + value)
    })?;
    total
        .is_finite()
        .then_some((total / cores as f64).min(100.0))
}

#[cfg(target_os = "macos")]
fn memory(deadline: Instant) -> (Option<u64>, Option<u64>) {
    use super::platform::host::program::fixed_stdout;
    use std::path::Path;

    let total = platform::sysctl("hw.memsize", deadline, &probe_stdout)
        .and_then(|output| output.trim().parse::<u64>().ok());
    let sample = fixed_stdout(Path::new("/usr/bin/vm_stat"), Path::new("/"), &[], deadline)
        .as_deref()
        .and_then(parse_vm_stat);
    (
        total.or_else(|| sample.map(|(total, _)| total)),
        sample.map(|(_, used)| used),
    )
}

#[cfg(any(test, target_os = "macos"))]
fn parse_vm_stat(text: &str) -> Option<(u64, u64)> {
    let page_size = text
        .lines()
        .next()?
        .split_whitespace()
        .find_map(|word| word.trim_end_matches('.').parse::<u64>().ok())?;
    let pages = |name: &str| {
        text.lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(field, _)| *field == name)?
            .1
            .trim()
            .trim_end_matches('.')
            .parse::<u64>()
            .ok()
    };
    let free = pages("Pages free")?.checked_add(pages("Pages speculative").unwrap_or(0))?;
    let used = [
        pages("Pages active")?,
        pages("Pages inactive").unwrap_or(0),
        pages("Pages wired down")?,
        pages("Pages occupied by compressor").unwrap_or(0),
    ]
    .into_iter()
    .try_fold(0u64, u64::checked_add)?;
    Some((
        free.checked_add(used)?.checked_mul(page_size)?,
        used.checked_mul(page_size)?,
    ))
}

#[cfg(target_os = "windows")]
fn cpu_percent(deadline: Instant) -> Option<f64> {
    let output = platform::powershell_stdout(
        "(Get-CimInstance Win32_Processor | Measure-Object -Property LoadPercentage -Average).Average | ConvertTo-Json -Compress",
        deadline, &probe_stdout,
    )?;
    output.trim().parse().ok()
}

#[cfg(target_os = "windows")]
fn memory(deadline: Instant) -> (Option<u64>, Option<u64>) {
    let sample = platform::memory_output(deadline, &probe_stdout)
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    let field = |name| sample.as_ref()?.get(name)?.as_u64();
    let total = field("total");
    let used = total
        .zip(field("free"))
        .and_then(|(total, free)| total.checked_sub(free));
    (total, used)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_samples_counter_deltas_without_sleeping_or_counting_guests_twice() {
        let read = [
            "cpu  10 0 0 10 10 0 0 0 0 0",
            "cpu  20 0 0 15 15 0 0 0 10 0",
        ];
        let mut read = read.into_iter();
        let paused = std::cell::Cell::new(false);
        let sample = sample_linux_cpu(|| read.next().map(str::to_owned), || paused.set(true));
        assert_eq!(sample, Some(50.0));
        assert!(paused.get());
    }

    #[test]
    fn invalid_counter_deltas_are_unknown() {
        for second in ["cpu  1 0 0 0", "cpu  10 0 0 10", "cpu  1 0 0 21"] {
            let mut read = ["cpu  10 0 0 10", second].into_iter();
            assert_eq!(
                sample_linux_cpu(|| read.next().map(str::to_owned), || {}),
                None
            );
        }
    }

    #[test]
    fn vm_stat_provides_a_memory_fallback_and_checks_overflow() {
        let text = "Mach Virtual Memory Statistics: (page size of 4096 bytes)\nPages free: 10.\nPages active: 20.\nPages wired down: 5.";
        assert_eq!(parse_vm_stat(text), Some((35 * 4096, 25 * 4096)));
        assert_eq!(
            parse_vm_stat(&text.replace("4096", &u64::MAX.to_string())),
            None
        );
    }
}
