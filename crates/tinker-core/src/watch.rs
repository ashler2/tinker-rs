//! Debounced project file watching, used to throw away a warm worker that booted old code.

use notify::event::ModifyKind;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

/// Top-level folders whose changes never affect a fresh boot (or are written by runs).
const IGNORED_DIRS: [&str; 5] = ["vendor", "storage", "node_modules", ".git", ".tinker-rs"];
/// Nested folders ignored by relative path.
const IGNORED_PATHS: [&str; 1] = ["bootstrap/cache"];
/// Files that runs themselves write (SQLite databases and journals, logs, editor swap files).
const IGNORED_EXTENSIONS: [&str; 7] = [
    "sqlite",
    "sqlite-journal",
    "sqlite-wal",
    "sqlite-shm",
    "db-journal",
    "log",
    "swp",
];

/// Whether a change at `path` (inside `root`) can be ignored.
pub fn is_ignored(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return true;
    };
    let mut components = rel.components();
    let Some(first) = components.next() else {
        return true; // the root itself (metadata change)
    };
    if IGNORED_DIRS.iter().any(|d| first.as_os_str() == *d) {
        return true;
    }
    if IGNORED_PATHS.iter().any(|p| rel.starts_with(p)) {
        return true;
    }
    let name = rel
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    name.ends_with('~')
        || IGNORED_EXTENSIONS
            .iter()
            .any(|ext| name.ends_with(&format!(".{ext}")))
}

/// Whether `event` can change what a fresh boot sees. Windows reports a folder as modified when
/// its timestamps change (files inside it read or written); changes to the files themselves
/// arrive as their own events.
fn is_relevant(root: &Path, event: &notify::Event) -> bool {
    match event.kind {
        EventKind::Access(_) => false,
        EventKind::Modify(ModifyKind::Name(_)) => event.paths.iter().any(|p| !is_ignored(root, p)),
        EventKind::Modify(_) => event
            .paths
            .iter()
            .any(|p| !is_ignored(root, p) && !p.is_dir()),
        _ => event.paths.iter().any(|p| !is_ignored(root, p)),
    }
}

/// Watches a project until dropped. `on_change` runs on the first relevant change of a burst,
/// `on_settled` once the burst has been quiet for the debounce period.
pub struct ProjectWatcher {
    _watcher: RecommendedWatcher,
}

impl ProjectWatcher {
    pub fn start(
        root: &Path,
        debounce: Duration,
        on_change: impl Fn() + Send + 'static,
        on_settled: impl Fn() + Send + 'static,
    ) -> notify::Result<Self> {
        let root: PathBuf = root.to_owned();
        let (tx, rx) = mpsc::channel::<()>();
        let filter_root = root.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if let Ok(event) = event
                    && is_relevant(&filter_root, &event)
                {
                    let _ = tx.send(());
                }
            })?;

        // The root itself non-recursively, plus each top-level folder that isn't ignored. This
        // keeps inotify from walking vendor/ and node_modules/ on Linux. Folders created later
        // still show up as a change in the root.
        watcher.watch(&root, RecursiveMode::NonRecursive)?;
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if path.is_dir() && !is_ignored(&root, &path.join("x")) {
                    let _ = watcher.watch(&path, RecursiveMode::Recursive);
                }
            }
        }

        thread::Builder::new()
            .name("tinker-watch".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    on_change();
                    loop {
                        match rx.recv_timeout(debounce) {
                            Ok(()) => continue,
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    on_settled();
                }
            })
            .map_err(|e| notify::Error::generic(&e.to_string()))?;

        Ok(Self { _watcher: watcher })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    #[test]
    fn ignores_vendor_storage_and_run_artifacts() {
        let root = Path::new("/p");
        for ignored in [
            "/p",
            "/p/vendor/x/y.php",
            "/p/storage/logs/laravel.log",
            "/p/node_modules/a",
            "/p/.git/index",
            "/p/bootstrap/cache/config.php",
            "/p/database/database.sqlite",
            "/p/database/database.sqlite-journal",
            "/p/app/Foo.php~",
            "/elsewhere/app.php",
        ] {
            assert!(is_ignored(root, Path::new(ignored)), "{ignored}");
        }
        for watched in [
            "/p/app/Models/User.php",
            "/p/.env",
            "/p/bootstrap/app.php",
            "/p/composer.json",
            "/p/config/app.php",
        ] {
            assert!(!is_ignored(root, Path::new(watched)), "{watched}");
        }
    }

    #[test]
    fn folder_timestamp_changes_are_not_relevant() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/Foo.php"), "<?php").unwrap();
        let event = |kind, path: &str| notify::Event::new(kind).add_path(root.join(path));
        let modify = EventKind::Modify(ModifyKind::Any);
        assert!(!is_relevant(root, &event(modify, "src")));
        assert!(is_relevant(root, &event(modify, "src/Foo.php")));
        assert!(is_relevant(
            root,
            &event(
                EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::Any)),
                "src"
            )
        ));
        assert!(is_relevant(
            root,
            &event(EventKind::Create(notify::event::CreateKind::Folder), "src")
        ));
        assert!(!is_relevant(root, &event(modify, "vendor/x.php")));
    }

    fn wait_for(what: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if what() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn reports_changes_once_per_burst() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::create_dir_all(root.join("vendor")).unwrap();
        let changes = Arc::new(AtomicUsize::new(0));
        let settled = Arc::new(AtomicUsize::new(0));
        let (c, s) = (changes.clone(), settled.clone());
        let _watcher = ProjectWatcher::start(
            &root,
            Duration::from_millis(150),
            move || {
                c.fetch_add(1, Ordering::SeqCst);
            },
            move || {
                s.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap();
        // FSEvents may replay the setup above shortly after the watch starts.
        thread::sleep(Duration::from_millis(600));
        changes.store(0, Ordering::SeqCst);
        settled.store(0, Ordering::SeqCst);

        std::fs::write(root.join("vendor/ignored.php"), "<?php").unwrap();
        thread::sleep(Duration::from_millis(500));
        assert_eq!(changes.load(Ordering::SeqCst), 0);

        for i in 0..5 {
            std::fs::write(root.join("app/User.php"), format!("<?php // {i}")).unwrap();
        }
        assert!(wait_for(|| settled.load(Ordering::SeqCst) == 1));
        assert_eq!(changes.load(Ordering::SeqCst), 1);
    }
}
