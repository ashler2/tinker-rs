# Usage review: tinker-rs current design

Lens: how real users get through a normal day with the app, judged against `design/current/01-empty.jpg`, `02-results.jpg`, the README and the Tinkerwell reference. This review doesn't cover visual polish.

## Personas

**Dana, Laravel app developer (main user).** Has the app beside PhpStorm in a window about 700 px wide. Sessions last 2–10 minutes and happen many times a day.
1. Answer "why does order 4812 have no invoice?" by loading a model, walking its relations and checking the SQL.
2. Prototype an Eloquent query, tweak it, re-run it and compare the row count and timing.
3. Re-run the same three or four snippets ("latest failed jobs", "user by email") on different projects.

**Sam, support/ops engineer on production over SSH.** Uses the app a few times a week, under pressure.
1. Look up a customer record and copy one value (a Stripe id or a status) into a ticket.
2. Run a one-off fix (`$order->update([...])`) and confirm the before and after.
3. Above all, never run code on prod by mistake when they meant staging.

**Priya, package author on Testbench.** Works across several package repos.
1. Check how a helper or macro behaves inside a booted Testbench app.
2. Run the same snippet against two Laravel versions or projects.

**Leo, prototyper in the sandbox.** No project open, just wants `collect()`, `Str::`, `Carbon`.
1. Try out a collection pipeline step by step and see the value at each step.

## What the current UI does well

- Splitting results into one card per `dump()` plus the final value, with a line badge ("dump · line 1"), fits how debugging actually works.
- The Queries tab shows the query count and time in its label ("Queries 2 · 8.2 ms"), so you see the cost before you open it.
- The table view has filter, row count and Copy CSV, which covers "copy results out".
- The status bar timings (58 ms php · 72 ms total) and the "warm" state make the speed visible and give users a reason to trust it.
- History, snippets, the palette prefixes and `.tinkerwell/snippets` compatibility give people a cheap way to move over.

## Top 10 findings (ranked by user value against effort)

1. **No environment safety on production.** *Hurts Sam most, and everyone who keeps a prod tab open.* The tabs and status bar show the project name ("laravel"), but not the connection, host or `APP_ENV`. A prod SSH tab looks the same as a local one. **Rec:** tint the whole tab and status bar with the connection's colour and add a fixed `PRODUCTION · ssh host` badge. Read `app()->environment()` at boot. If the code contains writes (`update`, `delete`, `save`, `DB::statement`, `truncate`), ask for confirmation before running it on any env marked production. Effort **S–M**.

2. **Tabs are named only after the project.** *Hurts everyone with more than one tab.* Two tabs on the same project, or the same project local and over SSH, are indistinguishable ("laravel", "laravel"). **Rec:** name tabs `project · connection` with a colour dot, let users rename a tab (double-click), and show a running/error state on the tab. Effort **S**.

3. **No way to compare runs.** *Hurts Dana (tweaking queries) and Sam (before/after a fix).* Each run replaces the last. **Rec:** keep the last N results for each tab in a small run strip (time, duration, query count, a status dot). Clicking one shows it again, and "Pin" keeps a result card above new runs. Start with "previous run" plus pinning; a full diff view can come later. Effort **M**.

4. **Narrow-window layout breaks.** *Hurts Dana, whose usual setup is the app beside the editor.* The split is a fixed 50/50, the table cuts off columns ("passwo…") with no hint that more exist, and the row of six text-button menus uses a whole line of height. **Rec:** make the splitter draggable and switch to a stacked editor-over-results layout below about 900 px. Let the table scroll sideways with sticky first column(s) and a hint that more columns exist. Fold Open/Projects/History/Snippets/Connections/Settings into icons or the palette (finding 9). Effort **M**.

5. **Copying a single value is hard.** *Hurts Sam (ids into tickets) and Dana (values into tests).* There's only row JSON and table CSV. **Rec:** add a right-click or hover action on any tree node or table cell: copy value, copy as PHP (`['a' => 1]`), and copy path (`$result->items[0]->sku`, which you can paste back into the editor). Make the "Copy row as JSON" control (greyed out in the screenshot) look clickable, or remove it. Effort **S–M**.

6. **Query performance and N+1 queries are hidden.** *Hurts Dana.* The tab shows the count, but nothing flags repeated queries. **Rec:** group identical SQL shapes in the Queries panel ("select * from invoices where order_id = ? ×48"), add an N+1 badge on the Queries tab when the same shape repeats more than 5 times, highlight slow queries, and list queries under the card for the line that ran them. Effort **M**.

7. **Model results read like raw arrays.** *Hurts Dana and Sam.* Dates show as `string`, `$hidden` fields like the password hash and remember token show in full in the dump and the table, and relations, casts and dirty state are missing. **Rec:** show Eloquent models with casts applied, loaded relations as expandable nodes, and a collapsed "hidden" group (password and token values masked, click to reveal). In the table, hide `$hidden` columns by default. Effort **M** (mostly on the PHP serialiser side).

8. **First run teaches nothing about the project.** *Hurts new users and Leo.* The empty state shows `strtoupper('Hello…')` and two shortcut hints. **Rec:** see the first-run section below. Effort **S**.

9. **The toolbar is too big for what it does.** *Hurts users on narrow windows and power users.* Open… / Projects / History / Snippets / Connections / Settings all get permanent space, but people open each one a few times a day at most and already have shortcuts and the palette. "Clear" next to Run is rarely needed. **Rec:** use one compact header made of a project/connection switcher (folds in Open, Projects and Connections), History, Snippets and the palette, with Settings in the app menu. Keep Run, add a visible Cancel while a run is in progress, and move Clear into the palette or Cmd+K. Effort **S**.

10. **No re-run loop for prototyping.** *Hurts Dana and Leo.* Auto-run exists only as a setting. **Rec:** add a toggle in the results header ("Re-run on change", off by default, locked off on SSH or production) and "Run selection / run current statement" (Cmd+Shift+R), which tinker users expect. Magic comments (`//?`) come later. Effort **S** for running a selection, **S** for the toggle.

Lower-ranked observations:
- The status bar reads "booting" (amber) while results from a finished run are on screen, which looks like an error. Show the worker state only when it blocks the user.
- "Plain text" shows a state in a spot that looks like a button. Use a segmented Cards / Text control.
- Editing a row is a frequent request, but writing to the database from a grid is risky on prod. Generating code fits the app better: "Edit row" inserts `$m = Model::find(id); $m->field = …; $m->save();` into the editor. Effort **M**, so it goes on the later list.

## First-run experience

1. On first launch, detect projects you can serve with Herd (`~/Sites/*` with `artisan`) and recent folders, and offer them as a list with "Sandbox" at the top. Don't open a "laravel" tab with no explanation.
2. When a Laravel project opens, prefill the editor with project-aware starter code: `User::latest()->first()` (first model found in `app/Models`) and `// Cmd+R to run`. The empty results pane then shows three example links to click ("Latest record", "Count all models", "Show routes") that insert snippets.
3. Show the project, Laravel version, PHP version, connection and environment straight away in the header, not only after the first run (the empty screenshot doesn't show the Laravel version).
4. The first time a user adds an SSH connection, ask them to choose "Is this production?" and a colour. Don't put it in settings.

## Must-have for the redesign (max 6)

1. Environment and connection identity on every tab and the status bar, plus a guard for writes on production (finding 1, finding 2).
2. A responsive layout: draggable split, stacked layout when narrow, a table that scrolls sideways, a compact header (findings 4 and 9).
3. A run strip for each tab, with previous runs and pinned result cards (finding 3).
4. Copy actions on values: value, PHP literal, path (finding 5).
5. Query panel grouping plus an N+1 and slow-query flag (finding 6).
6. A first-run project picker and project-aware empty state (finding 8).

## Later

- Show Eloquent models with casts, relations and masked hidden fields (finding 7). This is high value, but most of the work is in the serialiser, so it can ship after the layout work.
- Magic comments / inline values. Run selection (finding 10) is an S-sized item to pick up whenever there's time.
- A side-by-side diff of two runs, and a diff of model state before and after a fix.
- Generating "Edit row" code from a table row.
- A log tail panel, the `artisan about` info panel, HTML/mail preview.
- Running one snippet on several connections, so Priya can check two Laravel versions at once.
- Snippets that take parameters (`{{email}}` prompts) for ops runbooks.
- A `tinker-rs .` CLI and URL scheme so you can jump in from the terminal or Herd.
