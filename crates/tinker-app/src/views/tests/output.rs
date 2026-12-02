use super::*;
use crate::views::result::{WARNINGS_LINK_ID, WARNINGS_STRIP_ID, stream_line_id, warning_group_id};

fn fixture() -> Option<std::path::PathBuf> {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/laravel");
    if fixture.join("artisan").exists() {
        Some(fixture)
    } else {
        eprintln!("skipping: Laravel fixture missing");
        None
    }
}

#[gpui_kit::test]
fn repeated_warnings_merge_and_the_strip_links_to_output(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(
        cx,
        "<?php\nfor ($i = 0; $i < 240; $i++) { $a = []; $a['vat']; }\necho \"done\\n\";\n1",
    );
    let strip = h.label(cx, WARNINGS_STRIP_ID);
    assert!(
        strip.starts_with("1 warning Undefined array key \"vat\""),
        "{strip}"
    );
    assert_eq!(h.label(cx, section_id(Section::Output)), "Output 2");

    h.click(cx, WARNINGS_LINK_ID);
    let section = h.tab(cx).read_with(cx, |tab, _| tab.view.section);
    assert_eq!(section, Section::Output);
    assert_eq!(
        h.label(cx, warning_group_id(0)),
        "Warning: Undefined array key \"vat\" raised 240 times"
    );
    assert!(!h.present(cx, warning_group_id(1)));
    assert_eq!(h.label(cx, stream_line_id(0)), "done");

    let find = h.tab(cx).read_with(cx, |tab, _| tab.output_find.clone());
    h.with_window(cx, |window, cx| {
        find.update(cx, |input, cx| input.set_value("vat", window, cx));
    });
    assert!(h.present(cx, warning_group_id(0)));
    assert!(!h.present(cx, stream_line_id(0)));
}

#[gpui_kit::test]
fn log_messages_join_the_stream(cx: &mut TestAppContext) {
    let Some(fixture) = fixture() else { return };
    let Some(h) = open_on(cx, TargetSpec::local(canonical_project(&fixture))) else {
        return;
    };
    h.run(
        cx,
        "<?php\necho 'before';\nIlluminate\\Support\\Facades\\Log::info('x');\n1",
    );
    h.click(cx, section_id(Section::Output));
    assert_eq!(h.label(cx, stream_line_id(0)), "before");
    assert_eq!(h.label(cx, stream_line_id(1)), "[info] x");
    assert_eq!(h.label(cx, OUTPUT_ID), "before\n[info] x");
}
