use crate::views::workspace::Workspace;
use gpui_kit::*;
use std::time::Instant;
use tinker_core::runtime::{Runtime, TargetSpec};
use tinker_core::storage::Storage;

const TIMING_ENV: &str = "TINKER_RS_TIMING";

actions!(
    tinker,
    [
        Run,
        CancelRun,
        ClearOutput,
        NewTab,
        CloseTab,
        NextTab,
        PreviousTab,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectTab9,
        OpenProject,
        ShowProjects,
        ShowHistory,
        ShowSnippets,
        SaveSnippet,
        ShowConnections,
        ShowSettings,
        ClosePanel,
        CommandPalette,
    ]
);

/// `TINKER_RS_TIMING` is set: print startup and run timings to stderr.
pub fn timing_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os(TIMING_ENV).is_some())
}

/// Shortcut label for a command in the keymap table, with the user's overrides.
pub fn shortcut(name: &str, cx: &App) -> String {
    let overrides = cx
        .try_global::<Shortcuts>()
        .map(|s| s.0.clone())
        .unwrap_or_default();
    crate::keymap::label_for(name, &overrides).unwrap_or_default()
}

/// The `shortcuts` setting the keymap was bound with.
pub struct Shortcuts(pub std::collections::BTreeMap<String, String>);

impl Global for Shortcuts {}

pub fn bind_keys(cx: &mut App, storage: &Storage) {
    let overrides = storage.settings().shortcuts;
    crate::keymap::bind(cx, &overrides);
    cx.set_global(Shortcuts(overrides));
}

pub fn storage() -> Storage {
    Storage::from_os_dirs().unwrap_or_else(|_| Storage::at(std::env::temp_dir().join("tinker-rs")))
}

pub fn target(project: Option<&std::path::Path>) -> TargetSpec {
    project.map_or_else(TargetSpec::sandbox, TargetSpec::local)
}

pub fn run(started: Instant, project: Option<std::path::PathBuf>) {
    let timing = timing_enabled();
    let runtime = Runtime::new(storage());

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            bind_keys(cx, runtime.storage());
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
                cx.new(|cx| Workspace::restore(runtime, project.as_deref(), window, cx))
            })
            .expect("open main window");

            if timing {
                eprintln!("[timing] window opened after {:?}", started.elapsed());
            }
        });
}
