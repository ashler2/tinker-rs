// No `gpui_kit::*` glob here: with test-support it exports GPUI's `test` macro, which would
// shadow the built-in `#[test]`.
mod chrome;
mod editor;
mod first_run;
mod header;
mod hidden;
mod layout;
mod output;
mod palette;
mod results;
mod run_strip;
mod runs;
mod safety;
mod sandbox;
mod sidebar;
mod testbench;

use crate::persist::{SavedTab, SavedWorkspace};
use crate::run_state::Status;
use crate::views::header::{SEGMENT_PROJECT_ID, header_tab_id, tab_close_id};
use crate::views::palette::{PALETTE_EMPTY_ID, palette_row_id};
use crate::views::panels::{
    CONNECTION_LOCAL_ID, CONNECTION_SAVE_ID, NOTICE_ID, SETTINGS_SAVE_ID, row_id,
};
use crate::views::result::{
    ERROR_ID, OUTPUT_ID, RESULT_ID, STATUS_ID, card_id, section_id, table_button_id,
    table_column_id, table_id, table_row_id, tree_row_id,
};
use crate::views::status_bar::STATUS_BAR_ID;
use crate::views::tab::SessionSlot;
use crate::views::tab::{CANCEL_ID, RUN_ID, Section, Tab};
use crate::views::workspace::{NEW_TAB_CODE, Panel, Workspace};
use gpui_kit::component::Theme;
use gpui_kit::component::input::InputState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, Focusable, Modifiers, Point, TestAppContext, Window,
    WindowBounds, WindowHandle, WindowOptions, base::Root, px, size,
};
use std::time::{Duration, Instant};
use tinker_core::detect::PhpDetector;
use tinker_core::runtime::{Outcome, Runtime, RuntimeOptions, TargetSpec, canonical_project};
use tinker_core::storage::Storage;

struct Harness {
    window: WindowHandle<Root>,
    workspace: Entity<Workspace>,
    dir: tempfile::TempDir,
}

impl Harness {
    fn tab(&self, cx: &mut TestAppContext) -> Entity<Tab> {
        self.workspace
            .read_with(cx, |workspace, _| workspace.active_tab().clone())
    }

    fn with_window<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> R {
        cx.update_window(self.window.into(), |_, window, cx| {
            window.render_frame(cx);
            f(window, cx)
        })
        .unwrap()
    }

    fn set_code(&self, cx: &mut TestAppContext, code: &str) {
        let tab = self.tab(cx);
        let code = code.to_owned();
        self.with_window(cx, |window, cx| {
            let editor = tab.read(cx).editor.clone();
            editor.update(cx, |editor, cx| editor.set_value(code, window, cx));
            let focus = editor.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
    }

    /// Lets real PHP threads deliver events until `done` holds (in real time).
    fn wait_for(&self, cx: &mut TestAppContext, mut done: impl FnMut(&Tab) -> bool) {
        let tab = self.tab(cx);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            cx.run_until_parked();
            if tab.read_with(cx, |tab, _| done(tab)) {
                self.with_window(cx, |_, _| ());
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for the tab");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn run(&self, cx: &mut TestAppContext, code: &str) {
        self.set_code(cx, code);
        self.wait_for(cx, |tab| tab.session().is_some());
        self.with_window(cx, |window, cx| window.click(RUN_ID, cx));
        self.wait_for(cx, |tab| {
            tab.latest_state()
                .is_some_and(|s| s.status == Status::Finished)
        });
    }

    fn present(&self, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) -> bool {
        let id = id.into();
        self.with_window(cx, |window, _| !window.find_all(id).is_empty())
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) -> String {
        let id = id.into();
        self.with_window(cx, |window, _| {
            window.find(id).label().unwrap_or_default().to_owned()
        })
    }
}

fn open(cx: &mut TestAppContext) -> Option<Harness> {
    open_on(cx, TargetSpec::sandbox())
}

fn open_on(cx: &mut TestAppContext, spec: TargetSpec) -> Option<Harness> {
    open_with(
        cx,
        |_| {},
        move |runtime, window, cx| Workspace::new(runtime, spec, window, cx),
    )
}

/// Opens a window on temp storage, prepared by `setup`, with the workspace `build` makes.
fn open_with(
    cx: &mut TestAppContext,
    setup: impl FnOnce(&Storage),
    build: impl FnOnce(Runtime, &mut Window, &mut Context<Workspace>) -> Workspace + 'static,
) -> Option<Harness> {
    if PhpDetector::new().detect(None).is_none() {
        eprintln!("skipping: no PHP found");
        return None;
    }
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::at(dir.path().join("store"));
    setup(&storage);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::app::bind_keys(cx, &storage);
        let runtime = Runtime::with_options(
            storage,
            RuntimeOptions {
                watch: false,
                ..RuntimeOptions::default()
            },
        );
        let bounds = Bounds {
            origin: Point::default(),
            size: size(px(1200.), px(800.)),
        };
        let (window, workspace) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| build(runtime, window, cx)),
        )
        .expect("open test window");
        (window.downcast::<Root>().expect("Base Root"), workspace)
    });
    Some(Harness {
        window,
        workspace,
        dir,
    })
}

impl Harness {
    fn storage(&self) -> Storage {
        Storage::at(self.dir.path().join("store"))
    }

    fn update<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
    ) -> R {
        let workspace = self.workspace.clone();
        self.with_window(cx, |window, cx| {
            workspace.update(cx, |workspace, cx| f(workspace, window, cx))
        })
    }

    fn read<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&Workspace, &App) -> R) -> R {
        self.workspace
            .read_with(cx, |workspace, cx| f(workspace, cx))
    }

    fn code(&self, cx: &mut TestAppContext) -> String {
        let tab = self.tab(cx);
        tab.read_with(cx, |tab, cx| tab.code(cx))
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        self.with_window(cx, |window, cx| window.press(key, cx));
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) {
        let id = id.into();
        self.with_window(cx, |window, cx| window.click(id, cx));
    }

    fn set_input(
        &self,
        cx: &mut TestAppContext,
        input: impl FnOnce(&Workspace) -> Entity<InputState>,
        text: &str,
    ) {
        let input = self.read(cx, |workspace, _| input(workspace));
        let text = text.to_owned();
        self.with_window(cx, |window, cx| {
            input.update(cx, |input, cx| input.set_value(text, window, cx))
        });
    }

    /// Waits in real time for background work (PHP, file writes) until `done` holds.
    fn wait_until(
        &self,
        cx: &mut TestAppContext,
        mut done: impl FnMut(&mut TestAppContext) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
            if done(cx) {
                self.with_window(cx, |_, _| ());
                return;
            }
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
