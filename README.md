# tinker-rs

A fast, native desktop app for running PHP and Laravel code against your real projects: on this machine, inside a Docker container or over SSH. Written in Rust with [GPUI](https://www.gpui.rs/). It runs on macOS, Windows and Linux.

![tinker-rs running a dump and a collection against a Laravel app](docs/screenshot-dark.jpg)

Type some PHP, press **⌘R**, and see the result as a card you can explore: a tree for a model, a sortable table for a collection, and every query it ran, flagged when it's repeated (N+1), slow or a write.

- **Fast.** The app opens in about a third of a second. The project is booted in the background before you press Run, so a warm Laravel run takes milliseconds, not the second or two a cold `artisan tinker` boot takes.
- **Native.** No Electron and no web view. The window is drawn on the GPU.
- **Safe near production.** Staging and production connections are clearly coloured, the first run asks first, and code that looks like it writes asks you to type the connection name.
- **Yours.** It runs your own project's code and vendor folder, with your PHP. Nothing is copied to the target: the runner is streamed over stdin.

> Status: early (0.x). It's used daily on macOS. Windows and Linux build and pass CI but are less tested. Builds aren't signed yet.

## Quick start

You need Rust (stable) and PHP 8.2+. On macOS, Laravel Herd's PHP is found automatically, including `herd isolate` versions. Otherwise the app uses `php` on your `PATH`, or the PHP you set in Settings.

```bash
git clone https://github.com/ashler2/tinker-rs
cd tinker-rs
cargo run --release -p tinker-app
```

On first launch, pick the Sandbox (plain PHP, nothing to set up), a project found in Herd's parked folders, or any folder with **Open folder…**. Then write code and press **⌘R**. The last expression is the result, so you don't need `return`.

```php
dump(User::first());
User::where('created_at', '>', now()->subWeek())->get()
```

To build an installable app instead (`.app`/`.dmg`, `.deb`/AppImage or an NSIS `.exe`), see [Packaging](#packaging).

## What you get

**Editor**
- PHP highlighting and completion: classes, methods, model attributes and relations from your project, with signatures and docblocks on hover.
- Run everything (⌘R) or just the selected lines (⇧⌘R).
- Errors mark the failing line in the editor.

**Results**
- One card per `dump()` plus the final value. Each card can show a tree, a table or plain text. You can copy a value or its path, pin a card, or expand it to fill the pane.
- Tables of models or arrays (up to 5,000 rows): sort, filter, pick a row with the keyboard and copy it as JSON, or copy the whole table as CSV.
- Model `$hidden` attributes (passwords, tokens) are masked until you reveal them, and are never saved or printed by `--smoke`.
- Error card: the class, the message, your code's line, app frames that open in your editor, and vendor frames folded away.
- **Queries** tab: count, total and slowest time. Repeated queries are grouped as `×N` with an N+1 flag and a fix hint. Queries over `slow_query_ms` are marked slow, and writes are marked in red.
- **Output** tab: `echo` output, warnings, Laravel log lines and stderr.
- A run strip keeps each tab's last 10 runs. Click an older run to see it again, restore its code, or re-run it from the palette.

**Projects and connections**
- Laravel, Orchestra Testbench packages, any Composer project, or bare PHP.
- Docker (`docker exec`) and SSH (your system `ssh`, so `~/.ssh/config`, keys and agents work) connections.
- Each tab has its own project, connection and code, restored on launch.
- Per-project history (last 50 runs, and starred runs are kept for good), plus project and global snippets.

**Getting around**
- Command palette (⇧⌘P) with prefixes: `#` snippets, `/` projects, `@` connections, `!` history.
- Keyboard first: every command has a configurable shortcut, and the results pane can be driven entirely from the keyboard.
- Light and dark themes, following the OS by default.

## Keyboard shortcuts

`Cmd` on macOS, `Ctrl` on Windows and Linux.

| Shortcut | Command (`shortcuts` key) |
|---|---|
| Cmd+R | Run code (`run`) |
| Cmd+Shift+R | Run the selected lines, or the cursor's line (`run_selection`) |
| Cmd+. | Cancel run (`cancel_run`) |
| Cmd+K | Clear output (`clear_output`) |
| Cmd+T | New tab on the same project (`new_tab`) |
| Cmd+W | Close tab (`close_tab`) |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab (`next_tab`, `previous_tab`) |
| Cmd+1 … Cmd+8, Cmd+9 | Go to tab 1–8, last tab (`select_tab_1` … `select_tab_9`) |
| Cmd+O | Open project folder (`open_project`) |
| Cmd+Shift+O | Projects dialog: recent projects and Sandbox (`show_projects`) |
| Cmd+B | Toggle the sidebar (`toggle_sidebar`) |
| Cmd+Shift+H / Cmd+Shift+S | Open the sidebar with its search focused (`show_history`, `show_snippets`) |
| Cmd+S | Save as snippet, in the sidebar (`save_snippet`) |
| Cmd+J | Move focus between the editor and the results (`focus_results`) |
| Cmd+Shift+C | Connections (`show_connections`) |
| Cmd+, | Settings (`show_settings`) |
| Ctrl+Space | Show completions (`show_completions`) |
| Cmd+Shift+P | Command palette (`command_palette`) |
| Esc | Close a dialog or the palette |

With the results focused: Up/Down pick a table row, Left/Right a column, Cmd+C copies the row as JSON, `[` / `]` move between cards, `/` focuses the card's filter and Esc clears it (or leaves an expanded card). A key strip at the bottom of the results lists these.

Without a default shortcut (bind them under `shortcuts`): `show_shortcuts`, `theme_system`, `theme_light`, `theme_dark`, `about`.

In the command palette, type to fuzzy-search commands, or start with `#` for snippets, `/` for projects (recent and Sandbox), `@` for connections or `!` for history (only past runs of this tab's project are listed). Results are grouped (Commands, Snippets, History, Projects, Connections) with shortcuts or details on the right. Up/Down move, Enter runs the selection, Cmd+Enter opens it in a new tab; Cmd+Enter never runs code, so it can't start a production run.

Override any of them in `settings.json` under `shortcuts`, using gpui key notation with `secondary` for Cmd/Ctrl, e.g. `"run": "secondary-enter"`. An empty string unbinds a command. Changes apply on the next launch.

## Settings and data

| What | macOS | Linux | Windows |
|---|---|---|---|
| `settings.json`, `connections.json`, global `snippets/` | `~/Library/Application Support/tinker-rs` | `~/.config/tinker-rs` | `%APPDATA%\tinker-rs` |
| Tabs, recent projects, per-project PHP, history | `~/Library/Application Support/tinker-rs` | `~/.local/share/tinker-rs` | `%APPDATA%\tinker-rs` |
| OPcache file cache | `~/Library/Caches/tinker-rs` | `~/.cache/tinker-rs` | `%LOCALAPPDATA%\tinker-rs` |

`settings.json` keys: `php`, `editor_url` (`{file}`, `{line}`; default PhpStorm), `font_size`, `auto_run`, `autocomplete` (suggest while typing, default on), `run_timeout_secs` (default 30), `max_rows` (rows kept for a top-level list, default 5000; nested lists keep 200), `shortcuts`. Most are also in the Settings dialog.

## Snippets

Snippets are `.php` files. Global ones live in the config dir's `snippets/`. Project ones live in `.tinker-rs/snippets/` in the project; `.tinkerwell/snippets/` is read too. A docblock can name and describe them:

```php
<?php
/**
 * @label Recent users
 * @description Last ten sign-ups.
 */
User::latest()->take(10)->get()
```

Save the editor as a snippet with Cmd+S; find them with Cmd+Shift+S or `#` in the palette.

## Connections

A connection runs the same code somewhere other than this machine. Nothing is copied to the target: the runner is sent over stdin.

- **Docker**: `docker exec -i [-u user] <container> php ...`. Set the container, the project path inside it and optionally the PHP binary.
- **SSH**: the system `ssh`, so `~/.ssh/config`, keys and agents work. Set the host, the remote project path and optionally PHP. Auto-run is always off over SSH.

The header's connection segment lists Local, Docker and SSH connections with their state (connected, connecting with Cancel, failed with the ssh error and Retry). On a tab that has code, picking another connection or project opens a new tab; hold Alt (⌥) to switch the current tab instead.

### Environments and run safety

Each connection has an environment: Local, Staging, Production, or "From APP_ENV" (the default for Docker and SSH: the app's `APP_ENV` decides once the worker boots). Local projects are always local. Staging and production tabs show a coloured tab mark, a 2 px line across both panes and a status-bar segment (red for production, teal for staging).

Before a run, the code is scanned for calls that may write (`update`, `save`, `delete`, `create*`, `insert*`, `sync*`, `truncate`, `DB::statement`, `Schema::drop*`, …), ignoring comments and strings. The scan can't see writes inside your own methods, so it never calls code safe; the Queries tab marks the writes that actually ran.

- **Production**: the first run on a connection after launch shows a sheet with the target, path and app (Enter runs, Esc cancels). Whenever possible writes are detected, a dialog shows the flagged lines and asks you to type the connection name; Cmd+Shift+Enter (or Enter) then runs. There is no "don't ask again", and Cmd+R does nothing while it is open.
- **Staging**: destructive calls (`truncate`, `forceDelete`, `DB::statement`/`unprepared`, `Schema::drop*`) ask for the typed name; other writes ask only when the connection's "Confirm writes on staging" is on (off by default).
- **Local**: never asks.
- A remote connection whose `APP_ENV` isn't known yet (worker still booting) gets the first-run sheet.

## Headless smoke runs

`--smoke` runs code through the same path as the UI, prints one JSON line (outcome, result tree and text, dumps (without `$hidden` values), queries, output, error, PHP and framework versions, timings) and exits nonzero on errors. Used for verification without a window.

```bash
tinker-rs --smoke 'App\Models\User::count()' --project ~/Sites/app [--php php84]
```

`TINKER_RS_TIMING=1` prints window-open, first-frame and Run-to-painted timings to stderr.

## Architecture

```
crates/tinker-core   no UI: protocol types, transports (local/Docker/SSH), PHP detection, warm
                     worker pool, project watcher, settings/history/snippets storage
crates/tinker-app    GPUI (gpui-kit) UI and the `tinker-rs` binary; thin over core
php/                 the runner, embedded into core; protocol in php/PROTOCOL.md
```

PHP starts with a tiny `-r` loader that reads the runner from stdin, boots the project, reports `ready` and waits. Code goes in as one framed message; results come back as NDJSON events (output, dump, query, warning, log, result, error, done). See `crates/tinker-core/README.md`.

## Packaging

```bash
cargo install cargo-packager --locked
scripts/package.sh             # macOS: .app + .dmg; Linux: .deb + AppImage; Windows: NSIS .exe
scripts/package.sh wix         # or pick formats
```

Output goes to `target/packages`. Config is `[package.metadata.packager]` in `crates/tinker-app/Cargo.toml`; the icon is generated by `scripts/make-icon.py`. Builds are unsigned: macOS will ask you to right-click > Open the first time. Signing and notarisation are not set up yet.

Launched from Finder or the Dock, the app reads your login shell's `PATH` once in the background (`$SHELL -ilc`, 2 s timeout) and adds `/opt/homebrew/bin`, `/usr/local/bin`, `~/.local/bin`, `~/.cargo/bin` and Herd's bin dir. That `PATH` is used to find PHP, `docker` and `ssh`, and is passed to them. Started from a terminal, its `PATH` is used as is.


## Development

```bash
cargo build                                  # whole workspace
cargo test --workspace                       # all tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

Tests use Herd's PHP or `TINKER_PHP`. The Laravel and Testbench runner tests need the fixtures, and skip when they're missing:

```bash
scripts/make-laravel-fixture.sh              # target/fixtures/laravel, 10 seeded users
scripts/make-testbench-fixture.sh            # target/fixtures/testbench
TINKER_FIXTURE=$PWD/target/fixtures/laravel cargo test --workspace
```

Linux needs the GPUI system libraries: `pkg-config libfontconfig1-dev libfreetype6-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev libvulkan1` (see `.github/workflows/ci.yml`).

CI runs fmt, clippy and the tests on Linux and Windows for every push to `main`. The UI is tested headlessly with GPUI's test platform (`crates/tinker-app/src/views/tests`), so the tests don't need a display.

The specs live in `plan/` and the design work in `design/`.

## Versioning

tinker-rs follows [Semantic Versioning](https://semver.org/). While it's 0.x, a minor bump (0.2 → 0.3) may change settings or behaviour, and a patch bump (0.2.0 → 0.2.1) is fixes only.

- The version is set once, in `[workspace.package]` in the root `Cargo.toml`, and both crates inherit it. The app shows it under **About** in the `⋯` menu.
- Every change worth noting goes under **Unreleased** in [CHANGELOG.md](CHANGELOG.md) in the same commit.
- To release: move **Unreleased** to a new version heading with the date, bump the version in `Cargo.toml`, commit `Release vX.Y.Z`, and tag it `vX.Y.Z`.

## Not yet

Magic comments, a log viewer, an LSP-backed language server, HTML/mail preview, Xdebug, frameworks other than Laravel/Testbench, Vapor/Forge/Kubernetes connections, auto-update, and code signing and notarisation.

## License

Not chosen yet. Until a license is added, all rights are reserved.
