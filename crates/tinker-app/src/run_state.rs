use crate::persist::SavedRun;
use crate::plain;
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime};
use tinker_core::protocol::{
    Done, Dump, ErrorEvent, Event, Node, Phase, Query, Ready, StackFrame, Warning,
};
use tinker_core::runtime::{Outcome, RunEvent, RunSummary, Timings};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Idle,
    Running,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    Dump,
    Result,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub kind: CardKind,
    pub line: Option<u32>,
    pub label: Option<String>,
    /// Call site when the dump came from a project file.
    pub file: Option<(String, u32)>,
    pub value: Node,
}

impl Card {
    /// `Result`, `dump` or `dump label`; the line is shown beside it.
    pub fn title(&self) -> String {
        match (self.kind, &self.label) {
            (CardKind::Result, _) => "Result".to_owned(),
            (CardKind::Dump, Some(label)) => format!("dump {label}"),
            (CardKind::Dump, None) => "dump".to_owned(),
        }
    }
}

/// What wrote a line to the Output stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamKind {
    /// `echo`/`print` output, and stdout that bypassed capture.
    Echo,
    /// A Laravel log message, with its PSR-3 level.
    Log(String),
    Stderr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamLine {
    /// When the app received it.
    pub at: SystemTime,
    pub kind: StreamKind,
    pub text: String,
}

impl StreamLine {
    /// The line as shown in the stream, without its timestamp: `[info] x`, `stderr: x`.
    pub fn label(&self) -> String {
        match &self.kind {
            StreamKind::Echo => self.text.clone(),
            StreamKind::Log(level) => format!("[{level}] {}", self.text),
            StreamKind::Stderr => format!("stderr: {}", self.text),
        }
    }
}

/// `10:51:07.112` in local time.
pub fn format_stamp(at: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(at)
        .format("%H:%M:%S%.3f")
        .to_string()
}

/// Identical warnings (same level, message and place) merged, in first-seen order.
#[derive(Debug, Clone, PartialEq)]
pub struct WarningGroup {
    pub warning: Warning,
    pub count: usize,
}

/// Everything one run produced, built up from its event stream.
#[derive(Debug, Clone, Default)]
pub struct RunState {
    pub status: Status,
    pub warm: Option<bool>,
    pub ready: Option<Ready>,
    pub cards: Vec<Card>,
    pub queries: Vec<Query>,
    /// Echo output, log messages and stderr, in arrival order.
    pub stream: Vec<StreamLine>,
    /// The last echo line has no newline yet, so the next echo continues it.
    echo_open: bool,
    pub warnings: Vec<Warning>,
    pub error: Option<ErrorEvent>,
    pub done: Option<Done>,
    pub summary: Option<RunSummary>,
    pub invalid: Vec<String>,
    pub started: Option<Instant>,
}

impl RunState {
    pub fn running() -> Self {
        Self {
            status: Status::Running,
            started: Some(Instant::now()),
            ..Self::default()
        }
    }

    pub fn is_running(&self) -> bool {
        self.status == Status::Running
    }

    /// Empties the output but keeps a run in progress running.
    pub fn clear(&mut self) {
        *self = Self {
            status: if self.is_running() {
                Status::Running
            } else {
                Status::Idle
            },
            ready: self.ready.take(),
            started: self.started,
            ..Self::default()
        };
    }

    pub fn apply(&mut self, event: RunEvent) {
        match event {
            RunEvent::Started { warm, ready } => {
                self.warm = Some(warm);
                self.ready = Some(ready);
            }
            RunEvent::Event(event) => self.apply_event(event),
            RunEvent::Raw(line) => self.push_echo(&format!("{line}\n")),
            RunEvent::Invalid { line, .. } => self.invalid.push(line),
            RunEvent::Finished(summary) => {
                let now = SystemTime::now();
                for line in summary.stderr.trim_end().lines() {
                    self.stream.push(StreamLine {
                        at: now,
                        kind: StreamKind::Stderr,
                        text: line.to_owned(),
                    });
                }
                if self.ready.is_none() {
                    self.ready = summary.ready.clone();
                }
                self.summary = Some(summary);
                self.status = Status::Finished;
            }
        }
    }

    fn apply_event(&mut self, event: Event) {
        match event {
            Event::Ready(ready) => self.ready = Some(ready),
            Event::Output { text } => self.push_echo(&text),
            Event::Dump(dump) => self.cards.push(Card {
                kind: CardKind::Dump,
                line: dump.line,
                label: dump.label,
                file: dump.file.zip(dump.file_line),
                value: dump.value,
            }),
            Event::Query(query) => self.queries.push(query),
            Event::Warning(warning) => self.warnings.push(warning),
            Event::Result { value } => self.cards.push(Card {
                kind: CardKind::Result,
                line: None,
                label: None,
                file: None,
                value,
            }),
            Event::Error(error) => self.error = Some(error),
            Event::Done(done) => self.done = Some(done),
            Event::Log { level, message, .. } => {
                self.echo_open = false;
                self.stream.push(StreamLine {
                    at: SystemTime::now(),
                    kind: StreamKind::Log(level),
                    text: message,
                });
            }
            Event::IntrospectResult(_) => {}
        }
    }

    fn push_echo(&mut self, text: &str) {
        let at = SystemTime::now();
        let mut parts = text.split('\n').peekable();
        while let Some(part) = parts.next() {
            let last = parts.peek().is_none();
            if last && part.is_empty() {
                self.echo_open = false;
                break;
            }
            match self.stream.last_mut() {
                Some(line) if self.echo_open && line.kind == StreamKind::Echo => {
                    line.text.push_str(part)
                }
                _ => self.stream.push(StreamLine {
                    at,
                    kind: StreamKind::Echo,
                    text: part.to_owned(),
                }),
            }
            self.echo_open = last;
        }
    }

    /// Echo output as printed.
    pub fn output_text(&self) -> String {
        let mut out = String::new();
        let echoes: Vec<&StreamLine> = self
            .stream
            .iter()
            .filter(|l| l.kind == StreamKind::Echo)
            .collect();
        for (i, line) in echoes.iter().enumerate() {
            out.push_str(&line.text);
            if i + 1 < echoes.len() || !self.echo_open {
                out.push('\n');
            }
        }
        out
    }

    pub fn warning_groups(&self) -> Vec<WarningGroup> {
        let mut groups: Vec<WarningGroup> = Vec::new();
        for warning in &self.warnings {
            match groups.iter_mut().find(|g| g.warning == *warning) {
                Some(group) => group.count += 1,
                None => groups.push(WarningGroup {
                    warning: warning.clone(),
                    count: 1,
                }),
            }
        }
        groups
    }

    pub fn outcome(&self) -> Option<&Outcome> {
        self.summary.as_ref().map(|s| &s.outcome)
    }

    pub fn result(&self) -> Option<&Node> {
        self.cards
            .iter()
            .find(|card| card.kind == CardKind::Result)
            .map(|card| &card.value)
    }

    pub fn stderr(&self) -> &str {
        self.summary.as_ref().map_or("", |s| s.stderr.trim_end())
    }

    pub fn query_time_ms(&self) -> f64 {
        self.queries.iter().fold(0.0, |total, q| total + q.time_ms)
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
            && self.queries.is_empty()
            && self.stream.is_empty()
            && self.warnings.is_empty()
            && self.error.is_none()
            && self.stderr().is_empty()
    }

    /// One-line status, e.g. `Done in 3.1 ms`.
    pub fn status_text(&self) -> String {
        let Some(summary) = &self.summary else {
            return match self.status {
                Status::Running => {
                    let label = if self.ready.is_some() {
                        "Running…"
                    } else {
                        "Starting PHP…"
                    };
                    match self.started.map(|s| s.elapsed()) {
                        Some(elapsed) if elapsed >= Duration::from_millis(500) => {
                            format!("{label} {:.1} s", elapsed.as_secs_f64())
                        }
                        _ => label.into(),
                    }
                }
                _ => "Ready".into(),
            };
        };
        let time = format_duration(summary.timings.total);
        match &summary.outcome {
            Outcome::Ok => format!("Done in {time}"),
            Outcome::Error => format!("Exception after {time}"),
            Outcome::Exit => format!("Exited after {time}"),
            Outcome::Cancelled => "Cancelled".into(),
            Outcome::TimedOut => format!("Timed out after {time}"),
            Outcome::BootFailed => "Project failed to boot".into(),
            Outcome::Exited => "PHP stopped unexpectedly".into(),
            Outcome::Failed(reason) => format!("Could not run PHP: {reason}"),
        }
    }

    /// The `--smoke` summary. Hidden model attributes are left out.
    pub fn to_json(&self) -> Value {
        let timings = self.summary.as_ref().map(|s| &s.timings);
        let ms = |d: Option<Duration>| d.map(|d| round(d.as_secs_f64() * 1000.0));
        let error = self.error.as_ref().map(|e| {
            json!({
                "phase": match e.phase { Phase::Boot => "boot", Phase::Run => "run" },
                "class": e.exception.class,
                "message": e.exception.message,
                "editor_line": e.exception.editor_line,
                "file": e.exception.file,
                "line": e.exception.line,
            })
        });
        let error = error.or_else(|| match self.outcome() {
            Some(Outcome::Failed(reason)) => Some(json!({ "message": reason })),
            Some(Outcome::Exited) => Some(json!({ "message": self.stderr() })),
            _ => None,
        });
        json!({
            "outcome": self.outcome().map_or("none", Outcome::as_str),
            "result": self.result().map(Node::without_hidden),
            "result_text": self.result().map(plain::result),
            "dumps": self.cards.iter().filter(|c| c.kind == CardKind::Dump).map(|c| json!({
                "line": c.line,
                "label": c.label,
                "value": c.value.without_hidden(),
            })).collect::<Vec<_>>(),
            "queries": self.queries.len(),
            "query_ms": round(self.query_time_ms()),
            "output": self.output_text(),
            "warnings": self.warnings.iter().map(|w| &w.message).collect::<Vec<_>>(),
            "error": error,
            "stderr": self.stderr(),
            "driver": self.ready.as_ref().map(|r| &r.driver),
            "framework": self.ready.as_ref().and_then(|r| r.framework.as_ref()),
            "php": self.ready.as_ref().map(|r| &r.php),
            "memory_peak": self.done.as_ref().map(|d| d.memory_peak),
            "timings": {
                "warm": timings.map(|t| t.warm),
                "total_ms": ms(timings.map(|t| t.total)),
                "run_ms": ms(timings.and_then(|t| t.run)),
                "php_ms": timings.and_then(|t| t.php_ms).map(round),
                "boot_ms": timings.and_then(|t| t.boot_ms).map(round),
                "spawn_to_ready_ms": ms(timings.and_then(|t| t.spawn_to_ready)),
            },
        })
    }
}

/// One run in a tab's run strip.
#[derive(Debug, Clone, Default)]
pub struct RunRecord {
    pub number: u32,
    /// The editor code when it ran.
    pub code: String,
    pub started_ms: u64,
    /// Empty while the tab is showing this run (the tab holds its state then).
    pub state: RunState,
    /// The pinned card; pinned runs are never evicted and are saved with the tab.
    pub pinned: Option<usize>,
    /// Restored from disk with values cut short.
    pub truncated: bool,
    /// Has sent an event other than `Started`.
    pub heard: bool,
}

impl RunRecord {
    pub fn new(number: u32, code: String) -> Self {
        Self {
            number,
            code,
            started_ms: crate::history::now_ms(),
            state: RunState::running(),
            ..Self::default()
        }
    }

    /// The code's first non-empty line, without `<?php`.
    pub fn first_line(&self) -> &str {
        self.code
            .lines()
            .map(|l| l.trim().trim_start_matches("<?php").trim())
            .find(|l| !l.is_empty())
            .unwrap_or("")
    }

    /// The run as saved, from `state` (its own, or the tab's while shown). Hidden values are
    /// left out.
    pub fn to_saved(&self, state: &RunState) -> SavedRun {
        let mut events = Vec::new();
        if let Some(ready) = &state.ready {
            events.push(Event::Ready(ready.clone()));
        }
        for card in &state.cards {
            let value = card.value.without_hidden();
            events.push(match card.kind {
                CardKind::Result => Event::Result { value },
                CardKind::Dump => Event::Dump(Dump {
                    value,
                    label: card.label.clone(),
                    line: card.line,
                    file: card.file.as_ref().map(|f| f.0.clone()),
                    file_line: card.file.as_ref().map(|f| f.1),
                }),
            });
        }
        events.extend(state.queries.iter().cloned().map(Event::Query));
        events.extend(state.warnings.iter().cloned().map(Event::Warning));
        for line in &state.stream {
            match &line.kind {
                StreamKind::Echo => events.push(Event::Output {
                    text: format!("{}\n", line.text),
                }),
                StreamKind::Log(level) => events.push(Event::Log {
                    level: level.clone(),
                    message: line.text.clone(),
                    channel: None,
                    line: None,
                }),
                StreamKind::Stderr => {}
            }
        }
        events.extend(state.error.clone().map(Event::Error));
        events.extend(state.done.clone().map(Event::Done));
        SavedRun {
            number: self.number,
            code: self.code.clone(),
            started_ms: self.started_ms,
            total_ms: state
                .summary
                .as_ref()
                .map_or(0.0, |s| s.timings.total.as_secs_f64() * 1000.0),
            warm: state.warm,
            events,
            truncated: self.truncated || state.cards.iter().any(|c| is_truncated(&c.value)),
            card: self.pinned.unwrap_or_default(),
        }
    }

    /// A pinned run back from disk.
    pub fn from_saved(saved: &SavedRun) -> Self {
        let mut state = RunState::default();
        for event in &saved.events {
            state.apply_event(event.clone());
        }
        let outcome = match &state.error {
            Some(error) if error.phase == Phase::Boot => Outcome::BootFailed,
            Some(_) => Outcome::Error,
            None => Outcome::Ok,
        };
        state.warm = saved.warm;
        state.summary = Some(RunSummary {
            outcome,
            timings: Timings {
                warm: saved.warm.unwrap_or(true),
                total: Duration::from_secs_f64(saved.total_ms.max(0.0) / 1000.0),
                php_ms: state.done.as_ref().map(|d| d.duration_ms),
                ..Timings::default()
            },
            stderr: String::new(),
            ready: state.ready.clone(),
        });
        state.status = Status::Finished;
        Self {
            number: saved.number,
            code: saved.code.clone(),
            started_ms: saved.started_ms,
            state,
            pinned: Some(saved.card),
            truncated: saved.truncated,
            heard: true,
        }
    }
}

/// Any part of `node` was cut short by the serialiser.
pub fn is_truncated(node: &Node) -> bool {
    let items_cut = |items: &tinker_core::protocol::Items| {
        items.truncated
            || items.count > items.items.len()
            || items.items.iter().any(|i| is_truncated(&i.v))
    };
    match node {
        Node::String { truncated, .. } => *truncated,
        Node::Array(items) | Node::Collection { items, .. } => items_cut(items),
        Node::Model {
            attributes,
            relations,
            truncated,
            ..
        } => {
            *truncated
                || attributes
                    .iter()
                    .chain(relations)
                    .any(|i| is_truncated(&i.v))
        }
        Node::Object {
            props, truncated, ..
        } => *truncated || props.iter().any(|p| is_truncated(&p.v)),
        Node::Enum { value: Some(v), .. } => is_truncated(v),
        _ => false,
    }
}

/// What a run chip says after `#n`: `10 rows`, `int`, `13 queries`, `error`, `running`...
pub fn chip_label(state: &RunState) -> String {
    if state.is_running() {
        return "running".into();
    }
    match state.outcome() {
        Some(Outcome::Cancelled) => return "cancelled".into(),
        Some(Outcome::Ok | Outcome::Exit) | None if state.error.is_none() => {}
        _ => return "error".into(),
    }
    let queries = match state.queries.len() {
        0 => None,
        1 => Some("1 query".to_owned()),
        n => Some(format!("{n} queries")),
    };
    let Some(result) = state.result() else {
        return queries.unwrap_or_else(|| "done".into());
    };
    match result {
        Node::Array(items) | Node::Collection { items, .. } if items.list => match items.count {
            1 => "1 row".into(),
            n => format!("{n} rows"),
        },
        Node::Null | Node::Bool { .. } if queries.is_some() => queries.unwrap_or_default(),
        node => type_name(node).into(),
    }
}

fn type_name(node: &Node) -> &'static str {
    match node {
        Node::Null => "null",
        Node::Bool { .. } => "bool",
        Node::Int { .. } => "int",
        Node::Float { .. } => "float",
        Node::String { .. } => "string",
        Node::Array(_) => "array",
        Node::Collection { .. } => "collection",
        Node::Model { .. } => "model",
        Node::Object { .. } | Node::Ref { .. } => "object",
        Node::Closure { .. } => "closure",
        Node::Enum { .. } => "enum",
        Node::DateTime { .. } => "datetime",
        Node::Resource { .. } => "resource",
    }
}

/// A chip's full text: `#3 10 rows 72 ms`, plus `cold` for a cold start.
pub fn chip_text(number: u32, state: &RunState) -> String {
    let mut text = format!("#{number} {}", chip_label(state));
    if let Some(summary) = state
        .summary
        .as_ref()
        .filter(|s| !s.timings.total.is_zero())
    {
        text.push(' ');
        text.push_str(&format_duration(summary.timings.total));
    }
    if state.warm == Some(false) && !state.is_running() {
        text.push_str(" cold");
    }
    text
}

/// The PHP expression a card shows, for "copy path": the argument of a one-argument `dump()`
/// on its line, or the code's last line for the result; `$value` when it can't tell.
pub fn card_expression(code: &str, card: &Card) -> String {
    let expression = match card.kind {
        CardKind::Dump => card
            .line
            .and_then(|line| code.lines().nth(line.checked_sub(1)? as usize))
            .and_then(dump_argument),
        CardKind::Result => result_line(code).and_then(|line| {
            let text = code.lines().nth(line as usize - 1)?.trim();
            let text = text.strip_prefix("return ").unwrap_or(text);
            let text = text.strip_suffix(';').unwrap_or(text).trim();
            (!text.is_empty() && !text.contains(';')).then(|| text.to_owned())
        }),
    };
    expression.unwrap_or_else(|| "$value".to_owned())
}

/// The line the result's statement starts on, when it fits on the last line of `code`.
pub fn result_line(code: &str) -> Option<u32> {
    let (index, text) = code
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .last()?;
    let text = text.trim();
    let continues = ["->", "?->", ")", "]", ".", "}", "?", ":"]
        .iter()
        .any(|p| text.starts_with(p));
    (!continues && !text.starts_with("<?php") && !text.starts_with("//"))
        .then_some(index as u32 + 1)
}

fn dump_argument(line: &str) -> Option<String> {
    let line = line.trim();
    let inner = line
        .strip_prefix("dump(")
        .and_then(|rest| rest.strip_suffix(");").or_else(|| rest.strip_suffix(')')))?
        .trim();
    let mut depth = 0i32;
    let mut quote = None;
    for c in inner.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth -= 1,
            (None, ',') if depth == 0 => return None,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    (!inner.is_empty() && depth == 0).then(|| inner.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameGroup {
    Frame(usize),
    /// Consecutive vendor frames, collapsed by default.
    Vendor(std::ops::Range<usize>),
}

pub fn group_frames(frames: &[StackFrame]) -> Vec<FrameGroup> {
    let mut groups = Vec::new();
    let mut i = 0;
    while i < frames.len() {
        if frames[i].vendor {
            let start = i;
            while i < frames.len() && frames[i].vendor {
                i += 1;
            }
            groups.push(FrameGroup::Vendor(start..i));
        } else {
            groups.push(FrameGroup::Frame(i));
            i += 1;
        }
    }
    groups
}

/// `file` relative to `project` when it is inside it.
pub fn short_path<'a>(file: &'a str, project: Option<&str>) -> &'a str {
    project
        .and_then(|p| file.strip_prefix(p))
        .and_then(|rest| rest.strip_prefix(['/', '\\']))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(file)
}

fn round(ms: f64) -> f64 {
    (ms * 100.0).round() / 100.0
}

pub fn format_ms(ms: f64) -> String {
    if ms >= 1000.0 {
        format!("{:.2} s", ms / 1000.0)
    } else if ms >= 10.0 {
        format!("{ms:.0} ms")
    } else {
        format!("{ms:.1} ms")
    }
}

pub fn format_duration(duration: Duration) -> String {
    format_ms(duration.as_secs_f64() * 1000.0)
}

pub fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_core::protocol::{DoneStatus, Exception};

    fn ready() -> Ready {
        Ready {
            driver: "bare".into(),
            framework: None,
            php: "8.5.0".into(),
            boot_ms: 1.0,
            project: None,
            pid: 1,
            app_env: None,
            database: None,
            testbench: None,
        }
    }

    fn finished(outcome: Outcome) -> RunEvent {
        RunEvent::Finished(RunSummary {
            outcome,
            timings: Timings {
                total: Duration::from_millis(12),
                php_ms: Some(0.5),
                ..Timings::default()
            },
            stderr: String::new(),
            ready: Some(ready()),
        })
    }

    fn int(v: i64) -> Node {
        Node::Int { v }
    }

    #[test]
    fn events_build_cards_queries_and_output_in_order() {
        let mut state = RunState::running();
        state.apply(RunEvent::Started {
            warm: true,
            ready: ready(),
        });
        state.apply(RunEvent::Event(Event::Output { text: "hi".into() }));
        state.apply(RunEvent::Raw("raw".into()));
        state.apply(RunEvent::Event(Event::Dump(Dump {
            value: int(1),
            label: Some("x".into()),
            line: Some(2),
            file: None,
            file_line: None,
        })));
        state.apply(RunEvent::Event(Event::Query(Query {
            sql: "select 1".into(),
            raw_sql: None,
            bindings: vec![],
            time_ms: 1.25,
            connection: None,
            line: Some(3),
        })));
        state.apply(RunEvent::Event(Event::Result { value: int(2) }));
        assert!(state.is_running());
        assert_eq!(state.status_text(), "Running…");
        state.apply(finished(Outcome::Ok));

        assert_eq!(state.status, Status::Finished);
        assert_eq!(state.warm, Some(true));
        assert_eq!(state.output_text(), "hiraw\n");
        assert_eq!(state.cards.len(), 2);
        assert_eq!(state.cards[0].title(), "dump x");
        assert_eq!(state.cards[1].title(), "Result");
        assert_eq!(state.result(), Some(&int(2)));
        assert_eq!(state.query_time_ms(), 1.25);
        assert_eq!(state.status_text(), "Done in 12 ms");
    }

    #[test]
    fn echo_logs_and_stderr_become_stream_lines() {
        let mut state = RunState::running();
        let echo = |text: &str| RunEvent::Event(Event::Output { text: text.into() });
        state.apply(echo("Processing "));
        state.apply(echo("240 orders\nnext"));
        state.apply(RunEvent::Event(Event::Log {
            level: "info".into(),
            message: "x".into(),
            channel: Some("stack".into()),
            line: Some(2),
        }));
        state.apply(echo("after\n"));
        state.apply(RunEvent::Finished(RunSummary {
            stderr: "PHP Warning: boom\n".into(),
            ..match finished(Outcome::Ok) {
                RunEvent::Finished(summary) => summary,
                _ => unreachable!(),
            }
        }));
        let labels: Vec<String> = state.stream.iter().map(StreamLine::label).collect();
        assert_eq!(
            labels,
            [
                "Processing 240 orders",
                "next",
                "[info] x",
                "after",
                "stderr: PHP Warning: boom"
            ]
        );
        assert_eq!(state.output_text(), "Processing 240 orders\nnext\nafter\n");
        assert_eq!(format_stamp(SystemTime::now()).len(), "10:51:07.112".len());
    }

    #[test]
    fn card_expressions_come_from_the_code() {
        let card = |kind, line| Card {
            kind,
            line,
            label: None,
            file: None,
            value: Node::Null,
        };
        let code = "<?php\ndump(User::where('a', 1)->first());\ndump($a, $b);\nUser::all()";
        assert_eq!(
            card_expression(code, &card(CardKind::Dump, Some(2))),
            "User::where('a', 1)->first()"
        );
        assert_eq!(
            card_expression(code, &card(CardKind::Dump, Some(3))),
            "$value"
        );
        assert_eq!(
            card_expression(code, &card(CardKind::Result, None)),
            "User::all()"
        );
        assert_eq!(result_line(code), Some(4));
        assert_eq!(result_line("$a = 1;\n$a\n    ->b()"), None);
        assert_eq!(
            card_expression("$x = 1; $x", &card(CardKind::Result, None)),
            "$value"
        );
    }

    #[test]
    fn identical_warnings_merge() {
        let mut state = RunState::running();
        let warning = |message: &str| Warning {
            level: "warning".into(),
            message: message.into(),
            file: Some("/app/Tax.php".into()),
            line: Some(31),
            editor_line: Some(4),
        };
        for _ in 0..240 {
            state.apply(RunEvent::Event(Event::Warning(warning("vat"))));
        }
        state.apply(RunEvent::Event(Event::Warning(warning("other"))));
        let groups = state.warning_groups();
        assert_eq!(groups.len(), 2);
        assert_eq!(
            (groups[0].warning.message.as_str(), groups[0].count),
            ("vat", 240)
        );
        assert_eq!(groups[1].count, 1);
    }

    #[test]
    fn running_status_counts_up_after_half_a_second() {
        let mut state = RunState::running();
        assert_eq!(state.status_text(), "Starting PHP…");
        state.started = Instant::now().checked_sub(Duration::from_millis(2100));
        assert_eq!(state.status_text(), "Starting PHP… 2.1 s");
    }

    #[test]
    fn clear_keeps_a_running_run_running() {
        let mut state = RunState::running();
        state.apply(RunEvent::Event(Event::Output { text: "x".into() }));
        state.clear();
        assert!(state.is_running());
        assert!(state.is_empty());

        state.apply(finished(Outcome::Ok));
        state.clear();
        assert_eq!(state.status, Status::Idle);
    }

    #[test]
    fn errors_and_failures_end_up_in_json() {
        let mut state = RunState::running();
        state.apply(RunEvent::Event(Event::Error(ErrorEvent {
            phase: Phase::Run,
            fatal: false,
            exception: Exception {
                class: "RuntimeException".into(),
                message: "boom".into(),
                code: "0".into(),
                file: None,
                line: None,
                editor_line: Some(4),
                frames: vec![],
                previous: None,
            },
        })));
        state.apply(RunEvent::Event(Event::Done(Done {
            status: DoneStatus::Error,
            duration_ms: 0.2,
            memory_peak: 2048,
        })));
        state.apply(finished(Outcome::Error));

        let json = state.to_json();
        assert_eq!(json["outcome"], "error");
        assert_eq!(json["error"]["class"], "RuntimeException");
        assert_eq!(json["error"]["editor_line"], 4);
        assert_eq!(json["memory_peak"], 2048);
        assert!(json["result"].is_null());

        let mut failed = RunState::running();
        failed.apply(finished(Outcome::Failed("no php".into())));
        assert_eq!(failed.to_json()["error"]["message"], "no php");
        assert_eq!(failed.status_text(), "Could not run PHP: no php");
    }

    #[test]
    fn vendor_frames_are_grouped() {
        let frame = |vendor| StackFrame {
            call: "f".into(),
            file: None,
            line: None,
            editor_line: None,
            vendor,
        };
        let frames = [
            frame(false),
            frame(true),
            frame(true),
            frame(false),
            frame(true),
        ];
        assert_eq!(
            group_frames(&frames),
            vec![
                FrameGroup::Frame(0),
                FrameGroup::Vendor(1..3),
                FrameGroup::Frame(3),
                FrameGroup::Vendor(4..5),
            ]
        );
    }

    #[test]
    fn paths_inside_the_project_are_shortened() {
        assert_eq!(
            short_path("/app/routes/web.php", Some("/app")),
            "routes/web.php"
        );
        assert_eq!(short_path("/other/x.php", Some("/app")), "/other/x.php");
        assert_eq!(short_path("/app/x.php", None), "/app/x.php");
        assert_eq!(short_path("/apple/x.php", Some("/app")), "/apple/x.php");
    }

    #[test]
    fn formats_times_and_sizes() {
        assert_eq!(format_ms(0.26), "0.3 ms");
        assert_eq!(format_ms(42.4), "42 ms");
        assert_eq!(format_ms(1500.0), "1.50 s");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.0 MB");
        assert_eq!(format_bytes(4096), "4 KB");
    }

    fn list(count: usize) -> Node {
        Node::Array(tinker_core::protocol::Items {
            count,
            list: true,
            items: (0..count)
                .map(|i| tinker_core::protocol::Item {
                    k: tinker_core::protocol::Key::Int(i as i64),
                    v: int(i as i64),
                })
                .collect(),
            truncated: false,
            table: None,
        })
    }

    fn query() -> Query {
        Query {
            sql: "select 1".into(),
            raw_sql: None,
            bindings: vec![],
            time_ms: 1.0,
            connection: None,
            line: None,
        }
    }

    fn finished_with(events: Vec<Event>, outcome: Outcome) -> RunState {
        let mut state = RunState::running();
        state.apply(RunEvent::Started {
            warm: true,
            ready: ready(),
        });
        for event in events {
            state.apply(RunEvent::Event(event));
        }
        state.apply(finished(outcome));
        state
    }

    fn model_with_secret() -> Node {
        let item = |k: &str, v: Node| tinker_core::protocol::Item {
            k: tinker_core::protocol::Key::Str(k.into()),
            v,
        };
        Node::Model {
            class: "App\\Models\\User".into(),
            id: 1,
            exists: true,
            attributes: vec![item("id", int(1))],
            relations: vec![],
            hidden: vec![item(
                "password",
                Node::String {
                    v: "secret-hash".into(),
                    len: 11,
                    truncated: false,
                },
            )],
            truncated: false,
        }
    }

    #[test]
    fn chip_labels_name_what_the_run_returned() {
        let result = |value| Event::Result { value };
        let state = finished_with(vec![result(list(10))], Outcome::Ok);
        assert_eq!(chip_label(&state), "10 rows");
        assert_eq!(chip_text(3, &state), "#3 10 rows 12 ms");
        assert_eq!(
            chip_label(&finished_with(vec![result(int(4))], Outcome::Ok)),
            "int"
        );
        assert_eq!(
            chip_label(&finished_with(
                vec![result(model_with_secret())],
                Outcome::Ok
            )),
            "model"
        );
        let object = Node::Object {
            class: "Foo".into(),
            id: 2,
            props: vec![],
            truncated: false,
        };
        assert_eq!(
            chip_label(&finished_with(vec![result(object)], Outcome::Ok)),
            "object"
        );
        let mut events: Vec<Event> = (0..13).map(|_| Event::Query(query())).collect();
        events.push(result(Node::Null));
        assert_eq!(
            chip_label(&finished_with(events, Outcome::Ok)),
            "13 queries"
        );
        assert_eq!(chip_label(&finished_with(vec![], Outcome::Error)), "error");
        assert_eq!(
            chip_label(&finished_with(vec![], Outcome::Cancelled)),
            "cancelled"
        );
        assert_eq!(chip_label(&RunState::running()), "running");
        assert_eq!(chip_text(4, &RunState::running()), "#4 running");

        let mut cold = finished_with(vec![result(list(10))], Outcome::Ok);
        cold.warm = Some(false);
        assert_eq!(chip_text(1, &cold), "#1 10 rows 12 ms cold");
    }

    #[test]
    fn saved_runs_leave_hidden_values_out_and_note_truncation() {
        let state = finished_with(
            vec![
                Event::Output {
                    text: "hi\n".into(),
                },
                Event::Result {
                    value: model_with_secret(),
                },
            ],
            Outcome::Ok,
        );
        let record = RunRecord {
            number: 5,
            code: "<?php\nUser::first()".into(),
            pinned: Some(0),
            ..RunRecord::default()
        };
        assert_eq!(record.first_line(), "User::first()");
        let saved = record.to_saved(&state);
        let json = serde_json::to_string(&saved).unwrap();
        assert!(!json.contains("secret-hash"), "{json}");
        assert!(!saved.truncated);

        let restored = RunRecord::from_saved(&saved);
        assert_eq!(restored.number, 5);
        assert_eq!(restored.pinned, Some(0));
        assert_eq!(
            restored.state.result(),
            Some(&model_with_secret().without_hidden())
        );
        assert_eq!(restored.state.output_text(), "hi\n");
        assert_eq!(chip_text(5, &restored.state), "#5 model 12 ms");

        let mut cut = list(3);
        if let Node::Array(items) = &mut cut {
            items.count = 500;
        }
        let state = finished_with(vec![Event::Result { value: cut }], Outcome::Ok);
        assert!(record.to_saved(&state).truncated);
    }
}
