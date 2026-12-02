//! Validation for the settings and connection forms.

use tinker_core::storage::{ProjectSettings, Settings};
use tinker_core::transport::{Connection, ConnectionKind, Environment};

pub const FONT_SIZES: std::ops::RangeInclusive<f32> = 8.0..=32.0;
pub const TIMEOUTS: std::ops::RangeInclusive<u64> = 1..=3600;

/// Raw text from the settings form.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsInput {
    pub php: String,
    pub project_php: String,
    pub editor_url: String,
    pub font_size: String,
    pub run_timeout: String,
    pub auto_run: bool,
    pub autocomplete: bool,
    pub introspection: bool,
}

impl SettingsInput {
    pub fn new(settings: &Settings, project: Option<&ProjectSettings>) -> Self {
        Self {
            php: settings.php.clone().unwrap_or_default(),
            project_php: project.and_then(|p| p.php.clone()).unwrap_or_default(),
            editor_url: settings.editor_url.clone(),
            font_size: format_number(settings.font_size),
            run_timeout: settings.run_timeout_secs.to_string(),
            auto_run: settings.auto_run,
            autocomplete: settings.autocomplete,
            introspection: settings.introspection,
        }
    }
}

/// Validated settings plus what they invalidate.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsChange {
    pub settings: Settings,
    pub project: ProjectSettings,
    /// Sessions must reopen to pick up a different PHP binary.
    pub php_changed: bool,
}

pub fn apply_settings(
    current: &Settings,
    current_project: &ProjectSettings,
    input: &SettingsInput,
) -> Result<SettingsChange, Vec<String>> {
    let mut errors = Vec::new();
    let font_size = match input.font_size.trim().parse::<f32>() {
        Ok(size) if FONT_SIZES.contains(&size) => size,
        _ => {
            errors.push(format!(
                "Font size must be a number from {} to {}.",
                FONT_SIZES.start(),
                FONT_SIZES.end()
            ));
            current.font_size
        }
    };
    let run_timeout_secs = match input.run_timeout.trim().parse::<u64>() {
        Ok(secs) if TIMEOUTS.contains(&secs) => secs,
        _ => {
            errors.push(format!(
                "Run timeout must be whole seconds from {} to {}.",
                TIMEOUTS.start(),
                TIMEOUTS.end()
            ));
            current.run_timeout_secs
        }
    };
    let editor_url = input.editor_url.trim().to_owned();
    if !editor_url.contains("{file}") {
        errors.push("Editor URL needs a {file} placeholder.".into());
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let settings = Settings {
        php: optional(&input.php),
        editor_url,
        font_size,
        auto_run: input.auto_run,
        autocomplete: input.autocomplete,
        introspection: input.introspection,
        run_timeout_secs,
        ..current.clone()
    };
    let project = ProjectSettings {
        php: optional(&input.project_php),
    };
    let php_changed = settings.php != current.php || project.php != current_project.php;
    Ok(SettingsChange {
        settings,
        project,
        php_changed,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RemoteKind {
    #[default]
    Docker,
    Ssh,
}

/// Raw text from the connection form. `target` is the container (Docker) or host (SSH); `user`
/// is Docker-only and `port` SSH-only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConnectionInput {
    pub kind: RemoteKind,
    pub name: String,
    pub target: String,
    pub user: String,
    pub port: String,
    pub project_path: String,
    pub php: String,
    /// `None`: follow the app's `APP_ENV`.
    pub env: Option<Environment>,
    pub confirm_writes: bool,
}

impl ConnectionInput {
    pub fn from_connection(connection: &Connection) -> Self {
        let mut input = Self {
            name: connection.name.clone(),
            project_path: connection.project_path.clone().unwrap_or_default(),
            php: connection.php.clone().unwrap_or_default(),
            env: connection.env,
            confirm_writes: connection.confirm_writes,
            ..Self::default()
        };
        match &connection.kind {
            ConnectionKind::Docker { container, user } => {
                input.target = container.clone();
                input.user = user.clone().unwrap_or_default();
            }
            ConnectionKind::Ssh { host, port, .. } => {
                input.kind = RemoteKind::Ssh;
                input.target = host.clone();
                input.port = port.map(|p| p.to_string()).unwrap_or_default();
            }
            ConnectionKind::Local => {}
        }
        input
    }
}

/// Builds a connection, checking the name is unique among `others`.
pub fn build_connection(
    input: &ConnectionInput,
    others: &[Connection],
) -> Result<Connection, String> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err("Give the connection a name.".into());
    }
    if name.eq_ignore_ascii_case("local")
        || others.iter().any(|c| c.name.eq_ignore_ascii_case(name))
    {
        return Err(format!("A connection named \"{name}\" already exists."));
    }
    let target = input.target.trim().to_owned();
    let kind = match input.kind {
        RemoteKind::Docker => ConnectionKind::Docker {
            container: target,
            user: optional(&input.user),
        },
        RemoteKind::Ssh => ConnectionKind::Ssh {
            host: target,
            port: match input.port.trim() {
                "" => None,
                port => Some(port.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| {
                    format!("Port must be a number from 1 to 65535, not \"{port}\".")
                })?),
            },
            batch_mode: true,
        },
    };
    let connection = Connection {
        name: name.to_owned(),
        kind,
        project_path: optional(&input.project_path),
        php: optional(&input.php),
        env: input.env,
        confirm_writes: input.confirm_writes,
    };
    connection.transport().map_err(|e| {
        let what = match input.kind {
            RemoteKind::Docker => "container",
            RemoteKind::Ssh => "host",
        };
        if input.target.trim().is_empty() {
            format!("Enter a {what}.")
        } else {
            e.to_string()
        }
    })?;
    Ok(connection)
}

fn optional(text: &str) -> Option<String> {
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

fn format_number(n: f32) -> String {
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_settings_apply() {
        let current = Settings::default();
        let mut input = SettingsInput::new(&current, None);
        assert_eq!(input.font_size, "14");
        input.font_size = " 16.5 ".into();
        input.run_timeout = "90".into();
        input.php = "  ".into();
        input.project_php = "/opt/php83".into();
        let change = apply_settings(&current, &ProjectSettings::default(), &input).unwrap();
        assert_eq!(change.settings.font_size, 16.5);
        assert_eq!(change.settings.run_timeout_secs, 90);
        assert_eq!(change.settings.php, None);
        assert_eq!(change.project.php.as_deref(), Some("/opt/php83"));
        assert!(change.php_changed);
        assert_eq!(change.settings.shortcuts, current.shortcuts);
    }

    #[test]
    fn unchanged_php_does_not_reopen() {
        let current = Settings::default();
        let input = SettingsInput::new(&current, None);
        let change = apply_settings(&current, &ProjectSettings::default(), &input).unwrap();
        assert!(!change.php_changed);
        assert_eq!(change.settings, current);
    }

    #[test]
    fn invalid_settings_list_every_problem() {
        let current = Settings::default();
        let input = SettingsInput {
            font_size: "huge".into(),
            run_timeout: "0".into(),
            editor_url: "vscode://open".into(),
            ..SettingsInput::new(&current, None)
        };
        let errors = apply_settings(&current, &ProjectSettings::default(), &input).unwrap_err();
        assert_eq!(errors.len(), 3, "{errors:?}");
    }

    #[test]
    fn docker_and_ssh_connections() {
        let docker = build_connection(
            &ConnectionInput {
                name: "web".into(),
                target: "app-1".into(),
                user: "www-data".into(),
                project_path: "/var/www/html".into(),
                ..ConnectionInput::default()
            },
            &[],
        )
        .unwrap();
        assert_eq!(
            docker.kind,
            ConnectionKind::Docker {
                container: "app-1".into(),
                user: Some("www-data".into())
            }
        );
        assert_eq!(ConnectionInput::from_connection(&docker).target, "app-1");

        let ssh = build_connection(
            &ConnectionInput {
                kind: RemoteKind::Ssh,
                name: "prod".into(),
                target: "deploy@example.com".into(),
                port: "2222".into(),
                php: "php8.3".into(),
                ..ConnectionInput::default()
            },
            std::slice::from_ref(&docker),
        )
        .unwrap();
        assert!(!ssh.allows_auto_run());
        let round = ConnectionInput::from_connection(&ssh);
        assert_eq!((round.kind, round.port.as_str()), (RemoteKind::Ssh, "2222"));

        let staging = build_connection(
            &ConnectionInput {
                env: Some(Environment::Staging),
                confirm_writes: true,
                ..round
            },
            &[],
        )
        .unwrap();
        assert_eq!(staging.env, Some(Environment::Staging));
        assert!(staging.confirm_writes);
        let round = ConnectionInput::from_connection(&staging);
        assert_eq!(
            (round.env, round.confirm_writes),
            (Some(Environment::Staging), true)
        );
    }

    #[test]
    fn rejects_bad_connections() {
        let existing = build_connection(
            &ConnectionInput {
                name: "web".into(),
                target: "app".into(),
                ..ConnectionInput::default()
            },
            &[],
        )
        .unwrap();
        let input = |name: &str, target: &str, port: &str| ConnectionInput {
            kind: RemoteKind::Ssh,
            name: name.into(),
            target: target.into(),
            port: port.into(),
            ..ConnectionInput::default()
        };
        let others = [existing];
        assert!(build_connection(&input("", "h", ""), &others).is_err());
        assert!(build_connection(&input("WEB", "h", ""), &others).is_err());
        assert!(
            build_connection(&input("x", "", ""), &others)
                .unwrap_err()
                .contains("host")
        );
        assert!(build_connection(&input("x", "-oProxy", ""), &others).is_err());
        assert!(build_connection(&input("x", "h", "99999"), &others).is_err());
    }
}
