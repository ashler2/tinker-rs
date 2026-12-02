# Iteration 1 critique: interaction / UX

Against `design/reviews/interaction.md` (I1–I10) and README features/shortcuts. Frames A–G rendered at 1720 px.

## Fixed, keep
- **I3 worker vs run status**: "Done · 72 ms · warm" in the results header, worker dot separate (A, E "Preparing…"). Contradiction gone.
- **I4 toolbar removed**: one 40 px header and the ⌘B sidebar (E) with History + Snippets and env dots on history rows. Good.
- **I5 run feedback**: Stop + elapsed time beside it, progress line, dimmed stale results with "Showing run #3 until run #4 sends output" (F). Keep exactly.
- **I7** one Tree/Table/Text control per card; **I9** empty state D (Sandbox first, Herd projects, 3 shortcuts) and the palette footer chips (G); **I10** amber `12 · N+1` badge and query grouping (B), best frame in the set.
- **I1 partly**: "Run on prod-web-1", red tab pill, switcher outline, status segment, a code preview with the write line flagged (C). Error card E: app frames, folded vendor frames, "your code → editor line 2" plus the gutter mark close the loop well.

## Not fixed or regressed
- **I6 big results**: no outline strip, card index, auto-collapse, 60% table cap or "showing 5000 of 12 000" note in any frame. Flow 2 can't be walked.
- **I8 keyboard into results**: nothing. The `/ Filter rows` hint (A) only works if results can take focus, and there is no ⌘J or focus ring. A shows the editor caret *and* an accent cell outline at the same time, so it's unclear where keys go.
- **I1 "new tab on connection change"** is not stated. The switchers sit in a window-level header, so picking `@prod-web-1` there reads as retargeting the current tab, code included.

## Top 8 changes for iteration 2 (ranked)
1. **C, confirm scope and copy.** The copy disagrees with itself: "first run in this tab", "first ⌘R in each session" and "Don't ask again in this tab". Use one rule (see answers below). Focus starts in the type field. Return submits once the text matches. A second ⌘R while the dialog is open does nothing. Change the confirm shortcut from ⌘↵, which means "new tab" in the palette, to ↵.
2. **New frame A2 (12k-row flow) + I8.** Draw `User::all()` with 12 000 rows: truncation banner ("5 000 of 12 000 · raise max_rows"), filter with "42 of 5 000", table capped and the expand-to-panel state (Esc returns), and the results pane focused via ⌘J with a visible pane focus ring. When the editor has focus, dim the cell outline to grey.
3. **A/E, worker dot.** Two green dots sit side by side ("● Local · Herd" env, "● Ready" worker) and in F an unlabelled amber dot sits next to the env dot. Give the worker a different glyph (a ring or bolt, filled when ready, spinner while preparing, red ! on failure) and keep its label at ≥ 900 px.
4. **Header switchers, retarget rule.** Choosing a different connection, or a project, on a tab that has code opens a new tab. The dropdown says this ("Opens in a new tab · ⌥ to switch this tab"). Draw the connection dropdown open: env badges, Docker/SSH groups, "Manage connections…", and SSH states "Connecting…" / "Failed: <stderr> · Retry". For SSH, make the PHP switcher read-only or list only the remote binaries.
5. **A/B, run strip vs editor.** Clicking run #2 while the editor holds #4's code shows results that don't match the code. Add a strip banner: "Viewing run #2 · code differs · Restore code / Back to latest". Pin in the card header (A) and the pin glyph in History (E) look the same but do different things. Use "Pin result" vs "Star"/keep for history, or drop the history one.
6. **F, narrow folding hides danger.** The "+1" tab menu can hide a prod tab, and the folded chip loses the PROD pill. Always keep the env colour on the folded chip and on the "+N" button if any hidden tab is prod or staging. Auto-shrink the editor to its content (min 4 lines) after Run in stacked mode, and restore it on editor focus.
7. **Settings / Connections findability.** ⌘, and the palette only is fine on macOS (app menu). On Windows and Linux GPUI has no menu bar, so Settings disappears. Add a ⋯ menu after the ⌘ icon (Settings, Connections, Shortcuts, Theme). Keep the README shortcuts as aliases: ⇧⌘H/⇧⌘S open the sidebar on that section with search focused, ⇧⌘O opens the project dropdown, ⇧⌘C opens Manage connections.
8. **A, sensitive values on screen.** The hash and remember_token are shown in clear in both the tree and the table. Mask `$hidden` by default ("••• hidden · click to reveal") with reveal per card. Copy copies the real value only after a reveal.

## Answers to NOTES open questions
- **Q2 prod tint**: no full header tint. Add the env to the native window title ("shop · prod-web-1 — PRODUCTION") so ⌘` and Mission Control show it. Make the 2 px edge 3 px on prod only. It's otherwise easy to miss at the top of the editor.
- **Q3 write detection + confirm sizing**: typing the host on every first run is too much for read-only code and too little once "don't ask again" is ticked for writes. Proposal:
  - Prod: once per connection per app launch, a sheet (Return to run, no typing). Typing the host is required only when write calls are flagged, and every time they are (no "don't ask" for writes).
  - Staging: sheet only when writes are flagged, no typing.
  - Local: never.
  - Detection: token scan in Rust (no PHP round-trip, works offline). Look for method/function tokens `update save delete forceDelete create insert upsert increment decrement truncate sync attach detach DB::statement/unprepared Artisan::call dispatch Mail:: Http::post|put|delete`.
  - Copy says "may write", never "read-only". After the run, mark write queries red in Queries (runtime truth) and record "wrote N rows" in History.
- **Q4 run strip**: keep 10 per tab in memory. Older runs go to History only. On restart, restore just the last run's results, dimmed, with "from previous session" and no strip.
- **Q5 masking**: default on (see change 8), with one setting to turn it off.
- **Q6 narrow**: break on results-pane width < 440 px, not window width. Auto-shrink yes (change 6).
- **Q8 Output / expand**: Output is a plain monospace stream with stderr lines in danger colour and a warnings section at the top. Every warning and deprecation also appears once as a one-line amber strip on Result ("2 warnings · view"). Expand-to-panel replaces the result list with the single card plus a back chip "← Results (Esc)" and keeps filter, sort and focus.
- Q1/Q7/Q9 are visual. Interaction only needs violet Run and the red confirm to stay distinct, which they are.

## Frames iteration 2 must add
1. A2: 12k-row result, results focused, filter count, truncation banner. 2. Expand-to-panel state.
3. Output tab + the warnings strip on Result. 4. Connection dropdown open + SSH connecting/failed.
5. Staging write-confirm variant and the prod read-only (no-typing) variant. 6. Viewing an old run whose code differs.
7. A tab in the running state (close slot shows the spinner, I-also) and a dirty tab.
