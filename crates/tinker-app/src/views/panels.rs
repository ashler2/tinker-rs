use crate::forms::RemoteKind;
use crate::views::workspace::{Panel, Workspace, path_label};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use tinker_core::runtime::TargetSpec;
use tinker_core::transport::{ConnectionKind, Environment};

pub const PANEL_ID: &str = "panel";
pub const NOTICE_ID: &str = "panel-notice";
pub const SANDBOX_ID: &str = "project-sandbox";
pub const OPEN_FOLDER_ID: &str = "project-open-folder";
pub const CONNECTION_LOCAL_ID: &str = "connection-local";
pub const CONNECTION_SAVE_ID: &str = "connection-save";
pub const CONNECTION_NEW_ID: &str = "connection-new";
pub const CONNECTION_CONFIRM_WRITES_ID: &str = "connection-confirm-writes";

pub fn connection_env_id(env: Option<Environment>) -> &'static str {
    match env {
        None => "connection-env-auto",
        Some(Environment::Local) => "connection-env-local",
        Some(Environment::Staging) => "connection-env-staging",
        Some(Environment::Production) => "connection-env-production",
    }
}
pub const SETTINGS_SAVE_ID: &str = "settings-save";
pub const SETTINGS_AUTO_RUN_ID: &str = "settings-auto-run";
pub const SETTINGS_AUTOCOMPLETE_ID: &str = "settings-autocomplete";
pub const SETTINGS_INTROSPECTION_ID: &str = "settings-introspection";

pub fn row_id(kind: &str, index: usize) -> ElementId {
    ElementId::Name(format!("{kind}-{index}").into())
}

impl Workspace {
    pub fn render_panel(
        &mut self,
        panel: Panel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = match panel {
            Panel::Projects => self.projects_panel(cx),
            Panel::Connections => self.connections_panel(cx),
            Panel::Settings => self.settings_panel(cx),
        };
        let theme = cx.theme();
        let mut container = div()
            .id(PANEL_ID)
            .test_support()
            .v_flex()
            .gap_2()
            .max_h(px(560.))
            .overflow_y_scroll();
        if let Some(notice) = &self.notice {
            container = container.child(
                div()
                    .id(NOTICE_ID)
                    .test_support()
                    .aria_label(notice.clone())
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(notice.clone())
                    .into_any_element(),
            );
        }
        container.child(body).into_any_element()
    }

    fn projects_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.active_tab().read(cx).spec.clone();
        let mut list = div().v_flex().gap_1().child(
            Button::new(OPEN_FOLDER_ID)
                .label("Open folder…")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_panel(window, cx);
                    this.prompt_for_project(window, cx)
                })),
        );
        let sandbox_current = current.connection.is_local() && current.project.is_none();
        list = list.child(list_row(
            SANDBOX_ID.into(),
            "Sandbox".into(),
            Some("Plain PHP, no project".into()),
            sandbox_current,
            cx,
            cx.listener(|this, event: &ClickEvent, window, cx| {
                let new_tab = event.modifiers().secondary(cx);
                this.close_panel(window, cx);
                this.open_spec(TargetSpec::sandbox(), new_tab, window, cx)
            }),
        ));
        if self.recent.is_empty() {
            list = list.child(muted("No recent projects yet.", cx));
        }
        for (index, recent) in self.recent.iter().enumerate() {
            let path = recent.path.clone();
            let name = std::path::Path::new(&path)
                .file_name()
                .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
            let selected =
                current.connection.is_local() && current.project.as_deref() == Some(&path);
            list = list.child(list_row(
                row_id("recent", index),
                name,
                Some(path_label(&path)),
                selected,
                cx,
                cx.listener(move |this, event: &ClickEvent, window, cx| {
                    let new_tab = event.modifiers().secondary(cx);
                    this.close_panel(window, cx);
                    this.open_project(std::path::Path::new(&path), new_tab, window, cx)
                }),
            ));
        }
        list.child(muted("Hold Cmd/Ctrl to open in a new tab.", cx))
            .into_any_element()
    }

    fn connections_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.active_tab().read(cx).spec.connection.clone();
        let mut panel = div().v_flex().gap_1().child(list_row(
            CONNECTION_LOCAL_ID.into(),
            "This machine".into(),
            Some("Local PHP".into()),
            current.is_local(),
            cx,
            cx.listener(|this, _: &ClickEvent, window, cx| this.use_connection(None, window, cx)),
        ));
        for (index, connection) in self.connections.iter().enumerate() {
            let detail = match &connection.kind {
                ConnectionKind::Docker { container, .. } => format!("Docker · {container}"),
                ConnectionKind::Ssh { host, .. } => format!("SSH · {host} · no auto-run"),
                ConnectionKind::Local => "Local".into(),
            };
            panel = panel.child(
                div()
                    .h_flex()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(list_row(
                        row_id("connection", index),
                        connection.name.clone(),
                        Some(detail),
                        &current == connection,
                        cx,
                        cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.use_connection(Some(index), window, cx)
                        }),
                    )))
                    .child(
                        Button::new(row_id("connection-edit", index))
                            .ghost()
                            .label("Edit")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_connection(Some(index), window, cx)
                            })),
                    )
                    .child(
                        Button::new(row_id("connection-delete", index))
                            .ghost()
                            .label("Remove")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.delete_connection(index, window, cx)
                            })),
                    ),
            );
        }
        if let Some(form) = &self.connection_form {
            let title = if form.editing.is_some() {
                "Edit connection"
            } else {
                "New connection"
            };
            let kind_button = |id: &'static str,
                               label: &'static str,
                               kind: RemoteKind,
                               cx: &mut Context<Self>| {
                let button = Button::new(id).label(label).on_click(cx.listener(
                    move |this: &mut Self, _, _, cx| {
                        if let Some(form) = &mut this.connection_form {
                            form.kind = kind;
                            cx.notify();
                        }
                    },
                ));
                if form.kind == kind {
                    button.primary()
                } else {
                    button.ghost()
                }
            };
            let ssh = form.kind == RemoteKind::Ssh;
            let mut fields = div()
                .v_flex()
                .gap_1()
                .pt_3()
                .child(div().font_semibold().text_sm().child(title))
                .child(
                    div()
                        .h_flex()
                        .gap_1()
                        .child(kind_button(
                            "connection-kind-docker",
                            "Docker",
                            RemoteKind::Docker,
                            cx,
                        ))
                        .child(kind_button(
                            "connection-kind-ssh",
                            "SSH",
                            RemoteKind::Ssh,
                            cx,
                        )),
                )
                .child(field("Name", &form.name, cx))
                .child(field(
                    if ssh { "Host" } else { "Container" },
                    &form.target,
                    cx,
                ));
            fields = if ssh {
                fields.child(field("Port", &form.port, cx))
            } else {
                fields.child(field("User", &form.user, cx))
            };
            let mut envs = div().h_flex().gap_1();
            for (env, label) in [
                (None, "From APP_ENV"),
                (Some(Environment::Local), "Local"),
                (Some(Environment::Staging), "Staging"),
                (Some(Environment::Production), "Production"),
            ] {
                let button =
                    Button::new(connection_env_id(env))
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(form) = &mut this.connection_form {
                                form.env = env;
                                cx.notify();
                            }
                        }));
                envs = envs.child(if form.env == env {
                    button.primary()
                } else {
                    button.ghost()
                });
            }
            fields = fields
                .child(field("Project path", &form.project_path, cx))
                .child(field("PHP binary", &form.php, cx))
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .child(div().text_sm().child("Environment"))
                        .child(envs),
                )
                .child(
                    Checkbox::new(CONNECTION_CONFIRM_WRITES_ID)
                        .label("Confirm writes on staging")
                        .checked(form.confirm_writes)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            if let Some(form) = &mut this.connection_form {
                                form.confirm_writes = *checked;
                                cx.notify();
                            }
                        })),
                )
                .child(muted(
                    "Production asks before the first run and whenever code may write. Staging asks for destructive calls, and for any write with Confirm writes on.",
                    cx,
                ));
            if let Some(error) = &form.error {
                fields = fields.child(error_text("connection-error", error, cx));
            }
            fields = fields.child(
                div()
                    .h_flex()
                    .gap_1()
                    .child(
                        Button::new(CONNECTION_SAVE_ID)
                            .primary()
                            .label("Save")
                            .on_click(cx.listener(|this, _, _, cx| this.save_connection(cx))),
                    )
                    .child(
                        Button::new(CONNECTION_NEW_ID)
                            .ghost()
                            .label("New")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.edit_connection(None, window, cx)
                            })),
                    ),
            );
            if ssh {
                fields = fields.child(muted("Auto-run is never used over SSH.", cx));
            }
            panel = panel.child(fields);
        }
        panel.into_any_element()
    }

    fn settings_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.settings_form else {
            return div().into_any_element();
        };
        let detected = match &self.detected_php {
            Some(path) => format!("Detected: {path}"),
            None => "Detecting PHP…".into(),
        };
        let mut panel = div()
            .v_flex()
            .gap_1()
            .child(field("PHP binary", &form.php, cx))
            .child(muted(&detected, cx));
        if let Some((project, input)) = &form.project_php {
            let name = std::path::Path::new(project)
                .file_name()
                .map_or_else(|| project.clone(), |n| n.to_string_lossy().into_owned());
            panel = panel.child(field(&format!("PHP for {name}"), input, cx));
        }
        panel = panel
            .child(field("Editor URL ({file}, {line})", &form.editor_url, cx))
            .child(field("Font size", &form.font_size, cx))
            .child(field("Run timeout (seconds)", &form.run_timeout, cx))
            .child(
                Checkbox::new(SETTINGS_AUTO_RUN_ID)
                    .label("Run while typing (local only)")
                    .checked(form.auto_run)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        if let Some(form) = &mut this.settings_form {
                            form.auto_run = *checked;
                            cx.notify();
                        }
                    })),
            )
            .child(
                Checkbox::new(SETTINGS_AUTOCOMPLETE_ID)
                    .label(format!(
                        "Suggest completions while typing ({} shows them any time)",
                        crate::app::shortcut("show_completions", cx)
                    ))
                    .checked(form.autocomplete)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        if let Some(form) = &mut this.settings_form {
                            form.autocomplete = *checked;
                            cx.notify();
                        }
                    })),
            )
            .child(
                Checkbox::new(SETTINGS_INTROSPECTION_ID)
                    .label("Complete members after -> and :: (keeps a PHP process per project)")
                    .checked(form.introspection)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        if let Some(form) = &mut this.settings_form {
                            form.introspection = *checked;
                            cx.notify();
                        }
                    })),
            );
        for (index, error) in form.errors.iter().enumerate() {
            panel = panel.child(error_text(row_id("settings-error", index), error, cx));
        }
        panel
            .child(
                Button::new(SETTINGS_SAVE_ID)
                    .primary()
                    .label("Save settings")
                    .on_click(cx.listener(|this, _, _, cx| this.save_settings(cx))),
            )
            .child(muted("Shortcuts: edit `shortcuts` in settings.json.", cx))
            .into_any_element()
    }
}

/// A clickable list entry with a title, an optional detail line and test hooks.
struct Row {
    element: Stateful<Div>,
    label: SharedString,
}

impl IntoElement for Row {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        self.element
            .test_support()
            .aria_label(self.label)
            .into_any_element()
    }
}

fn list_row(
    id: ElementId,
    title: String,
    detail: Option<String>,
    selected: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Row {
    let theme = cx.theme();
    let label: SharedString = title.clone().into();
    let element = div()
        .id(id)
        .v_flex()
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .when(selected, |s| s.bg(theme.accent))
        .hover(|s| s.bg(theme.secondary_hover))
        .child(div().text_sm().truncate().child(title))
        .when_some(detail, |s, detail| {
            s.child(
                div()
                    .text_xs()
                    .truncate()
                    .text_color(theme.muted_foreground)
                    .child(detail),
            )
        })
        .on_click(on_click);
    Row { element, label }
}

fn field(label: &str, input: &Entity<InputState>, cx: &App) -> impl IntoElement + use<> {
    div()
        .v_flex()
        .gap_0p5()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label.to_owned()),
        )
        .child(Input::new(input))
}

fn muted(text: &str, cx: &App) -> impl IntoElement + use<> {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}

fn error_text(id: impl Into<ElementId>, text: &str, cx: &App) -> AnyElement {
    div()
        .id(id.into())
        .test_support()
        .aria_label(text.to_owned())
        .text_xs()
        .text_color(cx.theme().danger)
        .child(text.to_owned())
        .into_any_element()
}
