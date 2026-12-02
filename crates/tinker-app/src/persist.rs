//! Open tabs saved between launches (`<data>/workspace.json`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tinker_core::runtime::{TargetSpec, canonical_project};
use tinker_core::storage::{Storage, write_atomic};
use tinker_core::transport::Connection;

const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWorkspace {
    pub version: u32,
    pub tabs: Vec<SavedTab>,
    pub active: usize,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    pub project: Option<String>,
    /// `None` = this machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection: Option<Connection>,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl SavedTab {
    pub fn new(spec: &TargetSpec, code: &str, title: Option<&str>) -> Self {
        Self {
            project: spec.project.clone(),
            connection: (!spec.connection.is_local()).then(|| spec.connection.clone()),
            code: code.to_owned(),
            title: title.map(str::to_owned),
        }
    }

    pub fn spec(&self) -> TargetSpec {
        TargetSpec {
            connection: self.connection.clone().unwrap_or_else(Connection::local),
            project: self.project.clone(),
            php: None,
        }
    }
}

/// What a tab is called: its own title, else the project folder (with the connection when
/// remote), else "Sandbox".
pub fn tab_name(spec: &TargetSpec, title: Option<&str>) -> String {
    if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
        return title.trim().to_owned();
    }
    let project = spec
        .project
        .as_deref()
        .or(spec.connection.project_path.as_deref())
        .map(|p| {
            Path::new(p)
                .file_name()
                .map_or_else(|| p.to_owned(), |n| n.to_string_lossy().into_owned())
        });
    match (spec.connection.is_local(), project) {
        (true, Some(project)) => project,
        (true, None) => "Sandbox".into(),
        (false, Some(project)) => format!("{project} @ {}", spec.connection.name),
        (false, None) => spec.connection.name.clone(),
    }
}

impl SavedWorkspace {
    pub fn path(storage: &Storage) -> PathBuf {
        storage.data_dir().join("workspace.json")
    }

    /// The saved workspace, or an empty one if missing or unreadable.
    pub fn load(storage: &Storage) -> Self {
        std::fs::read(Self::path(storage))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .map(Self::normalised)
            .unwrap_or_default()
    }

    pub fn save(&self, storage: &Storage) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(&Self {
            version: VERSION,
            ..self.clone()
        })
        .map_err(std::io::Error::other)?;
        write_atomic(&Self::path(storage), &json)
    }

    fn normalised(mut self) -> Self {
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        self
    }

    /// Makes the tab for the local `project` active, adding one with `code` if none matches.
    pub fn focus_project(&mut self, project: &Path, code: &str) {
        let wanted = canonical_project(project);
        let found = self.tabs.iter().position(|tab| {
            tab.connection.is_none()
                && tab
                    .project
                    .as_deref()
                    .is_some_and(|p| canonical_project(Path::new(p)) == wanted)
        });
        self.active = found.unwrap_or_else(|| {
            self.tabs
                .push(SavedTab::new(&TargetSpec::local(&wanted), code, None));
            self.tabs.len() - 1
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_core::transport::ConnectionKind;

    fn docker() -> Connection {
        Connection {
            name: "web".into(),
            kind: ConnectionKind::Docker {
                container: "app".into(),
                user: None,
            },
            project_path: Some("/var/www".into()),
            php: None,
        }
    }

    #[test]
    fn tab_names() {
        assert_eq!(tab_name(&TargetSpec::sandbox(), None), "Sandbox");
        assert_eq!(tab_name(&TargetSpec::local("/srv/shop"), None), "shop");
        assert_eq!(
            tab_name(&TargetSpec::local("/srv/shop"), Some(" Mine ")),
            "Mine"
        );
        assert_eq!(
            tab_name(&TargetSpec::connection(docker()), None),
            "www @ web"
        );
    }

    #[test]
    fn round_trips_through_storage() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::at(dir.path());
        assert_eq!(SavedWorkspace::load(&storage), SavedWorkspace::default());

        let saved = SavedWorkspace {
            version: VERSION,
            tabs: vec![
                SavedTab::new(&TargetSpec::sandbox(), "1 + 1", None),
                SavedTab::new(
                    &TargetSpec::connection(docker()),
                    "User::count()",
                    Some("Web"),
                ),
            ],
            active: 1,
        };
        saved.save(&storage).unwrap();
        let loaded = SavedWorkspace::load(&storage);
        assert_eq!(loaded, saved);
        assert_eq!(loaded.tabs[0].spec(), TargetSpec::sandbox());
        assert_eq!(loaded.tabs[1].spec().connection, docker());
    }

    #[test]
    fn clamps_active_and_survives_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::at(dir.path());
        std::fs::create_dir_all(storage.data_dir()).unwrap();
        std::fs::write(
            SavedWorkspace::path(&storage),
            "{\"tabs\":[{}],\"active\":7}",
        )
        .unwrap();
        assert_eq!(SavedWorkspace::load(&storage).active, 0);
        std::fs::write(SavedWorkspace::path(&storage), "not json").unwrap();
        assert!(SavedWorkspace::load(&storage).tabs.is_empty());
    }

    #[test]
    fn focus_project_reuses_or_adds_a_tab() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("app");
        std::fs::create_dir_all(&project).unwrap();
        let mut saved = SavedWorkspace {
            tabs: vec![
                SavedTab::new(&TargetSpec::sandbox(), "", None),
                SavedTab::new(&TargetSpec::local(canonical_project(&project)), "", None),
            ],
            ..SavedWorkspace::default()
        };
        saved.focus_project(&project.join("../app"), "x");
        assert_eq!((saved.active, saved.tabs.len()), (1, 2));

        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        saved.focus_project(&other, "x");
        assert_eq!((saved.active, saved.tabs.len()), (2, 3));
        assert_eq!(saved.tabs[2].code, "x");
    }
}
