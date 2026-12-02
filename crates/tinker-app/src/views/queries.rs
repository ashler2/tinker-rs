//! The Queries tab (B): summary, Grouped / In order, N+1 groups, slow and write rows.

use crate::run_state::format_ms;
use crate::theme::{self, Palette};
use crate::views::tab::Tab;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashSet;
use tinker_core::protocol::Query;
use tinker_core::queries::{Analysis, QueryGroup, QueryItem, QueryRow, analyse};

pub const QUERIES_SUMMARY_ID: &str = "queries-summary";
pub const QUERIES_BADGE_ID: &str = "queries-badge";
pub const GROUPED_ID: &str = "queries-grouped";
pub const IN_ORDER_ID: &str = "queries-in-order";
/// Children a group shows before "Show N more".
const GROUP_PREVIEW: usize = 3;

fn indexed(name: &str, index: usize) -> ElementId {
    ElementId::Name(format!("{name}-{index}").into())
}

pub fn query_id(index: usize) -> ElementId {
    indexed("query", index)
}

/// A query row's SQL text, which wraps rather than truncating.
pub fn query_sql_id(index: usize) -> ElementId {
    indexed("query-sql", index)
}

pub fn query_slow_id(index: usize) -> ElementId {
    indexed("query-slow", index)
}

pub fn query_write_id(index: usize) -> ElementId {
    indexed("query-write", index)
}

pub fn query_line_id(index: usize) -> ElementId {
    indexed("query-line", index)
}

pub fn group_id(index: usize) -> ElementId {
    indexed("query-group", index)
}

pub fn group_more_id(index: usize) -> ElementId {
    indexed("query-group-more", index)
}

pub fn group_hint_id(index: usize) -> ElementId {
    indexed("query-hint", index)
}

/// The `slow_query_ms` setting, kept in sync by the workspace.
pub struct SlowQueryMs(pub f64);

impl Global for SlowQueryMs {}

/// Queries tab state shared by all tabs: the view mode, and groups opened past their preview.
#[derive(Default)]
pub struct QueriesUi {
    pub in_order: bool,
    open_groups: HashSet<(EntityId, String)>,
}

impl Global for QueriesUi {}

fn group_key(group: &QueryGroup) -> String {
    format!("{}@{:?}", group.fingerprint, group.line)
}

pub fn analysis(queries: &[Query], cx: &App) -> Analysis {
    let slow = cx.try_global::<SlowQueryMs>().map_or(100.0, |s| s.0);
    analyse(queries, slow)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Neutral,
    Warn,
    Danger,
}

/// Red once a write ran, amber for a repeat or a slow query.
pub fn badge_tone(analysis: &Analysis) -> BadgeTone {
    if analysis.writes > 0 {
        BadgeTone::Danger
    } else if analysis.repeated > 0 || analysis.any_slow() {
        BadgeTone::Warn
    } else {
        BadgeTone::Neutral
    }
}

/// The Queries count badge for the results header.
pub fn badge(tab: &Tab, tokens: &Palette, cx: &App) -> Option<(String, Option<Hsla>)> {
    if tab.run.queries.is_empty() {
        return None;
    }
    let tone = match badge_tone(&analysis(&tab.run.queries, cx)) {
        BadgeTone::Neutral => None,
        BadgeTone::Warn => Some(tokens.warn),
        BadgeTone::Danger => Some(tokens.danger),
    };
    Some((tab.run.queries.len().to_string(), tone))
}

/// The badge's tone as a word, for tests and screen readers.
pub fn badge_marker(tab: &Tab, cx: &App) -> Option<AnyElement> {
    if tab.run.queries.is_empty() {
        return None;
    }
    let word = match badge_tone(&analysis(&tab.run.queries, cx)) {
        BadgeTone::Neutral => "neutral",
        BadgeTone::Warn => "warn",
        BadgeTone::Danger => "danger",
    };
    Some(
        div()
            .id(QUERIES_BADGE_ID)
            .test_support()
            .aria_label(word)
            .absolute()
            .size_0()
            .into_any_element(),
    )
}

/// "13 queries 10.6 ms total slowest 6.4 ms 1 repeated 1 write".
pub fn summary(analysis: &Analysis) -> Vec<String> {
    let count = analysis.count();
    let mut parts = vec![
        format!("{count} {}", if count == 1 { "query" } else { "queries" }),
        format!("{} total", format_ms(analysis.total_ms)),
        format!("slowest {}", format_ms(analysis.slowest_ms)),
    ];
    if analysis.repeated > 0 {
        parts.push(format!("{} repeated", analysis.repeated));
    }
    if analysis.writes > 0 {
        let noun = if analysis.writes == 1 {
            "write"
        } else {
            "writes"
        };
        parts.push(format!("{} {noun}", analysis.writes));
    }
    parts
}

/// One line on how to collapse a repeated query.
pub fn fix_hint(group: &QueryGroup) -> String {
    let line = group
        .line
        .map_or_else(String::new, |line| format!(" from line {line}"));
    let fix = if group.fingerprint.contains("count(") {
        "One whereIn(…)->groupBy(…) query returns the same counts."
    } else {
        "Load the rows once with whereIn(…) or eager loading (with(…)) instead of once per item."
    };
    format!("The same query ran {} times{line}. {fix}", group.count())
}

pub fn section(tab: &Tab, cx: &mut Context<Tab>) -> AnyElement {
    let run = &tab.run;
    if run.queries.is_empty() {
        return div()
            .p_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("No queries.")
            .into_any_element();
    }
    let tokens = theme::tokens(cx);
    let analysis = analysis(&run.queries, cx);
    let tab_id = cx.entity_id();
    let ui = cx.default_global::<QueriesUi>();
    let in_order = ui.in_order;
    let open: HashSet<String> = ui
        .open_groups
        .iter()
        .filter(|(id, _)| *id == tab_id)
        .map(|(_, key)| key.clone())
        .collect();

    let mut list = div().v_flex().gap_px();
    if in_order {
        for item in analysis.in_order() {
            list = list.child(query_row(item, false, &tokens, cx));
        }
    } else {
        let mut groups = 0;
        for row in &analysis.rows {
            match row {
                QueryRow::Single(item) => list = list.child(query_row(item, false, &tokens, cx)),
                QueryRow::Group(group) => {
                    let opened = open.contains(&group_key(group));
                    list = list.child(group_rows(groups, group, opened, &tokens, cx));
                    groups += 1;
                }
            }
        }
    }
    div()
        .v_flex()
        .gap_2()
        .child(summary_line(&analysis, in_order, &tokens, cx))
        .child(list)
        .into_any_element()
}

fn summary_line(
    analysis: &Analysis,
    in_order: bool,
    tokens: &Palette,
    cx: &mut Context<Tab>,
) -> AnyElement {
    let parts = summary(analysis);
    let label = parts.join(" ");
    let slow = analysis.any_slow();
    let mut line = div()
        .id(QUERIES_SUMMARY_ID)
        .test_support()
        .aria_label(label)
        .h_flex()
        .flex_wrap()
        .gap_3()
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted);
    for (i, part) in parts.into_iter().enumerate() {
        let color = match i {
            0 => tokens.fg,
            2 if slow => tokens.warn,
            3 if analysis.repeated > 0 => tokens.warn,
            _ if part.ends_with("write") || part.ends_with("writes") => tokens.danger,
            _ => tokens.muted,
        };
        line = line.child(
            div()
                .text_color(color)
                .when(i == 0, |s| s.font_semibold())
                .child(part),
        );
    }
    line.child(div().flex_1())
        .child(
            div()
                .h_flex()
                .p(px(2.))
                .gap_px()
                .rounded(theme::RADIUS)
                .bg(tokens.surface_2)
                .child(mode_button(
                    GROUPED_ID, "Grouped", !in_order, false, tokens, cx,
                ))
                .child(mode_button(
                    IN_ORDER_ID,
                    "In order",
                    in_order,
                    true,
                    tokens,
                    cx,
                )),
        )
        .into_any_element()
}

fn mode_button(
    id: &'static str,
    label: &'static str,
    selected: bool,
    in_order: bool,
    tokens: &Palette,
    cx: &mut Context<Tab>,
) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .aria_label(if selected {
            format!("{label} selected")
        } else {
            label.to_owned()
        })
        .h_flex()
        .gap_1()
        .px_2()
        .h(px(22.))
        .rounded(px(4.))
        .cursor_pointer()
        .text_color(if selected { tokens.fg } else { tokens.muted })
        .when(selected, |s| s.bg(tokens.surface_3))
        .when(!in_order, |s| {
            s.child(theme::icon(IconName::Layers, px(12.)))
        })
        .child(label)
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.default_global::<QueriesUi>().in_order = in_order;
            cx.notify();
        }))
        .into_any_element()
}

fn query_sql(query: &Query) -> String {
    let sql = query.raw_sql.clone().unwrap_or_else(|| query.sql.clone());
    if query.raw_sql.is_some() || query.bindings.is_empty() {
        return sql;
    }
    let bindings = query
        .bindings
        .iter()
        .map(crate::plain::value)
        .collect::<Vec<_>>()
        .join(", ");
    format!("{sql}  [{bindings}]")
}

fn small_badge(text: &str, color: Hsla) -> Div {
    div()
        .flex_none()
        .px_2()
        .rounded(px(4.))
        .bg(color.opacity(0.13))
        .text_color(color)
        .text_size(theme::META_TEXT)
        .child(text.to_owned())
}

fn line_link(id: ElementId, line: u32, tokens: &Palette, cx: &mut Context<Tab>) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .aria_label(format!("line {line}"))
        .flex_none()
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .cursor_pointer()
        .hover(|s| s.text_color(tokens.fg))
        .child(format!("line {line}"))
        .on_click(cx.listener(move |tab, _, window, cx| {
            tab.go_to_line(line, window, cx);
            let focus = tab.editor.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }))
        .into_any_element()
}

/// A query row: amber edge + bold time when slow, red edge + `danger-bg` + "write" on writes.
fn query_row(item: &QueryItem, child: bool, tokens: &Palette, cx: &mut Context<Tab>) -> AnyElement {
    let index = item.index;
    let sql = query_sql(&item.query);
    let edge = if item.write {
        Some(tokens.danger)
    } else if item.slow {
        Some(tokens.warn)
    } else {
        None
    };
    let copy = sql.clone();
    div()
        .id(query_id(index))
        .test_support()
        .aria_label(sql.clone())
        .group("query-row")
        .h_flex()
        .items_start()
        .gap_2()
        .min_h(px(26.))
        .py(px(5.))
        .pr_2()
        .pl(if child { px(28.) } else { px(8.) })
        .border_l_2()
        .border_color(edge.unwrap_or(gpui_kit::transparent_black()))
        .when(item.write, |s| s.bg(tokens.danger_bg))
        .when(item.slow && !item.write, |s| s.bg(tokens.warn_bg))
        .text_size(theme::META_TEXT)
        .child(
            div()
                .w(px(20.))
                .flex_none()
                .text_color(tokens.subtle)
                .child((index + 1).to_string()),
        )
        .child(
            div()
                .id(query_sql_id(index))
                .test_support()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(tokens.fg)
                .child(sql),
        )
        .child(
            div()
                .invisible()
                .group_hover("query-row", |s| s.visible())
                .text_color(tokens.muted)
                .cursor_pointer()
                .child(theme::icon(IconName::Copy, theme::ICON))
                .id(indexed("query-copy", index))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                }),
        )
        .when(item.slow, |s| {
            s.child(
                small_badge("slow", tokens.warn)
                    .id(query_slow_id(index))
                    .test_support()
                    .aria_label("slow")
                    .into_any_element(),
            )
        })
        .when(item.write, |s| {
            s.child(
                small_badge("write", tokens.danger)
                    .id(query_write_id(index))
                    .test_support()
                    .aria_label("write")
                    .into_any_element(),
            )
        })
        .when_some(item.query.line.filter(|_| !child), |s, line| {
            s.child(line_link(query_line_id(index), line, tokens, cx))
        })
        .child(
            div()
                .w(px(64.))
                .flex_none()
                .text_right()
                .text_color(if item.slow { tokens.warn } else { tokens.muted })
                .when(item.slow, |s| s.font_semibold())
                .child(format_ms(item.query.time_ms)),
        )
        .into_any_element()
}

fn group_rows(
    number: usize,
    group: &QueryGroup,
    opened: bool,
    tokens: &Palette,
    cx: &mut Context<Tab>,
) -> AnyElement {
    let count = group.count();
    let label = match group.line {
        Some(line) => format!("×{count} N+1 line {line}"),
        None => format!("×{count} N+1"),
    };
    let write = group.any_write();
    let edge = if write { tokens.danger } else { tokens.warn };
    let sql = group.fingerprint.clone();
    let mut header = div()
        .id(group_id(number))
        .test_support()
        .aria_label(label)
        .h_flex()
        .items_start()
        .gap_2()
        .min_h(px(26.))
        .py(px(5.))
        .pl_2()
        .pr_2()
        .border_l_2()
        .border_color(edge)
        .bg(if write {
            tokens.danger_bg
        } else {
            tokens.warn_bg
        })
        .text_size(theme::META_TEXT)
        .child(
            div()
                .w(px(20.))
                .flex_none()
                .text_color(tokens.muted)
                .child(theme::icon(IconName::ChevronDown, theme::ICON)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(tokens.fg)
                .child(sql),
        )
        .child(small_badge(&format!("×{count}"), tokens.warn));
    if group.n_plus_one {
        header = header.child(small_badge("N+1", tokens.warn));
    }
    if write {
        header = header.child(small_badge("write", tokens.danger));
    }
    if let Some(line) = group.line {
        header = header.child(line_link(
            indexed("query-group-line", number),
            line,
            tokens,
            cx,
        ));
    }
    header = header.child(
        div()
            .w(px(64.))
            .flex_none()
            .text_right()
            .text_color(tokens.muted)
            .child(format_ms(group.total_ms)),
    );

    let shown = if opened {
        count
    } else {
        GROUP_PREVIEW.min(count)
    };
    let mut block = div().v_flex().gap_px().child(header);
    for item in &group.children[..shown] {
        block = block.child(query_row(item, true, tokens, cx));
    }
    if shown < count {
        let key = group_key(group);
        let more = count - shown;
        block = block.child(
            div()
                .id(group_more_id(number))
                .test_support()
                .aria_label(format!("Show {more} more"))
                .h(px(24.))
                .pl(px(56.))
                .h_flex()
                .text_size(theme::META_TEXT)
                .text_color(tokens.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(tokens.fg))
                .child(format!("Show {more} more"))
                .on_click(cx.listener(move |_, _, _, cx| {
                    let id = cx.entity_id();
                    cx.default_global::<QueriesUi>()
                        .open_groups
                        .insert((id, key.clone()));
                    cx.notify();
                }))
                .into_any_element(),
        );
    }
    let hint = fix_hint(group);
    block
        .child(
            div()
                .id(group_hint_id(number))
                .test_support()
                .aria_label(hint.clone())
                .h_flex()
                .items_start()
                .gap_2()
                .px_2()
                .py_1p5()
                .pl(px(28.))
                .text_size(theme::META_TEXT)
                .text_color(tokens.muted)
                .child(
                    div()
                        .pt(px(1.))
                        .text_color(tokens.warn)
                        .child(theme::icon(IconName::TriangleAlert, theme::ICON)),
                )
                .child(div().flex_1().child(hint))
                .into_any_element(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{BadgeTone, badge_tone, fix_hint, summary};
    use tinker_core::protocol::Query;
    use tinker_core::queries::{QueryRow, analyse};

    fn q(sql: &str, time_ms: f64, line: u32) -> Query {
        Query {
            sql: sql.into(),
            raw_sql: None,
            bindings: Vec::new(),
            time_ms,
            connection: None,
            line: Some(line),
        }
    }

    #[test]
    fn summaries_skip_empty_facts() {
        let plain = analyse(&[q("select 1", 2.0, 1)], 100.0);
        assert_eq!(
            summary(&plain),
            ["1 query", "2.0 ms total", "slowest 2.0 ms"]
        );
        assert_eq!(badge_tone(&plain), BadgeTone::Neutral);

        let mut queries = vec![q("select * from users", 6.4, 1)];
        for _ in 0..3 {
            queries.push(q("select count(*) from sessions where user_id = ?", 0.3, 5));
        }
        queries.push(q("update users set name = ?", 0.5, 9));
        let busy = analyse(&queries, 5.0);
        assert_eq!(
            summary(&busy).join(" "),
            "5 queries 7.8 ms total slowest 6.4 ms 1 repeated 1 write"
        );
        assert_eq!(badge_tone(&busy), BadgeTone::Danger);
        assert_eq!(badge_tone(&analyse(&queries[..4], 100.0)), BadgeTone::Warn);
        let QueryRow::Group(group) = &busy.rows[1] else {
            panic!("no group")
        };
        assert!(fix_hint(group).starts_with("The same query ran 3 times from line 5."));
    }
}
