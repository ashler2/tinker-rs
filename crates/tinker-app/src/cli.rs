use crate::run_state::RunState;
use clap::Parser;
use std::path::PathBuf;
use tinker_core::runtime::{Outcome, Runtime, RuntimeOptions};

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
}

/// Runs `code` once through the same event handling as the UI.
pub fn smoke(code: &str, project: Option<&std::path::Path>) -> RunState {
    let options = RuntimeOptions {
        watch: false,
        prewarm: false,
        ..RuntimeOptions::default()
    };
    let runtime = Runtime::with_options(crate::app::storage(), options);
    let mut state = RunState::running();
    match runtime.open(crate::app::target(project)) {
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

pub fn run_smoke(code: &str, project: Option<&std::path::Path>) -> i32 {
    let state = smoke(code, project);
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
        let json = smoke("<?php\ndump('hi');\n1 + 1", None).to_json();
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
        let state = smoke("<?php\n\nthrow new RuntimeException('nope');", None);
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
        let json = smoke("<?php\nApp\\Models\\User::count()", Some(&fixture)).to_json();
        assert_eq!(json["outcome"], "ok", "{json}");
        assert_eq!(json["result"]["v"], 10);
        assert_eq!(json["driver"], "laravel");
        assert_eq!(json["framework"]["name"], "Laravel");
        assert!(json["queries"].as_u64().unwrap() >= 1);
    }
}
