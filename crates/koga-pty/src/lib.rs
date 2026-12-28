//! # koga-pty
//!
//! Child process + PTY lifecycle, cross-platform via `portable-pty`
//! (POSIX PTY on Unix, ConPTY on Windows — see docs/adr/0002).
//!
//! Lifecycle guarantees:
//! - Dropping `PtySession` kills the child if it is still running
//!   (no zombie processes after tab/window close).
//! - `resize` forwards the new size to the kernel (SIGWINCH on Unix).
//! - Environment is explicit: TERM/COLORTERM are set by koga, everything
//!   else is inherited unless overridden.

use std::io::{Read, Write};
use std::path::PathBuf;

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

/// Exit status of the child, copied out of the PTY layer's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionExit {
    pub code: u32,
    pub success: bool,
}

/// Options for spawning a shell in a PTY.
#[derive(Clone, Debug)]
pub struct SpawnOptions {
    /// Command argv. `None` uses the platform default shell
    /// ($SHELL on Unix, ComSpec/PowerShell on Windows).
    pub command: Option<Vec<String>>,
    pub cwd: Option<PathBuf>,
    pub cols: u16,
    pub rows: u16,
    /// Extra environment variables (on top of the inherited environment).
    pub env: Vec<(String, String)>,
    /// TERM value to advertise. Must match the terminfo koga installs.
    pub term: String,
}

impl Default for SpawnOptions {
    fn default() -> Self {
        SpawnOptions {
            command: None,
            cwd: None,
            cols: 80,
            rows: 24,
            env: Vec::new(),
            term: "koga".to_string(),
        }
    }
}

/// A running shell attached to a PTY.
pub struct PtySession {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
    exited: Option<SessionExit>,
}

#[derive(Debug)]
pub enum PtyError {
    Spawn(String),
    Io(std::io::Error),
}

impl std::fmt::Display for PtyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PtyError::Spawn(e) => write!(f, "failed to spawn child: {e}"),
            PtyError::Io(e) => write!(f, "pty I/O error: {e}"),
        }
    }
}

impl std::error::Error for PtyError {}

impl From<std::io::Error> for PtyError {
    fn from(e: std::io::Error) -> Self {
        PtyError::Io(e)
    }
}

impl PtySession {
    /// Spawn the child in a new PTY of the given size.
    pub fn spawn(opts: &SpawnOptions) -> Result<PtySession, PtyError> {
        let pty_system = native_pty_system();
        let size = PtySize {
            rows: opts.rows.max(1),
            cols: opts.cols.max(2),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = pty_system
            .openpty(size)
            .map_err(|e| PtyError::Spawn(e.to_string()))?;

        let mut cmd = match &opts.command {
            Some(argv) if !argv.is_empty() => {
                let mut c = CommandBuilder::new(&argv[0]);
                for a in &argv[1..] {
                    c.arg(a);
                }
                c
            }
            _ => CommandBuilder::new_default_prog(),
        };
        if let Some(cwd) = &opts.cwd {
            cmd.cwd(cwd);
        }
        // koga-controlled environment. TERM must match installed terminfo.
        cmd.env("TERM", &opts.term);
        cmd.env("COLORTERM", "truecolor");
        if std::env::var_os("LANG").is_none() {
            cmd.env("LANG", "C.UTF-8");
        }
        for (k, v) in &opts.env {
            cmd.env(k, v);
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| PtyError::Spawn(e.to_string()))?;
        // The slave side is no longer needed in the parent; dropping it
        // ensures EOF propagates when the child exits.
        drop(pair.slave);

        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| PtyError::Spawn(e.to_string()))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| PtyError::Spawn(e.to_string()))?;

        Ok(PtySession {
            master: pair.master,
            child,
            reader,
            writer,
            exited: None,
        })
    }

    /// Forward a new size to the kernel (sends SIGWINCH on Unix).
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), PtyError> {
        self.master
            .resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(2),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| PtyError::Spawn(e.to_string()))
    }

    /// Read end of the PTY (child's stdout/stderr).
    pub fn reader(&mut self) -> &mut dyn Read {
        &mut *self.reader
    }

    /// Write end of the PTY (goes to the child's stdin).
    pub fn writer(&mut self) -> &mut dyn Write {
        &mut *self.writer
    }

    /// Take the reader out (e.g. to move it to an I/O thread).
    pub fn take_reader(&mut self) -> Box<dyn Read + Send> {
        std::mem::replace(&mut self.reader, Box::new(std::io::empty()))
    }

    /// Take the writer out.
    pub fn take_writer(&mut self) -> Box<dyn Write + Send> {
        std::mem::replace(&mut self.writer, Box::new(std::io::sink()))
    }

    /// Non-blocking exit status check.
    pub fn try_wait(&mut self) -> Result<Option<SessionExit>, PtyError> {
        if let Some(status) = self.exited {
            return Ok(Some(status));
        }
        match self.child.try_wait() {
            Ok(Some(status)) => {
                let exit = SessionExit {
                    code: status.exit_code(),
                    success: status.success(),
                };
                self.exited = Some(exit);
                Ok(Some(exit))
            }
            Ok(None) => Ok(None),
            Err(e) => Err(PtyError::Io(e)),
        }
    }

    /// Blocking wait for the child to exit.
    pub fn wait(&mut self) -> Result<SessionExit, PtyError> {
        if let Some(status) = self.exited {
            return Ok(status);
        }
        let status = self.child.wait().map_err(PtyError::Io)?;
        let exit = SessionExit {
            code: status.exit_code(),
            success: status.success(),
        };
        self.exited = Some(exit);
        Ok(exit)
    }

    /// Kill the child if it is still running.
    pub fn kill(&mut self) {
        if self.exited.is_none() {
            let _ = self.child.kill();
        }
    }

    /// True if the child has exited.
    pub fn has_exited(&mut self) -> bool {
        matches!(self.try_wait(), Ok(Some(_)))
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        // No zombies: kill the child when the session is dropped.
        self.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::{Duration, Instant};

    fn read_all_with_timeout(reader: &mut dyn Read, timeout: Duration) -> Vec<u8> {
        // The master fd is blocking; read in a thread and join with timeout
        // semantics approximated by polling try_wait in the caller.
        let mut buf = Vec::new();
        let start = Instant::now();
        let mut chunk = [0u8; 4096];
        while start.elapsed() < timeout {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(_) => break,
            }
        }
        buf
    }

    #[test]
    #[cfg(unix)]
    fn spawn_shell_and_capture_output() {
        let opts = SpawnOptions {
            command: Some(vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "printf 'hello-pty'".to_string(),
            ]),
            ..Default::default()
        };
        let mut session = PtySession::spawn(&opts).expect("spawn");
        let mut reader = session.take_reader();
        let status = session.wait().expect("wait");
        assert!(status.success, "exit status: {status:?}");
        let mut output = Vec::new();
        reader
            .read_to_end(&mut output)
            .expect("read master after exit");
        let text = String::from_utf8_lossy(&output);
        assert!(text.contains("hello-pty"), "output was: {text:?}");
    }

    #[test]
    #[cfg(unix)]
    fn term_and_colorterm_are_set() {
        let opts = SpawnOptions {
            command: Some(vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "printf '%s|%s' \"$TERM\" \"$COLORTERM\"".to_string(),
            ]),
            ..Default::default()
        };
        let mut session = PtySession::spawn(&opts).expect("spawn");
        let mut reader = session.take_reader();
        session.wait().expect("wait");
        let mut output = Vec::new();
        reader.read_to_end(&mut output).expect("read");
        let text = String::from_utf8_lossy(&output);
        assert!(text.contains("koga|truecolor"), "env was: {text:?}");
    }

    #[test]
    #[cfg(unix)]
    fn write_to_child_stdin() {
        let opts = SpawnOptions {
            command: Some(vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "read line; printf 'got:%s' \"$line\"".to_string(),
            ]),
            ..Default::default()
        };
        let mut session = PtySession::spawn(&opts).expect("spawn");
        let mut reader = session.take_reader();
        let mut writer = session.take_writer();
        writer.write_all(b"ping\n").expect("write");
        writer.flush().expect("flush");
        drop(writer); // EOF so `read` returns
        session.wait().expect("wait");
        let mut output = Vec::new();
        reader.read_to_end(&mut output).expect("read");
        let text = String::from_utf8_lossy(&output);
        assert!(text.contains("got:ping"), "output was: {text:?}");
    }

    #[test]
    #[cfg(unix)]
    fn resize_does_not_error() {
        let opts = SpawnOptions {
            command: Some(vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "sleep 0.2".to_string(),
            ]),
            ..Default::default()
        };
        let session = PtySession::spawn(&opts).expect("spawn");
        session.resize(120, 40).expect("resize");
        session.resize(80, 24).expect("resize back");
    }

    #[test]
    #[cfg(unix)]
    fn failed_spawn_is_an_error_not_a_panic() {
        let opts = SpawnOptions {
            command: Some(vec!["/nonexistent/koga-shell".to_string()]),
            ..Default::default()
        };
        assert!(PtySession::spawn(&opts).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn drop_kills_running_child() {
        let opts = SpawnOptions {
            command: Some(vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "sleep 30".to_string(),
            ]),
            ..Default::default()
        };
        {
            let session = PtySession::spawn(&opts).expect("spawn");
            drop(session); // must not leave a zombie or hang
        }
        // If drop hung or panicked we would not reach here.
    }

    #[test]
    fn read_all_with_timeout_helper_smoke() {
        let mut empty: &[u8] = b"";
        let out = read_all_with_timeout(&mut empty, Duration::from_millis(10));
        assert!(out.is_empty());
    }
}
