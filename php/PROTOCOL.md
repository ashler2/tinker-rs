# Runner protocol

Contract between core (`crates/tinker-core/src/protocol.rs`) and the PHP runner in this folder. Change both together.

## Starting PHP

```
<php> -r 'eval(stream_get_contents(STDIN,(int)(fgets(STDIN)?:exit(70))));'
```

If stdin ends before the runner frame arrives, the loader exits with code 70 (core reports "no runner on stdin") instead of exiting 0 silently.

The loader (`loader.txt`) has no quotes, spaces, `$` or backslashes:

- Local and `docker exec -i <container> php -r <loader>`: pass it as one argv entry, no quoting.
- SSH: the remote command is a shell string, so wrap the loader in single quotes: `ssh <host> "php -r '<loader>'"` (with `cd <project> &&` in front if needed).

Nothing is copied to the target; everything goes over stdin.

## Stdin (core -> PHP)

Every message is a frame: `<byte length as decimal>\n<bytes>`.

1. The runner script: `runner_script()` in core, the files here joined in order (protocol, code, serializer, capture, drivers, runner) with `<?php` removed.
2. `{"type":"config","project":"/path"|null,"driver":null|"laravel"|"testbench"|"composer"|"bare","limits":{"max_depth":10,"max_items":200,"max_string":10000,"max_nodes":5000,"max_rows":5000}}`
3. After `ready`: `{"type":"run","code":"<?php ..."}`. One run per process; PHP exits after `done`.

Closing stdin before `run` makes PHP exit quietly (how a warm worker is discarded).

### Introspection mode

Sending `introspect` instead of `run` turns the process into a long-lived introspection worker (completions): it answers that request and every later one with one `introspect_result` each, until stdin closes. Editor code is never evaluated.

`{"type":"introspect","id":N,"op":"members"|"resolve","class":"App\\Models\\User","static":bool,"model":"App\\Models\\User"|absent}`

- `resolve`: `class` (a short name is looked up like editor code's short names) -> `class`: fully qualified name or `null`.
- `members`: public members as seen from `Class::` (`static: true`) or `$object->`. Methods and properties match `static`; constants only for `::`; `__*` methods are left out. Extra sources:
  - Facades (`::`): the `getFacadeRoot()` class's public instance methods, offered as static, plus the facade's `@method static` tags.
  - Eloquent models: `::` adds local scopes (`scopeFoo` -> `foo`, `#[Scope]` methods) and the public methods of the Eloquent and query builders; `->` adds the table's columns (`Schema::getColumns` on the model's connection; detail = type, `?` when nullable, ` as <cast>`), relations (public methods typed to return a `Relation`, or untyped ones whose body calls `$this->hasMany(` etc.; never called) and accessors (`getFooAttribute`, `foo(): Attribute`).
  - Eloquent builders (`->`): builder methods plus the scopes of `model`.

## Introspection replies

`introspect_result`: `id`, `class` (resolved name), `items` (`[{name, kind, detail, doc, static}]`, `kind` = `method`/`property`/`constant`/`column`/`relation`/`scope`, `detail` = signature `(params): type`, column type or relation class, `doc` = docblock summary; static properties are named with their `$`), or `error` (unknown class, exception, or a fatal error, after which PHP exits). Other events (e.g. `query`) may appear in between and can be ignored.

## Stdout (PHP -> core)

One JSON object per line, prefixed with `\x1eTRS ` (record separator + `TRS `). Lines without the prefix are output that bypassed capture (e.g. `fwrite(STDOUT)`) and are shown as plain output. Stderr is free text (PHP's own fatal messages, notices during boot).

| `type` | Fields | When |
|---|---|---|
| `ready` | `driver`, `framework` (`{name, version}` or null), `php`, `boot_ms`, `project`, `pid`, `app_env`, `database`, `testbench` | Project booted, waiting for `run` |
| `output` | `text` | Captured echo/print output, in order with other events |
| `dump` | `value` (Node), `label`, `line`, `file`, `file_line` | Each `dump()`/`dd()` argument |
| `query` | `sql`, `raw_sql`, `bindings` (Nodes), `time_ms`, `connection`, `line` | Each SQL query (Laravel/Testbench) |
| `warning` | `level` (`warning`/`notice`/`deprecated`/`error`), `message`, `file`, `line`, `editor_line` | Non-fatal PHP error; the run continues |
| `log` | `level` (PSR-3: `debug` … `emergency`), `message`, `channel` (e.g. `stack`, or null), `line` | Each Laravel log message (`MessageLogged`; Laravel/Testbench). `line` is the editor line that led there |
| `result` | `value` (Node) | Code finished; value of the last expression |
| `error` | `phase` (`boot`/`run`), `fatal`, `exception` | Uncaught throwable or PHP fatal error |
| `introspect_result` | see above | Introspection mode only |
| `done` | `status` (`ok`/`error`/`exit`), `duration_ms`, `memory_peak` | Always last for a run (`exit` = `exit()`/`dd()`) |

A boot failure sends `error` with `phase: "boot"` and exits without `ready`.

**`ready` app info** (null when not Laravel/Testbench or unknown):

- `app_env`: `app()->environment()`.
- `database`: `{driver, name}` of the default connection, from config only (never connects); `name` is the file name for SQLite paths, `:memory:` as is, or null.
- `testbench` (Testbench driver only): `{version, providers, migrated}`. `version` = installed `orchestra/testbench` (else `-core`), without `v`; `providers` = loaded service providers outside `Illuminate\`, `Orchestra\` and `App\`; `migrated` = whether the `migrations` table exists, null when that check fails. The Testbench driver's `framework` is `{name: "Laravel", version}`.

**Lines.** `line`/`editor_line` are 1-based lines in the editor text as sent. For code outside the editor, `file` + `line` are set instead. A dump or query from project code gets both: `line` is the editor line that led there.

**Exception:** `class`, `message`, `code` (string), `file`, `line`, `editor_line`, `frames` (`{call, file, line, editor_line, vendor}`, innermost first, runner frames removed), `previous` (same shape).

## Code preparation

Leading `<?php` is removed and the last top-level statement gets `return` when it is an expression. Declarations, control flow, `echo`, `return`, `throw`, `use` etc. don't get `return`. Any last statement not ending in `;` or `}` gets a `;`. If the rewrite doesn't parse, the code runs unchanged. Line numbers never shift.

## Node (serialised value)

Tagged by `t`:

| `t` | Fields |
|---|---|
| `null` | |
| `bool`, `int` | `v` |
| `float` | `v`: PHP's text form (`1.5`, `1.0E+25`, `INF`, `NAN`) |
| `string` | `v`, `len` (bytes), `truncated` |
| `array` | `count`, `list`, `items` (`[{k, v}]`, `k` int or string), `truncated`, `table` |
| `collection` | `class`, `id` + array fields (Laravel `Collection`) |
| `model` | `class`, `id`, `exists`, `attributes` (`[{k, v}]`, minus `getHidden()`), `relations` (`[{k, v}]`, loaded only), `hidden` (`[{k, v}]`, the `$hidden` attributes; omitted when none), `truncated` |
| `object` | `class`, `id`, `props` (`[{name, vis, owner, v}]`, `vis` = `public`/`protected`/`private`), `truncated` |
| `ref` | `class`, `id`: an object already shown in this tree (cycle or repeat) |
| `closure` | `id`, `params`, `name`, `file`/`line` or `editor_line`, `this` |
| `enum` | `class`, `case`, `value` (backed enums) |
| `datetime` | `class`, `v` (`Y-m-d H:i:s.u`), `tz` |
| `resource` | `kind`, `id` |

`id` is `spl_object_id`. Containers past `max_depth`, or past the `max_nodes` budget, have empty items and `truncated: true`; `count` stays exact. A top-level list (array or collection) shows up to `max_rows` items instead of `max_items`, and its node budget grows to `max(max_nodes, 40 × max_rows)`; nested containers keep `max_items`. `table: {columns, hidden}` marks a list whose rows are all string-keyed arrays, models or stdClass objects with the same keys. Model `$hidden` attributes are left out of `columns` and listed by name in `hidden` (omitted when none); their values are in each row's `hidden`. Hidden values are sent so the UI can reveal them, but must stay masked until it does.
