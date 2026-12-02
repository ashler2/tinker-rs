use super::*;
use crate::views::result::KEY_STRIP_ID;
use crate::views::tab::{FOCUS_RING_ID, RESULTS_PANE_ID};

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
    assert_eq!(h.label(cx, table_id(0)), "1 of 3");
    assert_eq!(h.label(cx, table_row_id(0, 0)), "1 | a,x");

    h.click(cx, table_button_id(0, "mode-tree"));
    assert!(!h.present(cx, table_id(0)));
    h.click(cx, table_button_id(0, "mode-table"));
    assert_eq!(h.label(cx, table_id(0)), "1 of 3");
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
        matches!(tab.warm(), tinker_core::runtime::WarmState::Ready { .. })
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
        crate::value_tree::rows(&tab.run.cards[0].value, &tab.view.expansions[&0], false).len()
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
            crate::value_tree::rows(&tab.run.cards[0].value, &expansion, false)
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

fn results_focused(h: &Harness, cx: &mut TestAppContext) -> bool {
    let tab = h.tab(cx);
    h.with_window(cx, |window, cx| {
        tab.read(cx).results_focus.contains_focused(window, cx)
    })
}

#[gpui_kit::test]
fn cmd_j_moves_focus_between_editor_and_results(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(
        cx,
        "<?php\n[['id' => 2, 'name' => 'b'], ['id' => 1, 'name' => 'a']]",
    );
    assert!(!h.present(cx, FOCUS_RING_ID));
    assert!(!h.present(cx, KEY_STRIP_ID));

    h.press(cx, "secondary-j");
    assert!(results_focused(&h, cx));
    assert!(h.present(cx, FOCUS_RING_ID));
    assert!(h.present(cx, KEY_STRIP_ID));
    assert_eq!(h.label(cx, RESULTS_PANE_ID), "focused");

    h.press(cx, "down");
    assert_eq!(selected(&h, cx), Some(0));
    h.press(cx, "secondary-c");
    assert_eq!(clipboard(cx), "{\n  \"id\": 2,\n  \"name\": \"b\"\n}");
    h.press(cx, "down");
    h.press(cx, "up");
    assert_eq!(selected(&h, cx), Some(0));
    h.press(cx, "right");
    h.press(cx, "right");
    let column = h.tab(cx).read_with(cx, |tab, _| tab.view.tables[&0].column);
    assert_eq!(column, Some(1));

    h.press(cx, "secondary-j");
    assert!(!results_focused(&h, cx));
    assert!(!h.present(cx, FOCUS_RING_ID));
    assert!(!h.present(cx, KEY_STRIP_ID));
    let tab = h.tab(cx);
    let editor = h.with_window(cx, |window, cx| {
        tab.read(cx)
            .editor
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    });
    assert!(editor);
}

fn selected(h: &Harness, cx: &mut TestAppContext) -> Option<usize> {
    h.tab(cx)
        .read_with(cx, |tab, _| tab.view.tables[&0].selected)
}

#[gpui_kit::test]
fn slash_filters_and_escape_clears(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(
        cx,
        "<?php\ndump([['n' => 'x'], ['n' => 'y']]);\n[['id' => 1], ['id' => 2], ['id' => 3]]",
    );
    h.press(cx, "secondary-j");
    h.press(cx, "]");
    assert_eq!(h.tab(cx).read_with(cx, |tab, _| tab.key_card()), Some(1));
    h.press(cx, "/");
    assert!(results_focused(&h, cx));
    h.with_window(cx, |window, cx| window.input("2", cx));
    assert_eq!(h.label(cx, table_id(1)), "1 of 3");

    h.press(cx, "escape");
    assert_eq!(h.label(cx, table_id(1)), "3 rows");
    let pane = h.tab(cx).read_with(cx, |tab, _| tab.results_focus.clone());
    assert!(h.with_window(cx, |window, _| pane.is_focused(window)));
    h.press(cx, "[");
    assert_eq!(h.tab(cx).read_with(cx, |tab, _| tab.key_card()), Some(0));
}

fn key_words(h: &Harness, cx: &mut TestAppContext) -> Vec<String> {
    h.label(cx, KEY_STRIP_ID)
        .split(", ")
        .map(|hint| hint.split_once(" (").unwrap().0.to_owned())
        .collect()
}

#[gpui_kit::test]
fn the_key_strip_lists_only_keys_that_apply(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\ndump(1);\n[['id' => 1], ['id' => 2]]");
    h.press(cx, "secondary-j");
    // Low-priority hints drop out when the platform's font is wider, so only the
    // must-have ones are pinned.
    let words = key_words(&h, cx);
    let table = [
        "rows", "columns", "copy row", "cards", "filter", "clear", "editor",
    ];
    assert!(
        words.iter().all(|w| table.contains(&w.as_str())),
        "{words:?}"
    );
    for must in ["rows", "columns", "copy row", "editor"] {
        assert!(words.iter().any(|w| w == must), "{must} missing: {words:?}");
    }

    h.press(cx, "[");
    assert_eq!(key_words(&h, cx), ["cards", "editor"], "a tree card");

    let tab = h.tab(cx);
    tab.update(cx, |tab, cx| {
        tab.view.section = Section::Queries;
        cx.notify();
    });
    assert_eq!(key_words(&h, cx), ["editor"]);

    h.run(cx, "<?php\nthrow new Exception('x');");
    h.press(cx, "secondary-j");
    tab.update(cx, |tab, cx| {
        tab.view.section = Section::Result;
        cx.notify();
    });
    assert!(h.present(cx, ERROR_ID));
    assert_eq!(key_words(&h, cx), ["editor"]);
}

#[gpui_kit::test]
fn a_narrow_key_strip_drops_hints_instead_of_clipping(cx: &mut TestAppContext) {
    use crate::views::result::key_hint_id;
    use crate::views::tab::EDITOR_WIDTH;
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\ndump(1);\n[['id' => 1], ['id' => 2]]");
    h.press(cx, "secondary-j");
    resize(&h, cx, EDITOR_WIDTH.as_f32() + 440.);
    let words = key_words(&h, cx);
    assert!(words.len() < 7, "{words:?}");
    assert!(words.contains(&"rows".to_owned()) && words.contains(&"editor".to_owned()));
    assert!(!words.contains(&"clear".to_owned()), "{words:?}");
    let strip = bounds(&h, cx, KEY_STRIP_ID);
    for word in &words {
        let hint = bounds(&h, cx, key_hint_id(word));
        assert!(hint.right() <= strip.right(), "{word} is cut off");
    }
}

#[gpui_kit::test]
fn a_long_write_query_wraps_with_its_badges_top_right(cx: &mut TestAppContext) {
    use crate::views::queries::{query_id, query_sql_id, query_write_id};
    let Some(fixture) = crate::completion::laravel_fixture() else {
        return;
    };
    let Some(h) = open_on(cx, TargetSpec::local(fixture)) else {
        return;
    };
    h.run(
        cx,
        "<?php\nApp\\Models\\User::whereKey(0)->update(['name' => str_repeat('nobody ', 40), 'email' => 'none@example.test']);",
    );
    let tab = h.tab(cx);
    tab.update(cx, |tab, cx| {
        tab.view.section = Section::Queries;
        cx.notify();
    });
    let write = (0..20)
        .find(|&i| h.present(cx, query_write_id(i)))
        .expect("a write row");
    let row = bounds(&h, cx, query_id(write));
    let sql = bounds(&h, cx, query_sql_id(write));
    let badge = bounds(&h, cx, query_write_id(write));
    assert!(h.label(cx, query_id(write)).contains("none@example.test"));
    assert!(
        sql.size.height > px(40.),
        "wraps onto several lines: {sql:?}"
    );
    assert!(sql.right() <= badge.left(), "{sql:?} {badge:?}");
    assert!(
        badge.top() - row.top() < px(10.),
        "the badge stays at the top"
    );
}

fn resize(h: &Harness, cx: &mut TestAppContext, width: f32) {
    cx.simulate_window_resize(h.window.into(), size(px(width), px(800.)));
    for _ in 0..3 {
        h.with_window(cx, |_, _| ());
    }
}

fn bounds(
    h: &Harness,
    cx: &mut TestAppContext,
    id: impl Into<gpui_kit::ElementId>,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let id = id.into();
    h.with_window(cx, |window, _| window.find(id).bounds())
}

#[gpui_kit::test]
fn a_collection_header_stays_on_one_line_and_folds_its_filter(cx: &mut TestAppContext) {
    use crate::views::result::{card_element_id, card_head_id, card_toolbar_id, filter_toggle_id};
    use crate::views::tab::EDITOR_WIDTH;
    let Some(fixture) = crate::completion::laravel_fixture() else {
        return;
    };
    let Some(h) = open_on(cx, TargetSpec::local(fixture)) else {
        return;
    };
    h.run(cx, "<?php\nApp\\Models\\User::all()");
    for results in [1000., 600., 520., 460.] {
        resize(&h, cx, EDITOR_WIDTH.as_f32() + results);
        let head = bounds(&h, cx, card_head_id(0));
        let toolbar = bounds(&h, cx, card_toolbar_id(0));
        let badge = bounds(&h, cx, card_element_id("card-type", 0));
        let class = bounds(&h, cx, card_element_id("card-class", 0));
        assert!(head.size.height <= px(32.5), "{results}: {head:?}");
        assert!(
            (toolbar.center().y - badge.center().y).abs() < px(1.),
            "{results}: one row"
        );
        assert!(
            toolbar.right() <= head.right(),
            "{results}: {toolbar:?} {head:?}"
        );
        assert!(class.right() <= toolbar.left(), "{results}");
        let folded = results < 700.;
        assert_eq!(h.present(cx, filter_toggle_id(0)), folded, "{results}");
        if folded {
            let toggle = bounds(&h, cx, filter_toggle_id(0));
            assert!(toggle.right() <= toolbar.left(), "{results}: {toggle:?}");
        }
    }

    h.click(cx, filter_toggle_id(0));
    assert!(
        !h.present(cx, filter_toggle_id(0)),
        "clicking opens the filter"
    );
    h.with_window(cx, |window, cx| window.input("zzz", cx));
    assert!(h.label(cx, table_id(0)).starts_with("0 of "));
}

#[gpui_kit::test]
fn expanding_a_card_hides_the_others_and_escape_comes_back(cx: &mut TestAppContext) {
    use crate::views::result::{BACK_CHIP_ID, card_element_id};
    let Some(h) = open(cx) else { return };
    h.run(
        cx,
        "<?php\ndump('first');\n[['id' => 1, 'n' => 'a'], ['id' => 2, 'n' => 'b']]",
    );
    let tab = h.tab(cx);
    h.with_window(cx, |window, cx| {
        let filter = tab.read(cx).view.tables[&1].filter.clone();
        let focus = filter.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        window.input("b", cx);
    });
    assert_eq!(h.label(cx, table_id(1)), "1 of 2");

    h.click(cx, card_element_id("expand", 1));
    assert!(h.present(cx, BACK_CHIP_ID));
    assert!(h.present(cx, card_id(1)));
    assert!(!h.present(cx, card_id(0)));

    h.press(cx, "escape");
    assert!(!h.present(cx, BACK_CHIP_ID));
    assert!(h.present(cx, card_id(0)));
    assert_eq!(h.label(cx, table_id(1)), "1 of 2");
}

#[gpui_kit::test]
fn a_cut_short_list_says_so_and_counts_filter_matches(cx: &mut TestAppContext) {
    use crate::views::result::truncated_note_id;
    let Some(h) = open(cx) else { return };
    h.run(
        cx,
        "<?php\narray_map(fn ($i) => ['id' => $i, 'g' => $i % 119 ? 'y' : 'x'], range(1, 12000))",
    );
    assert_eq!(
        h.label(cx, truncated_note_id(0)),
        "Returned 12,000 rows, showing the first 5,000. Raise the limit in Settings"
    );
    assert_eq!(h.label(cx, table_id(0)), "5,000 rows");
    let tab = h.tab(cx);
    h.with_window(cx, |window, cx| {
        let filter = tab.read(cx).view.tables[&0].filter.clone();
        let focus = filter.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        window.input("x", cx);
    });
    assert_eq!(h.label(cx, table_id(0)), "42 of 5,000");
}
