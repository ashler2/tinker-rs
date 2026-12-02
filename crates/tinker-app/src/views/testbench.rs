//! Testbench package tabs: the booted package providers above the results.

use crate::theme;
use crate::views::tab::{Section, Tab};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::*;
use tinker_core::protocol::TestbenchInfo;

pub const PROVIDERS_LINE_ID: &str = "providers-line";

pub fn info(tab: &Tab) -> Option<&TestbenchInfo> {
    tab.run.ready.as_ref()?.testbench.as_ref()
}

/// `Package providers booted: A, B` with short class names.
pub fn providers_text(info: &TestbenchInfo) -> String {
    let names: Vec<&str> = info
        .providers
        .iter()
        .map(|class| class.rsplit('\\').next().unwrap_or(class))
        .collect();
    if names.is_empty() {
        "No package providers booted".into()
    } else {
        format!("Package providers booted: {}", names.join(", "))
    }
}

pub fn providers_line(tab: &Tab, cx: &App) -> Option<AnyElement> {
    let info = info(tab).filter(|_| tab.view.section == Section::Result)?;
    let tokens = theme::tokens(cx);
    let text = providers_text(info);
    let (label, classes) = text.split_once(": ").unwrap_or((&text, ""));
    Some(
        div()
            .id(PROVIDERS_LINE_ID)
            .test_support()
            .aria_label(text.clone())
            .h_flex()
            .flex_shrink_0()
            .gap_1p5()
            .h(px(28.))
            .px_3()
            .border_b_1()
            .border_color(tokens.border)
            .text_size(theme::META_TEXT)
            .text_color(tokens.muted)
            .child(
                div()
                    .text_color(tokens.ok)
                    .child(theme::icon(IconName::Check, theme::ICON)),
            )
            .child(if classes.is_empty() {
                label.to_owned()
            } else {
                format!("{label}:")
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(tokens.fg)
                    .child(classes.to_owned()),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{TestbenchInfo, providers_text};

    #[test]
    fn providers_text_uses_short_class_names() {
        let info = TestbenchInfo {
            version: "10.6.1".into(),
            providers: vec!["Spatie\\LaravelData\\LaravelDataServiceProvider".into()],
            migrated: Some(true),
        };
        assert_eq!(
            providers_text(&info),
            "Package providers booted: LaravelDataServiceProvider"
        );
        let none = TestbenchInfo {
            providers: vec![],
            ..info
        };
        assert_eq!(providers_text(&none), "No package providers booted");
    }
}
