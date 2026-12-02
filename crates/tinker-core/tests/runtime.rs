//! Warm pool behaviour against real local PHP (Herd, or `TINKER_PHP`). Skips without PHP.
//!
//! `cargo test -p tinker-core --test runtime -- --nocapture measure` prints cold/warm timings.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};
use tinker_core::protocol::{Event, Node, Phase};
use tinker_core::runtime::{
    Outcome, RunEvent, Runtime, RuntimeOptions, Session, TargetSpec, WarmState, canonical_project,
};
use tinker_core::storage::Storage;

const BOOT: Duration = Duration::from_secs(30);

fn php() -> Option<PathBuf> {
    let php = std::env::var_os("TINKER_PHP")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_default()
                .join("Library/Application Support/Herd/bin/php")
        });
    if php.is_file() {
        Some(php)
    } else {
        eprintln!("skipping: no PHP at {} (set TINKER_PHP)", php.display());
        None
    }
}

fn fixture() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/laravel");
    if dir.join("artisan").exists() {
        Some(dir)
    } else {
        eprintln!("skipping: Laravel fixture missing, run scripts/make-laravel-fixture.sh");
        None
    }
}

struct Env {
    _dir: tempfile::TempDir,
    runtime: Runtime,
    php: String,
}

fn env(options: RuntimeOptions) -> Option<Env> {
    let php = php()?;
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_options(Storage::at(dir.path()), options);
    Some(Env {
        _dir: dir,
        runtime,
        php: php.to_string_lossy().into_owned(),
    })
}

fn fast_options() -> RuntimeOptions {
    RuntimeOptions {
        debounce: Duration::from_millis(100),
        ..RuntimeOptions::default()
    }
}

impl Env {
    fn open(&self, project: Option<&Path>) -> Session {
        let mut spec = match project {
            Some(p) => TargetSpec::local(p),
            None => TargetSpec::sandbox(),
        };
        spec.php = Some(self.php.clone());
        self.runtime.open(spec).unwrap()
    }
}

fn warm_pid(session: &Session) -> u32 {
    match session.wait_until_warm(BOOT) {
        WarmState::Ready { pid, .. } => pid,
        other => panic!("not warm: {other:?}"),
    }
}

fn wait_for(timeout: Duration, mut what: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if what() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn cold_run_without_prewarm() {
    let Some(env) = env(RuntimeOptions {
        prewarm: false,
        ..fast_options()
    }) else {
        return;
    };
    let session = env.open(None);
    assert_eq!(session.warm_state(), WarmState::Idle);
    let report = session.run("<?php 1 + 1").wait();
    assert_eq!(report.summary.outcome, Outcome::Ok);
    assert_eq!(report.output.result(), Some(&Node::Int { v: 2 }));
    assert!(!report.summary.timings.warm);
    assert!(report.summary.timings.spawn_to_ready.is_some());
    assert_eq!(session.warm_state(), WarmState::Idle);
    assert_eq!(session.processes_spawned(), 1);
}

#[test]
fn warm_hit_then_prewarms_the_next_worker() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let session = env.open(None);
    let first_pid = warm_pid(&session);

    let handle = session.run("<?php getmypid()");
    let events: Vec<RunEvent> = handle.events().iter().collect();
    let Some(RunEvent::Started { warm: true, ready }) = events.first() else {
        panic!("expected warm start: {events:?}");
    };
    assert_eq!(ready.pid, first_pid);
    let Some(RunEvent::Finished(summary)) = events.last() else {
        panic!("no finish: {events:?}");
    };
    assert_eq!(summary.outcome, Outcome::Ok);
    assert!(summary.timings.warm && !summary.timings.waited_for_boot);
    assert!(events.iter().any(|e| matches!(
        e,
        RunEvent::Event(Event::Result { value: Node::Int { v } }) if *v == i64::from(first_pid)
    )));

    let second_pid = warm_pid(&session);
    assert_ne!(second_pid, first_pid);
    assert_eq!(session.processes_spawned(), 2);
}

#[test]
fn watch_worker_reports_booting_then_ready_after_a_run() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let session = env.open(None);
    warm_pid(&session);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    session.watch_worker(move |state| sink.lock().unwrap().push(state));
    assert!(wait_for(BOOT, || seen.lock().unwrap().len() == 1));

    let report = session.run("<?php 1").wait();
    assert_eq!(report.summary.outcome, Outcome::Ok);
    let settled = wait_for(BOOT, || {
        let seen = seen.lock().unwrap();
        seen.iter().skip(1).any(|s| *s == WarmState::Booting)
            && matches!(seen.last(), Some(WarmState::Ready { .. }))
    });
    assert!(settled, "{:?}", seen.lock().unwrap());
}

#[test]
fn run_while_booting_waits_for_that_worker() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let session = env.open(None);
    let report = session.run("<?php 'hi'").wait();
    assert_eq!(report.summary.outcome, Outcome::Ok);
    assert!(report.summary.timings.warm);
    // One worker for this run (the pre-warm it waited for) plus the next pre-warm; no cold spawn.
    session.wait_until_warm(BOOT);
    assert_eq!(session.processes_spawned(), 2);
}

#[test]
fn sessions_for_the_same_target_share_a_pool() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let a = env.open(None);
    let b = env.open(None);
    assert_eq!(a.info().key, b.info().key);
    warm_pid(&a);
    assert_eq!(a.processes_spawned(), 1);
    assert_eq!(b.processes_spawned(), 1);
}

#[test]
fn file_change_discards_the_warm_worker() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("app")).unwrap();
    std::fs::create_dir(dir.path().join("vendor")).unwrap();
    let session = env.open(Some(dir.path()));
    // FSEvents may replay the setup above as a change, so read the pid after that settles.
    thread::sleep(Duration::from_millis(600));
    let first = warm_pid(&session);

    std::fs::write(dir.path().join("vendor/ignored.php"), "<?php").unwrap();
    thread::sleep(Duration::from_millis(400));
    assert_eq!(warm_pid(&session), first, "vendor/ changes are ignored");

    std::fs::write(dir.path().join("app/User.php"), "<?php").unwrap();
    assert!(
        wait_for(Duration::from_secs(5), || matches!(
            session.warm_state(),
            WarmState::Ready { pid, .. } if pid != first
        )),
        "warm worker was not replaced: {:?}",
        session.warm_state()
    );
}

#[test]
fn cancel_kills_the_run() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let session = env.open(None);
    let handle = session.run("<?php while (true) {}");
    assert!(matches!(
        handle.events().recv_timeout(BOOT),
        Ok(RunEvent::Started { .. })
    ));
    thread::sleep(Duration::from_millis(200));
    let cancelled_at = Instant::now();
    handle.cancel();
    let report = handle.wait();
    assert_eq!(report.summary.outcome, Outcome::Cancelled);
    assert!(cancelled_at.elapsed() < Duration::from_secs(2));
}

#[test]
fn timeout_kills_an_endless_loop() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let mut session = env.open(None);
    session.set_timeout(Duration::from_millis(500));
    let report = session.run("<?php while (true) {}").wait();
    assert_eq!(report.summary.outcome, Outcome::TimedOut);
    assert!(report.summary.timings.total < Duration::from_secs(5));
    let report = session.run("<?php 3").wait();
    assert_eq!(report.summary.outcome, Outcome::Ok);
}

#[test]
fn missing_project_is_a_boot_error() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let session = env.open(Some(Path::new("relative/does-not-exist")));
    let project = session.info().project.clone().unwrap();
    assert!(Path::new(&project).is_absolute(), "{project}");
    assert!(matches!(
        session.wait_until_warm(BOOT),
        WarmState::Failed(_)
    ));

    let report = session.run("<?php 1").wait();
    assert_eq!(report.summary.outcome, Outcome::BootFailed);
    let error = report.output.error().expect("boot error event");
    assert_eq!(error.phase, Phase::Boot);
    assert!(
        error
            .exception
            .message
            .contains("Project directory not found"),
        "{}",
        error.exception.message
    );
}

#[test]
fn local_paths_are_canonicalised() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("app")).unwrap();
    let session = env.open(Some(&dir.path().join("app/..")));
    let expected = canonical_project(dir.path());
    assert!(!expected.to_string_lossy().starts_with(r"\\?\"));
    assert_eq!(
        session.info().project.as_deref(),
        Some(expected.to_str().unwrap())
    );
    let report = session.run("<?php getcwd()").wait();
    assert_eq!(
        report.output.result(),
        Some(&Node::String {
            v: expected.to_string_lossy().into_owned(),
            len: expected.as_os_str().len(),
            truncated: false
        })
    );
}

#[test]
fn records_history() {
    let Some(env) = env(fast_options()) else {
        return;
    };
    let session = env.open(None);
    let report = session.run("<?php 1").wait();
    session.record_history("<?php 1", &report.summary).unwrap();
    let history = env.runtime.storage().history(None);
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, "ok");
    assert_eq!(history[0].code, "<?php 1");
}

#[test]
fn laravel_warm_run() {
    let (Some(env), Some(project)) = (env(fast_options()), fixture()) else {
        return;
    };
    let session = env.open(Some(&project));
    warm_pid(&session);
    let report = session.run("<?php App\\Models\\User::count()").wait();
    assert_eq!(report.summary.outcome, Outcome::Ok, "{report:?}");
    assert!(report.summary.timings.warm);
    assert!(matches!(report.output.result(), Some(Node::Int { v }) if *v > 0));
    let ready = report.summary.ready.unwrap();
    assert_eq!(ready.driver, "laravel");
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn measure(label: &str, project: Option<&Path>, code: &str) {
    let Some(cold_env) = env(RuntimeOptions {
        prewarm: false,
        watch: false,
        ..RuntimeOptions::default()
    }) else {
        return;
    };
    let cold = cold_env.open(project);
    let cold_ms: Vec<f64> = (0..5)
        .map(|_| {
            let report = cold.run(code).wait();
            assert_eq!(report.summary.outcome, Outcome::Ok, "{report:?}");
            ms(report.summary.timings.total)
        })
        .collect();

    let warm_env = env(RuntimeOptions {
        watch: false,
        ..RuntimeOptions::default()
    })
    .unwrap();
    let warm = warm_env.open(project);
    let mut boot_ms = Vec::new();
    let warm_ms: Vec<f64> = (0..5)
        .map(|_| {
            warm.wait_until_warm(BOOT);
            let report = warm.run(code).wait();
            assert_eq!(report.summary.outcome, Outcome::Ok, "{report:?}");
            assert!(report.summary.timings.warm);
            boot_ms.push(ms(report.summary.timings.spawn_to_ready.unwrap()));
            ms(report.summary.timings.total)
        })
        .collect();
    eprintln!(
        "{label}: cold {:.1} ms, warm {:.1} ms (spawn->ready {:.1} ms; opcache {})",
        median(cold_ms),
        median(warm_ms),
        median(boot_ms),
        warm.info().opcache
    );
}

#[test]
fn measure_cold_vs_warm() {
    measure("plain PHP", None, "<?php 1 + 1");
    if let Some(project) = fixture() {
        measure(
            "Laravel",
            Some(&project),
            "<?php App\\Models\\User::count()",
        );
    }
}
