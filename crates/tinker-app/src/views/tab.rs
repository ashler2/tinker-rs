use crate::app::{
    CopyRow, FocusFilter, NextCard, PreviousCard, ResultsDown, ResultsEscape, ResultsLeft,
    ResultsRight, ResultsUp,
};
use crate::completion::hover::PhpHoverProvider;
use crate::completion::provider::{PhpCompletionProvider, SharedIndex, SharedSession};
use crate::completion::{Index, sources};
use crate::persist::SavedRun;
use crate::run_state::{RunRecord, RunState};
use crate::table::{Sort, TableData};
use crate::theme;
use crate::value_tree::{self, Expansion};
use crate::views::result::result_panel;
use futures::StreamExt;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::base::input::{
    Diagnostic, DiagnosticSeverity, LineDecoration, LineDecorationProvider,
};
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{
    Editor, EditorState, Enter, Escape, IndentInline, InputEvent, InputState, OutdentInline,
    Position, highlight_characters,
};
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::{ActiveTheme, Icon, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tinker_core::protocol::Event;
use tinker_core::runtime::{
    CancelHandle, Outcome, RunEvent, RunSummary, Runtime, Session, TargetSpec, Timings, WarmState,
};
use tinker_core::storage::HistoryEntry;
use tinker_core::transport::{ConnectionKind, Environment};

/// What the header's worker indicator shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerState {
    Connecting,
    Warming,
    Ready,
    Running,
    Failed(String),
}

impl WorkerState {
    pub fn label(&self) -> &'static str {
        match self {
            WorkerState::Connecting => "connecting",
            WorkerState::Warming => "warming",
            WorkerState::Ready => "ready",
            WorkerState::Running => "running",
            WorkerState::Failed(_) => "worker failed",
        }
    }
}

pub enum SessionSlot {
    /// Not started yet (an inactive restored tab).
    Closed,
    Opening,
    Open(Arc<Session>),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Result,
    Queries,
    Output,
}

/// How a card shows its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardMode {
    Tree,
    Text,
    Table,
}

/// Table view state of one result card.
pub struct TableUi {
    pub data: Rc<TableData>,
    /// `$hidden` columns left out until the card is revealed.
    pub hidden: usize,
    pub widths: Vec<usize>,
    pub sort: Option<Sort>,
    pub filter: Entity<InputState>,
    /// Data row indexes after filter and sort.
    pub view: Rc<Vec<usize>>,
    pub selected: Option<usize>,
    /// Column picked with ←→ in the results pane.
    pub column: Option<usize>,
    pub scroll: UniformListScrollHandle,
    /// The table's horizontal scroll.
    pub h_scroll: ScrollHandle,
    _filter_changes: Subscription,
}

impl TableUi {
    fn refresh(&mut self, cx: &App) {
        let filter = self.filter.read(cx).value();
        self.view = Rc::new(self.data.view(self.sort, &filter));
    }
}

/// Per-run UI state of the result panel (what's expanded, which section is showing).
#[derive(Default)]
pub struct ResultView {
    pub section: Section,
    /// Cards switched away from their default mode.
    pub modes: HashMap<usize, CardMode>,
    /// Cards whose `$hidden` attributes are shown.
    pub revealed: HashSet<usize>,
    /// Cards folded down to their header.
    pub collapsed: HashSet<usize>,
    /// The card expanded to fill the results pane.
    pub expanded: Option<usize>,
    pub expansions: HashMap<usize, Expansion>,
    pub open_vendor_groups: HashSet<usize>,
    /// The error card lists vendor frames too, not just app frames.
    pub all_frames: bool,
    pub highlighted: Option<u64>,
    pub tables: HashMap<usize, TableUi>,
    pub tree_scrolls: HashMap<usize, UniformListScrollHandle>,
    pub scroll: ScrollHandle,
    /// A ref target to bring into view on the next frame: (card, row index).
    pub pending_scroll: Option<(usize, usize)>,
    /// Card the results keys act on (`[`/`]`).
    pub active_card: Option<usize>,
}

impl ResultView {
    fn reset(&mut self) {
        *self = Self {
            section: self.section,
            scroll: self.scroll.clone(),
            ..Self::default()
        };
    }
}

/// A run finishing rebuilds the completion index when it is older than this.
const COMPLETIONS_STALE: Duration = Duration::from_secs(30);

pub enum TabEvent {
    Edited,
    /// A run was pinned or unpinned.
    PinsChanged,
    HistoryRecorded,
    OpenInNewTab(String),
    /// The Run button: the workspace decides whether to ask first.
    RunRequested,
}

/// One editor with its own target, session and results.
pub struct Tab {
    pub editor: Entity<EditorState>,
    pub runtime: Runtime,
    pub spec: TargetSpec,
    pub title: Option<String>,
    /// Overrides the session's run timeout (from settings changed since it opened).
    pub timeout: Option<Duration>,
    baseline: String,
    pub session: SessionSlot,
    /// The session's warm worker, as last reported by [`Session::watch_worker`].
    warm: WarmState,
    /// The shown run's state (its record holds an empty one meanwhile).
    pub run: RunState,
    pub view: ResultView,
    /// Oldest first; at most [`MAX_RUNS`] unpinned.
    pub runs: VecDeque<RunRecord>,
    /// Views of runs not being shown.
    views: HashMap<u32, ResultView>,
    /// The run in `run`/`view`.
    pub shown: Option<u32>,
    /// An older run the user picked; `None` follows the latest.
    pub viewing: Option<u32>,
    next_number: u32,
    run_id: u64,
    cancel: Option<CancelHandle>,
    pending: Option<String>,
    run_task: Option<Task<()>>,
    open_task: Option<Task<()>>,
    worker_task: Option<Task<()>>,
    ticker: Option<Task<()>>,
    /// When Run was pressed, until the results have been painted (for `TINKER_RS_TIMING`).
    run_pressed: Option<std::time::Instant>,
    pub completions: SharedIndex,
    completion_session: SharedSession,
    completions_built: Option<Instant>,
    completions_task: Option<Task<()>>,
    pub layout: Layout,
    split: Entity<ResizableState>,
    stack: Entity<ResizableState>,
    /// Width of the tab's area at the last paint.
    measured: Rc<Cell<Option<Size<Pixels>>>>,
    /// Editor height when stacked, from its share of the width when the layout flipped.
    stacked_height: Pixels,
    pub results_focus: FocusHandle,
    pub output_find: Entity<InputState>,
    _edits: Subscription,
    _find_changes: Subscription,
    error_dots: Rc<ErrorDots>,
    _focus: [Subscription; 2],
}

impl EventEmitter<TabEvent> for Tab {}

impl Tab {
    /// A tab on `spec`; its session opens now when `open`, else on first [`Tab::ensure_open`].
    pub fn new(
        runtime: Runtime,
        spec: TargetSpec,
        code: &str,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let completions: SharedIndex =
            Rc::new(RefCell::new(Arc::new(Index::new(sources::keywords()))));
        let completion_session = SharedSession::default();
        register_php_grammar();
        let error_dots = Rc::new(ErrorDots::default());
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language("php")
                .default_value(code.to_owned());
            let lsp = editor.lsp_mut();
            lsp.completion_provider = Some(Rc::new(PhpCompletionProvider {
                index: completions.clone(),
                session: completion_session.clone(),
            }));
            lsp.hover_provider = Some(Rc::new(PhpHoverProvider {
                index: completions.clone(),
                session: completion_session.clone(),
            }));
            // After `->`/`::` the menu's query starts with the operator.
            lsp.set_completion_highlighter(Rc::new(|query, item| {
                highlight_characters(query.trim_start_matches(['-', '>', ':', '?']), item)
            }));
            editor.create_line_decorations_collection(error_dots.clone(), cx);
            editor
        });
        let edits = cx.subscribe(&editor, |tab, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                tab.clear_editor_marks(cx);
                cx.emit(TabEvent::Edited);
                cx.notify();
            }
        });
        let results_focus = cx.focus_handle();
        let focus = [
            cx.on_focus_in(&results_focus, window, |_, _, cx| cx.notify()),
            cx.on_focus_out(&results_focus, window, |_, _, _, cx| cx.notify()),
        ];
        let output_find = cx.new(|cx| InputState::new(window, cx).placeholder("Find in output"));
        let find_changes = cx.subscribe(&output_find, |_, _, _: &InputEvent, cx| cx.notify());
        let mut tab = Self {
            editor,
            runtime,
            spec,
            title: None,
            timeout: None,
            baseline: code.to_owned(),
            session: SessionSlot::Closed,
            warm: WarmState::Booting,
            run: RunState::default(),
            view: ResultView::default(),
            runs: VecDeque::new(),
            views: HashMap::new(),
            shown: None,
            viewing: None,
            next_number: 1,
            run_id: 0,
            cancel: None,
            pending: None,
            run_task: None,
            open_task: None,
            worker_task: None,
            ticker: None,
            run_pressed: None,
            completions,
            completion_session,
            completions_built: None,
            completions_task: None,
            layout: Layout::default(),
            split: cx.new(|_| ResizableState::default()),
            stack: cx.new(|_| ResizableState::default()),
            measured: Rc::default(),
            stacked_height: EDITOR_STACKED_HEIGHT,
            results_focus,
            output_find,
            _edits: edits,
            _find_changes: find_changes,
            error_dots,
            _focus: focus,
        };
        if open {
            tab.ensure_open(cx);
        }
        tab
    }

    /// Starts opening the session if it hasn't been.
    pub fn ensure_open(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.session, SessionSlot::Closed) {
            return;
        }
        self.session = SessionSlot::Opening;
        self.warm = WarmState::Booting;
        let runtime = self.runtime.clone();
        let spec = self.spec.clone();
        let opening = cx.background_spawn(async move { runtime.open(spec) });
        self.open_task = Some(cx.spawn(async move |this, cx| {
            let opened = opening.await;
            let _ = this.update(cx, |tab, cx| tab.opened(opened, cx));
        }));
        cx.notify();
    }

    /// Points the tab at another target: stops any run and opens a new session.
    pub fn set_spec(&mut self, spec: TargetSpec, cx: &mut Context<Self>) {
        self.spec = spec;
        self.reopen(cx);
    }

    /// Drops the session and opens a fresh one (e.g. after the PHP setting changed).
    pub fn reopen(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
        self.run_id += 1;
        self.run_task = None;
        if self.is_running() {
            self.pending = None;
            self.deliver(cancelled(), cx);
        }
        self.session = SessionSlot::Closed;
        self.worker_task = None;
        *self.completion_session.borrow_mut() = None;
        self.ensure_open(cx);
    }

    pub fn code(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }

    /// Edited since it was loaded or last run.
    pub fn is_dirty(&self, cx: &App) -> bool {
        self.editor.read(cx).value().as_ref() != self.baseline
    }

    pub fn set_code(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        let code = code.to_owned();
        self.editor
            .update(cx, |editor, cx| editor.replace_all(code, window, cx));
        cx.emit(TabEvent::Edited);
        cx.notify();
    }

    /// Inserts `text` at the cursor.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.editor
            .update(cx, |editor, cx| editor.insert(text, window, cx));
        cx.emit(TabEvent::Edited);
        cx.notify();
    }

    fn opened(
        &mut self,
        opened: Result<Session, tinker_core::runtime::OpenError>,
        cx: &mut Context<Self>,
    ) {
        match opened {
            Ok(session) => {
                let session = Arc::new(session);
                self.session = SessionSlot::Open(session.clone());
                *self.completion_session.borrow_mut() = Some(session.clone());
                self.watch_worker(cx);
                self.refresh_completions(cx);
                if let Some(code) = self.pending.take() {
                    self.start(session, code, cx);
                }
            }
            Err(error) => {
                let reason = error.to_string();
                self.session = SessionSlot::Failed(reason.clone());
                self.warm = WarmState::Failed(reason.clone());
                if self.pending.take().is_some() {
                    self.finish_without_php(reason, cx);
                }
            }
        }
        cx.notify();
    }

    /// Rebuilds the completion index for this tab's target off the UI thread.
    pub fn refresh_completions(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let info = session.info();
        let project = info
            .project
            .as_ref()
            .filter(|_| info.local)
            .map(PathBuf::from);
        let php = info.local.then(|| PathBuf::from(&info.php));
        let storage = self.runtime.storage().clone();
        self.completions_built = Some(Instant::now());
        let building = cx.background_spawn(async move {
            sources::build(&sources::Inputs {
                snippets: storage.snippets(project.as_deref()),
                cache_dir: storage.cache_dir().join("completion"),
                project,
                php,
            })
        });
        self.completions_task = Some(cx.spawn(async move |this, cx| {
            let index = Arc::new(building.await);
            let _ = this.update(cx, |tab, _| *tab.completions.borrow_mut() = index);
        }));
    }

    /// Sends `action` to the open completion menu (Tab accepts like Enter); false when closed.
    fn route_to_menu(
        &mut self,
        action: Box<dyn Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.editor.update(cx, |editor, cx| {
            editor.completion_menu_state().open && editor.route_overlay_action(action, window, cx)
        })
    }

    pub fn session(&self) -> Option<&Arc<Session>> {
        match &self.session {
            SessionSlot::Open(session) => Some(session),
            _ => None,
        }
    }

    /// Project root as PHP sees it.
    pub fn spec_project(&self) -> Option<&str> {
        self.session()
            .and_then(|s| s.info().project.as_deref())
            .or(self.spec.project.as_deref())
    }

    /// The code of the run being shown.
    pub fn ran_code(&self) -> String {
        self.shown
            .and_then(|n| self.record(n))
            .map(|r| r.code.clone())
            .unwrap_or_default()
    }

    pub fn record(&self, number: u32) -> Option<&RunRecord> {
        self.runs.iter().find(|r| r.number == number)
    }

    fn record_mut(&mut self, number: u32) -> Option<&mut RunRecord> {
        self.runs.iter_mut().find(|r| r.number == number)
    }

    pub fn latest(&self) -> Option<&RunRecord> {
        self.runs.back()
    }

    /// A run's state, wherever it is kept.
    pub fn state_of(&self, number: u32) -> Option<&RunState> {
        if self.shown == Some(number) {
            return Some(&self.run);
        }
        self.record(number).map(|r| &r.state)
    }

    fn state_of_mut(&mut self, number: u32) -> Option<&mut RunState> {
        if self.shown == Some(number) {
            return Some(&mut self.run);
        }
        self.record_mut(number).map(|r| &mut r.state)
    }

    /// The newest run's state.
    pub fn latest_state(&self) -> Option<&RunState> {
        self.state_of(self.latest()?.number)
    }

    /// The newest run is still going.
    pub fn is_running(&self) -> bool {
        self.latest_state().is_some_and(RunState::is_running)
    }

    /// The previous run, dimmed while the newest one hasn't sent anything yet.
    pub fn stale(&self) -> Option<(u32, u32)> {
        let latest = self.latest()?;
        let shown = self.shown?;
        (self.viewing.is_none() && !latest.heard && shown != latest.number)
            .then_some((shown, latest.number))
    }

    /// Shows run `number` with the view state it had.
    pub fn show_run(&mut self, number: u32, cx: &mut Context<Self>) {
        if self.record(number).is_none() {
            return;
        }
        self.viewing = (self.latest().map(|r| r.number) != Some(number)).then_some(number);
        if self.shown == Some(number) {
            cx.notify();
            return;
        }
        let section = self.view.section;
        if let Some(shown) = self.shown.take() {
            let state = std::mem::take(&mut self.run);
            let view = std::mem::take(&mut self.view);
            if let Some(record) = self.record_mut(shown) {
                record.state = state;
                self.views.insert(shown, view);
            }
        }
        let record = self.record_mut(number).expect("record checked above");
        self.run = std::mem::take(&mut record.state);
        self.view = self.views.remove(&number).unwrap_or_default();
        self.view.section = section;
        self.shown = Some(number);
        self.set_diagnostics(cx);
        cx.notify();
    }

    pub fn back_to_latest(&mut self, cx: &mut Context<Self>) {
        if let Some(latest) = self.latest().map(|r| r.number) {
            self.show_run(latest, cx);
        }
    }

    /// Puts the viewed run's code back in the editor.
    pub fn restore_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(code) = self
            .viewing
            .and_then(|n| self.record(n))
            .map(|r| r.code.clone())
        {
            self.set_code(&code, window, cx);
        }
    }

    /// Pins the shown run on `card`, or unpins it when that card is already pinned.
    pub fn toggle_pin(&mut self, card: usize, cx: &mut Context<Self>) {
        if let Some(number) = self.shown {
            self.set_pin(number, card, cx);
        }
    }

    fn set_pin(&mut self, number: u32, card: usize, cx: &mut Context<Self>) {
        if let Some(record) = self.record_mut(number) {
            record.pinned = (record.pinned != Some(card)).then_some(card);
            cx.emit(TabEvent::PinsChanged);
            cx.notify();
        }
    }

    /// The pinned card of the run being shown.
    pub fn shown_pin(&self) -> Option<usize> {
        self.shown.and_then(|n| self.record(n)?.pinned)
    }

    pub fn unpin(&mut self, number: u32, cx: &mut Context<Self>) {
        if let Some(card) = self.record(number).and_then(|r| r.pinned) {
            self.set_pin(number, card, cx);
        }
    }

    /// Pinned runs as saved with the tab.
    pub fn saved_pins(&self) -> Vec<SavedRun> {
        self.runs
            .iter()
            .filter(|r| r.pinned.is_some())
            .filter_map(|r| Some(r.to_saved(self.state_of(r.number)?)))
            .collect()
    }

    /// Puts saved pinned runs back in the strip.
    pub fn restore_pins(&mut self, saved: &[SavedRun]) {
        for run in saved {
            if self.record(run.number).is_none() {
                self.runs.push_back(RunRecord::from_saved(run));
            }
        }
        self.runs.make_contiguous().sort_by_key(|r| r.number);
        self.next_number = self.runs.back().map_or(1, |r| r.number + 1);
    }

    pub fn run(&mut self, cx: &mut Context<Self>) {
        let code = self.code(cx);
        self.run_code(code.clone(), code, cx);
    }

    /// Runs only the lines the selection touches (the cursor's line without one).
    pub fn run_selection(&mut self, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let code = selected_lines(&editor.value(), editor.selected_range());
        let text = self.code(cx);
        self.run_code(code, text, cx);
    }

    /// Runs run `number`'s code again, leaving the editor as it is.
    pub fn rerun(&mut self, number: u32, cx: &mut Context<Self>) {
        if let Some(code) = self.record(number).map(|r| r.code.clone()) {
            self.run_code(code.clone(), code, cx);
        }
    }

    /// Starts a new run of `code`; `text` is the code it is recorded with.
    fn run_code(&mut self, code: String, text: String, cx: &mut Context<Self>) {
        if self.is_running() {
            return;
        }
        if self.viewing.is_some() {
            self.back_to_latest(cx);
        }
        self.baseline = self.code(cx);
        let number = self.next_number;
        self.next_number += 1;
        self.runs.push_back(RunRecord::new(number, text));
        self.evict();
        if self.shown.is_none_or(|n| self.record(n).is_none()) {
            self.shown = None;
            self.show_run(number, cx);
        }
        self.clear_editor_marks(cx);
        self.run_pressed = Some(std::time::Instant::now());
        self.start_ticker(cx);
        match &self.session {
            SessionSlot::Open(session) => self.start(session.clone(), code, cx),
            SessionSlot::Opening => self.pending = Some(code),
            SessionSlot::Closed => {
                self.pending = Some(code);
                self.ensure_open(cx);
            }
            SessionSlot::Failed(reason) => self.finish_without_php(reason.clone(), cx),
        }
        cx.notify();
    }

    /// Re-renders while running so the elapsed time counts up. Off in unit tests, where a
    /// repeating timer would keep `run_until_parked` from ever parking.
    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let running = this
                    .update(cx, |tab, cx| {
                        cx.notify();
                        tab.is_running()
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        }));
    }

    fn report_render_time(&mut self, window: &mut Window) {
        if self.is_running() || !crate::app::timing_enabled() {
            return;
        }
        let Some(pressed) = self.run_pressed.take() else {
            return;
        };
        let total = self.run.summary.as_ref().map(|s| s.timings.total);
        window.on_next_frame(move |_, _| {
            eprintln!(
                "[timing] run pressed -> results painted in {:?} (runtime {:?})",
                pressed.elapsed(),
                total.unwrap_or_default()
            );
        });
    }

    /// Drops the oldest unpinned runs beyond [`MAX_RUNS`].
    fn evict(&mut self) {
        while self.runs.iter().filter(|r| r.pinned.is_none()).count() > MAX_RUNS {
            let Some(at) = self.runs.iter().position(|r| r.pinned.is_none()) else {
                break;
            };
            if let Some(record) = self.runs.remove(at) {
                self.views.remove(&record.number);
                if self.shown == Some(record.number) {
                    self.shown = None;
                    self.run = RunState::default();
                    self.view = ResultView::default();
                }
            }
        }
    }

    fn finish_without_php(&mut self, reason: String, cx: &mut Context<Self>) {
        self.deliver(
            RunEvent::Finished(RunSummary {
                outcome: Outcome::Failed(reason),
                timings: Timings::default(),
                stderr: String::new(),
                ready: None,
            }),
            cx,
        );
    }

    /// Applies an app-made event to the newest run.
    fn deliver(&mut self, event: RunEvent, cx: &mut Context<Self>) {
        if let Some(number) = self.latest().map(|r| r.number) {
            self.receive(number, event, cx);
        }
    }

    /// Applies `event` to run `number`, showing it once it sends its first output.
    fn receive(&mut self, number: u32, event: RunEvent, cx: &mut Context<Self>) {
        let Some(record) = self.record_mut(number) else {
            return;
        };
        let starting = matches!(
            event,
            RunEvent::Started { .. } | RunEvent::Event(Event::Ready(_))
        );
        if !record.heard && !starting {
            record.heard = true;
            if self.viewing.is_none() && self.shown != Some(number) {
                self.show_run(number, cx);
            }
        }
        if let Some(state) = self.state_of_mut(number) {
            state.apply(event);
        }
    }

    fn start(&mut self, session: Arc<Session>, code: String, cx: &mut Context<Self>) {
        self.run_id += 1;
        let run_id = self.run_id;
        let number = self.latest().map_or(0, |r| r.number);
        let (tx, mut events) = futures::channel::mpsc::unbounded();
        let timeout = self.timeout.unwrap_or_else(|| session.timeout());
        self.cancel = Some(session.run_with(&code, timeout, move |event| {
            let _ = tx.unbounded_send(event);
        }));
        self.run_task = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                let mut batch = vec![event];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                let applied =
                    this.update(cx, |tab, cx| tab.apply(run_id, number, batch, &code, cx));
                if applied.is_err() {
                    break;
                }
            }
        }));
    }

    fn apply(
        &mut self,
        run_id: u64,
        number: u32,
        events: Vec<RunEvent>,
        code: &str,
        cx: &mut Context<Self>,
    ) {
        if run_id != self.run_id {
            return;
        }
        for event in events {
            if let RunEvent::Finished(summary) = &event {
                self.cancel = None;
                if self
                    .completions_built
                    .is_some_and(|built| built.elapsed() > COMPLETIONS_STALE)
                {
                    self.refresh_completions(cx);
                }
                self.record_history(code, summary, cx);
            }
            self.receive(number, event, cx);
        }
        if !self.is_running() {
            self.set_diagnostics(cx);
        }
        cx.notify();
    }

    /// Appends the run to the target's history, with its connection and environment.
    fn record_history(&self, code: &str, summary: &RunSummary, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let key = session.info().history_key.clone();
        let connection = &self.spec.connection;
        let entry = HistoryEntry {
            code: code.to_owned(),
            time: crate::history::now_ms(),
            status: summary.outcome.as_str().to_owned(),
            duration_ms: summary
                .timings
                .php_ms
                .unwrap_or(summary.timings.total.as_secs_f64() * 1000.0),
            connection: (!connection.is_local()).then(|| connection.name.clone()),
            env: connection.env,
            ..HistoryEntry::default()
        };
        let storage = self.runtime.storage().clone();
        let write =
            cx.background_spawn(async move { storage.append_history(key.as_deref(), entry) });
        cx.spawn(async move |this, cx| {
            if write.await.is_ok() {
                let _ = this.update(cx, |_, cx| cx.emit(TabEvent::HistoryRecorded));
            }
        })
        .detach();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        } else if self.pending.take().is_some() {
            self.deliver(cancelled(), cx);
        }
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.run.clear();
        self.view.reset();
        self.set_diagnostics(cx);
        cx.notify();
    }

    /// Follows the session's warm worker until the session is replaced.
    fn watch_worker(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session().cloned() else {
            return;
        };
        self.warm = session.warm_state();
        let (tx, mut states) = futures::channel::mpsc::unbounded();
        session.watch_worker(move |state| {
            let _ = tx.unbounded_send(state);
        });
        let watched = Arc::downgrade(&session);
        self.worker_task = Some(cx.spawn(async move |this, cx| {
            while let Some(state) = states.next().await {
                let updated = this.update(cx, |tab, cx| {
                    let current = tab.session().map(Arc::downgrade);
                    if current.is_some_and(|s| s.ptr_eq(&watched)) {
                        tab.warm = state;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        }));
    }

    #[cfg(test)]
    pub fn gutter_marks(&self, cx: &App) -> Vec<LineDecoration> {
        self.error_dots.line_decorations(0..usize::MAX, cx)
    }

    #[cfg(test)]
    pub fn warm(&self) -> &WarmState {
        &self.warm
    }

    /// The header's worker indicator: session state, then running, then the warm worker.
    pub fn worker(&self) -> WorkerState {
        match &self.session {
            SessionSlot::Closed | SessionSlot::Opening if self.spec.connection.is_local() => {
                WorkerState::Warming
            }
            SessionSlot::Closed | SessionSlot::Opening => WorkerState::Connecting,
            SessionSlot::Failed(reason) => WorkerState::Failed(reason.clone()),
            SessionSlot::Open(_) if self.is_running() => WorkerState::Running,
            SessionSlot::Open(_) => match &self.warm {
                WarmState::Booting => WorkerState::Warming,
                WarmState::Ready { .. } | WarmState::Idle => WorkerState::Ready,
                WarmState::Failed(reason) => WorkerState::Failed(reason.clone()),
            },
        }
    }

    /// Marks the error and warning lines in the editor.
    fn set_diagnostics(&self, cx: &mut Context<Self>) {
        let mut diagnostics = Vec::new();
        let mark = |line: u32, message: &str, severity: DiagnosticSeverity| {
            let line = line.saturating_sub(1);
            Diagnostic::new(
                Position::new(line, 0)..Position::new(line + 1, 0),
                message.to_owned(),
            )
            .with_severity(severity)
        };
        if let Some(error) = &self.run.error
            && let Some(line) = error.exception.editor_line
        {
            let message = format!("{}: {}", error.exception.class, error.exception.message);
            diagnostics.push(mark(line, &message, DiagnosticSeverity::Error));
        }
        *self.error_dots.0.borrow_mut() = self
            .run
            .error
            .as_ref()
            .and_then(|error| error.exception.editor_line)
            .map(|line| line.saturating_sub(1) as usize)
            .into_iter()
            .collect();
        for warning in &self.run.warnings {
            if let Some(line) = warning.editor_line {
                diagnostics.push(mark(line, &warning.message, DiagnosticSeverity::Warning));
            }
        }
        self.editor.update(cx, |editor, cx| {
            if let Some(set) = editor.diagnostics_mut() {
                set.clear();
                set.extend(diagnostics);
            }
            editor.clear_diagnostic_popover(cx);
            editor.clear_hover_state(cx);
            cx.notify();
        });
    }

    /// Drops the last run's markers and any popover showing one, which no longer match the code.
    fn clear_editor_marks(&self, cx: &mut Context<Self>) {
        let dotted = !std::mem::take(&mut *self.error_dots.0.borrow_mut()).is_empty();
        self.editor.update(cx, |editor, cx| {
            let marked = dotted || editor.diagnostics().is_some_and(|set| !set.is_empty());
            if let Some(set) = editor.diagnostics_mut() {
                set.clear();
            }
            editor.clear_diagnostic_popover(cx);
            if marked {
                cx.notify();
            }
        });
    }

    pub fn toggle_row(&mut self, card: usize, path: &str, expanded: bool, cx: &mut Context<Self>) {
        self.view
            .expansions
            .entry(card)
            .or_default()
            .set(path, !expanded);
        cx.notify();
    }

    pub fn show_more(&mut self, card: usize, path: &str, cx: &mut Context<Self>) {
        self.view
            .expansions
            .entry(card)
            .or_default()
            .show_more(path);
        cx.notify();
    }

    /// Highlights object `id` and scrolls to where it is shown in full.
    pub fn follow_ref(&mut self, id: u64, cx: &mut Context<Self>) {
        self.view.highlighted = Some(id);
        let found =
            self.run.cards.iter().enumerate().find_map(|(card, c)| {
                value_tree::find_object(&c.value, id).map(|path| (card, path))
            });
        if let Some((card, path)) = found {
            let expansion = self.view.expansions.entry(card).or_default();
            expansion.reveal(&path);
            let revealed = self.view.revealed.contains(&card);
            let rows = value_tree::rows(&self.run.cards[card].value, expansion, revealed);
            if let Some(row) = rows.iter().position(|r| r.path == path) {
                self.view.pending_scroll = Some((card, row));
                self.view.modes.insert(card, CardMode::Tree);
            }
        }
        cx.notify();
    }

    /// Creates table state for result cards the runner marked as tables.
    fn ensure_tables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (index, card) in self.run.cards.iter().enumerate() {
            self.view.tree_scrolls.entry(index).or_default();
            if self.view.tables.contains_key(&index) {
                continue;
            }
            let Some(data) = TableData::from_node(&card.value) else {
                continue;
            };
            let hidden = data.hidden.len();
            let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter rows"));
            let changes = cx.subscribe(&filter, move |tab, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(table) = tab.view.tables.get_mut(&index)
                {
                    table.refresh(cx);
                    table.selected = None;
                    cx.notify();
                }
            });
            let view = Rc::new((0..data.rows.len()).collect());
            self.view.tables.insert(
                index,
                TableUi {
                    widths: data.column_chars(),
                    data: Rc::new(data),
                    hidden,
                    sort: None,
                    filter,
                    view,
                    selected: None,
                    column: None,
                    scroll: UniformListScrollHandle::new(),
                    h_scroll: ScrollHandle::new(),
                    _filter_changes: changes,
                },
            );
        }
    }

    fn apply_pending_scroll(&mut self, cx: &App) {
        let Some((card, row)) = self.view.pending_scroll.take() else {
            return;
        };
        let child = crate::views::result::leading_children(self) + card;
        let expansion = self.view.expansions.get(&card).cloned().unwrap_or_default();
        let revealed = self.view.revealed.contains(&card);
        let rows =
            crate::views::result::tree_rows(&self.run.cards[card].value, &expansion, revealed)
                .len();
        let scroll = &self.view.scroll;
        if rows > crate::views::result::TREE_VIRTUAL_ROWS {
            if let Some(tree) = self.view.tree_scrolls.get(&card) {
                tree.scroll_to_item(row, ScrollStrategy::Center);
            }
            scroll.scroll_to_item(child);
            return;
        }
        let Some(card_bounds) = scroll.bounds_for_item(child) else {
            scroll.scroll_to_item(child);
            return;
        };
        let viewport = scroll.bounds();
        let offset = scroll.offset();
        let top = card_bounds.origin.y - viewport.origin.y - offset.y;
        let target = top + px(30.) + crate::views::result::row_height(cx) * row as f32;
        let y = (target - viewport.size.height / 3.)
            .max(px(0.))
            .min(scroll.max_offset().y);
        scroll.set_offset(point(offset.x, -y));
    }

    pub fn sort_table(&mut self, card: usize, column: usize, cx: &mut Context<Self>) {
        if let Some(table) = self.view.tables.get_mut(&card) {
            table.sort = Sort::cycle(table.sort, column);
            table.refresh(cx);
            cx.notify();
        }
    }

    pub fn copy_table_csv(&self, card: usize, cx: &mut Context<Self>) {
        if let Some(table) = self.view.tables.get(&card) {
            let all = table.data.view(table.sort, "");
            cx.write_to_clipboard(ClipboardItem::new_string(table.data.csv(&all)));
        }
    }

    /// The card the results keys act on: the one picked with `[`/`]`, else the first table.
    pub fn key_card(&self) -> Option<usize> {
        let count = self.run.cards.len();
        if count == 0 {
            return None;
        }
        if let Some(card) = self.view.active_card.filter(|&card| card < count) {
            return Some(card);
        }
        if let Some(card) = self.view.expanded.filter(|&card| card < count) {
            return Some(card);
        }
        let table = (0..count).find(|&card| self.card_mode(card) == CardMode::Table);
        Some(table.unwrap_or(0))
    }

    /// The mode a card shows: the one picked, else Table for tabular values, else Tree.
    pub fn card_mode(&self, card: usize) -> CardMode {
        match self.view.modes.get(&card) {
            Some(&mode) if mode != CardMode::Table || self.view.tables.contains_key(&card) => mode,
            _ if self.view.tables.contains_key(&card) => CardMode::Table,
            _ => CardMode::Tree,
        }
    }

    pub fn set_card_mode(&mut self, card: usize, mode: CardMode, cx: &mut Context<Self>) {
        self.view.modes.insert(card, mode);
        cx.notify();
    }

    fn key_table(&mut self) -> Option<&mut TableUi> {
        let card = self.key_card()?;
        if self.card_mode(card) != CardMode::Table {
            return None;
        }
        self.view.tables.get_mut(&card)
    }

    pub fn is_revealed(&self, card: usize) -> bool {
        self.view.revealed.contains(&card)
    }

    /// Shows or masks a card's `$hidden` attributes, keeping its table's sort and filter.
    pub fn toggle_reveal(&mut self, card: usize, cx: &mut Context<Self>) {
        if !self.view.revealed.remove(&card) {
            self.view.revealed.insert(card);
        }
        let revealed = self.is_revealed(card);
        if let (Some(table), Some(value)) =
            (self.view.tables.get_mut(&card), self.run.cards.get(card))
        {
            let node = if revealed {
                value.value.revealed()
            } else {
                value.value.clone()
            };
            if let Some(data) = TableData::from_node(&node) {
                table.widths = data.column_chars();
                table.data = Rc::new(data);
                table.column = None;
                table.refresh(cx);
            }
        }
        cx.notify();
    }

    /// The card's value as it may be shown or copied: `$hidden` values only once revealed.
    pub fn shown_value(&self, card: usize) -> Option<tinker_core::protocol::Node> {
        let value = &self.run.cards.get(card)?.value;
        Some(if self.is_revealed(card) {
            value.revealed()
        } else {
            value.without_hidden()
        })
    }

    pub fn toggle_collapsed(&mut self, card: usize, cx: &mut Context<Self>) {
        if !self.view.collapsed.remove(&card) {
            self.view.collapsed.insert(card);
        }
        cx.notify();
    }

    pub fn expand_card(&mut self, card: usize, cx: &mut Context<Self>) {
        self.view.expanded = Some(card);
        self.view.active_card = Some(card);
        self.view.collapsed.remove(&card);
        cx.notify();
    }

    pub fn leave_expanded(&mut self, cx: &mut Context<Self>) {
        if let Some(card) = self.view.expanded.take() {
            let child = crate::views::result::leading_children(self) + card;
            self.view.scroll.scroll_to_item(child);
        }
        cx.notify();
    }

    /// Copies a card: its text form, or CSV in table mode.
    pub fn copy_card(&self, card: usize, cx: &mut Context<Self>) {
        if self.card_mode(card) == CardMode::Table {
            self.copy_table_csv(card, cx);
        } else if let Some(value) = self.shown_value(card) {
            cx.write_to_clipboard(ClipboardItem::new_string(crate::plain::value(&value)));
        }
    }

    /// Copies one tree row's value, or with `path_only` its PHP access path. Masked rows copy
    /// nothing.
    pub fn copy_value(&self, card: usize, path: &str, path_only: bool, cx: &mut Context<Self>) {
        let Some(c) = self.run.cards.get(card) else {
            return;
        };
        let revealed = self.is_revealed(card);
        if value_tree::is_secret_path(path) && !revealed {
            return;
        }
        let text = if path_only {
            let Some(access) = value_tree::access_path(&c.value, path, revealed) else {
                return;
            };
            format!(
                "{}{access}",
                crate::run_state::card_expression(&self.ran_code(), c)
            )
        } else {
            let Some(node) = value_tree::node_at(&c.value, path, revealed) else {
                return;
            };
            crate::table::copy_text(&if revealed {
                node.revealed()
            } else {
                node.without_hidden()
            })
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn move_row(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(table) = self.key_table() else {
            return;
        };
        let len = table.view.len();
        if len == 0 {
            return;
        }
        let at = table
            .selected
            .and_then(|row| table.view.iter().position(|&r| r == row));
        let next = match at {
            None if step < 0 => len - 1,
            None => 0,
            Some(at) => (at as isize + step).clamp(0, len as isize - 1) as usize,
        };
        table.selected = Some(table.view[next]);
        table.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn move_column(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(table) = self.key_table() else {
            return;
        };
        let len = table.data.columns.len();
        if len == 0 {
            return;
        }
        let next = match table.column {
            None => 0,
            Some(at) => (at as isize + step).clamp(0, len as isize - 1) as usize,
        };
        table.column = Some(next);
        cx.notify();
    }

    fn move_card(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(card) = self.key_card() else {
            return;
        };
        let last = self.run.cards.len() - 1;
        let next = (card as isize + step).clamp(0, last as isize) as usize;
        self.view.active_card = Some(next);
        let child = crate::views::result::leading_children(self) + next;
        self.view.scroll.scroll_to_item(child);
        cx.notify();
    }

    fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(table) = self.key_table() {
            let focus = table.filter.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
    }

    /// Esc in results: leaves an expanded card (keeping its filter), else clears the filter,
    /// and returns focus to the pane.
    fn results_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view.expanded.is_some() {
            self.leave_expanded(cx);
        } else if let Some(table) = self.key_table()
            && !table.filter.read(cx).value().is_empty()
        {
            let filter = table.filter.clone();
            filter.update(cx, |input, cx| input.set_value("", window, cx));
            if let Some(table) = self.key_table() {
                table.refresh(cx);
                table.selected = None;
            }
        }
        window.focus(&self.results_focus, cx);
        cx.notify();
    }

    fn copy_key_row(&mut self, cx: &mut Context<Self>) {
        if let Some(card) = self.key_card() {
            self.copy_table_row(card, cx);
        }
    }

    pub fn copy_table_row(&self, card: usize, cx: &mut Context<Self>) {
        if let Some(table) = self.view.tables.get(&card)
            && let Some(row) = table.selected
        {
            cx.write_to_clipboard(ClipboardItem::new_string(table.data.row_json(row)));
        }
    }

    /// Puts the editor cursor at the start of `line` (1-based) and focuses the editor.
    pub fn go_to_line(&mut self, line: u32, window: &mut Window, cx: &mut Context<Self>) {
        let position = Position::new(line.saturating_sub(1), 0);
        self.editor.update(cx, |editor, cx| {
            editor.set_cursor_position(position, window, cx);
        });
    }

    pub fn open_in_editor(&self, file: &str, line: u32) {
        let url = self.runtime.storage().settings().editor_link(file, line);
        if let Err(error) = open::that_detached(&url) {
            eprintln!("could not open {url}: {error}");
        }
    }
}

/// Unpinned runs a tab keeps.
pub const MAX_RUNS: usize = 10;

fn cancelled() -> RunEvent {
    RunEvent::Finished(RunSummary {
        outcome: Outcome::Cancelled,
        timings: Timings::default(),
        stderr: String::new(),
        ready: None,
    })
}

/// The whole lines `range` touches, after one newline per line above them so error lines
/// still match the editor.
pub fn selected_lines(text: &str, range: std::ops::Range<usize>) -> String {
    let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let mut end = range.end.max(range.start);
    if end > range.start && text[..end].ends_with('\n') {
        end -= 1;
    }
    let end = text[end..].find('\n').map_or(text.len(), |i| end + i);
    let above = text[..start].matches('\n').count();
    format!("{}{}", "\n".repeat(above), &text[start..end.max(start)])
}

pub const RUN_ID: &str = "run";
pub const CANCEL_ID: &str = "cancel";
const PLAY_FILLED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M7 4.5v15l12.5-7.5z" fill="currentColor" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/></svg>"#;
pub const CLEAR_ID: &str = "clear";
pub const ELAPSED_ID: &str = "elapsed";
pub const EDITOR_PATH_ID: &str = "editor-path";
pub const TARGET_CHIP_ID: &str = "target-chip";
pub const RESULTS_PANE_ID: &str = "results-pane";
pub const FOCUS_RING_ID: &str = "results-focus-ring";
pub const RESULTS_CONTEXT: &str = "Results";

/// Default editor width beside the results.
pub const EDITOR_WIDTH: Pixels = px(520.);
const EDITOR_MIN_WIDTH: Pixels = px(240.);
const EDITOR_STACKED_HEIGHT: Pixels = px(220.);
/// The results pane stacks under the editor below this width...
pub const STACK_BELOW: Pixels = px(440.);
/// ...and goes back beside it above this one.
pub const UNSTACK_ABOVE: Pixels = px(480.);

/// Where the results sit relative to the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    Side,
    Stacked,
}

/// The layout for a results pane `width` wide beside the editor, with hysteresis.
pub fn next_layout(current: Layout, width: Pixels) -> Layout {
    match current {
        Layout::Side if width < STACK_BELOW => Layout::Stacked,
        Layout::Stacked if width > UNSTACK_ABOVE => Layout::Side,
        other => other,
    }
}

/// The editor header's location: project path, `host:/path`, `/path in container` or
/// `scratch.php` for the sandbox.
pub fn location(spec: &TargetSpec) -> String {
    let connection = &spec.connection;
    let path = spec
        .project
        .as_deref()
        .or(connection.project_path.as_deref());
    match (&connection.kind, path) {
        (ConnectionKind::Local, Some(path)) => crate::views::workspace::path_label(path),
        (ConnectionKind::Local, None) => "scratch.php".into(),
        (ConnectionKind::Docker { container, .. }, Some(path)) => format!("{path} in {container}"),
        (ConnectionKind::Docker { container, .. }, None) => container.clone(),
        (ConnectionKind::Ssh { host, .. }, Some(path)) => format!("{host}:{path}"),
        (ConnectionKind::Ssh { host, .. }, None) => host.clone(),
    }
}

/// The narrow-mode chip standing in for the header's project/connection/PHP control.
pub fn target_label(spec: &TargetSpec, env: Environment) -> String {
    let name = if spec.connection.is_local() {
        crate::persist::tab_name(spec, None).0
    } else {
        spec.connection.name.clone()
    };
    match env {
        Environment::Production => format!("PROD {name}"),
        _ => name,
    }
}

impl Tab {
    /// Applies a measured results-pane width (beside the editor) to the layout.
    pub fn set_results_width(&mut self, width: Pixels) {
        self.layout = next_layout(self.layout, width);
    }

    /// The results pane's width as of the last frame.
    pub fn results_width(&self, cx: &App) -> Option<Pixels> {
        let size = self.measured.get()?;
        Some(match self.layout {
            Layout::Stacked => size.width,
            Layout::Side => {
                size.width
                    - self
                        .split
                        .read(cx)
                        .sizes()
                        .first()
                        .copied()
                        .unwrap_or(EDITOR_WIDTH)
            }
        })
    }

    fn update_layout(&mut self, cx: &mut Context<Self>) {
        let Some(size) = self.measured.get() else {
            return;
        };
        let editor = self
            .split
            .read(cx)
            .sizes()
            .first()
            .copied()
            .unwrap_or(EDITOR_WIDTH);
        let before = self.layout;
        self.set_results_width(size.width - editor);
        if before == Layout::Side && self.layout == Layout::Stacked {
            let share = (editor / size.width).clamp(0.25, 0.75);
            self.stacked_height = (size.height * share).max(px(120.));
            self.stack = cx.new(|_| ResizableState::default());
        }
    }

    fn elapsed(&self) -> String {
        let started = self.latest_state().and_then(|s| s.started);
        let elapsed = started.map(|s| s.elapsed()).unwrap_or_default();
        format!("{:.1} s", elapsed.as_secs_f64())
    }

    fn editor_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = theme::tokens(cx);
        let location = location(&self.spec);
        let mut header = div()
            .h_flex()
            .h(theme::PANE_HEADER)
            .flex_none()
            .gap_2()
            .px_2()
            .border_b_1()
            .border_color(tokens.border)
            .bg(tokens.bg)
            .text_size(theme::META_TEXT);
        if self.layout == Layout::Stacked {
            header = header.child(target_chip(
                &self.spec,
                crate::views::guard::tab_env(self),
                &tokens,
            ));
        }
        header = header
            .child(
                div()
                    .id(EDITOR_PATH_ID)
                    .test_support()
                    .aria_label(location.clone())
                    .min_w_0()
                    .flex_shrink(1.)
                    .truncate()
                    .text_color(tokens.muted)
                    .child(location)
                    .into_any_element(),
            )
            .child(div().flex_1());
        let button = if self.is_running() {
            let elapsed = self.elapsed();
            header = header.child(
                div()
                    .id(ELAPSED_ID)
                    .test_support()
                    .aria_label(elapsed.clone())
                    .flex_none()
                    .text_color(tokens.muted)
                    .child(elapsed)
                    .into_any_element(),
            );
            Button::new(CANCEL_ID)
                .danger()
                .outline()
                .small()
                .icon(IconName::Square)
                .label(with_key("Stop", "cancel_run", cx))
                .tooltip("Stop the run")
                .on_click(cx.listener(|tab, _, _, cx| tab.cancel(cx)))
        } else {
            let key = crate::app::shortcut("run", cx);
            Button::new(RUN_ID)
                .primary()
                .small()
                .icon(Icon::default().data(PLAY_FILLED))
                .label("Run")
                .accessibility_label(with_key("Run", "run", cx))
                .when(!key.is_empty(), |button| {
                    button.child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .opacity(0.72)
                            .child(key),
                    )
                })
                .tooltip(format!(
                    "Run the selection {}",
                    crate::app::shortcut("run_selection", cx)
                ))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(TabEvent::RunRequested)))
        };
        header.child(button).into_any_element()
    }

    fn editor_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .size_full()
            .child(self.editor_header(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .v_flex()
                    .capture_action(cx.listener(|tab, _: &IndentInline, window, cx| {
                        let accept = Enter {
                            secondary: false,
                            shift: false,
                        };
                        if tab.route_to_menu(Box::new(accept), window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_action(cx.listener(|tab, _: &OutdentInline, window, cx| {
                        tab.route_to_menu(Box::new(Escape), window, cx);
                    }))
                    .child(
                        Editor::new(&self.editor)
                            .text_size(cx.theme().mono_font_size)
                            .flex_1(),
                    ),
            )
            .into_any_element()
    }

    fn results_pane(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let tokens = theme::tokens(cx);
        let focused = self.results_focus.contains_focused(window, cx);
        let handle = self.results_focus.clone();
        div()
            .id(RESULTS_PANE_ID)
            .test_support()
            .aria_label(if focused { "focused" } else { "results" })
            .key_context(RESULTS_CONTEXT)
            .track_focus(&self.results_focus)
            .relative()
            .v_flex()
            .size_full()
            .bg(tokens.bg)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !handle.contains_focused(window, cx) {
                    window.focus(&handle, cx);
                }
            })
            .on_action(cx.listener(|tab, _: &ResultsUp, _, cx| tab.move_row(-1, cx)))
            .on_action(cx.listener(|tab, _: &ResultsDown, _, cx| tab.move_row(1, cx)))
            .on_action(cx.listener(|tab, _: &ResultsLeft, _, cx| tab.move_column(-1, cx)))
            .on_action(cx.listener(|tab, _: &ResultsRight, _, cx| tab.move_column(1, cx)))
            .on_action(cx.listener(|tab, _: &PreviousCard, _, cx| tab.move_card(-1, cx)))
            .on_action(cx.listener(|tab, _: &NextCard, _, cx| tab.move_card(1, cx)))
            .on_action(cx.listener(|tab, _: &FocusFilter, window, cx| tab.focus_filter(window, cx)))
            .on_action(cx.listener(|tab, _: &CopyRow, _, cx| tab.copy_key_row(cx)))
            .on_action(
                cx.listener(|tab, _: &ResultsEscape, window, cx| tab.results_escape(window, cx)),
            )
            .capture_action(cx.listener(|tab, _: &Escape, window, cx| {
                if !tab.results_focus.is_focused(window) {
                    cx.stop_propagation();
                    tab.results_escape(window, cx);
                }
            }))
            .child(result_panel(self, focused, window, cx))
            .when(focused, |s| {
                s.child(
                    div()
                        .id(FOCUS_RING_ID)
                        .test_support()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .border_color(tokens.accent_line)
                        .into_any_element(),
                )
            })
            .into_any_element()
    }
}

/// `Run ⌘R`, or just `Run` when the command is unbound.
/// Asset path of the gutter dot on the failing line.
pub const ERROR_DOT: &str = "icons/tinker-error-dot.svg";
pub const ERROR_DOT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="5" fill="currentColor"/></svg>"#;

/// Puts a dot in the gutter on the rows of the last run's error.
#[derive(Default)]
pub struct ErrorDots(RefCell<Vec<usize>>);

impl LineDecorationProvider for ErrorDots {
    fn line_decorations(&self, rows: std::ops::Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let color = theme::tokens(cx).danger;
        self.0
            .borrow()
            .iter()
            .filter(|row| rows.contains(*row))
            .map(|&row| LineDecoration::new(row).with_gutter_icon(ERROR_DOT, color))
            .collect()
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}

/// Swaps gpui-kit's PHP grammar, which needs a leading `<?php` to see any PHP, for the
/// PHP-only one, where the tag is optional as it is in a tab.
pub fn register_php_grammar() {
    use gpui_kit::component::highlighter::{LanguageConfig, LanguageRegistry};
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        LanguageRegistry::singleton().register(
            "php",
            &LanguageConfig::new(
                "php",
                tree_sitter_php::LANGUAGE_PHP_ONLY.into(),
                Vec::new(),
                tree_sitter_php::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
        );
    });
}

fn with_key(label: &str, command: &str, cx: &App) -> String {
    let key = crate::app::shortcut(command, cx);
    if key.is_empty() {
        label.to_owned()
    } else {
        format!("{label} {key}")
    }
}

fn target_chip(spec: &TargetSpec, env: Environment, tokens: &theme::Palette) -> AnyElement {
    let label = target_label(spec, env);
    let name = if spec.connection.is_local() {
        crate::persist::tab_name(spec, None).0
    } else {
        spec.connection.name.clone()
    };
    let local = spec.connection.is_local();
    div()
        .id(TARGET_CHIP_ID)
        .test_support()
        .aria_label(label)
        .h_flex()
        .h(px(24.))
        .flex_none()
        .gap_2()
        .px_2()
        .rounded(theme::RADIUS)
        .bg(tokens.surface_2)
        .text_color(tokens.fg)
        .cursor_pointer()
        .when(env == Environment::Production, |s| {
            s.child(div().font_semibold().child("PROD"))
        })
        .when(env == Environment::Staging, |s| {
            s.child(div().size(px(7.)).rounded_full().bg(tokens.staging))
        })
        .child(div().max_w(px(160.)).truncate().child(name))
        .child(
            div()
                .text_color(tokens.muted)
                .child(theme::icon(IconName::ChevronDown, px(12.))),
        )
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            if local {
                window.dispatch_action(Box::new(crate::app::ShowProjects), cx);
            } else {
                window.dispatch_action(Box::new(crate::app::ShowConnections), cx);
            }
        })
        .into_any_element()
}

impl Render for Tab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_tables(window, cx);
        self.report_render_time(window);
        self.apply_pending_scroll(cx);
        self.update_layout(cx);
        let editor = self.editor_pane(cx);
        let results = self.results_pane(window, cx);
        let body = match self.layout {
            Layout::Side => h_resizable("split")
                .with_state(&self.split)
                .child(
                    resizable_panel()
                        .size(EDITOR_WIDTH)
                        .size_range(EDITOR_MIN_WIDTH..Pixels::MAX)
                        .fixed()
                        .child(editor),
                )
                .child(resizable_panel().child(results))
                .into_any_element(),
            Layout::Stacked => v_resizable("stack")
                .with_state(&self.stack)
                .child(
                    resizable_panel()
                        .size(self.stacked_height)
                        .fixed()
                        .child(editor),
                )
                .child(resizable_panel().child(results))
                .into_any_element(),
        };
        let measured = self.measured.clone();
        div().relative().size_full().child(body).child(
            canvas(
                move |bounds, window, _| {
                    if measured.replace(Some(bounds.size)) != Some(bounds.size) {
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Layout, location, next_layout, selected_lines, target_label};
    use gpui_kit::px;
    use tinker_core::runtime::TargetSpec;
    use tinker_core::transport::{Connection, ConnectionKind, Environment};

    fn connection(kind: ConnectionKind, env: Option<Environment>) -> Connection {
        Connection {
            name: "prod-web-1".into(),
            kind,
            project_path: Some("/var/www/html".into()),
            php: None,
            env,
            confirm_writes: false,
        }
    }

    #[test]
    fn locations_name_where_the_code_runs() {
        assert_eq!(location(&TargetSpec::sandbox()), "scratch.php");
        assert_eq!(location(&TargetSpec::local("/srv/app")), "/srv/app");
        let docker = ConnectionKind::Docker {
            container: "shop-php-1".into(),
            user: None,
        };
        let spec = TargetSpec::connection(connection(docker, None));
        assert_eq!(location(&spec), "/var/www/html in shop-php-1");
        let ssh = ConnectionKind::Ssh {
            host: "deploy@host".into(),
            port: None,
            batch_mode: true,
        };
        let spec = TargetSpec::connection(connection(ssh, Some(Environment::Production)));
        assert_eq!(location(&spec), "deploy@host:/var/www/html");
        assert_eq!(
            target_label(&spec, Environment::Production),
            "PROD prod-web-1"
        );
    }

    #[test]
    fn selections_run_whole_lines_in_place() {
        let code = "<?php\n$a = 1;\n$b = 2;\n$a + $b";
        let at = |s: &str| code.find(s).unwrap();
        assert_eq!(selected_lines(code, at("1;")..at("1;")), "\n$a = 1;");
        assert_eq!(
            selected_lines(code, at("= 1")..at("2;")),
            "\n$a = 1;\n$b = 2;"
        );
        assert_eq!(selected_lines(code, at("$a =")..at("$b")), "\n$a = 1;");
        assert_eq!(
            selected_lines(code, code.len()..code.len()),
            "\n\n\n$a + $b"
        );
    }

    #[test]
    fn stacking_has_hysteresis() {
        let mut layout = Layout::Side;
        layout = next_layout(layout, px(460.));
        assert_eq!(layout, Layout::Side);
        layout = next_layout(layout, px(430.));
        assert_eq!(layout, Layout::Stacked);
        layout = next_layout(layout, px(460.));
        assert_eq!(layout, Layout::Stacked);
        layout = next_layout(layout, px(490.));
        assert_eq!(layout, Layout::Side);
    }
}
