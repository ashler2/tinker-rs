use crate::run_state::RunState;
use crate::value_tree::Expansion;
use crate::views::result::result_panel;
use futures::StreamExt;
use gpui_kit::base::input::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::StyledExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Editor, EditorState, Position};
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tinker_core::runtime::{
    CancelHandle, Outcome, RunEvent, RunSummary, Runtime, Session, TargetSpec, Timings, WarmState,
};

pub enum SessionSlot {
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

/// Per-run UI state of the result panel (what's expanded, which section is showing).
#[derive(Debug, Default)]
pub struct ResultView {
    pub section: Section,
    pub plain: bool,
    pub expansions: HashMap<usize, Expansion>,
    pub open_vendor_groups: HashSet<usize>,
    pub highlighted: Option<u64>,
}

impl ResultView {
    fn reset(&mut self) {
        *self = Self {
            section: self.section,
            plain: self.plain,
            ..Self::default()
        };
    }
}

/// One editor with its own target, session and results.
pub struct Tab {
    pub editor: Entity<EditorState>,
    pub runtime: Runtime,
    pub spec: TargetSpec,
    pub session: SessionSlot,
    pub warm: WarmState,
    pub run: RunState,
    pub view: ResultView,
    ran_code: String,
    run_id: u64,
    cancel: Option<CancelHandle>,
    pending: Option<String>,
    run_task: Option<Task<()>>,
    _open_task: Task<()>,
}

impl Tab {
    pub fn new(
        runtime: Runtime,
        spec: TargetSpec,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("php")
                .default_value(code.to_owned())
        });
        let open_task = {
            let runtime = runtime.clone();
            let spec = spec.clone();
            let opening = cx.background_spawn(async move { runtime.open(spec) });
            cx.spawn(async move |this, cx| {
                let opened = opening.await;
                let _ = this.update(cx, |tab, cx| tab.opened(opened, cx));
            })
        };
        Self {
            editor,
            runtime,
            spec,
            session: SessionSlot::Opening,
            warm: WarmState::Booting,
            run: RunState::default(),
            view: ResultView::default(),
            ran_code: String::new(),
            run_id: 0,
            cancel: None,
            pending: None,
            run_task: None,
            _open_task: open_task,
        }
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
                self.watch_warm(cx);
                if let Some(code) = self.pending.take() {
                    self.start(session, code, cx);
                }
            }
            Err(error) => {
                let reason = error.to_string();
                self.session = SessionSlot::Failed(reason.clone());
                self.warm = WarmState::Failed(reason.clone());
                if self.pending.take().is_some() {
                    self.finish_without_php(reason);
                }
            }
        }
        cx.notify();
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

    /// A line of the code that was last run.
    pub fn editor_line(&self, line: u32) -> Option<&str> {
        self.ran_code
            .lines()
            .nth(line.checked_sub(1)? as usize)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    }

    pub fn run(&mut self, cx: &mut Context<Self>) {
        if self.run.is_running() {
            return;
        }
        let code = self.editor.read(cx).value().to_string();
        self.ran_code = code.clone();
        self.run = RunState::running();
        self.view.reset();
        self.set_diagnostics(cx);
        match &self.session {
            SessionSlot::Open(session) => self.start(session.clone(), code, cx),
            SessionSlot::Opening => self.pending = Some(code),
            SessionSlot::Failed(reason) => self.finish_without_php(reason.clone()),
        }
        cx.notify();
    }

    fn finish_without_php(&mut self, reason: String) {
        self.run.apply(RunEvent::Finished(RunSummary {
            outcome: Outcome::Failed(reason),
            timings: Timings::default(),
            stderr: String::new(),
            ready: None,
        }));
    }

    fn start(&mut self, session: Arc<Session>, code: String, cx: &mut Context<Self>) {
        self.run_id += 1;
        let run_id = self.run_id;
        let (tx, mut events) = futures::channel::mpsc::unbounded();
        self.cancel = Some(session.run_with(&code, session.timeout(), move |event| {
            let _ = tx.unbounded_send(event);
        }));
        self.warm = WarmState::Booting;
        self.run_task = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                let mut batch = vec![event];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                let applied = this.update(cx, |tab, cx| tab.apply(run_id, batch, &code, cx));
                if applied.is_err() {
                    break;
                }
            }
        }));
    }

    fn apply(&mut self, run_id: u64, events: Vec<RunEvent>, code: &str, cx: &mut Context<Self>) {
        if run_id != self.run_id {
            return;
        }
        for event in events {
            if let RunEvent::Finished(summary) = &event {
                self.cancel = None;
                if let Some(session) = self.session().cloned() {
                    let code = code.to_owned();
                    let summary = summary.clone();
                    cx.background_spawn(async move {
                        let _ = session.record_history(&code, &summary);
                    })
                    .detach();
                }
            }
            self.run.apply(event);
        }
        if !self.run.is_running() {
            self.set_diagnostics(cx);
            self.watch_warm(cx);
        }
        cx.notify();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        } else if self.pending.take().is_some() {
            self.run.apply(RunEvent::Finished(RunSummary {
                outcome: Outcome::Cancelled,
                timings: Timings::default(),
                stderr: String::new(),
                ready: None,
            }));
        }
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.run.clear();
        self.view.reset();
        self.set_diagnostics(cx);
        cx.notify();
    }

    fn watch_warm(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session().cloned() else {
            return;
        };
        self.warm = session.warm_state();
        let waiting =
            cx.background_spawn(async move { session.wait_until_warm(Duration::from_secs(120)) });
        cx.spawn(async move |this, cx| {
            let warm = waiting.await;
            let _ = this.update(cx, |tab, cx| {
                if !tab.run.is_running() {
                    tab.warm = warm;
                    cx.notify();
                }
            });
        })
        .detach();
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
            cx.notify();
        });
    }

    pub fn toggle_row(&mut self, card: usize, path: &str, cx: &mut Context<Self>) {
        self.view.expansions.entry(card).or_default().toggle(path);
        cx.notify();
    }

    pub fn open_in_editor(&self, file: &str, line: u32) {
        let url = self.runtime.storage().settings().editor_link(file, line);
        if let Err(error) = open::that_detached(&url) {
            eprintln!("could not open {url}: {error}");
        }
    }
}

pub const RUN_ID: &str = "run";
pub const CANCEL_ID: &str = "cancel";
pub const CLEAR_ID: &str = "clear";

impl Render for Tab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.run.is_running();
        let mut toolbar = div().h_flex().gap_2();
        toolbar = if running {
            toolbar.child(
                Button::new(CANCEL_ID)
                    .danger()
                    .label("Cancel")
                    .tooltip(format!(
                        "Stop the run ({})",
                        crate::app::shortcut_label(".")
                    ))
                    .on_click(cx.listener(|tab, _, _, cx| tab.cancel(cx))),
            )
        } else {
            toolbar.child(
                Button::new(RUN_ID)
                    .primary()
                    .label("Run")
                    .tooltip(format!(
                        "Run the code ({})",
                        crate::app::shortcut_label("R")
                    ))
                    .on_click(cx.listener(|tab, _, _, cx| tab.run(cx))),
            )
        };
        toolbar = toolbar.child(
            Button::new(CLEAR_ID)
                .ghost()
                .label("Clear")
                .tooltip(format!(
                    "Clear output ({})",
                    crate::app::shortcut_label("K")
                ))
                .on_click(cx.listener(|tab, _, _, cx| tab.clear(cx))),
        );

        div()
            .h_flex()
            .size_full()
            .gap_2()
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap_2()
                    .child(Editor::new(&self.editor).flex_1())
                    .child(toolbar),
            )
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(result_panel(self, cx)),
            )
    }
}
