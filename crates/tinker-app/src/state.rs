//! UI-independent state the views render.

use gpui_kit::SharedString;
use tinker_core::{RunRequest, StubResult, run_stub};

/// Result area state for one editor.
#[derive(Debug, Default)]
pub enum RunState {
    #[default]
    Idle,
    Finished(StubResult),
}

impl RunState {
    /// Runs `code` (currently the core stub) and returns the new state.
    pub fn run(code: &str) -> Self {
        Self::Finished(run_stub(&RunRequest {
            code: code.to_owned(),
            project: None,
        }))
    }

    /// Text shown in the result area.
    pub fn summary(&self) -> SharedString {
        match self {
            Self::Idle => "Press Run to execute the code.".into(),
            Self::Finished(result) => result.message.clone().into(),
        }
    }
}
