//! Finding a local PHP binary and asking it its version.
//!
//! Order: per-project setting, global setting, Herd (macOS; honours `herd isolate` for projects
//! under a Herd-parked folder), then `PATH`. Shell aliases are never consulted. Results are cached
//! for the lifetime of the [`PhpDetector`].

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// Where a PHP binary came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhpSource {
    /// Set explicitly for this run (tab or connection).
    Explicit,
    ProjectSetting,
    GlobalSetting,
    Herd,
    /// `herd which-php` for a site with an isolated PHP version.
    HerdIsolated,
    Path,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpBinary {
    pub path: PathBuf,
    pub source: PhpSource,
}

/// What a PHP binary reports about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpInfo {
    /// `PHP_VERSION`, e.g. `8.4.12`.
    pub version: String,
    /// The OPcache extension can be enabled (so the file cache flags are safe to pass).
    pub opcache: bool,
}

/// Settings that can pin the binary, most specific first.
#[derive(Debug, Clone, Copy, Default)]
pub struct PhpPrefs<'a> {
    pub explicit: Option<&'a str>,
    pub project: Option<&'a str>,
    pub global: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectError {
    /// A configured binary doesn't exist.
    NotFound { value: String, source: PhpSource },
    /// Nothing configured and nothing found.
    NoPhp,
}

impl std::fmt::Display for DetectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound { value, source } => {
                write!(f, "PHP binary {value:?} ({source:?}) was not found")
            }
            Self::NoPhp => f.write_str("no PHP binary found (install PHP or set one in settings)"),
        }
    }
}

impl std::error::Error for DetectError {}

/// Finds and probes PHP binaries. Cheap to share; holds caches behind mutexes.
#[derive(Debug)]
pub struct PhpDetector {
    herd_bin: Option<PathBuf>,
    /// `None` = [`crate::path_env::search_path`].
    search_path: Option<Option<OsString>>,
    probes: Mutex<HashMap<PathBuf, Result<PhpInfo, String>>>,
    herd_sites: Mutex<HashMap<PathBuf, Option<PathBuf>>>,
}

impl Default for PhpDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl PhpDetector {
    /// Uses the real environment: Herd's bin dir on macOS and the merged login-shell `PATH`.
    pub fn new() -> Self {
        let herd_bin = if cfg!(target_os = "macos") {
            dirs::home_dir().map(|home| home.join("Library/Application Support/Herd/bin"))
        } else {
            None
        };
        Self {
            search_path: None,
            ..Self::with_env(herd_bin, None)
        }
    }

    /// Custom Herd bin dir and search path (tests).
    pub fn with_env(herd_bin: Option<PathBuf>, search_path: Option<OsString>) -> Self {
        Self {
            herd_bin,
            search_path: Some(search_path),
            probes: Mutex::default(),
            herd_sites: Mutex::default(),
        }
    }

    /// Picks the binary for a local project (`None` = sandbox).
    pub fn resolve(
        &self,
        prefs: PhpPrefs<'_>,
        project: Option<&Path>,
    ) -> Result<PhpBinary, DetectError> {
        for (value, source) in [
            (prefs.explicit, PhpSource::Explicit),
            (prefs.project, PhpSource::ProjectSetting),
            (prefs.global, PhpSource::GlobalSetting),
        ] {
            if let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) {
                return self
                    .lookup(value)
                    .map(|path| PhpBinary { path, source })
                    .ok_or(DetectError::NotFound {
                        value: value.into(),
                        source,
                    });
            }
        }
        self.detect(project).ok_or(DetectError::NoPhp)
    }

    /// Herd, then `PATH`.
    pub fn detect(&self, project: Option<&Path>) -> Option<PhpBinary> {
        if let Some(bin) = &self.herd_bin {
            if let Some(path) = project.and_then(|p| self.herd_isolated(bin, p)) {
                return Some(PhpBinary {
                    path,
                    source: PhpSource::HerdIsolated,
                });
            }
            let php = bin.join(exe("php"));
            if php.is_file() {
                return Some(PhpBinary {
                    path: php,
                    source: PhpSource::Herd,
                });
            }
        }
        self.which(&exe("php")).map(|path| PhpBinary {
            path,
            source: PhpSource::Path,
        })
    }

    /// Runs the binary once to read its version and OPcache support. Cached per path.
    pub fn probe(&self, php: &Path) -> Result<PhpInfo, String> {
        if let Some(hit) = self.probes.lock().unwrap().get(php) {
            return hit.clone();
        }
        let info = probe(php);
        self.probes
            .lock()
            .unwrap()
            .insert(php.to_owned(), info.clone());
        info
    }

    /// A path (absolute or relative to nothing) or a bare name looked up on the search path.
    fn lookup(&self, value: &str) -> Option<PathBuf> {
        let path = Path::new(value);
        if path.components().count() > 1 || path.is_absolute() {
            return path.is_file().then(|| path.to_owned());
        }
        self.which(value)
    }

    fn which(&self, name: &str) -> Option<PathBuf> {
        let Some(search_path) = &self.search_path else {
            return crate::path_env::which(name);
        };
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        which::which_in(name, search_path.as_ref(), cwd).ok()
    }

    /// `herd which-php <dir>` when `dir` is inside a Herd-parked folder. Cached per dir.
    fn herd_isolated(&self, bin: &Path, project: &Path) -> Option<PathBuf> {
        if let Some(hit) = self.herd_sites.lock().unwrap().get(project) {
            return hit.clone();
        }
        let found = herd_parked(bin, project)
            .then(|| herd_which_php(bin, project))
            .flatten();
        self.herd_sites
            .lock()
            .unwrap()
            .insert(project.to_owned(), found.clone());
        found
    }
}

/// Whether `project` sits under one of Herd's parked paths (`config/valet/config.json`).
fn herd_parked(bin: &Path, project: &Path) -> bool {
    let Some(config) = bin
        .parent()
        .map(|herd| herd.join("config/valet/config.json"))
    else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(config) else {
        return false;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    json["paths"].as_array().is_some_and(|paths| {
        paths
            .iter()
            .filter_map(|p| p.as_str())
            .any(|p| project.starts_with(p.trim_end_matches('/')))
    })
}

fn herd_which_php(bin: &Path, project: &Path) -> Option<PathBuf> {
    let herd = bin.join("herd");
    if !herd.is_file() {
        return None;
    }
    let out = Command::new(herd)
        .arg("which-php")
        .arg(project)
        .current_dir(project)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let path = PathBuf::from(text.lines().rev().find(|l| !l.trim().is_empty())?.trim());
    (out.status.success() && path.is_file()).then_some(path)
}

fn probe(php: &Path) -> Result<PhpInfo, String> {
    let out = Command::new(php)
        .args([
            "-r",
            r#"echo PHP_VERSION, "\n", extension_loaded("Zend OPcache") ? 1 : 0;"#,
        ])
        .output()
        .map_err(|e| format!("{}: {e}", php.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    match (lines.next(), lines.next()) {
        (Some(version), Some(opcache)) if out.status.success() && !version.is_empty() => {
            Ok(PhpInfo {
                version: version.trim().to_owned(),
                opcache: opcache.trim() == "1",
            })
        }
        _ => Err(format!(
            "{} did not report a version: {}",
            php.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real_php() -> Option<PathBuf> {
        let php = std::env::var_os("TINKER_PHP")
            .map(PathBuf::from)
            .or_else(|| PhpDetector::new().detect(None).map(|b| b.path))?;
        php.is_file().then_some(php)
    }

    #[cfg(unix)]
    fn script(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn settings_win_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("php-a");
        let b = dir.path().join("php-b");
        std::fs::write(&a, "").unwrap();
        std::fs::write(&b, "").unwrap();
        let detector = PhpDetector::with_env(None, Some(OsString::new()));
        let (a_str, b_str) = (a.to_str().unwrap(), b.to_str().unwrap());

        let found = detector
            .resolve(
                PhpPrefs {
                    explicit: None,
                    project: Some(a_str),
                    global: Some(b_str),
                },
                None,
            )
            .unwrap();
        assert_eq!(
            found,
            PhpBinary {
                path: a.clone(),
                source: PhpSource::ProjectSetting
            }
        );

        let found = detector
            .resolve(
                PhpPrefs {
                    global: Some(b_str),
                    ..PhpPrefs::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(found.source, PhpSource::GlobalSetting);

        let missing = detector.resolve(
            PhpPrefs {
                project: Some("/nope/php"),
                ..PhpPrefs::default()
            },
            None,
        );
        assert!(matches!(
            missing,
            Err(DetectError::NotFound {
                source: PhpSource::ProjectSetting,
                ..
            })
        ));
        assert_eq!(
            detector.resolve(PhpPrefs::default(), None),
            Err(DetectError::NoPhp)
        );
    }

    #[cfg(unix)]
    #[test]
    fn falls_back_from_herd_to_path() {
        let dir = tempfile::tempdir().unwrap();
        let path_dir = dir.path().join("bin");
        std::fs::create_dir(&path_dir).unwrap();
        script(&path_dir.join("php"), "exit 0");
        let herd = dir.path().join("Herd/bin");
        std::fs::create_dir_all(&herd).unwrap();

        let detector = PhpDetector::with_env(Some(herd.clone()), Some(path_dir.clone().into()));
        assert_eq!(detector.detect(None).unwrap().source, PhpSource::Path);

        script(&herd.join("php"), "exit 0");
        let found = PhpDetector::with_env(Some(herd.clone()), Some(path_dir.into()))
            .detect(None)
            .unwrap();
        assert_eq!(
            found,
            PhpBinary {
                path: herd.join("php"),
                source: PhpSource::Herd
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn herd_isolated_version_for_parked_projects() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let herd = root.join("Herd/bin");
        let sites = root.join("Sites");
        let project = sites.join("app");
        let other = root.join("elsewhere");
        for d in [&herd, &project, &other, &root.join("Herd/config/valet")] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(
            root.join("Herd/config/valet/config.json"),
            format!(r#"{{"paths":["{}/"]}}"#, sites.display()),
        )
        .unwrap();
        script(&herd.join("php"), "exit 0");
        script(&herd.join("php83"), "exit 0");
        script(
            &herd.join("herd"),
            &format!("echo '{}'", herd.join("php83").display()),
        );

        let detector = PhpDetector::with_env(Some(herd.clone()), Some(OsString::new()));
        assert_eq!(
            detector.detect(Some(&project)).unwrap(),
            PhpBinary {
                path: herd.join("php83"),
                source: PhpSource::HerdIsolated
            }
        );
        // Not parked: `herd which-php` isn't consulted.
        assert_eq!(
            detector.detect(Some(&other)).unwrap().source,
            PhpSource::Herd
        );
        // Cached: removing the script doesn't change the answer.
        std::fs::remove_file(herd.join("herd")).unwrap();
        assert_eq!(
            detector.detect(Some(&project)).unwrap().source,
            PhpSource::HerdIsolated
        );
    }

    #[test]
    fn probes_version_and_opcache() {
        let Some(php) = real_php() else {
            eprintln!("skipping: no PHP found");
            return;
        };
        let detector = PhpDetector::new();
        let info = detector.probe(&php).unwrap();
        assert!(info.version.starts_with('8'), "{info:?}");
        assert_eq!(detector.probe(&php).unwrap(), info);
        assert!(detector.probe(Path::new("/nope/php")).is_err());
    }
}
