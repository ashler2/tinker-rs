use super::*;

#[gpui_kit::test]
fn run_shows_a_result_card(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    assert_eq!(h.label(cx, RESULT_ID), "Press Run to execute the code.");

    h.run(cx, "<?php\n1 + 1");

    assert_eq!(h.label(cx, card_id(0)), "Result: 2");
    assert!(h.label(cx, STATUS_ID).starts_with("Done in"));
    let status_bar = h.label(cx, STATUS_BAR_ID);
    assert!(status_bar.starts_with("php "), "{status_bar}");
    assert!(status_bar.ends_with(" KB") || status_bar.ends_with(" MB"));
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

#[gpui_kit::test]
fn run_selection_runs_only_the_selected_lines(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    let code = "<?php\ndump('first');\ndump('second');\n'last'";
    h.set_code(cx, code);
    h.wait_for(cx, |tab| tab.session().is_some());
    let tab = h.tab(cx);
    let start = code.find("dump('second')").unwrap();
    h.with_window(cx, |_, cx| {
        let editor = tab.read(cx).editor.clone();
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(start..start + 4, cx)
        });
    });
    h.press(cx, "secondary-shift-r");
    h.wait_for(cx, |tab| tab.run.status == Status::Finished);
    assert_eq!(h.label(cx, card_id(0)), "dump · line 3: \"second\"");
    let cards = h.tab(cx).read_with(cx, |tab, _| tab.run.cards.len());
    assert_eq!(cards, 2, "the dump and its returned value");
    assert_eq!(h.code(cx), code);
}

#[gpui_kit::test]
fn the_error_card_lists_app_frames_and_jumps_to_your_code(cx: &mut TestAppContext) {
    use crate::views::result::{FRAMES_ALL_ID, FRAMES_APP_ID, frame_id};
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/laravel");
    if !fixture.join("artisan").exists() {
        eprintln!("skipping: Laravel fixture missing");
        return;
    }
    let Some(h) = open_on(cx, TargetSpec::local(canonical_project(&fixture))) else {
        return;
    };
    h.run(
        cx,
        "<?php\n$f = function () {\n    throw new RuntimeException('x');\n};\ncollect([1])->map($f);",
    );
    let frames = h.tab(cx).read_with(cx, |tab, _| {
        tab.run.error.as_ref().unwrap().exception.frames.clone()
    });
    assert!(frames.iter().any(|f| f.vendor), "{frames:?}");
    h.click(cx, FRAMES_APP_ID);
    for (i, frame) in frames.iter().enumerate() {
        assert_eq!(h.present(cx, frame_id(i)), !frame.vendor, "frame {i}");
    }
    h.click(cx, FRAMES_ALL_ID);
    h.click(cx, FRAMES_APP_ID);

    let (index, line) = frames
        .iter()
        .enumerate()
        .find_map(|(i, f)| f.editor_line.filter(|_| f.file.is_none()).map(|l| (i, l)))
        .expect("a frame in the editor code");
    assert!(
        h.label(cx, frame_id(index))
            .starts_with("your code editor line")
    );
    h.click(cx, frame_id(index));
    let cursor = h
        .tab(cx)
        .read_with(cx, |tab, cx| tab.editor.read(cx).cursor_position().line);
    assert_eq!(cursor + 1, line);
}
