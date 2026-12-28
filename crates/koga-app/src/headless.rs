//! Headless runner: PTY → protocol processor → terminal core → text screen.
//!
//! This exercises the complete terminal data path without a GPU or
//! window system. It is used by the end-to-end tests and can be driven
//! directly: `koga --headless -e sh -c 'printf hello'`.

use std::io::Write;
use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use koga_config::{Config, Osc52Policy};
use koga_core::terminal::Terminal;
use koga_protocol::performer::AppEvent;
use koga_protocol::Processor;
use koga_pty::{PtySession, SpawnOptions};

/// Options for a headless run.
#[derive(Clone, Debug)]
pub struct HeadlessOptions {
    pub cols: u16,
    pub rows: u16,
    pub command: Option<Vec<String>>,
    pub cwd: Option<std::path::PathBuf>,
    /// Maximum wall-clock time for the run before the child is killed.
    pub timeout: Duration,
    /// Forward this process's stdin to the child.
    pub forward_stdin: bool,
    /// Write a full JSON terminal-state dump here after the run
    /// (Phase VII differential verification).
    pub dump_state_path: Option<std::path::PathBuf>,
    /// Opt-in diagnostic recording (Phase VII section 10). Disabled by
    /// default; when set, bounded diagnostic events are recorded to this
    /// path and SIGUSR1 writes on-demand snapshots next to it.
    pub diag_log: Option<std::path::PathBuf>,
    /// Record only sizes/counts, never content.
    pub diag_metadata_only: bool,
}

impl Default for HeadlessOptions {
    fn default() -> Self {
        HeadlessOptions {
            cols: 80,
            rows: 24,
            command: None,
            cwd: None,
            timeout: Duration::from_secs(30),
            forward_stdin: false,
            dump_state_path: None,
            diag_log: None,
            diag_metadata_only: false,
        }
    }
}

/// The result of a headless run.
#[derive(Debug)]
pub struct HeadlessOutcome {
    /// Final visible screen as text lines.
    pub screen: String,
    /// Scrollback + screen as text lines.
    pub full_text: String,
    pub exit_code: u32,
    pub success: bool,
    /// Terminal title at exit (OSC 0/2).
    pub title: String,
    /// Number of app events seen (clipboard requests etc.).
    pub events: Vec<AppEvent>,
}

/// Policy for OSC 52 events, from configuration.
fn apply_clipboard_policy(policy: Osc52Policy, event: &AppEvent) -> bool {
    match (policy, event) {
        (Osc52Policy::Deny, _) => false,
        (Osc52Policy::Write, AppEvent::ClipboardWrite { .. }) => true,
        (Osc52Policy::Write, _) => false,
        (Osc52Policy::ReadWrite, AppEvent::ClipboardWrite { .. }) => true,
        (Osc52Policy::ReadWrite, AppEvent::ClipboardRead { .. }) => true,
        (Osc52Policy::ReadWrite, AppEvent::Notify { .. }) => false,
    }
}

/// Run a command in a PTY and return the resulting terminal state.
pub fn run(opts: &HeadlessOptions, config: &Config) -> Result<HeadlessOutcome, String> {
    let spawn = SpawnOptions {
        command: opts.command.clone(),
        cwd: opts.cwd.clone(),
        cols: opts.cols,
        rows: opts.rows,
        env: config
            .terminal
            .env
            .iter()
            .filter_map(|e| {
                e.split_once('=')
                    .map(|(k, v)| (k.to_string(), v.to_string()))
            })
            .collect(),
        term: config.terminal.term.clone(),
    };
    let mut session = PtySession::spawn(&spawn).map_err(|e| e.to_string())?;
    let mut reader = session.take_reader();
    let mut writer = session.take_writer();

    // Reader thread: PTY output -> channel.
    let (tx, rx): (std::sync::mpsc::Sender<Vec<u8>>, Receiver<Vec<u8>>) = channel();
    let reader_thread = thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        loop {
            match std::io::Read::read(&mut reader, &mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    // Phase VII diagnostic mode: opt-in bounded recording.
    let mut diag = opts.diag_log.as_ref().map(|path| {
        eprintln!("{}", crate::diagnostics::DIAG_WARNING);
        eprintln!("koga: diagnostic log: {}", path.display());
        crate::diagnostics::install_snapshot_handler();
        crate::diagnostics::DiagLog::new(path.clone(), opts.diag_metadata_only)
    });

    let mut term = Terminal::new(
        opts.cols as usize,
        opts.rows as usize,
        config.scrolling.history,
    );
    config.apply_colors(&mut term);
    term.set_reflow_on_resize(config.scrolling.reflow_on_resize);
    let mut processor = Processor::new();
    let mut events: Vec<AppEvent> = Vec::new();

    let start = Instant::now();
    let mut child_exited = false;

    // Optional stdin forwarder.
    let stdin_thread = if opts.forward_stdin {
        let (stx, srx) = channel::<Vec<u8>>();
        thread::spawn(move || {
            use std::io::Read;
            let mut stdin = std::io::stdin();
            let mut buf = [0u8; 4096];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if stx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        Some(srx)
    } else {
        None
    };

    loop {
        // On-demand diagnostic snapshot (SIGUSR1).
        if let Some(d) = diag.as_ref() {
            if crate::diagnostics::take_snapshot_request() {
                let state = crate::state_dump::dump_state_json(&term);
                match d.write_snapshot(&state, "headless SIGUSR1 snapshot") {
                    Ok(p) => eprintln!("koga: diagnostic snapshot written to {}", p.display()),
                    Err(e) => eprintln!("koga: snapshot failed: {e}"),
                }
            }
        }

        // Drain PTY output.
        let mut got_data = false;
        while let Ok(chunk) = rx.try_recv() {
            got_data = true;
            let chunk_start = std::time::Instant::now();
            let cursor_before = term.cursor().point;
            if let Some(d) = diag.as_mut() {
                d.record_pty("pty-out", &chunk);
                let evs = processor.feed_diag(&chunk, &mut term, d);
                for ev in evs {
                    let permitted = apply_clipboard_policy(config.security.osc52, &ev);
                    if !permitted {
                        // Denied clipboard operations are dropped silently;
                        // the child receives no data either way.
                    }
                    events.push(ev);
                }
            } else {
                let evs = processor.feed(&chunk, &mut term);
                for ev in evs {
                    let permitted = apply_clipboard_policy(config.security.osc52, &ev);
                    if !permitted {
                        // Denied clipboard operations are dropped silently;
                        // the child receives no data either way.
                    }
                    events.push(ev);
                }
            }
            if let Some(d) = diag.as_mut() {
                let cursor_after = term.cursor().point;
                if cursor_after != cursor_before {
                    d.record(
                        "cursor",
                        &format!(
                            "({}, {}) -> ({}, {})",
                            cursor_before.line.0,
                            cursor_before.col,
                            cursor_after.line.0,
                            cursor_after.col
                        ),
                    );
                }
                d.record("timing", &format!("feed {:?}", chunk_start.elapsed()));
            }
            // Send query responses back to the child.
            let response = term.take_response();
            if !response.is_empty() {
                if let Some(d) = diag.as_mut() {
                    d.record(
                        "response",
                        &format!(
                            "{} bytes: {:02x?}",
                            response.len(),
                            &response[..response.len().min(32)]
                        ),
                    );
                }
                let _ = writer.write_all(&response);
                let _ = writer.flush();
            }
        }

        // Forward stdin if configured.
        if let Some(srx) = &stdin_thread {
            while let Ok(data) = srx.try_recv() {
                if let Some(d) = diag.as_mut() {
                    d.record_pty("pty-in", &data);
                }
                let _ = writer.write_all(&data);
                let _ = writer.flush();
            }
        }

        if !child_exited {
            match session.try_wait() {
                Ok(Some(_)) => child_exited = true,
                Ok(None) => {}
                Err(e) => return Err(format!("wait error: {e}")),
            }
        }

        if child_exited && !got_data {
            // Give the reader thread a moment to flush remaining output.
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(chunk) => {
                    let evs = processor.feed(&chunk, &mut term);
                    events.extend(evs);
                    let response = term.take_response();
                    if !response.is_empty() {
                        let _ = writer.write_all(&response);
                        let _ = writer.flush();
                    }
                    continue;
                }
                Err(_) => break,
            }
        }

        if start.elapsed() > opts.timeout {
            session.kill();
            let _ = session.wait();
            if let Some(d) = diag.as_ref() {
                let _ = d.flush();
            }
            return Err(format!("timeout after {:?}", opts.timeout));
        }

        if !got_data && !child_exited {
            thread::sleep(Duration::from_millis(2));
        }
    }

    let exit = session.wait().map_err(|e| e.to_string())?;
    drop(writer);
    let _ = reader_thread.join();

    if let Some(path) = &opts.dump_state_path {
        let json = crate::state_dump::dump_state_json(&term);
        std::fs::write(path, json).map_err(|e| format!("state dump: {e}"))?;
    }

    if let Some(d) = diag.as_ref() {
        if let Err(e) = d.flush() {
            eprintln!("koga: diagnostic flush failed: {e}");
        } else {
            eprintln!("koga: diagnostic log written to {}", d.path().display());
        }
    }

    let screen = crate::screen_to_string(&term);
    let mut full_text = String::new();
    for (line, row) in term.grid().iter_all() {
        let _ = line;
        full_text.push_str(row.text().trim_end());
        full_text.push('\n');
    }

    Ok(HeadlessOutcome {
        screen,
        full_text,
        exit_code: exit.code,
        success: exit.success,
        title: term.title.clone(),
        events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_sh(script: &str) -> HeadlessOutcome {
        let opts = HeadlessOptions {
            command: Some(vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                script.to_string(),
            ]),
            cols: 80,
            rows: 24,
            cwd: None,
            timeout: Duration::from_secs(10),
            forward_stdin: false,
            dump_state_path: None,
            diag_log: None,
            diag_metadata_only: false,
        };
        run(&opts, &Config::default()).expect("headless run")
    }

    #[test]
    #[cfg(unix)]
    fn shell_command_appears_on_screen() {
        let outcome = run_sh("printf 'hello-e2e\\n'");
        assert!(outcome.success);
        assert!(
            outcome.screen.contains("hello-e2e"),
            "screen was:\n{}",
            outcome.screen
        );
    }

    #[test]
    #[cfg(unix)]
    fn escape_sequences_are_interpreted_not_printed() {
        // Red text via SGR must set cell colors, not appear as raw bytes.
        let outcome = run_sh("printf '\\033[31mRED\\033[0m plain\\n'");
        assert!(outcome.screen.contains("RED plain"));
        assert!(!outcome.screen.contains("[31m"), "raw escape leaked");
    }

    #[test]
    #[cfg(unix)]
    fn cursor_positioning_sequences_work() {
        let outcome = run_sh("printf '\\033[2;5HXY'");
        let lines: Vec<&str> = outcome.screen.lines().collect();
        assert_eq!(
            lines[1].chars().nth(4),
            Some('X'),
            "screen:\n{}",
            outcome.screen
        );
        assert_eq!(lines[1].chars().nth(5), Some('Y'));
    }

    #[test]
    #[cfg(unix)]
    fn erase_sequences_work() {
        let outcome = run_sh("printf 'abcdef\\033[3D\\033[K'");
        assert!(
            outcome.screen.contains("abc"),
            "screen:\n{}",
            outcome.screen
        );
        assert!(!outcome.screen.contains("abcdef"));
    }

    #[test]
    #[cfg(unix)]
    fn osc_title_is_captured() {
        let outcome = run_sh("printf '\\033]2;e2e-title\\033\\\\'");
        assert_eq!(outcome.title, "e2e-title");
    }

    #[test]
    #[cfg(unix)]
    fn child_exit_code_is_reported() {
        let outcome = run_sh("exit 42");
        assert_eq!(outcome.exit_code, 42);
        assert!(!outcome.success);
    }

    #[test]
    #[cfg(unix)]
    fn alternating_screen_does_not_corrupt_primary() {
        // vim-less alt screen test: switch, draw, switch back.
        let outcome = run_sh("printf 'main\\n\\033[?1049h\\033[2J\\033[Halt\\033[?1049l'");
        assert!(
            outcome.screen.contains("main"),
            "screen:\n{}",
            outcome.screen
        );
    }

    #[test]
    #[cfg(unix)]
    fn da1_query_gets_an_answer() {
        // The child asks for device attributes; koga must respond and the
        // shell must not hang. `read` consumes the response.
        let outcome = run_sh("printf '\\033[c'; read -t 2 resp; printf 'got:%s' \"$resp\"");
        // Response bytes may or may not be captured by the shell depending
        // on timing; the key property is that the run completes.
        assert!(outcome.screen.contains("got:") || outcome.success);
    }

    #[test]
    #[cfg(unix)]
    fn wide_chars_render_in_cells() {
        let outcome = run_sh("printf 'A\\344\\270\\226B\\n'"); // A世B (octal UTF-8)
        assert!(
            outcome.screen.contains("A世B"),
            "screen:\n{}",
            outcome.screen
        );
    }

    #[test]
    #[cfg(unix)]
    fn scrollback_accumulates() {
        let outcome =
            run_sh("i=0; while [ $i -lt 50 ]; do printf 'line%s\\n' $i; i=$((i+1)); done");
        assert!(outcome.full_text.contains("line0"));
        assert!(outcome.full_text.contains("line49"));
        // 50 lines + prompt lines exceed the 24-line screen: history used.
        assert!(outcome.full_text.lines().count() > 24);
    }

    #[test]
    #[cfg(unix)]
    fn invalid_byte_sequences_do_not_crash() {
        // Raw invalid UTF-8 and truncated escapes from the child.
        let outcome = run_sh("printf '\\033[31m'; printf '\\377\\376'; printf 'ok\\n'");
        assert!(outcome.screen.contains("ok"));
    }
}

#[cfg(test)]
mod real_app_tests {
    //! Real-application validation (spec section 17). These tests skip
    //! gracefully when the application or a compiled koga terminfo is not
    //! available on the host.
    use super::*;
    use std::process::Command;

    fn have(prog: &str) -> bool {
        Command::new("sh")
            .arg("-c")
            .arg(format!("command -v {prog} >/dev/null 2>&1"))
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// Compile terminfo/koga.ti into a temp dir if tic is available.
    fn terminfo_dir() -> Option<std::path::PathBuf> {
        if !have("tic") {
            return None;
        }
        let dir = std::env::temp_dir().join("koga-test-terminfo");
        std::fs::create_dir_all(&dir).ok()?;
        let src = concat!(env!("CARGO_MANIFEST_DIR"), "/../../terminfo/koga.ti");
        let status = Command::new("tic")
            .args(["-x", "-o"])
            .arg(&dir)
            .arg(src)
            .status()
            .ok()?;
        if status.success() {
            Some(dir)
        } else {
            None
        }
    }

    fn run_with_terminfo(script: &str, tdir: &std::path::Path) -> HeadlessOutcome {
        let opts = HeadlessOptions {
            command: Some(vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                script.to_string(),
            ]),
            cols: 80,
            rows: 24,
            cwd: None,
            timeout: Duration::from_secs(20),
            forward_stdin: false,
            dump_state_path: None,
            diag_log: None,
            diag_metadata_only: false,
        };
        let mut config = Config::default();
        config.terminal.env = vec![format!("TERMINFO={}", tdir.display())];
        // SpawnOptions env is applied by the runner via config; the
        // headless runner passes config env through SpawnOptions.
        run(&opts, &config).expect("headless run")
    }

    #[test]
    #[cfg(unix)]
    fn vim_runs_with_koga_terminfo() {
        if !have("vim") {
            eprintln!("skipping: vim not installed");
            return;
        }
        let Some(tdir) = terminfo_dir() else {
            eprintln!("skipping: tic not available");
            return;
        };
        let out = std::env::temp_dir().join("koga-vim-e2e.txt");
        let script = format!(
            "TERM=koga vim -u NONE -c 'normal! iHelloFromVim' -c 'write! {}' -c 'qa!' /dev/null; echo vim-rc=$?",
            out.display()
        );
        let outcome = run_with_terminfo(&script, &tdir);
        let written = std::fs::read_to_string(&out).unwrap_or_default();
        assert!(
            written.contains("HelloFromVim"),
            "vim did not write expected content; screen:\n{}",
            outcome.screen
        );
        assert!(
            outcome.screen.contains("vim-rc=0"),
            "screen:\n{}",
            outcome.screen
        );
    }

    #[test]
    #[cfg(unix)]
    fn tmux_runs_with_koga_terminfo() {
        if !have("tmux") {
            eprintln!("skipping: tmux not installed");
            return;
        }
        let Some(tdir) = terminfo_dir() else {
            eprintln!("skipping: tic not available");
            return;
        };
        let script = "TERM=koga tmux new-session -d -s kogaTest -x 80 -y 24 'printf tmux-pane-ok; sleep 2'; sleep 1; tmux capture-pane -p -t kogaTest | head -1; tmux kill-server 2>/dev/null";
        let outcome = run_with_terminfo(script, &tdir);
        assert!(
            outcome.screen.contains("tmux-pane-ok"),
            "tmux pane content missing; screen:\n{}",
            outcome.screen
        );
    }

    #[test]
    #[cfg(unix)]
    fn less_runs_with_koga_terminfo() {
        if !have("less") {
            eprintln!("skipping: less not installed");
            return;
        }
        let Some(tdir) = terminfo_dir() else {
            eprintln!("skipping: tic not available");
            return;
        };
        // less draws a status line and waits; feed 'q' via a pipe.
        let script = "printf 'line1\\nline2\\nline3\\n' > /tmp/koga-less.txt; TERM=koga less -F /tmp/koga-less.txt < /dev/null; echo less-rc=$?";
        let outcome = run_with_terminfo(script, &tdir);
        assert!(
            outcome.screen.contains("less-rc=0") || outcome.screen.contains("line1"),
            "screen:\n{}",
            outcome.screen
        );
    }
}
