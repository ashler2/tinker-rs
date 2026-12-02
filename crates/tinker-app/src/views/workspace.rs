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

#[cfg(test)]
mod tests {
    // No `gpui_kit::*` glob here: with test-support it exports GPUI's `test`
    // macro, which would shadow the built-in `#[test]` the macro expands to.
    use super::{RUN_ID, Workspace};
    use crate::views::result::RESULT_ID;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowHandle,
        WindowOptions, base::Root, px, size,
    };

    fn open_workspace(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Workspace>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let bounds = Bounds {
                origin: Point::default(),
                size: size(px(800.), px(600.)),
            };
            let (window, workspace) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| Workspace::new(window, cx)),
            )
            .expect("open test window");
            (window.downcast::<Root>().expect("Base Root"), workspace)
        })
    }

    #[gpui_kit::test]
    fn clicking_run_shows_the_stub_result(cx: &mut TestAppContext) {
        let (window, workspace) = open_workspace(cx);
        let code_len = tinker_core::SAMPLE_CODE.len();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(RESULT_ID).label(),
                Some("Press Run to execute the code.")
            );

            window.click(RUN_ID, cx);
            window.render_frame(cx);

            let expected = format!("Runner not implemented yet ({code_len} bytes received)");
            assert_eq!(window.find(RESULT_ID).label(), Some(expected.as_str()));
        })
        .unwrap();

        workspace.read_with(cx, |workspace, cx| {
            assert_eq!(
                workspace.editor.read(cx).value().as_ref(),
                tinker_core::SAMPLE_CODE
            );
        });
    }
}
