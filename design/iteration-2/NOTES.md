# Iteration 2: main window

`index.html` holds frames A–M (dark default; toggle top right, or `?theme=light`; `?f=H` shows one frame). `preview.png` is the full page, `frames/<letter>.png` each frame in dark.
Keys: Vc / Ic / Uc n = change n in iteration-1 `critique-visual.md` / `critique-interaction.md` / `critique-usage.md`.

## What changed vs iteration 1

| Change | Answers | Frames |
|---|---|---|
| Violet only on Run, focus ring, selection, caret. Header tab = fill only; results tab underline and progress line are `fg`/`muted`; current run chip = `surface-3` fill | Vc3 | all |
| Local neutral (no dot); staging teal; prod red only on tab pill, 2 px edge, status segment; "PROD" in the native window title | Vc1, Vc2, Ic-Q2 | A, C, F |
| Three bordered switchers → one borderless segmented control (project, connection, PHP; PHP read-only with lock on SSH) | Vc4 | all |
| Each fact once: editor header = path; run chip = rows + total time; status bar = php / SQL / memory; results header = "Done"/"Error" only; no APP_ENV on local | Vc4, Uc-Dana | A, B |
| Worker = own glyph + word (`zap` ready, spinner warming/connecting/running, `alert-circle` failed) | Ic3 | A, D2, E, F |
| Strings in `fg` with muted quotes; only number/bool/null coloured; `id` column muted; number hue moved off orange | Vc5 | A, H |
| 12 px floor (kbd 11 px); no tracked uppercase, no tinted icon squares, no "·" chains, error card has one marker (3 px bar) | Vc6, Vc7 | D, E, G |
| Syntax classes renamed `t-*`; icons 16 px header / 14 px elsewhere, lucide only (Windows caption glyphs are OS chrome) | Vc8 | all |
| ≥ 8 px horizontal padding in every filled/bordered container with text (badges, pills, chips, kbd, cells) | design hook | all |
| Prod guard: light sheet on first run per connection per launch (C); typed-host confirm every time writes are detected, ⇧⌘↵, no "don't ask" (C2); write queries red in Queries (B) | Ic1, Uc1 | B, C, C2 |
| Switcher change on a tab with code opens a new tab; dropdown with SSH connected / connecting / failed + Retry | Ic4 | J |
| `$hidden` masked: tree "hidden (2)" + eye; table omits columns, "+2 hidden" chip; copy disabled until revealed | Ic8-A, Uc2 | A, H, K |
| Run strip 10/tab, pinned runs persist; "Code differs" banner with Restore / Back to latest; card pin = run pin, History uses star | Ic5 | E, K |
| Focus model: ⌘J editor ⇄ results; ring only on the focused pane; key strip in results; 12k rows "showing 5,000 of 12,000" + filter count | Ic2, Ic8 | A, H |
| Expand-to-panel with back chip; amber warnings strip; Output tab drawn | Ic-Q8 | I |
| Narrow: stack on results width < 440 px; 3 run chips; tabs truncate but never fold; target chip in editor header keeps PROD | Ic6, Uc6 | F |
| Sandbox starter code + examples + Re-run on change; Testbench tab with providers/migrations status | Uc3, Uc4 | D2, L |
| `⋯` menu (Settings, Connections, Shortcuts, Theme); Windows/Linux header with caption buttons | Ic7 | M |

## Tokens

| Token | Dark | Light | Use |
|---|---|---|---|
| bg / surface / -2 / -3 | #0f1012 / #15161a / #1a1b20 / #25262c | #ffffff / #f6f6f8 / #f1f1f4 / #e6e6eb | panes / header, status / card header / active tab, chips |
| border / strong | #26272e / #3a3b45 | #dfdfe5 / #c4c4cc | dividers / popovers, badges |
| fg / muted / subtle | #e7e7ea / #a0a0aa / #888892 | #1b1b1f / #5c5c66 / #6c6c76 | text, ≥ 4.5:1 on bg |
| accent / accent-line / sel | #6d5ce8 / #9d8fff / accent 24% | #5b4bdb / #5b4bdb / accent 14% | Run fill / focus ring, caret / selection |
| ok | #3fb950 | #1a7f37 | check icons only |
| warn (+bg 13%/10%) | #d29922 | #9a6700 | slow, N+1, warnings |
| danger (fill) (+bg 12%/8%) | #f85149 (#c93c37) | #cf222e | errors, write queries, Stop, write confirm |
| staging (+bg 15%/12%) | #2bb3a3 | #0f7b70 | staging dot, edge, status segment |
| prod (+bg 16%/10%) | = danger | = danger | PROD pill, 2 px edge, status segment |
| v-num / v-bool / v-null | #79c0ff / #e59bd7 / muted italic | #0b5cad / #a3307e / muted italic | result values; strings use fg |
| syntax kw / class / str / num | #e59bd7 / #e8c07a / #9ad48a / #79c0ff | #a3307e / #8a5a00 / #1a7f37 / #0b5cad | editor only; calls and vars in fg |

Type: system UI 13 px controls, 12 px meta and chrome, kbd 11 px mono; mono 13/20 editor, 12 px results. Weights 400 / 500 / 600 (class names, dialog titles, PROD). Heights: header 40, pane header 32, run strip 40 (chips 24), card header 32, table row 26, tree row 24, status 24. Radii 6 controls/cards, 10 popovers. No blur; shadows only on overlays.

## GPUI build notes and risks

- Header: macOS `appears_transparent` + 78 px inset. Windows/Linux need client-side decorations: draw caption buttons, handle drag region, double-click maximise and snap layouts (Windows 11 hover menu on maximise is not available to custom buttons).
- Segmented control: one `h_flex` with three ghost `Button`s + 1 px separators, each opening a `Popover`. Folded chip in narrow mode moves into the editor `phdr`.
- Narrow mode: compute from the results pane width after the split (`canvas`/`on_resize` on the pane), not window bounds. Avoid layout feedback loops: switch with hysteresis (stack < 440, unstack > 480).
- Sticky header: render header row outside `uniform_list`. Sticky first column would need a custom two-axis scroll (`uniform_list` is vertical only) — not drawn, deferred.
- Focus: second `FocusHandle` on results with its own key context (`Results`); ring = 2 px `border` child drawn only when `focus_handle.is_focused`. ⌘J toggles. ⇧⌘↵ is bound only in the confirm dialog's context.
- Write scan: Rust tokenizer over the PHP source (skip comments, strings, heredoc) matching method/static calls; list lives in core so tests can cover it. Runtime marking comes from the query listener (statement type), not the scan.
- `$hidden` masking needs serialiser support: send hidden keys separately, values only on reveal (no secret in the UI tree until asked).
- Tints (`*-bg`) are precomputed `hsla` with alpha in the theme; 3 px bars are `border_l(px(3))`.
- Spinners: GPUI `Animation` rotating an svg; keep to one per visible item.

## Open questions

1. Staging hue: teal works in both themes but is close to the number blue in light mode at small sizes. Accept, or move numbers to a darker indigo?
2. Run chips show total time and the status bar the split; is the run-chip time enough for Dana's comparison, or add query count on hover?
3. C2 confirm: should the typed-host requirement also apply on staging when the scan finds `truncate`, `DB::statement` or `forceDelete` (destructive subset)?
4. Pinned runs persist with results: cap size (e.g. 2 MB per run) and what to show when a pinned result was truncated?
5. Provider boot failure for Testbench (L) is described but not drawn; draw it next round or reuse E as-is?
6. Narrow tabs truncate to ~40 px; past ~5 tabs this gets unreadable. Allow horizontal tab scrolling with prod/staging tabs sticky at the left?
7. `⋯` on macOS duplicates the app menu; keep it for consistency, or hide on macOS?
8. Re-run on change: debounce value and whether it pauses while the results pane has focus.

## Build deviations

Task 1 (tokens, header, status bar, worker state):
- `Tokens::for(choice, appearance)` is `Tokens::for_choice` (`for` is a keyword).
- `ready.database` (`{driver, name}` from config, no connection) and `Connection.env` landed in Task 1 for the status bar db segment and the PROD/staging tab marks. No env field in the connection form yet and no `app_env` inference (Task 5).
- Segmented control is read-only: project, connection and PHP open the existing Projects, Connections and Settings panels instead of popovers. `⋯` also lists Open project, Recent projects, History and Snippets until the sidebar and dialogs replace the panels (Task 2). "Keyboard shortcuts" opens the command palette; About is a notification.
- No sidebar toggle in the header yet (Task 2). Run/Cancel/Clear stay under the editor until the pane headers (Task 2).
- Editor syntax colours still use gpui-kit's highlight theme.
- A worker with no pre-warm (idle) shows "ready"; spinners render as a static `loader-circle` under `cfg(test)`.

Task 2 (panes, split, sidebar, dialogs, focus):
- Stacking uses the tab area width minus the editor's split width (the width the results would have beside the editor), measured with a `canvas` on the tab root. Measuring the stacked results pane itself would flip back and forth. On a flip to stacked the editor keeps its share of the width as its height.
- Only the results pane draws the focus ring; the editor shows focus with its caret, as in A.
- The narrow target chip opens the Projects dialog (local) or Connections dialog (remote); popovers come with the switcher in Task 5.
- Dialog shortcuts open their dialog but don't close it again while it has focus (the dialog layer sits outside the `Workspace` key context); Esc closes.
- Save-as-snippet (⌘S) is a label field under the sidebar's Snippets group. Sidebar groups don't collapse and the open state isn't saved.
- The app writes history entries itself (`Tab::record_history`) so they carry `connection` and `env`; core `Session::record_history` is no longer called.
- Results keys: ←→ highlight a column header (no horizontal scroll to it yet); esc clears the filter only (leaving expand is Task 3). The Plain text toggle stays as an icon in the results header until the Task 3 card headers. Output badge = output lines + warnings.
- ⇧⌘R runs whole selected lines, padded with blank lines so error lines still match the editor.

Task 3 (results, hidden masking, Output, error card):
- A container's own tree row is the card header (type badge, class meta), so the body lists its children. Only the selected Tree/Table/Text mode shows its label; the others are icons with tooltips. The header wraps to a second line when the pane is too narrow.
- The Result card's "line n" is the code's last line when that line starts a statement (the runner sends no line for `result`). The ⌥ copy path uses that line, or the argument of a one-argument `dump()`, else `$value`.
- Copy row as JSON is a header button shown once a row is selected (and ⌘C), not a per-row hover button: on wide tables the row's right end is scrolled out of view.
- Hidden values are masked in the app, not left unsent: reveal flips per card for tree, table, Text and copy. `Node::without_hidden()` / `Node::revealed()` (core) are the two views; `--smoke` uses the first.
- The truncation note sits above the table; the filter count is the filter field's suffix. "+N columns" is measured from the table's horizontal scroll and scrolls one column width per click.
- The warnings strip counts merged warnings (groups), like the Output tab's "Warnings (n)"; the Output badge is stream lines + groups, amber when there are warnings. Output's find field filters warnings and stream lines; it doesn't highlight.
- Stream timestamps are local wall-clock time on arrival (`chrono`); stderr lines arrive with the run summary, so they share the finish time.
- Error card: the code excerpt comes from the editor code, or from the file on disk for local connections only. In App mode vendor frames collapse into one "N vendor frames" row that switches to All. The pin control renders disabled (`pin-{card}`) until Task 4.
Task 4 (run strip, run records, pins, code-differs):
- The tab keeps the shown run in `run`/`view` (as before) and the others in `runs: VecDeque<RunRecord>` plus a per-run `ResultView` map; showing a chip swaps them. `viewing` holds a run number, not an index. `RunRecord` has no `events` list: a saved run's events are rebuilt from its `RunState` when saving (Ready, cards, queries, warnings, echo/log lines, error, done). Stderr isn't saved, and restored runs report `ok`, `error` or `boot failed` only.
- `SavedRun` adds `card` (the pinned card). A pin is per card: the "Pinned run #n" card shows that card's value as plain text (12 lines, then "N more lines"), never revealed; clicking its title shows the whole run. Restored pins aren't shown as the current run; they wait in the strip and above new results.
- Chip label for a run with no result: "N queries", else "done"; cancelled runs read "cancelled". Time is the run's total; failed runs with no timing show no time.
- The stale phase ends at the new run's first event other than `Started`/`ready`. Pressing Run while viewing an old run goes back to the latest first, so the dimmed run is always the previous latest. Stale cards are dimmed and their labels start with "stale".
- Viewing an old run whose code matches the editor shows a plain "Viewing run #n" banner with Back to latest. No "Run #3 code:" line under the cards (K).
- Re-run #n runs that run's code without touching the editor; the palette row reads "Re-run #2 10:41".
- Narrow (stacked) shows the 3 newest chips; the strip doesn't otherwise scroll to the current chip.
- Changing the tab's target or reopening its session cancels a live run but keeps the run history (it used to clear the results).

Task 5 (environments, run guard, switcher, Queries):
- The typed confirm asks for the connection's name (what the tab shows), not the SSH host. The guard ledger is keyed by connection name.
- `WarmState::Ready` carries the worker's boot `ready`, so APP_ENV, Laravel/PHP versions for the sheet and the latency estimate are known before the first run. A Docker/SSH connection with no env whose APP_ENV isn't known yet (worker still booting or failed) gets the first-run sheet. The env setting is only in the connection form; local projects are always local.
- The light sheet also serves staging with "Confirm writes" on (it then shows the possible writes). Enter in the typed field also confirms once the name matches; ⌘⇧↵ is bound only in the `GuardDialog` context.
- The prod/staging edge is drawn by the workspace across the top of the tab area (both panes).
- Popovers are workspace overlays anchored at the click, not gpui-kit `Popover`. The new-tab-on-switch rule applies to the project and connection popovers; the palette (↵ switches, ⌘↵ new tab), the Connections dialog rows and the narrow target chip (still opens the dialogs) keep their behaviour. The PHP popover is local only (version, binary, where it came from, PHP settings…).
- Connection states come from tabs open on that connection (failure wins, then connecting); a connection with no open tab shows none, and Docker rows don't show the container's own state. Cancel discards the booting warm worker; Retry reopens every tab on the connection.
- Queries: Grouped/In order is app-wide, "Show N more" is per tab and group. Group children show their full SQL with bindings rather than only the differing binding. The fix hint is one of two generic lines (counts → `whereIn(…)->groupBy(…)`, rows → `whereIn(…)`/`with(…)`). Slow uses the `slow_query_ms` setting (no field in the Settings dialog).
- Remote latency = last boot's spawn-to-ready minus the runner's `boot_ms`, so it includes remote PHP start-up. Not covered by a headless test.

Task 6 (first run, sandbox, Testbench, palette):
- First run shows only when no tabs are saved and no project is given; a sandbox tab (with the starter) waits behind the picker so the Sandbox row can show its PHP version, and it is what gets saved if the app quits on the picker. ⌘T, opening a project/connection or picking a row dismisses it.
- Project rows show the `require.php` constraint (`PHP ^8.2`) instead of a resolved version: no `herd which-php` per project. The group label names the parked folder when all projects share one, else "Found in Herd's parked folders". Five rows, then "Show N more"; `/` opens a search field (fuzzy on the name).
- Sandbox starter and examples are plain PHP (arrays, strings, `DateTimeImmutable`), not the `collect()` pipeline in D2, which needs Illuminate. No re-run switch (out of scope).
- The Testbench connection label, `package` icon, status segments and providers line come from `ready`, so they appear after the first run in that tab. "Package providers booted" uses short class names. The status bar shows `migrated` with a check or `not migrated`, and the driver only (no "workbench" or database name). The fixture is Testbench 11, so tests check for a Testbench version rather than "10.x".
- Palette: no "Re-run #n" command yet (needs the run strip). Group labels follow G's order with Projects added before Connections. History rows show the relative time (status word only when not ok); connection rows show the container/host and a PROD pill. "Keyboard shortcuts" still opens the palette.

## Final visual pass (built app vs frames)

Checked on macOS, dark and light: A, B, E, G, J. Screenshots of the built app are in `actual/`. Not checked by hand: C/C2 and the SSH states in J (no SSH host configured), F (window resize), H (12k-row seed), K, L, M (Windows). Headless tests cover these.

Matches: the header segments and worker word, the run strip chips, card headers with `model`/`collection(n)` badges, `$hidden` masking and the "+2 hidden" chip, the Queries summary, ×10 N+1 group with fix hint and red write row, the error card, the sidebar's history with stars, the palette (groups, right-aligned shortcuts, prefix footer), the connection switcher (new-tab note, ⌥ switch, Add/Manage), and the light theme.

Differences found (all fixed in the visual-pass commits; re-checked in the rebuilt app, see the sections below for what still differs):
1. The editor has no syntax colours. The frames colour classes, strings and methods.
2. The Run button is a white pill in dark mode and a black one in light mode. The frames use a filled violet accent.
3. A stale error tooltip stays up after an error run: "Error: Call to a member function … on null" floats over the editor header after the code is replaced and re-run successfully. It goes when you click.
4. The collection card header wraps at about 600 px: the Tree/Table/copy/pin/expand toolbar drops to a second line. Frame A keeps one line and hides the filter first.
5. The run strip clips at the pane edge (for example "#2 10 ro"). It doesn't fade out or say "+n more".
6. The header doesn't shrink. With the sidebar open on a 1080 px window, the `⋯` menu is pushed off the right edge.
7. The results key strip always lists table keys (rows, columns, copy row), even on the Queries tab or an error card, and its last item is clipped in a narrow pane.
8. The editor gutter has no error dot on the failing line (the squiggle is there).
9. Strings in the tree don't have muted quotes, and the table's `id` column isn't muted.
10. The palette has no dim backdrop. Typing `re` lists every `Re-run #n` (5 rows) ahead of commands; frame G shows one.
11. Queries: long write rows are cut to one line with an ellipsis. Frame B wraps them.

### Visual pass fixes — editor

- PHP uses tree-sitter's PHP-only grammar, so code highlights with or without `<?php`. Inline HTML after `?>` is no longer highlighted.
- Syntax colours: the `--syn-*` tokens for keywords, classes/types, strings and numbers (also `true`/`false`/`null`); comments subtle italic; operators and punctuation muted; methods, functions and variables in the text colour, as in the frames. The `$` of a variable is not muted.
- The gutter always reserves the dot's column, so the gutter is a little wider than the frames even without an error.
- The error squiggle, gutter dot and its popover clear on any edit as well as on the next run.

## Visual pass fixes — header and palette

- The header shrinks in this order: tabs, then segment labels (ellipsis), then the PHP version, which clips from the right rather than switching cleanly to "PHP" (the header has no window width to test against). The worker word hides when the results are stacked, not at a pixel width. The palette button stays at 520 px; frame F drops it.
- The scrim token also replaces gpui-kit's overlay colour, so the write-guard backdrop (C2) uses it too.
- Palette commands rank by where the match starts (label start, then a later word, then anywhere), in command order within each tier, not by fuzzy score. Re-run entries sit after Run selection; only the newest shows unless the query names a run (`3`, `#3`, `re-run 3`). Our command is "Clear output", so `re` doesn't list it as G's "Clear results" does.

## Visual pass fixes — results

- Card header and run strip fit by measuring text (glyph advances) against the results pane width from the last frame, not by layout. The first frame after a resize may use the old width.
- Card header: the class takes what is left, then the filter (180 px, row count inside) folds to a filter button plus the row count. Narrower still, these go in order: the row count, the mode button's label (icon only), "hidden" in the `+n hidden` chip, the `line n` link. Typing in or focusing the filter keeps it open.
- Run strip: the selected chip always shows; pinned chips can go behind `+n`. `+n` opens a menu of the hidden runs (chip text, newest first). Stacked still shows at most 3 chips.
- Key strip: table keys only when the key card is a table; `[ ]` only with 2+ cards; `esc back` on an expanded card; Queries, Output and error-only runs show just the editor key. Narrow drops in order: esc, columns, copy row, filter, cards, rows; the editor key stays.
- Item 9 was already in place (muted quotes and `id` column, from Vc5); the contrast is just low in screenshots. Tests now cover it.
- Group header SQL in Queries wraps too, like the rows.
