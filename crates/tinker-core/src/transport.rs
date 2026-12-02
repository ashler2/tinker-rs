//! Where PHP runs: this machine, a Docker container, or an SSH host.
//!
//! Every transport builds a [`Command`] that starts `php -r <loader>` on the target with stdin and
//! stdout connected to us, so the same protocol works everywhere and nothing is copied over.

pub use crate::environment::Environment;
use crate::path_env;
use crate::php::LOADER;
use serde::{Deserialize, Serialize};
use std::fmt::Debug;
use std::process::Command;
use std::sync::Arc;

/// What to start on the target.
#[derive(Debug, Clone, Copy)]
pub struct Launch<'a> {
    /// PHP binary as the target sees it (path or bare name).
    pub php: &'a str,
    /// Extra PHP arguments placed before `-r` (e.g. `-d opcache.enable_cli=1`).
    pub php_args: &'a [String],
    /// Project root on the target. The runner `chdir`s there itself (and reports a boot error if
    /// it is missing), so transports only use it as a convenience working directory.
    pub project: Option<&'a str>,
}

/// Builds the process that speaks the runner protocol.
pub trait Transport: Debug + Send + Sync {
    fn command(&self, launch: &Launch<'_>) -> Command;
    /// Stable identity used in pool keys, e.g. `local`, `docker:app`, `ssh:prod`.
    fn key(&self) -> String;
    /// Local targets get file watching, PHP detection and the opcache file cache.
    fn is_local(&self) -> bool {
        false
    }
}

/// `<php> <args> -r <loader>` on this machine.
#[derive(Debug, Clone, Default)]
pub struct Local;

impl Transport for Local {
    fn command(&self, launch: &Launch<'_>) -> Command {
        let mut command = path_env::command(launch.php);
        command.args(launch.php_args).args(["-r", LOADER]);
        if let Some(project) = launch.project.filter(|p| std::path::Path::new(p).is_dir()) {
            command.current_dir(project);
        }
        command
    }

    fn key(&self) -> String {
        "local".into()
    }

    fn is_local(&self) -> bool {
        true
    }
}

/// `docker exec -i [-u user] <container> <php> <args> -r <loader>`.
///
/// No `-w`: the runner changes into the project itself, which turns a missing directory into a
/// readable boot error instead of an opaque `docker exec` failure.
#[derive(Debug, Clone)]
pub struct Docker {
    pub container: String,
    pub user: Option<String>,
    /// The docker CLI (`docker` on `PATH` by default; `podman` works too).
    pub program: String,
}

impl Transport for Docker {
    fn command(&self, launch: &Launch<'_>) -> Command {
        let mut command = path_env::command(&self.program);
        command.args(["exec", "-i"]);
        if let Some(user) = &self.user {
            command.args(["-u", user]);
        }
        command
            .arg(&self.container)
            .arg(launch.php)
            .args(launch.php_args)
            .args(["-r", LOADER]);
        command
    }

    fn key(&self) -> String {
        match &self.user {
            Some(user) => format!("docker:{user}@{}", self.container),
            None => format!("docker:{}", self.container),
        }
    }
}

/// System `ssh -T [-o BatchMode=yes] [-p port] -- <host> "exec <php> <args> -r '<loader>'"`.
///
/// Uses the user's own `ssh`, so `~/.ssh/config`, agents and jump hosts all work.
#[derive(Debug, Clone)]
pub struct Ssh {
    /// `host`, `user@host` or a `~/.ssh/config` alias.
    pub host: String,
    pub port: Option<u16>,
    /// Fail instead of prompting for passwords or host keys (the app has no terminal).
    pub batch_mode: bool,
    pub program: String,
}

impl Ssh {
    /// The remote shell command string.
    pub fn remote_command(launch: &Launch<'_>) -> String {
        let mut parts = vec!["exec".to_owned(), shell_quote(launch.php)];
        parts.extend(launch.php_args.iter().map(|a| shell_quote(a)));
        parts.push("-r".into());
        parts.push(shell_quote(LOADER));
        parts.join(" ")
    }
}

impl Transport for Ssh {
    fn command(&self, launch: &Launch<'_>) -> Command {
        let mut command = path_env::command(&self.program);
        command.arg("-T");
        if self.batch_mode {
            command.args(["-o", "BatchMode=yes"]);
        }
        if let Some(port) = self.port {
            command.args(["-p", &port.to_string()]);
        }
        command
            .arg("--")
            .arg(&self.host)
            .arg(Self::remote_command(launch));
        command
    }

    fn key(&self) -> String {
        match self.port {
            Some(port) => format!("ssh:{}:{port}", self.host),
            None => format!("ssh:{}", self.host),
        }
    }
}

/// Single-quotes `s` for a POSIX shell.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A saved connection (stored in `connections.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    pub name: String,
    #[serde(flatten)]
    pub kind: ConnectionKind,
    /// Project root on the target. For local connections a tab's own project wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
    /// PHP binary on the target. Remote default: `php`. Local default: detection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub php: Option<String>,
    /// What the target is; unset means local for this machine, otherwise unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<Environment>,
    /// On staging, also confirm runs with non-destructive writes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_writes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectionKind {
    Local,
    Docker {
        container: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
    },
    Ssh {
        host: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
        #[serde(default = "yes")]
        batch_mode: bool,
    },
}

fn yes() -> bool {
    true
}

/// A connection that can't be used as configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidConnection(pub String);

impl std::fmt::Display for InvalidConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidConnection {}

impl Connection {
    /// This machine, no fixed project.
    pub fn local() -> Self {
        Self {
            name: "Local".into(),
            kind: ConnectionKind::Local,
            project_path: None,
            php: None,
            env: None,
            confirm_writes: false,
        }
    }

    pub fn is_local(&self) -> bool {
        self.kind == ConnectionKind::Local
    }

    /// Auto-run is never allowed over SSH.
    pub fn allows_auto_run(&self) -> bool {
        !matches!(self.kind, ConnectionKind::Ssh { .. })
    }

    /// Builds the transport, rejecting values that would be read as CLI flags.
    pub fn transport(&self) -> Result<Arc<dyn Transport>, InvalidConnection> {
        let check = |what: &str, value: &str| {
            if value.trim().is_empty() || value.starts_with('-') {
                Err(InvalidConnection(format!("invalid {what}: {value:?}")))
            } else {
                Ok(())
            }
        };
        Ok(match &self.kind {
            ConnectionKind::Local => Arc::new(Local),
            ConnectionKind::Docker { container, user } => {
                check("container", container)?;
                if let Some(user) = user {
                    check("user", user)?;
                }
                Arc::new(Docker {
                    container: container.clone(),
                    user: user.clone(),
                    program: "docker".into(),
                })
            }
            ConnectionKind::Ssh {
                host,
                port,
                batch_mode,
            } => {
                check("host", host)?;
                Arc::new(Ssh {
                    host: host.clone(),
                    port: *port,
                    batch_mode: *batch_mode,
                    program: "ssh".into(),
                })
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(command: &Command) -> Vec<String> {
        std::iter::once(command.get_program())
            .chain(command.get_args())
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn launch<'a>(args: &'a [String], project: Option<&'a str>) -> Launch<'a> {
        Launch {
            php: "php",
            php_args: args,
            project,
        }
    }

    #[test]
    fn local_runs_php_with_args_and_loader() {
        let args = vec!["-d".to_owned(), "display_errors=stderr".to_owned()];
        let command = Local.command(&launch(&args, Some("/definitely/missing")));
        assert_eq!(
            argv(&command),
            ["php", "-d", "display_errors=stderr", "-r", LOADER]
        );
        // A missing project is left to the runner (boot error), not a spawn failure.
        assert_eq!(command.get_current_dir(), None);
        let dir = std::env::temp_dir();
        let command = Local.command(&launch(&[], dir.to_str()));
        assert_eq!(command.get_current_dir(), Some(dir.as_path()));
    }

    #[test]
    fn docker_exec_command() {
        let args = vec!["-d".to_owned(), "display_errors=stderr".to_owned()];
        let docker = Docker {
            container: "app".into(),
            user: Some("www-data".into()),
            program: "docker".into(),
        };
        assert_eq!(
            argv(&docker.command(&launch(&args, Some("/var/www")))),
            [
                "docker",
                "exec",
                "-i",
                "-u",
                "www-data",
                "app",
                "php",
                "-d",
                "display_errors=stderr",
                "-r",
                LOADER
            ]
        );
        assert_eq!(docker.key(), "docker:www-data@app");
    }

    #[test]
    fn ssh_command_quotes_the_remote_shell_string() {
        let args = vec!["-d".to_owned(), "display_errors=stderr".to_owned()];
        let ssh = Ssh {
            host: "deploy@prod".into(),
            port: Some(2222),
            batch_mode: true,
            program: "ssh".into(),
        };
        let mut launch = launch(&args, Some("/srv/app"));
        launch.php = "/usr/bin/php 8.3";
        assert_eq!(
            argv(&ssh.command(&launch)),
            [
                "ssh",
                "-T",
                "-o",
                "BatchMode=yes",
                "-p",
                "2222",
                "--",
                "deploy@prod",
                &format!("exec '/usr/bin/php 8.3' '-d' 'display_errors=stderr' -r '{LOADER}'"),
            ]
        );
        assert_eq!(ssh.key(), "ssh:deploy@prod:2222");

        let plain = Ssh {
            host: "box".into(),
            port: None,
            batch_mode: false,
            program: "ssh".into(),
        };
        let args = argv(&plain.command(&launch));
        assert_eq!(args[..4], ["ssh", "-T", "--", "box"]);
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn connections_round_trip_as_json() {
        let connections = vec![
            Connection::local(),
            Connection {
                name: "Sail".into(),
                kind: ConnectionKind::Docker {
                    container: "app-laravel.test-1".into(),
                    user: None,
                },
                project_path: Some("/var/www/html".into()),
                php: None,
                env: None,
                confirm_writes: false,
            },
            Connection {
                name: "Prod".into(),
                kind: ConnectionKind::Ssh {
                    host: "prod".into(),
                    port: None,
                    batch_mode: true,
                },
                project_path: Some("/srv/app/current".into()),
                php: Some("php8.3".into()),
                env: Some(Environment::Production),
                confirm_writes: true,
            },
        ];
        let json = serde_json::to_string(&connections).unwrap();
        assert!(json.contains(r#""kind":"docker""#), "{json}");
        let back: Vec<Connection> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, connections);

        let ssh: Connection =
            serde_json::from_str(r#"{"name":"x","kind":"ssh","host":"h"}"#).unwrap();
        assert_eq!(
            ssh.kind,
            ConnectionKind::Ssh {
                host: "h".into(),
                port: None,
                batch_mode: true
            }
        );
        assert!(!ssh.allows_auto_run());
        assert_eq!((ssh.env, ssh.confirm_writes), (None, false));
        assert!(
            json.contains(r#""env":"production","confirm_writes":true"#),
            "{json}"
        );
        assert!(
            !serde_json::to_string(&Connection::local())
                .unwrap()
                .contains("env")
        );
    }

    #[test]
    fn rejects_flag_like_hosts() {
        let bad = Connection {
            name: "x".into(),
            kind: ConnectionKind::Ssh {
                host: "-oProxyCommand=evil".into(),
                port: None,
                batch_mode: true,
            },
            project_path: None,
            php: None,
            env: None,
            confirm_writes: false,
        };
        assert!(bad.transport().is_err());
        assert_eq!(Connection::local().transport().unwrap().key(), "local");
    }
}
