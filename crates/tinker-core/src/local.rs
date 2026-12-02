//! Minimal local PHP worker: spawn `php -r <loader>`, boot, run one snippet, collect events.
//!
//! Just enough for tests and early wiring; the real transports and warm pool replace it.

use crate::php::{LOADER, runner_script};
use crate::protocol::{self, Config, Done, ErrorEvent, Event, Line, Ready, Request};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum WorkerError {
    Io(std::io::Error),
    Timeout,
    /// PHP reported an error while booting the project.
    Boot(Box<ErrorEvent>),
    /// PHP exited before sending the expected event.
    Exited {
        stderr: String,
        raw: String,
    },
}

impl std::fmt::Display for WorkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "PHP process error: {e}"),
            Self::Timeout => write!(f, "timed out waiting for PHP"),
            Self::Boot(e) => write!(
                f,
                "boot failed: {}: {}",
                e.exception.class, e.exception.message
            ),
            Self::Exited { stderr, raw } => {
                write!(
                    f,
                    "PHP exited unexpectedly: {}{}",
                    stderr.trim(),
                    raw.trim()
                )
            }
        }
    }
}

impl std::error::Error for WorkerError {}

impl From<std::io::Error> for WorkerError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Everything one run produced, in order.
#[derive(Debug, Clone, Default)]
pub struct RunOutput {
    pub events: Vec<Event>,
    /// Unmarked stdout lines (output that bypassed capture).
    pub raw: Vec<String>,
    /// Marked lines that failed to parse.
    pub invalid: Vec<String>,
    pub stderr: String,
}

impl RunOutput {
    pub fn result(&self) -> Option<&protocol::Node> {
        self.events.iter().find_map(|e| match e {
            Event::Result { value } => Some(value),
            _ => None,
        })
    }

    pub fn error(&self) -> Option<&ErrorEvent> {
        self.events.iter().find_map(|e| match e {
            Event::Error(error) => Some(error),
            _ => None,
        })
    }

    pub fn done(&self) -> Option<&Done> {
        self.events.iter().find_map(|e| match e {
            Event::Done(done) => Some(done),
            _ => None,
        })
    }

    pub fn dumps(&self) -> Vec<&protocol::Dump> {
        self.events
            .iter()
            .filter_map(|e| match e {
                Event::Dump(dump) => Some(dump),
                _ => None,
            })
            .collect()
    }

    pub fn queries(&self) -> Vec<&protocol::Query> {
        self.events
            .iter()
            .filter_map(|e| match e {
                Event::Query(query) => Some(query),
                _ => None,
            })
            .collect()
    }

    /// All captured output joined.
    pub fn output(&self) -> String {
        self.events
            .iter()
            .filter_map(|e| match e {
                Event::Output { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
}

/// A booted (or booting) PHP process waiting for code.
pub struct LocalWorker {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<Line>,
    stderr: Option<JoinHandle<String>>,
    stderr_text: String,
}

impl LocalWorker {
    /// Starts PHP and sends the runner and config. Call [`Self::wait_ready`] next.
    pub fn spawn(php: &Path, config: &Config) -> Result<Self, WorkerError> {
        let mut command = Command::new(php);
        command
            .args(["-d", "display_errors=stderr", "-r", LOADER])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // A missing project is reported by the runner as a boot error, not a spawn failure.
        if let Some(project) = config.project.as_deref().filter(|p| Path::new(p).is_dir()) {
            command.current_dir(project);
        }
        let mut child = command.spawn()?;

        let mut stdin = child.stdin.take().expect("piped stdin");
        stdin.write_all(&protocol::frame(runner_script().as_bytes()))?;
        send(&mut stdin, &Request::Config(config.clone()))?;

        let stdout = child.stdout.take().expect("piped stdout");
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            while matches!(reader.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
                if tx
                    .send(protocol::parse_line(&String::from_utf8_lossy(&buf)))
                    .is_err()
                {
                    break;
                }
                buf.clear();
            }
        });

        let mut err_pipe = child.stderr.take().expect("piped stderr");
        let stderr = thread::spawn(move || {
            let mut text = String::new();
            let _ = err_pipe.read_to_string(&mut text);
            text
        });

        Ok(Self {
            child,
            stdin,
            lines,
            stderr: Some(stderr),
            stderr_text: String::new(),
        })
    }

    /// Waits for the `ready` event.
    pub fn wait_ready(&mut self, timeout: Duration) -> Result<Ready, WorkerError> {
        let mut out = RunOutput::default();
        let found = self.collect(&mut out, timeout, |e| {
            matches!(e, Event::Ready(_) | Event::Error(_))
        })?;
        match found {
            Some(Event::Ready(ready)) => Ok(ready),
            Some(Event::Error(error)) => Err(WorkerError::Boot(Box::new(error))),
            _ => Err(self.exited(&out)),
        }
    }

    /// Sends `code` and collects events until `done` (or PHP exits).
    pub fn run(mut self, code: &str, timeout: Duration) -> Result<RunOutput, WorkerError> {
        send(
            &mut self.stdin,
            &Request::Run {
                code: code.to_owned(),
            },
        )?;
        let mut out = RunOutput::default();
        let done = self.collect(&mut out, timeout, |e| matches!(e, Event::Done(_)))?;
        let _ = self.child.wait();
        if let Some(handle) = self.stderr.take() {
            self.stderr_text = handle.join().unwrap_or_default();
        }
        out.stderr = self.stderr_text();
        if done.is_none() && out.events.is_empty() {
            return Err(self.exited(&out));
        }
        Ok(out)
    }

    /// Reads lines into `out` until `stop` matches (returned) or stdout closes (`None`).
    fn collect(
        &mut self,
        out: &mut RunOutput,
        timeout: Duration,
        stop: impl Fn(&Event) -> bool,
    ) -> Result<Option<Event>, WorkerError> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(Line::Event(event)) => {
                    let matched = stop(&event);
                    out.events.push((*event).clone());
                    if matched {
                        return Ok(Some(*event));
                    }
                }
                Ok(Line::Raw(line)) => out.raw.push(line),
                Ok(Line::Invalid { line, .. }) => out.invalid.push(line),
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
                Err(RecvTimeoutError::Timeout) => {
                    let _ = self.child.kill();
                    return Err(WorkerError::Timeout);
                }
            }
        }
    }

    /// Stderr so far; complete once the process has exited.
    fn stderr_text(&mut self) -> String {
        if let Some(handle) = self.stderr.take_if(|h| h.is_finished()) {
            self.stderr_text = handle.join().unwrap_or_default();
        }
        self.stderr_text.clone()
    }

    fn exited(&mut self, out: &RunOutput) -> WorkerError {
        let _ = self.child.wait();
        if let Some(handle) = self.stderr.take() {
            self.stderr_text = handle.join().unwrap_or_default();
        }
        WorkerError::Exited {
            stderr: self.stderr_text(),
            raw: out.raw.join("\n"),
        }
    }
}

impl Drop for LocalWorker {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn send(stdin: &mut ChildStdin, request: &Request) -> std::io::Result<()> {
    let json = serde_json::to_vec(request).expect("requests always serialise");
    stdin.write_all(&protocol::frame(&json))?;
    stdin.flush()
}

/// Boots, runs `code` once and returns `ready` plus the run's events.
pub fn run_once(
    php: &Path,
    config: &Config,
    code: &str,
    timeout: Duration,
) -> Result<(Ready, RunOutput), WorkerError> {
    let mut worker = LocalWorker::spawn(php, config)?;
    let ready = worker.wait_ready(timeout)?;
    let output = worker.run(code, timeout)?;
    Ok((ready, output))
}
