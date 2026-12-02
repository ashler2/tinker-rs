# Iteration 1: visual critique

I looked at frames A–G in dark and light, each rendered on its own at 1× and the header at 2×, and compared them with `reviews/visual.md` and `current/02-results.jpg`.

**Verdict:** the review's 10 issues are mostly fixed. V1 (one header), V2 (Run), V3 (icons), V4 (tabs), V6 (badges), V7 (cards and table), V8 (empty state) and V10 (edge-to-edge panes) are solved. V5 and V9 are only half solved, because timing now shows up in three places. The new problem is colour: the same few hues now carry too many meanings.

## Keep
- The 40 px header with tabs beside the traffic lights, and Run in the editor pane header with its target named. Together they cut chrome height by about 90 px compared with the current UI.
- Cards with a 28 px header strip and a single Tree / Table / Text control. Structural badges only, values aligned in a column.
- The queries frame (B): grouped ×10 rows, the 3 px amber edge and the one-line hint. This is the best frame.
- The error card (E): 3 px bar, code excerpt, vendor frames folded into one row, gutter dot plus squiggle.
- First run (D): calm, with a clear default (Sandbox) and a short list of shortcuts.
- The light theme holds up. The tokens map cleanly, the violet `#5b4bdb` reads well, and the scrim and dialog look native.
- No blur, no gradients. Shadows only on overlays.

## Top 8 changes for iteration 2 (ranked)
1. **Give each colour one meaning (all frames).** Green currently means local env, done/ready, string values and the worker dot. In A's header, the "Local · Herd" dot and the "Ready" dot sit side by side and mean different things. Amber means staging, slow, N+1, "Preparing…" and write lines. Fix: make **local neutral** (a `muted` dot, or no dot) so that only non-local connections get colour. Keep green for success only. Staging gets its own hue that isn't the warn amber (e.g. teal `#2bb3a3`, or a desaturated orange with a ring dot), or keep amber and turn the warnings to a different glyph and weight.
2. **Cap production red at 3 signals (C).** There are 6 now: tab dot and pill, switcher outline plus icon plus pill, 2 px edge, red path text in the pane header, and the tinted status segment. Keep the tab pill, the 2 px edge and the status segment. Put the pane-header path back to `fg`, and give the switcher a dot only, with no outline. The red path next to the violet "Run on prod-web-1" is the one real accent clash in the set. With the path neutral, that clash goes away.
3. **Stop the accent creeping (A, F).** Violet appears on the header tab underline, Run, the Result tab underline, the current run chip outline, the selected-cell ring, the caret and the "#4 running" dot. Keep it on Run, focus, selection and the caret. Give the results tabs an `fg` underline. Mark the current run chip with a `surface-3` fill instead of an outline. The active header tab already has a fill, so drop its underline (one indicator is enough).
4. **Say each piece of context once (A, B).** "local" appears 4 times (tab sub-label, switcher, pane header "Local ~/Sites/laravel", status bar "APP_ENV local"). "72 ms" appears 3 times (results header, run chip, status bar). Fix: the pane header shows only the path. The status bar keeps the metrics. The results header shows only state ("Done", "Error"), with the time in a tooltip. The project switcher repeats the tab name, so fold project / connection / PHP into one borderless segmented control. Three bordered boxes currently outweigh the tabs.
5. **Rework value colours (A).** The 60-char green password hash is the loudest thing in the dump card, and the orange `id` column in the table reads as a warning. Fix: show strings in `fg` with muted quotes. Colour only numbers, bools and null. Show table row headers (`id`) in `muted`, not number orange. The orange `#f2a65a` is also too close to warn amber.
6. **Set a 12 px floor for type (A, E, F, G).** Run chips, status metrics, count badges, "+4 columns", the palette footer and sidebar meta are all 11 px, and the PROD pill is 10 px/600 uppercase. Move them all to 12. Keep 11 only for kbd glyphs. Use 12 px for the pill, in small caps or just "prod" at 500.
7. **Remove the generic "AI-made" tells (D, E, C).** These are the tracked uppercase labels (HISTORY, SNIPPETS, FOUND IN ~/SITES, STACK), icons inside tinted rounded squares (project rows, dialog header) and "·" separator chains everywhere. Fix: use sentence-case 12/500 `muted` labels, bare 16 px icons, and use gaps or columns instead of "·" for anything that isn't inline prose. The E error card stacks a tinted header, bar, border, boxed excerpt and boxed stack. Drop the tinted header (the bar is enough) and the excerpt's border.
8. **Clean up icons (all).** Mock bug: the syntax class `.s{color:var(--val-str)}` collides with the icon size `.ic.s`, so every 14 px icon renders string-green (new-tab +, eraser, Open folder, tree/table toggles). Rename the class before judging icons again. After that, use 16 px in the header and 14 px everywhere else, with one stroke width (2). Fill the play icon only inside Run. Decide on one window control per pane: E currently has the sidebar toggle, the palette ⌘ and a pane expand icon competing.

## GPUI / gpui-kit risks
- Sticky header **and** sticky first column with horizontal scroll: `uniform_list` scrolls vertically only. You need a custom 2-axis scroll with the header and column rendered outside it and synced by offset. Budget for this, or ship a sticky header only in v1.
- Letter-spacing on uppercase labels: I don't believe GPUI's text style supports it (not verified). That is another reason for change 7.
- `color-mix` tints: precompute them as `hsla` with alpha in the theme. Inset bars (`box-shadow inset 3px`) become a `border_l(px(3))` or an absolute child div.
- Tabs in the titlebar work on macOS with `appears_transparent`. Windows and Linux need client-side decorations and their own caption buttons, so mock that header variant too.
- The wavy squiggle should be fine (GPUI underlines support wavy).

## Open questions (NOTES.md)
- **Q1 accent:** keep a fixed violet, not the macOS system accent. System accents include red, orange, yellow and green, which would collide with prod, staging and success. They also don't exist on Windows or Linux. With change 2, violet never sits next to prod red.
- **Q2 prod tint:** no. Don't tint the header background and don't add a title badge, because that would be alarm fatigue for anyone who keeps a prod tab open all day. Fewer signals (change 2) plus the first-run confirm is stronger.
- **Q7 11 px:** round up to 12 (gpui-kit `text_xs`). Keep 11 only for kbd chips.
- **Q9 icons:** use lucide as-is. Lucide has `pin`, `arrow-up-down`, `list-tree`, `table-2` and `eraser`. Add any SVGs missing from gpui-kit's bundle to the app's assets from lucide itself. Never mix in another icon set.
