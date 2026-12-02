# Iteration 1: main window

`index.html` holds frames A–G (dark by default, toggle top right; open `index.html#light` for light). `preview.png` is a full-page render in dark mode.
Review keys: V = visual.md, I = interaction.md, U = usage.md (finding numbers).

## Decisions → findings answered

| Decision | Answers |
|---|---|
| One 40 px header: tabs next to traffic lights, project / connection / PHP switchers and worker dot on the right, palette icon. Text toolbar removed. Settings is ⌘, and the palette only. | V1, V3, I2, I4, U9 |
| Run sits in the editor pane header and names its target ("Run on prod-web-1"). It is the only filled accent button. While running it becomes outlined danger Stop ⌘. with the elapsed time (F). Clear is an icon in the results header. | V2, I1, I5, U9 |
| Accent `#6d5ce8` is used only for Run, focus, the active tab underline, selection and the progress line. | V2 |
| Each connection has an environment (local, staging, production) with a colour. It shows on the tab dot and pill, the switcher outline, a 2 px edge across both panes and a status-bar segment. | I1, U1, U2, V4 |
| The first run on production in a session opens a confirm dialog: target, path, versions, code preview, flagged write lines, and you type the host name (C). | I1, U1 |
| Tabs are named `project connection`. The close button shows on the active or hovered tab only. | V4, U2, I-also |
| Result tabs carry count badges, amber for N+1 or slow queries. Status ("Done · 72 ms · warm") appears once, in the results header. | V5, I3, I10 |
| The worker dot sits in the header (Ready / Preparing… / failed). It is separate from the last run's warm or cold. | V9, I3 |
| The run strip lists this tab's last runs. A pinned card stays above new runs (A, E). | U3 |
| Cards have a 28 px header strip with title, editor-line link, structural badge, one Tree / Table / Text control, copy, pin and expand. | V7, I6, I7 |
| Values are coloured by type. Only model, collection and array get a badge. | V6 |
| The table has sticky header and id column, a visible horizontal scrollbar, a "+N columns" hint and a selectable cell with copy. A tooltip on a tree node gives "copy value / ⌥ copy path". | V7, U4, U5 |
| Queries group repeated shapes (×10) with an N+1 flag, editor line, total time and a one-line hint. A slow query gets an amber edge (B). | U6, I10 |
| The error card has a 3 px danger bar, a code excerpt, app frames that open the editor, and vendor frames folded into one row. The editor gutter marks the line (E). | V-notes, README |
| Panes go edge to edge with a draggable 1 px divider on an 8 px grid. The History and Snippets sidebar is ⌘B. | V10, I4 |
| First run lists the Sandbox and Herd-detected projects, Open folder and Add connection, plus 3 shortcuts (D). A project tab with no run shows a quiet empty state (C). | V8, U8, I9 |
| Below ~900 px the editor stacks over the results. The switchers fold into one chip and the run strip folds into a dropdown. Earlier results stay dimmed while a run is in progress (F). | U4, I5 |
| The palette footer lists the prefixes (# / @ !) and ⌘↵ for a new tab (G). | I9 |

## Tokens

| Token | Dark | Light | Use |
|---|---|---|---|
| bg | #0f1012 | #ffffff | editor, results, cards |
| surface / -2 / -3 | #15161a / #1a1b20 / #25262c | #f6f6f8 / #f1f1f4 / #e6e6eb | header and status bar / card header / active tab, kbd, selected segment |
| border / strong | #26272e / #3a3b45 | #dfdfe5 / #c4c4cc | dividers / popovers, structural badges |
| fg / muted / subtle | #e7e7ea / #a0a0aa / #888892 | #1b1b1f / #5c5c66 / #6c6c76 | all ≥ 4.5:1 on bg; subtle only on bg (line numbers) |
| accent / accent-line / sel | #6d5ce8 / #9d8fff / 24% accent | #5b4bdb / #5b4bdb / 14% accent | Run fill (white text 4.8:1) / underline, focus / selection |
| ok / warn / danger (fill) | #3fb950 / #d29922 / #f85149 (#c93c37) | #1a7f37 / #9a6700 / #cf222e | env-local / env-staging / env-prod use the same three |
| values | str #9ad48a, num #f2a65a, bool #7cb7ff, null muted italic | str #1a7f37, num #b35900, bool #0b5cad | tree values; in tables only numbers are coloured |

- Type: system UI sans 13 px (controls), 12 px (meta, card headers), 11 px (badges, kbd, run chips: dense chrome only, never body). Mono stack `SF Mono, ui-monospace, Menlo, JetBrains Mono, Consolas` 13/20 in the editor, 12 px in results. Weights are 400, 500 for active and titles, 600 for class names and dialog titles.
- Spacing is an 8 px grid (4 for tight gaps). Heights: header 40, pane header 32, run strip 32, card header 28, table row 26, tree row 22, status bar 24, buttons 24 (32 in dialogs). Radii: 6 controls and cards, 10 popovers.
- No blur. The scrim is a flat 55% black (32% in light mode). Shadows only on popovers and dialogs. The stale results use 50% opacity on purpose and fall below 4.5:1 while a run is in progress.

## Build notes (GPUI / gpui-kit)
- Header: `titlebar.appears_transparent`, 78 px left inset. Switchers are `Button` + `Popover`/`Dropdown`, and the env pill is a `div` with a tinted bg.
- Divider: gpui-kit resizable panel. The split is saved per tab. Below 900 px it switches to `flex_col`.
- Sticky table header and column: a `uniform_list` for rows, with header and column rendered outside the scroll and offset-synced.
- Env colour is one field on `Connection` (`environment`, optional `color`). The confirm dialog is a modal with its own key context.

## Open questions for iteration 2
1. Accent hue: is violet right, or should it follow the macOS system accent? Also check it never clashes with the staging amber or the production red.
2. Should production tint more than the edge (header bg, window title badge)? Or is that too much for people who keep a prod tab open all day?
3. Write detection for the confirm: regex on `update/delete/save/truncate/DB::statement`, or a PHP-side token scan? Should it also ask on staging?
4. Run strip vs history: should the strip survive restarts? How many runs (5? 10?) before old ones go to History only?
5. Masking `$hidden` attributes (password, remember_token) in the tree and table: the default, or a setting? This needs serialiser work (U7).
6. Narrow layout: is the breakpoint 900 px, or does it depend on the editor/results ratio? In stacked mode, should the editor auto-shrink after a run?
7. The 11 px meta text is below the 12 px gpui-kit `text_xs`. Keep it for badges and kbd, or round up to 12?
8. Output tab content and the inline warnings strip (I10) aren't drawn yet. Neither is the per-card "expand to panel" state.
9. Icons: use lucide from gpui-kit assets as-is, or add the few that are missing (sort, pin)?
