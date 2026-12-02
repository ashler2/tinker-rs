use crate::plain;
use crate::run_state::{
    Card, FrameGroup, RunState, Status, StreamKind, StreamLine, WarningGroup, format_ms,
    format_stamp, group_frames, short_path,
};
use crate::theme::{self, Palette};
use crate::value_tree::{self, Row};
use crate::views::tab::{Section, Tab, TableUi};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::rc::Rc;
use tinker_core::protocol::{Exception, Phase, Query, Warning};
use tinker_core::runtime::Outcome;

pub const RESULT_ID: &str = "result";
pub const STATUS_ID: &str = "run-status";
pub const ERROR_ID: &str = "error-card";
pub const OUTPUT_ID: &str = "output";
pub const PLAIN_ID: &str = "plain-toggle";

pub fn card_id(index: usize) -> ElementId {
    ElementId::Name(format!("card-{index}").into())
}

pub fn query_id(index: usize) -> ElementId {
    ElementId::Name(format!("query-{index}").into())
}

pub fn section_id(section: Section) -> &'static str {
    match section {
        Section::Result => "section-result",
        Section::Queries => "section-queries",
        Section::Output => "section-output",
    }
}

pub const PROGRESS_ID: &str = "progress-line";
pub const KEY_STRIP_ID: &str = "key-strip";

/// The short state word in the results header; empty while idle or running.
pub fn state_word(run: &RunState) -> &'static str {
    match run.outcome() {
        None => "",
        Some(Outcome::Ok) => "Done",
        Some(Outcome::Cancelled) => "Cancelled",
        Some(Outcome::TimedOut) => "Timed out",
        Some(_) => "Error",
    }
}

fn section_tab(
    tab: &Tab,
    section: Section,
    name: &str,
    badge: Option<(String, Option<Hsla>)>,
    tokens: &Palette,
    cx: &mut Context<Tab>,
) -> AnyElement {
    let active = tab.view.section == section;
    let label = match &badge {
        Some((count, _)) => format!("{name} {count}"),
        None => name.to_owned(),
    };
    div()
        .id(section_id(section))
        .test_support()
        .aria_label(label)
        .relative()
        .h_flex()
        .h(theme::PANE_HEADER)
        .gap_2()
        .px_2()
        .text_size(theme::UI_TEXT)
        .cursor_pointer()
        .text_color(if active { tokens.fg } else { tokens.muted })
        .when(active, |s| s.font_medium())
        .child(name.to_owned())
        .children(badge.map(|(count, tone)| {
            let (fg, bg) = match tone {
                Some(tone) => (tone, tone.opacity(0.13)),
                None => (tokens.muted, tokens.surface_3),
            };
            div()
                .px_2()
                .rounded(px(9.))
                .text_size(theme::META_TEXT)
                .bg(bg)
                .text_color(fg)
                .child(count)
        }))
        .when(active, |s| {
            s.child(
                div()
                    .absolute()
                    .left_2()
                    .right_2()
                    .bottom_0()
                    .h(px(2.))
                    .bg(tokens.fg),
            )
        })
        .on_click(cx.listener(move |tab, _, _, cx| {
            tab.view.section = section;
            cx.notify();
        }))
        .into_any_element()
}

fn results_header(tab: &Tab, tokens: &Palette, cx: &mut Context<Tab>) -> AnyElement {
    let run = &tab.run;
    let failed = run.error.is_some()
        || matches!(
            run.outcome(),
            Some(Outcome::Failed(_) | Outcome::Exited | Outcome::TimedOut | Outcome::BootFailed)
        );
    let results = run.cards.len() + usize::from(failed);
    let result_badge =
        (results > 0).then(|| (results.to_string(), failed.then_some(tokens.danger)));
    let queries_badge = (!run.queries.is_empty()).then(|| (run.queries.len().to_string(), None));
    let groups = run.warning_groups().len();
    let lines = run.stream.len() + groups;
    let output_badge =
        (lines > 0).then(|| (lines.to_string(), (groups > 0).then_some(tokens.warn)));
    let word = state_word(run);
    let status = run.status_text();
    let state_icon = match word {
        "Done" => Some((IconName::Check, tokens.ok)),
        "Error" => Some((IconName::CircleX, tokens.danger)),
        _ => None,
    };
    let mut header = div()
        .h_flex()
        .h(theme::PANE_HEADER)
        .flex_none()
        .pr_2()
        .gap_1()
        .border_b_1()
        .border_color(tokens.border)
        .child(section_tab(
            tab,
            Section::Result,
            "Result",
            result_badge,
            tokens,
            cx,
        ))
        .child(section_tab(
            tab,
            Section::Queries,
            "Queries",
            queries_badge,
            tokens,
            cx,
        ))
        .child(section_tab(
            tab,
            Section::Output,
            "Output",
            output_badge,
            tokens,
            cx,
        ))
        .child(div().flex_1())
        .child(
            div()
                .id(STATUS_ID)
                .test_support()
                .aria_label(status)
                .h_flex()
                .gap_2()
                .text_size(theme::META_TEXT)
                .text_color(tokens.fg)
                .children(state_icon.map(|(icon, color)| {
                    div()
                        .text_color(color)
                        .child(theme::icon(icon, theme::ICON))
                }))
                .child(word)
                .into_any_element(),
        );
    if tab.view.section == Section::Output {
        header = header.child(
            div()
                .w(px(180.))
                .child(
                    Input::new(&tab.output_find)
                        .xsmall()
                        .prefix(theme::icon(IconName::Search, theme::ICON))
                        .cleanable(true),
                )
                .id(OUTPUT_FIND_ID),
        );
    }
    if tab.view.section == Section::Result {
        header = header.child(
            Button::new(PLAIN_ID)
                .ghost()
                .xsmall()
                .icon(IconName::TextAlignStart)
                .tooltip("Plain text")
                .selected(tab.view.plain)
                .on_click(cx.listener(|tab, _, _, cx| {
                    tab.view.plain = !tab.view.plain;
                    cx.notify();
                })),
        );
    }
    header
        .child(
            Button::new(crate::views::tab::CLEAR_ID)
                .ghost()
                .xsmall()
                .icon(IconName::Eraser)
                .tooltip(format!(
                    "Clear results {}",
                    crate::app::shortcut("clear_output", cx)
                ))
                .on_click(cx.listener(|tab, _, _, cx| tab.clear(cx))),
        )
        .into_any_element()
}

/// The neutral 2 px line under the results header while a run is in flight.
fn progress_line(tokens: &Palette) -> AnyElement {
    let bar = div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(relative(0.3))
        .bg(tokens.muted);
    let bar = if cfg!(test) {
        bar.left(relative(0.2)).into_any_element()
    } else {
        bar.with_animation(
            "progress",
            Animation::new(std::time::Duration::from_millis(1400)).repeat(),
            |bar, delta| bar.left(relative(delta * 1.3 - 0.3)),
        )
        .into_any_element()
    };
    div()
        .id(PROGRESS_ID)
        .test_support()
        .relative()
        .h(px(2.))
        .flex_none()
        .overflow_hidden()
        .bg(tokens.surface_3)
        .child(bar)
        .into_any_element()
}

fn key_strip(tokens: &Palette, cx: &App) -> AnyElement {
    let copy = if cfg!(target_os = "macos") {
        "⌘C"
    } else {
        "Ctrl+C"
    };
    let editor = crate::app::shortcut("focus_results", cx);
    let keys = [
        ("↑↓", "rows"),
        ("←→", "columns"),
        (copy, "copy row"),
        ("[ ]", "cards"),
        ("/", "filter"),
        ("esc", "clear"),
        (editor.as_str(), "editor"),
    ];
    div()
        .id(KEY_STRIP_ID)
        .test_support()
        .h_flex()
        .flex_none()
        .gap_4()
        .px_3()
        .py_2()
        .overflow_hidden()
        .border_t_1()
        .border_color(tokens.border)
        .bg(tokens.surface)
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .children(
            keys.into_iter()
                .filter(|(key, _)| !key.is_empty())
                .map(|(key, what)| {
                    div()
                        .h_flex()
                        .flex_none()
                        .gap_2()
                        .child(
                            div()
                                .px_1p5()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(tokens.border_strong)
                                .text_size(px(11.))
                                .child(key.to_owned()),
                        )
                        .child(what)
                }),
        )
        .into_any_element()
}

pub fn result_panel(tab: &Tab, focused: bool, cx: &mut Context<Tab>) -> impl IntoElement + use<> {
    let tokens = theme::tokens(cx);
    let header = results_header(tab, &tokens, cx);
    let body = match tab.view.section {
        Section::Result => result_section(tab, cx),
        Section::Queries => vec![queries_section(tab, cx).into_any_element()],
        Section::Output => vec![output_section(tab, cx).into_any_element()],
    };

    div()
        .id(RESULT_ID)
        .test_support()
        .aria_label(summary_label(tab))
        .v_flex()
        .flex_1()
        .min_h_0()
        .child(header)
        .when(tab.run.is_running(), |s| s.child(progress_line(&tokens)))
        .child(
            div()
                .id("results-scroll")
                .track_scroll(&tab.view.scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_2()
                .v_flex()
                .gap_2()
                .children(body),
        )
        .when(focused, |s| s.child(key_strip(&tokens, cx)))
}

fn summary_label(tab: &Tab) -> SharedString {
    let run = &tab.run;
    if run.status == Status::Idle && run.is_empty() {
        return "Press Run to execute the code.".into();
    }
    format!(
        "{} cards, {} queries, {}",
        run.cards.len(),
        run.queries.len(),
        run.status_text()
    )
    .into()
}

fn empty(text: &str, cx: &App) -> Div {
    div()
        .p_2()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}

pub const EMPTY_ID: &str = "result-empty";

fn empty_state(tab: &Tab, cx: &App) -> AnyElement {
    let shortcut = crate::app::shortcut;
    let lines: Vec<String> = match tab.run.status {
        Status::Running => vec!["Waiting for output…".into()],
        Status::Finished => {
            vec!["No result: the code returned nothing and printed nothing.".into()]
        }
        Status::Idle => {
            let mut lines = vec![format!(
                "Press Run ({}) to execute the code.",
                shortcut("run", cx)
            )];
            if tab.spec.project.is_none() && tab.spec.connection.is_local() {
                lines.push(format!(
                    "Sandbox: plain PHP with no project. Open a project ({}) to use its classes.",
                    shortcut("open_project", cx)
                ));
            }
            lines.push(format!(
                "{} opens the command palette.",
                shortcut("command_palette", cx)
            ));
            lines
        }
    };
    div()
        .id(EMPTY_ID)
        .test_support()
        .aria_label(lines[0].clone())
        .v_flex()
        .gap_1()
        .p_2()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .children(lines.into_iter().map(|line| div().child(line)))
        .into_any_element()
}

fn code_size(cx: &App) -> Pixels {
    cx.theme().mono_font_size
}

fn mono(cx: &App) -> SharedString {
    cx.theme().mono_font_family.clone()
}

/// How many scroll children come before the first value card.
pub fn leading_children(tab: &Tab) -> usize {
    let run = &tab.run;
    let problem = run.error.is_some()
        || matches!(
            run.outcome(),
            Some(Outcome::Failed(_) | Outcome::Exited | Outcome::TimedOut)
        );
    usize::from(problem) + usize::from(!run.warnings.is_empty())
}

fn result_section(tab: &Tab, cx: &mut Context<Tab>) -> Vec<AnyElement> {
    let run = &tab.run;
    let mut list = Vec::new();
    if let Some(error) = &run.error {
        list.push(error_card(tab, error.phase, &error.exception, cx));
    } else if let Some(outcome) = run.outcome() {
        let reason = match outcome {
            Outcome::Failed(reason) => Some(("Could not run PHP", reason.clone())),
            Outcome::Exited => Some(("PHP stopped unexpectedly", run.stderr().to_owned())),
            Outcome::TimedOut => Some((
                "Timed out",
                "The code ran longer than the run timeout and was stopped.".to_owned(),
            )),
            _ => None,
        };
        if let Some((title, message)) = reason {
            list.push(problem_card(title, &message, cx).into_any_element());
        }
    }
    let tokens = theme::tokens(cx);
    list.extend(warnings_strip(tab, &tokens, cx));
    for (index, card) in run.cards.iter().enumerate() {
        list.push(value_card(tab, index, card, cx));
    }
    if run.is_empty() {
        list.push(empty_state(tab, cx));
    }
    list
}

fn problem_card(title: &str, message: &str, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .v_flex()
        .gap_1()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(theme.danger)
        .child(
            div()
                .font_semibold()
                .text_color(theme.danger)
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_sm()
                .font_family(mono(cx))
                .child(message.to_owned()),
        )
}

fn error_card(tab: &Tab, phase: Phase, exception: &Exception, cx: &mut Context<Tab>) -> AnyElement {
    let theme = cx.theme();
    let (danger, muted, border, link) = (
        theme.danger,
        theme.muted_foreground,
        theme.border,
        theme.link,
    );
    let font = mono(cx);
    let title = match phase {
        Phase::Boot => format!("Project failed to boot · {}", exception.class),
        Phase::Run => exception.class.clone(),
    };
    let file = exception.file.as_deref().filter(|f| !is_runner_file(f));
    let location = match (exception.editor_line, file, exception.line) {
        (Some(line), _, _) => Some(format!("line {line}")),
        (None, Some(file), Some(line)) => {
            Some(format!("{}:{line}", short_path(file, tab.spec_project())))
        }
        _ => None,
    };
    let label = match &location {
        Some(location) => format!("{title}: {} ({location})", exception.message),
        None => format!("{title}: {}", exception.message),
    };

    let mut card = div()
        .id(ERROR_ID)
        .test_support()
        .aria_label(label)
        .v_flex()
        .gap_1()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(danger)
        .child(
            div()
                .h_flex()
                .gap_2()
                .child(div().font_semibold().text_color(danger).child(title))
                .children(location.map(|l| {
                    div()
                        .px_1()
                        .rounded_sm()
                        .bg(danger.opacity(0.15))
                        .text_sm()
                        .child(l)
                })),
        )
        .child(
            div()
                .font_family(font.clone())
                .child(exception.message.clone()),
        );
    if let Some(line) = exception.editor_line
        && let Some(text) = tab.editor_line(line)
    {
        card = card.child(
            div()
                .font_family(font.clone())
                .text_sm()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(danger.opacity(0.1))
                .child(format!("{line} │ {text}")),
        );
    }

    let frames = &exception.frames;
    if !frames.is_empty() {
        let mut list = div()
            .v_flex()
            .mt_1()
            .pt_1()
            .border_t_1()
            .border_color(border)
            .text_sm()
            .font_family(font.clone());
        for (group_index, group) in group_frames(frames).into_iter().enumerate() {
            match group {
                FrameGroup::Frame(i) => {
                    list = list.child(frame_row(tab, i, false, link, muted, cx))
                }
                FrameGroup::Vendor(range) => {
                    let open = tab.view.open_vendor_groups.contains(&group_index);
                    let count = range.len();
                    list = list.child(
                        div()
                            .id(ElementId::Name(format!("vendor-{group_index}").into()))
                            .text_color(muted)
                            .cursor_pointer()
                            .child(format!(
                                "{} {count} vendor frame{}",
                                if open { "▾" } else { "▸" },
                                if count == 1 { "" } else { "s" }
                            ))
                            .on_click(cx.listener(move |tab, _, _, cx| {
                                if !tab.view.open_vendor_groups.remove(&group_index) {
                                    tab.view.open_vendor_groups.insert(group_index);
                                }
                                cx.notify();
                            })),
                    );
                    if open {
                        for i in range {
                            list = list.child(frame_row(tab, i, true, link, muted, cx));
                        }
                    }
                }
            }
        }
        card = card.child(list);
    }
    if let Some(previous) = &exception.previous {
        card = card.child(div().text_sm().text_color(muted).child(format!(
            "Caused by {}: {}",
            previous.class, previous.message
        )));
    }
    card.into_any_element()
}

/// PHP's pseudo file name for eval'd code (the runner itself).
fn is_runner_file(file: &str) -> bool {
    file.contains("eval()'d code")
}

fn frame_row(
    tab: &Tab,
    index: usize,
    vendor: bool,
    link: Hsla,
    muted: Hsla,
    cx: &mut Context<Tab>,
) -> Stateful<Div> {
    let frame = &tab.run.error.as_ref().expect("error card").exception.frames[index];
    let location = match (frame.editor_line, &frame.file, frame.line) {
        (Some(line), _, _) => format!("line {line}"),
        (None, Some(file), Some(line)) => {
            format!("{}:{line}", short_path(file, tab.spec_project()))
        }
        _ => String::new(),
    };
    let mut row = div()
        .id(ElementId::Name(format!("frame-{index}").into()))
        .h_flex()
        .gap_2()
        .pl(px(if vendor { 12. } else { 0. }))
        .child(div().child(frame.call.clone()))
        .child(div().text_color(muted).child(location));
    if vendor {
        row = row.opacity(0.6);
    }
    if frame.editor_line.is_none()
        && let (Some(file), Some(line)) = (frame.file.clone(), frame.line)
    {
        row = row
            .cursor_pointer()
            .hover(move |style| style.text_color(link))
            .on_click(cx.listener(move |tab, _, _, _| tab.open_in_editor(&file, line)));
    }
    row
}

fn value_card(tab: &Tab, index: usize, card: &Card, cx: &mut Context<Tab>) -> AnyElement {
    let theme = cx.theme();
    let (border, muted) = (theme.border, theme.muted_foreground);
    let text = plain::value(&card.value);
    let mut label = format!("{}: {}", card.title(), text);
    label.truncate(label.floor_char_boundary(300));

    let mut head = div()
        .h_flex()
        .gap_2()
        .text_sm()
        .text_color(muted)
        .child(card.title());
    if let Some((file, line)) = &card.file {
        let (file, line) = (file.clone(), *line);
        head = head.child(
            div()
                .id(ElementId::Name(format!("card-file-{index}").into()))
                .cursor_pointer()
                .hover(|style| style.underline())
                .child(format!("{}:{line}", short_path(&file, tab.spec_project())))
                .on_click(cx.listener(move |tab, _, _, _| tab.open_in_editor(&file, line))),
        );
    }

    let table = tab.view.tables.get(&index);
    let mut controls = None;
    let body = if tab.view.plain {
        div()
            .font_family(mono(cx))
            .text_size(code_size(cx))
            .whitespace_normal()
            .children(
                text.lines()
                    .map(|line| div().min_h(px(16.)).child(line.replace(' ', "\u{a0}"))),
            )
            .into_any_element()
    } else if let Some(table) = table {
        controls = Some(table_controls(index, table, cx));
        if table.tree {
            tree_body(tab, index, card, cx)
        } else {
            table_body(index, table, cx)
        }
    } else {
        tree_body(tab, index, card, cx)
    };

    div()
        .id(card_id(index))
        .test_support()
        .aria_label(label)
        .v_flex()
        .gap_1()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(border)
        .child(head)
        .children(controls)
        .child(body)
        .into_any_element()
}

/// Height of one tree or table row; fixed so long lists can be virtualised.
pub fn row_height(cx: &App) -> Pixels {
    px((code_size(cx).as_f32() * 1.6).round())
}

/// Trees with more rows than this scroll inside their card, rendering only what is visible.
pub const TREE_VIRTUAL_ROWS: usize = 40;
const TREE_VISIBLE_ROWS: usize = 24;
const TABLE_VISIBLE_ROWS: usize = 16;

pub fn tree_row_id(card: usize, path: &str) -> ElementId {
    ElementId::Name(format!("row-{card}-{path}").into())
}

pub fn table_id(card: usize) -> ElementId {
    ElementId::Name(format!("table-{card}").into())
}

pub fn table_row_id(card: usize, row: usize) -> ElementId {
    ElementId::Name(format!("table-row-{card}-{row}").into())
}

pub fn table_column_id(card: usize, column: usize) -> ElementId {
    ElementId::Name(format!("table-col-{card}-{column}").into())
}

pub fn table_button_id(card: usize, name: &str) -> ElementId {
    ElementId::Name(format!("table-{name}-{card}").into())
}

fn tree_body(tab: &Tab, index: usize, card: &Card, cx: &mut Context<Tab>) -> AnyElement {
    let expansion = tab.view.expansions.get(&index).cloned().unwrap_or_default();
    let rows = value_tree::rows(&card.value, &expansion);
    let base = div()
        .v_flex()
        .font_family(mono(cx))
        .text_size(code_size(cx));
    if rows.len() <= TREE_VIRTUAL_ROWS {
        return base
            .children(rows.into_iter().map(|row| tree_row(tab, index, row, cx)))
            .into_any_element();
    }
    let height = row_height(cx) * TREE_VISIBLE_ROWS as f32;
    let scroll = tab
        .view
        .tree_scrolls
        .get(&index)
        .cloned()
        .unwrap_or_default();
    let rows = Rc::new(rows);
    let count = rows.len();
    base.child(
        uniform_list(
            ElementId::Name(format!("tree-{index}").into()),
            count,
            cx.processor(move |tab, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| tree_row(tab, index, rows[i].clone(), cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .h(height),
    )
    .into_any_element()
}

fn table_controls(index: usize, table: &TableUi, cx: &mut Context<Tab>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let count = table.data.count_label(table.view.len());
    let mode = |name: &str, label: &'static str, tree: bool, cx: &mut Context<Tab>| {
        Button::new(table_button_id(index, name))
            .ghost()
            .xsmall()
            .label(label)
            .selected(table.tree == tree)
            .on_click(cx.listener(move |tab, _, _, cx| {
                if let Some(table) = tab.view.tables.get_mut(&index) {
                    table.tree = tree;
                }
                cx.notify();
            }))
    };
    let mut bar = div()
        .h_flex()
        .gap_1()
        .items_center()
        .child(mode("mode-table", "Table", false, cx))
        .child(mode("mode-tree", "Tree", true, cx));
    if !table.tree {
        bar = bar
            .child(
                div()
                    .w(px(200.))
                    .child(Input::new(&table.filter).xsmall().cleanable(true)),
            )
            .child(
                div()
                    .id(table_id(index))
                    .test_support()
                    .aria_label(count.clone())
                    .text_xs()
                    .text_color(muted)
                    .child(count)
                    .into_any_element(),
            )
            .child(div().flex_1())
            .child(
                Button::new(table_button_id(index, "copy-row"))
                    .ghost()
                    .xsmall()
                    .label("Copy row as JSON")
                    .disabled(table.selected.is_none())
                    .on_click(cx.listener(move |tab, _, _, cx| tab.copy_table_row(index, cx))),
            )
            .child(
                Button::new(table_button_id(index, "copy-csv"))
                    .ghost()
                    .xsmall()
                    .label("Copy CSV")
                    .on_click(cx.listener(move |tab, _, _, cx| tab.copy_table_csv(index, cx))),
            );
    }
    bar.into_any_element()
}

fn table_body(index: usize, table: &TableUi, cx: &mut Context<Tab>) -> AnyElement {
    let theme = cx.theme();
    let (border, muted) = (theme.border, theme.muted_foreground);
    let row_h = row_height(cx);
    let char_w = code_size(cx).as_f32() * 0.62;
    let widths: Rc<Vec<Pixels>> = Rc::new(
        table
            .widths
            .iter()
            .map(|&chars| px((chars as f32 * char_w + 16.).round()))
            .collect(),
    );
    let total: Pixels = widths.iter().fold(px(0.), |sum, w| sum + *w);

    let mut header = div()
        .h_flex()
        .h(row_h)
        .border_b_1()
        .border_color(border)
        .text_color(muted);
    for (column, name) in table.data.columns.iter().enumerate() {
        let arrow = match table.sort {
            Some(sort) if sort.column == column && sort.ascending => " ▲",
            Some(sort) if sort.column == column => " ▼",
            _ => "",
        };
        header = header.child(
            div()
                .id(table_column_id(index, column))
                .w(widths[column])
                .flex_none()
                .px_2()
                .truncate()
                .font_semibold()
                .cursor_pointer()
                .when(table.column == Some(column), |s| {
                    s.bg(theme.accent).text_color(theme.foreground)
                })
                .hover(|s| s.text_color(theme.foreground))
                .child(format!("{name}{arrow}"))
                .on_click(cx.listener(move |tab, _, _, cx| tab.sort_table(index, column, cx)))
                .test_support()
                .aria_label(name.clone()),
        );
    }

    let rows = table.view.clone();
    let count = rows.len();
    let height = row_h * count.clamp(1, TABLE_VISIBLE_ROWS) as f32;
    let list = uniform_list(
        ElementId::Name(format!("table-rows-{index}").into()),
        count,
        cx.processor(move |tab, range: std::ops::Range<usize>, window, cx| {
            let Some(table) = tab.view.tables.get(&index) else {
                return Vec::new();
            };
            let theme = cx.theme();
            let hover = theme.secondary_hover;
            let accent = if tab.results_focus.contains_focused(window, cx) {
                theme::tokens(cx).sel
            } else {
                theme.accent
            };
            range
                .map(|position| {
                    let row = rows[position];
                    let texts = table.data.row_texts(row);
                    div()
                        .id(table_row_id(index, position))
                        .h_flex()
                        .h(row_h)
                        .cursor_pointer()
                        .when(table.selected == Some(row), |s| s.bg(accent))
                        .hover(move |s| s.bg(hover))
                        .children(texts.iter().zip(widths.iter()).map(|(text, width)| {
                            div()
                                .w(*width)
                                .flex_none()
                                .px_2()
                                .truncate()
                                .child(text.clone())
                        }))
                        .on_click(cx.listener(move |tab, _, _, cx| {
                            if let Some(table) = tab.view.tables.get_mut(&index) {
                                table.selected = Some(row);
                            }
                            cx.notify();
                        }))
                        .test_support()
                        .aria_label(texts.join(" | "))
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        }),
    )
    .track_scroll(&table.scroll)
    .h(height);

    let content = div()
        .v_flex()
        .w(total)
        .flex_none()
        .font_family(mono(cx))
        .text_size(code_size(cx))
        .child(header)
        .child(list);
    let content = if count == 0 {
        content.child(
            div()
                .p_2()
                .text_sm()
                .text_color(muted)
                .child("No rows match the filter."),
        )
    } else {
        content
    };
    div()
        .id(ElementId::Name(format!("table-scroll-{index}").into()))
        .w_full()
        .overflow_x_scroll()
        .child(content)
        .into_any_element()
}

fn tree_row(tab: &Tab, card: usize, row: Row, cx: &mut Context<Tab>) -> AnyElement {
    let theme = cx.theme();
    let (muted, accent, link, warning) = (
        theme.muted_foreground,
        theme.accent,
        theme.link,
        theme.warning,
    );
    let row_h = row_height(cx);
    if row.more.is_some() {
        let parent = row.path.trim_end_matches("/more").to_owned();
        return div()
            .id(tree_row_id(card, &row.path))
            .h_flex()
            .h(row_h)
            .pl(px(row.depth as f32 * 14. + 10.))
            .text_color(link)
            .cursor_pointer()
            .hover(|s| s.underline())
            .child(row.text.clone())
            .on_click(cx.listener(move |tab, _, _, cx| tab.show_more(card, &parent, cx)))
            .test_support()
            .aria_label(row.text)
            .into_any_element();
    }
    let highlighted = row.object_id.is_some() && row.object_id == tab.view.highlighted;
    let disclosure = match (row.expandable, row.expanded) {
        (false, _) => " ",
        (true, true) => "▾",
        (true, false) => "▸",
    };
    let mut line = div()
        .id(tree_row_id(card, &row.path))
        .h_flex()
        .h(row_h)
        .flex_none()
        .whitespace_nowrap()
        .overflow_hidden()
        .gap_1()
        .pl(px(row.depth as f32 * 14.))
        .rounded_sm()
        .child(div().w(px(10.)).text_color(muted).child(disclosure));
    if highlighted {
        line = line.bg(accent);
    }
    if let Some(key) = &row.key {
        line = line.child(div().text_color(muted).child(format!("{key}:")));
    }
    if let Some(visibility) = row.visibility {
        line = line.child(div().text_xs().text_color(muted).child(visibility));
    }
    line = line.child(
        div()
            .px_1()
            .rounded_sm()
            .text_xs()
            .bg(theme.secondary)
            .text_color(theme.secondary_foreground)
            .child(row.badge),
    );
    if let Some(class) = &row.class {
        line = line.child(div().font_semibold().child(class.clone()));
    }
    let text = div().child(row.text.clone());
    line = match row.ref_id {
        Some(id) => line.child(
            text.id(ElementId::Name(format!("ref-{card}-{}", row.path).into()))
                .text_color(link)
                .cursor_pointer()
                .on_click(cx.listener(move |tab, _, _, cx| {
                    cx.stop_propagation();
                    tab.follow_ref(id, cx);
                }))
                .test_support()
                .aria_label(row.text.clone()),
        ),
        None => line.child(text),
    };
    if let Some(note) = &row.truncated {
        line = line.child(div().text_xs().text_color(warning).child(note.clone()));
    }
    if row.expandable {
        let (path, expanded) = (row.path.clone(), row.expanded);
        line = line
            .cursor_pointer()
            .on_click(cx.listener(move |tab, _, _, cx| tab.toggle_row(card, &path, expanded, cx)));
    }
    line.into_any_element()
}

fn queries_section(tab: &Tab, cx: &App) -> Div {
    let run = &tab.run;
    if run.queries.is_empty() {
        return empty("No queries.", cx);
    }
    let mut list = div().v_flex().gap_1();
    for (index, query) in run.queries.iter().enumerate() {
        list = list.child(query_row(index, query, cx));
    }
    list
}

fn query_row(index: usize, query: &Query, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let sql = query.raw_sql.clone().unwrap_or_else(|| query.sql.clone());
    let bindings = if query.raw_sql.is_none() && !query.bindings.is_empty() {
        Some(
            query
                .bindings
                .iter()
                .map(plain::value)
                .collect::<Vec<_>>()
                .join(", "),
        )
    } else {
        None
    };
    let meta = [
        Some(format_ms(query.time_ms)),
        query.line.map(|l| format!("line {l}")),
        query.connection.clone(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    div()
        .id(query_id(index))
        .test_support()
        .aria_label(sql.clone())
        .v_flex()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .font_family(mono(cx))
                .text_size(code_size(cx))
                .child(sql),
        )
        .children(bindings.map(|b| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("bindings: {b}"))
        }))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(meta),
        )
        .into_any_element()
}

pub const OUTPUT_FIND_ID: &str = "output-find";
pub const WARNINGS_STRIP_ID: &str = "warnings-strip";
pub const WARNINGS_LINK_ID: &str = "warnings-view";

pub fn warning_group_id(index: usize) -> ElementId {
    ElementId::Name(format!("warning-group-{index}").into())
}

pub fn stream_line_id(index: usize) -> ElementId {
    ElementId::Name(format!("stream-{index}").into())
}

fn level_name(level: &str) -> String {
    let mut chars = level.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn group_label(group: &WarningGroup) -> String {
    let mut label = format!(
        "{}: {}",
        level_name(&group.warning.level),
        group.warning.message
    );
    if group.count > 1 {
        label.push_str(&format!(" raised {} times", group.count));
    }
    label
}

/// Where a warning happened, and what clicking that does.
fn warning_place(tab: &Tab, warning: &Warning) -> Option<(String, Place)> {
    match (&warning.file, warning.line, warning.editor_line) {
        (Some(file), Some(line), _) if !is_runner_file(file) => Some((
            format!("{}:{line}", short_path(file, tab.spec_project())),
            Place::File(file.clone(), line),
        )),
        (_, _, Some(line)) => Some((format!("editor line {line}"), Place::Editor(line))),
        _ => None,
    }
}

#[derive(Clone)]
enum Place {
    File(String, u32),
    Editor(u32),
}

fn go_to(tab: &mut Tab, place: &Place, window: &mut Window, cx: &mut Context<Tab>) {
    match place {
        Place::File(file, line) => tab.open_in_editor(file, *line),
        Place::Editor(line) => tab.go_to_line(*line, window, cx),
    }
}

fn place_link(
    id: ElementId,
    text: String,
    place: Place,
    tokens: &Palette,
    cx: &mut Context<Tab>,
) -> AnyElement {
    div()
        .id(id)
        .flex_none()
        .text_color(tokens.muted)
        .underline()
        .cursor_pointer()
        .hover(|s| s.text_color(tokens.fg))
        .child(text.clone())
        .on_click(cx.listener(move |tab, _, window, cx| {
            cx.stop_propagation();
            go_to(tab, &place, window, cx);
        }))
        .test_support()
        .aria_label(text)
        .into_any_element()
}

/// The amber strip at the top of Result: "2 warnings  first message  View in Output".
fn warnings_strip(tab: &Tab, tokens: &Palette, cx: &mut Context<Tab>) -> Option<AnyElement> {
    let groups = tab.run.warning_groups();
    let first = groups.first()?;
    let count = match groups.len() {
        1 => "1 warning".to_owned(),
        n => format!("{n} warnings"),
    };
    let mut message = first.warning.message.clone();
    if let Some((place, _)) = warning_place(tab, &first.warning) {
        message.push_str(&format!(" in {place}"));
    }
    Some(
        div()
            .id(WARNINGS_STRIP_ID)
            .test_support()
            .aria_label(format!("{count} {message}"))
            .h_flex()
            .flex_none()
            .gap_2()
            .h(theme::PANE_HEADER)
            .px_3()
            .rounded(theme::RADIUS)
            .bg(tokens.warn_bg)
            .text_size(theme::META_TEXT)
            .child(
                div()
                    .text_color(tokens.warn)
                    .child(theme::icon(IconName::TriangleAlert, theme::ICON)),
            )
            .child(div().flex_none().font_semibold().child(count))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(mono(cx))
                    .text_color(tokens.muted)
                    .child(message),
            )
            .child(
                div()
                    .id(WARNINGS_LINK_ID)
                    .flex_none()
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .child("View in Output")
                    .on_click(cx.listener(|tab, _, _, cx| {
                        tab.view.section = Section::Output;
                        cx.notify();
                    }))
                    .test_support(),
            )
            .into_any_element(),
    )
}

fn heading(text: String, tokens: &Palette) -> Div {
    div()
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .child(text)
}

fn output_section(tab: &Tab, cx: &mut Context<Tab>) -> Div {
    let run = &tab.run;
    let groups = run.warning_groups();
    if run.stream.is_empty() && groups.is_empty() && run.invalid.is_empty() {
        return empty("No output.", cx);
    }
    let tokens = theme::tokens(cx);
    let find = tab.output_find.read(cx).value().trim().to_lowercase();
    let matches = |text: &str| find.is_empty() || text.to_lowercase().contains(&find);
    let mut section = div().v_flex().gap_2();

    let shown: Vec<(usize, &WarningGroup)> = groups
        .iter()
        .enumerate()
        .filter(|(_, g)| matches(&group_label(g)))
        .collect();
    if !shown.is_empty() {
        let mut list = div()
            .v_flex()
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(tokens.border);
        for (position, (index, group)) in shown.into_iter().enumerate() {
            let place = warning_place(tab, &group.warning);
            let text = format!(
                "{}: {}",
                level_name(&group.warning.level),
                group.warning.message
            );
            list = list.child(
                div()
                    .id(warning_group_id(index))
                    .test_support()
                    .aria_label(group_label(group))
                    .h_flex()
                    .items_start()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .when(position > 0, |s| s.border_t_1().border_color(tokens.border))
                    .child(
                        div()
                            .pt(px(2.))
                            .text_color(tokens.warn)
                            .child(theme::icon(IconName::TriangleAlert, theme::ICON)),
                    )
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .min_w_0()
                            .font_family(mono(cx))
                            .text_size(code_size(cx))
                            .child(text)
                            .when(group.count > 1, |s| {
                                s.child(
                                    div()
                                        .text_color(tokens.muted)
                                        .child(format!("raised {} times", group.count)),
                                )
                            }),
                    )
                    .children(place.map(|(text, place)| {
                        div().text_size(theme::META_TEXT).child(place_link(
                            ElementId::Name(format!("warning-place-{index}").into()),
                            text,
                            place,
                            &tokens,
                            cx,
                        ))
                    }))
                    .into_any_element(),
            );
        }
        section = section
            .child(heading(format!("Warnings ({})", groups.len()), &tokens))
            .child(list);
    }

    let lines: Vec<(usize, &StreamLine)> = run
        .stream
        .iter()
        .enumerate()
        .filter(|(_, line)| matches(&line.label()))
        .collect();
    if !lines.is_empty() || !run.invalid.is_empty() {
        let label = lines
            .iter()
            .map(|(_, line)| line.label())
            .collect::<Vec<_>>()
            .join("\n");
        let mut stream = div()
            .id(OUTPUT_ID)
            .test_support()
            .aria_label(label)
            .v_flex()
            .px_3()
            .py_2()
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(tokens.border)
            .font_family(mono(cx))
            .text_size(code_size(cx));
        for (index, line) in lines {
            let (prefix, color) = match &line.kind {
                StreamKind::Echo => (None, tokens.fg),
                StreamKind::Log(level) => (Some(format!("[{level}]")), tokens.fg),
                StreamKind::Stderr => (Some("stderr:".to_owned()), tokens.danger),
            };
            stream = stream.child(
                div()
                    .id(stream_line_id(index))
                    .test_support()
                    .aria_label(line.label())
                    .h_flex()
                    .items_start()
                    .gap_3()
                    .min_h(px(20.))
                    .child(
                        div()
                            .flex_none()
                            .text_color(tokens.subtle)
                            .child(format_stamp(line.at)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(color)
                            .whitespace_normal()
                            .children(prefix.map(|p| {
                                let muted = matches!(line.kind, StreamKind::Log(_));
                                div()
                                    .flex_none()
                                    .when(muted, |s| s.text_color(tokens.muted))
                                    .child(p)
                            }))
                            .child(line.text.replace(' ', "\u{a0}"))
                            .h_flex()
                            .gap_2()
                            .items_start(),
                    )
                    .into_any_element(),
            );
        }
        for line in &run.invalid {
            stream = stream.child(
                div()
                    .text_color(tokens.warn)
                    .child(format!("unreadable runner line: {line}")),
            );
        }
        section = section
            .child(heading("Stream".into(), &tokens))
            .child(stream);
    }
    section
}
