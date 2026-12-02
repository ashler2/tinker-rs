use super::*;
use crate::views::sandbox::{EXAMPLES, SANDBOX_EMPTY_ID, example_id};

#[gpui_kit::test]
fn sandbox_examples_replace_code_or_open_a_tab(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    assert!(h.present(cx, SANDBOX_EMPTY_ID));
    assert!(h.label(cx, SANDBOX_EMPTY_ID).starts_with("Press "));

    h.click(cx, example_id(1));
    assert_eq!(h.code(cx), EXAMPLES[1].code);
    assert_eq!(h.read(cx, |w, _| w.tabs.len()), 1);

    h.with_window(cx, |window, cx| {
        window.click_with_modifiers(example_id(2), Modifiers::secondary_key(cx), cx)
    });
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (2, 1));
    assert_eq!(h.code(cx), EXAMPLES[2].code);

    h.run(cx, EXAMPLES[0].code);
    assert!(!h.present(cx, SANDBOX_EMPTY_ID));
}

#[gpui_kit::test]
fn a_new_sandbox_tab_opens_with_the_starter(cx: &mut TestAppContext) {
    let project = tempfile::tempdir().unwrap();
    let Some(h) = open_on(cx, TargetSpec::local(project.path())) else {
        return;
    };
    assert!(!h.present(cx, SANDBOX_EMPTY_ID), "only sandbox tabs");
    h.update(cx, |w, window, cx| {
        w.open_spec(TargetSpec::sandbox(), true, window, cx)
    });
    let code = h.code(cx);
    assert!(
        code.starts_with("<?php\n\n// Plain PHP, no project."),
        "{code}"
    );
    assert!(code.contains("dump("));
    h.run(cx, &code);
    let tab = h.tab(cx);
    let cards = tab.read_with(cx, |tab, _| tab.run.cards.len());
    assert!(cards >= 2, "a dump card and the result");
}
