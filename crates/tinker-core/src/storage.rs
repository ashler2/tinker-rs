//! Settings, connections, recent projects, per-project settings, run history and snippets, as
//! versioned JSON files written atomically.
//!
//! Layout (each dir overridable with [`Storage::at`] for tests):
//!
//! ```text
//! <config>/settings.json          Settings
//! <config>/connections.json       saved connections
//! <config>/snippets/*.php         global snippets
//! <data>/recent-projects.json
//! <data>/project-settings.json    per-project settings, keyed by project path
//! <data>/history/<key>.json       last 50 runs per project (or `sandbox`)
//! <cache>/opcache                 OPcache file cache for local PHP
//! ```
//!
//! Unreadable files are moved aside to `<name>.bad` and defaults are used, so a corrupt file never
//! blocks start-up or gets silently overwritten.

use crate::environment::Environment;
use crate::snippets::{self, Snippet};
use crate::transport::Connection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// File format version written by this build.
pub const FORMAT_VERSION: u32 = 1;
/// Unstarred runs kept per project.
pub const HISTORY_LIMIT: usize = 50;
/// Entries kept in the recent-projects list.
pub const RECENT_LIMIT: usize = 20;

const APP_DIR: &str = "tinker-rs";

/// App settings (`settings.json`). Unknown or missing fields fall back to defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Global PHP binary (path or name on `PATH`); `None` = detect.
    pub php: Option<String>,
    /// Opens `file:line` in an editor; `{file}` and `{line}` are substituted.
    pub editor_url: String,
    pub font_size: f32,
    /// Run automatically while typing (never over SSH).
    pub auto_run: bool,
    /// Suggest completions while typing (Ctrl+Space works either way).
    pub autocomplete: bool,
    /// Ask a long-lived PHP process about classes for `->` and `::` completions.
    pub introspection: bool,
    pub run_timeout_secs: u64,
    /// Rows shown for a top-level list result (applies to newly opened tabs).
    pub max_rows: u32,
    /// Queries slower than this (ms) are flagged in the Queries tab.
    pub slow_query_ms: f64,
    /// Action name -> keystroke, in gpui notation (`secondary` = Cmd on macOS, Ctrl elsewhere).
    pub shortcuts: BTreeMap<String, String>,
    pub theme: ThemeChoice,
}

/// Light or dark appearance; `System` follows the OS.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl Default for Settings {
    fn default() -> Self {
        let shortcuts = [
            ("run", "secondary-r"),
            ("clear_output", "secondary-k"),
            ("new_tab", "secondary-t"),
            ("close_tab", "secondary-w"),
            ("open_project", "secondary-o"),
            ("command_palette", "secondary-shift-p"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        Self {
            php: None,
            editor_url: "phpstorm://open?file={file}&line={line}".into(),
            font_size: 14.0,
            auto_run: false,
            autocomplete: true,
            introspection: true,
            run_timeout_secs: 30,
            max_rows: crate::protocol::DEFAULT_MAX_ROWS,
            slow_query_ms: 100.0,
            shortcuts,
            theme: ThemeChoice::System,
        }
    }
}

impl Settings {
    /// The editor URL for a location, with the file path percent-encoded.
    pub fn editor_link(&self, file: &str, line: u32) -> String {
        self.editor_url
            .replace("{file}", &percent_encode(file))
            .replace("{line}", &line.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSettings {
    /// PHP binary for this project; beats the global setting.
    pub php: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProject {
    pub path: String,
    /// Unix time in milliseconds.
    pub opened_at: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub code: String,
    /// Unix time in milliseconds.
    pub time: u64,
    /// `ok`, `error`, `exit`, `cancelled`, `timeout`, `boot_error` or `failed`.
    pub status: String,
    /// Run duration in ms (PHP's own when known, else the round trip).
    pub duration_ms: f64,
    /// Starred runs are never trimmed.
    #[serde(default)]
    pub starred: bool,
    /// Name of the connection it ran on.
    #[serde(default)]
    pub connection: Option<String>,
    #[serde(default)]
    pub env: Option<Environment>,
}

#[derive(Serialize, Deserialize)]
struct Versioned<T> {
    version: u32,
    #[serde(flatten)]
    data: T,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ConnectionsFile {
    connections: Vec<Connection>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct RecentFile {
    projects: Vec<RecentProject>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ProjectSettingsFile {
    projects: BTreeMap<String, ProjectSettings>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct HistoryFile {
    key: String,
    entries: Vec<HistoryEntry>,
}

/// Handle to the app's files. Cheap to clone; read-modify-write calls are serialised.
#[derive(Debug, Clone)]
pub struct Storage {
    config_dir: PathBuf,
    data_dir: PathBuf,
    cache_dir: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl Storage {
    /// The OS locations: e.g. on macOS `~/Library/Application Support/tinker-rs` for config and
    /// data, `~/Library/Caches/tinker-rs` for the cache.
    pub fn from_os_dirs() -> io::Result<Self> {
        let missing = || io::Error::new(io::ErrorKind::NotFound, "no home directory");
        let config = dirs::config_dir().ok_or_else(missing)?.join(APP_DIR);
        let data = dirs::data_dir().ok_or_else(missing)?.join(APP_DIR);
        let cache = dirs::cache_dir().ok_or_else(missing)?.join(APP_DIR);
        Ok(Self::with_dirs(config, data, cache))
    }

    /// Everything under one base dir (`config/`, `data/`, `cache/`). For tests and portable use.
    pub fn at(base: impl AsRef<Path>) -> Self {
        let base = base.as_ref();
        Self::with_dirs(base.join("config"), base.join("data"), base.join("cache"))
    }

    pub fn with_dirs(config: PathBuf, data: PathBuf, cache: PathBuf) -> Self {
        Self {
            config_dir: config,
            data_dir: data,
            cache_dir: cache,
            lock: Arc::default(),
        }
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// OPcache file cache dir (created on demand).
    pub fn opcache_dir(&self) -> io::Result<PathBuf> {
        let dir = self.cache_dir.join("opcache");
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    pub fn global_snippets_dir(&self) -> PathBuf {
        self.config_dir.join("snippets")
    }

    /// Where new project snippets are saved.
    pub fn project_snippets_dir(project: &Path) -> PathBuf {
        project.join(".tinker-rs/snippets")
    }

    pub fn settings(&self) -> Settings {
        read(&self.config_dir.join("settings.json"))
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        write(&self.config_dir.join("settings.json"), settings)
    }

    pub fn connections(&self) -> Vec<Connection> {
        read::<ConnectionsFile>(&self.config_dir.join("connections.json")).connections
    }

    pub fn save_connections(&self, connections: &[Connection]) -> io::Result<()> {
        write(
            &self.config_dir.join("connections.json"),
            &ConnectionsFile {
                connections: connections.to_vec(),
            },
        )
    }

    /// Newest first.
    pub fn recent_projects(&self) -> Vec<RecentProject> {
        read::<RecentFile>(&self.recent_path()).projects
    }

    /// Moves `path` to the top of the recent list.
    pub fn touch_recent_project(&self, path: &str) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap();
        let mut file: RecentFile = read(&self.recent_path());
        file.projects.retain(|p| p.path != path);
        file.projects.insert(
            0,
            RecentProject {
                path: path.to_owned(),
                opened_at: now_ms(),
            },
        );
        file.projects.truncate(RECENT_LIMIT);
        write(&self.recent_path(), &file)
    }

    pub fn remove_recent_project(&self, path: &str) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap();
        let mut file: RecentFile = read(&self.recent_path());
        file.projects.retain(|p| p.path != path);
        write(&self.recent_path(), &file)
    }

    fn recent_path(&self) -> PathBuf {
        self.data_dir.join("recent-projects.json")
    }

    pub fn project_settings(&self, project: &str) -> ProjectSettings {
        read::<ProjectSettingsFile>(&self.project_settings_path())
            .projects
            .remove(project)
            .unwrap_or_default()
    }

    pub fn save_project_settings(
        &self,
        project: &str,
        settings: &ProjectSettings,
    ) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap();
        let path = self.project_settings_path();
        let mut file: ProjectSettingsFile = read(&path);
        if settings == &ProjectSettings::default() {
            file.projects.remove(project);
        } else {
            file.projects.insert(project.to_owned(), settings.clone());
        }
        write(&path, &file)
    }

    fn project_settings_path(&self) -> PathBuf {
        self.data_dir.join("project-settings.json")
    }

    /// Runs for `key` (a project path, a remote target key, or `None` for the sandbox), newest
    /// first.
    pub fn history(&self, key: Option<&str>) -> Vec<HistoryEntry> {
        read::<HistoryFile>(&self.history_path(key)).entries
    }

    /// Adds a run, dropping the oldest unstarred runs beyond [`HISTORY_LIMIT`] entries.
    pub fn append_history(&self, key: Option<&str>, entry: HistoryEntry) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap();
        let path = self.history_path(key);
        let mut file: HistoryFile = read(&path);
        file.key = key.unwrap_or("sandbox").to_owned();
        file.entries.insert(0, entry);
        let mut excess = file.entries.len().saturating_sub(HISTORY_LIMIT);
        let mut i = file.entries.len();
        while excess > 0 && i > 0 {
            i -= 1;
            if !file.entries[i].starred {
                file.entries.remove(i);
                excess -= 1;
            }
        }
        write(&path, &file)
    }

    /// Stars or unstars the run recorded at `time`. Returns whether one was found.
    pub fn set_history_starred(
        &self,
        key: Option<&str>,
        time: u64,
        starred: bool,
    ) -> io::Result<bool> {
        let _guard = self.lock.lock().unwrap();
        let path = self.history_path(key);
        let mut file: HistoryFile = read(&path);
        let mut found = false;
        for entry in file.entries.iter_mut().filter(|e| e.time == time) {
            entry.starred = starred;
            found = true;
        }
        if found {
            write(&path, &file)?;
        }
        Ok(found)
    }

    pub fn clear_history(&self, key: Option<&str>) -> io::Result<()> {
        match std::fs::remove_file(self.history_path(key)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn history_path(&self, key: Option<&str>) -> PathBuf {
        let name = match key {
            None => "sandbox".to_owned(),
            Some(key) => format!("{:016x}", fnv1a(key.as_bytes())),
        };
        self.data_dir.join("history").join(format!("{name}.json"))
    }

    /// Project snippets (`.tinker-rs/snippets`, `.tinkerwell/snippets`) then global ones, each
    /// group sorted by label.
    pub fn snippets(&self, project: Option<&Path>) -> Vec<Snippet> {
        let mut all = Vec::new();
        if let Some(project) = project {
            for dir in [".tinker-rs/snippets", ".tinkerwell/snippets"] {
                all.extend(snippets::load_dir(
                    &project.join(dir),
                    snippets::SnippetScope::Project,
                ));
            }
        }
        all.sort_by_key(|s| s.label.to_lowercase());
        let mut global =
            snippets::load_dir(&self.global_snippets_dir(), snippets::SnippetScope::Global);
        global.sort_by_key(|s| s.label.to_lowercase());
        all.extend(global);
        all
    }
}

fn read<T: DeserializeOwned + Default>(path: &Path) -> T {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) => return T::default(),
    };
    match serde_json::from_str::<Versioned<T>>(&text) {
        Ok(file) => file.data,
        Err(_) => {
            let _ = std::fs::rename(path, path.with_extension("json.bad"));
            T::default()
        }
    }
}

fn write<T: Serialize>(path: &Path, data: &T) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(&Versioned {
        version: FORMAT_VERSION,
        data,
    })
    .map_err(io::Error::other)?;
    write_atomic(path, &json)
}

/// Writes to a temp file next to `path`, syncs, then renames over it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tmp = dir.join(format!(
        ".{}.{}-{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Stable 64-bit FNV-1a, for file names derived from paths.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~:".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::ConnectionKind;

    fn storage() -> (tempfile::TempDir, Storage) {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::at(dir.path());
        (dir, storage)
    }

    #[test]
    fn settings_round_trip_and_default() {
        let (_dir, storage) = storage();
        assert_eq!(storage.settings(), Settings::default());
        assert_eq!(storage.settings().run_timeout_secs, 30);

        let mut settings = Settings {
            php: Some("/opt/php".into()),
            font_size: 16.0,
            theme: ThemeChoice::Light,
            ..Settings::default()
        };
        settings
            .shortcuts
            .insert("run".into(), "secondary-enter".into());
        storage.save_settings(&settings).unwrap();
        assert_eq!(storage.settings(), settings);

        let text = std::fs::read_to_string(storage.config_dir().join("settings.json")).unwrap();
        assert!(text.contains("\"version\": 1"), "{text}");
        assert!(text.contains("\"theme\": \"light\""), "{text}");
    }

    #[test]
    fn missing_fields_use_defaults_and_corrupt_files_are_kept_aside() {
        let (_dir, storage) = storage();
        let path = storage.config_dir().join("settings.json");
        std::fs::create_dir_all(storage.config_dir()).unwrap();
        std::fs::write(&path, r#"{"version":1,"font_size":18}"#).unwrap();
        let settings = storage.settings();
        assert_eq!(settings.font_size, 18.0);
        assert_eq!(settings.editor_url, Settings::default().editor_url);
        assert_eq!(settings.theme, ThemeChoice::System);
        assert_eq!(settings.slow_query_ms, 100.0);

        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(storage.settings(), Settings::default());
        assert!(path.with_extension("json.bad").exists());
        assert!(!path.exists());
    }

    #[test]
    fn editor_link_substitutes_and_encodes() {
        let settings = Settings::default();
        assert_eq!(
            settings.editor_link("/a b/User.php", 12),
            "phpstorm://open?file=/a%20b/User.php&line=12"
        );
    }

    #[test]
    fn connections_round_trip() {
        let (_dir, storage) = storage();
        let connections = vec![Connection {
            name: "Sail".into(),
            kind: ConnectionKind::Docker {
                container: "app".into(),
                user: None,
            },
            project_path: Some("/var/www/html".into()),
            php: None,
            env: None,
            confirm_writes: false,
        }];
        storage.save_connections(&connections).unwrap();
        assert_eq!(storage.connections(), connections);
    }

    #[test]
    fn recent_projects_are_deduped_newest_first_and_capped() {
        let (_dir, storage) = storage();
        for i in 0..25 {
            storage.touch_recent_project(&format!("/p/{i}")).unwrap();
        }
        storage.touch_recent_project("/p/10").unwrap();
        let recent = storage.recent_projects();
        assert_eq!(recent.len(), RECENT_LIMIT);
        assert_eq!(recent[0].path, "/p/10");
        assert_eq!(recent[1].path, "/p/24");
        assert_eq!(recent.iter().filter(|p| p.path == "/p/10").count(), 1);
        storage.remove_recent_project("/p/10").unwrap();
        assert_eq!(storage.recent_projects()[0].path, "/p/24");
    }

    #[test]
    fn project_settings_round_trip() {
        let (_dir, storage) = storage();
        assert_eq!(storage.project_settings("/a"), ProjectSettings::default());
        let settings = ProjectSettings {
            php: Some("php83".into()),
        };
        storage.save_project_settings("/a", &settings).unwrap();
        assert_eq!(storage.project_settings("/a"), settings);
        assert_eq!(storage.project_settings("/b"), ProjectSettings::default());
        storage
            .save_project_settings("/a", &ProjectSettings::default())
            .unwrap();
        assert_eq!(storage.project_settings("/a"), ProjectSettings::default());
    }

    #[test]
    fn history_keeps_last_fifty_per_project() {
        let (_dir, storage) = storage();
        for i in 0..55 {
            storage
                .append_history(
                    Some("/app"),
                    HistoryEntry {
                        code: format!("{i};"),
                        time: i,
                        status: "ok".into(),
                        duration_ms: 1.5,
                        ..HistoryEntry::default()
                    },
                )
                .unwrap();
        }
        let entry = HistoryEntry {
            code: "sandbox".into(),
            time: 0,
            status: "error".into(),
            duration_ms: 0.0,
            ..HistoryEntry::default()
        };
        storage.append_history(None, entry.clone()).unwrap();

        let history = storage.history(Some("/app"));
        assert_eq!(history.len(), HISTORY_LIMIT);
        assert_eq!(history[0].code, "54;");
        assert_eq!(history[49].code, "5;");
        assert_eq!(storage.history(None), vec![entry]);
        assert!(storage.history(Some("/other")).is_empty());

        storage.clear_history(Some("/app")).unwrap();
        assert!(storage.history(Some("/app")).is_empty());
        storage.clear_history(Some("/app")).unwrap();
    }

    fn run(time: u64) -> HistoryEntry {
        HistoryEntry {
            code: format!("{time};"),
            time,
            status: "ok".into(),
            ..HistoryEntry::default()
        }
    }

    #[test]
    fn trimming_skips_starred_runs_and_stars_persist() {
        let (_dir, storage) = storage();
        for time in 0..10 {
            storage.append_history(Some("/app"), run(time)).unwrap();
        }
        assert!(storage.set_history_starred(Some("/app"), 2, true).unwrap());
        assert!(storage.set_history_starred(Some("/app"), 5, true).unwrap());
        assert!(!storage.set_history_starred(Some("/app"), 99, true).unwrap());
        for time in 10..70 {
            storage.append_history(Some("/app"), run(time)).unwrap();
        }

        let reloaded = Storage::at(storage.config_dir().parent().unwrap());
        let history = reloaded.history(Some("/app"));
        assert_eq!(history.len(), HISTORY_LIMIT);
        let times: Vec<u64> = history.iter().map(|e| e.time).collect();
        assert_eq!(times[..48], (22..70).rev().collect::<Vec<_>>()[..]);
        assert_eq!(times[48..], [5, 2]);
        assert!(history[48].starred && history[49].starred);
        assert_eq!(history.iter().filter(|e| e.starred).count(), 2);

        reloaded
            .set_history_starred(Some("/app"), 5, false)
            .unwrap();
        reloaded.append_history(Some("/app"), run(70)).unwrap();
        let times: Vec<u64> = reloaded
            .history(Some("/app"))
            .iter()
            .map(|e| e.time)
            .collect();
        assert_eq!(times.len(), HISTORY_LIMIT);
        assert!(!times.contains(&5) && times.contains(&2));
    }

    #[test]
    fn starred_runs_beyond_the_limit_are_all_kept() {
        let (_dir, storage) = storage();
        for time in 0..55 {
            storage
                .append_history(
                    None,
                    HistoryEntry {
                        starred: true,
                        ..run(time)
                    },
                )
                .unwrap();
        }
        storage.append_history(None, run(55)).unwrap();
        let history = storage.history(None);
        assert_eq!(history.len(), 55);
        assert!(history.iter().all(|e| e.starred));
    }

    #[test]
    fn old_files_still_load() {
        let (_dir, storage) = storage();
        std::fs::create_dir_all(storage.data_dir().join("history")).unwrap();
        std::fs::write(
            storage.history_path(None),
            r#"{"version":1,"key":"sandbox","entries":[
                {"code":"1;","time":7,"status":"ok","duration_ms":2.5}
            ]}"#,
        )
        .unwrap();
        let entry = &storage.history(None)[0];
        assert_eq!((entry.time, entry.starred), (7, false));
        assert_eq!((entry.connection.clone(), entry.env), (None, None));

        std::fs::create_dir_all(storage.config_dir()).unwrap();
        std::fs::write(
            storage.config_dir().join("connections.json"),
            r#"{"version":1,"connections":[{"name":"Prod","kind":"ssh","host":"prod"}]}"#,
        )
        .unwrap();
        let connections = storage.connections();
        assert_eq!(connections[0].env, None);
        assert!(!connections[0].confirm_writes);

        std::fs::write(
            storage.config_dir().join("settings.json"),
            r#"{"version":1,"font_size":15,"max_rows":10}"#,
        )
        .unwrap();
        assert_eq!(storage.settings().slow_query_ms, 100.0);
    }

    #[test]
    fn history_entries_round_trip_new_fields() {
        let (_dir, storage) = storage();
        let entry = HistoryEntry {
            starred: true,
            connection: Some("Prod".into()),
            env: Some(Environment::Production),
            ..run(1)
        };
        storage
            .append_history(Some("ssh:prod"), entry.clone())
            .unwrap();
        assert_eq!(storage.history(Some("ssh:prod")), [entry]);
    }

    #[test]
    fn atomic_write_leaves_no_temp_files() {
        let (dir, _) = storage();
        let path = dir.path().join("nested/file.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["file.json"]);
    }

    #[test]
    fn opcache_dir_is_created_under_cache() {
        let (_dir, storage) = storage();
        let dir = storage.opcache_dir().unwrap();
        assert!(dir.is_dir());
        assert!(dir.starts_with(storage.cache_dir()));
    }
}
