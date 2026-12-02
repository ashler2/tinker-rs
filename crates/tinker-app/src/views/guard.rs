//! Environments and the run guard: the light sheet (C) and the typed-host dialog (C2).

use crate::theme::{self, Palette};
use crate::views::tab::{Tab, selected_lines};
use crate::views::workspace::Workspace;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::rc::Rc;
use tinker_core::guard::{Guard, decide};
use tinker_core::protocol::Ready;
use tinker_core::runtime::{TargetSpec, WarmState};
use tinker_core::transport::{ConnectionKind, Environment};
use tinker_core::write_scan::{WriteHit, scan};

pub const GUARD_SHEET_ID: &str = "guard-sheet";
pub const GUARD_DIALOG_ID: &str = "guard-dialog";
pub const GUARD_RUN_ID: &str = "guard-run";
pub const GUARD_CANCEL_ID: &str = "guard-cancel";
pub const GUARD_HOST_INPUT_ID: &str = "guard-host-input";
pub const GUARD_SCAN_ID: &str = "guard-scan";
pub const PROD_EDGE_ID: &str = "prod-edge";
pub const STAGING_EDGE_ID: &str = "staging-edge";

const SHEET_CONTEXT: &str = "GuardSheet";
const DIALOG_CONTEXT: &str = "GuardDialog";
const PREVIEW_LINES: usize = 10;
const NOT_SEEN: &str = "Writes inside your own methods can't be seen before the run.";

actions!(guard, [ConfirmGuard, CancelGuard]);

pub fn guard_line_id(line: u32) -> ElementId {
    ElementId::Name(format!("guard-line-{line}").into())
}

/// ↵ and esc on the sheet; ⌘⇧↵ only inside the typed dialog (its field turns ↵/esc into input
/// actions, captured below).
pub fn bind_keys(cx: &mut App) {
    let mac = cfg!(target_os = "macos");
    let bindings = [
        ("enter", SHEET_CONTEXT, true),
        ("escape", SHEET_CONTEXT, false),
        ("secondary-shift-enter", DIALOG_CONTEXT, true),
        ("escape", DIALOG_CONTEXT, false),
    ]
    .into_iter()
    .filter_map(|(key, context, confirm)| {
        let key = crate::keymap::platform_key(key, mac)?;
        let context = KeyBindingContextPredicate::parse(context).ok().map(Rc::new);
        let action: Box<dyn Action> = if confirm {
            Box::new(ConfirmGuard)
        } else {
            Box::new(CancelGuard)
        };
        KeyBinding::load(&key, action, context, false, None, cx).ok()
    })
    .collect::<Vec<_>>();
    cx.bind_keys(bindings);
}

/// What the runner reported on boot: from the last run, else the warm worker.
pub fn known_ready(tab: &Tab) -> Option<Ready> {
    if let Some(ready) = &tab.run.ready {
        return Some(ready.clone());
    }
    match tab.session()?.warm_state() {
        WarmState::Ready { ready, .. } => Some(*ready),
        _ => None,
    }
}

/// The environment, or `None` for a remote target with no setting whose `APP_ENV` isn't known
/// yet. An explicit setting wins; local targets are local; remote ones follow `APP_ENV`.
pub fn known_env(tab: &Tab) -> Option<Environment> {
    let connection = &tab.spec.connection;
    if let Some(env) = connection.env {
        return Some(env);
    }
    if connection.is_local() {
        return Some(Environment::Local);
    }
    let app_env = known_ready(tab)?.app_env?;
    Some(Environment::from_app_env(&app_env))
}

pub fn tab_env(tab: &Tab) -> Environment {
    known_env(tab).unwrap_or(Environment::Local)
}

/// Code after its open tag, trimmed: an empty tab has none.
pub fn has_code(code: &str) -> bool {
    let code = code.trim_start();
    !code.strip_prefix("<?php").unwrap_or(code).trim().is_empty()
}

/// The confirmation a run needs. An unknown environment gets the light sheet on its first run.
pub fn decision(
    env: Option<Environment>,
    first_run: bool,
    hits: &[WriteHit],
    confirm_writes: bool,
) -> Guard {
    match env {
        Some(env) => decide(env, first_run, hits, confirm_writes),
        None if first_run => Guard::Light,
        None => Guard::None,
    }
}

fn ledger_key(spec: &TargetSpec) -> String {
    spec.connection.name.clone()
}

pub struct GuardState {
    pub kind: Guard,
    tab: Entity<Tab>,
    selection: bool,
    key: String,
    env: Option<Environment>,
    /// The connection's name, typed to confirm.
    pub host: String,
    code: String,
    hits: Vec<WriteHit>,
    facts: Vec<(&'static str, String)>,
    first_run: bool,
    pub input: Option<Entity<InputState>>,
    focus: FocusHandle,
    _changes: Option<Subscription>,
}

impl GuardState {
    fn matches(&self, cx: &App) -> bool {
        match &self.input {
            Some(input) => input.read(cx).value().trim() == self.host,
            None => true,
        }
    }
}

fn facts(tab: &Tab) -> Vec<(&'static str, String)> {
    let connection = &tab.spec.connection;
    let target = match &connection.kind {
        ConnectionKind::Ssh { host, .. } => format!("{host} (SSH)"),
        ConnectionKind::Docker { container, .. } => format!("{container} (Docker)"),
        ConnectionKind::Local => "This machine".into(),
    };
    let path = tab
        .spec
        .project
        .clone()
        .or_else(|| connection.project_path.clone())
        .unwrap_or_else(|| "Default directory".into());
    let app = match known_ready(tab) {
        Some(ready) => {
            let mut parts = Vec::new();
            if let Some(framework) = &ready.framework {
                parts.push(format!("{} {}", framework.name, framework.version));
            }
            parts.push(format!("PHP {}", ready.php));
            if let Some(app_env) = &ready.app_env {
                parts.push(format!("APP_ENV {app_env}"));
            }
            parts.join(", ")
        }
        None => "Not booted yet".into(),
    };
    vec![("Target", target), ("Path", path), ("App", app)]
}

impl Workspace {
    /// ⌘R / ⇧⌘R and the Run button: runs straight away, or asks first on staging/production.
    pub fn request_run(&mut self, selection: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard.is_some() {
            return;
        }
        let tab = self.active_tab().clone();
        let (kind, key, state) = {
            let t = tab.read(cx);
            if t.run.is_running() {
                return;
            }
            let code = if selection {
                let editor = t.editor.read(cx);
                selected_lines(&editor.value(), editor.selected_range())
            } else {
                t.code(cx)
            };
            let hits = scan(&code);
            let env = known_env(t);
            let key = ledger_key(&t.spec);
            let first_run = !self.guard_ledger.contains(&key);
            let kind = decision(env, first_run, &hits, t.spec.connection.confirm_writes);
            let state = (
                env,
                code,
                hits,
                first_run,
                t.spec.connection.name.clone(),
                facts(t),
            );
            (kind, key, state)
        };
        if kind == Guard::None {
            self.start_guarded_run(&tab, selection, key, cx);
            return;
        }
        let (env, code, hits, first_run, host, facts) = state;
        let focus = cx.focus_handle();
        let (input, changes) = if kind == Guard::Typed {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(host.clone()));
            let changes = cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify());
            window.focus(&input.read(cx).focus_handle(cx), cx);
            (Some(input), Some(changes))
        } else {
            window.focus(&focus, cx);
            (None, None)
        };
        self.guard = Some(GuardState {
            kind,
            tab,
            selection,
            key,
            env,
            host,
            code,
            hits,
            facts,
            first_run,
            input,
            focus,
            _changes: changes,
        });
        cx.notify();
    }

    fn start_guarded_run(
        &mut self,
        tab: &Entity<Tab>,
        selection: bool,
        key: String,
        cx: &mut Context<Self>,
    ) {
        self.guard_ledger.insert(key);
        tab.update(cx, |tab, cx| {
            if selection {
                tab.run_selection(cx)
            } else {
                tab.run(cx)
            }
        });
    }

    pub fn confirm_guard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(guard) = &self.guard else {
            return;
        };
        if !guard.matches(cx) {
            return;
        }
        let Some(guard) = self.guard.take() else {
            return;
        };
        self.start_guarded_run(&guard.tab, guard.selection, guard.key, cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    pub fn cancel_guard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard.take().is_some() {
            self.focus_editor(window, cx);
            cx.notify();
        }
    }

    pub fn render_guard(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let guard = self.guard.as_ref()?;
        let tokens = theme::tokens(cx);
        let typed = guard.kind == Guard::Typed;
        let ready = guard.matches(cx);
        let mono = cx.theme().mono_font_family.clone();

        let (title, subtitle) = copy(guard);
        let mut body = div()
            .v_flex()
            .gap_3()
            .p_4()
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .gap_2()
                    .when(typed, |s| {
                        s.child(
                            div()
                                .pt(px(2.))
                                .text_color(tokens.danger)
                                .child(theme::icon(IconName::TriangleAlert, theme::HEADER_ICON)),
                        )
                    })
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_semibold()
                                    .text_color(tokens.fg)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(theme::UI_TEXT)
                                    .text_color(tokens.muted)
                                    .child(subtitle),
                            ),
                    ),
            )
            .child(fact_list(&guard.facts, &tokens));
        if typed {
            body = body.child(preview(guard, &tokens, mono.clone()));
        }
        body = body.child(scan_line(&guard.hits, &tokens));
        if let Some(input) = &guard.input {
            body = body.child(
                div()
                    .v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .h_flex()
                            .gap_1()
                            .text_size(theme::UI_TEXT)
                            .text_color(tokens.muted)
                            .child("Type")
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_color(tokens.fg)
                                    .child(guard.host.clone()),
                            )
                            .child("to run"),
                    )
                    .child(
                        div()
                            .id(GUARD_HOST_INPUT_ID)
                            .test_support()
                            .aria_label(input.read(cx).value().to_string())
                            .child(
                                Input::new(input)
                                    .font_family(mono.clone())
                                    .when(ready, |s| {
                                        s.suffix(
                                            div()
                                                .text_color(tokens.ok)
                                                .child(theme::icon(IconName::Check, theme::ICON)),
                                        )
                                    }),
                            )
                            .into_any_element(),
                    ),
            );
        }

        let confirm_key = if typed {
            if cfg!(target_os = "macos") {
                "⇧⌘↵"
            } else {
                "Ctrl+Shift+↵"
            }
        } else {
            "↵"
        };
        let run_label = if typed {
            format!("Run on {} {confirm_key}", guard.host)
        } else {
            format!("Run {confirm_key}")
        };
        let run = Button::new(GUARD_RUN_ID)
            .icon(IconName::Play)
            .label(run_label)
            .disabled(!ready)
            .on_click(cx.listener(|this, _, window, cx| this.confirm_guard(window, cx)));
        let run = if typed { run.danger() } else { run.primary() };
        let footer = div()
            .h_flex()
            .justify_end()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(tokens.border)
            .bg(tokens.surface_2)
            .child(
                Button::new(GUARD_CANCEL_ID)
                    .outline()
                    .label("Cancel esc")
                    .on_click(cx.listener(|this, _, window, cx| this.cancel_guard(window, cx))),
            )
            .child(run);

        let panel = div()
            .id(if typed {
                GUARD_DIALOG_ID
            } else {
                GUARD_SHEET_ID
            })
            .test_support()
            .aria_label(title_label(guard))
            .key_context(if typed { DIALOG_CONTEXT } else { SHEET_CONTEXT })
            .track_focus(&guard.focus)
            .on_action(
                cx.listener(|this, _: &ConfirmGuard, window, cx| this.confirm_guard(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CancelGuard, window, cx| this.cancel_guard(window, cx)),
            )
            .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                cx.stop_propagation();
                this.confirm_guard(window, cx);
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.cancel_guard(window, cx);
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(if typed { 520. } else { 480. }))
            .max_w(relative(0.92))
            .v_flex()
            .border_1()
            .border_color(tokens.border_strong)
            .bg(tokens.surface)
            .text_color(tokens.fg)
            .shadow_lg()
            .overflow_hidden()
            .map(|s| {
                if typed {
                    s.rounded(theme::RADIUS_POPOVER)
                } else {
                    s.rounded_b(theme::RADIUS_POPOVER)
                }
            })
            .child(body)
            .child(footer);

        Some(
            div()
                .id("guard-overlay")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .h_flex()
                .justify_center()
                .map(|s| {
                    if typed {
                        s.items_center()
                    } else {
                        s.items_start().pt(theme::HEADER_HEIGHT)
                    }
                })
                .bg(cx.theme().overlay)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.cancel_guard(window, cx)),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}

fn env_word(env: Option<Environment>) -> &'static str {
    match env {
        Some(Environment::Production) => "production",
        Some(Environment::Staging) => "staging",
        Some(Environment::Local) => "local",
        None => "remote",
    }
}

fn copy(guard: &GuardState) -> (String, String) {
    let env = env_word(guard.env);
    if guard.kind == Guard::Typed {
        let when = if guard.env == Some(Environment::Production) {
            "This confirm appears every time code that may write runs here."
        } else {
            "This confirm appears every time destructive code runs here."
        };
        return (
            "Possible writes detected".into(),
            format!("{} is a {env} connection. {when}", guard.host),
        );
    }
    let subtitle = if guard.first_run && guard.env.is_none() {
        "First run on this connection since tinker-rs opened. Its APP_ENV isn't known until the worker boots.".to_owned()
    } else if guard.first_run && guard.hits.is_empty() {
        format!("First run on this {env} connection since tinker-rs opened.")
    } else {
        format!("Confirm writes is on for this {env} connection.")
    };
    (format!("Run on {}?", guard.host), subtitle)
}

fn title_label(guard: &GuardState) -> String {
    copy(guard).0
}

fn fact_list(facts: &[(&'static str, String)], tokens: &Palette) -> AnyElement {
    let mut list = div().v_flex().gap_1().text_size(theme::UI_TEXT);
    for (name, value) in facts {
        list = list.child(
            div()
                .h_flex()
                .gap_3()
                .child(
                    div()
                        .w(px(56.))
                        .flex_none()
                        .text_color(tokens.muted)
                        .child(*name),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(tokens.fg)
                        .child(value.clone()),
                ),
        );
    }
    list.into_any_element()
}

/// The lines a preview shows: all of short code, else a window starting just above the first hit.
pub fn preview_range(lines: usize, hits: &[WriteHit]) -> std::ops::Range<usize> {
    if lines <= PREVIEW_LINES {
        return 0..lines;
    }
    let first = hits.first().map_or(0, |h| h.line as usize - 1);
    let start = first.saturating_sub(2).min(lines - PREVIEW_LINES);
    start..start + PREVIEW_LINES
}

fn preview(guard: &GuardState, tokens: &Palette, mono: SharedString) -> AnyElement {
    let lines: Vec<&str> = guard.code.lines().collect();
    let mut block = div()
        .v_flex()
        .py_1()
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.bg)
        .font_family(mono)
        .text_size(theme::META_TEXT);
    for index in preview_range(lines.len(), &guard.hits) {
        let line = index as u32 + 1;
        let flagged = guard.hits.iter().any(|h| h.line == line);
        block = block.child(
            div()
                .id(guard_line_id(line))
                .test_support()
                .aria_label(if flagged { "write" } else { "line" })
                .h_flex()
                .gap_3()
                .px_2()
                .when(flagged, |s| s.bg(tokens.danger_bg))
                .child(
                    div()
                        .w(px(20.))
                        .flex_none()
                        .text_color(if flagged {
                            tokens.danger
                        } else {
                            tokens.subtle
                        })
                        .child(line.to_string()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(tokens.fg)
                        .child(lines[index].to_owned()),
                )
                .into_any_element(),
        );
    }
    block.into_any_element()
}

/// "No direct writes detected" or "Possible writes detected: update() on line 2".
pub fn scan_summary(hits: &[WriteHit]) -> String {
    if hits.is_empty() {
        return format!("No direct writes detected. {NOT_SEEN}");
    }
    let calls = hits
        .iter()
        .map(|h| format!("{}() on line {}", h.call, h.line))
        .collect::<Vec<_>>()
        .join(", ");
    format!("Possible writes detected: {calls}. {NOT_SEEN}")
}

fn scan_line(hits: &[WriteHit], tokens: &Palette) -> AnyElement {
    let ok = hits.is_empty();
    let (color, bg, icon) = if ok {
        (tokens.ok, tokens.surface_2, IconName::CircleCheck)
    } else {
        (tokens.danger, tokens.danger_bg, IconName::CircleAlert)
    };
    let text = scan_summary(hits);
    div()
        .id(GUARD_SCAN_ID)
        .test_support()
        .aria_label(text.clone())
        .h_flex()
        .items_start()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(theme::RADIUS)
        .bg(bg)
        .text_size(theme::UI_TEXT)
        .child(
            div()
                .pt(px(2.))
                .text_color(color)
                .child(theme::icon(icon, theme::ICON)),
        )
        .child(div().flex_1().text_color(tokens.fg).child(text))
        .into_any_element()
}

/// The 2 px production/staging line across the top of both panes.
pub fn env_edge(env: Environment, tokens: &Palette) -> Option<AnyElement> {
    let (id, color) = match env {
        Environment::Production => (PROD_EDGE_ID, tokens.prod),
        Environment::Staging => (STAGING_EDGE_ID, tokens.staging),
        Environment::Local => return None,
    };
    Some(
        div()
            .id(id)
            .test_support()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(2.))
            .bg(color)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{NOT_SEEN, decision, has_code, preview_range, scan_summary};
    use tinker_core::guard::Guard;
    use tinker_core::transport::Environment;
    use tinker_core::write_scan::WriteHit;

    fn hit(line: u32) -> WriteHit {
        WriteHit {
            line,
            call: "update".into(),
            destructive: false,
        }
    }

    #[test]
    fn empty_tabs_have_no_code() {
        assert!(!has_code("<?php\n\n"));
        assert!(!has_code("  "));
        assert!(has_code("<?php\nUser::first()"));
        assert!(has_code("1 + 1"));
    }

    #[test]
    fn unknown_environments_ask_once() {
        assert_eq!(decision(None, true, &[hit(1)], false), Guard::Light);
        assert_eq!(decision(None, false, &[hit(1)], false), Guard::None);
        assert_eq!(
            decision(Some(Environment::Production), true, &[], false),
            Guard::Light
        );
    }

    #[test]
    fn previews_window_around_the_first_hit() {
        assert_eq!(preview_range(3, &[hit(2)]), 0..3);
        assert_eq!(preview_range(40, &[hit(20)]), 17..27);
        assert_eq!(preview_range(12, &[hit(12)]), 2..12);
        assert_eq!(preview_range(40, &[]), 0..10);
    }

    #[test]
    fn scan_copy_never_claims_safety() {
        assert!(scan_summary(&[]).starts_with("No direct writes detected"));
        assert_eq!(
            scan_summary(&[hit(2)]),
            format!("Possible writes detected: update() on line 2. {NOT_SEEN}")
        );
    }
}
