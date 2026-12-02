use crate::plain;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tinker_core::protocol::{
    Done, ErrorEvent, Event, Node, Phase, Query, Ready, StackFrame, Warning,
};
use tinker_core::runtime::{Outcome, RunEvent, RunSummary};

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
    pub fn title(&self) -> String {
        let name = match (self.kind, &self.label) {
            (CardKind::Result, _) => "Result".to_owned(),
            (CardKind::Dump, Some(label)) => format!("dump {label}"),
            (CardKind::Dump, None) => "dump".to_owned(),
        };
        match self.line {
            Some(line) => format!("{name} · line {line}"),
            None => name,
        }
    }
}

/// Everything one run produced, built up from its event stream.
#[derive(Debug, Clone, Default)]
pub struct RunState {
    pub status: Status,
    pub warm: Option<bool>,
    pub ready: Option<Ready>,
    pub cards: Vec<Card>,
    pub queries: Vec<Query>,
    pub output: String,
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
            RunEvent::Raw(line) => {
                self.output.push_str(&line);
                self.output.push('\n');
            }
            RunEvent::Invalid { line, .. } => self.invalid.push(line),
            RunEvent::Finished(summary) => {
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
            Event::Output { text } => self.output.push_str(&text),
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
            Event::IntrospectResult(_) | Event::Log { .. } => {}
        }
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
            && self.output.is_empty()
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
            "output": self.output,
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
    use tinker_core::protocol::{DoneStatus, Dump, Exception};
    use tinker_core::runtime::Timings;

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
        assert_eq!(state.output, "hiraw\n");
        assert_eq!(state.cards.len(), 2);
        assert_eq!(state.cards[0].title(), "dump x · line 2");
        assert_eq!(state.cards[1].title(), "Result");
        assert_eq!(state.result(), Some(&int(2)));
        assert_eq!(state.query_time_ms(), 1.25);
        assert_eq!(state.status_text(), "Done in 12 ms");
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
}
