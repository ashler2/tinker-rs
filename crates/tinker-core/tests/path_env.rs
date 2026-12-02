//! Re-runs this test binary with a Finder-like environment (`env -i`, `PATH=/usr/bin:/bin`) and
//! checks that `docker` in `/usr/local/bin` is found and started. Skips when it isn't installed.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;
use tinker_core::path_env;

const CHILD: &str = "TINKER_PATH_ENV_CHILD";

#[test]
fn minimal_path_still_finds_docker() {
    if !Path::new("/usr/local/bin/docker").exists() {
        eprintln!("skipping: no /usr/local/bin/docker");
        return;
    }
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--ignored", "--exact", "child_finds_docker", "--nocapture"])
        .env_clear()
        .env(CHILD, "1")
        .env("PATH", "/usr/bin:/bin");
    for key in ["HOME", "SHELL"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    let out = command.output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("1 passed"), "{stdout}");
}

#[test]
#[ignore = "run by minimal_path_still_finds_docker"]
fn child_finds_docker() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    path_env::prepare();
    assert!(
        path_env::which("docker").is_some(),
        "{:?}",
        path_env::search_path()
    );
    let version = path_env::command("docker")
        .arg("--version")
        .output()
        .unwrap();
    assert!(version.status.success());
}
