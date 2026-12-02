use super::*;
use crate::palette::Group;
use crate::views::palette::{PALETTE_FOOTER_ID, PALETTE_SCRIM_ID, palette_group_id};
use tinker_core::storage::HistoryEntry;
use tinker_core::transport::{Connection, ConnectionKind, Environment};

fn prod_connection() -> Connection {
    Connection {
        name: "prod-web-1".into(),
        kind: ConnectionKind::Docker {
            container: "tinker-rs-missing-container".into(),
            user: None,
        },
        project_path: None,
        php: None,
        env: Some(Environment::Production),
        confirm_writes: false,
    }
}

fn open_seeded(cx: &mut TestAppContext) -> Option<Harness> {
    open_with(
        cx,
        |storage| {
            storage.save_connections(&[prod_connection()]).unwrap();
            let entry = HistoryEntry {
                code: "<?php\n40 + 2".into(),
                time: crate::history::now_ms(),
                status: "ok".into(),
                duration_ms: 3.0,
                ..HistoryEntry::default()
            };
            storage.append_history(None, entry).unwrap();
        },
        |runtime, window, cx| Workspace::new(runtime, TargetSpec::sandbox(), window, cx),
    )
}

fn shown_groups(h: &Harness, cx: &mut TestAppContext) -> Vec<Group> {
    h.read(cx, |w, _| {
        let state = w.palette.as_ref().unwrap();
        state
            .matches
            .iter()
            .map(|&i| state.entries[i].group)
            .collect()
    })
}

#[gpui_kit::test]
fn bang_lists_history_only(cx: &mut TestAppContext) {
    let Some(h) = open_seeded(cx) else { return };
    h.press(cx, "secondary-shift-p");
    assert!(h.present(cx, palette_group_id(Group::Commands)));
    h.with_window(cx, |window, cx| window.input("!", cx));
    assert_eq!(shown_groups(&h, cx), [Group::History]);
    assert_eq!(h.label(cx, palette_row_id(0)), "40 + 2");
    assert!(h.present(cx, palette_group_id(Group::History)));
    assert!(!h.present(cx, palette_group_id(Group::Commands)));

    h.press(cx, "enter");
    assert_eq!(h.code(cx), "<?php\n40 + 2");
}

#[gpui_kit::test]
fn secondary_enter_on_a_connection_opens_a_tab_without_running(cx: &mut TestAppContext) {
    let Some(h) = open_seeded(cx) else { return };
    h.set_code(cx, "<?php\n1");
    h.press(cx, "secondary-shift-p");
    h.with_window(cx, |window, cx| window.input("@prod", cx));
    assert_eq!(h.label(cx, palette_row_id(0)), "prod-web-1");
    h.press(cx, "secondary-enter");

    assert!(h.read(cx, |w, _| w.palette.is_none()));
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (2, 1));
    let (connection, status, runs) = h.tab(cx).read_with(cx, |tab, _| {
        (
            tab.spec.connection.name.clone(),
            tab.run.status,
            tab.run.is_empty(),
        )
    });
    assert_eq!(connection, "prod-web-1");
    assert_eq!(status, Status::Idle);
    assert!(runs, "nothing ran on production");
    assert_eq!(h.code(cx), NEW_TAB_CODE);
    let first = h.read(cx, |w, cx| w.tabs[0].read(cx).code(cx));
    assert_eq!(first, "<?php\n1");
}

#[gpui_kit::test]
fn palette_lists_new_commands_with_shortcuts_and_a_footer(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.press(cx, "secondary-shift-p");
    let entries = h.read(cx, |w, _| w.palette.as_ref().unwrap().entries.clone());
    for label in ["Run selection", "Focus results", "Toggle sidebar"] {
        let entry = entries.iter().find(|e| e.label == label).expect(label);
        assert!(entry.hint.is_some(), "{label} has no shortcut");
    }
    for label in ["Keyboard shortcuts", "Theme: light", "Theme: dark"] {
        assert!(entries.iter().any(|e| e.label == label), "{label}");
    }
    let footer = h.label(cx, PALETTE_FOOTER_ID);
    for part in [
        "# snippets",
        "/ projects",
        "@ connections",
        "! history",
        "new tab",
    ] {
        assert!(footer.contains(part), "{footer}");
    }
}

#[gpui_kit::test]
fn clicking_the_scrim_closes_the_palette(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.press(cx, "secondary-shift-p");
    assert!(h.present(cx, PALETTE_SCRIM_ID));
    h.with_window(cx, |window, cx| {
        window.click_at(PALETTE_SCRIM_ID, Point::new(px(10.), px(10.)), cx)
    });
    assert!(h.read(cx, |w, _| w.palette.is_none()));
    assert!(!h.present(cx, PALETTE_SCRIM_ID));
}

#[gpui_kit::test]
fn the_palette_groups_reruns_behind_run_commands(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    for n in 1..=3 {
        h.run(cx, &format!("<?php\n{n}"));
    }
    h.press(cx, "secondary-shift-p");
    h.with_window(cx, |window, cx| window.input("re", cx));
    let rows: Vec<String> = (0..4).map(|i| h.label(cx, palette_row_id(i))).collect();
    assert_eq!(rows[..2], ["Run code", "Run selection"]);
    assert!(rows[2].starts_with("Re-run #3 "), "{rows:?}");
    assert_eq!(rows[3], "Recent projects");
    let reruns = h.read(cx, |w, _| {
        let state = w.palette.as_ref().unwrap();
        state
            .matches
            .iter()
            .filter(|&&i| state.entries[i].label.starts_with("Re-run"))
            .count()
    });
    assert_eq!(reruns, 1);

    h.press(cx, "escape");
    h.press(cx, "secondary-shift-p");
    h.with_window(cx, |window, cx| window.input("#2", cx));
    assert!(h.label(cx, palette_row_id(0)).starts_with("Re-run #2 "));
}
