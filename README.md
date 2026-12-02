# tinker-rs

A fast, native desktop app for running PHP and Laravel code against your local projects. Built in Rust.

Status: early MVP.

## Keyboard shortcuts

`Cmd` on macOS, `Ctrl` on Windows and Linux.

| Shortcut | Command (`shortcuts` key) |
|---|---|
| Cmd+R | Run code (`run`) |
| Cmd+. | Cancel run (`cancel_run`) |
| Cmd+K | Clear output (`clear_output`) |
| Cmd+T | New tab on the same project (`new_tab`) |
| Cmd+W | Close tab (`close_tab`) |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab (`next_tab`, `previous_tab`) |
| Cmd+1 … Cmd+8, Cmd+9 | Go to tab 1–8, last tab (`select_tab_1` … `select_tab_9`) |
| Cmd+O | Open project folder (`open_project`) |
| Cmd+Shift+O | Recent projects and Sandbox (`show_projects`) |
| Cmd+Y | History (`show_history`) |
| Cmd+Shift+S | Snippets (`show_snippets`) |
| Cmd+S | Save as snippet (`save_snippet`) |
| Cmd+Shift+C | Connections (`show_connections`) |
| Cmd+, | Settings (`show_settings`) |
| Cmd+Shift+P | Command palette (`command_palette`) |
| Esc | Close the side panel or palette |

In the command palette, type to fuzzy-search commands, or start with `#` for snippets, `/` for projects (recent and Sandbox), `@` for connections or `!` for history. Up/Down move, Enter runs the selection, Cmd+Enter opens it in a new tab.

Override any of them in `settings.json` under `shortcuts`, using gpui key notation with `secondary` for Cmd/Ctrl, e.g. `"run": "secondary-enter"`. An empty string unbinds a command. Changes apply on the next launch.

Settings live in the OS config dir (`~/Library/Application Support/tinker-rs/settings.json` on macOS).
