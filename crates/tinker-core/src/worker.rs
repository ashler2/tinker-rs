//! One PHP process speaking the runner protocol: spawn, boot (`ready`), run one snippet, exit.
//!
//! [`Worker`] works with any [`Command`] (local, `docker exec`, `ssh`); see [`crate::transport`].
//! Stdin is written on its own thread so a slow or stalled target never blocks the caller, stdout
//! is parsed on another, and stderr is collected separately (PHP's fatal text goes there).

use crate::php::{LOADER, runner_script};
use crate::protocol::{self, Config, Done, ErrorEvent, Event, Line, Ready, Request};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Exit code of the loader when stdin ends before the runner frame (see `php/loader.txt`).
pub const NO_RUNNER_EXIT: i32 = 70;

#[derive(Debug)]
pub enum WorkerError {
    Io(std::io::Error),
    Timeout,
    /// PHP reported an error while booting the project.
    Boot(Box<ErrorEvent>),
    /// The loader got end-of-input on stdin before the runner frame (exit code [`NO_RUNNER_EXIT`]).
    NoRunner,
    /// PHP exited before sending the expected event.
    Exited {
        /// Exit status as text (`exit status: 0`, a crash code, or `unknown status`).
        status: String,
        stderr: String,
        raw: String,
    },
}

impl std::fmt::Display for WorkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "could not start PHP: {e}"),
            Self::Timeout => write!(f, "timed out waiting for PHP"),
            Self::NoRunner => write!(
                f,
                "PHP got no runner on stdin (exit {NO_RUNNER_EXIT}): the input pipe closed early"
            ),
            Self::Boot(e) => write!(
                f,
                "boot failed: {}: {}",
                e.exception.class, e.exception.message
            ),
            Self::Exited {
                status,
                stderr,
                raw,
            } => {
                write!(
                    f,
                    "PHP exited unexpectedly ({status}): {}{}",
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

    /// Adds one stdout line in arrival order.
    pub fn push(&mut self, line: Line) {
        match line {
            Line::Event(event) => self.events.push(*event),
            Line::Raw(line) => self.raw.push(line),
            Line::Invalid { line, .. } => self.invalid.push(line),
        }
    }
}

/// Kills a worker's process from another thread (cancel).
#[derive(Clone)]
pub struct Killer(Arc<Mutex<Child>>);

impl Killer {
    pub fn kill(&self) {
        if let Ok(mut child) = self.0.lock() {
            let _ = child.kill();
        }
    }
}

/// How [`Worker::run_streaming`] ended.
#[derive(Debug, Clone, PartialEq)]
pub enum RunEnd {
    /// `done` arrived.
    Done(Done),
    /// Stdout closed without `done` (killed, crashed, or `exit` in a shutdown hook).
    Exited,
    /// No `done` within the timeout; the process was killed.
    TimedOut,
}

/// A booted (or booting) PHP process waiting for code. Dropping it before [`Self::run`] closes
/// stdin, which makes the runner exit quietly.
pub struct Worker {
    child: Arc<Mutex<Child>>,
    /// Sends frames after the config to the stdin thread; dropping it closes stdin.
    run_tx: Option<Sender<Vec<u8>>>,
    lines: Receiver<Line>,
    stderr: Option<JoinHandle<()>>,
    /// Filled as PHP writes; complete once the process has exited and the thread is joined.
    stderr_buf: Arc<Mutex<Vec<u8>>>,
    /// Lines that arrived before `ready` that were not events (stray output during boot).
    boot_output: RunOutput,
}

impl Worker {
    /// Starts `command` (which must run `php -r <loader>`) and sends the runner and config.
    /// Call [`Self::wait_ready`] next.
    pub fn spawn(mut command: Command, config: &Config) -> Result<Self, WorkerError> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;

        let mut stdin = child.stdin.take().expect("piped stdin");
        let mut first = protocol::frame(runner_script().as_bytes());
        first.extend(protocol::frame(&encode(&Request::Config(config.clone()))));
        let (run_tx, run_rx) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            if stdin.write_all(&first).and_then(|_| stdin.flush()).is_err() {
                return;
            }
            while let Ok(frame) = run_rx.recv() {
                if stdin.write_all(&frame).and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
            // Dropping stdin here closes it: after the run, or when the worker is discarded.
        });

        let stdout = child.stdout.take().expect("piped stdout");
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                let read = reader.read_until(b'\n', &mut buf);
                // A failed read can still have appended part of a line; pass it on.
                if !buf.is_empty()
                    && tx
                        .send(protocol::parse_line(&String::from_utf8_lossy(&buf)))
                        .is_err()
                {
                    break;
                }
                if !matches!(read, Ok(n) if n > 0) {
                    break;
                }
                buf.clear();
            }
        });

        let mut err_pipe = child.stderr.take().expect("piped stderr");
        let stderr_buf = Arc::new(Mutex::new(Vec::new()));
        let buf = stderr_buf.clone();
        let stderr = thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = err_pipe.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                buf.lock().unwrap().extend_from_slice(&chunk[..n]);
            }
        });

        Ok(Self {
            child: Arc::new(Mutex::new(child)),
            run_tx: Some(run_tx),
            lines,
            stderr: Some(stderr),
            stderr_buf,
            boot_output: RunOutput::default(),
        })
    }

    /// Starts local PHP with only `display_errors=stderr` (tests and the `run` example).
    pub fn spawn_local(php: &Path, config: &Config) -> Result<Self, WorkerError> {
        let mut command = Command::new(php);
        command.args(["-d", "display_errors=stderr", "-r", LOADER]);
        if let Some(project) = config.project.as_deref().filter(|p| Path::new(p).is_dir()) {
            command.current_dir(project);
        }
        Self::spawn(command, config)
    }

    pub fn killer(&self) -> Killer {
        Killer(self.child.clone())
    }

    /// Stray output and unparseable lines seen while booting.
    pub fn boot_output(&self) -> &RunOutput {
        &self.boot_output
    }

    /// Waits for the `ready` event. Kills the process on timeout.
    pub fn wait_ready(&mut self, timeout: Duration) -> Result<Ready, WorkerError> {
        let mut out = std::mem::take(&mut self.boot_output);
        let deadline = Instant::now() + timeout;
        let result = loop {
            match self.next_line(deadline) {
                Ok(Some(Line::Event(event))) => match *event {
                    Event::Ready(ready) => break Ok(ready),
                    Event::Error(error) => {
                        self.reap();
                        break Err(WorkerError::Boot(Box::new(error)));
                    }
                    other => out.events.push(other),
                },
                Ok(Some(line)) => out.push(line),
                Ok(None) => {
                    let status = self.exit_status();
                    if out.events.is_empty()
                        && out.raw.is_empty()
                        && status.and_then(|s| s.code()) == Some(NO_RUNNER_EXIT)
                    {
                        break Err(WorkerError::NoRunner);
                    }
                    break Err(WorkerError::Exited {
                        status: describe(status),
                        stderr: self.stderr_now(),
                        raw: out
                            .raw
                            .iter()
                            .chain(&out.invalid)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("\n"),
                    });
                }
                Err(()) => break Err(WorkerError::Timeout),
            }
        };
        self.boot_output = out;
        result
    }

    /// Sends one more frame after `ready` (introspection requests). False once stdin is closed.
    pub(crate) fn send(&self, request: &Request) -> bool {
        self.run_tx
            .as_ref()
            .is_some_and(|tx| tx.send(protocol::frame(&encode(request))).is_ok())
    }

    /// Sends `code`, passes each stdout line to `on_line`, and returns how it ended plus stderr.
    ///
    /// Returns on `done` without waiting for PHP's shutdown (often 15-20 ms); stderr is then
    /// what was written so far, except after a fatal error, where it waits for the full text.
    pub fn run_streaming(
        mut self,
        code: &str,
        timeout: Duration,
        mut on_line: impl FnMut(Line),
    ) -> (RunEnd, String) {
        let frame = protocol::frame(&encode(&Request::Run {
            code: code.to_owned(),
        }));
        if let Some(tx) = self.run_tx.take() {
            let _ = tx.send(frame);
        }
        let deadline = Instant::now() + timeout;
        let mut fatal = false;
        let end = loop {
            match self.next_line(deadline) {
                Ok(Some(line)) => {
                    let done = match &line {
                        Line::Event(event) => match event.as_ref() {
                            Event::Done(done) => Some(done.clone()),
                            Event::Error(error) => {
                                fatal |= error.fatal;
                                None
                            }
                            _ => None,
                        },
                        _ => None,
                    };
                    on_line(line);
                    if let Some(done) = done {
                        break RunEnd::Done(done);
                    }
                }
                Ok(None) => break RunEnd::Exited,
                Err(()) => break RunEnd::TimedOut,
            }
        };
        if matches!(end, RunEnd::Done(_)) && !fatal {
            let stderr = self.stderr_now();
            thread::spawn(move || self.reap());
            return (end, stderr);
        }
        self.reap();
        (end, self.stderr_now())
    }

    /// Sends `code` and collects events until `done` (or PHP exits).
    pub fn run(self, code: &str, timeout: Duration) -> Result<RunOutput, WorkerError> {
        let mut out = RunOutput::default();
        let (end, stderr) = self.run_streaming(code, timeout, |line| out.push(line));
        out.stderr = stderr;
        match end {
            RunEnd::TimedOut => Err(WorkerError::Timeout),
            RunEnd::Exited if out.events.is_empty() => Err(WorkerError::Exited {
                status: "unknown status".into(),
                stderr: out.stderr,
                raw: out.raw.join("\n"),
            }),
            _ => Ok(out),
        }
    }

    /// Next stdout line; `Ok(None)` once stdout closes, `Err` (after killing) at the deadline.
    pub(crate) fn next_line(&mut self, deadline: Instant) -> Result<Option<Line>, ()> {
        let left = deadline.saturating_duration_since(Instant::now());
        match self.lines.recv_timeout(left) {
            Ok(line) => Ok(Some(line)),
            Err(RecvTimeoutError::Disconnected) => Ok(None),
            Err(RecvTimeoutError::Timeout) => {
                self.kill();
                self.reap();
                Err(())
            }
        }
    }

    fn kill(&self) {
        Killer(self.child.clone()).kill();
    }

    /// Waits for the process to exit (killing it if it lingers) and collects stderr.
    fn reap(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let exited = match self.child.lock() {
                Ok(mut child) => !matches!(child.try_wait(), Ok(None)),
                Err(_) => true,
            };
            if exited {
                break;
            }
            if Instant::now() >= deadline {
                self.kill();
            }
            thread::sleep(Duration::from_millis(2));
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }

    /// Reaps the process and describes how it ended (exit status and stderr).
    pub(crate) fn exit_report(&mut self) -> String {
        let status = describe(self.exit_status());
        format!("{status}; stderr: {}", self.stderr_now().trim())
    }

    /// Reaps the process (so stderr is complete) and returns its exit status.
    fn exit_status(&mut self) -> Option<ExitStatus> {
        self.reap();
        self.child
            .lock()
            .ok()
            .and_then(|mut child| child.try_wait().ok().flatten())
    }

    fn stderr_now(&self) -> String {
        String::from_utf8_lossy(&self.stderr_buf.lock().unwrap()).into_owned()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock()
            && matches!(child.try_wait(), Ok(None))
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn describe(status: Option<ExitStatus>) -> String {
    status.map_or_else(|| "unknown status".to_owned(), |s| s.to_string())
}

fn encode(request: &Request) -> Vec<u8> {
    serde_json::to_vec(request).expect("requests always serialise")
}

/// Boots local PHP, runs `code` once and returns `ready` plus the run's events.
pub fn run_once(
    php: &Path,
    config: &Config,
    code: &str,
    timeout: Duration,
) -> Result<(Ready, RunOutput), WorkerError> {
    let mut worker = Worker::spawn_local(php, config)?;
    let ready = worker.wait_ready(timeout)?;
    let output = worker.run(code, timeout)?;
    Ok((ready, output))
}
