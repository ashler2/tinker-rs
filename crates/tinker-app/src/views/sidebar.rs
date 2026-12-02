//! The 240 px sidebar: search, this target's history (starrable) and snippets.

use crate::history::{HistoryRow, now_ms};
use crate::theme::{self, Palette};
use crate::views::panels::row_id;
use crate::views::workspace::Workspace;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Sizable, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use tinker_core::snippets::SnippetScope;
use tinker_core::transport::Environment;

pub const SIDEBAR_ID: &str = "sidebar";
pub const SIDEBAR_TOGGLE_ID: &str = "sidebar-toggle";
pub const SIDEBAR_SEARCH_ID: &str = "sidebar-search";
pub const SNIPPET_SAVE_GLOBAL_ID: &str = "snippet-save-global";
pub const SNIPPET_SAVE_PROJECT_ID: &str = "snippet-save-project";
pub const SIDEBAR_NOTICE_ID: &str = "sidebar-notice";
const WIDTH: Pixels = px(240.);

/// Whether `text` contains every word of `query`, ignoring case.
pub fn matches(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

impl Workspace {
    pub fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar = !self.sidebar;
        if self.sidebar {
            self.refresh_lists(cx);
        } else {
            self.focus_editor(window, cx);
        }
        cx.notify();
    }

    /// Opens the sidebar with its search focused (⇧⌘H, ⇧⌘S).
    pub fn search_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar = true;
        self.refresh_lists(cx);
        let focus = self.sidebar_search.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Opens the sidebar with the snippet label focused (⌘S).
    pub fn start_snippet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar = true;
        self.refresh_lists(cx);
        let label = self
            .snippet_label
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    gpui_kit::component::input::InputState::new(window, cx)
                        .placeholder("Snippet label")
                })
            })
            .clone();
        let focus = label.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Stars or unstars history entry `index` of the active target.
    pub fn toggle_star(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.history.get(index) else {
            return;
        };
        let key = crate::views::workspace::history_key(self.active_tab().read(cx));
        let storage = self.runtime.storage();
        if let Err(error) = storage.set_history_starred(key.as_deref(), entry.time, !entry.starred)
        {
            self.notice = Some(format!("Could not save the star: {error}"));
        }
        self.refresh_lists(cx);
    }

    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = theme::tokens(cx);
        let query = self.sidebar_search.read(cx).value().to_string();
        let tab = self.active_tab().read(cx);
        let scope = if tab.spec.connection.is_local() && tab.spec.project.is_none() {
            "sandbox"
        } else {
            "this project"
        };
        let has_project = tab.spec.connection.is_local() && tab.spec.project.is_some();

        let now = now_ms();
        let mut history = Vec::new();
        for (index, entry) in self.history.iter().enumerate() {
            if matches(&entry.code, &query) {
                history.push(self.history_row(index, &HistoryRow::new(entry, now), &tokens, cx));
            }
        }
        let snippets: Vec<AnyElement> = self
            .snippets
            .iter()
            .enumerate()
            .filter(|(_, s)| matches(&s.label, &query))
            .map(|(index, snippet)| {
                let scope = match snippet.scope {
                    SnippetScope::Global => "global",
                    SnippetScope::Project => "project",
                };
                div()
                    .id(row_id("snippet", index))
                    .test_support()
                    .aria_label(snippet.label.clone())
                    .h_flex()
                    .h(px(28.))
                    .mx_1()
                    .px_2()
                    .gap_2()
                    .rounded(theme::RADIUS)
                    .cursor_pointer()
                    .hover(|s| s.bg(tokens.surface_3))
                    .child(
                        div()
                            .text_color(tokens.muted)
                            .child(theme::icon(IconName::Bookmark, theme::ICON)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(snippet.label.clone()),
                    )
                    .child(div().text_color(tokens.muted).child(scope))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.insert_snippet(index, window, cx)
                    }))
                    .into_any_element()
            })
            .collect();

        let empty = |text: &str| {
            div()
                .px_3()
                .py_1()
                .text_color(tokens.muted)
                .child(text.to_owned())
        };
        let mut list = div()
            .id("sidebar-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .v_flex()
            .pb_2()
            .child(group_header("History", scope.to_owned(), &tokens));
        list = if history.is_empty() {
            list.child(empty(if query.is_empty() {
                "Runs show up here."
            } else {
                "No matching runs."
            }))
        } else {
            list.children(history)
        };
        list = list.child(group_header(
            "Snippets",
            self.snippets.len().to_string(),
            &tokens,
        ));
        list = if snippets.is_empty() {
            list.child(empty("No snippets."))
        } else {
            list.children(snippets)
        };
        if let Some(label) = &self.snippet_label {
            let mut buttons = div().h_flex().gap_1().child(
                Button::new(SNIPPET_SAVE_GLOBAL_ID)
                    .small()
                    .label("Save global")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_snippet(SnippetScope::Global, window, cx)
                    })),
            );
            if has_project {
                buttons = buttons.child(
                    Button::new(SNIPPET_SAVE_PROJECT_ID)
                        .small()
                        .label("Save to project")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_snippet(SnippetScope::Project, window, cx)
                        })),
                );
            }
            list = list.child(
                div()
                    .v_flex()
                    .gap_1()
                    .px_3()
                    .pt_2()
                    .child(
                        div()
                            .text_color(tokens.muted)
                            .child("Save the editor's code"),
                    )
                    .child(Input::new(label).small())
                    .child(buttons),
            );
        }
        if let Some(notice) = &self.notice {
            list = list.child(
                div()
                    .id(SIDEBAR_NOTICE_ID)
                    .test_support()
                    .aria_label(notice.clone())
                    .px_3()
                    .pt_1()
                    .text_color(tokens.muted)
                    .child(notice.clone())
                    .into_any_element(),
            );
        }

        div()
            .id(SIDEBAR_ID)
            .test_support()
            .v_flex()
            .w(WIDTH)
            .flex_none()
            .h_full()
            .bg(tokens.surface)
            .border_r_1()
            .border_color(tokens.border)
            .text_size(theme::META_TEXT)
            .child(
                div().id(SIDEBAR_SEARCH_ID).test_support().p_2().child(
                    Input::new(&self.sidebar_search)
                        .small()
                        .prefix(theme::icon(IconName::Search, theme::ICON))
                        .cleanable(true),
                ),
            )
            .child(list)
            .into_any_element()
    }

    fn history_row(
        &self,
        index: usize,
        row: &HistoryRow,
        tokens: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entry = &self.history[index];
        let starred = entry.starred;
        let prod = entry.env == Some(Environment::Production);
        let star = div()
            .id(row_id("history-star", index))
            .test_support()
            .aria_label(if starred { "Unstar" } else { "Star" })
            .ml_auto()
            .p_0p5()
            .rounded(px(4.))
            .text_color(if starred { tokens.warn } else { tokens.subtle })
            .hover(|s| s.bg(tokens.surface_3))
            .child(theme::icon(IconName::Star, theme::ICON))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.toggle_star(index, cx);
            }))
            .into_any_element();
        let mut details = div()
            .h_flex()
            .gap_3()
            .text_color(tokens.muted)
            .child(row.when.clone());
        details = if row.ok {
            details.child(row.duration.clone())
        } else {
            details.child(div().text_color(tokens.danger).child(row.status))
        };
        details = details
            .when(prod, |s| {
                s.child(
                    div()
                        .px_2()
                        .rounded(px(4.))
                        .bg(tokens.prod_bg)
                        .text_color(tokens.prod)
                        .font_semibold()
                        .child("PROD"),
                )
            })
            .children(entry.connection.clone().map(|c| div().truncate().child(c)))
            .child(star);
        div()
            .id(row_id("history", index))
            .test_support()
            .aria_label(row.label())
            .v_flex()
            .gap_0p5()
            .mx_1()
            .px_2()
            .py_1p5()
            .rounded(theme::RADIUS)
            .cursor_pointer()
            .hover(|s| s.bg(tokens.surface_3))
            .child(
                div()
                    .font_family(
                        gpui_kit::component::ActiveTheme::theme(&**cx)
                            .mono_font_family
                            .clone(),
                    )
                    .truncate()
                    .child(row.summary.clone()),
            )
            .child(details)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let new_tab = event.modifiers().secondary(cx);
                this.load_history(index, new_tab, window, cx)
            }))
            .into_any_element()
    }
}

fn group_header(title: &str, meta: String, tokens: &Palette) -> Div {
    div()
        .h_flex()
        .h(px(32.))
        .gap_2()
        .pl_3()
        .pr_2()
        .font_medium()
        .text_color(tokens.muted)
        .child(title.to_owned())
        .child(div().flex_1())
        .child(div().font_normal().child(meta))
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn search_matches_every_word() {
        assert!(matches("User::where('email', 'a')", "user EMAIL"));
        assert!(!matches("User::count()", "user email"));
        assert!(matches("anything", ""));
    }
}
