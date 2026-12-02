//! Command-line arguments. With no arguments the GUI opens.

use clap::Parser;
use std::path::PathBuf;
use tinker_core::{RunRequest, run_stub};

#[derive(Debug, Parser)]
#[command(
    name = "tinker-rs",
    version,
    about = "Run PHP and Laravel code against local projects"
)]
pub struct Cli {
    /// Run CODE headlessly, print the result as one JSON line and exit.
    #[arg(long, value_name = "CODE")]
    pub smoke: Option<String>,

    /// Project to run against (defaults to a plain PHP sandbox).
    #[arg(long, value_name = "PATH", requires = "smoke")]
    pub project: Option<PathBuf>,
}

/// `--smoke` mode: never opens a window.
pub fn run_smoke(code: String, project: Option<PathBuf>) {
    let result = run_stub(&RunRequest { code, project });
    println!("{}", result.to_json_line());
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn project_requires_smoke() {
        assert!(Cli::try_parse_from(["tinker-rs", "--project", "/srv/app"]).is_err());
    }
}
