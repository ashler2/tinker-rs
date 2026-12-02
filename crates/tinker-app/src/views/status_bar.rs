use crate::run_state::{format_bytes, format_duration, format_ms};
use crate::views::tab::{SessionSlot, Tab};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::*;
use std::path::Path;
use tinker_core::detect::PhpSource;
use tinker_core::runtime::WarmState;

pub const STATUS_BAR_ID: &str = "status-bar";

/// Status bar segments, left to right.
pub fn segments(tab: &Tab) -> Vec<String> {
    let mut out = Vec::new();
    let project = tab.spec_project().map(|p| {
        Path::new(p)
            .file_name()
            .map_or_else(|| p.to_owned(), |n| n.to_string_lossy().into_owned())
    });
    out.push(project.unwrap_or_else(|| "Sandbox".into()));

    let ready = tab.run.ready.as_ref();
    if let Some(ready) = ready {
        out.push(match &ready.framework {
            Some(framework) => format!("{} {}", framework.name, framework.version),
            None => format!("{} driver", ready.driver),
        });
    }

    match &tab.session {
        SessionSlot::Opening | SessionSlot::Closed => out.push("Finding PHP…".into()),
        SessionSlot::Failed(reason) => out.push(format!("No PHP: {reason}")),
        SessionSlot::Open(session) => {
            let info = session.info();
            let version = ready
                .map(|r| r.php.clone())
                .or_else(|| info.php_version.clone());
            let mut php = match version {
                Some(version) => format!("PHP {version}"),
                None => "PHP".into(),
            };
            if let Some(source) = info.php_source {
                php.push_str(&format!(" ({})", source_label(source)));
            }
            out.push(php);
            if !info.local {
                out.push(info.connection.clone());
            }
        }
    }

    out.push(
        match &tab.warm {
            WarmState::Ready { .. } => "warm",
            WarmState::Booting => "booting",
            WarmState::Idle => "cold",
            WarmState::Failed(_) => "boot failed",
        }
        .into(),
    );

    if let Some(summary) = &tab.run.summary {
        let timings = &summary.timings;
        let mut time = match timings.php_ms {
            Some(php) => format!(
                "{} php · {} total",
                format_ms(php),
                format_duration(timings.total)
            ),
            None => format!("{} total", format_duration(timings.total)),
        };
        if !timings.warm {
            time.push_str(" (cold)");
        }
        out.push(time);
    }
    if let Some(done) = &tab.run.done {
        out.push(format_bytes(done.memory_peak));
    }
    out
}

fn source_label(source: PhpSource) -> &'static str {
    match source {
        PhpSource::Explicit => "override",
        PhpSource::ProjectSetting => "project setting",
        PhpSource::GlobalSetting => "settings",
        PhpSource::Herd => "Herd",
        PhpSource::HerdIsolated => "Herd isolated",
        PhpSource::Path => "PATH",
    }
}

pub fn status_bar(tab: &Tab, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let segments = segments(tab);
    let warm_color = match &tab.warm {
        WarmState::Ready { .. } => theme.success,
        WarmState::Booting => theme.warning,
        WarmState::Failed(_) => theme.danger,
        WarmState::Idle => theme.muted_foreground,
    };
    let label = segments.join(" | ");
    let mut bar = div()
        .id(STATUS_BAR_ID)
        .test_support()
        .aria_label(label)
        .h_flex()
        .gap_3()
        .px_3()
        .py_1()
        .border_t_1()
        .border_color(theme.status_bar_border)
        .bg(theme.status_bar)
        .text_xs()
        .text_color(theme.muted_foreground);
    for segment in segments {
        let is_warm = matches!(
            segment.as_str(),
            "warm" | "booting" | "cold" | "boot failed"
        );
        bar = if is_warm {
            bar.child(
                div()
                    .h_flex()
                    .gap_1()
                    .child(div().size(px(7.)).rounded_full().bg(warm_color))
                    .child(segment),
            )
        } else {
            bar.child(div().child(segment))
        };
    }
    bar
}
