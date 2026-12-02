//! The plain-PHP sandbox: starter code and the empty results pane with examples.

use crate::app::shortcut;
use crate::run_state::Status;
use crate::theme;
use crate::views::tab::{Tab, TabEvent};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::*;
use tinker_core::runtime::TargetSpec;

pub const SANDBOX_EMPTY_ID: &str = "sandbox-empty";

pub fn example_id(index: usize) -> ElementId {
    ElementId::Name(format!("example-{index}").into())
}

pub struct Example {
    pub title: &'static str,
    pub preview: &'static str,
    pub icon: IconName,
    pub code: &'static str,
}

pub const EXAMPLES: [Example; 3] = [
    Example {
        title: "Array pipeline",
        preview: "array_filter(…)",
        icon: IconName::Layers,
        code: "<?php\n\n$orders = [\n    ['id' => 1, 'total' => 120, 'paid' => true],\n    ['id' => 2, 'total' => 80, 'paid' => false],\n    ['id' => 3, 'total' => 45, 'paid' => true],\n];\n\n$paid = array_filter($orders, fn ($order) => $order['paid']);\ndump($paid);\n\narray_sum(array_column($paid, 'total'));\n",
    },
    Example {
        title: "String functions",
        preview: "ucwords(strtolower('…'))",
        icon: IconName::TextAlignStart,
        code: "<?php\n\n$title = '  the quick BROWN fox  ';\n\ndump(trim($title));\ndump(ucwords(strtolower(trim($title))));\n\nstr_replace(' ', '-', strtolower(trim($title)));\n",
    },
    Example {
        title: "Dates",
        preview: "->modify('+3 weekdays')",
        icon: IconName::Clock,
        code: "<?php\n\n$today = new DateTimeImmutable('today');\n\ndump($today->format('l j F Y'));\ndump($today->modify('+3 weekdays')->format('Y-m-d'));\n\n$today->diff(new DateTimeImmutable('first day of next month'))->days;\n",
    },
];

pub fn is_sandbox(spec: &TargetSpec) -> bool {
    spec.project.is_none() && spec.connection.is_local()
}

/// Commented plain-PHP code a new sandbox tab opens with.
pub fn starter(cx: &App) -> String {
    format!(
        "<?php\n\n\
         // Plain PHP, no project. {run} runs the code; each dump() shows a value on the way.\n\
         // Select a few lines and press {selection} to run just those.\n\n\
         $numbers = [3, 1, 4, 1, 5, 9, 2, 6];\n\n\
         $big = array_filter($numbers, fn ($n) => $n > 2);\n\
         dump($big);\n\n\
         $scaled = array_map(fn ($n) => $n * 10, $big);\n\
         sort($scaled);\n\n\
         $scaled;\n",
        run = shortcut("run", cx),
        selection = shortcut("run_selection", cx),
    )
}

/// Code for a new tab on `spec`: the starter in the sandbox, otherwise `fallback`.
pub fn new_tab_code(spec: &TargetSpec, fallback: &str, cx: &App) -> String {
    if is_sandbox(spec) {
        starter(cx)
    } else {
        fallback.to_owned()
    }
}

/// The idle, empty results pane of a sandbox tab; `None` for any other tab or state.
pub fn empty_state(tab: &Tab, cx: &mut Context<Tab>) -> Option<AnyElement> {
    if !is_sandbox(&tab.spec) || tab.run.status != Status::Idle {
        return None;
    }
    let tokens = theme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let title = format!("Press {} to run the code", shortcut("run", cx));
    let mut examples = div().v_flex().gap_1().mt_3().w(px(320.)).max_w_full();
    for (index, example) in EXAMPLES.iter().enumerate() {
        examples = examples.child(
            div()
                .id(example_id(index))
                .h_flex()
                .gap_2()
                .h(px(32.))
                .px_3()
                .rounded(theme::RADIUS)
                .border_1()
                .border_color(tokens.border)
                .text_color(tokens.fg)
                .cursor_pointer()
                .hover(|s| s.bg(tokens.surface_3))
                .child(
                    div()
                        .text_color(tokens.muted)
                        .child(theme::icon(example.icon, theme::ICON)),
                )
                .child(div().flex_1().child(example.title))
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_color(tokens.muted)
                        .truncate()
                        .child(example.preview),
                )
                .on_click(cx.listener(move |tab, event: &ClickEvent, window, cx| {
                    let code = EXAMPLES[index].code;
                    if event.modifiers().secondary(cx) {
                        cx.emit(TabEvent::OpenInNewTab(code.to_owned()));
                    } else {
                        tab.set_code(code, window, cx);
                    }
                }))
                .test_support()
                .aria_label(example.title)
                .into_any_element(),
        );
    }
    Some(
        div()
            .id(SANDBOX_EMPTY_ID)
            .test_support()
            .aria_label(title.clone())
            .v_flex()
            .items_center()
            .gap_1()
            .pt(px(48.))
            .text_size(theme::UI_TEXT)
            .text_color(tokens.muted)
            .child(theme::icon(IconName::Play, px(24.)))
            .child(div().mt_2().text_color(tokens.fg).child(title))
            .child(format!(
                "or start from an example ({}-click opens a new tab)",
                if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl"
                }
            ))
            .child(examples)
            .into_any_element(),
    )
}
