use crate::plain;
use crate::run_state::{
    Card, CardKind, FrameGroup, RunState, Status, StreamKind, StreamLine, WarningGroup,
    format_stamp, group_frames, result_line, short_path,
};
use crate::theme::{self, Palette};
use crate::value_tree::{self, Row, Tone};
use crate::views::tab::{CardMode, Section, Tab, TableUi};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::rc::Rc;
use tinker_core::protocol::{Exception, Node, Phase, Warning};
use tinker_core::runtime::Outcome;

pub const RESULT_ID: &str = "result";
pub const STATUS_ID: &str = "run-status";
pub const ERROR_ID: &str = "error-card";
pub const OUTPUT_ID: &str = "output";

pub fn card_id(index: usize) -> ElementId {
    ElementId::Name(format!("card-{index}").into())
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
    let queries_badge = crate::views::queries::badge(tab, tokens, cx);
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
        .children(crate::views::queries::badge_marker(tab, cx))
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

/// A key hint in the results key strip; lower `rank` stays longer as the strip narrows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyHint {
    pub key: String,
    pub what: &'static str,
    pub rank: u8,
}

pub fn key_hint_id(what: &str) -> ElementId {
    ElementId::Name(format!("key-hint-{what}").into())
}

/// The keys that do something for what the results show: table keys only on a table card.
pub fn key_hints(tab: &Tab, cx: &App) -> Vec<KeyHint> {
    let hint = |key: &str, what, rank| KeyHint {
        key: key.to_owned(),
        what,
        rank,
    };
    let copy = if cfg!(target_os = "macos") {
        "⌘C"
    } else {
        "Ctrl+C"
    };
    let mut hints = Vec::new();
    let cards = if tab.view.section == Section::Result {
        tab.run.cards.len()
    } else {
        0
    };
    let table = tab
        .key_card()
        .filter(|&card| cards > 0 && tab.card_mode(card) == CardMode::Table);
    if table.is_some() {
        hints.push(hint("↑↓", "rows", 1));
        hints.push(hint("←→", "columns", 5));
        hints.push(hint(copy, "copy row", 4));
    }
    if cards > 1 && tab.view.expanded.is_none() {
        hints.push(hint("[ ]", "cards", 2));
    }
    if table.is_some() {
        hints.push(hint("/", "filter", 3));
    }
    if cards > 0 && tab.view.expanded.is_some() {
        hints.push(hint("esc", "back", 2));
    } else if table.is_some() {
        hints.push(hint("esc", "clear", 6));
    }
    let editor = crate::app::shortcut("focus_results", cx);
    if !editor.is_empty() {
        hints.push(hint(&editor, "editor", 0));
    }
    hints
}

const KEY_STRIP_PADDING: Pixels = px(24.);
const KEY_HINT_GAP: Pixels = px(16.);

/// Drops the highest-ranked hints until the rest fit in `width`.
pub fn fit_hints(
    mut hints: Vec<KeyHint>,
    width: Pixels,
    hint_width: impl Fn(&KeyHint) -> Pixels,
) -> Vec<KeyHint> {
    let total = |hints: &[KeyHint]| {
        hints
            .iter()
            .fold(KEY_STRIP_PADDING - KEY_HINT_GAP, |sum, h| {
                sum + hint_width(h) + KEY_HINT_GAP
            })
    };
    while hints.len() > 1 && total(&hints) > width {
        let worst = hints
            .iter()
            .enumerate()
            .max_by_key(|(i, h)| (h.rank, *i))
            .map(|(i, _)| i)
            .unwrap_or_default();
        hints.remove(worst);
    }
    hints
}

fn key_strip(tab: &Tab, tokens: &Palette, cx: &App) -> AnyElement {
    let hint_width = |hint: &KeyHint| {
        text_width(&hint.key, px(11.), FontWeight::NORMAL, cx)
            + px(14.)
            + px(8.)
            + meta_width(hint.what, cx)
    };
    let width = tab.results_width(cx).unwrap_or(Pixels::MAX);
    let hints = fit_hints(key_hints(tab, cx), width, hint_width);
    let label = hints
        .iter()
        .map(|h| format!("{} ({})", h.what, h.key))
        .collect::<Vec<_>>()
        .join(", ");
    div()
        .id(KEY_STRIP_ID)
        .test_support()
        .aria_label(label)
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
        .children(hints.into_iter().map(|hint| {
            div()
                .id(key_hint_id(hint.what))
                .test_support()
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
                        .child(hint.key),
                )
                .child(hint.what)
        }))
        .into_any_element()
}

pub fn result_panel(
    tab: &Tab,
    focused: bool,
    window: &Window,
    cx: &mut Context<Tab>,
) -> impl IntoElement + use<> {
    let tokens = theme::tokens(cx);
    let header = results_header(tab, &tokens, cx);
    let body = match tab.view.section {
        Section::Result => result_section(tab, window, cx),
        Section::Queries => vec![crate::views::queries::section(tab, cx)],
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
        .children(crate::views::run_strip::strip(tab, cx))
        .children(crate::views::run_strip::banner(tab, cx))
        .when(tab.is_running(), |s| s.child(progress_line(&tokens)))
        .children(crate::views::testbench::providers_line(tab, cx))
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
        .when(focused, |s| s.child(key_strip(tab, &tokens, cx)))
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
    crate::views::run_strip::pinned_count(tab)
        + usize::from(problem)
        + usize::from(!run.warnings.is_empty())
}

fn result_section(tab: &Tab, window: &Window, cx: &mut Context<Tab>) -> Vec<AnyElement> {
    let run = &tab.run;
    let mut list = crate::views::run_strip::pinned_cards(tab, cx);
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
    if let Some(index) = tab.view.expanded.filter(|&i| i < run.cards.len()) {
        return vec![
            back_chip(&tokens, cx),
            value_card(tab, index, &run.cards[index], window, cx),
        ];
    }
    for (index, card) in run.cards.iter().enumerate() {
        list.push(value_card(tab, index, card, window, cx));
    }
    if run.is_empty() {
        list.push(
            crate::views::sandbox::empty_state(tab, cx).unwrap_or_else(|| empty_state(tab, cx)),
        );
    }
    list
}

/// "← Results esc" above an expanded card.
fn back_chip(tokens: &Palette, cx: &mut Context<Tab>) -> AnyElement {
    div()
        .h_flex()
        .child(
            div()
                .id("back-to-results")
                .h_flex()
                .flex_none()
                .gap_2()
                .h(px(24.))
                .px_2()
                .rounded(theme::RADIUS)
                .bg(tokens.surface_3)
                .text_size(theme::META_TEXT)
                .cursor_pointer()
                .child(theme::icon(IconName::ArrowLeft, theme::ICON))
                .child("Results")
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(tokens.muted)
                        .child("esc"),
                )
                .on_click(cx.listener(|tab, _, _, cx| tab.leave_expanded(cx)))
                .test_support()
                .aria_label("Results esc"),
        )
        .into_any_element()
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

pub const FRAMES_APP_ID: &str = "frames-app";
pub const FRAMES_ALL_ID: &str = "frames-all";
pub const OPEN_IN_EDITOR_ID: &str = "open-in-editor";

pub fn frame_id(index: usize) -> ElementId {
    ElementId::Name(format!("frame-{index}").into())
}

/// The editor an `editor_url` opens, by its scheme: `phpstorm://` → `PhpStorm`.
pub fn editor_name(editor_url: &str) -> &'static str {
    let scheme = editor_url.split("://").next().unwrap_or_default();
    match scheme.to_ascii_lowercase().as_str() {
        "phpstorm" | "idea" | "jetbrains" => "PhpStorm",
        "vscode" | "vscode-insiders" => "VS Code",
        "cursor" => "Cursor",
        "zed" => "Zed",
        "subl" | "sublime" => "Sublime Text",
        "windsurf" => "Windsurf",
        "nova" => "Nova",
        "txmt" => "TextMate",
        _ => "editor",
    }
}

/// Lines `line - 2 ..= line + 1` of `text`, numbered from 1.
fn excerpt(text: &str, line: u32) -> Vec<(u32, String)> {
    let first = line.saturating_sub(2).max(1);
    text.lines()
        .enumerate()
        .map(|(i, l)| (i as u32 + 1, l.to_owned()))
        .filter(|(n, _)| (first..=line + 1).contains(n))
        .collect()
}

fn error_card(tab: &Tab, phase: Phase, exception: &Exception, cx: &mut Context<Tab>) -> AnyElement {
    let tokens = theme::tokens(cx);
    let font = mono(cx);
    let project = tab.spec_project();
    let file = exception.file.as_deref().filter(|f| !is_runner_file(f));
    let in_app = file.is_some();
    let title = match phase {
        Phase::Boot => format!("Project failed to boot · {}", exception.class),
        Phase::Run => exception.class.clone(),
    };
    let location = match (exception.editor_line, file, exception.line) {
        (Some(line), _, _) => Some(format!("line {line}")),
        (None, Some(file), Some(line)) => Some(format!("{}:{line}", short_path(file, project))),
        _ => None,
    };
    let label = match &location {
        Some(location) => format!("{title}: {} ({location})", exception.message),
        None => format!("{title}: {}", exception.message),
    };
    let thrown = match (phase, in_app) {
        (Phase::Boot, _) => "while booting the project",
        (_, true) => "thrown in app code",
        (_, false) => "thrown in your code",
    };
    let copy_text = {
        let mut text = format!("{}: {}", exception.class, exception.message);
        if let Some(location) = &location {
            text.push_str(&format!("\n{location}"));
        }
        for frame in &exception.frames {
            text.push_str(&format!("\n  {}", frame.call));
        }
        text
    };

    let header = div()
        .h_flex()
        .gap_2()
        .text_size(theme::META_TEXT)
        .child(
            div()
                .text_color(tokens.danger)
                .child(theme::icon(IconName::CircleX, theme::ICON)),
        )
        .child(
            div()
                .font_family(font.clone())
                .font_semibold()
                .text_color(tokens.fg)
                .child(title),
        )
        .child(div().text_color(tokens.muted).child(thrown))
        .child(div().flex_1())
        .child(
            header_button("copy-error".into(), IconName::Copy, "Copy error").on_click(cx.listener(
                move |_, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()))
                },
            )),
        );

    let mut top = div().v_flex().gap_2().px_3().py_2().child(header).child(
        div()
            .font_family(font.clone())
            .text_size(px(14.))
            .text_color(tokens.fg)
            .whitespace_normal()
            .child(exception.message.clone()),
    );

    let place = match (file, exception.line, exception.editor_line) {
        (Some(file), Some(line), _) => Some((
            format!("{}:{line}", short_path(file, project)),
            Place::File(file.to_owned(), line),
        )),
        (None, _, Some(line)) => Some((format!("editor line {line}"), Place::Editor(line))),
        _ => None,
    };
    if let Some((text, place)) = place {
        let mut row = div()
            .h_flex()
            .gap_3()
            .font_family(font.clone())
            .text_size(theme::META_TEXT)
            .child(place_link(
                "error-location".into(),
                text,
                place.clone(),
                &tokens,
                cx,
            ));
        if let Place::File(file, line) = place {
            let editor = editor_name(&tab.runtime.storage().settings().editor_url);
            row = row.child(
                Button::new(OPEN_IN_EDITOR_ID)
                    .ghost()
                    .xsmall()
                    .icon(theme::icon(IconName::ExternalLink, theme::ICON))
                    .label(format!("Open in {editor}"))
                    .on_click(cx.listener(move |tab, _, _, _| tab.open_in_editor(&file, line))),
            );
        }
        top = top.child(row);
    }

    let lines = match (file, exception.line, exception.editor_line) {
        (Some(file), Some(line), _) if tab.spec.connection.is_local() => {
            std::fs::read_to_string(file)
                .ok()
                .map(|text| (excerpt(&text, line), line))
        }
        (None, _, Some(line)) => Some((excerpt(&tab.ran_code(), line), line)),
        _ => None,
    };
    if let Some((lines, hit)) = lines.filter(|(lines, _)| !lines.is_empty()) {
        top = top.child(
            div()
                .id("error-excerpt")
                .v_flex()
                .py_1()
                .rounded(theme::RADIUS)
                .bg(tokens.surface_2)
                .font_family(font.clone())
                .text_size(code_size(cx))
                .children(lines.into_iter().map(|(n, text)| {
                    div()
                        .h_flex()
                        .gap_3()
                        .px_2()
                        .when(n == hit, |s| s.bg(tokens.danger_bg))
                        .child(
                            div()
                                .w(px(32.))
                                .flex_none()
                                .text_color(if n == hit { tokens.fg } else { tokens.subtle })
                                .child(n.to_string()),
                        )
                        .child(div().whitespace_nowrap().child(text.replace(' ', "\u{a0}")))
                })),
        );
    }

    let mut card = div()
        .id(ERROR_ID)
        .test_support()
        .aria_label(label)
        .v_flex()
        .flex_none()
        .overflow_hidden()
        .rounded(theme::RADIUS)
        .relative()
        .pl(px(3.))
        .border_1()
        .border_color(tokens.border)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(px(3.))
                .bg(tokens.danger),
        )
        .child(top);

    if !exception.frames.is_empty() {
        card = card.child(stack(tab, exception, &tokens, cx));
    }
    if let Some(previous) = &exception.previous {
        card = card.child(
            div()
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(tokens.border)
                .text_size(theme::META_TEXT)
                .text_color(tokens.muted)
                .child(format!(
                    "Caused by {}: {}",
                    previous.class, previous.message
                )),
        );
    }
    card.into_any_element()
}

fn stack(tab: &Tab, exception: &Exception, tokens: &Palette, cx: &mut Context<Tab>) -> AnyElement {
    let frames = &exception.frames;
    let all = tab.view.all_frames;
    let app_frames = frames.iter().filter(|f| !f.vendor).count();
    let vendor = frames.len() - app_frames;
    let toggle = |id: &'static str, label: &'static str, show_all: bool, cx: &mut Context<Tab>| {
        Button::new(id)
            .ghost()
            .xsmall()
            .label(label)
            .selected(all == show_all)
            .on_click(cx.listener(move |tab, _, _, cx| {
                tab.view.all_frames = show_all;
                cx.notify();
            }))
    };
    let mut list = div()
        .v_flex()
        .font_family(mono(cx))
        .text_size(code_size(cx));
    if all {
        for (group_index, group) in group_frames(frames).into_iter().enumerate() {
            match group {
                FrameGroup::Frame(i) => list = list.child(frame_row(tab, i, tokens, cx)),
                FrameGroup::Vendor(range) => {
                    let open = tab.view.open_vendor_groups.contains(&group_index);
                    list = list.child(vendor_row(
                        ElementId::Name(format!("vendor-{group_index}").into()),
                        range.len(),
                        open,
                        tokens,
                        cx.listener(move |tab, _, _, cx| {
                            if !tab.view.open_vendor_groups.remove(&group_index) {
                                tab.view.open_vendor_groups.insert(group_index);
                            }
                            cx.notify();
                        }),
                    ));
                    if open {
                        for i in range {
                            list = list.child(frame_row(tab, i, tokens, cx));
                        }
                    }
                }
            }
        }
    } else {
        for (i, _) in frames.iter().enumerate().filter(|(_, f)| !f.vendor) {
            list = list.child(frame_row(tab, i, tokens, cx));
        }
        if vendor > 0 {
            list = list.child(vendor_row(
                "vendor-all".into(),
                vendor,
                false,
                tokens,
                cx.listener(|tab, _, _, cx| {
                    tab.view.all_frames = true;
                    cx.notify();
                }),
            ));
        }
    }
    div()
        .v_flex()
        .border_t_1()
        .border_color(tokens.border)
        .child(
            div()
                .h_flex()
                .gap_2()
                .px_3()
                .h(theme::PANE_HEADER)
                .text_size(theme::META_TEXT)
                .child(div().font_semibold().child("Stack"))
                .child(div().text_color(tokens.muted).child(match app_frames {
                    1 => "1 app frame".to_owned(),
                    n => format!("{n} app frames"),
                }))
                .child(div().flex_1())
                .child(toggle(FRAMES_APP_ID, "App", false, cx))
                .child(toggle(FRAMES_ALL_ID, "All", true, cx)),
        )
        .child(list)
        .into_any_element()
}

fn vendor_row(
    id: ElementId,
    count: usize,
    open: bool,
    tokens: &Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let text = if count == 1 {
        "1 vendor frame".to_owned()
    } else {
        format!("{count} vendor frames")
    };
    div()
        .id(id)
        .h_flex()
        .gap_2()
        .h(px(28.))
        .px_3()
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .cursor_pointer()
        .hover(|s| s.text_color(tokens.fg))
        .child(theme::icon(
            if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            },
            px(12.),
        ))
        .child(text.clone())
        .on_click(on_click)
        .test_support()
        .aria_label(text)
        .into_any_element()
}

/// PHP's pseudo file name for eval'd code (the runner itself).
fn is_runner_file(file: &str) -> bool {
    file.contains("eval()'d code")
}

fn frame_row(tab: &Tab, index: usize, tokens: &Palette, cx: &mut Context<Tab>) -> AnyElement {
    let frame = &tab.run.error.as_ref().expect("error card").exception.frames[index];
    let file = frame.file.as_deref().filter(|f| !is_runner_file(f));
    let (call, place) = match (frame.editor_line, file, frame.line) {
        (Some(line), None, _) => (
            "your code".to_owned(),
            Some((format!("editor line {line}"), Place::Editor(line))),
        ),
        (_, Some(file), Some(line)) => {
            let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
            (
                frame.call.clone(),
                Some((format!("{name}:{line}"), Place::File(file.to_owned(), line))),
            )
        }
        _ => (frame.call.clone(), None),
    };
    let label = match &place {
        Some((text, _)) => format!("{call} {text}"),
        None => call.clone(),
    };
    let mut row = div()
        .id(frame_id(index))
        .h_flex()
        .gap_3()
        .h(px(28.))
        .px_3()
        .when(frame.vendor, |s| s.text_color(tokens.muted))
        .hover(|s| s.bg(tokens.surface_2))
        .child(
            div()
                .w(px(20.))
                .flex_none()
                .text_color(tokens.subtle)
                .child(index.to_string()),
        )
        .child(div().flex_1().min_w_0().truncate().child(call));
    if let Some((text, place)) = place {
        let icon = match place {
            Place::Editor(_) => IconName::Code,
            Place::File(..) => IconName::ExternalLink,
        };
        row = row
            .child(
                div()
                    .flex_none()
                    .text_size(theme::META_TEXT)
                    .text_color(tokens.muted)
                    .underline()
                    .child(text),
            )
            .child(
                div()
                    .text_color(tokens.muted)
                    .child(theme::icon(icon, theme::ICON)),
            )
            .cursor_pointer()
            .on_click(cx.listener(move |tab, _, window, cx| go_to(tab, &place, window, cx)));
    }
    row.test_support().aria_label(label).into_any_element()
}

pub fn card_element_id(name: &str, card: usize) -> ElementId {
    ElementId::Name(format!("{name}-{card}").into())
}

pub const BACK_CHIP_ID: &str = "back-chip";

/// Id of the folded "hidden (n)" row: `hidden-row-{card}` for the card's own model.
pub fn hidden_row_id(card: usize, path: &str) -> ElementId {
    nested_id("hidden-row", card, path)
}

pub fn reveal_id(card: usize, path: &str) -> ElementId {
    nested_id("reveal", card, path)
}

fn nested_id(name: &str, card: usize, path: &str) -> ElementId {
    if path == format!("0/{}", value_tree::HIDDEN_SEGMENT) {
        card_element_id(name, card)
    } else {
        ElementId::Name(format!("{name}-{card}-{path}").into())
    }
}

pub fn copy_value_id(card: usize, path: &str) -> ElementId {
    ElementId::Name(format!("copy-value-{card}-{path}").into())
}

/// Type badge text: `model`, `collection(10)`, `array(3)`, `int`...
pub fn type_badge(node: &Node) -> String {
    match node {
        Node::Array(items) => format!("array({})", items.count),
        Node::Collection { items, .. } => format!("collection({})", items.count),
        Node::Model { .. } => "model".into(),
        Node::Object { .. } => "object".into(),
        Node::Null => "null".into(),
        Node::Bool { .. } => "bool".into(),
        Node::Int { .. } => "int".into(),
        Node::Float { .. } => "float".into(),
        Node::String { .. } => "string".into(),
        Node::Ref { .. } => "ref".into(),
        Node::Closure { .. } => "closure".into(),
        Node::Enum { .. } => "enum".into(),
        Node::DateTime { .. } => "date".into(),
        Node::Resource { .. } => "resource".into(),
    }
}

/// Muted class meta in a card header: `App\Models\User #1169`.
fn class_meta(node: &Node) -> Option<String> {
    match node {
        Node::Collection { items, .. } => {
            let row = items.items.first().map(|item| &item.v);
            match row {
                Some(Node::Model { class, .. } | Node::Object { class, .. }) => Some(class.clone()),
                _ => None,
            }
        }
        Node::Model { class, id, .. } | Node::Object { class, id, .. } => {
            Some(format!("{class} #{id}"))
        }
        Node::Enum { class, .. } | Node::DateTime { class, .. } | Node::Ref { class, .. } => {
            Some(class.clone())
        }
        _ => None,
    }
}

/// Tree rows for a card body: a container's own row is the card header, so only its children.
pub fn tree_rows(node: &Node, expansion: &value_tree::Expansion, revealed: bool) -> Vec<Row> {
    let mut rows = value_tree::rows(node, expansion, revealed);
    if rows.len() > 1 && rows[0].expandable {
        rows.remove(0);
        for row in &mut rows {
            row.depth -= 1;
        }
    }
    rows
}

fn header_button(id: ElementId, icon: IconName, tooltip: &str) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(theme::icon(icon, theme::ICON))
        .tooltip(tooltip.to_owned())
}

fn badge(text: String, tokens: &Palette) -> Div {
    div()
        .flex_none()
        .px_2()
        .rounded(px(4.))
        .border_1()
        .border_color(tokens.border_strong)
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .child(text)
}

fn mode_button(
    index: usize,
    mode: CardMode,
    current: CardMode,
    labelled: bool,
    cx: &mut Context<Tab>,
) -> Button {
    let (name, label, icon) = match mode {
        CardMode::Tree => ("mode-tree", "Tree", IconName::ListTree),
        CardMode::Table => ("mode-table", "Table", IconName::Table),
        CardMode::Text => ("mode-text", "Text", IconName::TextAlignStart),
    };
    let button = Button::new(table_button_id(index, name))
        .ghost()
        .xsmall()
        .icon(theme::icon(icon, theme::ICON))
        .selected(mode == current);
    let button = if mode == current && labelled {
        button.label(label)
    } else {
        button.tooltip(label)
    };
    button.on_click(cx.listener(move |tab, _, _, cx| tab.set_card_mode(index, mode, cx)))
}

/// Width of `text` in the UI font, from glyph advances (no layout needed).
pub fn text_width(text: &str, size: Pixels, weight: FontWeight, cx: &App) -> Pixels {
    let mut ui = font(cx.theme().font_family.clone());
    ui.weight = weight;
    let system = cx.text_system();
    let id = system.resolve_font(&ui);
    text.chars()
        .filter_map(|c| system.advance(id, size, c).ok())
        .fold(px(0.), |sum, advance| sum + advance.width)
}

fn meta_width(text: &str, cx: &App) -> Pixels {
    text_width(text, theme::META_TEXT, FontWeight::NORMAL, cx)
}

/// Width the open table filter takes in a card header.
pub const FILTER_WIDTH: Pixels = px(180.);
const HEADER_GAP: Pixels = px(8.);
const ICON_BUTTON: Pixels = px(20.);
/// An xsmall button's padding, icon and gap around its label.
const BUTTON_CHROME: Pixels = px(26.);
/// Results padding, card border and header padding between the pane edge and header content.
const CARD_INSET: Pixels = px(26.);

/// Widths of a card header's parts, each with its gap; `base` is what always shows.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeaderParts {
    pub base: Pixels,
    pub line: Pixels,
    pub hidden_label: Pixels,
    pub mode_label: Pixels,
    pub count: Pixels,
    pub filter: bool,
}

/// What a card header shows. The class name truncates first (it takes what is left); then
/// these go, in field order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderFit {
    pub filter_open: bool,
    pub count: bool,
    pub mode_label: bool,
    pub hidden_label: bool,
    pub line: bool,
}

pub fn fit_header(width: Pixels, parts: &HeaderParts) -> HeaderFit {
    let mut fit = HeaderFit {
        filter_open: parts.filter,
        count: parts.filter,
        mode_label: true,
        hidden_label: true,
        line: true,
    };
    let need = |fit: &HeaderFit| {
        let mut need = parts.base;
        let optional = [
            (fit.line, parts.line),
            (fit.hidden_label, parts.hidden_label),
            (fit.mode_label, parts.mode_label),
            (parts.filter && !fit.filter_open && fit.count, parts.count),
        ];
        for (shown, width) in optional {
            if shown {
                need += width;
            }
        }
        if parts.filter {
            need += HEADER_GAP
                + if fit.filter_open {
                    FILTER_WIDTH
                } else {
                    ICON_BUTTON
                };
        }
        need
    };
    let steps: [fn(&mut HeaderFit); 5] = [
        |f| f.filter_open = false,
        |f| f.count = false,
        |f| f.mode_label = false,
        |f| f.hidden_label = false,
        |f| f.line = false,
    ];
    for step in steps {
        if need(&fit) <= width {
            break;
        }
        step(&mut fit);
    }
    fit
}

pub fn filter_toggle_id(card: usize) -> ElementId {
    card_element_id("filter-toggle", card)
}

pub fn card_head_id(card: usize) -> ElementId {
    card_element_id("card-head", card)
}

pub fn card_toolbar_id(card: usize) -> ElementId {
    card_element_id("card-toolbar", card)
}

fn card_header(
    tab: &Tab,
    index: usize,
    card: &Card,
    mode: CardMode,
    window: &Window,
    tokens: &Palette,
    cx: &mut Context<Tab>,
) -> AnyElement {
    let collapsed = tab.view.collapsed.contains(&index);
    let expanded = tab.view.expanded == Some(index);
    let pinned = tab.shown_pin() == Some(index);
    let line = match card.kind {
        CardKind::Dump => card.line,
        CardKind::Result => result_line(&tab.ran_code()),
    };
    let title = card.title();
    let badge_text = type_badge(&card.value);
    let table = tab.view.tables.get(&index);
    let hidden = table.map_or(0, |t| t.hidden);
    let filter = table.filter(|_| mode == CardMode::Table);
    let copy_row = filter.is_some_and(|t| t.selected.is_some());
    let count = filter.map(|t| t.data.count_label(t.view.len()));
    let line_text = line.map(|line| format!("line {line}"));
    let mode_label = match mode {
        CardMode::Tree => "Tree",
        CardMode::Table => "Table",
        CardMode::Text => "Text",
    };

    let modes = if table.is_some() { 3. } else { 2. };
    let toolbar_buttons = modes + 3. + if copy_row { 1. } else { 0. };
    let mut base = ICON_BUTTON
        + text_width(&title, theme::META_TEXT, FontWeight::SEMIBOLD, cx)
        + meta_width(&badge_text, cx)
        + px(18.)
        + ICON_BUTTON * toolbar_buttons
        + HEADER_GAP * (toolbar_buttons - modes + 5.);
    let short_hidden = format!("+{hidden}");
    let full_hidden = format!("+{hidden} hidden");
    if hidden > 0 {
        base += BUTTON_CHROME + meta_width(&short_hidden, cx) + HEADER_GAP;
    }
    let parts = HeaderParts {
        base,
        line: line_text
            .as_deref()
            .map_or(px(0.), |t| meta_width(t, cx) + HEADER_GAP),
        hidden_label: if hidden > 0 {
            meta_width(&full_hidden, cx) - meta_width(&short_hidden, cx)
        } else {
            px(0.)
        },
        mode_label: meta_width(mode_label, cx) + BUTTON_CHROME - ICON_BUTTON,
        count: count
            .as_deref()
            .map_or(px(0.), |t| meta_width(t, cx) + HEADER_GAP),
        filter: filter.is_some(),
    };
    let width = tab
        .results_width(cx)
        .map_or(Pixels::MAX, |w| w - CARD_INSET);
    let mut fit = fit_header(width, &parts);
    if let Some(table) = filter {
        let input = table.filter.read(cx);
        if !input.value().is_empty() || input.focus_handle(cx).is_focused(window) {
            fit.filter_open = true;
        }
    }

    let mut left = div()
        .h_flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .gap_x_2()
        .child(
            header_button(
                card_element_id("collapse", index),
                if collapsed {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronDown
                },
                if collapsed { "Show" } else { "Fold" },
            )
            .on_click(cx.listener(move |tab, _, _, cx| tab.toggle_collapsed(index, cx))),
        )
        .child(
            div()
                .flex_none()
                .font_semibold()
                .text_color(tokens.fg)
                .child(title),
        );
    if let (Some(line), Some(text)) = (line, line_text.filter(|_| fit.line)) {
        left = left.child(
            div()
                .id(card_element_id("card-line", index))
                .flex_none()
                .text_color(tokens.muted)
                .underline()
                .cursor_pointer()
                .child(text)
                .on_click(cx.listener(move |tab, _, window, cx| tab.go_to_line(line, window, cx))),
        );
    }
    left = left.child(
        badge(badge_text.clone(), tokens)
            .id(card_element_id("card-type", index))
            .test_support()
            .aria_label(badge_text),
    );
    let class = if let Some((file, line)) = &card.file {
        let (file, line) = (file.clone(), *line);
        Some(
            div()
                .id(ElementId::Name(format!("card-file-{index}").into()))
                .min_w_0()
                .truncate()
                .text_color(tokens.muted)
                .cursor_pointer()
                .hover(|style| style.underline())
                .child(format!("{}:{line}", short_path(&file, tab.spec_project())))
                .on_click(cx.listener(move |tab, _, _, _| tab.open_in_editor(&file, line)))
                .into_any_element(),
        )
    } else {
        class_meta(&card.value).map(|meta| {
            div()
                .id(card_element_id("card-class", index))
                .test_support()
                .aria_label(meta.clone())
                .min_w_0()
                .truncate()
                .text_color(tokens.muted)
                .child(meta)
                .into_any_element()
        })
    };
    left = left.children(class);
    if hidden > 0 {
        let revealed = tab.is_revealed(index);
        left = left.child(
            div().flex_none().child(
                Button::new(card_element_id("hidden-chip", index))
                    .ghost()
                    .xsmall()
                    .icon(theme::icon(
                        if revealed {
                            IconName::Eye
                        } else {
                            IconName::EyeOff
                        },
                        theme::ICON,
                    ))
                    .label(if fit.hidden_label {
                        full_hidden
                    } else {
                        short_hidden
                    })
                    .selected(revealed)
                    .tooltip(if revealed {
                        "Hide $hidden columns"
                    } else {
                        "Show $hidden columns"
                    })
                    .on_click(cx.listener(move |tab, _, _, cx| tab.toggle_reveal(index, cx))),
            ),
        );
    }
    if let (Some(table), Some(count)) = (filter, count) {
        let count = div()
            .id(table_id(index))
            .test_support()
            .aria_label(count.clone())
            .flex_none()
            .text_size(theme::META_TEXT)
            .text_color(tokens.muted)
            .child(count)
            .into_any_element();
        left = left.child(div().flex_1());
        left = if fit.filter_open {
            left.child(
                div().flex_none().w(FILTER_WIDTH).child(
                    Input::new(&table.filter)
                        .xsmall()
                        .prefix(theme::icon(IconName::ListFilter, theme::ICON))
                        .suffix(count),
                ),
            )
        } else {
            let focus = table.filter.read(cx).focus_handle(cx);
            left.child(
                header_button(
                    filter_toggle_id(index),
                    IconName::ListFilter,
                    "Filter rows  /",
                )
                .on_click(cx.listener(move |_, _, window, cx| {
                    window.focus(&focus, cx);
                    cx.notify();
                })),
            )
            .when(fit.count, |s| s.child(count))
        };
    }

    let mut modes = div().h_flex().flex_none().gap_0p5();
    modes = modes.child(mode_button(index, CardMode::Tree, mode, fit.mode_label, cx));
    if table.is_some() {
        modes = modes.child(mode_button(
            index,
            CardMode::Table,
            mode,
            fit.mode_label,
            cx,
        ));
    }
    modes = modes.child(mode_button(index, CardMode::Text, mode, fit.mode_label, cx));
    let copy_id = if mode == CardMode::Table {
        table_button_id(index, "copy-csv")
    } else {
        card_element_id("copy-card", index)
    };
    let toolbar = div()
        .id(card_toolbar_id(index))
        .test_support()
        .h_flex()
        .flex_none()
        .gap_x_2()
        .when(copy_row, |s| {
            s.child(
                header_button(
                    table_button_id(index, "copy-row"),
                    IconName::Braces,
                    "Copy row as JSON",
                )
                .on_click(cx.listener(move |tab, _, _, cx| tab.copy_table_row(index, cx))),
            )
        })
        .child(modes)
        .child(
            header_button(
                copy_id,
                IconName::Copy,
                if mode == CardMode::Table {
                    "Copy as CSV"
                } else {
                    "Copy"
                },
            )
            .on_click(cx.listener(move |tab, _, _, cx| tab.copy_card(index, cx))),
        )
        .child(
            header_button(
                card_element_id("pin", index),
                IconName::Pin,
                if pinned {
                    "Unpin this run"
                } else {
                    "Pin this run"
                },
            )
            .selected(pinned)
            .on_click(cx.listener(move |tab, _, _, cx| tab.toggle_pin(index, cx))),
        )
        .child(if expanded {
            header_button(BACK_CHIP_ID.into(), IconName::Minimize, "Back to results")
                .on_click(cx.listener(|tab, _, _, cx| tab.leave_expanded(cx)))
                .into_any_element()
        } else {
            header_button(
                card_element_id("expand", index),
                IconName::Maximize2,
                "Expand",
            )
            .on_click(cx.listener(move |tab, _, _, cx| tab.expand_card(index, cx)))
            .into_any_element()
        });

    div()
        .id(card_head_id(index))
        .test_support()
        .h_flex()
        .h(theme::PANE_HEADER)
        .flex_none()
        .gap_x_2()
        .px_1()
        .bg(tokens.surface_2)
        .when(!collapsed, |s| s.border_b_1().border_color(tokens.border))
        .text_size(theme::META_TEXT)
        .child(left)
        .child(toolbar)
        .into_any_element()
}

fn value_card(
    tab: &Tab,
    index: usize,
    card: &Card,
    window: &Window,
    cx: &mut Context<Tab>,
) -> AnyElement {
    let tokens = theme::tokens(cx);
    let shown = tab.shown_value(index).unwrap_or(Node::Null);
    let text = plain::value(&shown);
    let title = match card.line {
        Some(line) => format!("{} · line {line}", card.title()),
        None => card.title(),
    };
    let stale = tab.stale().is_some();
    let mut label = format!("{}{title}: {text}", if stale { "stale · " } else { "" });
    label.truncate(label.floor_char_boundary(300));
    let mode = tab.card_mode(index);
    let header = card_header(tab, index, card, mode, window, &tokens, cx);

    let body = if tab.view.collapsed.contains(&index) {
        None
    } else {
        Some(match (mode, tab.view.tables.get(&index)) {
            (CardMode::Text, _) => div()
                .id(card_element_id("card-text", index))
                .test_support()
                .aria_label(text.clone())
                .p_2()
                .font_family(mono(cx))
                .text_size(code_size(cx))
                .whitespace_normal()
                .children(
                    text.lines()
                        .map(|line| div().min_h(px(16.)).child(line.replace(' ', "\u{a0}"))),
                )
                .into_any_element(),
            (CardMode::Table, Some(table)) => table_body(tab, index, table, &tokens, cx),
            _ => tree_body(tab, index, card, cx),
        })
    };

    div()
        .id(card_id(index))
        .test_support()
        .aria_label(label)
        .v_flex()
        .flex_none()
        .overflow_hidden()
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(tokens.border)
        .when(stale, |s| s.opacity(0.5))
        .child(header)
        .children(body)
        .into_any_element()
}

/// Height of one tree or table row; fixed so long lists can be virtualised.
pub fn row_height(cx: &App) -> Pixels {
    px((code_size(cx).as_f32() * 1.6).round()).max(px(24.))
}

/// Trees with more rows than this scroll inside their card, rendering only what is visible.
pub const TREE_VIRTUAL_ROWS: usize = 40;
const TREE_VISIBLE_ROWS: usize = 24;
const TABLE_VISIBLE_ROWS: usize = 16;
const EXPANDED_VISIBLE_ROWS: usize = 32;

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

pub fn truncated_note_id(card: usize) -> ElementId {
    card_element_id("truncated-note", card)
}

fn char_width(cx: &App) -> f32 {
    code_size(cx).as_f32() * 0.62
}

fn tree_body(tab: &Tab, index: usize, card: &Card, cx: &mut Context<Tab>) -> AnyElement {
    let expansion = tab.view.expansions.get(&index).cloned().unwrap_or_default();
    let revealed = tab.is_revealed(index);
    let rows = tree_rows(&card.value, &expansion, revealed);
    let key_chars = rows
        .iter()
        .filter_map(|r| r.key.as_ref().map(|k| k.chars().count() + r.depth * 2))
        .max()
        .unwrap_or(0)
        .clamp(6, 28);
    let key_width = px((key_chars as f32 * char_width(cx)).round() + 12.);
    let base = div()
        .v_flex()
        .py_1()
        .font_family(mono(cx))
        .text_size(code_size(cx));
    if rows.len() <= TREE_VIRTUAL_ROWS {
        return base
            .children(
                rows.into_iter()
                    .map(|row| tree_row(tab, index, row, key_width, cx)),
            )
            .into_any_element();
    }
    let visible = if tab.view.expanded == Some(index) {
        EXPANDED_VISIBLE_ROWS
    } else {
        TREE_VISIBLE_ROWS
    };
    let height = row_height(cx) * visible as f32;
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
                    .map(|i| tree_row(tab, index, rows[i].clone(), key_width, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .h(height),
    )
    .into_any_element()
}

/// A tree value split into coloured runs: strings `fg` with muted quotes (and muted truncation
/// note), numbers/bools/null tinted.
pub fn value_runs(text: &str, tone: Tone, tokens: &Palette) -> Vec<(String, Hsla)> {
    let color = theme::tone_color(tone, tokens);
    if tone == Tone::Str
        && let Some(inner) = text.strip_prefix('"')
        && let Some(end) = inner.rfind('"')
    {
        let (body, rest) = inner.split_at(end);
        return vec![
            ("\"".to_owned(), tokens.muted),
            (body.to_owned(), color),
            (rest.to_owned(), tokens.muted),
        ];
    }
    vec![(text.to_owned(), color)]
}

/// A table cell's colour: the `id` column muted, else the value's colour.
pub fn cell_color(node: &Node, id_column: bool, tokens: &Palette) -> Hsla {
    if id_column {
        tokens.muted
    } else {
        theme::value_color(node, tokens)
    }
}

fn value_text(text: &str, tone: Tone, tokens: &Palette) -> AnyElement {
    div()
        .h_flex()
        .min_w_0()
        .overflow_hidden()
        .when(tone == Tone::Null, |s| s.italic())
        .children(
            value_runs(text, tone, tokens)
                .into_iter()
                .map(|(run, color)| div().text_color(color).child(run)),
        )
        .into_any_element()
}

fn row_actions(
    card: usize,
    path: &str,
    enabled: bool,
    group: SharedString,
    cx: &mut Context<Tab>,
) -> AnyElement {
    let path = path.to_owned();
    let alt = if cfg!(target_os = "macos") {
        "⌥"
    } else {
        "Alt"
    };
    div()
        .flex_none()
        .opacity(0.)
        .group_hover(group, |s| s.opacity(1.))
        .child(
            Button::new(copy_value_id(card, &path))
                .ghost()
                .xsmall()
                .icon(theme::icon(IconName::Copy, theme::ICON))
                .tooltip(format!("Copy value  {alt} copy path"))
                .disabled(!enabled)
                .on_click(cx.listener(move |tab, event: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    tab.copy_value(card, &path, event.modifiers().alt, cx);
                })),
        )
        .into_any_element()
}

fn tree_row(
    tab: &Tab,
    card: usize,
    row: Row,
    key_width: Pixels,
    cx: &mut Context<Tab>,
) -> AnyElement {
    let tokens = theme::tokens(cx);
    let row_h = row_height(cx);
    let indent = px(row.depth as f32 * 14. + 4.);
    if row.more.is_some() {
        let parent = row.path.trim_end_matches("/more").to_owned();
        return div()
            .id(tree_row_id(card, &row.path))
            .h_flex()
            .h(row_h)
            .pl(indent + px(14.))
            .text_color(tokens.muted)
            .cursor_pointer()
            .hover(|s| s.underline())
            .child(row.text.clone())
            .on_click(cx.listener(move |tab, _, _, cx| tab.show_more(card, &parent, cx)))
            .test_support()
            .aria_label(row.text)
            .into_any_element();
    }
    let group: SharedString = format!("tree-row-{card}-{}", row.path).into();
    let disclosure = match (row.expandable, row.expanded) {
        (false, _) => None,
        (true, true) => Some(IconName::ChevronDown),
        (true, false) => Some(IconName::ChevronRight),
    };
    let base = div()
        .group(group.clone())
        .h_flex()
        .h(row_h)
        .flex_none()
        .gap_2()
        .pl(indent)
        .pr_1()
        .whitespace_nowrap()
        .overflow_hidden()
        .hover(|s| s.bg(tokens.surface_2))
        .child(
            div()
                .w(px(14.))
                .flex_none()
                .text_color(tokens.muted)
                .children(disclosure.map(|icon| theme::icon(icon, px(12.)))),
        );

    if let Some(names) = &row.masked {
        let revealed = tab.is_revealed(card);
        let path = row.path.clone();
        return base
            .id(hidden_row_id(card, &row.path))
            .cursor_pointer()
            .text_color(tokens.muted)
            .child(theme::icon(IconName::Lock, theme::ICON))
            .child(format!("hidden ({})", names.len()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(tokens.subtle)
                    .child(names.join(", ")),
            )
            .child(row_actions(card, &path, revealed, group, cx))
            .child(
                Button::new(reveal_id(card, &path))
                    .ghost()
                    .xsmall()
                    .icon(theme::icon(
                        if revealed {
                            IconName::EyeOff
                        } else {
                            IconName::Eye
                        },
                        theme::ICON,
                    ))
                    .tooltip(if revealed {
                        "Hide $hidden attributes"
                    } else {
                        "Reveal $hidden attributes"
                    })
                    .on_click(cx.listener(move |tab, _, _, cx| {
                        cx.stop_propagation();
                        tab.toggle_reveal(card, cx);
                    })),
            )
            .on_click(cx.listener(move |tab, _, _, cx| tab.toggle_reveal(card, cx)))
            .test_support()
            .aria_label(row.text)
            .into_any_element();
    }

    let highlighted = row.object_id.is_some() && row.object_id == tab.view.highlighted;
    let mut line = base
        .id(tree_row_id(card, &row.path))
        .when(highlighted, |s| s.bg(tokens.sel));
    if let Some(key) = &row.key {
        line = line.child(
            div()
                .w(key_width - indent.min(key_width))
                .flex_none()
                .truncate()
                .text_color(tokens.muted)
                .child(key.clone()),
        );
    }
    if let Some(visibility) = row.visibility {
        line = line.child(div().text_color(tokens.subtle).child(visibility));
    }
    if row.expandable || row.ref_id.is_some() {
        line = line.child(badge(row.badge.to_owned(), &tokens));
        if let Some(class) = &row.class {
            line = line.child(div().font_semibold().child(class.clone()));
        }
    }
    let label = row.text.clone();
    line = match row.ref_id {
        Some(id) => line.child(
            div()
                .id(ElementId::Name(format!("ref-{card}-{}", row.path).into()))
                .text_color(tokens.muted)
                .underline()
                .cursor_pointer()
                .child(row.text.clone())
                .on_click(cx.listener(move |tab, _, _, cx| {
                    cx.stop_propagation();
                    tab.follow_ref(id, cx);
                }))
                .test_support()
                .aria_label(row.text.clone()),
        ),
        None if row.expandable => line.child(div().text_color(tokens.muted).child(row.text)),
        None => line.child(value_text(&row.text, row.tone, &tokens)),
    };
    if let Some(note) = &row.truncated {
        line = line.child(div().text_color(tokens.warn).child(note.clone()));
    }
    line = line
        .child(div().flex_1())
        .child(row_actions(card, &row.path, true, group, cx));
    if row.expandable {
        let (path, expanded) = (row.path.clone(), row.expanded);
        line = line
            .cursor_pointer()
            .on_click(cx.listener(move |tab, _, _, cx| tab.toggle_row(card, &path, expanded, cx)));
    }
    line.test_support().aria_label(label).into_any_element()
}

/// How many columns past the right edge of a `viewport` wide view scrolled to `offset`.
pub fn columns_beyond(widths: &[Pixels], viewport: Pixels, offset: Pixels) -> usize {
    let mut right = px(0.);
    widths
        .iter()
        .filter(|&&w| {
            right += w;
            right > viewport + offset + px(1.)
        })
        .count()
}

fn table_body(
    tab: &Tab,
    index: usize,
    table: &TableUi,
    tokens: &Palette,
    cx: &mut Context<Tab>,
) -> AnyElement {
    let row_h = row_height(cx);
    let char_w = char_width(cx);
    let widths: Rc<Vec<Pixels>> = Rc::new(
        table
            .widths
            .iter()
            .map(|&chars| px((chars as f32 * char_w + 16.).round()))
            .collect(),
    );
    let total: Pixels = widths.iter().fold(px(0.), |sum, w| sum + *w);
    let id_column = table.data.columns.iter().position(|c| c == "id");

    let mut header = div()
        .h_flex()
        .h(row_h)
        .border_b_1()
        .border_color(tokens.border)
        .bg(tokens.bg)
        .text_color(tokens.muted);
    for (column, name) in table.data.columns.iter().enumerate() {
        let sort = table.sort.filter(|s| s.column == column);
        header = header.child(
            div()
                .id(table_column_id(index, column))
                .h_flex()
                .gap_1()
                .w(widths[column])
                .flex_none()
                .px_2()
                .overflow_hidden()
                .cursor_pointer()
                .when(table.column == Some(column), |s| {
                    s.bg(tokens.surface_3).text_color(tokens.fg)
                })
                .when(sort.is_some(), |s| s.text_color(tokens.fg))
                .hover(|s| s.text_color(tokens.fg))
                .child(div().truncate().child(name.clone()))
                .children(sort.map(|sort| {
                    theme::icon(
                        if sort.ascending {
                            IconName::ArrowUp
                        } else {
                            IconName::ArrowDown
                        },
                        px(12.),
                    )
                }))
                .on_click(cx.listener(move |tab, _, _, cx| tab.sort_table(index, column, cx)))
                .test_support()
                .aria_label(name.clone()),
        );
    }

    let rows = table.view.clone();
    let count = rows.len();
    let visible = if tab.view.expanded == Some(index) {
        EXPANDED_VISIBLE_ROWS
    } else {
        TABLE_VISIBLE_ROWS
    };
    let height = row_h * count.clamp(1, visible) as f32;
    let filter: SharedString = table.filter.read(cx).value();
    let list_widths = widths.clone();
    let list = uniform_list(
        ElementId::Name(format!("table-rows-{index}").into()),
        count,
        cx.processor(move |tab, range: std::ops::Range<usize>, window, cx| {
            let Some(table) = tab.view.tables.get(&index) else {
                return Vec::new();
            };
            let tokens = theme::tokens(cx);
            let focused = tab.results_focus.contains_focused(window, cx);
            let selected_bg = if focused {
                tokens.sel
            } else {
                tokens.surface_3
            };
            range
                .map(|position| {
                    let row = rows[position];
                    let texts = table.data.row_texts(row);
                    let nodes = &table.data.rows[row];
                    let selected = table.selected == Some(row);
                    div()
                        .id(table_row_id(index, position))
                        .relative()
                        .h_flex()
                        .h(row_h)
                        .cursor_pointer()
                        .border_b_1()
                        .border_color(tokens.border)
                        .when(selected, |s| s.bg(selected_bg))
                        .when(!selected, |s| s.hover(|s| s.bg(tokens.surface_2)))
                        .when(selected && focused, |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top_0()
                                    .bottom_0()
                                    .w(px(2.))
                                    .bg(tokens.accent_line),
                            )
                        })
                        .children(texts.iter().zip(list_widths.iter()).enumerate().map(
                            |(column, (text, width))| {
                                let color =
                                    cell_color(&nodes[column], Some(column) == id_column, &tokens);
                                div()
                                    .w(*width)
                                    .flex_none()
                                    .px_2()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_color(color)
                                    .child(highlighted(text, &filter, &tokens))
                            },
                        ))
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
        .child(list)
        .when(count == 0, |s| {
            s.child(
                div()
                    .p_2()
                    .text_color(tokens.muted)
                    .child("No rows match the filter."),
            )
        });

    let viewport = table.h_scroll.bounds().size.width;
    let offset = -table.h_scroll.offset().x;
    let beyond = if viewport > px(0.) {
        columns_beyond(&widths, viewport, offset)
    } else {
        0
    };
    let mut body = div().v_flex().relative();
    if let Some(note) = table.data.truncation_note() {
        body = body.child(
            div()
                .id(truncated_note_id(index))
                .test_support()
                .aria_label(format!("{note} Raise the limit in Settings"))
                .h_flex()
                .gap_2()
                .px_3()
                .h(theme::PANE_HEADER)
                .border_b_1()
                .border_color(tokens.border)
                .text_size(theme::META_TEXT)
                .text_color(tokens.muted)
                .child(theme::icon(IconName::Info, theme::ICON))
                .child(note)
                .child(
                    div()
                        .id(card_element_id("raise-limit", index))
                        .underline()
                        .cursor_pointer()
                        .child("Raise the limit in Settings")
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::app::ShowSettings), cx)
                        }),
                )
                .into_any_element(),
        );
    }
    body.child(
        div()
            .id(ElementId::Name(format!("table-scroll-{index}").into()))
            .track_scroll(&table.h_scroll)
            .w_full()
            .overflow_x_scroll()
            .child(content),
    )
    .when(beyond > 0, |s| {
        let step = widths
            .iter()
            .copied()
            .fold(px(0.), Pixels::max)
            .max(px(80.));
        let handle = table.h_scroll.clone();
        s.child(
            div()
                .id(card_element_id("more-columns", index))
                .absolute()
                .top_0()
                .right_0()
                .h(row_h)
                .h_flex()
                .gap_1()
                .px_2()
                .bg(tokens.surface_2)
                .border_l_1()
                .border_color(tokens.border)
                .text_size(theme::META_TEXT)
                .text_color(tokens.muted)
                .cursor_pointer()
                .child(if beyond == 1 {
                    "+1 column".to_owned()
                } else {
                    format!("+{beyond} columns")
                })
                .child(theme::icon(IconName::ChevronRight, px(12.)))
                .on_click(cx.listener(move |_, _, _, cx| {
                    let offset = handle.offset();
                    let max = handle.max_offset().x;
                    handle.set_offset(point((offset.x - step).max(-max), offset.y));
                    cx.notify();
                })),
        )
    })
    .into_any_element()
}

/// `text` with filter matches in bold on `surface-3`.
fn highlighted(text: &str, filter: &str, tokens: &Palette) -> AnyElement {
    let ranges = crate::table::match_ranges(text, filter);
    if ranges.is_empty() {
        return text.to_owned().into_any_element();
    }
    let style = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        background_color: Some(tokens.surface_3),
        ..HighlightStyle::default()
    };
    StyledText::new(text.to_owned())
        .with_highlights(ranges.into_iter().map(|r| (r, style)))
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

#[cfg(test)]
mod tests {
    use super::{columns_beyond, editor_name, excerpt};
    use gpui_kit::px;

    #[test]
    fn editor_names_come_from_the_url_scheme() {
        assert_eq!(editor_name("phpstorm://open?file={file}"), "PhpStorm");
        assert_eq!(editor_name("vscode://file/{file}:{line}"), "VS Code");
        assert_eq!(editor_name("whatever"), "editor");
    }

    #[test]
    fn excerpts_surround_the_hit_line() {
        let text = "a\nb\nc\nd\ne";
        let lines: Vec<u32> = excerpt(text, 3).into_iter().map(|(n, _)| n).collect();
        assert_eq!(lines, [1, 2, 3, 4]);
        assert_eq!(excerpt(text, 1).len(), 2);
    }

    #[test]
    fn a_narrowing_header_folds_the_filter_then_drops_extras() {
        use super::{FILTER_WIDTH, HeaderParts, fit_header};
        let parts = HeaderParts {
            base: px(300.),
            line: px(40.),
            hidden_label: px(40.),
            mode_label: px(40.),
            count: px(50.),
            filter: true,
        };
        let full = px(300. + 40. * 3. + 8.) + FILTER_WIDTH;
        let fit = fit_header(full, &parts);
        assert!(fit.filter_open && fit.line && fit.mode_label);
        let fit = fit_header(full - px(1.), &parts);
        assert!(!fit.filter_open && fit.count && fit.line);
        let fit = fit_header(px(330.), &parts);
        assert!(!fit.count && !fit.mode_label && !fit.hidden_label && !fit.line);
        let plain = HeaderParts {
            filter: false,
            ..parts
        };
        assert!(!fit_header(px(1000.), &plain).filter_open);
    }

    #[test]
    fn strings_mute_their_quotes_and_only_scalars_are_tinted() {
        use super::{cell_color, value_runs};
        use crate::theme::Palette;
        use crate::value_tree::Tone;
        use tinker_core::protocol::Node;
        let p = Palette::dark();
        assert_eq!(
            value_runs("\"User 1\"", Tone::Str, &p),
            [
                ("\"".to_owned(), p.muted),
                ("User 1".to_owned(), p.fg),
                ("\"".to_owned(), p.muted),
            ]
        );
        let cut = value_runs("\"abc\"… (900 bytes)", Tone::Str, &p);
        assert_eq!(cut[1], ("abc".to_owned(), p.fg));
        assert_eq!(cut[2], ("\"… (900 bytes)".to_owned(), p.muted));
        assert_eq!(value_runs("1", Tone::Num, &p), [("1".to_owned(), p.v_num)]);
        assert_eq!(value_runs("true", Tone::Bool, &p)[0].1, p.v_bool);
        assert_eq!(value_runs("null", Tone::Null, &p)[0].1, p.v_null);

        let id = Node::Int { v: 1 };
        assert_eq!(cell_color(&id, true, &p), p.muted);
        assert_eq!(cell_color(&id, false, &p), p.v_num);
        let name = Node::String {
            v: "User 1".into(),
            len: 6,
            truncated: false,
        };
        assert_eq!(cell_color(&name, false, &p), p.fg);
    }

    #[test]
    fn columns_past_the_edge_are_counted() {
        let widths = [px(100.), px(100.), px(100.)];
        assert_eq!(columns_beyond(&widths, px(250.), px(0.)), 1);
        assert_eq!(columns_beyond(&widths, px(150.), px(0.)), 2);
        assert_eq!(columns_beyond(&widths, px(150.), px(150.)), 0);
    }
}
