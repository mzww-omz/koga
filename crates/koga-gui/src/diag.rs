//! Runtime diagnostics mode (P0.2).
//!
//! Enabled with `KOGA_DIAG=1` in the environment (or
//! `koga_gui::diag::set_enabled(true)`). When disabled — the normal
//! case — every `diag!` call compiles to a single atomic load and
//! produces no output. Diagnostics go to stderr only; nothing is
//! uploaded or persisted (no telemetry, by design).

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Enable or disable diagnostics output.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Whether diagnostics output is enabled.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Initialize from the environment (`KOGA_DIAG=1`).
pub fn init_from_env() {
    if std::env::var("KOGA_DIAG")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false)
    {
        set_enabled(true);
    }
}

/// Log a diagnostics message if enabled.
#[macro_export]
macro_rules! diag {
    ($($arg:tt)*) => {
        if $crate::diag::enabled() {
            eprintln!("[koga-diag] {}", format!($($arg)*));
        }
    };
}

/// Explicitly opt in to sensitive diagnostics for a disposable test session.
pub(crate) fn trace_input() -> bool {
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TRACE.get_or_init(|| std::env::var("KOGA_TRACE_INPUT").as_deref() == Ok("1"))
}
