use super::*;
use crate::views::result::{PROGRESS_ID, state_word};
use crate::views::tab::{EDITOR_PATH_ID, EDITOR_WIDTH, ELAPSED_ID, Layout, TARGET_CHIP_ID};

fn word(h: &Harness, cx: &mut TestAppContext) -> &'static str {
    h.tab(cx).read_with(cx, |tab, _| state_word(&tab.run))
}

#[gpui_kit::test]
fn pane_headers_show_the_path_run_state_and_counts(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    assert_eq!(h.label(cx, EDITOR_PATH_ID), "scratch.php");
    assert!(h.present(cx, RUN_ID));
    assert!(!h.present(cx, PROGRESS_ID));

    h.run(cx, "<?php\ndump(1);\necho 'a';\n2");
    assert_eq!(h.label(cx, section_id(Section::Result)), "Result 2");
    assert_eq!(h.label(cx, section_id(Section::Output)), "Output 1");
    assert_eq!(h.label(cx, section_id(Section::Queries)), "Queries");
    assert_eq!(word(&h, cx), "Done");

    h.run(cx, "<?php\nthrow new Exception('x');");
    assert_eq!(h.label(cx, section_id(Section::Result)), "Result 1");
    assert_eq!(word(&h, cx), "Error");
}

#[gpui_kit::test]
fn a_running_tab_shows_stop_elapsed_and_progress(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.set_code(cx, "<?php\nwhile (true) {}");
    h.wait_for(cx, |tab| tab.session().is_some());
    h.click(cx, RUN_ID);
    h.wait_for(cx, |tab| tab.run.is_running());
    assert!(h.present(cx, CANCEL_ID));
    assert!(!h.present(cx, RUN_ID));
    assert!(h.label(cx, ELAPSED_ID).ends_with(" s"));
    assert!(h.present(cx, PROGRESS_ID));

    h.click(cx, CANCEL_ID);
    h.wait_for(cx, |tab| tab.run.status == Status::Finished);
    assert!(!h.present(cx, PROGRESS_ID));
    assert!(h.present(cx, RUN_ID));
}

fn layout_at(h: &Harness, cx: &mut TestAppContext, width: f32) -> Layout {
    cx.simulate_window_resize(h.window.into(), size(px(width), px(800.)));
    for _ in 0..3 {
        h.with_window(cx, |_, _| ());
    }
    h.tab(cx).read_with(cx, |tab, _| tab.layout)
}

#[gpui_kit::test]
fn the_results_pane_stacks_by_its_own_width(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    let editor = EDITOR_WIDTH.as_f32();
    assert_eq!(layout_at(&h, cx, editor + 600.), Layout::Side);
    assert!(!h.present(cx, TARGET_CHIP_ID));
    assert_eq!(layout_at(&h, cx, editor + 430.), Layout::Stacked);
    assert_eq!(h.label(cx, TARGET_CHIP_ID), "Sandbox");
    assert!(!h.present(cx, SEGMENT_PROJECT_ID));
    assert_eq!(layout_at(&h, cx, editor + 460.), Layout::Stacked);
    assert_eq!(layout_at(&h, cx, editor + 490.), Layout::Side);
}
