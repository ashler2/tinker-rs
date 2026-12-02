use crate::run_state::{format_bytes, format_ms};
use crate::theme;
use crate::views::tab::{SessionSlot, Tab};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::StyledExt;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use tinker_core::runtime::WarmState;
use tinker_core::transport::{ConnectionKind, Environment};

pub const STATUS_BAR_ID: &str = "status-bar";
pub const ENV_SEGMENT_ID: &str = "env-segment";

/// Status bar text: what the target is on the left, the last run's cost on the right.
#[derive(Debug, Default, PartialEq)]
pub struct Segments {
    /// Production or staging: the coloured first segment.
    pub env: Option<Environment>,
    /// Remote targets: connect round trip minus the runner's own boot time.
    pub latency: Option<String>,
    pub left: Vec<String>,
    /// The database driver (drawn with an icon after `left`).
    pub database: Option<String>,
    /// Testbench: whether the workbench migrations ran (drawn after the database).
    pub migrated: Option<bool>,
    pub right: Vec<String>,
}

impl Segments {
    /// Left segments including the database, in display order.
    pub fn left_all(&self) -> Vec<String> {
        self.env
            .map(env_label)
            .map(str::to_owned)
            .into_iter()
            .chain(self.left.iter().cloned())
            .chain(self.database.clone())
            .chain(self.migrated.map(migrated_label).map(str::to_owned))
            .collect()
    }
}

pub fn segments(tab: &Tab) -> Segments {
    let mut out = Segments {
        env: Some(crate::views::guard::tab_env(tab)).filter(|e| *e != Environment::Local),
        ..Segments::default()
    };
    if let SessionSlot::Failed(reason) = &tab.session {
        out.left.push(format!("No PHP: {reason}"));
    }
    if let Some(ready) = &tab.run.ready {
        if let Some(framework) = &ready.framework {
            out.left
                .push(format!("{} {}", framework.name, framework.version));
        }
        if let Some(testbench) = &ready.testbench {
            out.left.push(format!("Testbench {}", testbench.version));
            out.migrated = testbench.migrated;
        }
        out.database = ready.database.as_ref().map(|db| db.driver.clone());
    }

    if let Some(php) = tab.run.summary.as_ref().and_then(|s| s.timings.php_ms) {
        out.right.push(format!("php {}", format_ms(php)));
    }
    if !tab.run.queries.is_empty() {
        let sql: f64 = tab.run.queries.iter().map(|q| q.time_ms).sum();
        out.right.push(format!("SQL {}", format_ms(sql)));
    }
    if let Some(done) = &tab.run.done {
        out.right.push(format_bytes(done.memory_peak));
    }
    if !tab.spec.connection.is_local() {
        out.latency = latency_ms(tab).map(|ms| format!("{} latency", format_ms(ms)));
    }
    out
}

/// Spawn-to-ready time of the last boot minus the runner's own boot: roughly the connection
/// set-up (ssh handshake, `docker exec`).
fn latency_ms(tab: &Tab) -> Option<f64> {
    let warm = tab.session().map(|s| s.warm_state());
    let (spawn_to_ready, boot_ms) = match warm {
        Some(WarmState::Ready {
            spawn_to_ready,
            ready,
            ..
        }) => (spawn_to_ready, ready.boot_ms),
        _ => {
            let timings = &tab.run.summary.as_ref()?.timings;
            (timings.spawn_to_ready?, tab.run.ready.as_ref()?.boot_ms)
        }
    };
    Some((spawn_to_ready.as_secs_f64() * 1000.0 - boot_ms).max(0.0))
}

fn env_label(env: Environment) -> &'static str {
    match env {
        Environment::Production => "production",
        Environment::Staging => "staging",
        Environment::Local => "local",
    }
}

fn migrated_label(migrated: bool) -> &'static str {
    if migrated { "migrated" } else { "not migrated" }
}

pub fn status_bar(tab: &Tab, cx: &App) -> impl IntoElement + use<> {
    let tokens = theme::tokens(cx);
    let segments = segments(tab);
    let label = segments
        .left_all()
        .into_iter()
        .chain(segments.latency.iter().cloned())
        .chain(segments.right.iter().cloned())
        .collect::<Vec<_>>()
        .join(" | ");
    let segment = |text: String| div().h_flex().h_full().px_3().child(text);
    let mut left = div().h_flex().h_full().min_w_0().overflow_hidden();
    if let Some(env) = segments.env {
        let (fg, bg) = match env {
            Environment::Production => (tokens.prod, tokens.prod_bg),
            _ => (tokens.staging, tokens.staging_bg),
        };
        let icon = match tab.spec.connection.kind {
            ConnectionKind::Ssh { .. } => IconName::Server,
            ConnectionKind::Docker { .. } => IconName::Container,
            ConnectionKind::Local => IconName::Laptop,
        };
        left = left.child(
            div()
                .id(ENV_SEGMENT_ID)
                .test_support()
                .aria_label(env_label(env))
                .h_flex()
                .h_full()
                .px_3()
                .gap_1p5()
                .bg(bg)
                .text_color(fg)
                .font_medium()
                .child(theme::icon(icon, theme::ICON))
                .child(env_label(env))
                .into_any_element(),
        );
    }
    for text in segments.left {
        left = left.child(segment(text));
    }
    if let Some(driver) = segments.database {
        left = left.child(
            div()
                .h_flex()
                .h_full()
                .px_3()
                .gap_1p5()
                .border_l_1()
                .border_color(tokens.border)
                .child(theme::icon(IconName::Database, theme::ICON))
                .child(driver),
        );
    }
    if let Some(migrated) = segments.migrated {
        left = left.child(
            div()
                .h_flex()
                .h_full()
                .px_3()
                .gap_1p5()
                .border_l_1()
                .border_color(tokens.border)
                .when(migrated, |s| {
                    s.child(
                        div()
                            .text_color(tokens.ok)
                            .child(theme::icon(IconName::Check, theme::ICON)),
                    )
                })
                .child(migrated_label(migrated)),
        );
    }
    let mut right = div().h_flex().h_full().gap_4().px_3().flex_shrink_0();
    for text in segments.latency.into_iter().chain(segments.right) {
        right = right.child(text);
    }
    div()
        .id(STATUS_BAR_ID)
        .test_support()
        .aria_label(label)
        .h_flex()
        .justify_between()
        .h(theme::STATUS_HEIGHT)
        .flex_shrink_0()
        .border_t_1()
        .border_color(tokens.border)
        .bg(tokens.surface)
        .text_size(theme::META_TEXT)
        .text_color(tokens.muted)
        .child(left)
        .child(right)
}
