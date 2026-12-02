use crate::plain;
use crate::run_state::{RunRecord, Status, chip_label, chip_text, format_duration, is_truncated};
use crate::theme::{self, Palette};
use crate::views::tab::{Layout, Tab};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub const RUN_STRIP_ID: &str = "run-strip";
pub const CODE_DIFFERS_ID: &str = "code-differs-banner";
pub const VIEWING_ID: &str = "viewing-banner";
pub const RESTORE_CODE_ID: &str = "restore-code";
pub const BACK_TO_LATEST_ID: &str = "back-to-latest";
pub const STALE_ID: &str = "stale-banner";
pub const TRUNCATED_NOTE_ID: &str = "truncated-note";
/// Chips shown when the results are stacked under the editor.
pub const NARROW_CHIPS: usize = 3;
const PINNED_LINES: usize = 12;

pub fn run_chip_id(number: u32) -> ElementId {
    ElementId::Name(format!("run-chip-{number}").into())
}

pub fn pinned_run_id(number: u32) -> ElementId {
    ElementId::Name(format!("pinned-run-{number}").into())
}

pub fn unpin_id(number: u32) -> ElementId {
    ElementId::Name(format!("unpin-{number}").into())
}

/// Spinners animate forever, which keeps headless tests from parking.
fn spinner() -> AnyElement {
    if cfg!(test) {
        theme::icon(IconName::LoaderCircle, px(12.)).into_any_element()
    } else {
        Spinner::new().with_size(px(12.)).into_any_element()
    }
}

/// "Runs #3 10 rows 72 ms #2 …", newest first.
pub fn strip(tab: &Tab, cx: &mut Context<Tab>) -> Option<AnyElement> {
    if tab.runs.is_empty() {
        return None;
    }
    let tokens = theme::tokens(cx);
    let limit = match tab.layout {
        Layout::Stacked => NARROW_CHIPS,
        Layout::Side => usize::MAX,
    };
    let chips: Vec<AnyElement> = tab
        .runs
        .iter()
        .rev()
        .take(limit)
        .filter_map(|record| chip(tab, record, &tokens, cx))
        .collect();
    Some(
        div()
            .id(RUN_STRIP_ID)
            .h_flex()
            .flex_none()
            .h(px(40.))
            .gap_1()
            .px_2()
            .overflow_x_scroll()
            .border_b_1()
            .border_color(tokens.border)
            .text_size(theme::META_TEXT)
            .child(
                div()
                    .flex_none()
                    .pr_1()
                    .text_color(tokens.muted)
                    .child("Runs"),
            )
            .children(chips)
            .into_any_element(),
    )
}

fn chip(
    tab: &Tab,
    record: &RunRecord,
    tokens: &Palette,
    cx: &mut Context<Tab>,
) -> Option<AnyElement> {
    let state = tab.state_of(record.number)?;
    let number = record.number;
    let label = chip_label(state);
    let failed = label == "error";
    let time = state
        .summary
        .as_ref()
        .filter(|s| !s.timings.total.is_zero())
        .map(|s| format_duration(s.timings.total));
    let cold = state.warm == Some(false) && state.status == Status::Finished;
    let current = tab.shown == Some(number);
    Some(
        div()
            .id(run_chip_id(number))
            .test_support()
            .aria_label(chip_text(number, state))
            .h_flex()
            .flex_none()
            .gap_1p5()
            .h(px(24.))
            .px_2()
            .rounded(theme::RADIUS)
            .cursor_pointer()
            .when(current, |s| s.bg(tokens.surface_3))
            .hover(|s| s.bg(tokens.surface_2))
            .when(record.pinned.is_some(), |s| {
                s.child(
                    div()
                        .text_color(tokens.muted)
                        .child(theme::icon(IconName::Pin, px(12.))),
                )
            })
            .child(
                div()
                    .font_semibold()
                    .text_color(tokens.fg)
                    .child(format!("#{number}")),
            )
            .when(state.is_running(), |s| s.child(spinner()))
            .child(
                div()
                    .text_color(if failed { tokens.danger } else { tokens.muted })
                    .child(label),
            )
            .children(time.map(|t| div().text_color(tokens.muted).child(t)))
            .when(cold, |s| {
                s.child(div().text_color(tokens.subtle).child("cold"))
            })
            .on_click(cx.listener(move |tab, _, _, cx| tab.show_run(number, cx)))
            .into_any_element(),
    )
}

/// The banner over an older run, or the note while the newest run hasn't sent output.
pub fn banner(tab: &Tab, cx: &mut Context<Tab>) -> Option<AnyElement> {
    let tokens = theme::tokens(cx);
    if let Some((shown, latest)) = tab.stale() {
        let text = format!("Showing run #{shown} until run #{latest} sends output");
        return Some(
            bar(STALE_ID, text.clone(), &tokens)
                .child(div().text_color(tokens.muted).child(text))
                .into_any_element(),
        );
    }
    let number = tab.viewing?;
    let record = tab.record(number)?;
    let differs = record.code != tab.code(cx);
    let id = if differs { CODE_DIFFERS_ID } else { VIEWING_ID };
    let label = if differs {
        format!("Viewing run #{number} · Code differs from the editor")
    } else {
        format!("Viewing run #{number}")
    };
    Some(
        bar(id, label, &tokens)
            .child(
                div()
                    .text_color(tokens.muted)
                    .child(theme::icon(IconName::Clock, theme::ICON)),
            )
            .child(
                div()
                    .text_color(tokens.fg)
                    .child(format!("Viewing run #{number}")),
            )
            .when(differs, |s| {
                s.child(
                    div()
                        .text_color(tokens.muted)
                        .child("Code differs from the editor"),
                )
            })
            .child(div().flex_1())
            .when(differs, |s| {
                s.child(
                    Button::new(RESTORE_CODE_ID)
                        .outline()
                        .xsmall()
                        .icon(IconName::Undo2)
                        .label("Restore code")
                        .on_click(cx.listener(|tab, _, window, cx| tab.restore_code(window, cx))),
                )
            })
            .child(
                Button::new(BACK_TO_LATEST_ID)
                    .ghost()
                    .xsmall()
                    .label("Back to latest")
                    .on_click(cx.listener(|tab, _, _, cx| tab.back_to_latest(cx))),
            )
            .into_any_element(),
    )
}

fn bar(
    id: &'static str,
    label: String,
    tokens: &Palette,
) -> impl ParentElement + IntoElement + FluentBuilder + Styled + use<> {
    div()
        .id(id)
        .test_support()
        .aria_label(label)
        .h_flex()
        .flex_none()
        .gap_2()
        .h(px(36.))
        .px_3()
        .border_b_1()
        .border_color(tokens.border)
        .bg(tokens.surface)
        .text_size(theme::META_TEXT)
}

pub fn pinned_count(tab: &Tab) -> usize {
    tab.runs
        .iter()
        .filter(|r| {
            tab.shown != Some(r.number) && r.pinned.is_some_and(|c| c < r.state.cards.len())
        })
        .count()
}

/// "Pinned run #5 User::count()" cards for pinned runs other than the one shown.
pub fn pinned_cards(tab: &Tab, cx: &mut Context<Tab>) -> Vec<AnyElement> {
    tab.runs
        .iter()
        .filter(|r| tab.shown != Some(r.number))
        .filter_map(|r| pinned_card(r, cx))
        .collect()
}

fn pinned_card(record: &RunRecord, cx: &mut Context<Tab>) -> Option<AnyElement> {
    let card = record.state.cards.get(record.pinned?)?;
    let tokens = theme::tokens(cx);
    let number = record.number;
    let text = plain::value(&card.value.without_hidden());
    let title = format!("Pinned run #{number}");
    let truncated = record.truncated || is_truncated(&card.value);
    let mut label = format!("{title} {}: {text}", record.first_line());
    label.truncate(label.floor_char_boundary(300));
    let lines: Vec<&str> = text.lines().collect();
    let more = lines.len().saturating_sub(PINNED_LINES);
    let mono = cx.theme().mono_font_family.clone();
    let size = cx.theme().mono_font_size;
    Some(
        div()
            .id(pinned_run_id(number))
            .test_support()
            .aria_label(label)
            .v_flex()
            .flex_none()
            .overflow_hidden()
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(tokens.border)
            .child(
                div()
                    .h_flex()
                    .h(theme::PANE_HEADER)
                    .gap_2()
                    .px_2()
                    .bg(tokens.surface_2)
                    .border_b_1()
                    .border_color(tokens.border)
                    .text_size(theme::META_TEXT)
                    .child(
                        div()
                            .text_color(tokens.muted)
                            .child(theme::icon(IconName::Pin, theme::ICON)),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("pinned-title-{number}").into()))
                            .flex_none()
                            .font_semibold()
                            .text_color(tokens.fg)
                            .cursor_pointer()
                            .child(title)
                            .on_click(cx.listener(move |tab, _, _, cx| tab.show_run(number, cx))),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(mono.clone())
                            .text_color(tokens.muted)
                            .child(record.first_line().to_owned()),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new(unpin_id(number))
                            .ghost()
                            .xsmall()
                            .icon(theme::icon(IconName::Pin, theme::ICON))
                            .tooltip("Unpin")
                            .on_click(cx.listener(move |tab, _, _, cx| tab.unpin(number, cx))),
                    ),
            )
            .when(truncated, |s| {
                s.child(
                    div()
                        .id(TRUNCATED_NOTE_ID)
                        .test_support()
                        .aria_label("truncated")
                        .h_flex()
                        .gap_2()
                        .px_3()
                        .py_1()
                        .text_size(theme::META_TEXT)
                        .text_color(tokens.muted)
                        .child(theme::icon(IconName::Info, theme::ICON))
                        .child("Truncated: some values were cut short"),
                )
            })
            .child(
                div()
                    .p_2()
                    .font_family(mono)
                    .text_size(size)
                    .children(
                        lines
                            .iter()
                            .take(PINNED_LINES)
                            .map(|line| div().min_h(px(16.)).child(line.replace(' ', "\u{a0}"))),
                    )
                    .when(more > 0, |s| {
                        s.child(
                            div()
                                .text_color(tokens.muted)
                                .child(format!("{more} more lines")),
                        )
                    }),
            )
            .into_any_element(),
    )
}
