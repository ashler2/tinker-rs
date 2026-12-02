use crate::views::workspace::Workspace;
#[cfg(test)]
use gpui_kit::assets::IconName;
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use std::borrow::Cow;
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
        CommandPalette,
        ShowShortcuts,
        ThemeSystem,
        ThemeLight,
        ThemeDark,
        About,
        FocusResults,
        ToggleSidebar,
        RunSelection,
        ResultsUp,
        ResultsDown,
        ResultsLeft,
        ResultsRight,
        PreviousCard,
        NextCard,
        FocusFilter,
        CopyRow,
        ResultsEscape,
    ]
);

gpui_kit::assets::icon_assets!(
    pub ExtraIcons,
    [
        Zap,
        Pin,
        Lock,
        Server,
        Laptop,
        Box,
        Container,
        Database,
        Shield,
        FlaskConical,
        Code,
        FileCode,
        Layers,
        Keyboard,
        Terminal,
        Plug,
        Bookmark,
        Command,
        Table,
        ListTree,
        TextAlignStart,
        Eraser,
        Maximize2,
        ArrowUpDown,
        ListFilter,
        Package,
        Clock,
        Monitor,
        Play,
        Square,
        Star,
        PanelLeft,
        CircleX,
        Braces,
    ]
);

/// Every icon the app draws; each must resolve through [`AppAssets`].
#[cfg(test)]
pub const ICONS: &[IconName] = &[
    IconName::Zap,
    IconName::Pin,
    IconName::Lock,
    IconName::Server,
    IconName::Laptop,
    IconName::Box,
    IconName::Container,
    IconName::Database,
    IconName::Shield,
    IconName::FlaskConical,
    IconName::Code,
    IconName::FileCode,
    IconName::Layers,
    IconName::Keyboard,
    IconName::Terminal,
    IconName::Plug,
    IconName::Bookmark,
    IconName::Command,
    IconName::Table,
    IconName::ListTree,
    IconName::TextAlignStart,
    IconName::Eraser,
    IconName::Maximize2,
    IconName::ArrowUpDown,
    IconName::ListFilter,
    IconName::Package,
    IconName::Clock,
    IconName::Monitor,
    IconName::Play,
    IconName::Square,
    IconName::Star,
    IconName::PanelLeft,
    IconName::CircleX,
    IconName::CircleAlert,
    IconName::LoaderCircle,
    IconName::Ellipsis,
    IconName::Search,
    IconName::Plus,
    IconName::Close,
    IconName::Check,
    IconName::ChevronDown,
    IconName::Folder,
    IconName::FolderOpen,
    IconName::Settings,
    IconName::Sun,
    IconName::Moon,
    IconName::Info,
    IconName::Braces,
    IconName::Copy,
    IconName::Minimize,
    IconName::Eye,
    IconName::EyeOff,
    IconName::ChevronRight,
    IconName::ArrowUp,
    IconName::ArrowDown,
    IconName::ArrowLeft,
    IconName::TriangleAlert,
    IconName::ExternalLink,
    IconName::Undo2,
    IconName::CircleCheck,
    IconName::RefreshCw,
];

/// gpui-kit's default icons plus [`ExtraIcons`].
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == crate::views::tab::ERROR_DOT {
            return Ok(Some(Cow::Borrowed(crate::views::tab::ERROR_DOT_SVG)));
        }
        match ExtraIcons.load(path)? {
            Some(data) => Ok(Some(data)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = ExtraIcons.list(path)?;
        all.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(all)
    }
}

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
    crate::views::guard::bind_keys(cx);
    crate::views::switcher::bind_keys(cx);
    cx.set_global(Shortcuts(overrides));
}

pub fn storage() -> Storage {
    Storage::from_os_dirs().unwrap_or_else(|_| Storage::at(std::env::temp_dir().join("tinker-rs")))
}

pub fn target(project: Option<&std::path::Path>) -> TargetSpec {
    project.map_or_else(TargetSpec::sandbox, TargetSpec::local)
}

/// Transparent macOS titlebar with the traffic lights centred in the 40 px header; client-side
/// decorations elsewhere (the header draws the caption buttons).
pub fn window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    let mut options = TitleBar::window_options();
    if let Some(titlebar) = &mut options.titlebar {
        titlebar.title = Some("tinker-rs".into());
        titlebar.traffic_light_position = Some(point(px(14.), px(13.)));
    }
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_decorations: Some(WindowDecorations::Client),
        window_min_size: Some(size(px(480.), px(320.))),
        ..options
    }
}

pub fn run(started: Instant, project: Option<std::path::PathBuf>) {
    let timing = timing_enabled();
    let runtime = Runtime::new(storage());

    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            bind_keys(cx, runtime.storage());
            cx.on_window_closed(|cx, _| cx.quit()).detach();

            let bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
            let options = window_options(bounds);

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

#[cfg(test)]
mod tests {
    use super::{AppAssets, ICONS};
    use gpui_kit::AssetSource;

    #[test]
    fn every_icon_resolves() {
        for &icon in ICONS {
            let path = icon.path();
            let loaded = AppAssets.load(&path).ok().flatten();
            assert!(loaded.is_some(), "{path} is not bundled");
        }
    }
}
