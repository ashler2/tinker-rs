use super::*;
use crate::views::result::card_element_id;
use crate::views::run_strip::{
    BACK_TO_LATEST_ID, CODE_DIFFERS_ID, NARROW_CHIPS, RESTORE_CODE_ID, STALE_ID, TRUNCATED_NOTE_ID,
    pinned_run_id, run_chip_id,
};
use crate::views::tab::{EDITOR_WIDTH, Layout};

fn chips(h: &Harness, cx: &mut TestAppContext) -> Vec<u32> {
    let numbers: Vec<u32> = h
        .tab(cx)
        .read_with(cx, |tab, _| tab.runs.iter().map(|r| r.number).collect());
    numbers
        .into_iter()
        .filter(|&n| h.present(cx, run_chip_id(n)))
        .collect()
}

fn wait_latest(h: &Harness, cx: &mut TestAppContext) {
    h.wait_for(cx, |tab| {
        tab.latest_state()
            .is_some_and(|s| s.status == Status::Finished)
    });
}

#[gpui_kit::test]
fn runs_show_as_chips_labelled_by_what_they_returned(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    for _ in 0..3 {
        h.run(cx, "<?php\nrange(1, 10)");
    }
    assert_eq!(chips(&h, cx), [1, 2, 3]);
    let label = h.label(cx, run_chip_id(3));
    assert!(
        label.starts_with("#3 10 rows ") && label.ends_with(" ms"),
        "{label}"
    );
    let first_cold = h
        .tab(cx)
        .read_with(cx, |tab, _| tab.state_of(1).unwrap().warm == Some(false));
    assert_eq!(h.label(cx, run_chip_id(1)).ends_with(" cold"), first_cold);

    h.run(cx, "<?php\nthrow new Exception('x');");
    assert!(h.label(cx, run_chip_id(4)).starts_with("#4 error"));
}

#[gpui_kit::test]
fn the_eleventh_run_evicts_the_oldest_unpinned_one(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n1");
    h.run(cx, "<?php\n2");
    h.click(cx, card_element_id("pin", 0));
    for i in 3..=12 {
        h.run(cx, &format!("<?php\n{i}"));
    }
    let numbers: Vec<u32> = h
        .tab(cx)
        .read_with(cx, |tab, _| tab.runs.iter().map(|r| r.number).collect());
    assert_eq!(numbers, [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    assert!(!h.present(cx, run_chip_id(1)));
    assert!(h.present(cx, run_chip_id(2)));
    assert_eq!(
        h.label(cx, pinned_run_id(2)),
        "Pinned run #2 2: 2",
        "the pinned card sits above the newer run"
    );

    cx.simulate_window_resize(
        h.window.into(),
        size(px(EDITOR_WIDTH.as_f32() + 400.), px(800.)),
    );
    for _ in 0..3 {
        h.with_window(cx, |_, _| ());
    }
    assert_eq!(
        h.tab(cx).read_with(cx, |tab, _| tab.layout),
        Layout::Stacked
    );
    assert_eq!(chips(&h, cx), [10, 11, 12]);
    assert_eq!(chips(&h, cx).len(), NARROW_CHIPS);
}

#[gpui_kit::test]
fn an_old_run_whose_code_differs_offers_restore_and_back(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n'one'");
    h.run(cx, "<?php\n'two'");
    h.run(cx, "<?php\n'three'");
    h.set_code(cx, "<?php\n'edited'");

    h.click(cx, run_chip_id(2));
    assert_eq!(h.label(cx, card_id(0)), "Result: \"two\"");
    assert_eq!(
        h.label(cx, CODE_DIFFERS_ID),
        "Viewing run #2 · Code differs from the editor"
    );

    h.click(cx, RESTORE_CODE_ID);
    assert_eq!(h.code(cx), "<?php\n'two'");
    assert!(!h.present(cx, CODE_DIFFERS_ID));

    h.click(cx, BACK_TO_LATEST_ID);
    assert_eq!(h.label(cx, card_id(0)), "Result: \"three\"");
    assert!(h.tab(cx).read_with(cx, |tab, _| tab.viewing.is_none()));
}

#[gpui_kit::test]
fn views_keep_their_state_per_run(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n[1, 2]");
    h.click(cx, card_element_id("collapse", 0));
    h.run(cx, "<?php\n[3, 4]");
    let collapsed = |h: &Harness, cx: &mut TestAppContext| {
        h.tab(cx)
            .read_with(cx, |tab, _| tab.view.collapsed.contains(&0))
    };
    assert!(!collapsed(&h, cx));
    h.click(cx, run_chip_id(1));
    assert!(collapsed(&h, cx));
}

#[gpui_kit::test]
fn the_previous_run_stays_dimmed_until_the_next_sends_output(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n'old'");
    h.set_code(cx, "<?php\nwhile (true) {}");
    h.click(cx, RUN_ID);
    h.wait_for(cx, |tab| {
        tab.latest_state()
            .is_some_and(|s| s.is_running() && s.ready.is_some())
    });

    assert_eq!(
        h.label(cx, STALE_ID),
        "Showing run #1 until run #2 sends output"
    );
    assert!(h.label(cx, card_id(0)).starts_with("stale"));
    assert_eq!(h.label(cx, run_chip_id(2)), "#2 running");

    h.click(cx, CANCEL_ID);
    wait_latest(&h, cx);
    assert!(!h.present(cx, STALE_ID));
    assert!(h.tab(cx).read_with(cx, |tab, _| tab.shown == Some(2)));
    assert!(h.label(cx, run_chip_id(2)).starts_with("#2 cancelled"));
}

#[gpui_kit::test]
fn pinned_runs_come_back_after_a_restart(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n['a' => 1, 'b' => str_repeat('x', 20000)]");
    h.click(cx, card_element_id("pin", 0));
    h.run(cx, "<?php\n2");
    let before = h.label(cx, pinned_run_id(1));
    assert!(before.starts_with("Pinned run #1 ['a' => 1"), "{before}");
    assert!(h.present(cx, TRUNCATED_NOTE_ID));

    h.update(cx, |workspace, window, cx| {
        workspace.save_now(cx);
        let runtime = workspace.runtime.clone();
        *workspace = Workspace::restore(runtime, None, window, cx);
    });
    let saved = SavedWorkspace::load(&h.storage());
    let run = &saved.tabs[0].pinned_runs[0];
    assert_eq!((run.number, run.truncated), (1, true));

    assert_eq!(h.label(cx, pinned_run_id(1)), before);
    assert!(h.present(cx, TRUNCATED_NOTE_ID));
    assert!(h.present(cx, run_chip_id(1)));
    assert!(!h.present(cx, run_chip_id(2)));

    h.run(cx, "<?php\n3");
    assert!(
        h.present(cx, run_chip_id(2)),
        "numbers continue after a restore"
    );
}

#[gpui_kit::test]
fn the_palette_reruns_an_earlier_run(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n'first'");
    h.run(cx, "<?php\n'second'");
    h.press(cx, "secondary-shift-p");
    h.with_window(cx, |window, cx| window.input("re-run #1", cx));
    assert!(h.label(cx, palette_row_id(0)).starts_with("Re-run #1 "));
    h.press(cx, "enter");
    wait_latest(&h, cx);
    assert_eq!(h.label(cx, card_id(0)), "Result: \"first\"");
    assert_eq!(h.code(cx), "<?php\n'second'", "the editor is left alone");
    assert!(h.present(cx, run_chip_id(3)));
}
