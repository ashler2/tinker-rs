//! The header's project, connection and PHP popovers (J).

use crate::theme::{self, Palette};
use crate::views::guard::{has_code, known_env};
use crate::views::tab::{SessionSlot, Tab};
use crate::views::workspace::{Panel, Workspace, path_label};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::Path;
use std::rc::Rc;
use tinker_core::detect::PhpSource;
use tinker_core::runtime::{TargetSpec, WarmState};
use tinker_core::transport::{Connection, ConnectionKind, Environment};

pub const SWITCHER_ID: &str = "switcher";
pub const CONN_NOTE_ID: &str = "conn-note";
pub const CONN_LOCAL_ID: &str = "conn-local";
pub const CONN_ADD_ID: &str = "conn-add";
pub const CONN_MANAGE_ID: &str = "conn-manage";
pub const PROJ_SANDBOX_ID: &str = "proj-sandbox";
pub const PROJ_OPEN_ID: &str = "proj-open";
pub const PHP_SETTINGS_ID: &str = "php-settings";
pub const PHP_BINARY_ID: &str = "php-binary";

const CONTEXT: &str = "Switcher";
const WIDTH: Pixels = px(340.);

actions!(switcher, [CloseSwitcher]);

fn indexed(name: &str, index: usize) -> ElementId {
    ElementId::Name(format!("{name}-{index}").into())
}

pub fn conn_row_id(index: usize) -> ElementId {
    indexed("conn", index)
}

pub fn conn_connected_id(index: usize) -> ElementId {
    indexed("conn-connected", index)
}

pub fn conn_connecting_id(index: usize) -> ElementId {
    indexed("conn-connecting", index)
}

pub fn conn_cancel_id(index: usize) -> ElementId {
    indexed("conn-cancel", index)
}

pub fn conn_failed_id(index: usize) -> ElementId {
    indexed("conn-failed", index)
}

pub fn conn_retry_id(index: usize) -> ElementId {
    indexed("conn-retry", index)
}

pub fn proj_row_id(index: usize) -> ElementId {
    indexed("proj", index)
}

pub fn bind_keys(cx: &mut App) {
    let context = KeyBindingContextPredicate::parse(CONTEXT).ok().map(Rc::new);
    if let Ok(binding) =
        KeyBinding::load("escape", Box::new(CloseSwitcher), context, false, None, cx)
    {
        cx.bind_keys([binding]);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitcherKind {
    Project,
    Connection,
    Php,
}

pub struct Switcher {
    pub kind: SwitcherKind,
    /// Where the popover hangs from (window coordinates).
    anchor: Point<Pixels>,
    focus: FocusHandle,
}

/// What a connection's sessions are doing, for the dropdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionStatus {
    Connecting,
    Connected,
    Failed(String),
}

pub fn tab_status(tab: &Tab) -> Option<ConnectionStatus> {
    match &tab.session {
        SessionSlot::Closed => None,
        SessionSlot::Opening => Some(ConnectionStatus::Connecting),
        SessionSlot::Failed(reason) => Some(ConnectionStatus::Failed(reason.clone())),
        SessionSlot::Open(session) => match session.warm_state() {
            WarmState::Booting => Some(ConnectionStatus::Connecting),
            WarmState::Ready { .. } => Some(ConnectionStatus::Connected),
            WarmState::Failed(reason) => Some(ConnectionStatus::Failed(reason)),
            WarmState::Idle => tab
                .run
                .ready
                .is_some()
                .then_some(ConnectionStatus::Connected),
        },
    }
}

fn same_connection(a: &Connection, b: &Connection) -> bool {
    a.name == b.name && a.kind == b.kind
}

impl Workspace {
    pub fn toggle_switcher(
        &mut self,
        kind: SwitcherKind,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.switcher.as_ref().is_some_and(|s| s.kind == kind) {
            self.close_switcher(window, cx);
            return;
        }
        self.refresh_lists(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let anchor = point(
            (position.x - px(24.)).max(px(8.)),
            theme::HEADER_HEIGHT - px(4.),
        );
        self.switcher = Some(Switcher {
            kind,
            anchor,
            focus,
        });
        cx.notify();
    }

    pub fn close_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.switcher.take().is_some() {
            self.focus_editor(window, cx);
            cx.notify();
        }
    }

    /// Statuses of the connection's open sessions: a failure wins, then connecting.
    pub fn connection_status(&self, connection: &Connection, cx: &App) -> Option<ConnectionStatus> {
        let statuses: Vec<ConnectionStatus> = self
            .tabs
            .iter()
            .map(|tab| tab.read(cx))
            .filter(|tab| same_connection(&tab.spec.connection, connection))
            .filter_map(tab_status)
            .collect();
        statuses
            .iter()
            .find(|s| matches!(s, ConnectionStatus::Failed(_)))
            .or_else(|| {
                statuses
                    .iter()
                    .find(|s| **s == ConnectionStatus::Connecting)
            })
            .or_else(|| statuses.first())
            .cloned()
    }

    /// The environment shown for a saved connection: its setting, else what an open tab
    /// learnt from `APP_ENV`.
    fn connection_env(&self, connection: &Connection, cx: &App) -> Environment {
        connection.env.unwrap_or_else(|| {
            self.tabs
                .iter()
                .map(|tab| tab.read(cx))
                .filter(|tab| same_connection(&tab.spec.connection, connection))
                .find_map(known_env)
                .unwrap_or(Environment::Local)
        })
    }

    /// Points at `spec`: a new tab when the current one has code, unless ⌥ (`retarget`).
    pub fn pick_target(
        &mut self,
        spec: TargetSpec,
        retarget: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switcher = None;
        let tab = self.active_tab().read(cx);
        if tab.spec == spec {
            self.focus_editor(window, cx);
            cx.notify();
            return;
        }
        let new_tab = has_code(&tab.code(cx)) && !retarget;
        self.open_spec(spec, new_tab, window, cx);
    }

    fn pick_connection(
        &mut self,
        index: Option<usize>,
        retarget: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spec = match index {
            Some(index) => match self.connections.get(index) {
                Some(connection) => TargetSpec::connection(connection.clone()),
                None => return,
            },
            None if self.active_tab().read(cx).spec.connection.is_local() => {
                self.close_switcher(window, cx);
                return;
            }
            None => TargetSpec::sandbox(),
        };
        self.pick_target(spec, retarget, window, cx);
    }

    /// Reopens every tab on the connection.
    pub fn retry_connection(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(connection) = self.connections.get(index).cloned() else {
            return;
        };
        for tab in &self.tabs {
            tab.update(cx, |tab, cx| {
                if same_connection(&tab.spec.connection, &connection) {
                    tab.reopen(cx);
                }
            });
        }
        cx.notify();
    }

    /// Stops booting workers on the connection.
    fn cancel_connecting(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(connection) = self.connections.get(index).cloned() else {
            return;
        };
        for tab in &self.tabs {
            let tab = tab.read(cx);
            if same_connection(&tab.spec.connection, &connection)
                && let Some(session) = tab.session()
            {
                session.discard_warm();
            }
        }
        cx.notify();
    }

    pub fn render_switcher(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let switcher = self.switcher.as_ref()?;
        let tokens = theme::tokens(cx);
        let body = match switcher.kind {
            SwitcherKind::Connection => self.connection_menu(&tokens, cx),
            SwitcherKind::Project => self.project_menu(&tokens, cx),
            SwitcherKind::Php => self.php_menu(&tokens, cx),
        };
        let menu = div()
            .id(SWITCHER_ID)
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&switcher.focus)
            .on_action(
                cx.listener(|this, _: &CloseSwitcher, window, cx| this.close_switcher(window, cx)),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(WIDTH)
            .v_flex()
            .p_1()
            .rounded(theme::RADIUS_POPOVER)
            .border_1()
            .border_color(tokens.border_strong)
            .bg(tokens.surface)
            .text_size(theme::UI_TEXT)
            .text_color(tokens.fg)
            .shadow_lg()
            .child(body);
        Some(
            div()
                .id("switcher-overlay")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_switcher(window, cx)),
                )
                .child(
                    anchored()
                        .position(switcher.anchor)
                        .position_mode(AnchoredPositionMode::Window)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                )
                .into_any_element(),
        )
    }

    fn connection_menu(&self, tokens: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.active_tab().read(cx).spec.clone();
        let alt = if cfg!(target_os = "macos") {
            "⌥"
        } else {
            "Alt"
        };
        let mut menu = div().v_flex().child(
            div()
                .id(CONN_NOTE_ID)
                .test_support()
                .aria_label(format!("Opens in a new tab, {alt} switch this tab"))
                .h_flex()
                .gap_2()
                .px_2()
                .py_1p5()
                .mb_1()
                .border_b_1()
                .border_color(tokens.border)
                .text_size(theme::META_TEXT)
                .text_color(tokens.muted)
                .child(theme::icon(IconName::Info, theme::ICON))
                .child("Opens in a new tab")
                .child(div().flex_1())
                .child(kbd(alt, tokens))
                .child("switch this tab")
                .into_any_element(),
        );

        let local_detail = if current.connection.is_local() {
            current
                .project
                .as_deref()
                .map_or_else(|| "Sandbox".to_owned(), path_label)
        } else {
            "This machine".to_owned()
        };
        menu = menu.child(group_label("Local", tokens)).child(
            row(CONN_LOCAL_ID.into(), IconName::Laptop, "Local", tokens)
                .child(div().flex_1())
                .child(muted(local_detail, tokens))
                .when(current.connection.is_local(), |s| s.child(check(tokens)))
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    this.pick_connection(None, event.modifiers().alt, window, cx)
                }))
                .test_support()
                .aria_label("Local")
                .into_any_element(),
        );

        for (label, docker) in [("Docker", true), ("SSH", false)] {
            let rows: Vec<(usize, &Connection)> = self
                .connections
                .iter()
                .enumerate()
                .filter(|(_, c)| matches!(c.kind, ConnectionKind::Docker { .. }) == docker)
                .filter(|(_, c)| !c.is_local())
                .collect();
            if rows.is_empty() {
                continue;
            }
            menu = menu.child(group_label(label, tokens));
            for (index, connection) in rows {
                let is_current = same_connection(&current.connection, connection);
                menu = menu.child(self.connection_row(index, connection, is_current, tokens, cx));
            }
        }

        menu.child(div().h(px(1.)).my_1().bg(tokens.border))
            .child(
                row(
                    CONN_ADD_ID.into(),
                    IconName::Plus,
                    "Add connection…",
                    tokens,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_switcher(window, cx);
                    this.edit_connection(None, window, cx);
                    if this.panel != Some(Panel::Connections) {
                        this.toggle_panel(Panel::Connections, window, cx);
                    }
                }))
                .test_support()
                .aria_label("Add connection…")
                .into_any_element(),
            )
            .child(
                row(
                    CONN_MANAGE_ID.into(),
                    IconName::Settings,
                    "Manage connections…",
                    tokens,
                )
                .child(div().flex_1())
                .child(kbd(&crate::app::shortcut("show_connections", cx), tokens))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_switcher(window, cx);
                    if this.panel != Some(Panel::Connections) {
                        this.toggle_panel(Panel::Connections, window, cx);
                    }
                }))
                .test_support()
                .aria_label("Manage connections…")
                .into_any_element(),
            )
            .into_any_element()
    }

    fn connection_row(
        &self,
        index: usize,
        connection: &Connection,
        is_current: bool,
        tokens: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon = match connection.kind {
            ConnectionKind::Docker { .. } => IconName::Container,
            _ => IconName::Server,
        };
        let env = self.connection_env(connection, cx);
        let status = self.connection_status(connection, cx);
        let mut item = row(conn_row_id(index), icon, "", tokens)
            .when(env == Environment::Staging, |s| {
                s.child(dot(tokens.staging))
            })
            .child(div().min_w_0().truncate().child(connection.name.clone()))
            .when(env == Environment::Production, |s| {
                s.child(prod_pill(tokens))
            })
            .child(div().flex_1());
        let mut failure = None;
        match &status {
            Some(ConnectionStatus::Connected) => {
                item = item.child(
                    div()
                        .id(conn_connected_id(index))
                        .test_support()
                        .aria_label("connected")
                        .h_flex()
                        .gap_1()
                        .text_size(theme::META_TEXT)
                        .text_color(tokens.muted)
                        .child("connected")
                        .child(
                            div()
                                .text_color(tokens.ok)
                                .child(theme::icon(IconName::Check, theme::ICON)),
                        )
                        .into_any_element(),
                );
            }
            Some(ConnectionStatus::Connecting) => {
                item = item.child(
                    div()
                        .id(conn_connecting_id(index))
                        .test_support()
                        .aria_label("connecting")
                        .h_flex()
                        .gap_1p5()
                        .text_size(theme::META_TEXT)
                        .text_color(tokens.muted)
                        .child(spinner())
                        .child("connecting")
                        .child(
                            div()
                                .id(conn_cancel_id(index))
                                .test_support()
                                .aria_label("Cancel")
                                .text_color(tokens.fg)
                                .cursor_pointer()
                                .child("Cancel")
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.cancel_connecting(index, cx);
                                }))
                                .into_any_element(),
                        )
                        .into_any_element(),
                );
            }
            Some(ConnectionStatus::Failed(reason)) => {
                item = item.child(
                    div()
                        .h_flex()
                        .gap_1()
                        .text_size(theme::META_TEXT)
                        .text_color(tokens.danger)
                        .child(theme::icon(IconName::CircleAlert, theme::ICON))
                        .child("failed"),
                );
                failure = Some(reason.clone());
            }
            None => {}
        }
        if is_current && status.is_none() {
            item = item.child(check(tokens));
        }
        let item = item
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.pick_connection(Some(index), event.modifiers().alt, window, cx)
            }))
            .test_support()
            .aria_label(connection.name.clone())
            .into_any_element();
        let Some(reason) = failure else {
            return item;
        };
        div()
            .v_flex()
            .child(item)
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .gap_2()
                    .pl(px(30.))
                    .pr_2()
                    .pb_1p5()
                    .child(
                        div()
                            .id(conn_failed_id(index))
                            .test_support()
                            .aria_label(reason.clone())
                            .flex_1()
                            .min_w_0()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(theme::META_TEXT)
                            .text_color(tokens.muted)
                            .child(reason)
                            .into_any_element(),
                    )
                    .child(
                        Button::new(conn_retry_id(index))
                            .outline()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .label("Retry")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.retry_connection(index, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn project_menu(&self, tokens: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.active_tab().read(cx).spec.clone();
        let local = current.connection.is_local();
        let mut menu = div().v_flex().child(group_label("Projects", tokens)).child(
            row(
                PROJ_SANDBOX_ID.into(),
                IconName::FlaskConical,
                "Sandbox",
                tokens,
            )
            .child(div().flex_1())
            .child(muted("Plain PHP".into(), tokens))
            .when(local && current.project.is_none(), |s| {
                s.child(check(tokens))
            })
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                let retarget = event.modifiers().alt;
                this.pick_target(TargetSpec::sandbox(), retarget, window, cx)
            }))
            .test_support()
            .aria_label("Sandbox")
            .into_any_element(),
        );
        for (index, recent) in self.recent.iter().take(8).enumerate() {
            let name = Path::new(&recent.path)
                .file_name()
                .map_or_else(|| recent.path.clone(), |n| n.to_string_lossy().into_owned());
            let is_current = local && current.project.as_deref() == Some(recent.path.as_str());
            let path = recent.path.clone();
            menu = menu.child(
                row(proj_row_id(index), IconName::Folder, &name, tokens)
                    .child(div().flex_1())
                    .child(muted(path_label(&recent.path), tokens))
                    .when(is_current, |s| s.child(check(tokens)))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        let spec = TargetSpec::local(tinker_core::runtime::canonical_project(
                            Path::new(&path),
                        ));
                        this.pick_target(spec, event.modifiers().alt, window, cx)
                    }))
                    .test_support()
                    .aria_label(name)
                    .into_any_element(),
            );
        }
        menu.child(div().h(px(1.)).my_1().bg(tokens.border))
            .child(
                row(
                    PROJ_OPEN_ID.into(),
                    IconName::FolderOpen,
                    "Open folder…",
                    tokens,
                )
                .child(div().flex_1())
                .child(kbd(&crate::app::shortcut("open_project", cx), tokens))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_switcher(window, cx);
                    this.prompt_for_project(window, cx);
                }))
                .test_support()
                .aria_label("Open folder…")
                .into_any_element(),
            )
            .into_any_element()
    }

    fn php_menu(&self, tokens: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.active_tab().read(cx);
        let info = tab.session().map(|s| s.info().clone());
        let version = info
            .as_ref()
            .and_then(|i| i.php_version.clone())
            .map_or_else(|| "PHP".to_owned(), |v| format!("PHP {v}"));
        let source = match info.as_ref().and_then(|i| i.php_source) {
            Some(PhpSource::Explicit) => "set for this target",
            Some(PhpSource::ProjectSetting) => "project setting",
            Some(PhpSource::GlobalSetting) => "global setting",
            Some(PhpSource::Herd) => "Herd",
            Some(PhpSource::HerdIsolated) => "Herd, isolated for this site",
            Some(PhpSource::Path) => "PATH",
            None => "detecting…",
        };
        let binary = info.map(|i| i.php).unwrap_or_default();
        div()
            .v_flex()
            .child(
                div()
                    .id(PHP_BINARY_ID)
                    .test_support()
                    .aria_label(format!("{version} {binary}"))
                    .v_flex()
                    .gap_0p5()
                    .px_2()
                    .py_1p5()
                    .child(div().font_medium().child(version))
                    .child(
                        div()
                            .truncate()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(theme::META_TEXT)
                            .text_color(tokens.muted)
                            .child(binary),
                    )
                    .child(muted(format!("From {source}"), tokens))
                    .into_any_element(),
            )
            .child(div().h(px(1.)).my_1().bg(tokens.border))
            .child(
                row(
                    PHP_SETTINGS_ID.into(),
                    IconName::Settings,
                    "PHP settings…",
                    tokens,
                )
                .child(div().flex_1())
                .child(kbd(&crate::app::shortcut("show_settings", cx), tokens))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_switcher(window, cx);
                    if this.panel != Some(Panel::Settings) {
                        this.toggle_panel(Panel::Settings, window, cx);
                    }
                }))
                .test_support()
                .aria_label("PHP settings…")
                .into_any_element(),
            )
            .into_any_element()
    }
}

fn row(id: ElementId, icon: IconName, label: &str, tokens: &Palette) -> Stateful<Div> {
    div()
        .id(id)
        .h_flex()
        .gap_2()
        .h(px(30.))
        .px_2()
        .rounded(theme::RADIUS)
        .cursor_pointer()
        .hover(|s| s.bg(tokens.surface_3))
        .child(
            div()
                .text_color(tokens.muted)
                .child(theme::icon(icon, theme::ICON)),
        )
        .when(!label.is_empty(), |s| {
            s.child(div().min_w_0().truncate().child(label.to_owned()))
        })
}

fn group_label(text: &str, tokens: &Palette) -> Div {
    div()
        .px_2()
        .pt_1p5()
        .pb_0p5()
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .child(text.to_owned())
}

fn muted(text: String, tokens: &Palette) -> Div {
    div()
        .min_w_0()
        .max_w(px(160.))
        .truncate()
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .child(text)
}

fn check(tokens: &Palette) -> Div {
    div()
        .text_color(tokens.fg)
        .child(theme::icon(IconName::Check, theme::ICON))
}

fn dot(color: Hsla) -> Div {
    div().size(px(7.)).flex_none().rounded_full().bg(color)
}

pub fn prod_pill(tokens: &Palette) -> Div {
    div()
        .flex_none()
        .px(px(8.))
        .rounded(px(4.))
        .bg(tokens.prod_bg)
        .text_color(tokens.prod)
        .text_size(theme::META_TEXT)
        .font_semibold()
        .child("PROD")
}

fn kbd(text: &str, tokens: &Palette) -> Div {
    div()
        .flex_none()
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
}

/// Spinners animate forever, which keeps headless tests from parking.
fn spinner() -> AnyElement {
    if cfg!(test) {
        theme::icon(IconName::LoaderCircle, theme::ICON).into_any_element()
    } else {
        Spinner::new().with_size(theme::ICON).into_any_element()
    }
}
