use super::*;

fn completions(h: &Harness, cx: &mut TestAppContext) -> Option<Vec<(String, Option<String>)>> {
    let tab = h.tab(cx);
    h.with_window(cx, |_, cx| {
        let menu = tab.read(cx).editor.read(cx).completion_menu_state();
        menu.open.then(|| {
            menu.items
                .iter()
                .map(|i| (i.label.clone(), i.detail.clone()))
                .collect()
        })
    })
}

/// Waits for the tab's session and its full completion index.
fn wait_for_index(h: &Harness, cx: &mut TestAppContext) {
    let tab = h.tab(cx);
    h.wait_until(cx, |cx| {
        tab.read_with(cx, |tab, _| tab.completions.borrow().len() > 1000)
    });
}

fn type_text(h: &Harness, cx: &mut TestAppContext, text: &str) {
    for c in text.chars() {
        h.with_window(cx, |window, cx| window.input(&c.to_string(), cx));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn typing_suggests_built_in_functions_and_enter_accepts(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "a");
    assert_eq!(completions(&h, cx), None, "one letter is not enough");
    type_text(&h, cx, "rr");
    let items = completions(&h, cx).expect("menu open");
    assert!(
        items.iter().any(|(label, _)| label == "array_map"),
        "{items:?}"
    );
    let (first, _) = items[0].clone();
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), first);
    assert_eq!(completions(&h, cx), None);
}

#[gpui_kit::test]
fn ctrl_space_opens_completions_and_respects_the_setting(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    cx.update(|cx| cx.set_global(crate::completion::provider::Autocomplete(false)));
    type_text(&h, cx, "<?php\nstr_rep");
    assert_eq!(completions(&h, cx), None, "typing doesn't suggest when off");
    h.press(cx, "ctrl-space");
    cx.run_until_parked();
    let items = completions(&h, cx).expect("menu open");
    assert_eq!(items[0].0, "str_repeat");
    assert!(
        items[0]
            .1
            .as_deref()
            .unwrap()
            .starts_with("str_repeat(string $string")
    );
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "<?php\nstr_repeat");
}

#[gpui_kit::test]
fn project_classes_are_suggested_with_their_namespace(cx: &mut TestAppContext) {
    let Some(fixture) = crate::completion::laravel_fixture() else {
        return;
    };
    let Some(h) = open_on(cx, TargetSpec::local(fixture)) else {
        return;
    };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "Use");
    let items = completions(&h, cx).expect("menu open");
    assert_eq!(
        items[0],
        ("User".to_owned(), Some("App\\Models\\User".to_owned()))
    );
}

/// Types `text` and waits for the member menu that PHP fills.
fn member_completions(
    h: &Harness,
    cx: &mut TestAppContext,
    text: &str,
) -> Vec<(String, Option<String>)> {
    h.set_code(cx, "");
    type_text(h, cx, text);
    let mut items = None;
    h.wait_until(cx, |cx| {
        items = completions(h, cx);
        items.is_some()
    });
    items.expect("member menu open")
}

fn laravel_harness(cx: &mut TestAppContext) -> Option<Harness> {
    let fixture = crate::completion::laravel_fixture()?;
    let h = open_on(cx, TargetSpec::local(fixture))?;
    wait_for_index(&h, cx);
    Some(h)
}

#[gpui_kit::test]
fn model_statics_offer_builder_methods(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    let items = member_completions(&h, cx, "User::");
    for name in ["where", "find", "query"] {
        assert!(
            items.iter().any(|(label, _)| label == name),
            "{name}: {items:?}"
        );
    }
    type_text(&h, cx, "fir");
    let items = completions(&h, cx).expect("menu still open");
    assert_eq!(items[0].0, "first");
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "User::first");
}

#[gpui_kit::test]
fn model_instances_offer_columns_with_their_type(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    let items = member_completions(&h, cx, "$u = User::first();\n$u->");
    let email = items
        .iter()
        .find(|(label, _)| label == "email")
        .expect("email");
    assert!(email.1.as_deref().unwrap().contains("varchar"), "{email:?}");
    assert!(
        items.iter().all(|(label, _)| label != "where"),
        "no statics"
    );
}

#[gpui_kit::test]
fn facades_offer_their_root_methods(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    let items = member_completions(&h, cx, "DB::");
    assert!(items.iter().any(|(label, _)| label == "table"), "{items:?}");
    type_text(&h, cx, "sel");
    let items = completions(&h, cx).expect("menu still open");
    assert_eq!(items[0].0, "select");
}

#[gpui_kit::test]
fn unknown_receivers_suggest_nothing(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "$x->");
    for _ in 0..5 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(completions(&h, cx), None);
}

#[gpui_kit::test]
fn tab_accepts_the_highlighted_completion(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "array_ma");
    let items = completions(&h, cx).expect("menu open");
    assert_eq!(items[0].0, "array_map");
    h.press(cx, "tab");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "array_map");
    assert_eq!(completions(&h, cx), None);
}

#[gpui_kit::test]
fn tab_without_a_menu_indents(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    h.press(cx, "tab");
    cx.run_until_parked();
    let code = h.code(cx);
    assert!(!code.is_empty() && code.trim().is_empty(), "{code:?}");
}

#[gpui_kit::test]
fn escape_closes_the_menu_and_shift_tab_outdents(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    h.set_code(cx, "");
    type_text(&h, cx, "arr");
    assert!(completions(&h, cx).is_some());
    h.press(cx, "escape");
    cx.run_until_parked();
    assert_eq!(completions(&h, cx), None);
    assert_eq!(h.code(cx), "arr");
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "arr\n");
    type_text(&h, cx, "  arr");
    assert!(completions(&h, cx).is_some());
    h.press(cx, "shift-tab");
    cx.run_until_parked();
    assert_eq!(completions(&h, cx), None);
    assert_eq!(h.code(cx), "arr\narr");
}

#[gpui_kit::test]
fn tab_and_enter_accept_members(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    member_completions(&h, cx, "User::fi");
    let items = completions(&h, cx).expect("menu open");
    assert_eq!(items[0].0, "find");
    h.press(cx, "tab");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "User::find");

    member_completions(&h, cx, "$u = User::first();\n$u->ema");
    h.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(h.code(cx), "$u = User::first();\n$u->email");
}

/// Sets `code`, puts the caret at `line`/`column`, asks for hover and waits for its markdown.
fn hover_at(h: &Harness, cx: &mut TestAppContext, code: &str, line: u32, column: u32) -> String {
    h.set_code(cx, code);
    let editor = h.tab(cx).read_with(cx, |tab, _| tab.editor.clone());
    h.with_window(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_cursor_position(
                gpui_kit::component::input::Position::new(line, column),
                window,
                cx,
            );
            editor.show_hover(window, cx);
        })
    });
    let mut text = None;
    h.wait_until(cx, |cx| {
        text = editor.read_with(cx, |editor, _| {
            editor
                .hover_popover()
                .map(|popover| match &popover.hover.contents {
                    lsp_types::HoverContents::Markup(markup) => markup.value.clone(),
                    other => panic!("{other:?}"),
                })
        });
        text.is_some()
    });
    text.unwrap()
}

#[gpui_kit::test]
fn hovering_a_built_in_function_shows_its_signature(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    wait_for_index(&h, cx);
    let text = hover_at(&h, cx, "array_map(null, [1]);", 0, 3);
    assert!(
        text.starts_with("```php\nfunction array_map(?callable $callback, array $array"),
        "{text}"
    );
}

#[gpui_kit::test]
fn hovering_a_model_method_shows_its_signature(cx: &mut TestAppContext) {
    let Some(h) = laravel_harness(cx) else { return };
    let text = hover_at(&h, cx, "User::find(1);", 0, 8);
    assert!(text.contains("::find("), "{text}");
    let text = hover_at(&h, cx, "$u = User::first();\n$u->email;", 1, 6);
    assert!(text.contains("->email: varchar"), "{text}");
    let text = hover_at(&h, cx, "DB::table('users');", 0, 6);
    assert!(text.contains("::table("), "{text}");
    let text = hover_at(&h, cx, "User::find(1);", 0, 2);
    assert!(text.contains("class App\\Models\\User"), "{text}");
    let text = hover_at(&h, cx, "collect([]);", 0, 2);
    assert!(text.starts_with("```php\nfunction collect("), "{text}");
    assert!(text.ends_with("_Laravel helper_"), "{text}");
    assert!(text.contains("collection"), "{text}");
}

#[gpui_kit::test]
fn hovering_a_documented_method_shows_its_docblock(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("vendor")).unwrap();
    std::fs::write(
        dir.path().join("vendor/autoload.php"),
        "<?php require __DIR__.'/../Box.php';",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("Box.php"),
        "<?php\n/** A box. */\nclass Box {\n  /**\n   * Adds one item.\n   *\n   * Then counts.\n   */\n  public function add(int $n = 1): static { return $this; }\n}",
    )
    .unwrap();
    let Some(h) = open_on(cx, TargetSpec::local(canonical_project(dir.path()))) else {
        return;
    };
    wait_for_index(&h, cx);
    let text = hover_at(&h, cx, "$b = new Box;\n$b->add();", 1, 5);
    assert_eq!(
        text,
        "```php\nBox->add(int $n = 1): static\n```\n\nAdds one item.\n\nThen counts."
    );
    let text = hover_at(&h, cx, "$b = new Box;", 0, 10);
    assert_eq!(text, "```php\nclass Box\n```\n\nA box.");
}

fn same_color(actual: Option<gpui_kit::Hsla>, expected: gpui_kit::Hsla) -> bool {
    actual.is_some_and(|actual| {
        let (a, e) = (gpui_kit::Rgba::from(actual), gpui_kit::Rgba::from(expected));
        [a.r - e.r, a.g - e.g, a.b - e.b]
            .iter()
            .all(|d| d.abs() < 0.01)
    })
}

#[gpui_kit::test]
fn php_is_highlighted_in_the_frame_hues_without_an_opening_tag(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use gpui_kit::component::highlighter::SyntaxHighlighter;
    use tinker_core::storage::ThemeChoice;
    let Some(h) = open(cx) else { return };
    let code = "$user = User::where('active', true)->first(); // note\n";
    let rope = gpui_kit::base::input::Rope::from_str(code);
    let mut highlighter = SyntaxHighlighter::new("php");
    highlighter.update(None, &rope, None);
    for choice in [ThemeChoice::Dark, ThemeChoice::Light] {
        let (palette, theme) = h.with_window(cx, |window, cx| {
            crate::theme::apply(choice, 13., window, cx);
            (crate::theme::tokens(cx), cx.theme().highlight_theme.clone())
        });
        let styles = highlighter.styles(&(0..code.len()), &*theme);
        let color = |needle: &str| {
            let at = code.find(needle).unwrap();
            styles
                .iter()
                .find(|(range, _)| range.contains(&at))
                .and_then(|(_, style)| style.color)
        };
        assert!(same_color(color("User"), palette.syn_cls), "{choice:?}");
        assert!(same_color(color("'active'"), palette.syn_str), "{choice:?}");
        assert!(same_color(color("true"), palette.syn_num), "{choice:?}");
        assert!(same_color(color("// note"), palette.subtle), "{choice:?}");
        assert!(same_color(color("first"), palette.fg), "{choice:?}");
    }
}

#[gpui_kit::test]
fn run_button_is_filled_with_the_accent(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use tinker_core::storage::ThemeChoice;
    let Some(h) = open(cx) else { return };
    for choice in [ThemeChoice::Dark, ThemeChoice::Light] {
        let (palette, button, background) = h.with_window(cx, |window, cx| {
            crate::theme::apply(choice, 13., window, cx);
            let theme = cx.theme();
            (
                crate::theme::tokens(cx),
                theme.button_primary,
                theme.tokens.button_primary.background,
            )
        });
        assert_eq!(button, palette.accent, "{choice:?}");
        assert_eq!(background, palette.accent.into(), "{choice:?}");
    }
    assert!(h.label(cx, RUN_ID).starts_with("Run"));
}

fn editor_marks(h: &Harness, cx: &mut TestAppContext) -> (usize, bool) {
    let tab = h.tab(cx);
    tab.read_with(cx, |tab, cx| {
        let editor = tab.editor.read(cx);
        (
            editor.diagnostics().map_or(0, |set| set.len()),
            editor.diagnostic_popover().is_some(),
        )
    })
}

#[gpui_kit::test]
fn editing_and_rerunning_clear_the_error_marker_and_its_popover(cx: &mut TestAppContext) {
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n$user = null;\n$user->name();");
    let tab = h.tab(cx);
    let entry = tab.read_with(cx, |tab, cx| {
        let editor = tab.editor.read(cx);
        editor
            .diagnostics()
            .and_then(|set| set.iter().next().cloned())
    });
    let entry = entry.expect("the failing line is marked");
    let hover = |cx: &mut TestAppContext| {
        let entry = entry.clone();
        h.with_window(cx, |_, cx| {
            let editor = tab.read(cx).editor.clone();
            editor.update(cx, |editor, cx| editor.present_diagnostic(entry, cx));
        });
    };
    hover(cx);
    assert_eq!(editor_marks(&h, cx), (1, true));

    type_text(&h, cx, " ");
    assert_eq!(editor_marks(&h, cx), (0, false), "typing clears them");

    h.set_code(cx, "<?php\n1 + 1");
    hover(cx);
    h.with_window(cx, |window, cx| window.click(RUN_ID, cx));
    h.wait_for(cx, |tab| {
        tab.latest_state()
            .is_some_and(|s| s.status == Status::Finished)
    });
    assert_eq!(editor_marks(&h, cx), (0, false), "a clean run clears them");
}

#[gpui_kit::test]
fn the_failing_line_gets_a_gutter_dot_until_the_code_changes(cx: &mut TestAppContext) {
    use gpui_kit::AssetSource;
    let Some(h) = open(cx) else { return };
    h.run(cx, "<?php\n$user = null;\n$user->name();");
    let tab = h.tab(cx);
    let marks = |cx: &mut TestAppContext| {
        tab.read_with(cx, |tab, cx| {
            tab.gutter_marks(cx)
                .iter()
                .map(|mark| {
                    let (icon, color) = mark.gutter_icon().expect("a gutter icon");
                    (mark.row(), icon.to_string(), color)
                })
                .collect::<Vec<_>>()
        })
    };
    let danger = cx.update(|cx| crate::theme::tokens(cx).danger);
    let dot = crate::views::tab::ERROR_DOT.to_owned();
    assert_eq!(marks(cx), vec![(2, dot.clone(), danger)]);
    assert!(crate::app::AppAssets.load(&dot).unwrap().is_some());

    type_text(&h, cx, " ");
    assert_eq!(marks(cx), vec![]);
}
