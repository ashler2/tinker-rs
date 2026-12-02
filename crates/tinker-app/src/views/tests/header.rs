use super::*;
use crate::views::header::{MORE_MENU_ID, PALETTE_BUTTON_ID, SEGMENT_PHP_ID, WORKER_ID};
use crate::views::tab::Layout;
use gpui_kit::Pixels;

fn resize(h: &Harness, cx: &mut TestAppContext, width: f32) {
    cx.simulate_window_resize(h.window.into(), size(px(width), px(800.)));
    for _ in 0..3 {
        h.with_window(cx, |_, _| ());
    }
}

fn inside(h: &Harness, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    h.with_window(cx, |window, _| {
        let bounds = window.find(id).bounds();
        let width = window.viewport_size().width;
        bounds.left() >= px(0.) && bounds.right() <= width && bounds.size.width > px(0.)
    })
}

fn width(h: &Harness, cx: &mut TestAppContext, id: &'static str) -> Pixels {
    h.with_window(cx, |window, _| window.find(id).bounds().size.width)
}

fn open_crowded(cx: &mut TestAppContext) -> Option<Harness> {
    let h = open(cx)?;
    for _ in 0..7 {
        h.press(cx, "secondary-t");
    }
    Some(h)
}

#[gpui_kit::test]
fn the_header_keeps_its_menu_with_the_sidebar_open(cx: &mut TestAppContext) {
    let Some(h) = open_crowded(cx) else { return };
    resize(&h, cx, 1080.);
    assert_eq!(h.tab(cx).read_with(cx, |tab, _| tab.layout), Layout::Side);
    for id in [MORE_MENU_ID, PALETTE_BUTTON_ID, WORKER_ID, SEGMENT_PHP_ID] {
        assert!(inside(&h, cx, id), "{id} is off the edge at 1080");
    }

    h.press(cx, "secondary-b");
    assert!(h.read(cx, |w, _| w.sidebar));
    resize(&h, cx, 1080.);
    for id in [MORE_MENU_ID, PALETTE_BUTTON_ID, WORKER_ID] {
        assert!(
            inside(&h, cx, id),
            "{id} is off the edge with the sidebar open"
        );
    }
}

#[gpui_kit::test]
fn the_narrow_header_keeps_its_menu_and_the_worker_glyph(cx: &mut TestAppContext) {
    let Some(h) = open_crowded(cx) else { return };
    resize(&h, cx, 520.);
    for id in [MORE_MENU_ID, PALETTE_BUTTON_ID, WORKER_ID] {
        assert!(inside(&h, cx, id), "{id} is off the edge at 520");
    }
    assert!(inside(&h, cx, header_tab_id(0)));
    assert!(width(&h, cx, WORKER_ID) < px(30.), "only the glyph");
}
