// No `gpui_kit::*` glob here: with test-support it exports GPUI's `test` macro, which would
// shadow the built-in `#[test]`.
use crate::persist::{SavedTab, SavedWorkspace};
use crate::run_state::Status;
use crate::views::palette::{PALETTE_EMPTY_ID, palette_row_id};
use crate::views::panels::{
    CONNECTION_LOCAL_ID, CONNECTION_SAVE_ID, NOTICE_ID, SANDBOX_ID, SETTINGS_SAVE_ID,
    SNIPPET_SAVE_GLOBAL_ID, row_id,
};
use crate::views::result::{
    ERROR_ID, OUTPUT_ID, RESULT_ID, STATUS_ID, card_id, section_id, table_button_id,
    table_column_id, table_id, table_row_id, tree_row_id,
};
use crate::views::status_bar::STATUS_BAR_ID;
use crate::views::tab::SessionSlot;
use crate::views::tab::{CANCEL_ID, RUN_ID, Section, Tab};
use crate::views::workspace::{NEW_TAB_CODE, Panel, Workspace, tab_close_id, tab_id};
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
        self.wait_for(cx, |tab| tab.run.status == Status::Finished);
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

#[gpui_kit::test]
fn tabs_keep_their_own_code_and_results(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n1 + 1");

    h.press(cx, "secondary-t");
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (2, 1));
    assert_eq!(h.code(cx), NEW_TAB_CODE);
    assert_eq!(h.label(cx, RESULT_ID), "Press Run to execute the code.");
    h.run(cx, "<?php\n2 + 3");
    assert_eq!(h.label(cx, card_id(0)), "Result: 5");

    h.press(cx, "secondary-1");
    assert_eq!(h.read(cx, |w, _| w.active), 0);
    assert_eq!(h.code(cx), "<?php\n1 + 1");
    assert_eq!(h.label(cx, card_id(0)), "Result: 2");

    h.press(cx, "ctrl-tab");
    assert_eq!(h.read(cx, |w, _| w.active), 1);
    assert_eq!(h.label(cx, tab_id(1)), "Sandbox");
    h.set_code(cx, "<?php\n'edited'");
    assert_eq!(h.label(cx, tab_id(1)), "Sandbox •");

    h.press(cx, "secondary-w");
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (1, 0));
    assert_eq!(h.label(cx, card_id(0)), "Result: 2");

    h.click(cx, tab_close_id(0));
    assert_eq!(h.read(cx, |w, _| w.tabs.len()), 1);
    assert_eq!(h.code(cx), NEW_TAB_CODE);
}

#[gpui_kit::test]
fn restores_saved_tabs_lazily_and_saves_edits(cx: &mut TestAppContext) {
    let project = tempfile::tempdir().unwrap();
    let project_path = project.path().to_owned();
    let Some(h) = open_with(
        cx,
        |storage| {
            let mut second = SavedTab::new(&TargetSpec::sandbox(), "<?php\n2", None);
            second.title = Some("Second".into());
            SavedWorkspace {
                tabs: vec![
                    SavedTab::new(&TargetSpec::sandbox(), "<?php\n1", None),
                    second,
                ],
                active: 1,
                ..SavedWorkspace::default()
            }
            .save(storage)
            .unwrap();
        },
        |runtime, window, cx| Workspace::restore(runtime, None, window, cx),
    ) else {
        return;
    };
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (2, 1));
    assert_eq!(h.code(cx), "<?php\n2");
    assert_eq!(h.label(cx, tab_id(1)), "Second");
    let first_closed = h.read(cx, |w, cx| {
        matches!(w.tabs[0].read(cx).session, SessionSlot::Closed)
    });
    assert!(first_closed, "inactive tabs open their session on demand");

    h.set_code(cx, "");
    h.with_window(cx, |window, cx| window.input("<?php 'typed'", cx));
    h.wait_until(cx, |_| {
        SavedWorkspace::load(&h.storage()).tabs[1].code == "<?php 'typed'"
    });

    let storage = h.storage();
    h.update(cx, |workspace, window, cx| {
        let runtime = workspace.runtime.clone();
        *workspace = Workspace::restore(runtime, Some(&project_path), window, cx);
    });
    let saved_project = h.read(cx, |w, cx| {
        (
            w.tabs.len(),
            w.active,
            w.active_tab().read(cx).spec.project.clone(),
        )
    });
    assert_eq!(saved_project.0, 3);
    assert_eq!(saved_project.1, 2);
    let canonical = canonical_project(&project_path)
        .to_string_lossy()
        .into_owned();
    assert_eq!(saved_project.2.as_deref(), Some(canonical.as_str()));
    h.wait_until(cx, |_| !storage.recent_projects().is_empty());
}

#[gpui_kit::test]
fn opening_a_project_replaces_the_tab_session(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.wait_for(cx, |tab| tab.session().is_some());
    let before = h
        .tab(cx)
        .read_with(cx, |tab, _| tab.session().cloned().unwrap());
    let project = tempfile::tempdir().unwrap();
    let path = project.path().to_owned();

    h.update(cx, |workspace, window, cx| {
        workspace.open_project(&path, false, window, cx)
    });
    h.wait_for(cx, |tab| tab.session().is_some());

    let after = h
        .tab(cx)
        .read_with(cx, |tab, _| tab.session().cloned().unwrap());
    assert!(!std::sync::Arc::ptr_eq(&before, &after));
    let canonical = canonical_project(&path).to_string_lossy().into_owned();
    assert_eq!(after.info().project.as_deref(), Some(canonical.as_str()));
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(h.label(cx, STATUS_BAR_ID).starts_with(&name));
    assert_eq!(h.read(cx, |w, _| w.tabs.len()), 1);
    let storage = h.storage();
    h.wait_until(cx, |_| {
        storage.recent_projects().first().map(|r| r.path.as_str()) == Some(canonical.as_str())
    });

    h.click(cx, Panel::Projects.button_id());
    h.click(cx, SANDBOX_ID);
    h.wait_for(cx, |tab| {
        tab.session().is_some_and(|s| s.info().project.is_none())
    });
}

#[gpui_kit::test]
fn clicking_history_loads_the_code(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n40 + 2");
    let storage = h.storage();
    h.wait_until(cx, |_| !storage.history(None).is_empty());

    h.set_code(cx, "<?php\n'other'");
    h.press(cx, "secondary-shift-h");
    assert_eq!(h.read(cx, |w, _| w.panel), Some(Panel::History));
    let row = h.label(cx, row_id("history", 0));
    assert!(row.starts_with("40 + 2 · ok · "), "{row}");

    h.click(cx, row_id("history", 0));
    assert_eq!(h.code(cx), "<?php\n40 + 2");

    h.with_window(cx, |window, cx| {
        window.click_with_modifiers(row_id("history", 0), Modifiers::secondary_key(cx), cx)
    });
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (2, 1));
    assert_eq!(h.code(cx), "<?php\n40 + 2");
}

#[gpui_kit::test]
fn snippets_insert_and_save(cx: &mut TestAppContext) {
    let Some(h) = open_with(
        cx,
        |storage| {
            let dir = storage.global_snippets_dir();
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("count.php"),
                "<?php\n/**\n * @label Count things\n * @description Counts\n */\ncount([1, 2]);",
            )
            .unwrap();
        },
        |runtime, window, cx| Workspace::new(runtime, TargetSpec::sandbox(), window, cx),
    ) else {
        return;
    };
    h.set_code(cx, "");
    h.click(cx, Panel::Snippets.button_id());
    assert_eq!(h.label(cx, row_id("snippet", 0)), "Count things");

    h.click(cx, row_id("snippet", 0));
    assert_eq!(h.code(cx), "count([1, 2]);");

    h.set_input(cx, |w| w.snippet_label.clone().unwrap(), "My count");
    h.click(cx, SNIPPET_SAVE_GLOBAL_ID);
    let labels: Vec<String> = h.read(cx, |w, _| {
        w.snippets.iter().map(|s| s.label.clone()).collect()
    });
    assert_eq!(labels, ["Count things", "My count"]);
    assert!(h.label(cx, NOTICE_ID).starts_with("Saved "));
}

#[gpui_kit::test]
fn settings_change_font_size_and_validate(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.press(cx, "secondary-,");
    assert_eq!(h.read(cx, |w, _| w.panel), Some(Panel::Settings));

    h.set_input(
        cx,
        |w| w.settings_form.as_ref().unwrap().font_size.clone(),
        "abc",
    );
    h.click(cx, SETTINGS_SAVE_ID);
    assert!(
        h.label(cx, row_id("settings-error", 0))
            .starts_with("Font size")
    );

    h.set_input(
        cx,
        |w| w.settings_form.as_ref().unwrap().font_size.clone(),
        "18",
    );
    h.set_input(
        cx,
        |w| w.settings_form.as_ref().unwrap().run_timeout.clone(),
        "5",
    );
    h.click(cx, SETTINGS_SAVE_ID);

    let size = cx.update(|cx| Theme::global(cx).mono_font_size);
    assert_eq!(size, px(18.));
    let saved = h.storage().settings();
    assert_eq!((saved.font_size, saved.run_timeout_secs), (18.0, 5));
    let timeout = h.tab(cx).read_with(cx, |tab, _| tab.timeout);
    assert_eq!(timeout, Some(Duration::from_secs(5)));
    assert_eq!(h.label(cx, NOTICE_ID), "Settings saved.");
}

#[gpui_kit::test]
fn connections_are_saved_and_picked_per_tab(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.press(cx, "secondary-shift-c");
    h.click(cx, "connection-kind-ssh");
    h.set_input(
        cx,
        |w| w.connection_form.as_ref().unwrap().name.clone(),
        "prod",
    );
    h.click(cx, CONNECTION_SAVE_ID);
    assert_eq!(h.label(cx, "connection-error"), "Enter a host.");

    h.set_input(
        cx,
        |w| w.connection_form.as_ref().unwrap().target.clone(),
        "deploy@example.test",
    );
    h.set_input(
        cx,
        |w| w.connection_form.as_ref().unwrap().project_path.clone(),
        "/srv/app",
    );
    h.click(cx, CONNECTION_SAVE_ID);
    let saved = h.storage().connections();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "prod");

    h.click(cx, row_id("connection", 0));
    let spec = h.tab(cx).read_with(cx, |tab, _| tab.spec.clone());
    assert_eq!(spec.connection.name, "prod");
    assert_eq!(h.label(cx, tab_id(0)), "app @ prod");

    h.click(cx, CONNECTION_LOCAL_ID);
    let local = h
        .tab(cx)
        .read_with(cx, |tab, _| tab.spec.connection.is_local());
    assert!(local);
    h.click(cx, row_id("connection-delete", 0));
    assert!(h.storage().connections().is_empty());
}

fn palette_open(h: &Harness, cx: &mut TestAppContext) -> bool {
    h.read(cx, |w, _| w.palette.is_some())
}

fn editor_focused(h: &Harness, cx: &mut TestAppContext) -> bool {
    let tab = h.tab(cx);
    h.with_window(cx, |window, cx| {
        tab.read(cx)
            .editor
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    })
}

#[gpui_kit::test]
fn palette_filters_and_runs_a_command(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.set_code(cx, "<?php\n1");
    h.press(cx, "secondary-shift-p");
    assert!(palette_open(&h, cx));
    assert!(!editor_focused(&h, cx));

    h.with_window(cx, |window, cx| window.input("new tb", cx));
    assert_eq!(h.label(cx, palette_row_id(0)), "New tab");
    h.press(cx, "down");
    h.press(cx, "up");
    h.press(cx, "enter");

    assert!(!palette_open(&h, cx));
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (2, 1));
    assert!(editor_focused(&h, cx));

    h.press(cx, "secondary-shift-p");
    h.with_window(cx, |window, cx| window.input("zzzz", cx));
    assert_eq!(h.label(cx, PALETTE_EMPTY_ID), "No matches");
}

#[gpui_kit::test]
fn palette_escape_closes_and_refocuses_the_editor(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.set_code(cx, "<?php\n1");
    h.press(cx, "secondary-shift-p");
    assert!(palette_open(&h, cx));
    h.press(cx, "escape");
    assert!(!palette_open(&h, cx));
    assert!(editor_focused(&h, cx));
    assert_eq!(h.code(cx), "<?php\n1");
}

#[gpui_kit::test]
fn palette_hash_inserts_a_snippet(cx: &mut TestAppContext) {
    let Some(h) = open_with(
        cx,
        |storage| {
            let dir = storage.global_snippets_dir();
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("count.php"),
                "<?php\n/**\n * @label Count things\n */\ncount([1, 2]);",
            )
            .unwrap();
        },
        |runtime, window, cx| Workspace::new(runtime, TargetSpec::sandbox(), window, cx),
    ) else {
        return;
    };
    h.set_code(cx, "");
    h.press(cx, "secondary-shift-p");
    h.with_window(cx, |window, cx| window.input("#cnt", cx));
    assert_eq!(h.label(cx, palette_row_id(0)), "Count things");
    h.press(cx, "enter");
    assert_eq!(h.code(cx), "count([1, 2]);");

    h.press(cx, "secondary-shift-p");
    h.with_window(cx, |window, cx| window.input("#count", cx));
    h.press(cx, "secondary-enter");
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (2, 1));
    assert_eq!(h.code(cx), "<?php\n\ncount([1, 2]);");
}

#[gpui_kit::test]
fn palette_slash_switches_project(cx: &mut TestAppContext) {
    let project = tempfile::tempdir().unwrap();
    let path = canonical_project(project.path())
        .to_string_lossy()
        .into_owned();
    let recent = path.clone();
    let Some(h) = open_with(
        cx,
        move |storage| storage.touch_recent_project(&recent).unwrap(),
        |runtime, window, cx| Workspace::new(runtime, TargetSpec::sandbox(), window, cx),
    ) else {
        return;
    };
    let name = project
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    h.set_code(cx, "<?php\n1");
    h.press(cx, "secondary-shift-p");
    h.with_window(cx, |window, cx| window.input(&format!("/{name}"), cx));
    assert_eq!(h.label(cx, palette_row_id(0)), name);
    h.press(cx, "enter");
    h.wait_for(cx, |tab| {
        tab.session()
            .is_some_and(|s| s.info().project.as_deref() == Some(path.as_str()))
    });

    h.press(cx, "secondary-shift-p");
    h.with_window(cx, |window, cx| window.input("@", cx));
    assert_eq!(h.label(cx, palette_row_id(0)), "Local");
    h.press(cx, "escape");
}

fn clipboard(cx: &mut TestAppContext) -> String {
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default()
}

#[gpui_kit::test]
fn a_list_of_arrays_shows_a_sortable_filterable_table(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(
        cx,
        "<?php\n[['id' => 2, 'name' => 'b'], ['id' => 1, 'name' => 'a,x'], ['id' => 3, 'name' => 'c']]",
    );
    assert_eq!(h.label(cx, table_id(0)), "3 rows");
    assert_eq!(h.label(cx, table_row_id(0, 0)), "2 | b");

    h.click(cx, table_column_id(0, 0));
    assert_eq!(h.label(cx, table_row_id(0, 0)), "1 | a,x");
    h.click(cx, table_column_id(0, 0));
    assert_eq!(h.label(cx, table_row_id(0, 0)), "3 | c");

    h.click(cx, table_button_id(0, "copy-csv"));
    assert_eq!(clipboard(cx), "id,name\r\n3,c\r\n2,b\r\n1,\"a,x\"\r\n");

    h.click(cx, table_row_id(0, 1));
    h.click(cx, table_button_id(0, "copy-row"));
    assert_eq!(clipboard(cx), "{\n  \"id\": 2,\n  \"name\": \"b\"\n}");

    let tab = h.tab(cx);
    h.with_window(cx, |window, cx| {
        let filter = tab.read(cx).view.tables[&0].filter.clone();
        let focus = filter.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        window.input("A,", cx);
    });
    assert_eq!(h.label(cx, table_id(0)), "1 of 3 rows");
    assert_eq!(h.label(cx, table_row_id(0, 0)), "1 | a,x");

    h.click(cx, table_button_id(0, "mode-tree"));
    assert!(!h.present(cx, table_id(0)));
    h.click(cx, table_button_id(0, "mode-table"));
    assert_eq!(h.label(cx, table_id(0)), "1 of 3 rows");
}

#[gpui_kit::test]
fn users_from_the_fixture_show_as_a_table(cx: &mut TestAppContext) {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/laravel");
    if !fixture.join("artisan").exists() {
        eprintln!("skipping: Laravel fixture missing");
        return;
    }
    let Some(h) = open_on(cx, TargetSpec::local(canonical_project(&fixture))) else {
        return;
    };
    h.run(cx, "<?php\nApp\\Models\\User::all()");
    let count = h.label(cx, table_id(0));
    assert!(count.ends_with(" rows"), "{count}");
    let columns = h
        .tab(cx)
        .read_with(cx, |tab, _| tab.view.tables[&0].data.columns.clone());
    assert!(columns.iter().any(|c| c == "email"), "{columns:?}");

    h.wait_for(cx, |tab| {
        matches!(tab.warm, tinker_core::runtime::WarmState::Ready { .. })
    });
    let pressed = Instant::now();
    h.with_window(cx, |window, cx| window.click(RUN_ID, cx));
    h.wait_for(cx, |tab| tab.run.status == Status::Finished);
    eprintln!(
        "[timing] warm run pressed -> results rendered in {:?}",
        pressed.elapsed()
    );
}

#[gpui_kit::test]
fn long_arrays_page_with_show_more(cx: &mut TestAppContext) {
    use tinker_core::protocol::{Event, Item, Items, Key, Node};
    use tinker_core::runtime::RunEvent;
    let Some(h) = open(cx) else { return };
    let value = Node::Array(Items {
        count: 5000,
        list: true,
        items: (0..5000)
            .map(|i| Item {
                k: Key::Int(i),
                v: Node::Int { v: i },
            })
            .collect(),
        truncated: false,
        table: None,
    });
    let tab = h.tab(cx);
    tab.update(cx, |tab, cx| {
        tab.run.apply(RunEvent::Event(Event::Result { value }));
        cx.notify();
    });
    assert!(!h.present(cx, tree_row_id(0, "0/more")), "virtualised");
    h.with_window(cx, |window, cx| {
        tab.read(cx).view.tree_scrolls[&0].scroll_to_item(101, gpui_kit::ScrollStrategy::Top);
        window.refresh();
    });
    assert_eq!(
        h.label(cx, tree_row_id(0, "0/more")),
        "Show 100 more (4900 hidden)"
    );
    h.click(cx, tree_row_id(0, "0/more"));
    let rows = tab.read_with(cx, |tab, _| {
        crate::value_tree::rows(&tab.run.cards[0].value, &tab.view.expansions[&0]).len()
    });
    assert_eq!(rows, 1 + 200 + 1);
    h.with_window(cx, |window, cx| {
        tab.read(cx).view.tree_scrolls[&0].scroll_to_item(201, gpui_kit::ScrollStrategy::Top);
        window.refresh();
    });
    assert_eq!(
        h.label(cx, tree_row_id(0, "0/more")),
        "Show 100 more (4800 hidden)"
    );
}

#[gpui_kit::test]
fn a_ref_link_highlights_and_opens_its_target(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(
        cx,
        "<?php\n$o = new stdClass;\n$o->n = 1;\n['a' => [[$o]], 'b' => 1, 'c' => 2, 'd' => $o]",
    );
    let tab = h.tab(cx);
    let target_open = |cx: &mut TestAppContext| {
        tab.read_with(cx, |tab, _| {
            let expansion = tab.view.expansions.get(&0).cloned().unwrap_or_default();
            crate::value_tree::rows(&tab.run.cards[0].value, &expansion)
                .iter()
                .any(|r| r.path == "0/0/0/0")
        })
    };
    assert!(!target_open(cx));
    h.click(cx, "ref-0-0/3");
    assert!(target_open(cx));
    let highlighted = tab.read_with(cx, |tab, _| tab.view.highlighted);
    assert!(highlighted.is_some());
}

fn completions(h: &Harness, cx: &mut TestAppContext) -> Option<Vec<(String, Option<String>)>> {
    let tab = h.tab(cx);
    h.with_window(cx, |_, cx| {
        let menu = tab.read(cx).editor.read(cx).completion_menu_state();
        menu.open.then(|| {
            menu.items
                .iter()
                .map(|i| (i.label.clone(), i.detail.clone()))
                .collect()
        })
    })
}

/// Waits for the tab's session and its full completion index.
fn wait_for_index(h: &Harness, cx: &mut TestAppContext) {
    let tab = h.tab(cx);
    h.wait_until(cx, |cx| {
        tab.read_with(cx, |tab, _| tab.completions.borrow().len() > 1000)
    });
}

fn type_text(h: &Harness, cx: &mut TestAppContext, text: &str) {
    for c in text.chars() {
        h.with_window(cx, |window, cx| window.input(&c.to_string(), cx));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn typing_suggests_built_in_functions_and_enter_accepts(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "a");
    assert_eq!(completions(&h, cx), None, "one letter is not enough");
    type_text(&h, cx, "rr");
    let items = completions(&h, cx).expect("menu open");
    assert!(
        items.iter().any(|(label, _)| label == "array_map"),
        "{items:?}"
    );
    let (first, _) = items[0].clone();
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), first);
    assert_eq!(completions(&h, cx), None);
}

#[gpui_kit::test]
fn ctrl_space_opens_completions_and_respects_the_setting(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    cx.update(|cx| cx.set_global(crate::completion::provider::Autocomplete(false)));
    type_text(&h, cx, "<?php\nstr_rep");
    assert_eq!(completions(&h, cx), None, "typing doesn't suggest when off");
    h.press(cx, "ctrl-space");
    cx.run_until_parked();
    let items = completions(&h, cx).expect("menu open");
    assert_eq!(items[0].0, "str_repeat");
    assert!(
        items[0]
            .1
            .as_deref()
            .unwrap()
            .starts_with("str_repeat(string $string")
    );
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "<?php\nstr_repeat");
}

#[gpui_kit::test]
fn project_classes_are_suggested_with_their_namespace(cx: &mut TestAppContext) {
    let Some(fixture) = crate::completion::laravel_fixture() else {
        return;
    };
    let Some(h) = open_on(cx, TargetSpec::local(fixture)) else {
        return;
    };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "Use");
    let items = completions(&h, cx).expect("menu open");
    assert_eq!(
        items[0],
        ("User".to_owned(), Some("App\\Models\\User".to_owned()))
    );
}

/// Types `text` and waits for the member menu that PHP fills.
fn member_completions(
    h: &Harness,
    cx: &mut TestAppContext,
    text: &str,
) -> Vec<(String, Option<String>)> {
    h.set_code(cx, "");
    type_text(h, cx, text);
    let mut items = None;
    h.wait_until(cx, |cx| {
        items = completions(h, cx);
        items.is_some()
    });
    items.expect("member menu open")
}

fn laravel_harness(cx: &mut TestAppContext) -> Option<Harness> {
    let fixture = crate::completion::laravel_fixture()?;
    let h = open_on(cx, TargetSpec::local(fixture))?;
    wait_for_index(&h, cx);
    Some(h)
}

#[gpui_kit::test]
fn model_statics_offer_builder_methods(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    let items = member_completions(&h, cx, "User::");
    for name in ["where", "find", "query"] {
        assert!(
            items.iter().any(|(label, _)| label == name),
            "{name}: {items:?}"
        );
    }
    type_text(&h, cx, "fir");
    let items = completions(&h, cx).expect("menu still open");
    assert_eq!(items[0].0, "first");
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "User::first");
}

#[gpui_kit::test]
fn model_instances_offer_columns_with_their_type(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    let items = member_completions(&h, cx, "$u = User::first();\n$u->");
    let email = items
        .iter()
        .find(|(label, _)| label == "email")
        .expect("email");
    assert!(email.1.as_deref().unwrap().contains("varchar"), "{email:?}");
    assert!(
        items.iter().all(|(label, _)| label != "where"),
        "no statics"
    );
}

#[gpui_kit::test]
fn facades_offer_their_root_methods(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    let items = member_completions(&h, cx, "DB::");
    assert!(items.iter().any(|(label, _)| label == "table"), "{items:?}");
    type_text(&h, cx, "sel");
    let items = completions(&h, cx).expect("menu still open");
    assert_eq!(items[0].0, "select");
}

#[gpui_kit::test]
fn unknown_receivers_suggest_nothing(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "$x->");
    for _ in 0..5 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(completions(&h, cx), None);
}

#[gpui_kit::test]
fn tab_accepts_the_highlighted_completion(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "array_ma");
    let items = completions(&h, cx).expect("menu open");
    assert_eq!(items[0].0, "array_map");
    h.press(cx, "tab");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "array_map");
    assert_eq!(completions(&h, cx), None);
}

#[gpui_kit::test]
fn tab_without_a_menu_indents(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    h.press(cx, "tab");
    cx.run_until_parked();
    let code = h.code(cx);
    assert!(!code.is_empty() && code.trim().is_empty(), "{code:?}");
}

#[gpui_kit::test]
fn escape_closes_the_menu_and_shift_tab_outdents(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "arr");
    assert!(completions(&h, cx).is_some());
    h.press(cx, "escape");
    cx.run_until_parked();
    assert_eq!(completions(&h, cx), None);
    assert_eq!(h.code(cx), "arr");
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "arr\n");
    type_text(&h, cx, "  arr");
    assert!(completions(&h, cx).is_some());
    h.press(cx, "shift-tab");
    cx.run_until_parked();
    assert_eq!(completions(&h, cx), None);
    assert_eq!(h.code(cx), "arr\narr");
}

#[gpui_kit::test]
fn tab_and_enter_accept_members(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    member_completions(&h, cx, "User::fi");
    let items = completions(&h, cx).expect("menu open");
    assert_eq!(items[0].0, "find");
    h.press(cx, "tab");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "User::find");

    member_completions(&h, cx, "$u = User::first();\n$u->ema");
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "$u = User::first();\n$u->email");
}

/// Sets `code`, puts the caret at `line`/`column`, asks for hover and waits for its markdown.
fn hover_at(h: &Harness, cx: &mut TestAppContext, code: &str, line: u32, column: u32) -> String {
    h.set_code(cx, code);
    let editor = h.tab(cx).read_with(cx, |tab, _| tab.editor.clone());
    h.with_window(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_cursor_position(
                gpui_kit::component::input::Position::new(line, column),
                window,
                cx,
            );
            editor.show_hover(window, cx);
        })
    });
    let mut text = None;
    h.wait_until(cx, |cx| {
        text = editor.read_with(cx, |editor, _| {
            editor
                .hover_popover()
                .map(|popover| match &popover.hover.contents {
                    lsp_types::HoverContents::Markup(markup) => markup.value.clone(),
                    other => panic!("{other:?}"),
                })
        });
        text.is_some()
    });
    text.unwrap()
}

#[gpui_kit::test]
fn hovering_a_built_in_function_shows_its_signature(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    let text = hover_at(&h, cx, "array_map(null, [1]);", 0, 3);
    assert!(
        text.starts_with("```php\nfunction array_map(?callable $callback, array $array"),
        "{text}"
    );
}

#[gpui_kit::test]
fn hovering_a_model_method_shows_its_signature(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    let text = hover_at(&h, cx, "User::find(1);", 0, 8);
    assert!(text.contains("::find("), "{text}");
    let text = hover_at(&h, cx, "$u = User::first();\n$u->email;", 1, 6);
    assert!(text.contains("->email: varchar"), "{text}");
    let text = hover_at(&h, cx, "DB::table('users');", 0, 6);
    assert!(text.contains("::table("), "{text}");
    let text = hover_at(&h, cx, "User::find(1);", 0, 2);
    assert!(text.contains("class App\\Models\\User"), "{text}");
    let text = hover_at(&h, cx, "collect([]);", 0, 2);
    assert!(text.starts_with("```php\nfunction collect("), "{text}");
    assert!(text.ends_with("_Laravel helper_"), "{text}");
    assert!(text.contains("collection"), "{text}");
}

#[gpui_kit::test]
fn hovering_a_documented_method_shows_its_docblock(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("vendor")).unwrap();
    std::fs::write(
        dir.path().join("vendor/autoload.php"),
        "<?php require __DIR__.'/../Box.php';",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("Box.php"),
        "<?php\n/** A box. */\nclass Box {\n  /**\n   * Adds one item.\n   *\n   * Then counts.\n   */\n  public function add(int $n = 1): static { return $this; }\n}",
    )
    .unwrap();
    let Some(h) = open_on(cx, TargetSpec::local(canonical_project(dir.path()))) else {
        return;
    };
    wait_for_index(&h, cx);
    let text = hover_at(&h, cx, "$b = new Box;\n$b->add();", 1, 5);
    assert_eq!(
        text,
        "```php\nBox->add(int $n = 1): static\n```\n\nAdds one item.\n\nThen counts."
    );
    let text = hover_at(&h, cx, "$b = new Box;", 0, 10);
    assert_eq!(text, "```php\nclass Box\n```\n\nA box.");
}
