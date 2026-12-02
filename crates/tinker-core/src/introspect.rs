//! A long-lived PHP process per target that answers questions about classes (for completions).
//!
//! It boots like a run worker (same loader, transport and driver) but is sent `introspect`
//! requests instead of code, so editor code never runs in it. It starts on the first request,
//! stays up, and is restarted after project changes or a crash. Answers are cached per
//! request until then.

use crate::protocol::{Event, Introspect, IntrospectOp, IntrospectResult, Line, Member, Request};
use crate::runtime::LaunchSpec;
use crate::worker::{Killer, Worker, WorkerError};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub enum IntrospectError {
    /// The project failed to boot or PHP could not start.
    Boot(String),
    /// No reply within the request timeout; the process was killed.
    Timeout,
    /// PHP exited while answering; holds its exit status and stderr when known.
    Exited(String),
    /// PHP answered with an error (unknown class, exception while reflecting).
    Php(String),
}

impl std::fmt::Display for IntrospectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Boot(e) => write!(f, "introspection worker failed to boot: {e}"),
            Self::Timeout => write!(f, "introspection timed out"),
            Self::Exited(detail) if detail.is_empty() => write!(f, "introspection worker exited"),
            Self::Exited(detail) => write!(f, "introspection worker exited: {detail}"),
            Self::Php(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for IntrospectError {}

/// Members of one class as seen from `Class::` (`is_static`) or `$object->`.
#[derive(Debug, Clone, PartialEq)]
pub struct Members {
    /// Fully qualified name PHP resolved the request to.
    pub class: String,
    pub items: Vec<Member>,
}

/// A class's kind and docblock.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassDoc {
    pub class: String,
    /// `class`, `interface`, `trait`, `enum`, `abstract class` or `final class`.
    pub kind: String,
    /// First paragraph of the docblock.
    pub doc: Option<String>,
    /// The docblock's next paragraph, shortened.
    pub description: Option<String>,
}

impl ClassDoc {
    fn from(result: &IntrospectResult, class: &str) -> Self {
        Self {
            class: result.class.clone().unwrap_or_else(|| class.to_owned()),
            kind: result.kind.clone().unwrap_or_else(|| "class".into()),
            doc: result.doc.clone(),
            description: result.description.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    op: IntrospectOp,
    class: String,
    is_static: bool,
    model: Option<String>,
}

/// Handle to a target's introspection process. Cheap to clone; the process stops when the last
/// clone drops.
#[derive(Clone)]
pub struct Introspector {
    inner: Arc<Inner>,
}

struct Inner {
    launch: LaunchSpec,
    timeout: Duration,
    process: Mutex<Process>,
    killer: Mutex<Option<Killer>>,
    cache: Mutex<HashMap<Key, Arc<IntrospectResult>>>,
    /// Bumped by [`Introspector::restart`]; a process or answer from an older generation is stale.
    generation: AtomicU64,
    /// Generation of the last process that booted, so a restart can boot the next one eagerly.
    running: AtomicU64,
    spawned: AtomicU64,
}

#[derive(Default)]
struct Process {
    worker: Option<(Worker, u64)>,
    next_id: u64,
}

impl Introspector {
    pub(crate) fn new(launch: LaunchSpec, timeout: Duration) -> Self {
        Self {
            inner: Arc::new(Inner {
                launch,
                timeout,
                process: Mutex::default(),
                killer: Mutex::default(),
                cache: Mutex::default(),
                generation: AtomicU64::new(1),
                running: AtomicU64::new(0),
                spawned: AtomicU64::new(0),
            }),
        }
    }

    /// Members of `class` (short names resolve like editor code does). `model` adds that model's
    /// scopes to an Eloquent builder's members.
    pub fn members(
        &self,
        class: &str,
        is_static: bool,
        model: Option<&str>,
    ) -> Result<Members, IntrospectError> {
        let result = self.request(Key {
            op: IntrospectOp::Members,
            class: class.trim_start_matches('\\').to_owned(),
            is_static,
            model: model.map(str::to_owned),
        })?;
        Ok(Members {
            class: result.class.clone().unwrap_or_else(|| class.to_owned()),
            items: result.items.clone(),
        })
    }

    /// The fully qualified name for `class`, if PHP can load it.
    pub fn resolve(&self, class: &str) -> Result<Option<String>, IntrospectError> {
        let result = self.request(Key {
            op: IntrospectOp::Resolve,
            class: class.trim_start_matches('\\').to_owned(),
            is_static: false,
            model: None,
        })?;
        Ok(result.class.clone())
    }

    /// The kind and docblock of `class`.
    pub fn class_doc(&self, class: &str) -> Result<ClassDoc, IntrospectError> {
        let result = self.request(Self::class_doc_key(class))?;
        Ok(ClassDoc::from(&result, class))
    }

    /// A cached [`Self::class_doc`] answer, without touching PHP.
    pub fn cached_class_doc(&self, class: &str) -> Option<ClassDoc> {
        let key = Self::class_doc_key(class);
        let result = self.inner.cache.lock().unwrap().get(&key).cloned()?;
        result
            .error
            .is_none()
            .then(|| ClassDoc::from(&result, class))
    }

    fn class_doc_key(class: &str) -> Key {
        Key {
            op: IntrospectOp::ClassDoc,
            class: class.trim_start_matches('\\').to_owned(),
            is_static: false,
            model: None,
        }
    }

    /// A cached answer, without touching PHP.
    pub fn cached_members(
        &self,
        class: &str,
        is_static: bool,
        model: Option<&str>,
    ) -> Option<Members> {
        let key = Key {
            op: IntrospectOp::Members,
            class: class.trim_start_matches('\\').to_owned(),
            is_static,
            model: model.map(str::to_owned),
        };
        let result = self.inner.cache.lock().unwrap().get(&key).cloned()?;
        result.error.is_none().then(|| Members {
            class: result.class.clone().unwrap_or_else(|| class.to_owned()),
            items: result.items.clone(),
        })
    }

    /// Stops the process and forgets every answer; the next request (or [`Self::resume`]) boots
    /// a fresh one.
    pub fn restart(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        self.inner.cache.lock().unwrap().clear();
        if let Some(killer) = self.inner.killer.lock().unwrap().take() {
            killer.kill();
        }
    }

    /// Boots a fresh process in the background if one was running before the last restart.
    pub fn resume(&self) {
        let generation = self.inner.generation.load(Ordering::SeqCst);
        let running = self.inner.running.load(Ordering::SeqCst);
        if running == 0 || running == generation {
            return;
        }
        let this = self.clone();
        let _ = thread::Builder::new()
            .name("tinker-introspect".into())
            .spawn(move || {
                let mut process = this.inner.process.lock().unwrap();
                let _ = this.ensure(&mut process);
            });
    }

    /// Whether a process is booted (or was until it was killed and not yet noticed).
    pub fn is_running(&self) -> bool {
        self.inner.process.lock().unwrap().worker.is_some()
    }

    /// PHP processes started so far (diagnostics and tests).
    pub fn processes_spawned(&self) -> u64 {
        self.inner.spawned.load(Ordering::SeqCst)
    }

    fn request(&self, key: Key) -> Result<Arc<IntrospectResult>, IntrospectError> {
        if let Some(hit) = self.inner.cache.lock().unwrap().get(&key) {
            return answer(hit.clone());
        }
        let mut process = self.inner.process.lock().unwrap();
        if let Some(hit) = self.inner.cache.lock().unwrap().get(&key) {
            return answer(hit.clone());
        }
        loop {
            let (generation, fresh) = self.ensure(&mut process)?;
            match self.ask(&mut process, &key) {
                Ok(result) => {
                    let result = Arc::new(result);
                    if self.inner.generation.load(Ordering::SeqCst) == generation {
                        self.inner.cache.lock().unwrap().insert(key, result.clone());
                    }
                    return answer(result);
                }
                Err(error) => {
                    process.worker = None;
                    // A process that died while idle gets one fresh retry.
                    if fresh || !matches!(error, IntrospectError::Exited(_)) {
                        return Err(error);
                    }
                }
            }
        }
    }

    fn ask(&self, process: &mut Process, key: &Key) -> Result<IntrospectResult, IntrospectError> {
        process.next_id += 1;
        let id = process.next_id;
        let request = Request::Introspect(Introspect {
            id,
            op: key.op,
            class: key.class.clone(),
            is_static: key.is_static,
            model: key.model.clone(),
        });
        let (worker, generation) = process
            .worker
            .as_mut()
            .ok_or(IntrospectError::Exited(String::new()))?;
        let generation = *generation;
        if !worker.send(&request) {
            return Err(IntrospectError::Exited(worker.exit_report()));
        }
        let deadline = Instant::now() + self.inner.timeout;
        loop {
            match worker.next_line(deadline) {
                Ok(Some(Line::Event(event))) => {
                    if let Event::IntrospectResult(result) = *event
                        && result.id == id
                    {
                        return Ok(result);
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) => {
                    let mut detail = worker.exit_report();
                    if self.inner.generation.load(Ordering::SeqCst) != generation {
                        detail.insert_str(0, "killed by a restart; ");
                    }
                    return Err(IntrospectError::Exited(detail));
                }
                Err(()) => return Err(IntrospectError::Timeout),
            }
        }
    }

    /// Boots a process unless a current one is up; returns its generation and whether it is new.
    fn ensure(&self, process: &mut Process) -> Result<(u64, bool), IntrospectError> {
        let generation = self.inner.generation.load(Ordering::SeqCst);
        if let Some((_, booted)) = &process.worker
            && *booted == generation
        {
            return Ok((generation, false));
        }
        process.worker = None;
        let booted = self
            .inner
            .launch
            .boot(&self.inner.spawned, None)
            .map_err(|e| match e {
                WorkerError::Boot(error) => IntrospectError::Boot(format!(
                    "{}: {}",
                    error.exception.class, error.exception.message
                )),
                other => IntrospectError::Boot(other.to_string()),
            })?;
        *self.inner.killer.lock().unwrap() = Some(booted.worker.killer());
        self.inner.running.store(generation, Ordering::SeqCst);
        if self.inner.generation.load(Ordering::SeqCst) != generation {
            return Err(IntrospectError::Exited("restarted while booting".into()));
        }
        process.worker = Some((booted.worker, generation));
        Ok((generation, true))
    }
}

fn answer(result: Arc<IntrospectResult>) -> Result<Arc<IntrospectResult>, IntrospectError> {
    match &result.error {
        Some(error) => Err(IntrospectError::Php(error.clone())),
        None => Ok(result),
    }
}
