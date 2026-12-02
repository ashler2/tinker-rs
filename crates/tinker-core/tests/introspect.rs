//! The introspection worker against real PHP (Herd, or `TINKER_PHP`) and the Laravel fixture
//! (`TINKER_FIXTURE`, else `target/fixtures/laravel`). Skips when either is missing.
//!
//! `cargo test -p tinker-core --test introspect -- --nocapture measure` prints latencies.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};
use tinker_core::introspect::{IntrospectError, Members};
use tinker_core::protocol::MemberKind;
use tinker_core::runtime::{Runtime, RuntimeOptions, Session, TargetSpec};
use tinker_core::storage::{Settings, Storage};

fn php() -> Option<PathBuf> {
    let php = std::env::var_os("TINKER_PHP")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_default()
                .join("Library/Application Support/Herd/bin/php")
        });
    if php.is_file() {
        Some(php)
    } else {
        eprintln!("skipping: no PHP at {} (set TINKER_PHP)", php.display());
        None
    }
}

fn fixture() -> Option<PathBuf> {
    let dir = std::env::var_os("TINKER_FIXTURE").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/laravel"),
        PathBuf::from,
    );
    if dir.join("artisan").exists() {
        Some(dir)
    } else {
        eprintln!("skipping: Laravel fixture missing, run scripts/make-laravel-fixture.sh");
        None
    }
}

struct Env {
    dir: tempfile::TempDir,
    runtime: Runtime,
    php: String,
}

fn env_with(options: RuntimeOptions) -> Option<Env> {
    let php = php()?;
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_options(
        Storage::at(dir.path().join("storage")),
        RuntimeOptions {
            prewarm: false,
            debounce: Duration::from_millis(100),
            ..options
        },
    );
    Some(Env {
        dir,
        runtime,
        php: php.to_string_lossy().into_owned(),
    })
}

fn env() -> Option<Env> {
    env_with(RuntimeOptions::default())
}

impl Env {
    fn open(&self, project: Option<&Path>) -> Session {
        let mut spec = match project {
            Some(p) => TargetSpec::local(p),
            None => TargetSpec::sandbox(),
        };
        spec.php = Some(self.php.clone());
        self.runtime.open(spec).unwrap()
    }

    /// A Composer-style project whose autoloader loads `src/<Class>.php`.
    fn project(&self, files: &[(&str, &str)]) -> PathBuf {
        let root = self.dir.path().join("project");
        std::fs::create_dir_all(root.join("vendor")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("vendor/autoload.php"),
            "<?php spl_autoload_register(fn ($c) => is_file($f = __DIR__.'/../src/'.$c.'.php') ? require $f : null);",
        )
        .unwrap();
        for (name, body) in files {
            std::fs::write(root.join("src").join(name), body).unwrap();
        }
        root
    }
}

fn names(members: &Members, kind: MemberKind) -> Vec<&str> {
    members
        .items
        .iter()
        .filter(|m| m.kind == kind)
        .map(|m| m.name.as_str())
        .collect()
}

fn find<'a>(members: &'a Members, name: &str) -> &'a tinker_core::protocol::Member {
    members
        .items
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("{name} missing from {:?}", members.items))
}

#[test]
fn plain_php_classes_are_reflected() {
    let Some(env) = env() else { return };
    let session = env.open(None);
    let intro = session.introspector().unwrap();

    let statics = intro.members("DateTime", true, None).unwrap();
    assert_eq!(statics.class, "DateTime");
    let create = find(&statics, "createFromFormat");
    assert_eq!(create.kind, MemberKind::Method);
    assert!(create.is_static);
    assert!(
        create
            .detail
            .as_deref()
            .unwrap()
            .starts_with("(string $format"),
        "{create:?}"
    );
    assert!(names(&statics, MemberKind::Constant).contains(&"ATOM"));
    assert!(!names(&statics, MemberKind::Method).contains(&"format"));

    let instance = intro.members("\\DateTime", false, None).unwrap();
    assert!(names(&instance, MemberKind::Method).contains(&"format"));
    assert!(names(&instance, MemberKind::Constant).is_empty());
    assert!(!names(&instance, MemberKind::Method).contains(&"__construct"));

    match intro.members("NoSuchClass", true, None) {
        Err(IntrospectError::Php(message)) => assert!(message.contains("NoSuchClass")),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        intro.resolve("datetime").unwrap().as_deref(),
        Some("DateTime")
    );
    assert_eq!(intro.resolve("Nope").unwrap(), None);
    assert_eq!(intro.processes_spawned(), 1);
}

#[test]
fn docblocks_and_properties_are_reported() {
    let Some(env) = env() else { return };
    let root = env.project(&[(
        "Box.php",
        "<?php class Box {\n  /** Number of items.\n   * @var int */\n  public int $count = 0;\n  public static $made;\n  const SIZE = 3;\n  /**\n   * Adds one item.\n   *\n   * More text.\n   */\n  public function add(int $n = 1): static { return $this; }\n  private function hidden() {}\n}",
    )]);
    let session = env.open(Some(&root));
    let intro = session.introspector().unwrap();
    let members = intro.members("Box", false, None).unwrap();
    let add = find(&members, "add");
    assert_eq!(add.detail.as_deref(), Some("(int $n = 1): static"));
    assert_eq!(add.doc.as_deref(), Some("Adds one item."));
    assert_eq!(add.description.as_deref(), Some("More text."));
    let count = find(&members, "count");
    assert_eq!(count.kind, MemberKind::Property);
    assert_eq!(count.detail.as_deref(), Some("int"));
    assert_eq!(count.doc.as_deref(), Some("Number of items."));
    assert!(members.items.iter().all(|m| m.name != "hidden"));

    let statics = intro.members("Box", true, None).unwrap();
    assert_eq!(find(&statics, "SIZE").detail.as_deref(), Some("3"));
    assert_eq!(find(&statics, "$made").kind, MemberKind::Property);
}

#[test]
fn class_docs_give_kind_and_docblock() {
    let Some(env) = env() else { return };
    let root = env.project(&[(
        "Crate.php",
        "<?php\n/**\n * Holds boxes.\n *\n * Stacks up to\n * ten high.\n *\n * Ignored.\n * @see Box\n */\nfinal class Crate {}",
    )]);
    let session = env.open(Some(&root));
    let intro = session.introspector().unwrap();
    assert_eq!(intro.cached_class_doc("Crate"), None);
    let doc = intro.class_doc("Crate").unwrap();
    assert_eq!(doc.class, "Crate");
    assert_eq!(doc.kind, "final class");
    assert_eq!(doc.doc.as_deref(), Some("Holds boxes."));
    assert_eq!(doc.description.as_deref(), Some("Stacks up to ten high."));
    assert_eq!(intro.cached_class_doc("\\Crate"), Some(doc));
    assert_eq!(intro.class_doc("Countable").unwrap().kind, "interface");
    assert!(matches!(
        intro.class_doc("Nope"),
        Err(IntrospectError::Php(_))
    ));
}

#[test]
fn laravel_models_offer_columns_builder_methods_and_scopes() {
    let (Some(env), Some(fixture)) = (env(), fixture()) else {
        return;
    };
    let session = env.open(Some(&fixture));
    let intro = session.introspector().unwrap();

    let user = intro.members("User", false, None).unwrap();
    assert_eq!(user.class, "App\\Models\\User");
    let email = find(&user, "email");
    assert_eq!(email.kind, MemberKind::Column);
    assert!(
        email.detail.as_deref().unwrap().contains("varchar"),
        "{email:?}"
    );
    assert!(
        find(&user, "email_verified_at")
            .detail
            .as_deref()
            .unwrap()
            .ends_with("as datetime")
    );
    assert!(names(&user, MemberKind::Method).contains(&"save"));

    let statics = intro.members("User", true, None).unwrap();
    for name in ["where", "find", "query", "create", "firstOrFail", "whereIn"] {
        let member = find(&statics, name);
        assert!(member.is_static, "{member:?}");
    }

    let builder = intro
        .members(
            "Illuminate\\Database\\Eloquent\\Builder",
            false,
            Some("App\\Models\\User"),
        )
        .unwrap();
    for name in ["where", "get", "first", "orderBy", "paginate"] {
        find(&builder, name);
    }

    let db = intro.members("DB", true, None).unwrap();
    for name in ["table", "select", "transaction"] {
        assert!(find(&db, name).is_static);
    }
    assert_eq!(
        intro.resolve("User").unwrap().as_deref(),
        Some("App\\Models\\User")
    );
}

#[test]
fn model_relations_scopes_and_accessors_are_found() {
    let Some(env) = env() else { return };
    let Some(fixture) = fixture() else { return };
    // A model defined outside the fixture, loaded through the fixture's framework.
    let root = env.project(&[(
        "Post.php",
        "<?php\nuse Illuminate\\Database\\Eloquent\\Model;\nuse Illuminate\\Database\\Eloquent\\Builder;\nuse Illuminate\\Database\\Eloquent\\Casts\\Attribute;\nuse Illuminate\\Database\\Eloquent\\Relations\\BelongsTo;\nclass Post extends Model {\n  public function author(): BelongsTo { return $this->belongsTo(\\App\\Models\\User::class); }\n  public function comments() { return $this->hasMany(Post::class); }\n  public function scopePublished(Builder $query, bool $yes = true): void {}\n  #[\\Illuminate\\Database\\Eloquent\\Attributes\\Scope]\n  protected function recent(Builder $query): void {}\n  public function getTitleUpperAttribute() { return ''; }\n  protected function slug(): Attribute { return Attribute::get(fn () => ''); }\n}",
    )]);
    std::fs::write(
        root.join("vendor/autoload.php"),
        format!(
            "<?php require '{}/vendor/autoload.php'; spl_autoload_register(fn ($c) => is_file($f = __DIR__.'/../src/'.$c.'.php') ? require $f : null);",
            fixture.display()
        ),
    )
    .unwrap();
    let session = env.open(Some(&root));
    let intro = session.introspector().unwrap();

    let post = intro.members("Post", false, None).unwrap();
    assert_eq!(find(&post, "author").kind, MemberKind::Relation);
    assert_eq!(find(&post, "author").detail.as_deref(), Some("BelongsTo"));
    assert_eq!(find(&post, "comments").detail.as_deref(), Some("HasMany"));
    assert_eq!(find(&post, "title_upper").kind, MemberKind::Property);
    assert_eq!(find(&post, "slug").kind, MemberKind::Property);

    let statics = intro.members("Post", true, None).unwrap();
    let published = find(&statics, "published");
    assert_eq!(published.kind, MemberKind::Scope);
    assert_eq!(
        published.detail.as_deref(),
        Some("(bool $yes = true): void")
    );
    assert_eq!(find(&statics, "recent").kind, MemberKind::Scope);

    let builder = intro
        .members(
            "Illuminate\\Database\\Eloquent\\Builder",
            false,
            Some("Post"),
        )
        .unwrap();
    assert_eq!(find(&builder, "published").kind, MemberKind::Scope);
}

#[test]
fn starts_lazily_caches_and_restarts_on_file_change() {
    let Some(env) = env() else { return };
    let root = env.project(&[("Foo.php", "<?php class Foo { public function a() {} }")]);
    let session = env.open(Some(&root));
    let intro = session.introspector().unwrap().clone();
    assert!(!intro.is_running());
    assert_eq!(intro.processes_spawned(), 0);
    assert_eq!(intro.cached_members("Foo", false, None), None);

    let first = intro.members("Foo", false, None).unwrap();
    assert_eq!(names(&first, MemberKind::Method), ["a"]);
    assert!(intro.is_running());
    assert_eq!(
        intro.cached_members("Foo", false, None),
        Some(first.clone())
    );
    assert_eq!(intro.members("Foo", false, None).unwrap(), first);
    assert_eq!(intro.processes_spawned(), 1);

    std::fs::write(
        root.join("src/Foo.php"),
        "<?php class Foo { public function a() {} public function b() {} }",
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while intro.processes_spawned() < 2 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(intro.processes_spawned(), 2, "restarted after the change");
    assert_eq!(intro.cached_members("Foo", false, None), None);
    let after = intro.members("Foo", false, None).unwrap();
    assert_eq!(names(&after, MemberKind::Method), ["a", "b"]);
}

#[test]
fn a_slow_reply_times_out_and_the_next_request_restarts() {
    let Some(env) = env_with(RuntimeOptions {
        introspect_timeout: Duration::from_millis(300),
        watch: false,
        ..RuntimeOptions::default()
    }) else {
        return;
    };
    let root = env.project(&[
        ("Slow.php", "<?php sleep(5); class Slow {}"),
        ("Fast.php", "<?php class Fast { public function go() {} }"),
    ]);
    let session = env.open(Some(&root));
    let intro = session.introspector().unwrap();
    intro.members("Fast", false, None).unwrap();
    let started = Instant::now();
    assert_eq!(
        intro.members("Slow", true, None),
        Err(IntrospectError::Timeout)
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!intro.is_running());
    // Cached answers survive; new questions boot a fresh process.
    intro.members("Fast", false, None).unwrap();
    assert_eq!(intro.processes_spawned(), 1);
    intro.members("Fast", true, None).unwrap();
    assert_eq!(intro.processes_spawned(), 2);
}

#[test]
fn a_fatal_error_is_reported_and_the_worker_recovers() {
    let Some(env) = env() else { return };
    let root = env.project(&[
        ("Broken.php", "<?php class Broken extends NoParent {}"),
        ("Fine.php", "<?php class Fine { public function ok() {} }"),
    ]);
    let session = env.open(Some(&root));
    let intro = session.introspector().unwrap();
    match intro.members("Broken", true, None) {
        Err(IntrospectError::Php(message)) => assert!(message.contains("NoParent"), "{message}"),
        other => panic!("{other:?}"),
    }
    let fine = intro.members("Fine", false, None).unwrap();
    assert_eq!(names(&fine, MemberKind::Method), ["ok"]);
}

#[test]
fn the_setting_turns_introspection_off() {
    let Some(env) = env() else { return };
    env.runtime
        .storage()
        .save_settings(&Settings {
            introspection: false,
            ..Settings::default()
        })
        .unwrap();
    let session = env.open(None);
    assert!(session.introspector().is_none());
    session.set_introspection(true);
    assert!(session.introspector().is_some());
    session.set_introspection(false);
    assert!(session.introspector().is_none());
}

#[test]
fn measure_member_latency() {
    let (Some(env), Some(fixture)) = (env(), fixture()) else {
        return;
    };
    let session = env.open(Some(&fixture));
    let intro = session.introspector().unwrap();
    let started = Instant::now();
    intro.members("User", true, None).unwrap();
    let first = started.elapsed();
    let started = Instant::now();
    intro.members("User", false, None).unwrap();
    let warm = started.elapsed();
    let started = Instant::now();
    intro.members("User", true, None).unwrap();
    let cached = started.elapsed();
    eprintln!("introspection: first (incl. boot) {first:?}, warm {warm:?}, cached {cached:?}");
}
