//! Finds PHP projects in Herd's parked folders by reading files only (no processes).

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundProject {
    /// Directory name.
    pub name: String,
    pub path: PathBuf,
    /// Framework name and `major.minor` from `composer.lock`, e.g. `("Laravel", "13.2")`.
    pub framework: Option<(String, String)>,
    /// The `require.php` constraint from `composer.json`, e.g. `^8.2`.
    pub php: Option<String>,
}

impl FoundProject {
    /// `Laravel 13`, `Testbench 10`.
    pub fn framework_label(&self) -> Option<String> {
        let (name, version) = self.framework.as_ref()?;
        let major = version.split('.').next().unwrap_or(version);
        Some(format!("{name} {major}"))
    }
}

/// Herd's valet config (`config/valet/config.json`) on this machine, if Herd's folder exists.
pub fn herd_config_path() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    let path = if cfg!(target_os = "windows") {
        home.join(".config/herd/config/valet/config.json")
    } else {
        home.join("Library/Application Support/Herd/config/valet/config.json")
    };
    path.is_file().then_some(path)
}

/// The parked folders listed in a Herd valet config, trailing slashes removed and deduplicated.
/// A missing or unreadable config gives none.
pub fn herd_parked_paths(config: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(config) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    json["paths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|p| {
            let trimmed = p.trim_end_matches(['/', '\\']);
            PathBuf::from(if trimmed.is_empty() { p } else { trimmed })
        })
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

/// Directories one level inside `parked_paths` that have a `composer.json`, sorted by name
/// (case-insensitive). Hidden directories are skipped.
pub fn discover(parked_paths: &[PathBuf]) -> Vec<FoundProject> {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for parked in parked_paths {
        let Ok(entries) = std::fs::read_dir(parked) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.')
                || !path.join("composer.json").is_file()
                || !seen.insert(path.clone())
            {
                continue;
            }
            found.push(inspect(name, path));
        }
    }
    found.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.path.cmp(&b.path))
    });
    found
}

fn inspect(name: String, path: PathBuf) -> FoundProject {
    let php = read_json(&path.join("composer.json")).and_then(|json| {
        json["require"]["php"]
            .as_str()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    });
    let framework = read_json(&path.join("composer.lock")).and_then(|lock| framework(&lock));
    FoundProject {
        name,
        path,
        framework,
        php,
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Laravel when it's a runtime dependency; otherwise Testbench (a package's dev setup also locks
/// `laravel/framework`).
fn framework(lock: &Value) -> Option<(String, String)> {
    let version = |section: &str, package: &str| {
        lock[section]
            .as_array()?
            .iter()
            .find(|p| p["name"] == package)
            .and_then(|p| p["version"].as_str())
            .and_then(major_minor)
    };
    let found = |name: &str, v: String| Some((name.to_owned(), v));
    if let Some(v) = version("packages", "laravel/framework") {
        return found("Laravel", v);
    }
    for section in ["packages", "packages-dev"] {
        if let Some(v) = version(section, "orchestra/testbench") {
            return found("Testbench", v);
        }
    }
    version("packages-dev", "laravel/framework").and_then(|v| found("Laravel", v))
}

fn major_minor(version: &str) -> Option<String> {
    let mut parts = version.trim_start_matches(['v', 'V']).split('.');
    let major = parts
        .next()
        .filter(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty())?;
    match parts
        .next()
        .filter(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty())
    {
        Some(minor) => Some(format!("{major}.{minor}")),
        None => Some(major.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project(root: &Path, name: &str, php: Option<&str>, lock: Option<&str>) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        let require = php.map_or(String::new(), |p| format!(r#""php": "{p}""#));
        fs::write(
            dir.join("composer.json"),
            format!(r#"{{"require": {{{require}}}}}"#),
        )
        .unwrap();
        if let Some(lock) = lock {
            fs::write(dir.join("composer.lock"), lock).unwrap();
        }
        dir
    }

    const LARAVEL_LOCK: &str = r#"{"packages": [
        {"name": "brick/math", "version": "0.12.1"},
        {"name": "laravel/framework", "version": "v13.2.0"}
    ], "packages-dev": []}"#;

    const PACKAGE_LOCK: &str = r#"{"packages": [], "packages-dev": [
        {"name": "laravel/framework", "version": "v12.9.1"},
        {"name": "orchestra/testbench", "version": "v10.4.0"}
    ]}"#;

    #[test]
    fn finds_projects_one_level_deep_sorted_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let sites = dir.path().join("Sites");
        let app = project(&sites, "shop", Some("^8.3"), Some(LARAVEL_LOCK));
        project(&sites, "Blog-pkg", None, Some(PACKAGE_LOCK));
        project(&sites, "plain", Some(" >=8.1 "), None);
        project(&sites, ".hidden", None, None);
        project(&sites.join("group"), "nested", None, None);
        fs::create_dir_all(sites.join("no-composer")).unwrap();
        fs::write(sites.join("file.txt"), "").unwrap();

        let found = discover(&[sites.clone(), dir.path().join("missing")]);
        let names: Vec<_> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Blog-pkg", "plain", "shop"]);

        let shop = &found[2];
        assert_eq!(shop.path, app);
        assert_eq!(shop.framework, Some(("Laravel".into(), "13.2".into())));
        assert_eq!(shop.framework_label().as_deref(), Some("Laravel 13"));
        assert_eq!(shop.php.as_deref(), Some("^8.3"));

        assert_eq!(found[0].framework_label().as_deref(), Some("Testbench 10"));
        assert_eq!(
            found[0].framework,
            Some(("Testbench".into(), "10.4".into()))
        );
        assert_eq!(found[0].php, None);

        assert_eq!(found[1].framework, None);
        assert_eq!(found[1].php.as_deref(), Some(">=8.1"));
    }

    #[test]
    fn same_folder_parked_twice_is_listed_once() {
        let dir = tempfile::tempdir().unwrap();
        project(dir.path(), "a", None, None);
        let found = discover(&[dir.path().to_path_buf(), dir.path().to_path_buf()]);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn broken_files_are_tolerated() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x");
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("composer.json"), "{nope").unwrap();
        fs::write(p.join("composer.lock"), "[]").unwrap();
        let found = discover(&[dir.path().to_path_buf()]);
        assert_eq!(found[0].framework, None);
        assert_eq!(found[0].php, None);
    }

    #[test]
    fn versions() {
        assert_eq!(major_minor("v13.2.0").as_deref(), Some("13.2"));
        assert_eq!(major_minor("10.4").as_deref(), Some("10.4"));
        assert_eq!(major_minor("11").as_deref(), Some("11"));
        assert_eq!(major_minor("dev-main"), None);
    }

    #[test]
    fn reads_parked_paths_from_herd_config() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.json");
        fs::write(
            &config,
            r#"{"tld": "test", "paths": ["/Users/me/Sites/", "/Users/me/Sites", "/Users/me/Herd/"]}"#,
        )
        .unwrap();
        assert_eq!(
            herd_parked_paths(&config),
            [
                PathBuf::from("/Users/me/Sites"),
                PathBuf::from("/Users/me/Herd")
            ]
        );
        assert!(herd_parked_paths(&dir.path().join("missing.json")).is_empty());
        fs::write(&config, "{}").unwrap();
        assert!(herd_parked_paths(&config).is_empty());
    }
}
