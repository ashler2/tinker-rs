use crate::plain;
use crate::run_state::{Card, FrameGroup, Status, format_ms, group_frames, short_path};
use crate::value_tree::{self, Row};
use crate::views::tab::{Section, Tab, TableUi};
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

pub fn result_panel(tab: &Tab, cx: &mut Context<Tab>) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (border, muted) = (theme.border, theme.muted_foreground);
    let run = &tab.run;
    let status = run.status_text();

    let queries_label = if run.queries.is_empty() {
        "Queries".to_owned()
    } else {
        format!(
            "Queries {} · {}",
            run.queries.len(),
            format_ms(run.query_time_ms())
        )
    };
    let section_button = |section: Section, label: String, cx: &mut Context<Tab>| {
        Button::new(section_id(section))
            .ghost()
            .small()
            .label(label)
            .selected(tab.view.section == section)
            .on_click(cx.listener(move |tab, _, _, cx| {
                tab.view.section = section;
                cx.notify();
            }))
    };
    let mut header = div()
        .h_flex()
        .gap_1()
        .px_2()
        .py_1()
        .border_b_1()
        .border_color(border)
        .child(section_button(Section::Result, "Result".into(), cx))
        .child(section_button(Section::Queries, queries_label, cx))
        .child(section_button(Section::Output, "Output".into(), cx))
        .child(div().flex_1());
    if tab.view.section == Section::Result {
        header = header.child(
            Button::new(PLAIN_ID)
                .ghost()
                .small()
                .label("Plain text")
                .selected(tab.view.plain)
                .on_click(cx.listener(|tab, _, _, cx| {
                    tab.view.plain = !tab.view.plain;
                    cx.notify();
                })),
        );
    }
    header = header.child(
        div()
            .id(STATUS_ID)
            .test_support()
            .aria_label(status.clone())
            .text_sm()
            .text_color(muted)
            .child(status),
    );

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
        .border_1()
        .rounded_md()
        .border_color(border)
        .child(header)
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
    usize::from(problem) + run.warnings.len()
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
    for warning in &run.warnings {
        list.push(warning_card(tab, warning, cx).into_any_element());
    }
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

fn warning_card(tab: &Tab, warning: &Warning, cx: &App) -> Div {
    let theme = cx.theme();
    let location = match (warning.editor_line, &warning.file, warning.line) {
        (Some(line), _, _) => format!(" · line {line}"),
        (None, Some(file), Some(line)) => {
            format!(" · {}:{line}", short_path(file, tab.spec_project()))
        }
        _ => String::new(),
    };
    div()
        .h_flex()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(theme.warning.opacity(0.12))
        .text_sm()
        .child(
            div()
                .text_color(theme.warning)
                .child(format!("{}{location}", warning.level)),
        )
        .child(div().child(warning.message.clone()))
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
    let total = table.data.rows.len();
    let shown = table.view.len();
    let count = if shown == total {
        format!("{total} row{}", if total == 1 { "" } else { "s" })
    } else {
        format!("{shown} of {total} rows")
    };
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
        cx.processor(move |tab, range: std::ops::Range<usize>, _, cx| {
            let Some(table) = tab.view.tables.get(&index) else {
                return Vec::new();
            };
            let theme = cx.theme();
            let (accent, hover) = (theme.accent, theme.secondary_hover);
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
    if row.truncated {
        line = line.child(div().text_xs().text_color(warning).child("truncated"));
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

fn output_section(tab: &Tab, cx: &App) -> Div {
    let run = &tab.run;
    let stderr = run.stderr();
    if run.output.is_empty() && stderr.is_empty() && run.invalid.is_empty() {
        return empty("No output.", cx);
    }
    let theme = cx.theme();
    let lines = |text: &str| {
        text.lines()
            .map(|line| div().min_h(px(16.)).child(line.replace(' ', "\u{a0}")))
            .collect::<Vec<_>>()
    };
    let mut section = div()
        .v_flex()
        .gap_2()
        .font_family(mono(cx))
        .text_size(code_size(cx));
    if !run.output.is_empty() {
        section = section.child(
            div()
                .id(OUTPUT_ID)
                .test_support()
                .aria_label(run.output.clone())
                .v_flex()
                .children(lines(&run.output)),
        );
    }
    if !stderr.is_empty() {
        section = section.child(
            div()
                .v_flex()
                .p_2()
                .rounded_md()
                .bg(theme.muted)
                .text_color(theme.muted_foreground)
                .child(div().text_xs().child("stderr"))
                .children(lines(stderr)),
        );
    }
    for line in &run.invalid {
        section = section.child(
            div()
                .text_color(theme.warning)
                .child(format!("unreadable runner line: {line}")),
        );
    }
    section
}
