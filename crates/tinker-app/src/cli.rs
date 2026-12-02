use crate::run_state::RunState;
use clap::Parser;
use std::path::PathBuf;
use tinker_core::runtime::{Outcome, Runtime, RuntimeOptions, TargetSpec};

#[derive(Debug, Parser)]
#[command(
    name = "tinker-rs",
    version,
    about = "Run PHP and Laravel code against local projects"
)]
pub struct Cli {
    /// Run CODE headlessly, print a JSON summary line and exit (nonzero on error).
    #[arg(long, value_name = "CODE")]
    pub smoke: Option<String>,

    /// Project to run against (defaults to a plain PHP sandbox).
    #[arg(long, value_name = "PATH")]
    pub project: Option<PathBuf>,

    /// PHP binary for `--smoke` (path or name on `PATH`), instead of the settings or detection.
    #[arg(long, value_name = "PHP", requires = "smoke")]
    pub php: Option<String>,
}

/// Runs `code` once through the same event handling as the UI.
pub fn smoke(code: &str, project: Option<&std::path::Path>, php: Option<&str>) -> RunState {
    let options = RuntimeOptions {
        watch: false,
        prewarm: false,
        ..RuntimeOptions::default()
    };
    let runtime = Runtime::with_options(crate::app::storage(), options);
    let mut state = RunState::running();
    let spec = TargetSpec {
        php: php.map(str::to_owned),
        ..crate::app::target(project)
    };
    match runtime.open(spec) {
        Ok(session) => {
            for event in session.run(code).events().iter() {
                state.apply(event);
            }
        }
        Err(error) => state.apply(tinker_core::runtime::RunEvent::Finished(
            tinker_core::runtime::RunSummary {
                outcome: Outcome::Failed(error.to_string()),
                timings: Default::default(),
                stderr: String::new(),
                ready: None,
            },
        )),
    }
    state
}

pub fn run_smoke(code: &str, project: Option<&std::path::Path>, php: Option<&str>) -> i32 {
    let state = smoke(code, project, php);
    println!("{}", state.to_json());
    match state.outcome() {
        Some(Outcome::Ok | Outcome::Exit) => 0,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_core::detect::PhpDetector;

    #[test]
    fn parses_smoke_with_project() {
        let cli = Cli::try_parse_from(["tinker-rs", "--smoke", "1 + 1;", "--project", "/srv/app"])
            .unwrap();
        assert_eq!(cli.smoke.as_deref(), Some("1 + 1;"));
        assert_eq!(cli.project, Some(PathBuf::from("/srv/app")));
    }

    #[test]
    fn php_flag_needs_smoke() {
        let cli = Cli::try_parse_from(["tinker-rs", "--smoke", "1", "--php", "php84"]).unwrap();
        assert_eq!(cli.php.as_deref(), Some("php84"));
        assert!(Cli::try_parse_from(["tinker-rs", "--php", "php84"]).is_err());
    }

    #[test]
    fn no_arguments_means_gui() {
        let cli = Cli::try_parse_from(["tinker-rs"]).unwrap();
        assert!(cli.smoke.is_none());
    }

    #[test]
    fn project_alone_opens_the_gui_on_it() {
        let cli = Cli::try_parse_from(["tinker-rs", "--project", "/srv/app"]).unwrap();
        assert!(cli.smoke.is_none());
        assert_eq!(cli.project, Some(PathBuf::from("/srv/app")));
    }

    fn has_php() -> bool {
        let found = PhpDetector::new().detect(None).is_some();
        if !found {
            eprintln!("skipping: no PHP found");
        }
        found
    }

    #[test]
    fn smoke_runs_sandbox_code() {
        if !has_php() {
            return;
        }
        let json = smoke("<?php\ndump('hi');\n1 + 1", None, None).to_json();
        assert_eq!(json["outcome"], "ok");
        assert_eq!(json["result"]["v"], 2);
        assert_eq!(json["result_text"], "= 2");
        assert_eq!(json["dumps"][0]["line"], 2);
        assert_eq!(json["driver"], "bare");
    }

    #[test]
    fn smoke_reports_exceptions() {
        if !has_php() {
            return;
        }
        let state = smoke("<?php\n\nthrow new RuntimeException('nope');", None, None);
        let json = state.to_json();
        assert_eq!(json["outcome"], "error");
        assert_eq!(json["error"]["class"], "RuntimeException");
        assert_eq!(json["error"]["editor_line"], 3);
    }

    #[test]
    fn smoke_against_the_laravel_fixture() {
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/laravel");
        if !fixture.join("artisan").exists() {
            eprintln!("skipping: run scripts/make-laravel-fixture.sh first");
            return;
        }
        if !has_php() {
            return;
        }
        let json = smoke("<?php\nApp\\Models\\User::count()", Some(&fixture), None).to_json();
        assert_eq!(json["outcome"], "ok", "{json}");
        assert_eq!(json["result"]["v"], 10);
        assert_eq!(json["driver"], "laravel");
        assert_eq!(json["framework"]["name"], "Laravel");
        assert!(json["queries"].as_u64().unwrap() >= 1);

        let code = "<?php\ndump(App\\Models\\User::first());\nApp\\Models\\User::all()";
        let json = smoke(code, Some(&fixture), None).to_json().to_string();
        assert!(json.contains("user1@example.test"), "{json}");
        for secret in ["password", "remember_token", "$2y$"] {
            assert!(!json.contains(secret), "{secret} in {json}");
        }
    }
}
