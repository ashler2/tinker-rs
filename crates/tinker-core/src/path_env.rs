//! The `PATH` used to find and start programs.
//!
//! Apps launched from Finder or the Dock get launchd's minimal `PATH`, so `docker`, Homebrew PHP
//! and `ssh` helpers would not be found. [`search_path`] adds the user's login-shell `PATH`
//! (resolved once in the background, see [`prepare`]) and a few well-known dirs. No-op on Windows.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// How long the login shell may take to print its `PATH`.
pub const SHELL_TIMEOUT: Duration = Duration::from_secs(2);

const START: &str = "__TINKER_RS_PATH_START__";
const END: &str = "__TINKER_RS_PATH_END__";

/// Starts resolving the login-shell `PATH` on a background thread, unless it isn't needed.
/// Call once, early at startup; never blocks.
pub fn prepare() {
    pending();
}

/// The merged search path: current `PATH`, then the login shell's, then well-known dirs.
/// Waits (at most [`SHELL_TIMEOUT`]) for the resolve [`prepare`] started.
pub fn search_path() -> &'static OsStr {
    static MERGED: OnceLock<OsString> = OnceLock::new();
    MERGED.get_or_init(|| {
        let current = std::env::var_os("PATH");
        if !cfg!(unix) {
            return current.unwrap_or_default();
        }
        let login = pending().and_then(|rx| {
            rx.lock()
                .unwrap()
                .recv_timeout(SHELL_TIMEOUT + Duration::from_millis(500))
                .ok()
                .flatten()
        });
        merge(&[
            current.as_deref(),
            login.as_deref(),
            Some(&join(&well_known_dirs(dirs::home_dir().as_deref()))),
        ])
    })
}

/// `Command::new(program)` with [`search_path`] as the child's `PATH`, which is also where a bare
/// `program` name is looked up.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    if cfg!(unix) {
        command.env("PATH", search_path());
    }
    command
}

/// A bare program name looked up on [`search_path`].
pub fn which(name: &str) -> Option<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    which::which_in(name, Some(search_path()), cwd).ok()
}

fn pending() -> Option<&'static Mutex<Receiver<Option<OsString>>>> {
    static PENDING: OnceLock<Option<Mutex<Receiver<Option<OsString>>>>> = OnceLock::new();
    PENDING
        .get_or_init(|| {
            let shell = std::env::var_os("SHELL")?;
            let needed = needs_login_shell(
                std::env::var_os("TERM").as_deref(),
                std::env::var_os("PATH").as_deref(),
                &well_known_dirs(dirs::home_dir().as_deref()),
            );
            if !cfg!(unix) || !needed {
                return None;
            }
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("login-shell-path".into())
                .spawn(move || {
                    let _ = tx.send(login_shell_path(&shell, SHELL_TIMEOUT));
                })
                .ok()?;
            Some(Mutex::new(rx))
        })
        .as_ref()
}

/// Whether to ask the login shell. Not when started from a terminal (`TERM` set) or when `PATH`
/// already has every well-known dir that exists.
pub fn needs_login_shell(
    term: Option<&OsStr>,
    path: Option<&OsStr>,
    well_known: &[PathBuf],
) -> bool {
    if term.is_some_and(|t| !t.is_empty()) {
        return false;
    }
    let current: HashSet<PathBuf> = path
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    well_known
        .iter()
        .any(|dir| dir.is_dir() && !current.contains(dir))
}

/// Runs `shell -ilc` to print its `PATH` between markers. `None` on failure or timeout.
pub fn login_shell_path(shell: &OsStr, timeout: Duration) -> Option<OsString> {
    let script = format!("printf '%s%s%s' '{START}' \"$PATH\" '{END}'");
    let mut child = Command::new(shell)
        .args(["-ilc", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut buf = [0; 4096];
        // Stop at the end marker: rc files may leave background jobs holding stdout open.
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
            if out.windows(END.len()).any(|w| w == END.as_bytes()) {
                break;
            }
        }
        let _ = tx.send(out);
    });
    let out = rx.recv_timeout(timeout);
    let _ = child.kill();
    let _ = child.wait();
    parse_marked(&String::from_utf8_lossy(&out.ok()?)).map(OsString::from)
}

/// The text between the start and end markers, ignoring anything rc files printed around it.
pub fn parse_marked(output: &str) -> Option<&str> {
    let start = output.rfind(START)? + START.len();
    let len = output[start..].find(END)?;
    Some(&output[start..start + len]).filter(|path| !path.trim().is_empty())
}

/// Joins `PATH`-style lists in order, dropping empty entries and duplicates.
pub fn merge(paths: &[Option<&OsStr>]) -> OsString {
    let mut seen = HashSet::new();
    let dirs: Vec<PathBuf> = paths
        .iter()
        .flatten()
        .flat_map(std::env::split_paths)
        .filter(|dir| !dir.as_os_str().is_empty() && seen.insert(dir.clone()))
        .collect();
    join(&dirs)
}

fn join(dirs: &[PathBuf]) -> OsString {
    std::env::join_paths(dirs).unwrap_or_default()
}

/// Where Homebrew, Herd, cargo and user tools usually live.
pub fn well_known_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    if !cfg!(unix) {
        return Vec::new();
    }
    let mut dirs = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(home) = home {
        dirs.push(home.join(".local/bin"));
        if cfg!(target_os = "macos") {
            dirs.push(home.join("Library/Application Support/Herd/bin"));
        }
        dirs.push(home.join(".cargo/bin"));
    }
    dirs
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn os(s: &str) -> Option<&OsStr> {
        Some(OsStr::new(s))
    }

    #[test]
    fn parses_between_markers_ignoring_noise() {
        let out = format!("Welcome!\n{START}/a:/b{END}\nbye");
        assert_eq!(parse_marked(&out), Some("/a:/b"));
        assert_eq!(parse_marked("no markers"), None);
        assert_eq!(parse_marked(&format!("{START}/a")), None);
        assert_eq!(parse_marked(&format!("{START}{END}")), None);
    }

    #[test]
    fn merges_in_order_without_duplicates() {
        let merged = merge(&[
            os("/usr/bin:/bin"),
            None,
            os("/opt/x::/bin:/usr/bin:/opt/y"),
        ]);
        assert_eq!(merged, "/usr/bin:/bin:/opt/x:/opt/y");
    }

    #[test]
    fn falls_back_to_current_and_well_known_dirs() {
        let dirs = well_known_dirs(Some(Path::new("/home/me")));
        assert!(dirs.contains(&PathBuf::from("/usr/local/bin")));
        assert!(dirs.contains(&PathBuf::from("/home/me/.cargo/bin")));
        let merged = merge(&[os("/usr/bin:/bin"), None, Some(&join(&dirs))]);
        assert!(
            merged
                .to_string_lossy()
                .starts_with("/usr/bin:/bin:/opt/homebrew/bin:")
        );
    }

    #[test]
    fn decides_when_the_login_shell_is_needed() {
        let dir = tempfile::tempdir().unwrap();
        let known = [dir.path().to_owned(), PathBuf::from("/definitely/missing")];
        let rich = merge(&[os("/usr/bin"), Some(dir.path().as_os_str())]);

        assert!(needs_login_shell(None, os("/usr/bin:/bin"), &known));
        assert!(needs_login_shell(None, None, &known));
        assert!(!needs_login_shell(
            os("xterm-256color"),
            os("/usr/bin:/bin"),
            &known
        ));
        assert!(!needs_login_shell(None, Some(&rich), &known));
    }

    #[test]
    fn reads_path_from_a_login_shell() {
        let path = login_shell_path(OsStr::new("/bin/sh"), SHELL_TIMEOUT);
        assert!(path.is_some_and(|p| !p.is_empty()));
        assert_eq!(
            login_shell_path(OsStr::new("/definitely/missing"), SHELL_TIMEOUT),
            None
        );
    }
}
