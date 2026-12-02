# tinker-core

The engine behind tinker-rs: starts PHP, boots the project, runs code and streams results. No UI, no async runtime: plain threads and `std::sync::mpsc`.

## Using it

```rust
use tinker_core::runtime::{RunEvent, Runtime, TargetSpec};
use tinker_core::storage::Storage;

let runtime = Runtime::new(Storage::from_os_dirs()?);        // one per app
let session = runtime.open(TargetSpec::local("~/Sites/app"))?; // one per tab; starts a warm worker

let run = session.run("<?php User::count()");
for event in run.events().iter() {                           // or session.run_with(code, timeout, callback)
    match event {
        RunEvent::Started { warm, ready } => {}              // framework, PHP version, pid
        RunEvent::Event(event) => {}                         // output, dump, query, warning, result, error, done
        RunEvent::Raw(line) => {}                            // stdout that bypassed capture
        RunEvent::Invalid { .. } => {}
        RunEvent::Finished(summary) => {                     // always last
            session.record_history("<?php User::count()", &summary)?;
        }
    }
}
// run.cancel() / run.cancel_handle() from any thread; run.wait() collects a RunReport.
```

| Module | What |
|---|---|
| `runtime` | `Runtime`, `Session`, `RunHandle`, `RunEvent`, `Outcome`, `Timings`, warm pool |
| `transport` | `Transport` trait; `Local`, `Docker`, `Ssh`; saved `Connection`s |
| `path_env` | search `PATH` for finding and starting programs: current + login shell + well-known dirs |
| `detect` | `PhpDetector`: settings, Herd (incl. `herd which-php`), `PATH`; version + OPcache probe |
| `storage` | `Storage`: settings, connections, recent projects, per-project settings, history, snippets |
| `snippets` | snippet file parsing (`@label`, `@description`) |
| `introspect` | `Introspector`: per-target PHP process answering class questions for completions |
| `watch` | debounced project watcher (ignores `vendor/`, `storage/`, `node_modules/`, `.git/`, `bootstrap/cache/`) |
| `worker` | one PHP process speaking the protocol |
| `protocol`, `php` | wire types and the embedded runner (see `php/PROTOCOL.md`) |
| `environment` | `Environment` (local/staging/production), inferred from `APP_ENV` when not set |
| `write_scan` | `scan(code)`: possible write calls in PHP (comments, strings, heredocs skipped), destructive subset |
| `guard` | `decide(env, first_run, hits, confirm_writes)` → `Guard::{None, Light, Typed}` |
| `sql` | `kind(sql)` read/write; `fingerprint(sql)` for grouping |
| `queries` | `analyse(queries, slow_ms)`: N+1 groups (same fingerprint + line), slow and write flags, totals |
| `projects` | `discover(parked)`: projects in Herd's parked folders with framework and PHP constraint, files only |

## How a run works

- Each target (transport + project + PHP binary) has a pool holding one booted worker. Sessions with the same target share it.
- `run` takes the warm worker (waiting if it is still booting, spawning one if there is none) and immediately boots the next.
- A change in a local project discards the warm worker; a fresh one boots once changes settle.
- Cancel kills the process. The timeout (settings `run_timeout_secs`, default 30 s) does the same.
- `session.introspector()` (unless the `introspection` setting is off) answers `members`/`resolve` from a separate long-lived process per target: started on first use, 2 s per reply, answers cached until the project changes (then it restarts) or it dies.
- Local PHP gets `-d opcache.enable_cli=1 -d opcache.file_cache=<cache dir>` when OPcache is available.

## Tools

```bash
cargo run -p tinker-core --example run -- <php> '<code>' [project]   # print one run's events
cargo run -p tinker-core --example bench -- [project] ['<code>']      # cold vs warm timings
cargo test -p tinker-core --test runtime -- --nocapture measure      # same, as a test
cargo test -p tinker-core --test introspect -- --nocapture measure   # introspection latency
```

Tests use Herd's PHP (or `TINKER_PHP`) and the Laravel fixture from `scripts/make-laravel-fixture.sh`, and skip when either is missing.
