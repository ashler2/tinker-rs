//! Runs the embedded PHP runner against real PHP (Herd by default, or `TINKER_PHP`) and the
//! Laravel fixture from `scripts/make-laravel-fixture.sh`. Tests skip with a message when either
//! is missing.

use std::path::{Path, PathBuf};
use std::time::Duration;
use tinker_core::protocol::{Config, DoneStatus, Event, Key, Limits, Node, Phase, Visibility};
use tinker_core::worker::{NO_RUNNER_EXIT, RunOutput, Worker, WorkerError, run_once};

const TIMEOUT: Duration = Duration::from_secs(60);

fn herd_bin(name: &str) -> PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    Path::new(&home)
        .join("Library/Application Support/Herd/bin")
        .join(name)
}

fn php() -> Option<PathBuf> {
    let php = std::env::var_os("TINKER_PHP")
        .map(PathBuf::from)
        .unwrap_or_else(|| herd_bin("php"));
    if php.exists() {
        Some(php)
    } else {
        eprintln!("skipping: no PHP at {} (set TINKER_PHP)", php.display());
        None
    }
}

fn fixture() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/laravel");
    if dir.join("artisan").exists() {
        Some(dir.canonicalize().unwrap())
    } else {
        eprintln!("skipping: Laravel fixture missing, run scripts/make-laravel-fixture.sh");
        None
    }
}

fn run_with(php: &Path, config: &Config, code: &str) -> RunOutput {
    let (_, out) = run_once(php, config, code, TIMEOUT).expect("run");
    assert!(out.invalid.is_empty(), "invalid lines: {:?}", out.invalid);
    assert!(out.done().is_some(), "no done event: {out:?}");
    out
}

fn plain(code: &str) -> Option<RunOutput> {
    Some(run_with(&php()?, &Config::default(), code))
}

fn laravel(code: &str) -> Option<RunOutput> {
    let config = Config {
        project: Some(fixture()?.display().to_string()),
        ..Config::default()
    };
    Some(run_with(&php()?, &config, code))
}

fn int(v: i64) -> Node {
    Node::Int { v }
}

fn string_value(node: &Node) -> &str {
    match node {
        Node::String { v, .. } => v,
        other => panic!("expected string, got {other:?}"),
    }
}

#[test]
fn last_expression_is_returned() {
    let Some(out) = plain("<?php\n\n1 + 1") else {
        return;
    };
    assert_eq!(out.result(), Some(&int(2)));
    assert_eq!(out.done().unwrap().status, DoneStatus::Ok);
}

#[test]
fn trailing_semicolon_and_comments_are_fine() {
    let Some(out) = plain("$a = 20;\n$a * 2; // answer\n") else {
        return;
    };
    assert_eq!(out.result(), Some(&int(40)));
}

#[test]
fn statements_without_a_value_return_null() {
    let Some(out) = plain("$x = 0;\nforeach ([1, 2] as $i) { $x += $i; }") else {
        return;
    };
    assert_eq!(out.result(), Some(&Node::Null));
}

#[test]
fn throw_without_semicolon_is_a_run_error() {
    let Some(out) = plain("throw new RuntimeException('boom')") else {
        return;
    };
    let e = &out.error().expect("error event").exception;
    assert_eq!(
        (e.class.as_str(), e.message.as_str()),
        ("RuntimeException", "boom")
    );
    assert_eq!(e.editor_line, Some(1));
}

#[test]
fn final_statements_without_semicolon_run() {
    let cases: [(&str, &str, Node); 6] = [
        ("echo 1", "1", Node::Null),
        ("$x = 1;\nunset($x)", "", Node::Null),
        ("$x = 1", "", int(1)),
        ("return 2", "", int(2)),
        (
            "$s = <<<EOT\nhi\nEOT",
            "",
            Node::String {
                v: "hi".into(),
                len: 2,
                truncated: false,
            },
        ),
        ("echo 3 // done", "3", Node::Null),
    ];
    for (code, output, result) in cases {
        let Some(out) = plain(code) else {
            return;
        };
        assert!(out.error().is_none(), "{code}: {out:?}");
        assert_eq!(out.output(), output, "{code}");
        assert_eq!(out.result(), Some(&result), "{code}");
    }
}

#[test]
fn final_blocks_are_left_alone() {
    for code in [
        "if (true) { $a = 1; }",
        "while (false) {}\n// end",
        "class Box {}",
    ] {
        let Some(out) = plain(code) else {
            return;
        };
        assert!(out.error().is_none(), "{code}: {out:?}");
        assert_eq!(out.result(), Some(&Node::Null), "{code}");
    }
}

#[test]
fn use_statements_work() {
    let Some(out) = plain("use ArrayObject as Bag;\n\nnew Bag([1])") else {
        return;
    };
    let Some(Node::Object { class, .. }) = out.result() else {
        panic!("{out:?}");
    };
    assert_eq!(class, "ArrayObject");
}

#[test]
fn echo_output_is_captured_in_order() {
    let Some(out) = plain("echo 'a';\ndump(1);\necho 'b';\nprint \"c\\n\";\n'end'") else {
        return;
    };
    assert!(out.raw.is_empty(), "{:?}", out.raw);
    let kinds: Vec<_> = out
        .events
        .iter()
        .map(|e| match e {
            Event::Output { text } => format!("out:{text}"),
            Event::Dump(_) => "dump".into(),
            Event::Result { .. } => "result".into(),
            Event::Done(_) => "done".into(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(kinds, ["out:a", "dump", "out:bc\n", "result", "done"]);
}

#[test]
fn arrays_and_objects_become_trees() {
    let code = r#"
class Base { private $secret = 's'; }
class Thing extends Base { public $a = 1; protected $b = [1, 2]; private $c = null; }
['list' => [1, 2], 'map' => ['x' => 1.5], 'obj' => new Thing, 'ok' => true]
"#;
    let Some(out) = plain(code) else {
        return;
    };
    let value = out.result().unwrap();
    let list = value.get("list").unwrap().items().unwrap();
    assert!(list.list);
    assert_eq!(list.count, 2);
    let map = value.get("map").unwrap().items().unwrap();
    assert!(!map.list);
    assert_eq!(map.items[0].k, Key::Str("x".into()));
    assert_eq!(map.items[0].v, Node::Float { v: "1.5".into() });
    assert_eq!(value.get("ok"), Some(&Node::Bool { v: true }));

    let Node::Object { class, props, .. } = value.get("obj").unwrap() else {
        panic!("not an object");
    };
    assert_eq!(class, "Thing");
    let vis: Vec<_> = props
        .iter()
        .map(|p| (p.name.as_str(), p.vis, p.owner.as_deref()))
        .collect();
    assert!(vis.contains(&("a", Visibility::Public, None)));
    assert!(vis.contains(&("b", Visibility::Protected, None)));
    assert!(vis.contains(&("c", Visibility::Private, None)));
    assert!(vis.contains(&("secret", Visibility::Private, Some("Base"))));
}

#[test]
fn special_values_serialise() {
    let code = r#"
enum Suit: string { case Hearts = 'h'; }
[
    'enum' => Suit::Hearts,
    'date' => new DateTimeImmutable('2024-02-03 04:05:06', new DateTimeZone('UTC')),
    'fn' => fn (int $a, ...$rest) => $a,
    'res' => STDIN,
    'inf' => INF,
]
"#;
    let Some(out) = plain(code) else {
        return;
    };
    let value = out.result().unwrap();
    let Some(Node::Enum {
        case,
        value: Some(backing),
        ..
    }) = value.get("enum")
    else {
        panic!("{value:?}");
    };
    assert_eq!(case, "Hearts");
    assert_eq!(string_value(backing), "h");
    let Some(Node::DateTime { v, tz, .. }) = value.get("date") else {
        panic!("{value:?}");
    };
    assert_eq!(
        (v.as_str(), tz.as_str()),
        ("2024-02-03 04:05:06.000000", "UTC")
    );
    let Some(Node::Closure {
        params,
        editor_line,
        ..
    }) = value.get("fn")
    else {
        panic!("{value:?}");
    };
    assert_eq!(params, "int $a, ...$rest");
    assert_eq!(*editor_line, Some(6));
    assert!(matches!(value.get("res"), Some(Node::Resource { kind, .. }) if kind == "stream"));
    assert_eq!(value.get("inf"), Some(&Node::Float { v: "INF".into() }));
}

#[test]
fn cycles_become_refs() {
    let Some(out) = plain("$o = new stdClass;\n$o->self = $o;\n$o") else {
        return;
    };
    let value = out.result().unwrap();
    let Node::Object { id, .. } = value else {
        panic!("{value:?}");
    };
    assert_eq!(
        value.get("self"),
        Some(&Node::Ref {
            class: "stdClass".into(),
            id: *id
        })
    );
}

#[test]
fn limits_truncate_values() {
    let Some(php) = php() else {
        return;
    };
    let config = Config {
        limits: Limits {
            max_depth: 2,
            max_items: 3,
            max_string: 5,
            ..Limits::default()
        },
        ..Config::default()
    };
    let out = run_with(
        &php,
        &config,
        "['deep' => [[[1]]], 'many' => range(1, 10), 'long' => str_repeat('x', 50)]",
    );
    let value = out.result().unwrap();

    let many = value.get("many").unwrap().items().unwrap();
    assert_eq!(
        (many.count, many.items.len(), many.truncated),
        (10, 3, true)
    );

    let deep = value
        .get("deep")
        .unwrap()
        .get("0")
        .unwrap()
        .items()
        .unwrap();
    assert_eq!((deep.count, deep.items.len(), deep.truncated), (1, 0, true));

    let Some(Node::String { v, len, truncated }) = value.get("long") else {
        panic!("{value:?}");
    };
    assert_eq!((v.as_str(), *len, *truncated), ("xxxxx", 50, true));
}

const USERS_CODE: &str = r#"
$rows = [];
for ($i = 1; $i <= ROWS; $i++) {
    $rows[] = ['id' => $i, 'name' => "User $i", 'email' => "user$i@example.com",
        'email_verified_at' => '2024-01-01 00:00:00', 'remember_token' => null,
        'created_at' => '2024-01-01 00:00:00', 'updated_at' => '2024-01-02 00:00:00',
        'roles' => $i === 1 ? range(1, 300) : ['user']];
}
$rows
"#;

#[test]
fn top_level_lists_use_max_rows_and_nested_lists_max_items() {
    let Some(php) = php() else {
        return;
    };
    let config = Config::default();
    let started = std::time::Instant::now();
    let out = run_with(&php, &config, &USERS_CODE.replace("ROWS", "12000"));
    let elapsed = started.elapsed();
    let value = out.result().unwrap();
    let rows = value.items().unwrap();
    assert_eq!(
        (rows.count, rows.items.len(), rows.truncated),
        (12_000, config.limits.max_rows as usize, true)
    );
    assert_eq!(rows.table.as_ref().unwrap().columns.len(), 8);
    let roles = value
        .get("0")
        .unwrap()
        .get("roles")
        .unwrap()
        .items()
        .unwrap();
    assert_eq!(
        (roles.count, roles.items.len(), roles.truncated),
        (300, config.limits.max_items as usize, true)
    );
    let last = value.get("4999").unwrap().get("email").unwrap();
    assert_eq!(string_value(last), "user5000@example.com");
    eprintln!(
        "12000 rows -> {} shown, {:.0} ms round trip, {} KB JSON",
        rows.items.len(),
        elapsed.as_secs_f64() * 1000.0,
        serde_json::to_string(value).unwrap().len() / 1024
    );

    let config = Config {
        limits: Limits {
            max_rows: 10,
            ..Limits::default()
        },
        ..Config::default()
    };
    let out = run_with(&php, &config, "range(1, 50)");
    let rows = out.result().unwrap().items().unwrap();
    assert_eq!((rows.count, rows.items.len()), (50, 10));
}

#[test]
fn lists_of_uniform_rows_are_tables() {
    let Some(out) = plain(
        "[[['id' => 1, 'name' => 'a'], ['name' => 'b', 'id' => 2]], [['id' => 1], ['other' => 2]]]",
    ) else {
        return;
    };
    let value = out.result().unwrap();
    let table = &value.get("0").unwrap().items().unwrap().table;
    assert_eq!(table.as_ref().unwrap().columns, ["id", "name"]);
    assert!(value.get("1").unwrap().items().unwrap().table.is_none());
    // Rows must have string keys: a list of lists is not a table.
    assert!(value.items().unwrap().table.is_none());
}

#[test]
fn dumps_carry_editor_lines_and_labels() {
    let Some(out) = plain("$a = [1];\n\ndump($a);\ndump(label: 'x');\n$a") else {
        return;
    };
    let dumps = out.dumps();
    assert_eq!(dumps.len(), 2);
    assert_eq!(dumps[0].line, Some(3));
    assert_eq!(dumps[1].line, Some(4));
    assert_eq!(dumps[1].label.as_deref(), Some("label"));
    assert_eq!(string_value(&dumps[1].value), "x");
}

#[test]
fn dd_stops_the_run() {
    let Some(out) = plain("dd('stop');\necho 'never';") else {
        return;
    };
    assert_eq!(out.dumps().len(), 1);
    assert_eq!(out.output(), "");
    assert_eq!(out.done().unwrap().status, DoneStatus::Exit);
}

#[test]
fn exceptions_have_editor_lines_and_frames() {
    let code = "<?php\n\nfunction explode_now() {\n    throw new LogicException('boom', 7);\n}\n\nexplode_now();\n";
    let Some(out) = plain(code) else {
        return;
    };
    let error = out.error().expect("error event");
    assert_eq!(error.phase, Phase::Run);
    assert!(!error.fatal);
    let e = &error.exception;
    assert_eq!(
        (e.class.as_str(), e.message.as_str(), e.code.as_str()),
        ("LogicException", "boom", "7")
    );
    assert_eq!((e.editor_line, e.file.as_deref()), (Some(4), None));
    assert_eq!(e.frames.len(), 1, "{:?}", e.frames);
    assert_eq!(e.frames[0].call, "explode_now");
    assert_eq!(e.frames[0].editor_line, Some(7));
    assert_eq!(out.done().unwrap().status, DoneStatus::Error);
    assert!(out.result().is_none());
}

#[test]
fn parse_errors_point_at_the_editor_line() {
    let Some(out) = plain("<?php\n$a = 1;\n$b = ;\n") else {
        return;
    };
    let e = &out.error().unwrap().exception;
    assert_eq!(e.class, "ParseError");
    assert_eq!(e.editor_line, Some(3));
}

#[test]
fn warnings_do_not_stop_the_run() {
    let Some(out) = plain("$a = [];\n$b = $a['missing'];\n'after'") else {
        return;
    };
    let warning = out
        .events
        .iter()
        .find_map(|e| match e {
            Event::Warning(w) => Some(w),
            _ => None,
        })
        .expect("warning");
    assert_eq!(warning.level, "warning");
    assert_eq!(warning.editor_line, Some(2));
    assert_eq!(string_value(out.result().unwrap()), "after");
}

#[test]
fn fatal_errors_are_reported() {
    let Some(out) = plain("class Twice {}\nclass Twice {}") else {
        return;
    };
    let error = out.error().unwrap();
    assert!(error.fatal);
    assert!(
        error.exception.message.contains("Twice"),
        "{}",
        error.exception.message
    );
    assert_eq!(out.done().unwrap().status, DoneStatus::Error);
}

#[test]
fn boot_errors_are_reported() {
    let Some(php) = php() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("tinker-rs-boot-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("vendor")).unwrap();
    std::fs::write(
        dir.join("vendor/autoload.php"),
        "<?php throw new RuntimeException('broken autoload');",
    )
    .unwrap();
    let config = Config {
        project: Some(dir.display().to_string()),
        ..Config::default()
    };
    let result = run_once(&php, &config, "1", TIMEOUT);
    std::fs::remove_dir_all(&dir).unwrap();
    let Err(WorkerError::Boot(error)) = result else {
        panic!("expected boot error, got {result:?}");
    };
    assert_eq!(error.phase, Phase::Boot);
    assert_eq!(error.exception.message, "broken autoload");
}

#[test]
fn missing_project_dir_is_a_boot_error() {
    let Some(php) = php() else {
        return;
    };
    let config = Config {
        project: Some("/definitely/not/a/tinker-rs/project".into()),
        ..Config::default()
    };
    let result = run_once(&php, &config, "1", TIMEOUT);
    let Err(WorkerError::Boot(error)) = result else {
        panic!("expected boot error, got {result:?}");
    };
    assert_eq!(error.phase, Phase::Boot);
    assert!(
        error
            .exception
            .message
            .contains("Project directory not found"),
        "{}",
        error.exception.message
    );
}

#[test]
fn closing_stdin_before_run_exits_quietly() {
    let Some(php) = php() else {
        return;
    };
    let mut worker = Worker::spawn_local(&php, &Config::default()).unwrap();
    let ready = worker.wait_ready(TIMEOUT).unwrap();
    assert_eq!(ready.driver, "bare");
    assert!(ready.framework.is_none());
    drop(worker);
}

#[test]
fn works_on_php_82() {
    let php = herd_bin("php82");
    if !php.exists() {
        eprintln!("skipping: no php82 at {}", php.display());
        return;
    }
    let code = "enum E { case A; }\ndump(E::A);\n$o = new stdClass;\n$o->o = $o;\n[$o, 1.5]";
    let (ready, out) = run_once(&php, &Config::default(), code, TIMEOUT).unwrap();
    assert!(ready.php.starts_with("8.2."), "{}", ready.php);
    assert_eq!(out.dumps()[0].line, Some(2));
    let value = out.result().unwrap();
    assert!(matches!(
        value.get("0").unwrap().get("o"),
        Some(Node::Ref { .. })
    ));
    let error = run_once(
        &php,
        &Config::default(),
        "\nthrow new Exception('x');",
        TIMEOUT,
    )
    .unwrap()
    .1;
    assert_eq!(error.error().unwrap().exception.editor_line, Some(2));
}

#[test]
fn laravel_boots_and_counts_users() {
    let (Some(php), Some(project)) = (php(), fixture()) else {
        return;
    };
    let config = Config {
        project: Some(project.display().to_string()),
        ..Config::default()
    };
    let (ready, out) = run_once(&php, &config, "App\\Models\\User::count()", TIMEOUT).unwrap();
    assert_eq!(ready.driver, "laravel");
    let framework = ready.framework.unwrap();
    assert_eq!(framework.name, "Laravel");
    assert!(!framework.version.is_empty());
    assert_eq!(out.result(), Some(&int(10)));
}

#[test]
fn laravel_models_serialise_with_attributes() {
    let Some(out) = laravel("use App\\Models\\User;\n\nUser::first()") else {
        return;
    };
    let value = out.result().unwrap();
    let Node::Model {
        class,
        exists,
        relations,
        ..
    } = value
    else {
        panic!("{value:?}");
    };
    assert_eq!(class, "App\\Models\\User");
    assert!(exists);
    assert!(relations.is_empty());
    assert_eq!(
        string_value(value.get("email").unwrap()),
        "user1@example.test"
    );
    assert_eq!(value.get("id"), Some(&int(1)));
}

#[test]
fn laravel_collections_are_tables() {
    let Some(out) = laravel("App\\Models\\User::all()") else {
        return;
    };
    let value = out.result().unwrap();
    let Node::Collection { class, items, .. } = value else {
        panic!("{value:?}");
    };
    assert_eq!(class, "Illuminate\\Database\\Eloquent\\Collection");
    assert_eq!(items.count, 10);
    assert!(items.list);
    let columns = &items.table.as_ref().expect("table").columns;
    assert!(columns.iter().any(|c| c == "email"), "{columns:?}");
}

#[test]
fn laravel_queries_have_bindings_and_lines() {
    let Some(out) = laravel(
        "use App\\Models\\User;\n\n$u = User::where('email', 'user3@example.test')->first();\n$u->name",
    ) else {
        return;
    };
    let queries = out.queries();
    assert_eq!(queries.len(), 1, "{queries:?}");
    let query = queries[0];
    assert!(query.sql.contains("\"email\" = ?"), "{}", query.sql);
    assert_eq!(string_value(&query.bindings[0]), "user3@example.test");
    assert_eq!(query.line, Some(3));
    assert!(query.time_ms >= 0.0);
    assert_eq!(query.connection.as_deref(), Some("sqlite"));
    if let Some(raw) = &query.raw_sql {
        assert!(raw.contains("'user3@example.test'"), "{raw}");
    }
    assert_eq!(string_value(out.result().unwrap()), "User 3");
}

#[test]
fn laravel_dump_uses_var_dumper_handler() {
    let Some(out) = laravel(
        "$users = App\\Models\\User::take(2)->get();\ndump($users->count());\n$users->dump();",
    ) else {
        return;
    };
    let dumps = out.dumps();
    assert_eq!(dumps.len(), 2, "{:?}", out.events);
    assert_eq!(dumps[0].value, int(2));
    assert_eq!(dumps[0].line, Some(2));
    // Collection::dump() calls dump() inside the framework: card still points at editor line 3.
    assert_eq!(dumps[1].line, Some(3));
    assert!(dumps[1].file.as_deref().unwrap_or("").contains("vendor"));
    // Laravel dumps the collection's items, not the collection object.
    assert_eq!(dumps[1].value.items().unwrap().count, 2);
    assert!(out.raw.is_empty(), "{:?}", out.raw);
}

#[test]
fn laravel_exceptions_point_at_the_editor_line() {
    let Some(out) = laravel("\nApp\\Models\\User::findOrFail(999);") else {
        return;
    };
    let e = &out.error().unwrap().exception;
    assert!(e.class.ends_with("ModelNotFoundException"), "{}", e.class);
    assert!(e.file.as_deref().unwrap().contains("vendor"));
    assert_eq!(e.editor_line, Some(2));
    assert!(e.frames.iter().any(|f| f.editor_line == Some(2)));
    assert!(e.frames.iter().any(|f| f.vendor));
}

#[test]
fn reports_cold_boot_timings() {
    let Some(php) = php() else {
        return;
    };
    let time = |config: &Config| {
        let start = std::time::Instant::now();
        let (ready, _) = run_once(&php, config, "1", TIMEOUT).unwrap();
        (start.elapsed().as_secs_f64() * 1000.0, ready.boot_ms)
    };
    let (total, boot) = time(&Config::default());
    eprintln!("plain PHP: {total:.0} ms total, {boot:.1} ms boot");
    if let Some(project) = fixture() {
        let (total, boot) = time(&Config {
            project: Some(project.display().to_string()),
            ..Config::default()
        });
        eprintln!("Laravel fixture: {total:.0} ms total, {boot:.1} ms boot");
    }
}

#[test]
fn laravel_short_class_names_resolve() {
    let Some(out) = laravel("User::count()") else {
        return;
    };
    assert_eq!(out.result(), Some(&int(10)));
    let out = laravel("User::first()").unwrap();
    let Some(Node::Model { class, .. }) = out.result() else {
        panic!("{out:?}");
    };
    assert_eq!(class, "App\\Models\\User");
}

#[test]
fn short_class_names_leave_plain_php_alone() {
    let Some(out) = plain("class_exists('User')") else {
        return;
    };
    assert_eq!(out.result(), Some(&Node::Bool { v: false }));
}

fn keys(items: &[tinker_core::protocol::Item]) -> Vec<String> {
    items
        .iter()
        .map(|item| match &item.k {
            Key::Str(k) => k.clone(),
            Key::Int(i) => i.to_string(),
        })
        .collect()
}

#[test]
fn laravel_hidden_attributes_are_kept_apart() {
    let Some(out) = laravel("User::first()") else {
        return;
    };
    let Some(Node::Model {
        attributes, hidden, ..
    }) = out.result()
    else {
        panic!("{out:?}");
    };
    let attributes = keys(attributes);
    assert!(attributes.contains(&"email".into()), "{attributes:?}");
    assert!(!attributes.contains(&"password".into()), "{attributes:?}");
    assert!(!attributes.contains(&"remember_token".into()));
    assert_eq!(keys(hidden), ["password", "remember_token"]);

    let out = laravel("User::first()->makeVisible('password')").unwrap();
    let Some(Node::Model {
        attributes, hidden, ..
    }) = out.result()
    else {
        panic!("{out:?}");
    };
    assert!(keys(attributes).contains(&"password".into()));
    assert_eq!(keys(hidden), ["remember_token"]);
}

#[test]
fn laravel_tables_omit_hidden_columns() {
    let Some(out) = laravel("User::all()") else {
        return;
    };
    let items = out.result().unwrap().items().unwrap();
    let table = items.table.as_ref().unwrap();
    assert!(table.columns.contains(&"email".into()), "{table:?}");
    assert!(!table.columns.contains(&"password".into()), "{table:?}");
    assert_eq!(table.hidden, ["password", "remember_token"]);
}

#[test]
fn laravel_log_messages_are_events() {
    let Some(out) =
        laravel("Log::info('x');\nlogger()->warning('y');\nLog::channel('single')->error('z')")
    else {
        return;
    };
    let logs: Vec<_> = out
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Log {
                level,
                message,
                channel,
                line,
            } => Some((level.as_str(), message.as_str(), channel.as_deref(), *line)),
            _ => None,
        })
        .collect();
    assert_eq!(
        logs,
        [
            ("info", "x", Some("stack"), Some(1)),
            ("warning", "y", Some("stack"), Some(2)),
            ("error", "z", Some("single"), Some(3)),
        ]
    );
}

fn testbench_fixture() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/testbench");
    if dir.join("vendor/autoload.php").exists() {
        Some(dir.canonicalize().unwrap())
    } else {
        eprintln!("skipping: Testbench fixture missing, run scripts/make-testbench-fixture.sh");
        None
    }
}

#[test]
fn laravel_ready_reports_env_and_database() {
    let (Some(php), Some(project)) = (php(), fixture()) else {
        return;
    };
    let config = Config {
        project: Some(project.display().to_string()),
        ..Config::default()
    };
    let (ready, _) = run_once(&php, &config, "1", TIMEOUT).unwrap();
    assert_eq!(ready.app_env.as_deref(), Some("local"));
    let database = ready.database.expect("database");
    assert_eq!(database.driver, "sqlite");
    assert_eq!(database.name.as_deref(), Some("database.sqlite"));
    assert!(ready.testbench.is_none());
}

#[test]
fn plain_ready_has_no_app_info() {
    let Some(php) = php() else {
        return;
    };
    let (ready, _) = run_once(&php, &Config::default(), "1", TIMEOUT).unwrap();
    assert_eq!(
        (ready.app_env, ready.database, ready.testbench),
        (None, None, None)
    );
}

#[test]
fn testbench_ready_reports_package_providers() {
    let (Some(php), Some(project)) = (php(), testbench_fixture()) else {
        return;
    };
    let config = Config {
        project: Some(project.display().to_string()),
        ..Config::default()
    };
    let (ready, out) = run_once(&php, &config, "app('fixture.foo')", TIMEOUT).unwrap();
    assert_eq!(ready.driver, "testbench");
    assert_eq!(ready.framework.unwrap().name, "Laravel");
    assert_eq!(ready.app_env.as_deref(), Some("testing"));
    assert_eq!(ready.database.unwrap().driver, "sqlite");
    let testbench = ready.testbench.expect("testbench");
    assert!(!testbench.version.is_empty());
    assert!(
        testbench
            .providers
            .contains(&"Fixture\\FooServiceProvider".into()),
        "{:?}",
        testbench.providers
    );
    assert!(testbench.migrated.is_some());
    assert_eq!(string_value(out.result().unwrap()), "foo");
    assert!(out.queries().is_empty(), "{:?}", out.queries());
}

/// PHP standing in for the runner: ignores stdin, writes 64 KiB of stderr, then `stdout`.
fn fake_runner(php: &Path, stdout: &str, exit: u8) -> Worker {
    let mut command = std::process::Command::new(php);
    command.args([
        "-r",
        &format!("fwrite(STDERR, str_repeat('x', 65536)); fwrite(STDOUT, {stdout}); exit({exit});"),
    ]);
    Worker::spawn(command, &Config::default()).unwrap()
}

#[test]
fn boot_error_then_immediate_exit_is_always_a_boot_error() {
    let Some(php) = php() else {
        return;
    };
    let line = r#""\x1eTRS ".json_encode(['type' => 'error', 'phase' => 'boot', 'fatal' => false, 'exception' => ['class' => 'RuntimeException', 'message' => 'Project directory not found: x', 'code' => '0']])."\n""#;
    for i in 0..100 {
        let result = fake_runner(&php, line, 1).wait_ready(TIMEOUT);
        let Err(WorkerError::Boot(error)) = result else {
            panic!("iteration {i}: expected boot error, got {result:?}");
        };
        assert_eq!(error.exception.message, "Project directory not found: x");
    }
}

#[test]
fn silent_exit_while_booting_reports_status_and_all_stderr() {
    let Some(php) = php() else {
        return;
    };
    for i in 0..100 {
        let result = fake_runner(&php, "'partial'", 3).wait_ready(TIMEOUT);
        let Err(WorkerError::Exited {
            status,
            stderr,
            raw,
        }) = result
        else {
            panic!("iteration {i}: expected exit, got {result:?}");
        };
        assert!(status.contains('3'), "{status}");
        assert_eq!(stderr.len(), 65536, "iteration {i}");
        assert_eq!(raw, "partial");
    }
}

#[test]
fn loader_exits_70_when_stdin_closes_before_the_runner() {
    let Some(php) = php() else {
        return;
    };
    let output = std::process::Command::new(&php)
        .args(["-r", tinker_core::php::LOADER])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(NO_RUNNER_EXIT));
    assert!(output.stdout.is_empty());
}

#[test]
fn no_runner_exit_while_booting_is_a_clear_error() {
    let Some(php) = php() else {
        return;
    };
    let mut command = std::process::Command::new(&php);
    command.args(["-r", &format!("exit({NO_RUNNER_EXIT});")]);
    let result = Worker::spawn(command, &Config::default())
        .unwrap()
        .wait_ready(TIMEOUT);
    let Err(error @ WorkerError::NoRunner) = result else {
        panic!("expected no runner, got {result:?}");
    };
    assert!(error.to_string().contains("no runner on stdin"), "{error}");
}
