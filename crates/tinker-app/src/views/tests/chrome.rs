use super::*;
use crate::views::header::{
    MORE_MENU_ID, PALETTE_BUTTON_ID, SEGMENT_CONNECTION_ID, SEGMENT_PHP_ID, WORKER_ID,
};
use crate::views::panels::PANEL_ID;
use crate::views::sidebar::{SIDEBAR_ID, SIDEBAR_NOTICE_ID, SNIPPET_SAVE_GLOBAL_ID};
use crate::views::tab::WorkerState;
use tinker_core::storage::ThemeChoice;

#[gpui_kit::test]
fn the_header_replaces_the_toolbar(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    for id in [
        SEGMENT_PROJECT_ID,
        SEGMENT_CONNECTION_ID,
        SEGMENT_PHP_ID,
        WORKER_ID,
        PALETTE_BUTTON_ID,
        MORE_MENU_ID,
        "new-tab",
    ] {
        assert!(h.present(cx, id), "{id} missing");
    }
    assert!(h.present(cx, header_tab_id(0)));
    for gone in [
        "open-project",
        "show-projects",
        "show-history",
        "show-snippets",
        "show-connections",
        "show-settings",
    ] {
        assert!(!h.present(cx, gone), "{gone} still drawn");
    }
    assert_eq!(h.label(cx, SEGMENT_PROJECT_ID), "Sandbox");
    assert_eq!(h.label(cx, SEGMENT_CONNECTION_ID), "Local");
    assert!(h.present(cx, "window-controls"));
    if cfg!(target_os = "windows") {
        assert!(h.present(cx, "close"));
    }

    h.click(cx, PALETTE_BUTTON_ID);
    assert!(palette_open(&h, cx));
    h.press(cx, "escape");
    h.click(cx, SEGMENT_CONNECTION_ID);
    let kind = h.read(cx, |w, _| w.switcher.as_ref().map(|s| s.kind));
    assert_eq!(kind, Some(crate::views::switcher::SwitcherKind::Connection));
}

#[gpui_kit::test]
fn the_more_menu_opens_settings_and_switches_theme(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.click(cx, MORE_MENU_ID);
    for label in [
        "Settings",
        "Connections",
        "Keyboard shortcuts",
        "Theme",
        "About tinker-rs",
    ] {
        let found = h.with_window(cx, |window, _| {
            window
                .within("popup-menu")
                .try_find_by_label(label)
                .is_some()
        });
        assert!(found, "{label} missing from the menu");
    }
    h.with_window(cx, |window, cx| {
        let item = window.within("popup-menu").find_by_label("Settings");
        let id = item.path().last().cloned().unwrap();
        window.within("popup-menu").click(id, cx);
    });
    assert_eq!(h.read(cx, |w, _| w.panel), Some(Panel::Settings));

    h.update(cx, |w, window, cx| {
        w.set_theme(ThemeChoice::Light, window, cx)
    });
    let (palette, dark) = h.read(cx, |_, cx| {
        (crate::theme::tokens(cx), Theme::global(cx).is_dark())
    });
    assert_eq!(palette, crate::theme::Palette::light());
    assert!(!dark);
    assert_eq!(h.storage().settings().theme, ThemeChoice::Light);
}

#[gpui_kit::test]
fn tab_close_slot_and_worker_show_a_running_tab(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.set_code(cx, "<?php\nwhile (true) {}");
    h.wait_for(cx, |tab| tab.worker() == WorkerState::Ready);
    assert_eq!(h.label(cx, WORKER_ID), "ready");
    h.click(cx, RUN_ID);
    h.wait_for(cx, |tab| tab.run.is_running());
    assert_eq!(h.label(cx, tab_close_id(0)), "running");
    assert_eq!(h.label(cx, WORKER_ID), "running");
    h.click(cx, CANCEL_ID);
    h.wait_for(cx, |tab| tab.run.status == Status::Finished);
}

#[gpui_kit::test]
fn a_finished_run_and_prewarm_leave_the_worker_ready(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    for _ in 0..2 {
        h.run(cx, "<?php\n1");
        h.wait_for(cx, |tab| tab.worker() == WorkerState::Ready);
        h.wait_for(cx, |tab| {
            matches!(tab.warm(), tinker_core::runtime::WarmState::Ready { .. })
        });
        assert_eq!(h.label(cx, WORKER_ID), "ready");
        let status = h.label(cx, STATUS_BAR_ID);
        for word in ["booting", "warm", "cold"] {
            assert!(!status.contains(word), "{status}");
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
    assert_eq!(h.label(cx, header_tab_id(1)), "Sandbox");
    h.set_code(cx, "<?php\n'edited'");
    assert_eq!(h.label(cx, tab_close_id(1)), "unsaved");

    h.press(cx, "secondary-w");
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (1, 0));
    assert_eq!(h.label(cx, card_id(0)), "Result: 2");

    h.click(cx, tab_close_id(0));
    assert_eq!(h.read(cx, |w, _| w.tabs.len()), 1);
    assert_eq!(h.code(cx), NEW_TAB_CODE);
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
    assert_eq!(h.label(cx, SEGMENT_PROJECT_ID), name);
    assert_eq!(h.read(cx, |w, _| w.tabs.len()), 1);
    let storage = h.storage();
    h.wait_until(cx, |_| {
        storage.recent_projects().first().map(|r| r.path.as_str()) == Some(canonical.as_str())
    });

    h.click(cx, SEGMENT_PROJECT_ID);
    h.click(cx, crate::views::switcher::PROJ_SANDBOX_ID);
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
    assert!(h.present(cx, SIDEBAR_ID));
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
    h.press(cx, "secondary-shift-s");
    assert_eq!(h.label(cx, row_id("snippet", 0)), "Count things");

    h.click(cx, row_id("snippet", 0));
    assert_eq!(h.code(cx), "count([1, 2]);");
    h.press(cx, "secondary-s");

    h.set_input(cx, |w| w.snippet_label.clone().unwrap(), "My count");
    h.click(cx, SNIPPET_SAVE_GLOBAL_ID);
    let labels: Vec<String> = h.read(cx, |w, _| {
        w.snippets.iter().map(|s| s.label.clone()).collect()
    });
    assert_eq!(labels, ["Count things", "My count"]);
    assert!(h.label(cx, SIDEBAR_NOTICE_ID).starts_with("Saved "));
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
    assert_eq!(h.label(cx, header_tab_id(0)), "app prod");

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

#[gpui_kit::test]
fn the_status_bar_splits_target_and_run_cost(cx: &mut TestAppContext) {
    let Some(fixture) = crate::completion::laravel_fixture() else {
        return;
    };
    let Some(h) = open_on(cx, TargetSpec::local(fixture)) else {
        return;
    };
    h.run(
        cx,
        "<?php\ndump(App\\Models\\User::first());\nApp\\Models\\User::all()",
    );
    let segments = h
        .tab(cx)
        .read_with(cx, |tab, _| crate::views::status_bar::segments(tab));
    let left = segments.left_all();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left[0].starts_with("Laravel "), "{left:?}");
    assert_eq!(left[1], "sqlite");
    let right = &segments.right;
    assert_eq!(right.len(), 3, "{right:?}");
    assert!(
        right[0].starts_with("php ") && right[0].ends_with(" ms"),
        "{right:?}"
    );
    assert!(
        right[1].starts_with("SQL ") && right[1].ends_with(" ms"),
        "{right:?}"
    );
    assert!(right[2].ends_with(" MB"), "{right:?}");

    let title = h.read(cx, |w, cx| {
        let tab = w.active_tab().read(cx);
        crate::views::header::title_for(
            &tab.spec,
            tab.title.as_deref(),
            crate::views::guard::tab_env(tab),
        )
    });
    assert_eq!(title, "laravel");
}

fn open_from_menu(h: &Harness, cx: &mut TestAppContext, label: &str) {
    h.click(cx, MORE_MENU_ID);
    h.with_window(cx, |window, cx| {
        let item = window.within("popup-menu").find_by_label(label);
        let id = item.path().last().cloned().unwrap();
        window.within("popup-menu").click(id, cx);
    });
}

#[gpui_kit::test]
fn projects_connections_and_settings_open_as_dialogs(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.set_code(cx, "<?php\n1");
    for (label, key, panel) in [
        ("Projects", "secondary-shift-o", Panel::Projects),
        ("Connections", "secondary-shift-c", Panel::Connections),
        ("Settings", "secondary-,", Panel::Settings),
    ] {
        open_from_menu(&h, cx, label);
        assert_eq!(h.read(cx, |w, _| w.panel), Some(panel), "{label}");
        assert!(h.present(cx, PANEL_ID));
        assert!(h.with_window(cx, |window, cx| {
            gpui_kit::component::WindowExt::has_active_dialog(window, cx)
        }));
        h.press(cx, "escape");
        cx.run_until_parked();
        assert!(!h.present(cx, PANEL_ID));
        assert_eq!(h.read(cx, |w, _| w.panel), None, "{label}");

        h.set_code(cx, "<?php\n1");
        h.press(cx, key);
        assert_eq!(h.read(cx, |w, _| w.panel), Some(panel), "{key}");
        h.press(cx, "escape");
        cx.run_until_parked();
        h.with_window(cx, |_, _| ());
        assert_eq!(h.read(cx, |w, _| w.panel), None, "{key}");
        assert!(editor_focused(&h, cx));
    }
    for gone in ["History", "Snippets", "Recent projects", "Open project…"] {
        h.click(cx, MORE_MENU_ID);
        let found = h.with_window(cx, |window, _| {
            window
                .within("popup-menu")
                .try_find_by_label(gone)
                .is_some()
        });
        assert!(!found, "{gone} still in the menu");
        h.press(cx, "escape");
    }
}
