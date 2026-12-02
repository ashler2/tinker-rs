//! Result area under the editor.

use crate::state::RunState;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

/// Element id of the result area (used by UI tests).
pub const RESULT_ID: &str = "result";

pub fn result_panel(state: &RunState, cx: &App) -> impl IntoElement {
    let summary = state.summary();
    div()
        .id(RESULT_ID)
        .test_support()
        .aria_label(summary.clone())
        .flex_1()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().border)
        .text_color(cx.theme().muted_foreground)
        .child(summary)
}
