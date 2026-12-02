//! The 40 px window header: tabs, `+`, segmented target control, worker, palette and `⋯` menu.

use crate::app::*;
use crate::persist::tab_name;
use crate::theme::{self, Palette};
use crate::views::switcher::SwitcherKind;
use crate::views::tab::{Layout, Tab, WorkerState};
use crate::views::workspace::{NEW_TAB_ID, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Selectable, Sizable, StyledExt, TitleBar};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use tinker_core::runtime::TargetSpec;
use tinker_core::storage::ThemeChoice;
use tinker_core::transport::{ConnectionKind, Environment};

pub const SEGMENT_PROJECT_ID: &str = "segment-project";
pub const SEGMENT_CONNECTION_ID: &str = "segment-connection";
pub const SEGMENT_PHP_ID: &str = "segment-php";
pub const WORKER_ID: &str = "worker";
pub const PALETTE_BUTTON_ID: &str = "palette-button";
pub const MORE_MENU_ID: &str = "more-menu";
pub const HEADER_ID: &str = "header";
pub const TAB_STRIP_ID: &str = "tab-strip";

const TAB_MIN_WIDTH: Pixels = px(40.);
const TAB_MAX_WIDTH: Pixels = px(240.);
/// The sidebar toggle, `+` and one truncated tab.
const LEFT_MIN_WIDTH: Pixels = px(140.);

pub fn header_tab_id(index: usize) -> ElementId {
    ElementId::Name(format!("header-tab-{index}").into())
}

pub fn tab_close_id(index: usize) -> ElementId {
    ElementId::Name(format!("tab-close-{index}").into())
}

/// Native window title: `<project> <connection> PROD`, or just the project for local tabs.
pub fn title_for(spec: &TargetSpec, title: Option<&str>, env: Environment) -> String {
    let (name, connection) = tab_name(spec, title);
    let mut title = name;
    if let Some(connection) = connection {
        title.push(' ');
        title.push_str(&connection);
    }
    if env == Environment::Production {
        title.push_str(" PROD");
    }
    title
}

fn php_version(tab: &Tab) -> Option<String> {
    tab.run
        .ready
        .as_ref()
        .map(|r| r.php.clone())
        .or_else(|| tab.session().and_then(|s| s.info().php_version.clone()))
}

/// Spinners animate forever, which keeps headless tests from parking.
fn spinner(size: Pixels) -> AnyElement {
    if cfg!(test) {
        theme::icon(IconName::LoaderCircle, size).into_any_element()
    } else {
        Spinner::new().with_size(size).into_any_element()
    }
}

fn separator(tokens: &Palette) -> Div {
    div().w(px(1.)).h(px(16.)).bg(tokens.border)
}

impl Workspace {
    pub(crate) fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = theme::tokens(cx);
        let left = div()
            .h_flex()
            .h_full()
            .flex_1()
            .min_w(LEFT_MIN_WIDTH)
            .gap_1()
            .when(!cfg!(target_os = "macos"), |s| {
                s.child(
                    div()
                        .px_1()
                        .text_color(tokens.muted)
                        .child(theme::icon(IconName::Code, theme::HEADER_ICON)),
                )
            })
            .child(
                Button::new(crate::views::sidebar::SIDEBAR_TOGGLE_ID)
                    .ghost()
                    .small()
                    .icon(IconName::PanelLeft)
                    .selected(self.sidebar)
                    .tooltip(format!("Sidebar {}", shortcut("toggle_sidebar", cx)))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_sidebar(window, cx))),
            )
            .child(self.tab_strip(&tokens, &*cx))
            .child(
                Button::new(NEW_TAB_ID)
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .tooltip(format!("New tab {}", shortcut("new_tab", cx)))
                    .on_click(cx.listener(|this, _, window, cx| this.new_tab(window, cx))),
            );
        let cx: &Context<Self> = cx;
        let tab = self.active_tab().read(cx);
        let status = div()
            .h_flex()
            .h_full()
            .min_w_0()
            .flex_shrink(1.)
            .overflow_hidden()
            .gap_2()
            .when(tab.layout == Layout::Side, |s| {
                s.child(self.segmented(tab, &tokens, cx))
            })
            .child(worker_indicator(
                &tab.worker(),
                tab.layout == Layout::Side,
                &tokens,
            ));
        let right = div()
            .h_flex()
            .h_full()
            .min_w_0()
            .flex_shrink(1.)
            .gap_2()
            .pr_2()
            .child(status)
            .child(
                div()
                    .id(PALETTE_BUTTON_ID)
                    .test_support()
                    .aria_label("Command palette")
                    .flex_shrink_0()
                    .p_1()
                    .rounded(theme::RADIUS)
                    .text_color(tokens.muted)
                    .hover(|s| s.bg(tokens.surface_3))
                    .child(theme::icon(
                        if cfg!(target_os = "macos") {
                            IconName::Command
                        } else {
                            IconName::Search
                        },
                        theme::HEADER_ICON,
                    ))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_palette(window, cx))),
            )
            .child(more_menu(cx));
        let inset = if cfg!(target_os = "macos") {
            theme::TRAFFIC_LIGHT_INSET
        } else {
            px(8.)
        };
        div()
            .id(HEADER_ID)
            .test_support()
            .child(
                TitleBar::new()
                    .h(theme::HEADER_HEIGHT)
                    .pl(inset)
                    .bg(tokens.surface)
                    .border_color(tokens.border)
                    .text_size(theme::UI_TEXT)
                    // Absolute, so the title bar's row doesn't grow to the content's width
                    // and push the menu off the window.
                    .child(div().absolute().inset_0().h_flex().child(left).child(right)),
            )
            .into_any_element()
    }

    fn tab_strip(&self, tokens: &Palette, cx: &Context<Self>) -> AnyElement {
        let mut strip = div()
            .id(TAB_STRIP_ID)
            .h_flex()
            .h_full()
            .min_w_0()
            .gap_1()
            .overflow_x_scroll();
        for (index, tab) in self.tabs.iter().enumerate() {
            strip = strip.child(self.tab_pill(index, tab.read(cx), tokens, cx));
        }
        strip.into_any_element()
    }

    fn tab_pill(
        &self,
        index: usize,
        tab: &Tab,
        tokens: &Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let active = index == self.active;
        let (name, connection) = tab_name(&tab.spec, tab.title.as_deref());
        let env = crate::views::guard::tab_env(tab);
        let label = match &connection {
            Some(connection) => format!("{name} {connection}"),
            None => name.clone(),
        };
        let running = tab.is_running();
        let dirty = tab.is_dirty(cx);
        let group: SharedString = format!("tab-group-{index}").into();

        let close_label = if running {
            "running".to_owned()
        } else if dirty {
            "unsaved".to_owned()
        } else {
            format!("Close {label}")
        };
        let state_mark = if running {
            Some(spinner(px(12.)))
        } else if dirty {
            Some(
                div()
                    .size(px(7.))
                    .rounded_full()
                    .bg(tokens.muted)
                    .into_any_element(),
            )
        } else {
            None
        };
        let has_mark = state_mark.is_some();
        let close = div()
            .id(tab_close_id(index))
            .test_support()
            .aria_label(close_label)
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .size(px(16.))
            .flex_shrink_0()
            .rounded(px(4.))
            .hover(|s| s.bg(tokens.surface_3))
            .children(state_mark.map(|mark| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .group_hover(group.clone(), |s| s.opacity(0.))
                    .child(mark)
            }))
            .child(
                div()
                    .text_color(tokens.muted)
                    .when(has_mark || !active, |s| {
                        s.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
                    })
                    .child(theme::icon(IconName::Close, px(12.))),
            )
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close_tab(index, window, cx);
            }));

        div()
            .id(header_tab_id(index))
            .test_support()
            .aria_label(label)
            .group(group.clone())
            .h_flex()
            .h(px(28.))
            .min_w(TAB_MIN_WIDTH)
            .max_w(TAB_MAX_WIDTH)
            .flex_shrink(1.)
            .overflow_hidden()
            .gap_1p5()
            .pl_2p5()
            .pr_1()
            .rounded(theme::RADIUS)
            .when(active, |s| s.bg(tokens.surface_3).text_color(tokens.fg))
            .when(!active, |s| {
                s.text_color(tokens.muted).hover(|s| s.bg(tokens.surface_2))
            })
            .when(env == Environment::Staging, |s| {
                s.child(
                    div()
                        .size(px(7.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(tokens.staging),
                )
            })
            .child(div().flex_shrink(1.).min_w_0().truncate().child(name))
            .children(connection.map(|c| {
                div()
                    .flex_shrink(1.)
                    .min_w_0()
                    .truncate()
                    .text_color(tokens.muted)
                    .child(c)
            }))
            .when(env == Environment::Production, |s| {
                s.child(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .rounded(px(4.))
                        .bg(tokens.prod_bg)
                        .text_color(tokens.prod)
                        .text_size(theme::META_TEXT)
                        .font_semibold()
                        .child("PROD"),
                )
            })
            .child(close)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, window, cx| this.activate(index, window, cx)))
            .into_any_element()
    }

    fn segmented(&self, tab: &Tab, tokens: &Palette, cx: &Context<Self>) -> AnyElement {
        let remote = !tab.spec.connection.is_local();
        let testbench = crate::views::testbench::info(tab).is_some();
        let connection_icon = match tab.spec.connection.kind {
            _ if testbench => IconName::FlaskConical,
            ConnectionKind::Local => IconName::Laptop,
            ConnectionKind::Docker { .. } => IconName::Container,
            ConnectionKind::Ssh { .. } => IconName::Server,
        };
        let project_icon = if testbench {
            IconName::Package
        } else if crate::views::sandbox::is_sandbox(&tab.spec) {
            IconName::FlaskConical
        } else {
            IconName::Folder
        };
        let connection_label = if testbench {
            "Testbench".to_owned()
        } else {
            tab.spec.connection.name.clone()
        };
        let project = segment(
            SEGMENT_PROJECT_ID,
            project_icon,
            tab_name(&tab.spec, None).0,
            None,
            IconName::ChevronDown,
            tokens,
            Some(Box::new(cx.listener(
                |this, event: &ClickEvent, window, cx| {
                    this.toggle_switcher(SwitcherKind::Project, event.position(), window, cx)
                },
            ))),
        );
        let connection = segment(
            SEGMENT_CONNECTION_ID,
            connection_icon,
            connection_label,
            None,
            IconName::ChevronDown,
            tokens,
            Some(Box::new(cx.listener(
                |this, event: &ClickEvent, window, cx| {
                    this.toggle_switcher(SwitcherKind::Connection, event.position(), window, cx)
                },
            ))),
        );
        let php = if remote {
            segment(
                SEGMENT_PHP_ID,
                IconName::Code,
                "PHP".into(),
                php_version(tab),
                IconName::Lock,
                tokens,
                None,
            )
        } else {
            segment(
                SEGMENT_PHP_ID,
                IconName::Code,
                "PHP".into(),
                php_version(tab),
                IconName::ChevronDown,
                tokens,
                Some(Box::new(cx.listener(
                    |this, event: &ClickEvent, window, cx| {
                        this.toggle_switcher(SwitcherKind::Php, event.position(), window, cx)
                    },
                ))),
            )
        };
        div()
            .h_flex()
            .items_center()
            .min_w_0()
            .flex_shrink(1.)
            .child(project)
            .child(separator(tokens))
            .child(connection)
            .child(separator(tokens))
            .child(php)
            .into_any_element()
    }
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

fn segment(
    id: &'static str,
    icon: IconName,
    label: String,
    suffix: Option<String>,
    trailing: IconName,
    tokens: &Palette,
    on_click: Option<ClickHandler>,
) -> AnyElement {
    let aria = match &suffix {
        Some(suffix) => format!("{label} {suffix}"),
        None => label.clone(),
    };
    let fixed = suffix.is_some();
    div()
        .id(id)
        .test_support()
        .aria_label(aria)
        .h_flex()
        .min_w_0()
        .flex_shrink(1.)
        .h(px(28.))
        .gap_1p5()
        .px_2()
        .rounded(theme::RADIUS)
        .text_color(tokens.fg)
        .when(on_click.is_some(), |s| s.hover(|s| s.bg(tokens.surface_3)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(
            div()
                .text_color(tokens.muted)
                .child(theme::icon(icon, theme::ICON)),
        )
        .child(
            div()
                .max_w(px(160.))
                .min_w_0()
                .when(fixed, |s| s.flex_shrink_0())
                .truncate()
                .child(label),
        )
        .children(suffix.map(|suffix| {
            div()
                .ml(px(-2.))
                .min_w_0()
                .flex_shrink(4.)
                .overflow_hidden()
                .whitespace_nowrap()
                .child(suffix)
        }))
        .child(
            div()
                .text_color(tokens.subtle)
                .child(theme::icon(trailing, px(12.))),
        )
        .when_some(on_click, |s, on_click| s.on_click(on_click))
        .into_any_element()
}

/// The worker glyph, and its word unless the results are stacked (a narrow window).
fn worker_indicator(state: &WorkerState, word: bool, tokens: &Palette) -> AnyElement {
    let glyph = match state {
        WorkerState::Ready => theme::icon(IconName::Zap, theme::ICON).into_any_element(),
        WorkerState::Failed(_) => div()
            .text_color(tokens.danger)
            .child(theme::icon(IconName::CircleAlert, theme::ICON))
            .into_any_element(),
        WorkerState::Connecting | WorkerState::Warming | WorkerState::Running => {
            spinner(theme::ICON)
        }
    };
    div()
        .id(WORKER_ID)
        .test_support()
        .aria_label(state.label())
        .h_flex()
        .flex_shrink_0()
        .gap_1()
        .px_1()
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .child(glyph)
        .when(word, |s| s.child(state.label()))
        .into_any_element()
}

fn more_menu(cx: &App) -> AnyElement {
    let current = theme::choice(cx);
    Button::new(MORE_MENU_ID)
        .ghost()
        .small()
        .icon(IconName::Ellipsis)
        .flex_shrink_0()
        .tooltip("More")
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
            menu.menu_with_icon("Settings", IconName::Settings, Box::new(ShowSettings))
                .menu_with_icon("Projects", IconName::Folder, Box::new(ShowProjects))
                .menu_with_icon("Connections", IconName::Plug, Box::new(ShowConnections))
                .menu_with_icon(
                    "Keyboard shortcuts",
                    IconName::Keyboard,
                    Box::new(ShowShortcuts),
                )
                .submenu_with_icon(
                    Some(IconName::Moon.into()),
                    "Theme",
                    window,
                    cx,
                    move |menu, _, _| {
                        menu.menu_with_check(
                            "System",
                            current == ThemeChoice::System,
                            Box::new(ThemeSystem),
                        )
                        .menu_with_check(
                            "Light",
                            current == ThemeChoice::Light,
                            Box::new(ThemeLight),
                        )
                        .menu_with_check(
                            "Dark",
                            current == ThemeChoice::Dark,
                            Box::new(ThemeDark),
                        )
                    },
                )
                .separator()
                .menu_with_icon("About tinker-rs", IconName::Info, Box::new(About))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::title_for;
    use tinker_core::runtime::TargetSpec;
    use tinker_core::transport::{Connection, ConnectionKind, Environment};

    #[test]
    fn titles_mark_production() {
        let prod = Connection {
            name: "prod-web-1".into(),
            kind: ConnectionKind::Ssh {
                host: "prod-web-1".into(),
                port: None,
                batch_mode: true,
            },
            project_path: Some("/srv/shop".into()),
            php: None,
            env: Some(Environment::Production),
            confirm_writes: false,
        };
        assert_eq!(
            title_for(&TargetSpec::connection(prod), None, Environment::Production),
            "shop prod-web-1 PROD"
        );
        assert_eq!(
            title_for(
                &TargetSpec::local("/Users/me/Sites/laravel"),
                None,
                Environment::Local
            ),
            "laravel"
        );
        assert_eq!(
            title_for(&TargetSpec::sandbox(), Some("Mine"), Environment::Local),
            "Mine"
        );
    }
}
