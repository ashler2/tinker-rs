# Interaction review

Lens: interaction and UX. Based on `design/current/01-empty.jpg`, `02-results.jpg`, the README and `crates/tinker-app/src/views/*`, `keymap.rs`, `palette.rs`.

## Top 10 issues (by impact)

1. **No environment signal or guard for remote targets.** Picking a connection (`use_connection` -> `open_spec(spec, false)`) retargets the *current* tab in place and keeps its code. The only sign is one grey segment in the status bar. Nothing distinguishes local Herd from production over SSH, and nothing asks before a run.
   *Fix:* each connection gets an `environment` (local / staging / production) and an optional colour. Show it as a pill in the tab and a full-width 2 px coloured top edge on the editor. Production tabs get: Run button labelled "Run on prod-web-1"; a first-run-per-session confirm sheet (target, host, project path, "Type the host name" for production only); `Cmd+R` opens the sheet rather than running. Opening a connection opens a **new tab** by default, never retargets one with code in it.

2. **Context (project / connection / PHP) is read-only and in the wrong place.** It sits at the bottom left in 12 px grey and cannot be clicked. Changing it means opening another panel.
   *Fix:* a context bar at the top of each tab: `[laravel ▾] [Local ▾] [PHP 8.5 ▾] ● warm`. Each is a dropdown backed by the same list as the palette (`/`, `@`, PHP versions). The status bar keeps only transient run data.

3. **Warm state contradicts the run status.** `Tab::start` sets `warm = Booting`, and after the run `watch_warm` reports the *next* worker booting, so the screen says "booting" next to "Done in 72 ms". Users read it as "my run was cold" or "still running".
   *Fix:* split the two. Run header: `Done · 72 ms (warm)` or `(cold, 1.4 s boot)`. Context bar: a worker dot with three states plus tooltip ("Next run is ready" / "Preparing next run…" / "Boot failed: <reason>, click to retry"). Hide the "preparing" state when it lasts under 300 ms.

4. **The toolbar row is a row of six equal text buttons for unequal things.** "Open…" (an action), four list panels and Settings share one style and cost a full row of height. Projects, History and Snippets are all "pick something to load" and overlap the palette exactly.
   *Fix:* remove the row. Open/Projects become the project dropdown in the context bar. History and Snippets become one collapsible left **sidebar** with two sections (icon rail when collapsed). Connections move into the connection dropdown ("Manage connections…"). Settings goes to the app menu / `Cmd+,` only.

5. **Run feedback is small and far from the eye.** While running, the only cues are the Run button turning into Cancel and "Running… 1.2 s" in muted text at the far right of the results header. Results from the previous run are wiped instantly (`view.reset`), so the panel flickers to "Waiting for output…".
   *Fix:* keep the previous results dimmed (50% opacity, "stale" label) until the first new event arrives; show an indeterminate 2 px progress line under the result header; announce the outcome with the colour of the header (green tick / red for exception / amber for timeout). Put elapsed time next to the Cancel button.

6. **Results do not scale beyond a couple of cards.** Every dump is a full card in one scroll; the table has its own vertical scroll inside the outer scroll (nested scrolling); there is no collapse per card, no jump between cards and no "expand all". A 5000-row table plus dumps produces a very long page.
   *Fix:* each card header gets collapse, card index ("3 / 12") and actions (copy, plain text, open in its own tab). A result outline strip (one chip per dump + final value) at the top for jumping. Cards collapse automatically past 8. Tables get a fixed max height (60% of panel) with a "Expand" button that makes the table fill the whole result panel. Trees get "Expand all / Collapse all" and a search (Cmd+F within results).

7. **"Plain text" is a global toggle that looks like a tab.** It lives in the section tab row, is per-tab not per-card, and its selected state is barely visible. Table/Tree is a separate per-card toggle with a different style.
   *Fix:* one segmented control per card: `Tree | Table | Text` (Table only when tabular). Remember the last choice per value shape.

8. **Keyboard flow stops at the editor.** Focus returns to the editor on most actions (good), but nothing moves focus into results: no shortcut to focus the result panel, step between cards, toggle a tree node, focus the table filter or select a row (Copy row as JSON is disabled until a mouse click). Tab switching via Ctrl+Tab is fine.
   *Fix:* `Cmd+J` toggles focus editor <-> results; in results, Up/Down move, Left/Right collapse/expand, `/` focuses the card's filter, `Cmd+C` copies the selected row or node, `[ ]` jump between cards, `Cmd+1..3` switch Result/Queries/Output when results have focus. Show these in the palette.

9. **Weak discoverability of power features.** The palette prefixes (`#` `/` `@` `!`), Cmd+Enter for new tab, clickable `file:line`, row selection and `Cmd+S` to snippet are documented only in the README. The empty state only mentions Run and the palette.
   *Fix:* palette footer shows the prefixes as clickable chips and "⌘↵ new tab". Empty state becomes a short "Try" list with project-aware examples (`User::first()` if a `User` model exists) and the 3 shortcuts that matter. `file:line` and row hover show a pointer + tooltip ("Open in PhpStorm").

10. **Queries/Output are hidden behind tabs with no alert.** Output that arrives (echo, warnings, slow or N+1 queries) is easy to miss because Result is always the selected tab after a run.
    *Fix:* badges with counts and colour (amber when a warning or a duplicated query exists). Warnings also appear as an inline strip at the top of Result. Queries get "total / slowest / duplicates" in the header and a link from a query to its editor line.

Also worth fixing: tab titles are just project names, so two tabs on `laravel` look identical (add connection pill and the first line of code as subtitle); "Clear" sits beside Run with equal weight though it is rare (move to result header as an icon); the dirty marker `•` and running marker `▶` sit in the label text rather than replacing the close button as most editors do.

## Proposed information architecture

| Place | What lives there |
|---|---|
| Title bar (native) | Window title = `project · connection`, coloured env badge when not local |
| Tab strip | Tabs: project name, env pill, dirty/running state in the close slot; `+` (new tab on same target) |
| Context bar (per tab, top) | Project ▾ (recent, Sandbox, Open folder…), Connection ▾ (Local, Docker, SSH, Manage…), PHP ▾, worker dot |
| Left sidebar (toggle `Cmd+B`) | History and Snippets sections with search; drag or Enter to load, Cmd+Enter for new tab |
| Editor footer | Run / Cancel (primary, labelled with target when remote), elapsed time |
| Result header | Result / Queries (n · ms) / Output (n) with badges; outcome + time + warm/cold; Clear icon |
| Card header | Title, `file:line`, Tree/Table/Text, collapse, copy, expand-to-panel |
| Status bar | Framework version, last run php ms · total · memory; nothing else |
| Palette `Cmd+Shift+P` | Everything above as commands, plus `#` `/` `@` `!` and PHP switching; footer lists prefixes |
| Modal sheets | Connection editor, Settings (`Cmd+,`), production run confirm |

Rule: the sidebar and dropdowns are for browsing; the palette is for jumping. Both read the same lists so there is no feature only one of them has.

## Key flows

### 1. Open a project and run something
1. Launch: last tabs restore. On first launch the empty tab shows "Open a project (⌘O)" plus up to 5 detected projects (Herd parked folders) as one-click rows.
2. Click one (or `Cmd+O` / `/` in the palette). The tab title, context bar and worker dot update; dot is amber "Preparing" then green.
3. Editor is focused with a project-aware sample. Type; autocomplete works.
4. `Cmd+R`. Progress line appears; results stream in; header shows `Done · 72 ms (warm)`.
5. `Cmd+J` moves focus into results to inspect; `Cmd+J` back.
Today: same step count, but step 1 needs a file dialog and step 4 shows the contradictory "booting".

### 2. Inspect a big result (`User::all()` on 12 000 rows plus 6 dumps)
1. Run. The outline strip shows `dump L1 … dump L6 · Result (12 000 rows, showing 5000)`; dumps auto-collapse past 8.
2. Click "Result" in the strip (or `]` repeatedly). The table card scrolls into view at max 60% height.
3. Press `/`, type `@example.org`: count updates "42 of 5000 shown (12 000 total)". A note explains how to raise `max_rows`.
4. Click the `email_verified_at` header to sort; arrow keys select a row; `Cmd+C` copies it as JSON (toast "Copied row 17").
5. Click "Expand" to give the table the whole result panel; `Esc` returns.
6. Switch to Text or Tree from the card's segmented control for one row's relations.

### 3. Switch to a production SSH connection safely
1. Connection ▾ in the context bar (or `@prod` in the palette). Entries show env badges; production is red.
2. Choosing it opens a **new tab** titled `app · prod-web-1` with a red pill, red top edge and red window badge. The current local tab is untouched.
3. The editor starts empty (no code carried over unless the user picks "Open with current code" via Cmd+Enter).
4. Worker dot shows "Connecting over SSH…" then the remote PHP/Laravel version; failures show inline in the context bar with "Retry" and the ssh stderr.
5. Run button reads "Run on prod-web-1". The first `Cmd+R` in this session opens a sheet: host, remote path, PHP, a code preview, and for production a field to type the host name. Option "Don't ask again for this tab".
6. After the run, history records the target, and the History sidebar marks remote entries with the env pill so re-running an old snippet against production is never a surprise.

## Buildability notes
All of this uses gpui-kit pieces already in the app (Button variants, Input, dropdown/popover, uniform_list, key contexts, actions). The env colour is one field on `Connection` plus theme tokens; the confirm sheet is a modal with its own key context; result focus is a second `FocusHandle` on the result panel with a key context for its actions.
