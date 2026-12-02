use crate::app::*;
use crate::completion::provider::Autocomplete;
use crate::forms::{ConnectionInput, RemoteKind, SettingsChange};
use crate::persist::{SavedTab, SavedWorkspace};
use crate::views::status_bar::status_bar;
use crate::views::tab::{SessionSlot, Tab, TabEvent};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme, StyledExt, Theme};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tinker_core::runtime::{Runtime, TargetSpec, canonical_project};
use tinker_core::snippets::{Snippet, SnippetScope};
use tinker_core::storage::{HistoryEntry, RecentProject, Settings, Storage};
use tinker_core::transport::Connection;

pub const KEY_CONTEXT: &str = "Workspace";
pub const PANEL_CONTEXT: &str = "Panel";

pub const NEW_TAB_ID: &str = "new-tab";
pub const NEW_TAB_CODE: &str = "<?php\n\n";
const SAVE_DELAY: Duration = Duration::from_millis(800);
const AUTO_RUN_DELAY: Duration = Duration::from_millis(600);

pub fn tab_id(index: usize) -> ElementId {
    ElementId::Name(format!("tab-{index}").into())
}

pub fn tab_close_id(index: usize) -> ElementId {
    ElementId::Name(format!("tab-close-{index}").into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Projects,
    History,
    Snippets,
    Connections,
    Settings,
}

impl Panel {
    pub const ALL: [Panel; 5] = [
        Panel::Projects,
        Panel::History,
        Panel::Snippets,
        Panel::Connections,
        Panel::Settings,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Panel::Projects => "Projects",
            Panel::History => "History",
            Panel::Snippets => "Snippets",
            Panel::Connections => "Connections",
            Panel::Settings => "Settings",
        }
    }

    pub fn button_id(self) -> &'static str {
        match self {
            Panel::Projects => "show-projects",
            Panel::History => "show-history",
            Panel::Snippets => "show-snippets",
            Panel::Connections => "show-connections",
            Panel::Settings => "show-settings",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Panel::Projects => "show_projects",
            Panel::History => "show_history",
            Panel::Snippets => "show_snippets",
            Panel::Connections => "show_connections",
            Panel::Settings => "show_settings",
        }
    }
}

pub struct SettingsForm {
    pub php: Entity<InputState>,
    pub project_php: Option<(String, Entity<InputState>)>,
    pub editor_url: Entity<InputState>,
    pub font_size: Entity<InputState>,
    pub run_timeout: Entity<InputState>,
    pub auto_run: bool,
    pub autocomplete: bool,
    pub introspection: bool,
    pub errors: Vec<String>,
}

pub struct ConnectionForm {
    /// Index into `Workspace::connections` being edited.
    pub editing: Option<usize>,
    pub kind: RemoteKind,
    pub name: Entity<InputState>,
    pub target: Entity<InputState>,
    pub user: Entity<InputState>,
    pub port: Entity<InputState>,
    pub project_path: Entity<InputState>,
    pub php: Entity<InputState>,
    pub error: Option<String>,
}

/// The window content: tab strip, toolbar, side panel, active tab and status bar.
///
/// Everything a command palette needs lives here: [`crate::keymap::COMMANDS`] for commands,
/// `snippets`/`recent`/`connections` (refreshed by `refresh_lists`), and the `open_spec`,
/// `insert_snippet` and `use_connection` entry points.
pub struct Workspace {
    pub runtime: Runtime,
    pub tabs: Vec<Entity<Tab>>,
    pub active: usize,
    pub panel: Option<Panel>,
    pub settings: Settings,
    pub recent: Vec<RecentProject>,
    pub history: Vec<HistoryEntry>,
    pub snippets: Vec<Snippet>,
    pub connections: Vec<Connection>,
    pub detected_php: Option<String>,
    pub notice: Option<String>,
    pub snippet_label: Option<Entity<InputState>>,
    pub settings_form: Option<SettingsForm>,
    pub connection_form: Option<ConnectionForm>,
    pub palette: Option<crate::views::palette::PaletteState>,
    focus: FocusHandle,
    save_task: Option<Task<()>>,
    auto_run_task: Option<Task<()>>,
    _quit: Subscription,
    _appearance: Subscription,
}

impl Workspace {
    /// A workspace with one tab on `spec` (nothing restored).
    #[cfg(test)]
    pub fn new(
        runtime: Runtime,
        spec: TargetSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = SavedWorkspace {
            tabs: vec![SavedTab::new(&spec, tinker_core::SAMPLE_CODE, None)],
            ..SavedWorkspace::default()
        };
        Self::from_saved(runtime, saved, window, cx)
    }

    /// The tabs saved last time, plus (or focusing) `project` when given.
    pub fn restore(
        runtime: Runtime,
        project: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut saved = SavedWorkspace::load(runtime.storage());
        if let Some(project) = project {
            saved.focus_project(project, tinker_core::SAMPLE_CODE);
            let path = canonical_project(project).to_string_lossy().into_owned();
            touch_recent(runtime.storage(), path, cx);
        }
        if saved.tabs.is_empty() {
            saved.tabs.push(SavedTab::new(
                &TargetSpec::sandbox(),
                tinker_core::SAMPLE_CODE,
                None,
            ));
        }
        Self::from_saved(runtime, saved, window, cx)
    }

    fn from_saved(
        runtime: Runtime,
        saved: SavedWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = runtime.storage().settings();
        Theme::sync_system_appearance(Some(window), cx);
        Theme::global_mut(cx).mono_font_size = px(settings.font_size);
        cx.set_global(Autocomplete(settings.autocomplete));
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            Theme::sync_system_appearance(Some(window), cx);
            Theme::global_mut(cx).mono_font_size = px(this.settings.font_size);
        });
        let quit = cx.on_app_quit(|this, cx| {
            this.save_now(cx);
            async {}
        });
        let mut workspace = Self {
            runtime,
            tabs: Vec::new(),
            active: 0,
            panel: None,
            settings,
            recent: Vec::new(),
            history: Vec::new(),
            snippets: Vec::new(),
            connections: Vec::new(),
            detected_php: None,
            notice: None,
            snippet_label: None,
            settings_form: None,
            connection_form: None,
            palette: None,
            focus: cx.focus_handle(),
            save_task: None,
            auto_run_task: None,
            _quit: quit,
            _appearance: appearance,
        };
        let active = saved.active.min(saved.tabs.len().saturating_sub(1));
        for (index, saved_tab) in saved.tabs.iter().enumerate() {
            let tab = workspace.push_tab(
                saved_tab.spec(),
                &saved_tab.code,
                index == active,
                window,
                cx,
            );
            tab.update(cx, |tab, _| tab.title = saved_tab.title.clone());
        }
        workspace.active = active;
        workspace.focus_editor(window, cx);
        workspace
    }

    fn push_tab(
        &mut self,
        spec: TargetSpec,
        code: &str,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Tab> {
        let runtime = self.runtime.clone();
        let timeout = Duration::from_secs(self.settings.run_timeout_secs.max(1));
        let tab = cx.new(|cx| {
            let mut tab = Tab::new(runtime, spec, code, open, window, cx);
            tab.timeout = Some(timeout);
            tab
        });
        cx.observe(&tab, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&tab, |this, tab, event: &TabEvent, cx| match event {
            TabEvent::Edited => this.tab_edited(tab, cx),
        })
        .detach();
        self.tabs.push(tab.clone());
        tab
    }

    /// Opens a tab on `spec` and makes it active.
    pub fn add_tab(
        &mut self,
        spec: TargetSpec,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Tab> {
        let tab = self.push_tab(spec, code, true, window, cx);
        self.active = self.tabs.len() - 1;
        self.tab_changed(window, cx);
        tab
    }

    pub fn active_tab(&self) -> &Entity<Tab> {
        &self.tabs[self.active]
    }

    pub fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.active = index;
        self.tab_changed(window, cx);
    }

    pub fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let spec = self.active_tab().read(cx).spec.clone();
        self.add_tab(spec, NEW_TAB_CODE, window, cx);
    }

    /// Closes a tab; closing the last one leaves a fresh sandbox tab.
    pub fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(index);
        tab.update(cx, |tab, cx| tab.cancel(cx));
        if self.tabs.is_empty() {
            self.push_tab(TargetSpec::sandbox(), NEW_TAB_CODE, true, window, cx);
        }
        if self.active > index || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.tab_changed(window, cx);
    }

    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.tabs.len() as isize;
        let next = (self.active as isize + step).rem_euclid(len) as usize;
        self.activate(next, window, cx);
    }

    /// `Cmd/Ctrl+1..8` pick that tab, 9 the last one.
    fn select(&mut self, number: usize, window: &mut Window, cx: &mut Context<Self>) {
        let index = if number == 9 {
            self.tabs.len() - 1
        } else {
            number - 1
        };
        self.activate(index, window, cx);
    }

    fn tab_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_tab().update(cx, |tab, cx| tab.ensure_open(cx));
        if self.panel.is_some() {
            self.refresh_lists(cx);
        }
        self.focus_editor(window, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    pub(crate) fn focus_editor(&self, window: &mut Window, cx: &mut App) {
        let focus = self.active_tab().read(cx).editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    fn tab_edited(&mut self, tab: Entity<Tab>, cx: &mut Context<Self>) {
        self.schedule_save(cx);
        let local = tab.read(cx).spec.connection.is_local();
        if !self.settings.auto_run || !local {
            return;
        }
        let tab = tab.downgrade();
        let timer = cx.background_executor().timer(AUTO_RUN_DELAY);
        self.auto_run_task = Some(cx.spawn(async move |_, cx| {
            timer.await;
            let _ = tab.update(cx, |tab, cx| {
                if !tab.run.is_running() {
                    tab.run(cx);
                }
            });
        }));
    }

    pub fn snapshot(&self, cx: &App) -> SavedWorkspace {
        SavedWorkspace {
            tabs: self
                .tabs
                .iter()
                .map(|tab| {
                    let tab = tab.read(cx);
                    SavedTab::new(&tab.spec, &tab.code(cx), tab.title.as_deref())
                })
                .collect(),
            active: self.active,
            ..SavedWorkspace::default()
        }
    }

    pub fn save_now(&mut self, cx: &App) {
        self.save_task = None;
        if let Err(error) = self.snapshot(cx).save(self.runtime.storage()) {
            eprintln!("tinker-rs: could not save open tabs: {error}");
        }
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(SAVE_DELAY);
        self.save_task = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| this.save_now(cx));
        }));
    }

    /// Points the active tab (or a new one) at `spec`.
    pub fn open_spec(
        &mut self,
        spec: TargetSpec,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if spec.connection.is_local()
            && let Some(project) = &spec.project
        {
            touch_recent(self.runtime.storage(), project.clone(), cx);
        }
        if new_tab {
            self.add_tab(spec, NEW_TAB_CODE, window, cx);
        } else {
            self.active_tab()
                .update(cx, |tab, cx| tab.set_spec(spec, cx));
            self.tab_changed(window, cx);
        }
        self.recent = self.runtime.storage().recent_projects();
    }

    pub fn open_project(
        &mut self,
        path: &Path,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spec = TargetSpec::local(canonical_project(path));
        self.open_spec(spec, new_tab, window, cx);
    }

    pub fn prompt_for_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open project".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.open_project(&path, false, window, cx)
            });
        })
        .detach();
    }

    /// Opens, switches or (if already showing) closes a side panel.
    pub fn toggle_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel == Some(panel) {
            self.close_panel(window, cx);
            return;
        }
        self.panel = Some(panel);
        self.notice = None;
        self.refresh_lists(cx);
        match panel {
            Panel::Settings => self.build_settings_form(window, cx),
            Panel::Connections if self.connection_form.is_none() => {
                self.edit_connection(None, window, cx)
            }
            Panel::Snippets if self.snippet_label.is_none() => {
                self.snippet_label =
                    Some(cx.new(|cx| InputState::new(window, cx).placeholder("Snippet label")));
            }
            _ => {}
        }
        cx.notify();
    }

    pub fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// Reloads what the open panel lists for the active tab.
    pub fn refresh_lists(&mut self, cx: &mut Context<Self>) {
        let storage = self.runtime.storage().clone();
        let tab = self.active_tab().read(cx);
        self.recent = storage.recent_projects();
        self.connections = storage.connections();
        let project = tab
            .spec
            .connection
            .is_local()
            .then(|| tab.spec.project.clone())
            .flatten();
        self.snippets = storage.snippets(project.as_deref().map(Path::new));
        let key = history_key(tab);
        self.history = storage.history(key.as_deref());
        self.history.truncate(crate::history::SHOWN);
        cx.notify();
    }

    pub fn load_history(
        &mut self,
        index: usize,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.history.get(index) else {
            return;
        };
        let code = entry.code.clone();
        if new_tab {
            let spec = self.active_tab().read(cx).spec.clone();
            self.add_tab(spec, &code, window, cx);
        } else {
            self.active_tab()
                .update(cx, |tab, cx| tab.set_code(&code, window, cx));
            self.focus_editor(window, cx);
        }
    }

    pub fn insert_snippet(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.snippet_code(index) else {
            return;
        };
        self.active_tab()
            .update(cx, |tab, cx| tab.insert(&code, window, cx));
        self.focus_editor(window, cx);
    }

    /// A snippet's code without the open tag.
    pub fn snippet_code(&self, index: usize) -> Option<String> {
        let code = self.snippets.get(index)?.code.trim_start();
        Some(
            code.strip_prefix("<?php")
                .unwrap_or(code)
                .trim_start()
                .to_owned(),
        )
    }

    pub fn save_snippet(
        &mut self,
        scope: SnippetScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = &self.snippet_label else {
            return;
        };
        let label = input.read(cx).value().trim().to_owned();
        if label.is_empty() {
            self.notice = Some("Enter a label for the snippet first.".into());
            cx.notify();
            return;
        }
        let tab = self.active_tab().read(cx);
        let code = tab.code(cx);
        let dir = match scope {
            SnippetScope::Global => self.runtime.storage().global_snippets_dir(),
            SnippetScope::Project => match (&tab.spec.project, tab.spec.connection.is_local()) {
                (Some(project), true) => Storage::project_snippets_dir(Path::new(project)),
                _ => return,
            },
        };
        self.notice = Some(match tinker_core::snippets::save(&dir, &label, &code) {
            Ok(path) => {
                input.update(cx, |input, cx| input.set_value("", window, cx));
                format!("Saved {}", path.display())
            }
            Err(error) => format!("Could not save the snippet: {error}"),
        });
        self.refresh_lists(cx);
    }

    /// Runs the active tab against a saved connection, or this machine (`None`).
    pub fn use_connection(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spec = match index {
            Some(index) => match self.connections.get(index) {
                Some(connection) => TargetSpec::connection(connection.clone()),
                None => return,
            },
            None => {
                let current = &self.active_tab().read(cx).spec;
                if current.connection.is_local() {
                    return;
                }
                TargetSpec::sandbox()
            }
        };
        self.open_spec(spec, false, window, cx);
    }

    pub fn edit_connection(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = index
            .and_then(|i| self.connections.get(i))
            .map(ConnectionInput::from_connection)
            .unwrap_or_default();
        let mut field = |value: &str, placeholder: &str| {
            let value = value.to_owned();
            let placeholder = placeholder.to_owned();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        self.connection_form = Some(ConnectionForm {
            editing: index,
            kind: input.kind,
            name: field(&input.name, "Name"),
            target: field(&input.target, "Container or host"),
            user: field(&input.user, "User (optional)"),
            port: field(&input.port, "Port (optional)"),
            project_path: field(&input.project_path, "Project path on the target"),
            php: field(&input.php, "PHP binary (default: php)"),
            error: None,
        });
        cx.notify();
    }

    pub fn save_connection(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.connection_form else {
            return;
        };
        let read = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let input = ConnectionInput {
            kind: form.kind,
            name: read(&form.name),
            target: read(&form.target),
            user: read(&form.user),
            port: read(&form.port),
            project_path: read(&form.project_path),
            php: read(&form.php),
        };
        let others: Vec<Connection> = self
            .connections
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != form.editing)
            .map(|(_, c)| c.clone())
            .collect();
        match crate::forms::build_connection(&input, &others) {
            Ok(connection) => {
                let mut all = self.connections.clone();
                let old = form.editing.and_then(|i| all.get(i).cloned());
                match form.editing {
                    Some(i) if i < all.len() => all[i] = connection.clone(),
                    _ => all.push(connection.clone()),
                }
                if let Err(error) = self.runtime.storage().save_connections(&all) {
                    form.error = Some(format!("Could not save: {error}"));
                } else {
                    form.error = None;
                    form.editing = Some(all.iter().position(|c| c == &connection).unwrap_or(0));
                    self.connections = all;
                    self.notice = Some(format!("Saved {}", connection.name));
                    if let Some(old) = old {
                        self.retarget_tabs(&old, Some(&connection), cx);
                    }
                }
            }
            Err(error) => form.error = Some(error),
        }
        cx.notify();
    }

    pub fn delete_connection(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.connections.len() {
            return;
        }
        let mut all = self.connections.clone();
        let removed = all.remove(index);
        if let Err(error) = self.runtime.storage().save_connections(&all) {
            self.notice = Some(format!("Could not save: {error}"));
            cx.notify();
            return;
        }
        self.connections = all;
        self.notice = Some(format!("Removed {}", removed.name));
        self.retarget_tabs(&removed, None, cx);
        self.edit_connection(None, window, cx);
    }

    /// Moves tabs using `old` onto `new` (or this machine).
    fn retarget_tabs(
        &mut self,
        old: &Connection,
        new: Option<&Connection>,
        cx: &mut Context<Self>,
    ) {
        for tab in &self.tabs {
            tab.update(cx, |tab, cx| {
                if &tab.spec.connection == old {
                    let spec = match new {
                        Some(new) => TargetSpec {
                            connection: new.clone(),
                            ..tab.spec.clone()
                        },
                        None => TargetSpec::sandbox(),
                    };
                    tab.set_spec(spec, cx);
                }
            });
        }
        self.schedule_save(cx);
    }

    fn build_settings_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let storage = self.runtime.storage().clone();
        self.settings = storage.settings();
        let project = local_project(self.active_tab().read(cx));
        let project_settings = project.as_deref().map(|p| storage.project_settings(p));
        let input = crate::forms::SettingsInput::new(&self.settings, project_settings.as_ref());
        let mut field = |value: String, placeholder: &str| {
            let placeholder = placeholder.to_owned();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        self.settings_form = Some(SettingsForm {
            php: field(input.php, "Detect automatically"),
            project_php: project.map(|p| (p, field(input.project_php, "Use the global setting"))),
            editor_url: field(input.editor_url, "phpstorm://open?file={file}&line={line}"),
            font_size: field(input.font_size, "14"),
            run_timeout: field(input.run_timeout, "30"),
            auto_run: input.auto_run,
            autocomplete: input.autocomplete,
            introspection: input.introspection,
            errors: Vec::new(),
        });
        let runtime = self.runtime.clone();
        let detecting = cx.background_spawn(async move {
            runtime
                .detector()
                .detect(None)
                .map(|php| php.path.display().to_string())
        });
        cx.spawn(async move |this, cx| {
            let detected = detecting.await;
            let _ = this.update(cx, |this, cx| {
                this.detected_php = detected;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.settings_form else {
            return;
        };
        let read = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let input = crate::forms::SettingsInput {
            php: read(&form.php),
            project_php: form
                .project_php
                .as_ref()
                .map(|(_, input)| read(input))
                .unwrap_or_default(),
            editor_url: read(&form.editor_url),
            font_size: read(&form.font_size),
            run_timeout: read(&form.run_timeout),
            auto_run: form.auto_run,
            autocomplete: form.autocomplete,
            introspection: form.introspection,
        };
        let storage = self.runtime.storage().clone();
        let project = form.project_php.as_ref().map(|(p, _)| p.clone());
        let current_project = project
            .as_deref()
            .map(|p| storage.project_settings(p))
            .unwrap_or_default();
        match crate::forms::apply_settings(&self.settings, &current_project, &input) {
            Ok(change) => {
                form.errors.clear();
                self.apply_settings(change, project.as_deref(), cx);
            }
            Err(errors) => form.errors = errors,
        }
        cx.notify();
    }

    fn apply_settings(
        &mut self,
        change: SettingsChange,
        project: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let storage = self.runtime.storage().clone();
        let mut saved = storage.save_settings(&change.settings);
        if let Some(project) = project {
            saved = saved.and(storage.save_project_settings(project, &change.project));
        }
        self.notice = Some(match saved {
            Ok(()) => "Settings saved.".into(),
            Err(error) => format!("Could not save settings: {error}"),
        });
        Theme::global_mut(cx).mono_font_size = px(change.settings.font_size);
        cx.set_global(Autocomplete(change.settings.autocomplete));
        let timeout = Duration::from_secs(change.settings.run_timeout_secs);
        for tab in &self.tabs {
            tab.update(cx, |tab, cx| {
                tab.timeout = Some(timeout);
                if let Some(session) = tab.session() {
                    session.set_introspection(change.settings.introspection);
                }
                if change.php_changed
                    && tab.spec.connection.is_local()
                    && !matches!(tab.session, SessionSlot::Closed)
                {
                    tab.reopen(cx);
                }
            });
        }
        self.settings = change.settings;
        cx.refresh_windows();
    }
}

fn touch_recent(storage: &Storage, path: String, cx: &mut App) {
    let storage = storage.clone();
    cx.background_spawn(async move {
        let _ = storage.touch_recent_project(&path);
    })
    .detach();
}

fn local_project(tab: &Tab) -> Option<String> {
    tab.spec
        .connection
        .is_local()
        .then(|| tab.spec.project.clone())
        .flatten()
}

/// The history file a tab's runs go to.
fn history_key(tab: &Tab) -> Option<String> {
    if let Some(session) = tab.session() {
        return session.info().history_key.clone();
    }
    local_project(tab).map(|p| {
        canonical_project(Path::new(&p))
            .to_string_lossy()
            .into_owned()
    })
}

pub fn path_label(path: &str) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.and_then(|home| {
        Path::new(path)
            .strip_prefix(&home)
            .ok()
            .map(Path::to_path_buf)
    }) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.to_owned(),
    }
}

impl Workspace {
    fn tab_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let mut strip = div()
            .h_flex()
            .gap_1()
            .px_2()
            .pt_2()
            .border_b_1()
            .border_color(theme.border);
        for (index, tab) in self.tabs.iter().enumerate() {
            let tab = tab.read(cx);
            let marker = if tab.run.is_running() {
                " ▶"
            } else if tab.is_dirty(cx) {
                " •"
            } else {
                ""
            };
            let label = format!("{}{marker}", tab.name());
            let active = index == self.active;
            let close = div()
                .id(tab_close_id(index))
                .test_support()
                .aria_label(format!("Close {}", tab.name()))
                .px_1()
                .rounded_sm()
                .text_color(theme.muted_foreground)
                .hover(|s| s.bg(theme.secondary_hover))
                .child("×")
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_tab(index, window, cx);
                }))
                .into_any_element();
            let item = div()
                .id(tab_id(index))
                .test_support()
                .aria_label(label.clone())
                .h_flex()
                .gap_2()
                .px_3()
                .py_1()
                .rounded_t_md()
                .text_sm()
                .when(active, |s| {
                    s.bg(theme.background).text_color(theme.foreground)
                })
                .when(!active, |s| {
                    s.text_color(theme.muted_foreground)
                        .hover(|s| s.bg(theme.secondary_hover))
                })
                .child(label)
                .child(close)
                .on_click(cx.listener(move |this, _, window, cx| this.activate(index, window, cx)))
                .into_any_element();
            strip = strip.child(item);
        }
        strip
            .child(
                Button::new(NEW_TAB_ID)
                    .ghost()
                    .label("+")
                    .tooltip(format!("New tab {}", shortcut("new_tab", cx)))
                    .on_click(cx.listener(|this, _, window, cx| this.new_tab(window, cx))),
            )
            .into_any_element()
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut bar = div().h_flex().gap_1().px_3().pt_2();
        bar = bar.child(
            Button::new("open-project")
                .ghost()
                .label("Open…")
                .tooltip(format!(
                    "Open a project folder {}",
                    shortcut("open_project", cx)
                ))
                .on_click(cx.listener(|this, _, window, cx| this.prompt_for_project(window, cx))),
        );
        for panel in Panel::ALL {
            let button = Button::new(panel.button_id())
                .label(panel.title())
                .tooltip(format!(
                    "{} {}",
                    crate::keymap::command(panel.command()).map_or("", |c| c.label),
                    shortcut(panel.command(), cx)
                ))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.toggle_panel(panel, window, cx)),
                );
            bar = bar.child(if self.panel == Some(panel) {
                button.primary()
            } else {
                button.ghost()
            });
        }
        bar
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.active_tab().clone();
        let mut body = div().h_flex().flex_1().min_h_0().gap_3().p_3();
        if let Some(panel) = self.panel {
            body = body.child(
                div()
                    .key_context(PANEL_CONTEXT)
                    .w(px(320.))
                    .h_full()
                    .child(self.render_panel(panel, window, cx)),
            );
        }
        body = body.child(div().flex_1().min_w_0().h_full().child(tab.clone()));
        div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Run, _, cx| this.with_tab(cx, Tab::run)))
            .on_action(cx.listener(|this, _: &CancelRun, _, cx| this.with_tab(cx, Tab::cancel)))
            .on_action(cx.listener(|this, _: &ClearOutput, _, cx| this.with_tab(cx, Tab::clear)))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(
                cx.listener(|this, _: &CloseTab, window, cx| {
                    this.close_tab(this.active, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.cycle(-1, window, cx)))
            .on_action(cx.listener(|this, _: &SelectTab1, w, cx| this.select(1, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab2, w, cx| this.select(2, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab3, w, cx| this.select(3, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab4, w, cx| this.select(4, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab5, w, cx| this.select(5, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab6, w, cx| this.select(6, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab7, w, cx| this.select(7, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab8, w, cx| this.select(8, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab9, w, cx| this.select(9, w, cx)))
            .on_action(
                cx.listener(|this, _: &OpenProject, window, cx| {
                    this.prompt_for_project(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ShowProjects, window, cx| {
                this.toggle_panel(Panel::Projects, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowHistory, window, cx| {
                this.toggle_panel(Panel::History, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowSnippets, window, cx| {
                this.toggle_panel(Panel::Snippets, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SaveSnippet, window, cx| {
                if this.panel != Some(Panel::Snippets) {
                    this.toggle_panel(Panel::Snippets, window, cx);
                }
                if let Some(input) = &this.snippet_label {
                    let focus = input.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowConnections, window, cx| {
                this.toggle_panel(Panel::Connections, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                this.toggle_panel(Panel::Settings, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ClosePanel, window, cx| this.close_panel(window, cx)))
            .on_action(
                cx.listener(|this, _: &CommandPalette, window, cx| this.toggle_palette(window, cx)),
            )
            .relative()
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(self.tab_strip(cx))
            .child(self.toolbar(cx))
            .child(body)
            .child(status_bar(tab.read(cx), cx))
            .children(self.render_palette(cx))
    }
}

impl Workspace {
    fn with_tab(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Tab, &mut Context<Tab>)) {
        self.active_tab().update(cx, f);
    }
}
