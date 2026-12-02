//! Code running engine for tinker-rs. No UI dependencies.
//!
//! For now this only holds a stub runner so the app and `--smoke` mode have
//! something to call; the real PHP runner replaces [`run_stub`].

pub mod detect;
pub mod php;
pub mod protocol;
pub mod runtime;
pub mod snippets;
pub mod storage;
pub mod transport;
pub mod watch;
pub mod worker;

use serde::Serialize;
use std::path::PathBuf;

/// PHP shown in a fresh editor.
pub const SAMPLE_CODE: &str =
    "<?php\n\n$greeting = 'Hello from tinker-rs';\n\nstrtoupper($greeting);\n";

/// What to run and where.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunRequest {
    pub code: String,
    /// Project root; `None` means a plain PHP sandbox.
    pub project: Option<PathBuf>,
}

/// Placeholder result until the PHP runner exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StubResult {
    pub status: &'static str,
    pub message: String,
    pub code_bytes: usize,
    pub project: Option<String>,
}

impl StubResult {
    /// One-line JSON, as printed by `--smoke`.
    pub fn to_json_line(&self) -> String {
        serde_json::to_string(self).expect("StubResult always serialises")
    }
}

/// Pretends to run `request`. Does not start PHP.
pub fn run_stub(request: &RunRequest) -> StubResult {
    let code_bytes = request.code.len();
    StubResult {
        status: "stub",
        message: format!("Runner not implemented yet ({code_bytes} bytes received)"),
        code_bytes,
        project: request
            .project
            .as_ref()
            .map(|path| path.display().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_reports_code_size_and_project() {
        let result = run_stub(&RunRequest {
            code: "<?php 1;".into(),
            project: Some(PathBuf::from("/tmp/app")),
        });

        assert_eq!(result.status, "stub");
        assert_eq!(result.code_bytes, 8);
        assert_eq!(result.project.as_deref(), Some("/tmp/app"));
        assert!(result.message.contains("8 bytes"));
    }

    #[test]
    fn stub_json_is_a_single_line() {
        let line = run_stub(&RunRequest {
            code: "<?php\n\"quote\";\n".into(),
            project: None,
        })
        .to_json_line();

        assert!(!line.contains('\n'));
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["status"], "stub");
        assert!(value["project"].is_null());
    }
}
