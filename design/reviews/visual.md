# Visual design review

Lens: visual/UI only. Sources: `design/current/01-empty.jpg`, `02-results.jpg`, `crates/tinker-app/src/views/*.rs`.
Everything below is buildable with gpui-kit (flex, `Button`, `Tabs`, `Input`, `Popover`, `Dropdown`, lucide `IconName`, `cx.theme()` tokens).

## Top 10 issues (by impact)

### 1. Four stacked chrome rows with no hierarchy
**What:** title bar, tab strip, a text toolbar (Open… Projects History Snippets Connections Settings), then the panes; plus Run/Clear under the editor and a status bar. ~130 px of chrome above the code, all the same weight, all plain white text on near-black.
**Why:** the eye has nowhere to land; navigation (panels) looks as important as the one action that matters (Run). Zed/Xcode/Warp put tabs in the title bar and keep a single slim toolbar.
**Do:** merge into one 38 px header row: tabs inline with the traffic lights (`window titlebar: appears_transparent`, left pad 78 px), and on the right a compact cluster: project/connection switcher (dropdown), then icon buttons. Drop the text toolbar row entirely; its items become icons (see 3) and palette entries.

### 2. Run is in the wrong place and reads as a generic white pill
**What:** Run/Clear sit bottom-left under the editor (02: y≈736). Run uses `.primary()`, which in the default theme is a white fill: the same treatment as the *active panel* button in the toolbar (`workspace.rs` sets `button.primary()` for the open panel). This bar also makes the editor box 40 px shorter than the results box, so the two panes' bottoms don't line up.
**Why:** the primary action should be top-right of the editor, near the result it produces (Raycast/TablePlus/Xcode). Two meanings for one style dilute it.
**Do:** move Run into the header/editor-pane header, right-aligned: lucide `Play` icon + "Run" + muted `⌘R` kbd, `Button::primary().small()`, height 26 px. While running swap to `Square` "Stop ⌘." (`.danger()` outline, not fill). Clear becomes an icon button (`Eraser`/`Trash2`, ghost) in the results header. Remove the bottom bar so both panes end at the same baseline. Give the theme one real accent (e.g. indigo/violet `hsl(250 80% 64%)` dark, `hsl(250 70% 52%)` light) used only for Run, focus rings, active tab underline and selection.

### 3. No icons anywhere
**What:** every control is a word; tab close is a text "×", new tab is a text "+", fold chevron is the only glyph.
**Why:** text-only toolbars are slow to scan and wide; native dev tools rely on a small, consistent icon set with tooltips.
**Do:** lucide via `gpui_kit::assets`, 14–16 px, `muted_foreground`, hover `foreground` on `secondary_hover`: `FolderOpen` (Open), `History`, `Code`/`Bookmark` (Snippets), `Plug`/`Server` (Connections), `Settings`, `Command` (palette), `X` (tab close, shown on hover/active only), `Plus` (new tab), `Copy`, `Table2`/`ListTree` (view toggle). Keep tooltips with shortcuts, as now.

### 4. Tab strip: active tab is barely distinguishable
**What:** active tab = `bg(theme.background)`, which is the same near-black as the strip, so "laravel" differs from "all-outdoors" only by text brightness. Close × always visible on every tab.
**Why:** tabs are per project/connection; knowing which one you're in matters (running code against the wrong DB is the real risk).
**Do:** active tab gets `theme.secondary` fill or a 2 px accent bottom border, `foreground` text, medium weight; inactive `muted_foreground`. Show × only on hover/active. Add a leading 6 px dot or tiny icon per connection kind (local / `Container` Docker / `Server` SSH), coloured for non-local (e.g. amber for SSH) so remote tabs are obvious. Replace the " ▶"/" •" text markers with a spinner/dot slot before the close button.

### 5. Results header mixes tabs, a toggle and status with no grouping
**What:** "Result | Queries 2 · 8.2 ms | Output" on the left; "Plain text" (a toggle that looks like a label) and "Done in 72 ms" (status) on the right, all same size and colour.
**Why:** users can't tell which words are clickable; timing appears both here and in the status bar.
**Do:** use gpui-kit `TabBar` (segmented or underline) for Result/Queries/Output with count badges (`Queries [2]`, pill `secondary` bg, `text_xs`); move ms into the badge tooltip or the status bar only. Make Plain text a 2-way icon segmented control (`ListTree` / `AlignLeft`) at the right. Show status once: status bar, plus a 2 px accent progress line under the header while running.

### 6. Type badges are noisy and all identical
**What:** every tree row has a grey `string` chip (02, dump card), the same `secondary` bg for int/string/model; values are white; keys are mid-grey. Eight rows of identical chips dominate the card.
**Why:** the badge carries the least information but the most visual weight; the *value* should pop.
**Do:** drop badges for scalars and colour the value by type instead (strings green, numbers/booleans orange/blue, null muted italic), keys in `muted_foreground`. Keep a badge only for structural types (`model`, `collection(10)`, `array(3)`), rendered `text_xs`, 1 px border, no fill. Align values in a column (key width = longest key, capped at 180 px).

### 7. Cards and table lack structure; the table overflows silently
**What:** dump card title "dump · line 1" and "Result" are small grey text inside boxes with the same border as the pane box (box-in-box-in-box). The table is clipped at "passwo…" with no scroll affordance; no zebra or row hover; header is just bolder white; "Copy row as JSON" is near-invisible grey (looks disabled), next to a white "Copy CSV".
**Why:** density is good but scanning 10+ rows needs row separation; clipped columns hide data.
**Do:** card = `secondary`-tinted header strip (28 px) with title left (`text_xs` medium, `line 1` as a link to the editor line) and actions right as icon buttons; body no inner border. Table: header `muted_foreground` `text_xs` uppercase-free, 1 px bottom border, sticky; rows 26 px, hover `secondary_hover`, optional 3% zebra; visible horizontal scrollbar; truncate long cells with ellipsis at ~240 px. Disabled actions should look disabled only when they are (row-JSON needs a selected row: say so in tooltip).

### 8. Empty state wastes the largest area on screen
**What:** 01: results pane is ~600×580 px of black with two small grey lines top-left.
**Why:** first run is where the app teaches itself.
**Do:** centre a compact block: `Play` icon 24 px muted, "Run your code" (`text_sm` medium), then a 3-row kbd list (⌘R run, ⇧⌘P palette, ⇧⌘O projects) using `kbd` chips (`secondary` bg, `text_xs`, mono). Keep it quiet: `muted_foreground`, no accent.

### 9. Status bar is a run-on line with an inconsistent state
**What:** "laravel  Laravel 13.45.0  PHP 8.5.12 (Herd isolated)  ● booting  58 ms php · 72 ms total  4.8 MB": all same muted text, separated only by gaps. In 02 it says "booting" (amber) right after a successful run, which reads as a problem.
**Why:** status bars are scanned by position; segments need edges.
**Do:** left group = context (connection icon + project, framework, PHP) as clickable segments (hover bg, opens switcher); right group = run metrics (time, memory) in mono `text_xs`, then worker dot. Separate segments with 1 px `border` dividers or 12 px gaps. Label warm state as "worker: warming" / "worker: ready" so amber isn't mistaken for a failed run. Height 24 px.

### 10. Proportions and spacing are uneven
**What:** 50/50 split fixed; outer padding 12 px but toolbar `px_3 pt_2` and tab strip `px_2` don't align with pane edges (02: "Open…" x=22 vs pane x=12); editor and results are two separate bordered boxes with a 12 px gutter, so the window reads as floating cards rather than one tool. Editor line numbers are white for current line and grey otherwise (good) but the gutter has no separation.
**Why:** dev tools feel solid when panes are edge-to-edge with 1 px dividers (Zed, Xcode, TablePlus).
**Do:** remove outer padding and pane borders; panes fill edge-to-edge separated by a 1 px `border` divider that is draggable (`gpui-kit` resizable panel), default 50/50, min 320 px each, persisted per tab. Each pane gets a 32 px header row (editor: file/tab title + Run; results: tabs + view toggle). Use a single 8 px grid: 8 px horizontal padding in headers, 12 px in cards. Side panel (320 px, `workspace.rs`) should also be edge-to-edge with a divider, not a rounded floating card, and slide in on the left like a sidebar.

## Typography and colour notes (apply across the above)
- Two families only: UI sans (system) at 13 px (`text_sm`) for controls, 12 px (`text_xs`) for meta; mono for code, values, SQL, timings and the table. Today the table and tree use mono for keys too, fine, but the column headers should be UI sans.
- Weights: 400 body, 500 for active tab/card titles, 600 only for the model class name. Avoid bold white everywhere in the table header.
- Muted text (`muted_foreground`) on `#0b0b0b` looks around 3.5:1 in screenshots ("Ready", "Copy row as JSON", palette hints). Raise dark-mode muted to ~`#8b8b93` (≥4.5:1) and keep a separate `subtle` for truly disabled.
- Light mode: verify the same tokens: tree value colours need darker variants (green `#1a7f37`, orange `#b35900`); the white `primary` fill becomes black, so the accent change in issue 2 matters more there.
- Error card already uses `danger` border + `danger.opacity(0.1/0.15)` fills (`result.rs`); keep that pattern, but use a left 3 px danger bar instead of a full red border so a long stack trace isn't a big red box. Warnings use the same pattern in `warning`.

## Keep
- Dark, quiet, low-chrome palette with no gradients or decoration.
- Mono editor with soft current-line highlight and fold chevron.
- Dump cards labelled by source line, model header `model App\Models\User id 1 · #1169`.
- Table view with filter, row count and Copy CSV right there; data-first density.
- Query count + total time surfaced on the Queries tab.
- Status bar showing PHP source ("Herd isolated") and warm-worker dot; tooltips carrying shortcuts on every button.
- Command palette design (580 px, 72 px from top, grouped, kbd hints): already in the right idiom.

## Proposed main window

```
┌─ ● ● ●  [● laravel ×] [all-outdoors] [+]          [⌂ laravel ▾ · Local ▾]  ⌘ 📁 ⏱ </> 🔌 ⚙ ┐  38px
├──────────────────────────────────────┬──────────────────────────────────────────────────────┤
│ scratch.php                 ▶ Run ⌘R │ Result  Queries [2]  Output [ ]      ⌸ ≣ │ ⌫        │  32px
├──────────────────────────────────────┼──────────────────────────────────────────────────────┤
│ 1  dump(User::first());              │ ┌ dump · line 1 ──────────────────────── ⧉ ┐        │
│ 2  User::all()                       │ │ ▾ model App\Models\User  id 1 · #1169       │        │
│                                      │ │   id                 1                      │        │
│                                      │ │   name               "User 1"               │        │
│                                      │ │   email_verified_at  "2026-12-02 10:28:53"  │        │
│                                      │ └──────────────────────────────────────────────┘        │
│                                      │ ┌ result · collection(10) ─ ⌕ filter  10 rows ⧉ CSV ┐  │
│                                      │ │ id  name    email               verified_at   … │  │
│                                      │ │ 1   User 1  user1@example.test  2026-12-02 …    │  │
│                                      │ └──────────────────────────────────────────────────┘  │
├──────────────────────────────────────┴──────────────────────────────────────────────────────┤
│ ⌂ laravel │ Laravel 13.45 │ PHP 8.5.12 (Herd)             72 ms · 8.2 ms SQL · 4.8 MB  ● ready │  24px
└──────────────────────────────────────────────────────────────────────────────────────────────┘
  Side panels (History, Snippets, Projects, Connections, Settings) open as a 280–320 px left
  sidebar with a 1 px divider; the pane split is a draggable 1 px divider.
```
