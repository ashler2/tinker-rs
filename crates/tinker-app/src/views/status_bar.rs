use crate::run_state::{format_bytes, format_ms};
use crate::theme;
use crate::views::tab::{SessionSlot, Tab};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::StyledExt;
use gpui_kit::*;

pub const STATUS_BAR_ID: &str = "status-bar";

/// Status bar text: what the target is on the left, the last run's cost on the right.
#[derive(Debug, Default, PartialEq)]
pub struct Segments {
    pub left: Vec<String>,
    /// The database driver (drawn with an icon after `left`).
    pub database: Option<String>,
    pub right: Vec<String>,
}

impl Segments {
    /// Left segments including the database, in display order.
    pub fn left_all(&self) -> Vec<String> {
        self.left
            .iter()
            .cloned()
            .chain(self.database.clone())
            .collect()
    }
}

pub fn segments(tab: &Tab) -> Segments {
    let mut out = Segments::default();
    if let SessionSlot::Failed(reason) = &tab.session {
        out.left.push(format!("No PHP: {reason}"));
    }
    if let Some(ready) = &tab.run.ready {
        if let Some(framework) = &ready.framework {
            out.left
                .push(format!("{} {}", framework.name, framework.version));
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
    out
}

pub fn status_bar(tab: &Tab, cx: &App) -> impl IntoElement + use<> {
    let tokens = theme::tokens(cx);
    let segments = segments(tab);
    let label = segments
        .left_all()
        .into_iter()
        .chain(segments.right.iter().cloned())
        .collect::<Vec<_>>()
        .join(" | ");
    let segment = |text: String| div().h_flex().h_full().px_3().child(text);
    let mut left = div().h_flex().h_full().min_w_0().overflow_hidden();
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
    let mut right = div().h_flex().h_full().gap_4().px_3().flex_shrink_0();
    for text in segments.right {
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
