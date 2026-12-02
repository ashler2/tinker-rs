# Changelog

All notable changes to tinker-rs. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/). See the README's Versioning section for how releases are cut.

## [Unreleased]

### Added
- MIT license.

## [0.2.0] - 2026-12-02

The redesign. The window, results and safety model were rebuilt around the iteration 2 design.

### Added
- 40 px header with project, connection and PHP segments and a worker status (ready, warming, running, connecting, failed), and a status bar with PHP time, SQL time and memory.
- Light and dark themes (`theme` in `settings.json`), following the OS by default.
- Resizable editor/results split that stacks the panes when the results get narrower than 440 px.
- Searchable sidebar for history and snippets (⌘B), with starred history entries kept for good.
- Focusable results pane driven by the keyboard (⌘J), and Run selection (⇧⌘R).
- Card headers with value badges, colour-coded values, row copy and a per-card `$hidden` reveal. Hidden model attributes are masked everywhere, including `--smoke`.
- Output tab with warnings, Laravel log lines and stderr.
- Rebuilt error card: app and vendor frames, and jumps to the editor line.
- Run strip: each tab's last 10 runs as chips, with old runs viewable and restorable, pinned runs saved with the tab, and `Re-run #n` in the palette.
- First-run project picker with the Sandbox, Herd parked projects and Docker/SSH connections. Sandbox starter code and examples.
- Testbench package support: versions, migrations and the booted providers.
- Environments (Local, Staging, Production, or from `APP_ENV`), shown as a coloured tab mark, window edge, status segment and window title.
- Run guard: a first-run sheet on production, and a typed-name confirmation for code that looks like it writes.
- Connection switcher with connected, connecting and failed states. Picking a target on a tab with code opens a new tab; ⌥ switches the current one.
- Queries tab: summary, Grouped or In order view, `×N` groups with an N+1 flag and fix hint, slow-query (`slow_query_ms`) and write marking.
- PHP syntax colours in the editor, and an error dot in the gutter on the failing line.
- Dimmed backdrop behind the command palette.

### Changed
- The command palette is restyled with group labels, a right-hand column and a prefix footer. Matches are ranked by position, and only the newest re-run is shown unless you name one.
- Projects, Connections and Settings open as dialogs.
- Card headers stay on one line, folding the filter when narrow. The run strip shows only whole chips plus a `+n` menu. The key strip shows only the keys that apply.
- Long SQL wraps in the Queries tab.

### Fixed
- An error's popover no longer stays on screen after the code is edited or re-run.
- The header shrinks instead of pushing the `⋯` menu off narrow windows.
- The PHP loader exits with a clear error when stdin ends before the runner arrives.

## [0.1.0] - 2026-12-02

First usable version (MVP).

### Added
- Native GPUI window with a PHP editor, tabs restored on launch, and a command palette with configurable shortcuts.
- Warm, pre-booted PHP worker per target. A fresh process runs each time, and project file changes trigger a reboot.
- Local, Docker and SSH connections. The runner is streamed over stdin, so nothing is installed on the target.
- Laravel, Testbench, Composer and plain PHP projects, with Laravel Herd PHP detection, including `herd isolate`.
- Result cards with tree, table and text views. Tables can be sorted, filtered and copied as JSON or CSV.
- Error card with frames that open in your editor, a queries list, and output.
- Per-project history, project and global snippets, and settings.
- Autocomplete for classes, methods, model attributes and relations, with hover docs.
- `--smoke` headless mode for scripted checks.
- Packaging with cargo-packager: `.app`/`.dmg`, `.deb`/AppImage and NSIS.

[Unreleased]: https://github.com/ashler2/tinker-rs/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/ashler2/tinker-rs/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/ashler2/tinker-rs/releases/tag/v0.1.0
