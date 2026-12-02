use crate::plain;
use crate::run_state::{Card, FrameGroup, Status, format_ms, group_frames, short_path};
use crate::value_tree::{self, Row};
use crate::views::tab::{Section, Tab};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, StyledExt};
use gpui_kit::*;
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
        Section::Result => result_section(tab, cx).into_any_element(),
        Section::Queries => queries_section(tab, cx).into_any_element(),
        Section::Output => output_section(tab, cx).into_any_element(),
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
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_2()
                .child(body),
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

fn code_size(cx: &App) -> Pixels {
    cx.theme().mono_font_size
}

fn mono(cx: &App) -> SharedString {
    cx.theme().mono_font_family.clone()
}

fn result_section(tab: &Tab, cx: &mut Context<Tab>) -> Div {
    let run = &tab.run;
    let mut list = div().v_flex().gap_2();
    if let Some(error) = &run.error {
        list = list.child(error_card(tab, error.phase, &error.exception, cx));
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
            list = list.child(problem_card(title, &message, cx));
        }
    }
    for warning in &run.warnings {
        list = list.child(warning_card(tab, warning, cx));
    }
    for (index, card) in run.cards.iter().enumerate() {
        list = list.child(value_card(tab, index, card, cx));
    }
    if run.is_empty() {
        let text = match run.status {
            Status::Running => "Waiting for output…",
            Status::Finished => "No result.",
            Status::Idle => "Press Run to execute the code.",
        };
        list = list.child(empty(text, cx));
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

    let body = if tab.view.plain {
        div()
            .font_family(mono(cx))
            .text_size(code_size(cx))
            .whitespace_normal()
            .children(
                text.lines()
                    .map(|line| div().min_h(px(16.)).child(line.replace(' ', "\u{a0}"))),
            )
    } else {
        let expansion = tab.view.expansions.get(&index).cloned().unwrap_or_default();
        let rows = value_tree::rows(&card.value, &expansion);
        let mut body = div()
            .v_flex()
            .font_family(mono(cx))
            .text_size(code_size(cx));
        for row in rows {
            body = body.child(tree_row(tab, index, row, cx));
        }
        body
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
        .child(body)
        .into_any_element()
}

fn tree_row(tab: &Tab, card: usize, row: Row, cx: &mut Context<Tab>) -> Stateful<Div> {
    let theme = cx.theme();
    let (muted, accent, link, warning) = (
        theme.muted_foreground,
        theme.accent,
        theme.link,
        theme.warning,
    );
    let highlighted = row.object_id.is_some() && row.object_id == tab.view.highlighted;
    let disclosure = match (row.expandable, row.expanded) {
        (false, _) => " ",
        (true, true) => "▾",
        (true, false) => "▸",
    };
    let mut line = div()
        .id(ElementId::Name(format!("row-{card}-{}", row.path).into()))
        .h_flex()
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
                    tab.view.highlighted = Some(id);
                    cx.notify();
                })),
        ),
        None => line.child(text),
    };
    if row.truncated {
        line = line.child(div().text_xs().text_color(warning).child("truncated"));
    }
    if row.expandable {
        let path = row.path.clone();
        line = line
            .cursor_pointer()
            .on_click(cx.listener(move |tab, _, _, cx| tab.toggle_row(card, &path, cx)));
    }
    line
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
