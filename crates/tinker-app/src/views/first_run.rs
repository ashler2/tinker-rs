//! The "Open a project" picker shown when nothing was restored and no project was given.

use crate::app::shortcut;
use crate::theme::{self, Palette};
use crate::views::workspace::{NEW_TAB_CODE, Panel, Workspace, path_label};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::StyledExt;
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use tinker_core::projects::{self, FoundProject};

pub const FIRST_RUN_ID: &str = "first-run";
pub const SHOW_MORE_ID: &str = "show-more-projects";
pub const PROJECT_SEARCH_ID: &str = "project-search";
pub const OPEN_FOLDER_ID: &str = "open-folder";
pub const ADD_CONNECTION_ID: &str = "add-connection";
/// Found projects listed before "Show N more".
pub const COLLAPSED: usize = 5;

pub fn project_row_id(row: usize) -> ElementId {
    ElementId::Name(format!("project-row-{row}").into())
}

/// Parked folders to search instead of Herd's (set by tests).
pub struct ParkedFolders(pub Vec<PathBuf>);

impl Global for ParkedFolders {}

pub struct FirstRun {
    /// `None` until discovery finishes.
    pub found: Option<Vec<FoundProject>>,
    pub selected: usize,
    pub expanded: bool,
    pub search: Option<Entity<InputState>>,
    focus: FocusHandle,
    _discover: Task<()>,
    _search: Option<Subscription>,
}

impl FirstRun {
    /// Rows after the Sandbox row: indexes into `found`.
    pub fn projects(&self, query: &str) -> Vec<usize> {
        let found = self.found.as_deref().unwrap_or_default();
        let query = query.trim();
        if query.is_empty() {
            let shown = if self.expanded {
                found.len()
            } else {
                COLLAPSED
            };
            return (0..found.len().min(shown)).collect();
        }
        let mut scored: Vec<(i32, usize)> = found
            .iter()
            .enumerate()
            .filter_map(|(i, p)| crate::palette::score(query, &p.name).map(|s| (s, i)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, i)| i).collect()
    }

    /// Found projects not listed while collapsed.
    pub fn hidden(&self) -> usize {
        let found = self.found.as_ref().map_or(0, Vec::len);
        if self.expanded || self.search.is_some() {
            0
        } else {
            found.saturating_sub(COLLAPSED)
        }
    }
}

impl Workspace {
    /// Shows the picker and finds projects in the background (files only, no processes).
    pub fn start_first_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parked = match cx.try_global::<ParkedFolders>() {
            Some(folders) => folders.0.clone(),
            None => projects::herd_config_path()
                .map(|config| projects::herd_parked_paths(&config))
                .unwrap_or_default(),
        };
        let discovering = cx.background_spawn(async move { projects::discover(&parked) });
        let discover = cx.spawn(async move |this, cx| {
            let found = discovering.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(first_run) = &mut this.first_run {
                    first_run.found = Some(found);
                    cx.notify();
                }
            });
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.first_run = Some(FirstRun {
            found: None,
            selected: 0,
            expanded: false,
            search: None,
            focus,
            _discover: discover,
            _search: None,
        });
        cx.notify();
    }

    fn first_run_query(&self, cx: &App) -> String {
        self.first_run
            .as_ref()
            .and_then(|f| f.search.as_ref())
            .map(|s| s.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// `None` is the Sandbox row, `Some(i)` the found project `i`.
    pub fn first_run_rows(&self, cx: &App) -> Vec<Option<usize>> {
        let Some(first_run) = &self.first_run else {
            return Vec::new();
        };
        let query = self.first_run_query(cx);
        std::iter::once(None)
            .chain(first_run.projects(&query).into_iter().map(Some))
            .collect()
    }

    fn move_first_run(&mut self, step: isize, cx: &mut Context<Self>) {
        let len = self.first_run_rows(cx).len() as isize;
        if let Some(first_run) = &mut self.first_run {
            first_run.selected = (first_run.selected as isize + step).rem_euclid(len) as usize;
            cx.notify();
        }
    }

    /// Opens the sandbox or a found project on the waiting tab.
    pub fn pick_first_run(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pick) = self.first_run_rows(cx).get(row).copied() else {
            return;
        };
        let path = pick.and_then(|i| {
            let found = self.first_run.as_ref()?.found.as_ref()?;
            Some(found.get(i)?.path.clone())
        });
        self.first_run = None;
        match path {
            Some(path) => {
                self.active_tab()
                    .update(cx, |tab, cx| tab.set_code(NEW_TAB_CODE, window, cx));
                self.open_project(&path, false, window, cx);
            }
            None => {
                self.active_tab().update(cx, |tab, cx| tab.ensure_open(cx));
                self.focus_editor(window, cx);
                cx.notify();
            }
        }
    }

    fn search_first_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first_run) = &mut self.first_run else {
            return;
        };
        let input = first_run.search.get_or_insert_with(|| {
            cx.new(|cx| InputState::new(window, cx).placeholder("Search projects"))
        });
        let input = input.clone();
        first_run._search = Some(cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let rows = this.first_run_rows(cx).len();
                if let Some(first_run) = &mut this.first_run {
                    first_run.selected = usize::from(rows > 1);
                }
                cx.notify();
            }
        }));
        let focus = input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_first_run_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(first_run) = &mut self.first_run {
            first_run.search = None;
            first_run._search = None;
            first_run.selected = 0;
            window.focus(&first_run.focus, cx);
            cx.notify();
        }
    }

    /// `PHP 8.5` once the waiting sandbox tab has opened its session.
    pub fn sandbox_php(&self, cx: &App) -> Option<String> {
        let version = self
            .active_tab()
            .read(cx)
            .session()?
            .info()
            .php_version
            .clone()?;
        let short: Vec<&str> = version.split('.').take(2).collect();
        Some(format!("PHP {}", short.join(".")))
    }

    pub(crate) fn render_first_run(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let first_run = self.first_run.as_ref()?;
        let tokens = theme::tokens(cx);
        let rows = self.first_run_rows(cx);
        let found = first_run.found.as_deref().unwrap_or_default();

        let mut list = div()
            .v_flex()
            .p_1()
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(tokens.border)
            .bg(tokens.surface);
        for (row, pick) in rows.iter().enumerate() {
            let selected = row == first_run.selected;
            let columns = match pick {
                None => ProjectRow {
                    icon: IconName::FlaskConical,
                    name: "Sandbox".into(),
                    detail: "Plain PHP, no project".into(),
                    framework: self.sandbox_php(cx).unwrap_or_default(),
                    php: String::new(),
                },
                Some(i) => {
                    let project = &found[*i];
                    let framework = project.framework_label().unwrap_or_default();
                    ProjectRow {
                        icon: if framework.starts_with("Testbench") {
                            IconName::Package
                        } else {
                            IconName::Folder
                        },
                        name: project.name.clone(),
                        detail: path_label(&project.path.to_string_lossy()),
                        framework,
                        php: project
                            .php
                            .as_ref()
                            .map(|php| format!("PHP {php}"))
                            .unwrap_or_default(),
                    }
                }
            };
            if row == 1 {
                list = list.child(
                    div()
                        .px_2()
                        .pt_2()
                        .pb_1()
                        .text_size(theme::META_TEXT)
                        .text_color(tokens.muted)
                        .child(found_label(first_run)),
                );
            }
            list = list.child(project_row(
                row,
                columns,
                selected,
                &tokens,
                cx.listener(move |this, _, window, cx| this.pick_first_run(row, window, cx)),
            ));
        }
        if first_run.found.is_none() {
            list = list.child(
                div()
                    .px_2()
                    .py_2()
                    .text_size(theme::META_TEXT)
                    .text_color(tokens.muted)
                    .child("Looking for projects…"),
            );
        } else if found.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_2()
                    .text_size(theme::META_TEXT)
                    .text_color(tokens.muted)
                    .child("No projects found in Herd's parked folders."),
            );
        }
        let hidden = first_run.hidden();
        if hidden > 0 {
            list = list.child(
                div()
                    .id(SHOW_MORE_ID)
                    .test_support()
                    .aria_label(format!("Show {hidden} more"))
                    .h_flex()
                    .h(px(36.))
                    .px_2()
                    .pl(px(30.))
                    .rounded(theme::RADIUS)
                    .cursor_pointer()
                    .hover(|s| s.bg(tokens.surface_3))
                    .text_size(theme::UI_TEXT)
                    .text_color(tokens.muted)
                    .child(div().flex_1().child(format!("Show {hidden} more")))
                    .child(
                        div()
                            .h_flex()
                            .gap_1p5()
                            .text_size(theme::META_TEXT)
                            .child(kbd("/", &tokens))
                            .child("search"),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(first_run) = &mut this.first_run {
                            first_run.expanded = true;
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
        }

        let search = first_run.search.as_ref().map(|input| {
            div()
                .id(PROJECT_SEARCH_ID)
                .child(Input::new(input).cleanable(false))
                .test_support()
                .aria_label("Search projects")
                .into_any_element()
        });

        let buttons = div()
            .h_flex()
            .gap_2()
            .child(action_button(
                OPEN_FOLDER_ID,
                IconName::FolderOpen,
                "Open folder…",
                Some(shortcut("open_project", cx)),
                true,
                &tokens,
                cx.listener(|this, _, window, cx| this.prompt_for_project(window, cx)),
            ))
            .child(action_button(
                ADD_CONNECTION_ID,
                IconName::Plug,
                "Add a Docker or SSH connection",
                None,
                false,
                &tokens,
                cx.listener(|this, _, window, cx| {
                    this.toggle_panel(Panel::Connections, window, cx)
                }),
            ));

        let mut keys = div()
            .h_flex()
            .gap_4()
            .text_size(theme::META_TEXT)
            .text_color(tokens.muted);
        for (name, label) in [
            ("run", "Run"),
            ("command_palette", "Commands"),
            ("toggle_sidebar", "History and snippets"),
        ] {
            keys = keys.child(
                div()
                    .h_flex()
                    .gap_1p5()
                    .child(kbd(&shortcut(name, cx), &tokens))
                    .child(label),
            );
        }

        let searching = first_run.search.is_some();
        Some(
            div()
                .id(FIRST_RUN_ID)
                .test_support()
                .aria_label("Open a project")
                .key_context("FirstRun")
                .track_focus(&first_run.focus)
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if searching || event.keystroke.modifiers.modified() {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "up" => this.move_first_run(-1, cx),
                        "down" => this.move_first_run(1, cx),
                        "enter" => {
                            let row = this.first_run.as_ref().map_or(0, |f| f.selected);
                            this.pick_first_run(row, window, cx);
                        }
                        "/" => this.search_first_run(window, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        if let Some(first_run) = &this.first_run
                            && first_run.search.is_none()
                        {
                            window.focus(&first_run.focus, cx);
                        }
                    }),
                )
                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                    cx.stop_propagation();
                    this.move_first_run(-1, cx);
                }))
                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                    cx.stop_propagation();
                    this.move_first_run(1, cx);
                }))
                .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                    cx.stop_propagation();
                    let row = this.first_run.as_ref().map_or(0, |f| f.selected);
                    this.pick_first_run(row, window, cx);
                }))
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    this.close_first_run_search(window, cx);
                }))
                .size_full()
                .overflow_y_scroll()
                .bg(tokens.bg)
                .v_flex()
                .items_center()
                .child(
                    div()
                        .v_flex()
                        .gap_4()
                        .w(px(560.))
                        .max_w_full()
                        .px_4()
                        .py(px(56.))
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens.fg)
                                        .child("Open a project"),
                                )
                                .child(
                                    div()
                                        .text_size(theme::UI_TEXT)
                                        .text_color(tokens.muted)
                                        .child(
                                            "Pick a project to boot, or try something in the \
                                             plain PHP sandbox.",
                                        ),
                                ),
                        )
                        .children(search)
                        .child(list)
                        .child(buttons)
                        .child(keys),
                )
                .into_any_element(),
        )
    }
}

fn found_label(first_run: &FirstRun) -> String {
    let found = first_run.found.as_deref().unwrap_or_default();
    let parent = found.first().and_then(|p| p.path.parent());
    match parent {
        Some(parent) if found.iter().all(|p| p.path.parent() == Some(parent)) => {
            format!("Found in {} by Herd", path_label(&parent.to_string_lossy()))
        }
        _ => "Found in Herd's parked folders".into(),
    }
}

struct ProjectRow {
    icon: IconName,
    name: String,
    detail: String,
    framework: String,
    php: String,
}

fn project_row(
    row: usize,
    columns: ProjectRow,
    selected: bool,
    tokens: &Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let name = columns.name.clone();
    div()
        .id(project_row_id(row))
        .h_flex()
        .gap_2()
        .h(px(36.))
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
                .child(theme::icon(columns.icon, theme::ICON)),
        )
        .child(
            div()
                .w(px(140.))
                .flex_shrink_0()
                .truncate()
                .child(columns.name),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme::META_TEXT)
                .text_color(tokens.muted)
                .child(columns.detail),
        )
        .child(
            div()
                .w(px(96.))
                .flex_shrink_0()
                .text_size(theme::META_TEXT)
                .text_color(tokens.muted)
                .child(columns.framework),
        )
        .child(
            div()
                .w(px(72.))
                .flex_shrink_0()
                .text_size(theme::META_TEXT)
                .text_color(tokens.muted)
                .when(row == 0, |s| s.h_flex().justify_end())
                .when(row == 0 && selected, |s| s.child(kbd("↵", tokens)))
                .when(row != 0, |s| s.child(columns.php)),
        )
        .on_click(on_click)
        .test_support()
        .aria_label(name)
        .into_any_element()
}

fn kbd(text: &str, tokens: &Palette) -> AnyElement {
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
        .child(text.to_owned())
        .into_any_element()
}

fn action_button(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    shortcut: Option<String>,
    secondary: bool,
    tokens: &Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .h_flex()
        .gap_1p5()
        .h(px(32.))
        .px_3()
        .rounded(theme::RADIUS)
        .cursor_pointer()
        .text_size(theme::UI_TEXT)
        .text_color(tokens.fg)
        .when(secondary, |s| {
            s.border_1()
                .border_color(tokens.border_strong)
                .bg(tokens.surface_2)
        })
        .hover(|s| s.bg(tokens.surface_3))
        .child(
            div()
                .text_color(tokens.muted)
                .child(theme::icon(icon, theme::ICON)),
        )
        .child(label)
        .when_some(shortcut.filter(|s| !s.is_empty()), |s, shortcut| {
            s.child(
                div()
                    .text_size(theme::META_TEXT)
                    .text_color(tokens.muted)
                    .child(shortcut),
            )
        })
        .on_click(on_click)
        .test_support()
        .aria_label(label)
        .into_any_element()
}
