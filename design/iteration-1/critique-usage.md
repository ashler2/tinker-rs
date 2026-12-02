# Iteration 1 critique: real-world usage

Lens: the personas and must-haves in `reviews/usage.md`, walked through frames A–G. Visual polish is out of scope.

## Persona verdicts

**Dana (Laravel dev, ~700 px beside PhpStorm): mostly served.** B is exactly what her query-tweaking needs: grouped shapes, an N+1 flag with the editor line, slow-query edges and a fix hint. F stacks well, and results stay visible under the editor while she types. Run #3 stays dimmed until #4 sends output, so nothing flickers. Still hurts: at narrow widths the run strip folds into a dropdown, so comparing runs takes two clicks. The run chips show time but not the row count, which is what she compares. Other tabs fold into "+1", which hides the 3–4 tabs she switches between. Noise: the env is said four times on a local tab (tab "local", "Local · Herd", APP_ENV, the status bar), and the "Hover a query to copy…" hint is useless after day one.

**Sam (ops, prod SSH): identity is fixed, but the guard is aimed wrong.** C makes prod impossible to miss: the PROD pill, red edge, "Run on prod-web-1" and the status-bar segment. The confirm asks only on the **first run per tab-session**, though. Sam types the host name to do a read-only lookup (his most common task), and later the `update()` he actually fears runs with no check, especially with "Don't ask again in this tab" ticked. He'd learn to type the host name on autopilot within a week. Copy value and the pinned card (E) cover the ticket and before/after tasks well. The `password` hash is fully visible on a prod record (A shows the same on local).

**Priya (package author, Testbench): barely served.** Her only appearance is `laravel-data · Package · Testbench` in the D picker. No frame shows a Testbench tab. That means no workbench/app identity, no Laravel/Testbench version in the switcher, no "in-memory sqlite, migrations ran?" status and no sign that package providers are booted. Running against two Laravel versions remains "later", which is fine, but she needs at least one frame showing what she sees after picking her package.

**Leo (sandbox): first click is good, then nothing.** Sandbox is first and pre-selected in D, so ↵ boots it. No frame shows the sandbox after it boots, though: no starter code and no example links. His core task (the value at each pipeline step) still means wrapping every step in `dump()`. Run selection (palette, ⇧⌘R) helps. The "Re-run on change" toggle from U10 isn't drawn.

## Must-haves from usage.md

| # | Must-have | Status |
|---|---|---|
| 1 | Env identity on tab and status bar, and a write guard on prod | **Partial.** Identity landed. The guard triggers on the first run, not on writes |
| 2 | Responsive layout: split, stacked mode, sideways table, compact header | **Landed** (A, F) |
| 3 | Run strip and pinned cards | **Landed** (A, E). Weaker at narrow widths (dropdown) |
| 4 | Copy value / PHP literal / path | **Partial.** Value and ⌥ path only. No "copy as PHP", and no row-level copy in the table |
| 5 | Query grouping, N+1 and slow flags | **Landed**, and is the strongest frame (B) |
| 6 | First-run picker and project-aware empty state | **Half.** The picker landed. There's no starter code, no example links, and no "Is this production?" step when adding SSH |

## Top 6 changes for iteration 2 (ranked)

1. **Make the prod guard depend on writes, not on the first run (M).** On prod, a read-only run gets no dialog, or at most one ↵ confirm on the first run. Every run with a detected write gets the typed-host confirm, re-asked whenever the code changes, and "Don't ask again" is not offered for writes. When no writes are detected, say "No direct writes detected", never "safe".
2. **Mask `$hidden` by default (M, mostly serialiser).** Show it in A and C. In the tree, `password` and `remember_token` sit in a collapsed "hidden (2)" group with values shown as `••••••`; click the eye icon on a value to reveal it, or use "Show hidden" on the card. In the table, hidden columns are left out and a "+2 hidden" chip sits beside "+4 columns". Copy is disabled on a masked value until it's revealed.
3. **Add sandbox and project empty states (S).** For the sandbox: a `collect([...])->map()->filter()` starter plus 3 example links. For a project: `User::latest()->first()` (first model found) plus "Latest record / Count models / Routes". Also draw the add-SSH step "Is this production? and colour".
4. **Add a Testbench tab frame (S design, M build).** The switcher shows `laravel-data · Testbench 10 · Laravel 12`. The status bar shows `workbench · sqlite :memory: · migrated`. Show a provider-boot error state, since that is Priya's most common failure.
5. **Finish the copy actions (S).** Right-click a tree node or cell for Copy value, Copy as PHP, Copy path and Copy row as JSON. Add a row count to the run chips ("#3 · 10 rows · 72 ms") so Dana can compare query tweaks.
6. **Fix narrow mode (S).** Keep the last 3 runs as chips, not a dropdown. On a non-local tab, the folded target chip shows the env *text* (PROD), not just a dot. Show tabs as compact dots, not a "+1" menu. Leave the per-tab split alone after a run.

## Open questions in NOTES.md

- **Q2 (prod tint):** Don't tint the header background, because people with a prod tab open all day will learn to ignore it. Do add a `PROD` badge to the window title (it shows in ⌘\` and Mission Control). With the edge, pill and status bar, that's enough.
- **Q3 (write detection):** Scan PHP tokens (`token_get_all`) on the PHP side, not with a regex, so comments and strings don't trigger false positives. Cover `update|delete|forceDelete|save|create|insert|upsert|increment|decrement|truncate|sync|attach|detach|DB::statement|DB::unprepared|Artisan::call|dispatch`. You can't detect indirect writes (`renewSubscription()`), so the wording must stay honest. On staging, don't ask by default, and add a "Confirm writes" setting for each connection.
- **Q4 (run strip):** Keep 10 runs per tab and move older ones to History. Across restarts, keep the strip's metadata, plus the full results of pinned runs only.
- **Q5 (`$hidden` masking):** Mask by default, as in change 2. Add one setting, "Show hidden attributes on local connections", which is off by default and never applies to production.
- **Q6 (narrow):** Base the breakpoint on the width the results pane would get (stack when it would drop below ~440 px), not on the window width. Don't auto-shrink the editor. Respect the user's split and offer a "focus results" toggle (⌥⌘↓).
- **Q8 (Output tab / warnings strip):** Draw them. For Sam, Output is where `echo`/`info()` from one-off fix scripts ends up.
