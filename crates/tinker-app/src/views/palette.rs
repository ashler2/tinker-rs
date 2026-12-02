use crate::history::{HistoryRow, now_ms};
use crate::palette::{self, Entry, Group, Target};
use crate::views::workspace::{Workspace, path_label};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::Path;
use tinker_core::runtime::TargetSpec;
use tinker_core::transport::ConnectionKind;

pub const PALETTE_ID: &str = "palette";
pub const PALETTE_EMPTY_ID: &str = "palette-empty";
const SHOWN: usize = 50;

pub fn palette_row_id(index: usize) -> ElementId {
    ElementId::Name(format!("palette-row-{index}").into())
}

pub struct PaletteState {
    pub input: Entity<InputState>,
    pub entries: Vec<Entry>,
    /// Indexes into `entries` for the current query, best first.
    pub matches: Vec<usize>,
    pub selected: usize,
    scroll: ScrollHandle,
    _changes: Subscription,
}

impl Workspace {
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
        } else {
            self.open_palette(window, cx);
        }
    }

    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_lists(cx);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Type a command, # snippet, / project, @ connection, ! history")
        });
        let changes = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter_palette(cx);
            }
        });
        let focus = input.read(cx).focus_handle(cx);
        let entries = self.palette_entries(cx);
        let matches = palette::search(&entries, "");
        self.palette = Some(PaletteState {
            input,
            entries,
            matches,
            selected: 0,
            scroll: ScrollHandle::new(),
            _changes: changes,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn palette_entries(&self, cx: &App) -> Vec<Entry> {
        let mut entries: Vec<Entry> = crate::keymap::COMMANDS
            .iter()
            .filter(|c| c.name != "command_palette")
            .map(|c| {
                Entry::new(Group::Commands, c.label, Target::Command(c.name))
                    .hint(crate::app::shortcut(c.name, cx))
            })
            .collect();
        for (index, snippet) in self.snippets.iter().enumerate() {
            entries.push(
                Entry::new(Group::Snippets, &snippet.label, Target::Snippet(index))
                    .detail(snippet.description.clone().unwrap_or_default()),
            );
        }
        entries.push(
            Entry::new(Group::Projects, "Sandbox", Target::Sandbox).detail("Plain PHP, no project"),
        );
        for recent in &self.recent {
            let name = Path::new(&recent.path)
                .file_name()
                .map_or_else(|| recent.path.clone(), |n| n.to_string_lossy().into_owned());
            entries.push(
                Entry::new(Group::Projects, name, Target::Project(recent.path.clone()))
                    .detail(path_label(&recent.path)),
            );
        }
        entries.push(Entry::new(Group::Connections, "Local", Target::Local).detail("This machine"));
        for (index, connection) in self.connections.iter().enumerate() {
            let detail = match &connection.kind {
                ConnectionKind::Docker { container, .. } => format!("Docker · {container}"),
                ConnectionKind::Ssh { host, .. } => format!("SSH · {host}"),
                ConnectionKind::Local => "Local".into(),
            };
            entries.push(
                Entry::new(
                    Group::Connections,
                    &connection.name,
                    Target::Connection(index),
                )
                .detail(detail),
            );
        }
        let now = now_ms();
        for (index, entry) in self.history.iter().enumerate() {
            let row = HistoryRow::new(entry, now);
            entries.push(
                Entry::new(Group::History, row.summary, Target::History(index))
                    .detail(format!("{} · {} · {}", row.status, row.duration, row.when)),
            );
        }
        entries
    }

    fn filter_palette(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.palette else {
            return;
        };
        let query = state.input.read(cx).value().to_string();
        state.matches = palette::search(&state.entries, &query);
        state.selected = 0;
        state.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn move_palette(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(state) = &mut self.palette else {
            return;
        };
        let len = state.matches.len().min(SHOWN) as isize;
        if len == 0 {
            return;
        }
        state.selected = (state.selected as isize + step).rem_euclid(len) as usize;
        state.scroll.scroll_to_item(state.selected);
        cx.notify();
    }

    /// Runs the palette row `index`; `new_tab` (Cmd/Ctrl) opens projects, snippets, connections
    /// and history in a new tab.
    pub fn confirm_palette(
        &mut self,
        index: usize,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.palette.as_ref().and_then(|state| {
            let entry = state.matches.get(index)?;
            Some(state.entries[*entry].target.clone())
        }) else {
            return;
        };
        self.close_palette(window, cx);
        match target {
            Target::Command(name) => {
                if let Some(command) = crate::keymap::command(name) {
                    window.dispatch_action((command.action)(), cx);
                }
            }
            Target::Snippet(index) if new_tab => {
                if let Some(code) = self.snippet_code(index) {
                    let spec = self.active_tab().read(cx).spec.clone();
                    self.add_tab(spec, &format!("<?php\n\n{code}"), window, cx);
                }
            }
            Target::Snippet(index) => self.insert_snippet(index, window, cx),
            Target::Sandbox => self.open_spec(TargetSpec::sandbox(), new_tab, window, cx),
            Target::Project(path) => self.open_project(Path::new(&path), new_tab, window, cx),
            Target::Local if new_tab => self.open_spec(TargetSpec::sandbox(), true, window, cx),
            Target::Local => self.use_connection(None, window, cx),
            Target::Connection(index) if new_tab => {
                if let Some(connection) = self.connections.get(index) {
                    let spec = TargetSpec::connection(connection.clone());
                    self.open_spec(spec, true, window, cx);
                }
            }
            Target::Connection(index) => self.use_connection(Some(index), window, cx),
            Target::History(index) => self.load_history(index, new_tab, window, cx),
        }
    }

    pub fn render_palette(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.palette.as_ref()?;
        let theme = cx.theme();
        let mut list = div()
            .id("palette-list")
            .track_scroll(&state.scroll)
            .v_flex()
            .max_h(px(360.))
            .overflow_y_scroll()
            .p_1();
        if state.matches.is_empty() {
            list = list.child(
                div()
                    .id(PALETTE_EMPTY_ID)
                    .test_support()
                    .aria_label("No matches")
                    .p_2()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(
                        "No matches. Prefixes: # snippets, / projects, @ connections, ! history.",
                    )
                    .into_any_element(),
            );
        }
        for (row, &entry) in state.matches.iter().take(SHOWN).enumerate() {
            let entry = &state.entries[entry];
            let selected = row == state.selected;
            let tag = (entry.group != Group::Commands).then(|| entry.group.title());
            list = list.child(
                div()
                    .id(palette_row_id(row))
                    .h_flex()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(selected, |s| s.bg(theme.accent))
                    .hover(|s| s.bg(theme.secondary_hover))
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(entry.label.clone()))
                            .when_some(entry.detail.clone(), |s, detail| {
                                s.child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(theme.muted_foreground)
                                        .child(detail),
                                )
                            }),
                    )
                    .when_some(tag, |s, tag| {
                        s.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(tag),
                        )
                    })
                    .when_some(entry.hint.clone(), |s, hint| {
                        s.child(
                            div()
                                .px_1()
                                .rounded_sm()
                                .text_xs()
                                .bg(theme.secondary)
                                .text_color(theme.secondary_foreground)
                                .child(hint),
                        )
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        let new_tab = event.modifiers().secondary(cx);
                        this.confirm_palette(row, new_tab, window, cx)
                    }))
                    .test_support()
                    .aria_label(entry.label.clone())
                    .into_any_element(),
            );
        }

        let dialog = div()
            .id(PALETTE_ID)
            .key_context("Palette")
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.move_palette(-1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.move_palette(1, cx);
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.close_palette(window, cx);
            }))
            .capture_action(cx.listener(|this, action: &Enter, window, cx| {
                cx.stop_propagation();
                let selected = this.palette.as_ref().map_or(0, |s| s.selected);
                this.confirm_palette(selected, action.secondary, window, cx);
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(580.))
            .max_w(relative(0.9))
            .v_flex()
            .gap_1()
            .p_2()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_lg()
            .child(Input::new(&state.input))
            .child(list);

        Some(
            div()
                .id("palette-overlay")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .h_flex()
                .justify_center()
                .items_start()
                .pt(px(72.))
                .bg(theme.overlay)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_palette(window, cx)),
                )
                .child(dialog)
                .into_any_element(),
        )
    }
}
