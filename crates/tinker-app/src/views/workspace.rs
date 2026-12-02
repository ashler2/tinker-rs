//! Main window content: editor, toolbar and result area.

use crate::state::RunState;
use crate::views::result::result_panel;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::*;

/// Element id of the Run button (used by UI tests).
pub const RUN_ID: &str = "run";

pub struct Workspace {
    editor: Entity<EditorState>,
    run_state: RunState,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("php")
                .default_value(tinker_core::SAMPLE_CODE)
        });
        Self {
            editor,
            run_state: RunState::default(),
        }
    }

    pub fn run(&mut self, cx: &mut Context<Self>) {
        let code = self.editor.read(cx).value();
        self.run_state = RunState::run(&code);
        cx.notify();
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .gap_2()
            .p_3()
            .bg(cx.theme().background)
            .child(Editor::new(&self.editor).flex_1())
            .child(
                div().h_flex().justify_end().child(
                    Button::new(RUN_ID)
                        .primary()
                        .label("Run")
                        .on_click(cx.listener(|this, _, _, cx| this.run(cx))),
                ),
            )
            .child(result_panel(&self.run_state, cx))
    }
}
