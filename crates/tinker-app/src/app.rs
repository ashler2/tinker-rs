use crate::views::workspace::{KEY_CONTEXT, Workspace};
use gpui_kit::*;
use std::time::Instant;
use tinker_core::runtime::{Runtime, TargetSpec};
use tinker_core::storage::Storage;

const TIMING_ENV: &str = "TINKER_RS_TIMING";

actions!(tinker, [Run, CancelRun, ClearOutput]);

pub fn shortcut_label(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

pub fn bind_keys(cx: &mut App) {
    let context = Some(KEY_CONTEXT);
    let (run, cancel, clear) = if cfg!(target_os = "macos") {
        ("cmd-r", "cmd-.", "cmd-k")
    } else {
        ("ctrl-r", "ctrl-.", "ctrl-k")
    };
    cx.bind_keys([
        KeyBinding::new(run, Run, context),
        KeyBinding::new(cancel, CancelRun, context),
        KeyBinding::new(clear, ClearOutput, context),
    ]);
}

pub fn storage() -> Storage {
    Storage::from_os_dirs().unwrap_or_else(|_| Storage::at(std::env::temp_dir().join("tinker-rs")))
}

pub fn target(project: Option<&std::path::Path>) -> TargetSpec {
    project.map_or_else(TargetSpec::sandbox, TargetSpec::local)
}

pub fn run(started: Instant, project: Option<std::path::PathBuf>) {
    let timing = std::env::var_os(TIMING_ENV).is_some();
    let runtime = Runtime::new(storage());
    let spec = target(project.as_deref());

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();

            let bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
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
                cx.new(|cx| Workspace::new(runtime, spec, window, cx))
            })
            .expect("open main window");

            if timing {
                eprintln!("[timing] window opened after {:?}", started.elapsed());
            }
        });
}
