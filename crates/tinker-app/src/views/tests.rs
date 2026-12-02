// No `gpui_kit::*` glob here: with test-support it exports GPUI's `test` macro, which would
// shadow the built-in `#[test]`.
use crate::run_state::Status;
use crate::views::result::{ERROR_ID, OUTPUT_ID, RESULT_ID, STATUS_ID, card_id, section_id};
use crate::views::status_bar::STATUS_BAR_ID;
use crate::views::tab::{CANCEL_ID, RUN_ID, Section, Tab};
use crate::views::workspace::Workspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, AppContext, Bounds, Entity, Focusable, Point, TestAppContext, Window, WindowBounds,
    WindowHandle, WindowOptions, base::Root, px, size,
};
use std::time::{Duration, Instant};
use tinker_core::detect::PhpDetector;
use tinker_core::runtime::{Outcome, Runtime, RuntimeOptions, TargetSpec};
use tinker_core::storage::Storage;

struct Harness {
    window: WindowHandle<Root>,
    workspace: Entity<Workspace>,
    _dir: tempfile::TempDir,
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
        self.wait_for(cx, |tab| tab.run.status == Status::Finished);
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
    if PhpDetector::new().detect(None).is_none() {
        eprintln!("skipping: no PHP found");
        return None;
    }
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::at(dir.path());
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::app::bind_keys(cx);
        let runtime = Runtime::with_options(
            storage,
            RuntimeOptions {
                watch: false,
                ..RuntimeOptions::default()
            },
        );
        let bounds = Bounds {
            origin: Point::default(),
            size: size(px(1000.), px(700.)),
        };
        let (window, workspace) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Workspace::new(runtime, spec, window, cx)),
        )
        .expect("open test window");
        (window.downcast::<Root>().expect("Base Root"), workspace)
    });
    Some(Harness {
        window,
        workspace,
        _dir: dir,
    })
}

#[gpui_kit::test]
fn run_shows_a_result_card(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    assert_eq!(h.label(cx, RESULT_ID), "Press Run to execute the code.");

    h.run(cx, "<?php\n1 + 1");

    assert_eq!(h.label(cx, card_id(0)), "Result: 2");
    assert!(h.label(cx, STATUS_ID).starts_with("Done in"));
    let status_bar = h.label(cx, STATUS_BAR_ID);
    assert!(
        status_bar.starts_with("Sandbox | bare driver | PHP "),
        "{status_bar}"
    );
}

#[gpui_kit::test]
fn an_exception_shows_an_error_card_with_the_editor_line(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };

    h.run(cx, "<?php\n\nthrow new RuntimeException('boom');");

    assert_eq!(h.label(cx, ERROR_ID), "RuntimeException: boom (line 3)");
    assert!(h.label(cx, STATUS_ID).starts_with("Exception after"));
    let tab = h.tab(cx);
    let marked = tab.read_with(cx, |tab, cx| {
        let editor = tab.editor.read(cx);
        editor.diagnostics().map_or(0, |set| set.len())
    });
    assert_eq!(marked, 1);
}

#[gpui_kit::test]
fn a_dump_shows_its_own_card(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };

    h.run(cx, "<?php\ndump('hi');\necho 'printed';\n2");

    assert_eq!(h.label(cx, card_id(0)), "dump · line 2: \"hi\"");
    assert_eq!(h.label(cx, card_id(1)), "Result: 2");

    h.with_window(cx, |window, cx| {
        window.click(section_id(Section::Output), cx)
    });
    assert_eq!(h.label(cx, OUTPUT_ID), "printed");
}

#[gpui_kit::test]
fn cancel_stops_an_endless_loop(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.set_code(cx, "<?php\nwhile (true) {}");
    h.wait_for(cx, |tab| tab.session().is_some());

    h.with_window(cx, |window, cx| window.press("secondary-r", cx));
    h.wait_for(cx, |tab| tab.run.ready.is_some());
    h.with_window(cx, |window, cx| window.click(CANCEL_ID, cx));
    h.wait_for(cx, |tab| tab.run.status == Status::Finished);

    let tab = h.tab(cx);
    let outcome = tab.read_with(cx, |tab, _| tab.run.outcome().cloned());
    assert_eq!(outcome, Some(Outcome::Cancelled));
    assert_eq!(h.label(cx, STATUS_ID), "Cancelled");
}

#[gpui_kit::test]
fn clear_empties_the_output(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\ndump(1);\n2");
    assert_eq!(h.label(cx, card_id(1)), "Result: 2");

    h.with_window(cx, |window, cx| window.press("secondary-k", cx));

    let tab = h.tab(cx);
    assert!(tab.read_with(cx, |tab, _| tab.run.is_empty()));
    assert_eq!(h.label(cx, RESULT_ID), "Press Run to execute the code.");
    assert!(h.with_window(cx, |window, _| window.try_find(card_id(0)).is_none()));
}

#[gpui_kit::test]
fn a_boot_failure_explains_why(cx: &mut TestAppContext) {
    let Some(h) = open_on(cx, TargetSpec::local("/nonexistent/tinker-rs-app")) else {
        return;
    };

    h.run(cx, "<?php\n1");

    let label = h.label(cx, ERROR_ID);
    assert!(
        label.starts_with("Project failed to boot · RuntimeException: Project directory not found"),
        "{label}"
    );
    assert!(!label.contains("eval()'d"), "{label}");
    assert_eq!(h.label(cx, STATUS_ID), "Project failed to boot");
}
