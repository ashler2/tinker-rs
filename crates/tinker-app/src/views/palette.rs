use crate::history::{HistoryRow, now_ms};
use crate::palette::{self, Entry, Group, Target};
use crate::theme::{self, Palette};
use crate::views::workspace::{Workspace, path_label};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::Path;
use tinker_core::runtime::TargetSpec;
use tinker_core::transport::{ConnectionKind, Environment};

pub const PALETTE_ID: &str = "palette";
pub const PALETTE_EMPTY_ID: &str = "palette-empty";
pub const PALETTE_FOOTER_ID: &str = "palette-footer";
pub const PALETTE_SCRIM_ID: &str = "palette-overlay";
const SHOWN: usize = 50;

pub fn palette_row_id(index: usize) -> ElementId {
    ElementId::Name(format!("palette-row-{index}").into())
}

pub fn palette_group_id(group: Group) -> ElementId {
    ElementId::Name(format!("palette-group-{}", group.noun()).into())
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
        let mut entries = Vec::new();
        for command in crate::keymap::COMMANDS
            .iter()
            .filter(|c| c.name != "command_palette")
        {
            entries.push(
                Entry::new(
                    Group::Commands,
                    command.label,
                    Target::Command(command.name),
                )
                .hint(crate::app::shortcut(command.name, cx)),
            );
            if command.name != "run_selection" {
                continue;
            }
            for record in self.active_tab().read(cx).runs.iter().rev() {
                entries.push(
                    Entry::new(
                        Group::Commands,
                        format!(
                            "Re-run #{} {}",
                            record.number,
                            clock_time(record.started_ms)
                        ),
                        Target::Rerun(record.number),
                    )
                    .detail(record.first_line()),
                );
            }
        }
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
                ConnectionKind::Docker { container, .. } => container.clone(),
                ConnectionKind::Ssh { host, .. } => host.clone(),
                ConnectionKind::Local => "This machine".into(),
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
                Entry::new(Group::History, row.summary, Target::History(index)).detail(if row.ok {
                    row.when
                } else {
                    format!("{} {}", row.status, row.when)
                }),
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
        let item = list_item(&state.entries, &state.matches, state.selected);
        state.scroll.scroll_to_item(item);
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
            Target::Rerun(number) => {
                self.active_tab()
                    .clone()
                    .update(cx, |tab, cx| tab.rerun(number, cx));
            }
        }
    }

    pub fn render_palette(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.palette.as_ref()?;
        let tokens = theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        let mut list = div()
            .id("palette-list")
            .track_scroll(&state.scroll)
            .v_flex()
            .max_h(px(400.))
            .overflow_y_scroll()
            .px_1p5()
            .pb_1p5();
        if state.matches.is_empty() {
            list = list.child(
                div()
                    .id(PALETTE_EMPTY_ID)
                    .test_support()
                    .aria_label("No matches")
                    .px_2()
                    .py_3()
                    .text_size(theme::UI_TEXT)
                    .text_color(tokens.muted)
                    .child("No matches.")
                    .into_any_element(),
            );
        }
        let mut group = None;
        for (row, &entry) in state.matches.iter().take(SHOWN).enumerate() {
            let entry = &state.entries[entry];
            if group != Some(entry.group) {
                group = Some(entry.group);
                list = list.child(
                    div()
                        .id(palette_group_id(entry.group))
                        .h(px(28.))
                        .px_2()
                        .pt_2()
                        .text_size(theme::META_TEXT)
                        .text_color(tokens.muted)
                        .child(entry.group.title())
                        .test_support()
                        .aria_label(entry.group.title())
                        .into_any_element(),
                );
            }
            let selected = row == state.selected;
            let prod = match entry.target {
                Target::Connection(index) => self
                    .connections
                    .get(index)
                    .is_some_and(|c| c.env == Some(Environment::Production)),
                _ => false,
            };
            let mono_label = entry.group == Group::History;
            let right = match entry.group {
                Group::Commands => entry.hint.clone().map(|hint| kbd(hint, &tokens)),
                _ => entry.detail.clone().map(|detail| {
                    div()
                        .min_w_0()
                        .max_w(px(260.))
                        .truncate()
                        .when(entry.group == Group::Snippets, |s| {
                            s.font_family(mono.clone())
                        })
                        .text_size(theme::META_TEXT)
                        .text_color(tokens.muted)
                        .child(detail)
                        .into_any_element()
                }),
            };
            list = list.child(
                div()
                    .id(palette_row_id(row))
                    .h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .h(px(32.))
                    .px_2()
                    .rounded(theme::RADIUS)
                    .cursor_pointer()
                    .text_size(theme::UI_TEXT)
                    .text_color(tokens.fg)
                    .when(selected, |s| s.bg(tokens.sel))
                    .when(!selected, |s| s.hover(|s| s.bg(tokens.surface_3)))
                    .child(
                        div()
                            .text_color(tokens.muted)
                            .child(theme::icon(self.palette_icon(entry), theme::ICON)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .when(mono_label, |s| s.font_family(mono.clone()))
                            .child(entry.label.clone()),
                    )
                    .when(prod, |s| s.child(prod_pill(&tokens)))
                    .child(div().flex_1())
                    .children(right)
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
            .rounded(theme::RADIUS_POPOVER)
            .border_1()
            .border_color(tokens.border_strong)
            .bg(tokens.surface)
            .text_color(tokens.fg)
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .text_color(tokens.muted)
                            .child(theme::icon(IconName::Search, theme::HEADER_ICON)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&state.input).appearance(false).cleanable(false)),
                    )
                    .child(kbd("esc".into(), &tokens)),
            )
            .child(list)
            .child(footer(&tokens));

        Some(
            div()
                .id(PALETTE_SCRIM_ID)
                .test_support()
                .aria_label("Close the palette")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .h_flex()
                .justify_center()
                .items_start()
                .pt(px(72.))
                .bg(tokens.scrim)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_palette(window, cx)),
                )
                .child(dialog)
                .into_any_element(),
        )
    }

    fn palette_icon(&self, entry: &Entry) -> IconName {
        match &entry.target {
            Target::Command(name) => command_icon(name),
            Target::Snippet(_) => IconName::Bookmark,
            Target::History(_) => IconName::Clock,
            Target::Rerun(_) => IconName::Play,
            Target::Sandbox => IconName::FlaskConical,
            Target::Project(_) => IconName::Folder,
            Target::Local => IconName::Laptop,
            Target::Connection(index) => match self.connections.get(*index).map(|c| &c.kind) {
                Some(ConnectionKind::Docker { .. }) => IconName::Container,
                Some(ConnectionKind::Ssh { .. }) => IconName::Server,
                _ => IconName::Laptop,
            },
        }
    }
}

/// `10:41` in local time.
fn clock_time(ms: u64) -> String {
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms);
    chrono::DateTime::<chrono::Local>::from(at)
        .format("%H:%M")
        .to_string()
}

/// The list child index of match `row`, counting the group labels above it.
fn list_item(entries: &[Entry], matches: &[usize], row: usize) -> usize {
    let mut labels = 0;
    let mut group = None;
    for &entry in &matches[..=row.min(matches.len().saturating_sub(1))] {
        if group != Some(entries[entry].group) {
            group = Some(entries[entry].group);
            labels += 1;
        }
    }
    row + labels
}

fn command_icon(name: &str) -> IconName {
    match name {
        "run" | "run_selection" => IconName::Play,
        "cancel_run" => IconName::Square,
        "clear_output" => IconName::Eraser,
        "focus_results" => IconName::Terminal,
        "toggle_sidebar" | "show_history" | "show_snippets" => IconName::PanelLeft,
        "save_snippet" => IconName::Bookmark,
        "open_project" | "show_projects" => IconName::Folder,
        "show_connections" => IconName::Plug,
        "show_settings" => IconName::Settings,
        "show_shortcuts" => IconName::Keyboard,
        "theme_system" => IconName::Monitor,
        "theme_light" => IconName::Sun,
        "theme_dark" => IconName::Moon,
        "about" => IconName::Info,
        "new_tab" => IconName::Plus,
        "close_tab" => IconName::Close,
        _ => IconName::Command,
    }
}

fn kbd(text: String, tokens: &Palette) -> AnyElement {
    div()
        .flex_shrink_0()
        .h(px(20.))
        .px(px(8.))
        .h_flex()
        .rounded(px(4.))
        .border_1()
        .border_color(tokens.border_strong)
        .bg(tokens.surface_2)
        .text_size(px(11.))
        .text_color(tokens.muted)
        .child(text)
        .into_any_element()
}

fn prod_pill(tokens: &Palette) -> AnyElement {
    div()
        .flex_shrink_0()
        .px(px(8.))
        .rounded(px(4.))
        .bg(tokens.prod_bg)
        .text_color(tokens.prod)
        .text_size(theme::META_TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .child("PROD")
        .into_any_element()
}

fn footer(tokens: &Palette) -> AnyElement {
    let secondary = if cfg!(target_os = "macos") {
        "⌘↵"
    } else {
        "Ctrl+↵"
    };
    let mut prefixes = div().h_flex().gap_3().flex_1().flex_wrap();
    let mut label = Vec::new();
    for group in Group::ALL {
        if let Some(prefix) = group.prefix() {
            label.push(format!("{prefix} {}", group.noun()));
            prefixes = prefixes.child(
                div()
                    .h_flex()
                    .gap_1p5()
                    .child(kbd(prefix.to_string(), tokens))
                    .child(group.noun()),
            );
        }
    }
    label.push(format!("↵ open, {secondary} new tab"));
    div()
        .id(PALETTE_FOOTER_ID)
        .test_support()
        .aria_label(label.join(", "))
        .h_flex()
        .gap_3()
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(tokens.border)
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .child(prefixes)
        .child(
            div()
                .h_flex()
                .gap_1p5()
                .child(kbd("↵".into(), tokens))
                .child("open")
                .child(div().w(px(6.)))
                .child(kbd(secondary.into(), tokens))
                .child("new tab"),
        )
        .into_any_element()
}
