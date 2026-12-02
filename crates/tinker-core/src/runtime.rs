//! The facade the app holds: [`Runtime`] (one per app) opens [`Session`]s (one per tab target),
//! and a session runs code through a warm worker pool.
//!
//! Everything is plain threads and channels, so it works with any executor. Each run streams
//! [`RunEvent`]s, either through the [`RunHandle`] channel or a callback, ending with exactly one
//! [`RunEvent::Finished`].
//!
//! ```no_run
//! use tinker_core::runtime::{Runtime, TargetSpec};
//! use tinker_core::storage::Storage;
//!
//! let runtime = Runtime::new(Storage::from_os_dirs()?);
//! let session = runtime.open(TargetSpec::local("/path/to/laravel"))?; // starts booting a worker
//! let report = session.run("<?php User::count()").wait();
//! println!("{:?} in {:?}", report.summary.outcome, report.summary.timings.total);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use crate::detect::{DetectError, PhpDetector, PhpPrefs, PhpSource};
use crate::introspect::Introspector;
use crate::protocol::{Config, DoneStatus, ErrorEvent, Event, Limits, Line, Ready};
use crate::storage::{HistoryEntry, Storage, now_ms};
use crate::transport::{Connection, InvalidConnection, Launch, Transport};
use crate::watch::ProjectWatcher;
use crate::worker::{Killer, RunEnd, RunOutput, Worker, WorkerError};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

/// Knobs for a [`Runtime`]. Defaults suit the app.
#[derive(Debug, Clone)]
pub struct RuntimeOptions {
    /// Limit for spawn -> `ready` (Laravel cold boots can be slow on remote targets).
    pub boot_timeout: Duration,
    /// Quiet period after a burst of file changes before a fresh worker is booted.
    pub debounce: Duration,
    /// Keep a booted worker ready for the next run.
    pub prewarm: bool,
    /// Watch local projects and discard the warm worker on change.
    pub watch: bool,
    /// Limit for one introspection reply (completions), after the process has booted.
    pub introspect_timeout: Duration,
    pub limits: Limits,
}

impl Default for RuntimeOptions {
    fn default() -> Self {
        Self {
            boot_timeout: Duration::from_secs(60),
            debounce: Duration::from_millis(250),
            prewarm: true,
            watch: true,
            introspect_timeout: Duration::from_secs(2),
            limits: Limits::default(),
        }
    }
}

/// What a tab runs against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetSpec {
    pub connection: Connection,
    /// Project root. Local: a path on this machine (canonicalised). Remote: overrides the
    /// connection's `project_path`. `None` with a local connection = plain PHP sandbox.
    pub project: Option<String>,
    /// PHP binary override (beats every setting).
    pub php: Option<String>,
}

impl TargetSpec {
    /// Plain PHP, no project.
    pub fn sandbox() -> Self {
        Self {
            connection: Connection::local(),
            project: None,
            php: None,
        }
    }

    /// A project on this machine.
    pub fn local(project: impl AsRef<Path>) -> Self {
        Self {
            project: Some(project.as_ref().to_string_lossy().into_owned()),
            ..Self::sandbox()
        }
    }

    /// A saved connection with its own project path.
    pub fn connection(connection: Connection) -> Self {
        Self {
            connection,
            project: None,
            php: None,
        }
    }
}

#[derive(Debug)]
pub enum OpenError {
    Connection(InvalidConnection),
    Php(DetectError),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connection(e) => write!(f, "{e}"),
            Self::Php(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// Resolved facts about a session, for the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// Pool key: transport + project + PHP. Sessions with equal keys share a warm worker.
    pub key: String,
    pub connection: String,
    pub local: bool,
    /// Project root as sent to PHP (canonical for local targets).
    pub project: Option<String>,
    pub php: String,
    /// Local only.
    pub php_source: Option<PhpSource>,
    /// Local only (remote: read it from `ready.php`).
    pub php_version: Option<String>,
    pub opcache: bool,
    /// Key for [`Storage::history`]: the project path, `<transport>:<path>` for remote targets,
    /// `None` for the local sandbox.
    pub history_key: Option<String>,
}

/// One item of a run's stream.
#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    /// A booted worker took the code.
    Started {
        /// The worker was already booted when the run asked for it (or finished booting while
        /// the run waited).
        warm: bool,
        ready: Ready,
    },
    /// A protocol event (never `Ready`).
    Event(Event),
    /// Stdout that bypassed capture.
    Raw(String),
    /// A marked line that didn't parse.
    Invalid { line: String, error: String },
    /// Always last.
    Finished(RunSummary),
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    /// Uncaught exception or fatal error in the code.
    Error,
    /// `exit()` / `dd()`.
    Exit,
    Cancelled,
    TimedOut,
    /// The project failed to boot; an `Event::Error` with `phase: boot` was sent.
    BootFailed,
    /// PHP stopped without finishing the run (see `stderr`).
    Exited,
    /// PHP could not be started or never got ready.
    Failed(String),
}

impl Outcome {
    /// Short status for history and UI: `ok`, `error`, `exit`, `cancelled`, `timeout`,
    /// `boot_error`, `exited`, `failed`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Exit => "exit",
            Self::Cancelled => "cancelled",
            Self::TimedOut => "timeout",
            Self::BootFailed => "boot_error",
            Self::Exited => "exited",
            Self::Failed(_) => "failed",
        }
    }
}

/// Where the time went.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timings {
    pub warm: bool,
    /// The run had to wait for a worker that was still booting.
    pub waited_for_boot: bool,
    /// Process spawn -> `ready` for the worker used (for warm runs this happened earlier).
    pub spawn_to_ready: Option<Duration>,
    /// Code sent -> `done`.
    pub run: Option<Duration>,
    /// [`Session::run`] call -> finished: what the user waits for.
    pub total: Duration,
    /// PHP's own measure of the editor code (`done.duration_ms`).
    pub php_ms: Option<f64>,
    /// Runner start -> `ready`, measured inside PHP.
    pub boot_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunSummary {
    pub outcome: Outcome,
    pub timings: Timings,
    /// PHP's stderr (fatal error text, boot notices, ssh/docker errors).
    pub stderr: String,
    pub ready: Option<Ready>,
}

/// A finished run, collected by [`RunHandle::wait`].
#[derive(Debug, Clone)]
pub struct RunReport {
    pub output: RunOutput,
    pub summary: RunSummary,
}

/// Cancels a run from any thread: kills its process and reports [`Outcome::Cancelled`].
#[derive(Clone, Default)]
pub struct CancelHandle(Arc<CancelInner>);

#[derive(Default)]
struct CancelInner {
    cancelled: AtomicBool,
    killer: Mutex<Option<Killer>>,
}

impl CancelHandle {
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::SeqCst);
        if let Some(killer) = self.0.killer.lock().unwrap().as_ref() {
            killer.kill();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }

    fn register(&self, killer: Killer) {
        let mut slot = self.0.killer.lock().unwrap();
        if self.is_cancelled() {
            killer.kill();
        }
        *slot = Some(killer);
    }
}

/// A run in progress.
pub struct RunHandle {
    events: Receiver<RunEvent>,
    cancel: CancelHandle,
}

impl RunHandle {
    /// The stream; ends after [`RunEvent::Finished`].
    pub fn events(&self) -> &Receiver<RunEvent> {
        &self.events
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn cancel_handle(&self) -> CancelHandle {
        self.cancel.clone()
    }

    /// Blocks until the run finishes and collects everything.
    pub fn wait(self) -> RunReport {
        let mut output = RunOutput::default();
        let mut summary = None;
        for event in self.events.iter() {
            match event {
                RunEvent::Event(event) => output.events.push(event),
                RunEvent::Raw(line) => output.raw.push(line),
                RunEvent::Invalid { line, .. } => output.invalid.push(line),
                RunEvent::Finished(s) => summary = Some(s),
                RunEvent::Started { .. } => {}
            }
        }
        let summary = summary.unwrap_or_else(|| RunSummary {
            outcome: Outcome::Failed("run thread ended without a result".into()),
            timings: Timings::default(),
            stderr: String::new(),
            ready: None,
        });
        output.stderr = summary.stderr.clone();
        RunReport { output, summary }
    }
}

/// State of a session's warm worker.
#[derive(Debug, Clone, PartialEq)]
pub enum WarmState {
    Idle,
    Booting,
    Ready {
        pid: u32,
        spawn_to_ready: Duration,
        /// What the worker reported on boot, before any code runs.
        ready: Box<Ready>,
    },
    /// The last pre-warm failed (the next run retries and reports the error).
    Failed(String),
}

/// App-wide entry point: storage, PHP detection and the shared worker pools. Cheap to clone.
#[derive(Clone)]
pub struct Runtime {
    inner: Arc<RuntimeInner>,
}

struct RuntimeInner {
    storage: Storage,
    detector: PhpDetector,
    options: RuntimeOptions,
    pools: Mutex<HashMap<String, Weak<Pool>>>,
}

impl Runtime {
    pub fn new(storage: Storage) -> Self {
        Self::with_options(storage, RuntimeOptions::default())
    }

    pub fn with_options(storage: Storage, options: RuntimeOptions) -> Self {
        Self::with_detector(storage, options, PhpDetector::new())
    }

    pub fn with_detector(storage: Storage, options: RuntimeOptions, detector: PhpDetector) -> Self {
        Self {
            inner: Arc::new(RuntimeInner {
                storage,
                detector,
                options,
                pools: Mutex::default(),
            }),
        }
    }

    pub fn storage(&self) -> &Storage {
        &self.inner.storage
    }

    pub fn detector(&self) -> &PhpDetector {
        &self.inner.detector
    }

    /// Resolves the target (project path, PHP binary), attaches to its pool and starts booting
    /// a worker. Reads settings from storage each call, so reopen after settings change.
    pub fn open(&self, spec: TargetSpec) -> Result<Session, OpenError> {
        let inner = &self.inner;
        let transport = spec.connection.transport().map_err(OpenError::Connection)?;
        let local = transport.is_local();
        let project = spec
            .project
            .clone()
            .or_else(|| spec.connection.project_path.clone())
            .filter(|p| !p.trim().is_empty())
            .map(|p| {
                if local {
                    canonical_project(Path::new(&p))
                        .to_string_lossy()
                        .into_owned()
                } else {
                    p
                }
            });
        let settings = inner.storage.settings();

        let explicit = spec.php.clone().or_else(|| spec.connection.php.clone());
        let mut php_args: Vec<String> = ["-d", "display_errors=stderr", "-d", "html_errors=0"]
            .map(String::from)
            .to_vec();
        let (php, php_source, php_version, opcache) = if local {
            let project_php = project
                .as_deref()
                .and_then(|p| inner.storage.project_settings(p).php);
            let binary = inner
                .detector
                .resolve(
                    PhpPrefs {
                        explicit: explicit.as_deref(),
                        project: project_php.as_deref(),
                        global: settings.php.as_deref(),
                    },
                    project.as_deref().map(Path::new),
                )
                .map_err(OpenError::Php)?;
            let info = inner.detector.probe(&binary.path).ok();
            let mut opcache = false;
            if info.as_ref().is_some_and(|i| i.opcache)
                && let Ok(dir) = inner.storage.opcache_dir()
            {
                opcache = true;
                php_args.extend([
                    "-d".into(),
                    "opcache.enable_cli=1".into(),
                    "-d".into(),
                    // Quoted so ini parsing doesn't treat `~` in Windows short paths as an operator.
                    format!("opcache.file_cache=\"{}\"", dir.display()),
                ]);
            }
            (
                binary.path.to_string_lossy().into_owned(),
                Some(binary.source),
                info.map(|i| i.version),
                opcache,
            )
        } else {
            (explicit.unwrap_or_else(|| "php".into()), None, None, false)
        };

        let limits = Limits {
            max_rows: settings.max_rows.max(1),
            ..inner.options.limits
        };
        let key = format!(
            "{}|{}|{}|{}",
            transport.key(),
            project.as_deref().unwrap_or(""),
            php,
            limits.max_rows
        );
        let history_key = match (local, &project) {
            (true, project) => project.clone(),
            (false, project) => Some(format!(
                "{}:{}",
                transport.key(),
                project.as_deref().unwrap_or("")
            )),
        };
        let info = SessionInfo {
            key: key.clone(),
            connection: spec.connection.name.clone(),
            local,
            project: project.clone(),
            php: php.clone(),
            php_source,
            php_version,
            opcache,
            history_key,
        };

        let pool = {
            let mut pools = inner.pools.lock().unwrap();
            pools.retain(|_, pool| pool.strong_count() > 0);
            match pools.get(&key).and_then(Weak::upgrade) {
                Some(pool) => pool,
                None => {
                    let launch = LaunchSpec {
                        transport,
                        php,
                        php_args,
                        project: project.clone(),
                        config: Config {
                            project: project.clone(),
                            driver: None,
                            limits,
                        },
                        boot_timeout: inner.options.boot_timeout,
                    };
                    let pool = Arc::new(Pool {
                        introspector: Introspector::new(
                            launch.clone(),
                            inner.options.introspect_timeout,
                        ),
                        launch,
                        prewarm: inner.options.prewarm,
                        state: Mutex::new(PoolState {
                            slot: Slot::Empty,
                            generation: 0,
                        }),
                        changed: Condvar::new(),
                        watcher: Mutex::new(None),
                        spawned: Arc::default(),
                    });
                    if local && inner.options.watch {
                        pool.watch(project.as_deref(), inner.options.debounce);
                    }
                    pools.insert(key, Arc::downgrade(&pool));
                    pool
                }
            }
        };
        if pool.prewarm {
            pool.prewarm();
        }
        Ok(Session {
            pool,
            info,
            timeout: Duration::from_secs(settings.run_timeout_secs.max(1)),
            storage: inner.storage.clone(),
            introspection: AtomicBool::new(settings.introspection),
            closed: Arc::default(),
        })
    }
}

/// Canonical form of a local project path. A path that doesn't exist is made absolute (against
/// the current dir) and kept, so the runner reports "Project directory not found" for it.
pub fn canonical_project(path: &Path) -> PathBuf {
    match path.canonicalize() {
        Ok(path) => strip_verbatim(path),
        Err(_) => std::path::absolute(path).unwrap_or_else(|_| path.to_owned()),
    }
}

/// `\\?\C:\x` -> `C:\x` and `\\?\UNC\h\s` -> `\\h\s`, so PHP gets paths it understands.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

/// One run target (usually one per tab). Dropping the last session for a target stops its warm
/// worker and file watcher.
pub struct Session {
    pool: Arc<Pool>,
    info: SessionInfo,
    timeout: Duration,
    storage: Storage,
    introspection: AtomicBool,
    closed: Arc<AtomicBool>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        self.pool.changed.notify_all();
    }
}

impl Session {
    /// This target's introspection process (shared by sessions on the same target); `None` when
    /// the `introspection` setting is off.
    pub fn introspector(&self) -> Option<&Introspector> {
        self.introspection
            .load(Ordering::SeqCst)
            .then_some(&self.pool.introspector)
    }

    /// Applies a changed `introspection` setting; turning it off stops the process.
    pub fn set_introspection(&self, on: bool) {
        if self.introspection.swap(on, Ordering::SeqCst) && !on {
            self.pool.introspector.restart();
        }
    }

    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    /// Run timeout (default from settings, 30 s).
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// Runs `code` on a background thread; events arrive on the returned handle.
    pub fn run(&self, code: &str) -> RunHandle {
        let (tx, events) = mpsc::channel();
        let cancel = self.run_with(code, self.timeout, move |event| {
            let _ = tx.send(event);
        });
        RunHandle { events, cancel }
    }

    /// Runs `code`, calling `on_event` from a background thread for each event.
    pub fn run_with(
        &self,
        code: &str,
        timeout: Duration,
        on_event: impl FnMut(RunEvent) + Send + 'static,
    ) -> CancelHandle {
        let cancel = CancelHandle::default();
        let pool = self.pool.clone();
        let code = code.to_owned();
        let handle = cancel.clone();
        thread::Builder::new()
            .name("tinker-run".into())
            .spawn(move || run_thread(pool, code, timeout, handle, on_event))
            .expect("spawn run thread");
        cancel
    }

    pub fn warm_state(&self) -> WarmState {
        self.pool.state.lock().unwrap().slot.warm_state()
    }

    /// Calls `on_change` from a background thread with the current warm state and then with
    /// every change, until this session is dropped.
    pub fn watch_worker(&self, mut on_change: impl FnMut(WarmState) + Send + 'static) {
        let pool = self.pool.clone();
        let closed = self.closed.clone();
        thread::Builder::new()
            .name("tinker-worker-watch".into())
            .spawn(move || {
                let mut last = None;
                loop {
                    let state = {
                        let guard = pool.state.lock().unwrap();
                        let current = guard.slot.warm_state();
                        if last.as_ref() == Some(&current) && !closed.load(Ordering::SeqCst) {
                            let guard = pool
                                .changed
                                .wait_timeout(guard, Duration::from_secs(1))
                                .unwrap()
                                .0;
                            guard.slot.warm_state()
                        } else {
                            current
                        }
                    };
                    if closed.load(Ordering::SeqCst) {
                        return;
                    }
                    if last.as_ref() != Some(&state) {
                        last = Some(state.clone());
                        on_change(state);
                    }
                }
            })
            .expect("spawn worker watch thread");
    }

    /// Blocks until the warm worker is no longer booting (or `timeout`).
    pub fn wait_until_warm(&self, timeout: Duration) -> WarmState {
        let deadline = Instant::now() + timeout;
        let mut state = self.pool.state.lock().unwrap();
        while matches!(state.slot, Slot::Booting) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.pool.changed.wait_timeout(state, left).unwrap().0;
        }
        drop(state);
        self.warm_state()
    }

    /// Boots a worker now if none is warm or booting.
    pub fn prewarm(&self) {
        self.pool.prewarm();
    }

    /// Throws away the warm worker (e.g. after `.env` edits outside a watched project).
    pub fn discard_warm(&self) {
        self.pool.discard();
    }

    /// PHP processes started for this target so far (diagnostics and tests).
    pub fn processes_spawned(&self) -> u64 {
        self.pool.spawned.load(Ordering::SeqCst)
    }

    /// Appends a finished run to this target's history.
    pub fn record_history(&self, code: &str, summary: &RunSummary) -> std::io::Result<()> {
        self.storage.append_history(
            self.info.history_key.as_deref(),
            HistoryEntry {
                code: code.to_owned(),
                time: now_ms(),
                status: summary.outcome.as_str().to_owned(),
                duration_ms: summary
                    .timings
                    .php_ms
                    .unwrap_or(summary.timings.total.as_secs_f64() * 1000.0),
                ..HistoryEntry::default()
            },
        )
    }
}

/// Everything needed to start a worker for one target.
#[derive(Debug, Clone)]
pub(crate) struct LaunchSpec {
    transport: Arc<dyn Transport>,
    php: String,
    php_args: Vec<String>,
    project: Option<String>,
    config: Config,
    boot_timeout: Duration,
}

pub(crate) struct Booted {
    pub(crate) worker: Worker,
    ready: Ready,
    spawn_to_ready: Duration,
}

impl LaunchSpec {
    /// Spawns and waits for `ready`. `cancel` gets the process killer as soon as it exists.
    pub(crate) fn boot(
        &self,
        spawned: &AtomicU64,
        cancel: Option<&CancelHandle>,
    ) -> Result<Booted, WorkerError> {
        let started = Instant::now();
        let command = self.transport.command(&Launch {
            php: &self.php,
            php_args: &self.php_args,
            project: self.project.as_deref(),
        });
        spawned.fetch_add(1, Ordering::SeqCst);
        let mut worker = Worker::spawn(command, &self.config)?;
        if let Some(cancel) = cancel {
            cancel.register(worker.killer());
        }
        let ready = worker.wait_ready(self.boot_timeout)?;
        Ok(Booted {
            worker,
            ready,
            spawn_to_ready: started.elapsed(),
        })
    }
}

enum Slot {
    Empty,
    Booting,
    Ready(Box<Booted>),
    Failed(Box<WorkerError>),
}

impl Slot {
    fn warm_state(&self) -> WarmState {
        match self {
            Slot::Empty => WarmState::Idle,
            Slot::Booting => WarmState::Booting,
            Slot::Ready(booted) => WarmState::Ready {
                pid: booted.ready.pid,
                spawn_to_ready: booted.spawn_to_ready,
                ready: Box::new(booted.ready.clone()),
            },
            Slot::Failed(error) => WarmState::Failed(error.to_string()),
        }
    }
}

struct PoolState {
    slot: Slot,
    /// Bumped on discard so a boot that started before it is thrown away.
    generation: u64,
}

/// One warm worker per target key.
struct Pool {
    launch: LaunchSpec,
    introspector: Introspector,
    prewarm: bool,
    state: Mutex<PoolState>,
    changed: Condvar,
    watcher: Mutex<Option<ProjectWatcher>>,
    spawned: Arc<AtomicU64>,
}

enum Taken {
    Warm(Box<Booted>, bool),
    Cold,
    Failed(Box<WorkerError>),
    Cancelled,
}

impl Pool {
    fn prewarm(self: &Arc<Self>) {
        let generation = {
            let mut state = self.state.lock().unwrap();
            if !matches!(state.slot, Slot::Empty | Slot::Failed(_)) {
                return;
            }
            state.slot = Slot::Booting;
            state.generation
        };
        self.changed.notify_all();
        let launch = self.launch.clone();
        let spawned = self.spawned.clone();
        let pool = Arc::downgrade(self);
        let spawn = thread::Builder::new()
            .name("tinker-prewarm".into())
            .spawn(move || {
                let result = launch.boot(&spawned, None);
                let Some(pool) = pool.upgrade() else {
                    return;
                };
                let mut state = pool.state.lock().unwrap();
                if state.generation != generation || !matches!(state.slot, Slot::Booting) {
                    return; // discarded while booting; `result` (and its process) drops here
                }
                state.slot = match result {
                    Ok(booted) => Slot::Ready(Box::new(booted)),
                    Err(error) => Slot::Failed(Box::new(error)),
                };
                pool.changed.notify_all();
            });
        if spawn.is_err() {
            self.state.lock().unwrap().slot = Slot::Empty;
            self.changed.notify_all();
        }
    }

    fn discard(&self) {
        let old = {
            let mut state = self.state.lock().unwrap();
            state.generation += 1;
            std::mem::replace(&mut state.slot, Slot::Empty)
        };
        self.changed.notify_all();
        drop(old);
    }

    /// The warm worker, waiting for one that is booting. A failure seen only from an earlier
    /// pre-warm is not reported: the caller boots cold and so retries.
    fn take(&self, cancel: &CancelHandle) -> Taken {
        let mut state = self.state.lock().unwrap();
        let mut waited = false;
        loop {
            if cancel.is_cancelled() {
                return Taken::Cancelled;
            }
            match std::mem::replace(&mut state.slot, Slot::Empty) {
                Slot::Ready(booted) => {
                    self.changed.notify_all();
                    return Taken::Warm(booted, waited);
                }
                Slot::Booting => {
                    state.slot = Slot::Booting;
                    waited = true;
                    state = self
                        .changed
                        .wait_timeout(state, Duration::from_millis(50))
                        .unwrap()
                        .0;
                }
                Slot::Failed(error) => {
                    self.changed.notify_all();
                    return if waited {
                        Taken::Failed(error)
                    } else {
                        Taken::Cold
                    };
                }
                Slot::Empty => return Taken::Cold,
            }
        }
    }

    fn watch(self: &Arc<Self>, project: Option<&str>, debounce: Duration) {
        let Some(root) = project.map(Path::new).filter(|p| p.is_dir()) else {
            return;
        };
        let (on_change, on_settled) = (Arc::downgrade(self), Arc::downgrade(self));
        let watcher = ProjectWatcher::start(
            root,
            debounce,
            move || {
                if let Some(pool) = on_change.upgrade() {
                    pool.discard();
                    pool.introspector.restart();
                }
            },
            move || {
                if let Some(pool) = on_settled.upgrade() {
                    if pool.prewarm {
                        pool.prewarm();
                    }
                    pool.introspector.resume();
                }
            },
        );
        // Watching is best effort (e.g. inotify limits); runs still work without it.
        *self.watcher.lock().unwrap() = watcher.ok();
    }
}

fn run_thread(
    pool: Arc<Pool>,
    code: String,
    timeout: Duration,
    cancel: CancelHandle,
    mut emit: impl FnMut(RunEvent),
) {
    let started = Instant::now();
    let mut timings = Timings::default();
    let finish = |emit: &mut dyn FnMut(RunEvent),
                  outcome: Outcome,
                  mut timings: Timings,
                  stderr: String,
                  ready: Option<Ready>| {
        timings.total = started.elapsed();
        emit(RunEvent::Finished(RunSummary {
            outcome,
            timings,
            stderr,
            ready,
        }));
    };

    let booted = match pool.take(&cancel) {
        Taken::Cancelled => {
            return finish(&mut emit, Outcome::Cancelled, timings, String::new(), None);
        }
        Taken::Warm(booted, waited) => {
            timings.warm = true;
            timings.waited_for_boot = waited;
            if pool.prewarm {
                pool.prewarm();
            }
            booted
        }
        Taken::Failed(error) => {
            timings.waited_for_boot = true;
            let (outcome, stderr) = boot_failure(*error, &cancel, &mut emit);
            return finish(&mut emit, outcome, timings, stderr, None);
        }
        Taken::Cold => match pool.launch.boot(&pool.spawned, Some(&cancel)) {
            Ok(booted) => {
                if pool.prewarm {
                    pool.prewarm();
                }
                Box::new(booted)
            }
            Err(error) => {
                let (outcome, stderr) = boot_failure(error, &cancel, &mut emit);
                return finish(&mut emit, outcome, timings, stderr, None);
            }
        },
    };

    let Booted {
        worker,
        ready,
        spawn_to_ready,
    } = *booted;
    cancel.register(worker.killer());
    timings.spawn_to_ready = Some(spawn_to_ready);
    timings.boot_ms = Some(ready.boot_ms);
    emit(RunEvent::Started {
        warm: timings.warm,
        ready: ready.clone(),
    });
    for event in &worker.boot_output().events {
        emit(RunEvent::Event(event.clone()));
    }
    for line in &worker.boot_output().raw {
        emit(RunEvent::Raw(line.clone()));
    }

    let run_started = Instant::now();
    let (end, stderr) = worker.run_streaming(&code, timeout, |line| match line {
        Line::Event(event) => emit(RunEvent::Event(*event)),
        Line::Raw(line) => emit(RunEvent::Raw(line)),
        Line::Invalid { line, error } => emit(RunEvent::Invalid { line, error }),
    });
    timings.run = Some(run_started.elapsed());
    let outcome = if cancel.is_cancelled() {
        Outcome::Cancelled
    } else {
        match end {
            RunEnd::Done(done) => {
                timings.php_ms = Some(done.duration_ms);
                match done.status {
                    DoneStatus::Ok => Outcome::Ok,
                    DoneStatus::Error => Outcome::Error,
                    DoneStatus::Exit => Outcome::Exit,
                }
            }
            RunEnd::TimedOut => Outcome::TimedOut,
            RunEnd::Exited => Outcome::Exited,
        }
    };
    finish(&mut emit, outcome, timings, stderr, Some(ready));
}

/// Reports a failed boot: the boot `error` event (if PHP sent one) and the outcome.
fn boot_failure(
    error: WorkerError,
    cancel: &CancelHandle,
    emit: &mut impl FnMut(RunEvent),
) -> (Outcome, String) {
    if cancel.is_cancelled() {
        return (Outcome::Cancelled, String::new());
    }
    match error {
        WorkerError::Boot(error) => {
            let error: ErrorEvent = *error;
            emit(RunEvent::Event(Event::Error(error)));
            (Outcome::BootFailed, String::new())
        }
        WorkerError::Exited {
            status,
            stderr,
            raw,
        } => {
            for line in raw.lines() {
                emit(RunEvent::Raw(line.to_owned()));
            }
            let first = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            (
                Outcome::Failed(format!("PHP exited while booting ({status}): {first}")),
                stderr,
            )
        }
        WorkerError::NoRunner => (Outcome::Failed(error.to_string()), String::new()),
        WorkerError::Timeout => (
            Outcome::Failed("timed out booting PHP".into()),
            String::new(),
        ),
        WorkerError::Io(e) => (
            Outcome::Failed(format!("could not start PHP: {e}")),
            String::new(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalises_existing_and_keeps_missing_paths_absolute() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a");
        std::fs::create_dir(&nested).unwrap();
        let canonical = canonical_project(&nested.join("../a/."));
        assert_eq!(canonical, strip_verbatim(nested.canonicalize().unwrap()));

        let missing = canonical_project(Path::new("relative/missing"));
        assert!(missing.is_absolute(), "{}", missing.display());
        assert!(missing.ends_with("relative/missing"));
    }

    #[test]
    fn strips_windows_verbatim_prefixes() {
        assert_eq!(
            strip_verbatim(PathBuf::from(r"\\?\C:\Sites\app")),
            PathBuf::from(r"C:\Sites\app")
        );
        assert_eq!(
            strip_verbatim(PathBuf::from(r"\\?\UNC\host\share")),
            PathBuf::from(r"\\host\share")
        );
        assert_eq!(
            strip_verbatim(PathBuf::from("/tmp/x")),
            PathBuf::from("/tmp/x")
        );
    }

    #[test]
    fn outcome_strings() {
        assert_eq!(Outcome::TimedOut.as_str(), "timeout");
        assert_eq!(Outcome::Failed("x".into()).as_str(), "failed");
    }
}
