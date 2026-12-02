//! GUI startup: one window holding the workspace view.

use crate::views::workspace::Workspace;
use gpui_kit::*;
use std::time::Instant;

/// Set to print startup timings to stderr.
const TIMING_ENV: &str = "TINKER_RS_TIMING";

pub fn run(started: Instant) {
    let timing = std::env::var_os(TIMING_ENV).is_some();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();

            let bounds = Bounds::centered(None, size(px(1000.), px(700.)), cx);
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("tinker-rs".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                if timing {
                    window.on_next_frame(move |_, _| {
                        eprintln!("[timing] first frame after {:?}", started.elapsed());
                    });
                }
                cx.new(|cx| Workspace::new(window, cx))
            })
            .expect("open main window");

            if timing {
                eprintln!("[timing] window opened after {:?}", started.elapsed());
            }
        });
}
