use super::*;
use crate::views::sidebar::{SIDEBAR_ID, SIDEBAR_TOGGLE_ID};
use tinker_core::storage::HistoryEntry;
use tinker_core::transport::Environment;

fn entry(code: &str, time: u64) -> HistoryEntry {
    HistoryEntry {
        code: code.into(),
        time,
        status: "ok".into(),
        duration_ms: 12.0,
        ..HistoryEntry::default()
    }
}

fn search_focused(h: &Harness, cx: &mut TestAppContext) -> bool {
    let search = h.read(cx, |w, _| w.sidebar_search.clone());
    h.with_window(cx, |window, cx| {
        search.read(cx).focus_handle(cx).is_focused(window)
    })
}

#[gpui_kit::test]
fn cmd_b_toggles_the_sidebar_and_shift_cmd_h_focuses_search(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.set_code(cx, "<?php\n1");
    assert!(!h.present(cx, SIDEBAR_ID));
    h.press(cx, "secondary-b");
    assert!(h.present(cx, SIDEBAR_ID));
    h.press(cx, "secondary-b");
    assert!(!h.present(cx, SIDEBAR_ID));

    h.click(cx, SIDEBAR_TOGGLE_ID);
    assert!(h.present(cx, SIDEBAR_ID));
    h.click(cx, SIDEBAR_TOGGLE_ID);
    assert!(!h.present(cx, SIDEBAR_ID));

    h.press(cx, "secondary-shift-h");
    assert!(h.present(cx, SIDEBAR_ID));
    assert!(search_focused(&h, cx));
}

#[gpui_kit::test]
fn search_filters_history_and_snippets(cx: &mut TestAppContext) {
    let Some(h) = open_with(
        cx,
        |storage| {
            storage
                .append_history(None, entry("<?php\nUser::count()", 1))
                .unwrap();
            let mut prod = entry("<?php\nOrder::find(4812)", 2);
            prod.connection = Some("prod-web-1".into());
            prod.env = Some(Environment::Production);
            storage.append_history(None, prod).unwrap();
        },
        |runtime, window, cx| Workspace::new(runtime, TargetSpec::sandbox(), window, cx),
    ) else {
        return;
    };
    h.press(cx, "secondary-b");
    assert!(
        h.label(cx, row_id("history", 0))
            .starts_with("Order::find(4812) · ok")
    );
    assert!(h.present(cx, row_id("history", 1)));

    h.set_input(cx, |w| w.sidebar_search.clone(), "user");
    assert!(!h.present(cx, row_id("history", 0)));
    assert!(
        h.label(cx, row_id("history", 1))
            .starts_with("User::count()")
    );
}

#[gpui_kit::test]
fn starring_a_run_persists(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.press(cx, "secondary-b");
    h.run(cx, "<?php\n40 + 2");
    let storage = h.storage();
    h.wait_until(cx, |_| !storage.history(None).is_empty());
    h.wait_until(cx, |cx| h.read(cx, |w, _| !w.history.is_empty()));
    assert_eq!(h.label(cx, row_id("history-star", 0)), "Star");

    h.click(cx, row_id("history-star", 0));
    assert_eq!(h.label(cx, row_id("history-star", 0)), "Unstar");
    let reloaded = Storage::at(h.dir.path().join("store"));
    assert!(reloaded.history(None)[0].starred);
    assert_eq!(h.code(cx), "<?php\n40 + 2");

    h.click(cx, row_id("history-star", 0));
    assert!(!h.storage().history(None)[0].starred);
}
