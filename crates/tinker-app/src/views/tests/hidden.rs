use super::*;
use crate::views::result::{card_element_id, copy_value_id, hidden_row_id, reveal_id};

fn clipboard(cx: &mut TestAppContext) -> String {
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default()
}

fn on_fixture(cx: &mut TestAppContext) -> Option<Harness> {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/laravel");
    if !fixture.join("artisan").exists() {
        eprintln!("skipping: Laravel fixture missing");
        return None;
    }
    open_on(cx, TargetSpec::local(canonical_project(&fixture)))
}

fn rendered_labels(h: &Harness, cx: &mut TestAppContext) -> String {
    h.with_window(cx, |window, _| {
        gpui_kit::base::test_support::snapshots(window)
            .iter()
            .filter_map(|s| s.label().map(str::to_owned))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

#[gpui_kit::test]
fn a_model_folds_its_hidden_attributes_until_revealed(cx: &mut TestAppContext) {
    let Some(h) = on_fixture(cx) else { return };
    h.run(cx, "<?php\ndump(App\\Models\\User::first());\n1");
    let fold = "0/h";
    assert_eq!(
        h.label(cx, hidden_row_id(0, fold)),
        "hidden (2) password, remember_token"
    );
    assert!(!h.present(cx, tree_row_id(0, "0/h/0")));
    assert!(!rendered_labels(&h, cx).contains("$2y$"));
    let copy = h.with_window(cx, |window, _| {
        window.find(copy_value_id(0, fold)).disabled()
    });
    assert_eq!(copy, Some(true));

    hover(&h, cx, tree_row_id(0, "0/2"));
    h.click(cx, copy_value_id(0, "0/2"));
    assert_eq!(clipboard(cx), "user1@example.test");
    h.with_window(cx, |window, cx| {
        window.click_with_modifiers(copy_value_id(0, "0/2"), gpui_kit::Modifiers::alt(), cx)
    });
    assert_eq!(clipboard(cx), "App\\Models\\User::first()->email");

    h.click(cx, crate::views::result::table_button_id(0, "mode-text"));
    assert!(
        !h.label(cx, card_element_id("card-text", 0))
            .contains("password")
    );

    h.click(cx, crate::views::result::table_button_id(0, "mode-tree"));
    h.click(cx, reveal_id(0, fold));
    assert!(h.present(cx, tree_row_id(0, "0/h/0")));
    hover(&h, cx, tree_row_id(0, "0/h/0"));
    h.click(cx, copy_value_id(0, "0/h/0"));
    assert!(clipboard(cx).starts_with("$2y$"));
    h.click(cx, crate::views::result::table_button_id(0, "mode-text"));
    assert!(
        h.label(cx, card_element_id("card-text", 0))
            .contains("password")
    );
}

fn hover(h: &Harness, cx: &mut TestAppContext, id: gpui_kit::ElementId) {
    h.with_window(cx, |window, cx| window.hover(id, cx));
}

#[gpui_kit::test]
fn a_table_of_models_hides_columns_behind_a_chip(cx: &mut TestAppContext) {
    let Some(h) = on_fixture(cx) else { return };
    h.run(cx, "<?php\nApp\\Models\\User::all()");
    let chip = card_element_id("hidden-chip", 0);
    assert!(h.label(cx, chip.clone()).contains("+2 hidden"));
    let columns = h
        .tab(cx)
        .read_with(cx, |tab, _| tab.view.tables[&0].data.columns.clone());
    assert!(!columns.iter().any(|c| c == "password"), "{columns:?}");

    h.click(cx, table_row_id(0, 0));
    h.click(cx, table_button_id(0, "copy-row"));
    assert!(!clipboard(cx).contains("password"));
    h.click(cx, table_button_id(0, "copy-csv"));
    assert!(!clipboard(cx).contains("password"));

    h.click(cx, chip);
    h.click(cx, table_row_id(0, 0));
    h.click(cx, table_button_id(0, "copy-row"));
    assert!(clipboard(cx).contains("\"password\": \"$2y$"));
}
