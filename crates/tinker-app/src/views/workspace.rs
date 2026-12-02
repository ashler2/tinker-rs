use crate::app::*;
use crate::completion::provider::Autocomplete;
use crate::forms::{ConnectionInput, RemoteKind, SettingsChange};
use crate::persist::{SavedTab, SavedWorkspace};
use crate::views::status_bar::status_bar;
use crate::views::tab::{SessionSlot, Tab, TabEvent};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, StyledExt, Theme, WindowExt};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tinker_core::runtime::{Runtime, TargetSpec, canonical_project};
use tinker_core::snippets::{Snippet, SnippetScope};
use tinker_core::storage::{HistoryEntry, RecentProject, Settings, Storage, ThemeChoice};
use tinker_core::transport::Connection;

pub const KEY_CONTEXT: &str = "Workspace";

pub const NEW_TAB_ID: &str = "new-tab";
pub const NEW_TAB_CODE: &str = "<?php\n\n";
const SAVE_DELAY: Duration = Duration::from_millis(800);
const AUTO_RUN_DELAY: Duration = Duration::from_millis(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Projects,
    Connections,
    Settings,
}

impl Panel {
    pub fn title(self) -> &'static str {
        match self {
            Panel::Projects => "Projects",
            Panel::Connections => "Connections",
            Panel::Settings => "Settings",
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
    pub env: Option<tinker_core::transport::Environment>,
    pub confirm_writes: bool,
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
    pub first_run: Option<crate::views::first_run::FirstRun>,
    pub sidebar: bool,
    pub sidebar_search: Entity<InputState>,
    /// The confirm open before a staging/production run.
    pub guard: Option<crate::views::guard::GuardState>,
    /// Connections that have run since launch (the first run per connection gets a sheet).
    pub guard_ledger: std::collections::HashSet<String>,
    pub switcher: Option<crate::views::switcher::Switcher>,
    focus: FocusHandle,
    window_title: String,
    save_task: Option<Task<()>>,
    auto_run_task: Option<Task<()>>,
    _quit: Subscription,
    _appearance: Subscription,
    _search: Subscription,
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
        let first_run = saved.tabs.is_empty();
        if first_run {
            let starter = crate::views::sandbox::starter(cx);
            saved
                .tabs
                .push(SavedTab::new(&TargetSpec::sandbox(), &starter, None));
        }
        let mut workspace = Self::from_saved(runtime, saved, window, cx);
        if first_run {
            workspace.start_first_run(window, cx);
        }
        workspace
    }

    fn from_saved(
        runtime: Runtime,
        saved: SavedWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = runtime.storage().settings();
        crate::theme::apply(settings.theme, settings.font_size, window, cx);
        cx.set_global(Autocomplete(settings.autocomplete));
        cx.set_global(crate::views::queries::SlowQueryMs(settings.slow_query_ms));
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            crate::theme::apply(this.settings.theme, this.settings.font_size, window, cx);
        });
        let quit = cx.on_app_quit(|this, cx| {
            this.save_now(cx);
            async {}
        });
        let sidebar_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search history and snippets"));
        let search = cx.subscribe(&sidebar_search, |_, _, _: &InputEvent, cx| cx.notify());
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
            first_run: None,
            sidebar: false,
            sidebar_search,
            guard: None,
            guard_ledger: Default::default(),
            switcher: None,
            focus: cx.focus_handle(),
            window_title: String::new(),
            save_task: None,
            auto_run_task: None,
            _quit: quit,
            _appearance: appearance,
            _search: search,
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
            tab.update(cx, |tab, _| {
                tab.title = saved_tab.title.clone();
                tab.restore_pins(&saved_tab.pinned_runs);
            });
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
        cx.subscribe_in(
            &tab,
            window,
            |this, tab, event: &TabEvent, window, cx| match event {
                TabEvent::Edited => this.tab_edited(tab.clone(), cx),
                TabEvent::PinsChanged => this.schedule_save(cx),
                TabEvent::HistoryRecorded => {
                    if this.sidebar && this.active_tab() == tab {
                        this.refresh_lists(cx);
                    }
                }
                TabEvent::RunRequested => {
                    if this.active_tab() == tab {
                        this.request_run(false, window, cx);
                    }
                }
                TabEvent::OpenInNewTab(code) => {
                    let spec = tab.read(cx).spec.clone();
                    this.add_tab(spec, code, window, cx);
                }
            },
        )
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
        self.first_run = None;
        self.active_tab().update(cx, |tab, cx| tab.ensure_open(cx));
        if self.panel.is_some() || self.sidebar {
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

    /// ⌘J: moves focus between the editor and the results pane.
    pub fn toggle_results_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let results = self.active_tab().read(cx).results_focus.clone();
        if results.contains_focused(window, cx) {
            self.focus_editor(window, cx);
        } else {
            window.focus(&results, cx);
        }
        cx.notify();
    }

    fn tab_edited(&mut self, tab: Entity<Tab>, cx: &mut Context<Self>) {
        self.schedule_save(cx);
        let local = {
            let tab = tab.read(cx);
            tab.spec.connection.is_local()
                && crate::views::guard::tab_env(tab) == tinker_core::transport::Environment::Local
        };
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
                    SavedTab {
                        pinned_runs: tab.saved_pins(),
                        ..SavedTab::new(&tab.spec, &tab.code(cx), tab.title.as_deref())
                    }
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
            let code = crate::views::sandbox::new_tab_code(&spec, NEW_TAB_CODE, cx);
            self.add_tab(spec, &code, window, cx);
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

    /// Opens (or, if already showing, closes) the Projects, Connections or Settings dialog.
    pub fn toggle_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel == Some(panel) {
            self.close_panel(window, cx);
            return;
        }
        if self.panel.is_some() {
            window.close_dialog(cx);
        }
        self.panel = Some(panel);
        self.notice = None;
        self.refresh_lists(cx);
        match panel {
            Panel::Settings => self.build_settings_form(window, cx),
            Panel::Connections if self.connection_form.is_none() => {
                self.edit_connection(None, window, cx)
            }
            _ => {}
        }
        let workspace = cx.entity();
        let body = cx.new(|cx| PanelDialog {
            _changes: cx.observe(&workspace, |_, _, cx| cx.notify()),
            workspace: workspace.clone(),
            panel,
        });
        let this = workspace.downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title(panel.title())
                .w(px(520.))
                .child(body.clone())
                .on_close(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.dialog_closed(panel, window, cx));
                })
        });
        cx.notify();
    }

    pub fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.panel {
            window.close_dialog(cx);
            self.dialog_closed(panel, window, cx);
        }
    }

    fn dialog_closed(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel == Some(panel) {
            self.panel = None;
            self.focus_editor(window, cx);
            cx.notify();
        }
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
            env: input.env,
            confirm_writes: input.confirm_writes,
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
            env: form.env,
            confirm_writes: form.confirm_writes,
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

    /// Switches between following the OS, light and dark, and saves the choice.
    pub fn set_theme(&mut self, choice: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = self.runtime.storage().settings();
        self.settings.theme = choice;
        if let Err(error) = self.runtime.storage().save_settings(&self.settings) {
            self.notice = Some(format!("Could not save settings: {error}"));
        }
        crate::theme::apply(choice, self.settings.font_size, window, cx);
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
        cx.set_global(crate::views::queries::SlowQueryMs(
            change.settings.slow_query_ms,
        ));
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
pub(crate) fn history_key(tab: &Tab) -> Option<String> {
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

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.active_tab().clone();
        let title = {
            let tab = tab.read(cx);
            crate::views::header::title_for(
                &tab.spec,
                tab.title.as_deref(),
                crate::views::guard::tab_env(tab),
            )
        };
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        let mut body = div().h_flex().flex_1().min_h_0();
        if self.sidebar {
            body = body.child(self.render_sidebar(cx));
        }
        if let Some(panel) = self.panel
            && !window.has_active_dialog(cx)
        {
            self.dialog_closed(panel, window, cx);
        }
        let (main, edge) = match self.render_first_run(cx) {
            Some(first_run) => (first_run, None),
            None => {
                let env = crate::views::guard::tab_env(tab.read(cx));
                let edge = crate::views::guard::env_edge(env, &crate::theme::tokens(cx));
                (tab.clone().into_any_element(), edge)
            }
        };
        body = body.child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(main)
                .children(edge),
        );
        div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Run, window, cx| this.request_run(false, window, cx)))
            .on_action(
                cx.listener(|this, _: &RunSelection, window, cx| {
                    this.request_run(true, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &CancelRun, _, cx| this.with_tab(cx, Tab::cancel)))
            .on_action(cx.listener(|this, _: &ClearOutput, _, cx| this.with_tab(cx, Tab::clear)))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &FocusResults, window, cx| {
                this.toggle_results_focus(window, cx)
            }))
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
            .on_action(
                cx.listener(|this, _: &ShowHistory, window, cx| this.search_sidebar(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowSnippets, window, cx| this.search_sidebar(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SaveSnippet, window, cx| this.start_snippet(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowConnections, window, cx| {
                this.toggle_panel(Panel::Connections, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                this.toggle_panel(Panel::Settings, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &CommandPalette, window, cx| this.toggle_palette(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowShortcuts, window, cx| {
                if this.palette.is_none() {
                    this.toggle_palette(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ThemeSystem, window, cx| {
                this.set_theme(ThemeChoice::System, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ThemeLight, window, cx| {
                this.set_theme(ThemeChoice::Light, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ThemeDark, window, cx| {
                this.set_theme(ThemeChoice::Dark, window, cx)
            }))
            .on_action(cx.listener(|_, _: &About, window, cx| {
                use gpui_kit::component::WindowExt;
                window.push_notification(format!("tinker-rs {}", env!("CARGO_PKG_VERSION")), cx);
            }))
            .relative()
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(self.header(cx))
            .child(body)
            .child(status_bar(tab.read(cx), cx))
            .children(self.render_palette(cx))
            .children(self.render_switcher(cx))
            .children(self.render_guard(cx))
    }
}

/// A dialog's content, re-rendered whenever the workspace changes.
struct PanelDialog {
    workspace: Entity<Workspace>,
    panel: Panel,
    _changes: Subscription,
}

impl Render for PanelDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel;
        self.workspace.update(cx, |workspace, cx| {
            workspace.render_panel(panel, window, cx)
        })
    }
}

impl Workspace {
    fn with_tab(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Tab, &mut Context<Tab>)) {
        self.active_tab().update(cx, f);
    }
}
