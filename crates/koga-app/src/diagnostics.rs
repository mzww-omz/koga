//! Opt-in diagnostic recording (Phase VII, section 10).
//!
//! `koga --diag-log <PATH>` enables diagnostic recording for a session.
//! Recording is DISABLED by default. When enabled, a bounded ring buffer
//! collects compact events: PTY I/O sizes and (redacted) previews, parser
//! sequence summaries, query responses, cursor movement, screen damage,
//! and timing. SIGUSR1 writes an on-demand snapshot (full terminal state
//! plus recent events) next to the log file.
//!
//! SECURITY: raw PTY data can contain passwords, API keys, private
//! messages, or other sensitive information. A warning is printed when
//! recording starts. Recordings are written locally only and are never
//! uploaded automatically. Use `--diag-metadata-only` to record sizes and
//! counts without any content. Redaction patterns strip common secret
//! formats from content previews; review files before sharing them.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use koga_protocol::DiagSink;

/// Maximum events kept in the ring buffer.
const MAX_EVENTS: usize = 4096;
/// Maximum total bytes of event detail kept.
const MAX_BYTES: usize = 256 * 1024;
/// Maximum bytes of PTY content preview recorded per chunk.
const PREVIEW_BYTES: usize = 64;

/// Warning printed when diagnostic recording is enabled.
pub const DIAG_WARNING: &str = "WARNING: diagnostic recording is ENABLED. \
Raw PTY data and snapshots may contain passwords, API keys, private \
messages, or other sensitive information. Files are written locally only \
and are never uploaded automatically. Review them before sharing. \
Use --diag-metadata-only to record sizes without content.";

/// Signal flag set by the SIGUSR1 handler to request a snapshot.
pub static SNAPSHOT_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn sigusr1_handler(_sig: i32) {
    SNAPSHOT_REQUESTED.store(true, Ordering::SeqCst);
}

/// Install the SIGUSR1 snapshot handler (Unix only).
#[cfg(unix)]
pub fn install_snapshot_handler() {
    unsafe {
        libc::signal(
            libc::SIGUSR1,
            sigusr1_handler as *const () as libc::sighandler_t,
        );
    }
}

#[cfg(not(unix))]
pub fn install_snapshot_handler() {}

/// Take (and clear) a pending snapshot request.
pub fn take_snapshot_request() -> bool {
    SNAPSHOT_REQUESTED.swap(false, Ordering::SeqCst)
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Redact common secret formats from a content preview.
fn redact(text: &str) -> String {
    let mut out = text.to_string();
    // Common token formats.
    for (prefix, keep) in [
        ("AKIA", 4), // AWS access key id
        ("ghp_", 4), // GitHub PAT
        ("github_pat_", 8),
        ("sk-", 3),   // OpenAI-style keys
        ("xoxb-", 5), // Slack tokens
        ("xoxp-", 5),
        ("xoxa-", 5),
        ("xoxr-", 5),
        ("xoxs-", 5),
    ] {
        let mut result = String::new();
        let mut rest = out.as_str();
        while let Some(idx) = rest.find(prefix) {
            result.push_str(&rest[..idx]);
            let start = idx + prefix.len();
            let end = (start + 24).min(rest.len());
            let token = &rest[start..end];
            let token_end = token
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
                .unwrap_or(token.len());
            result.push_str(prefix);
            result.push_str(&"*".repeat(token_end.saturating_sub(keep)));
            rest = &rest[start + token_end..];
        }
        result.push_str(rest);
        out = result;
    }
    // password= / passwd= / secret= style assignments.
    let lower = out.to_lowercase();
    for key in [
        "password=",
        "passwd=",
        "secret=",
        "token=",
        "api_key=",
        "apikey=",
    ] {
        while let Some(idx) = lower.find(key) {
            let val_start = idx + key.len();
            let val_end = out[val_start..]
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
                .map(|o| val_start + o)
                .unwrap_or(out.len());
            out.replace_range(val_start..val_end, "<redacted>");
        }
    }
    out
}

/// One recorded diagnostic event.
#[derive(Debug, Clone)]
struct Event {
    t_millis: u128,
    kind: String,
    detail: String,
}

/// Bounded diagnostic recorder implementing the protocol-layer sink.
pub struct DiagLog {
    path: std::path::PathBuf,
    metadata_only: bool,
    events: VecDeque<Event>,
    total_bytes: usize,
    dropped: usize,
    started_millis: u128,
}

impl DiagLog {
    pub fn new(path: std::path::PathBuf, metadata_only: bool) -> Self {
        DiagLog {
            path,
            metadata_only,
            events: VecDeque::new(),
            total_bytes: 0,
            dropped: 0,
            started_millis: now_millis(),
        }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Record an event, enforcing the bounded buffer.
    pub fn record(&mut self, kind: &str, detail: &str) {
        let detail = if self.metadata_only {
            // Metadata-only mode: keep counts, drop content.
            let digits: String = detail.chars().filter(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                "<metadata-only>".to_string()
            } else {
                format!("<metadata-only len={}>", detail.len())
            }
        } else {
            redact(detail)
        };
        while self.events.len() >= MAX_EVENTS || self.total_bytes + detail.len() > MAX_BYTES {
            if let Some(ev) = self.events.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(ev.detail.len());
                self.dropped += 1;
            } else {
                break;
            }
        }
        self.total_bytes += detail.len();
        self.events.push_back(Event {
            t_millis: now_millis().saturating_sub(self.started_millis),
            kind: kind.to_string(),
            detail,
        });
    }

    /// Record a PTY chunk with a redacted content preview.
    pub fn record_pty(&mut self, direction: &str, bytes: &[u8]) {
        if self.metadata_only {
            self.record(direction, &format!("{} bytes", bytes.len()));
            return;
        }
        let n = bytes.len().min(PREVIEW_BYTES);
        let preview = String::from_utf8_lossy(&bytes[..n]).to_string();
        let escaped: String = preview
            .chars()
            .map(|c| match c {
                '\x1b' => "\\e".to_string(),
                '\n' => "\\n".to_string(),
                '\r' => "\\r".to_string(),
                c if (c as u32) < 0x20 => format!("\\x{:02x}", c as u32),
                c => c.to_string(),
            })
            .collect();
        self.record(
            direction,
            &format!(
                "{} bytes: {}{}",
                bytes.len(),
                escaped,
                if bytes.len() > n { "..." } else { "" }
            ),
        );
    }

    /// Flush the ring buffer to the log file (append mode).
    pub fn flush(&self) -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(f, "# koga diagnostic log (Phase VII)")?;
        writeln!(
            f,
            "# warning: may contain sensitive data; review before sharing"
        )?;
        for ev in &self.events {
            writeln!(f, "{} {} {}", ev.t_millis, ev.kind, ev.detail)?;
        }
        if self.dropped > 0 {
            writeln!(
                f,
                "# {} oldest events dropped (bounded buffer)",
                self.dropped
            )?;
        }
        Ok(())
    }

    /// Write an on-demand snapshot: recent events plus caller-provided
    /// terminal state. Returns the snapshot path.
    pub fn write_snapshot(
        &self,
        state_json: &str,
        extra: &str,
    ) -> std::io::Result<std::path::PathBuf> {
        let ts = now_millis();
        let snap_path = self.path.with_extension(format!("snapshot-{ts}.json"));
        let mut f = std::fs::File::create(&snap_path)?;
        writeln!(f, "{{")?;
        writeln!(f, "  \"kind\": \"koga-diagnostic-snapshot\",")?;
        writeln!(
            f,
            "  \"warning\": \"may contain sensitive data; review before sharing\","
        )?;
        writeln!(f, "  \"extra\": {},", json_string(extra))?;
        writeln!(f, "  \"recent_events\": [")?;
        let mut first = true;
        for ev in self
            .events
            .iter()
            .rev()
            .take(200)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            if !first {
                writeln!(f, ",")?;
            }
            first = false;
            write!(
                f,
                "    {{\"t\": {}, \"kind\": {}, \"detail\": {}}}",
                ev.t_millis,
                json_string(&ev.kind),
                json_string(&ev.detail)
            )?;
        }
        writeln!(f, "\n  ],")?;
        writeln!(f, "  \"terminal_state\": {}", state_json.trim_end())?;
        writeln!(f, "}}")?;
        Ok(snap_path)
    }
}

impl DiagSink for DiagLog {
    fn event(&mut self, kind: &str, detail: &str) {
        self.record(kind, detail);
    }
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_is_bounded() {
        let mut log = DiagLog::new("/tmp/x.diag".into(), false);
        for i in 0..10000 {
            log.record("test", &format!("event {i}"));
        }
        assert!(log.events.len() <= MAX_EVENTS);
        assert!(log.dropped > 0);
    }

    #[test]
    fn redaction_masks_tokens() {
        let out = redact("key=AKIAIOSFODNN7EXAMPLE and ghp_abcdefghijklmnop");
        assert!(!out.contains("IOSFODNN7EXAMPLE"));
        assert!(!out.contains("abcdefghijklmnop"));
        assert!(out.contains("AKIA"));
    }

    #[test]
    fn metadata_only_drops_content() {
        let mut log = DiagLog::new("/tmp/x.diag".into(), true);
        log.record_pty("pty-out", b"secret password=hunter2");
        let detail = &log.events.back().unwrap().detail;
        assert!(!detail.contains("hunter2"));
    }
}
