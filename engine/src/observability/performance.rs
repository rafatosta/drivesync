//! Opt-in timings for comparing synchronization workloads without logging account data.
use std::sync::OnceLock;
use std::time::Instant;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var_os("DRIVESYNC_MEASURE_SYNC").is_some_and(|value| value == "1")
    })
}

/// Opt-in bounded diagnostic fields; callers must not include paths or credentials.
pub(crate) fn event(phase: &'static str, detail: impl std::fmt::Debug) {
    if enabled() {
        eprintln!("drivesync-event {phase} {detail:?}");
    }
}

pub(crate) struct Sample {
    phase: &'static str,
    start: Option<Instant>,
}

impl Sample {
    pub(crate) fn begin(phase: &'static str) -> Self {
        Self {
            phase,
            start: enabled().then(Instant::now),
        }
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            eprintln!(
                "drivesync-perf {} {}",
                self.phase,
                start.elapsed().as_nanos()
            );
        }
    }
}

#[cfg(test)]
pub(crate) mod profile;
