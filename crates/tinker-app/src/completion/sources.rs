//! Where candidates come from: keywords, the PHP binary's built-ins (cached on disk), Laravel
//! helpers and facades, Composer's classmap, root PSR-4 folders and snippets.

use super::context::strip_placeholders;
use super::{Index, Item, Kind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime};
use tinker_core::snippets::Snippet;

const KEYWORDS: &[&str] = &[
    "abstract",
    "and",
    "array",
    "as",
    "bool",
    "break",
    "callable",
    "case",
    "catch",
    "class",
    "clone",
    "const",
    "continue",
    "declare",
    "default",
    "die",
    "do",
    "echo",
    "else",
    "elseif",
    "empty",
    "enum",
    "exit",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "fn",
    "for",
    "foreach",
    "function",
    "global",
    "if",
    "implements",
    "include",
    "include_once",
    "instanceof",
    "insteadof",
    "int",
    "interface",
    "isset",
    "iterable",
    "list",
    "match",
    "mixed",
    "namespace",
    "never",
    "new",
    "null",
    "object",
    "or",
    "parent",
    "print",
    "private",
    "protected",
    "public",
    "readonly",
    "require",
    "require_once",
    "return",
    "self",
    "static",
    "string",
    "switch",
    "throw",
    "trait",
    "true",
    "try",
    "unset",
    "use",
    "var",
    "void",
    "while",
    "xor",
    "yield",
];

/// Lower sorts first among equally good matches.
mod priority {
    pub const KEYWORD: u8 = 1;
    pub const PROJECT_CLASS: u8 = 2;
    pub const FUNCTION: u8 = 3;
    pub const SNIPPET: u8 = 3;
    pub const CONSTANT: u8 = 4;
    pub const VENDOR_CLASS: u8 = 5;
}

pub fn keywords() -> Vec<Item> {
    KEYWORDS
        .iter()
        .map(|k| Item::new(Kind::Keyword, *k, priority::KEYWORD).detail("keyword"))
        .collect()
}

/// Functions (`name`, `(params): type`) and constants (`name`, extension) of one PHP binary.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Builtins {
    pub functions: Vec<(String, String)>,
    pub constants: Vec<(String, String)>,
}

const BUILTINS_SCRIPT: &str = r#"$f = [];
foreach (get_defined_functions()['internal'] as $n) {
    $r = new ReflectionFunction($n);
    $p = [];
    foreach ($r->getParameters() as $a) {
        $s = ($a->hasType() ? $a->getType().' ' : '').($a->isVariadic() ? '...' : '').($a->isPassedByReference() ? '&' : '').'$'.$a->getName();
        $p[] = $a->isOptional() && ! $a->isVariadic() ? $s.' = …' : $s;
    }
    $f[] = [$n, '('.implode(', ', $p).')'.($r->hasReturnType() ? ': '.$r->getReturnType() : '')];
}
$c = [];
foreach (get_defined_constants(true) as $group => $names) {
    if ($group !== 'user') {
        foreach (array_keys($names) as $n) {
            $c[] = [$n, $group];
        }
    }
}
echo json_encode(['functions' => $f, 'constants' => $c]);"#;

impl Builtins {
    /// Asks `php` for its functions and constants (one process, ~200 ms).
    pub fn query(php: &Path) -> Result<Self, String> {
        let output = std::process::Command::new(php)
            .args(["-d", "display_errors=stderr", "-r", BUILTINS_SCRIPT])
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())
    }

    /// From the disk cache for this binary (keyed by path, size and mtime), else [`Self::query`].
    pub fn load(php: &Path, cache_dir: &Path) -> Result<Arc<Self>, String> {
        static MEMORY: OnceLock<Mutex<HashMap<PathBuf, Arc<Builtins>>>> = OnceLock::new();
        let file = cache_file(php, cache_dir);
        let memory = MEMORY.get_or_init(Mutex::default);
        if let Some(found) = memory.lock().unwrap().get(&file) {
            return Ok(found.clone());
        }
        let builtins = match std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Builtins>(&bytes).ok())
        {
            Some(cached) => cached,
            None => {
                let fresh = Self::query(php)?;
                if let Ok(json) = serde_json::to_vec(&fresh) {
                    let _ = std::fs::create_dir_all(cache_dir);
                    let _ = tinker_core::storage::write_atomic(&file, &json);
                }
                fresh
            }
        };
        let builtins = Arc::new(builtins);
        memory.lock().unwrap().insert(file, builtins.clone());
        Ok(builtins)
    }

    pub fn items(&self) -> Vec<Item> {
        let functions = self.functions.iter().map(|(name, signature)| {
            Item::new(Kind::Function, name, priority::FUNCTION).detail(format!("{name}{signature}"))
        });
        let constants = self.constants.iter().map(|(name, group)| {
            Item::new(Kind::Constant, name, priority::CONSTANT).detail(format!("{group} constant"))
        });
        functions
            .filter(|f| !KEYWORDS.contains(&f.label.as_str()))
            .chain(constants)
            .collect()
    }
}

fn cache_file(php: &Path, cache_dir: &Path) -> PathBuf {
    let php = php.canonicalize().unwrap_or_else(|_| php.to_owned());
    let meta = std::fs::metadata(&php).ok();
    let modified = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let key = format!(
        "{}|{}|{modified}",
        php.display(),
        meta.map_or(0, |m| m.len())
    );
    cache_dir.join(format!("php-builtins-{:016x}.json", fnv1a(key.as_bytes())))
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    })
}

/// A function declared in a Laravel `helpers.php`.
#[derive(Debug, Clone, PartialEq)]
pub struct Helper {
    pub name: String,
    /// `name(params): type`.
    pub signature: String,
    /// First paragraph of its docblock.
    pub doc: Option<String>,
}

/// The functions declared in a Laravel `helpers.php`.
pub fn helper_functions(source: &str) -> Vec<Helper> {
    let mut out = Vec::new();
    let mut doc: Option<Vec<&str>> = None;
    let mut in_doc = false;
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("/**") {
            in_doc = true;
            doc = Some(Vec::new());
        }
        if in_doc {
            doc.get_or_insert_default().push(trimmed);
            in_doc = !trimmed.ends_with("*/");
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("function ") else {
            if !trimmed.is_empty() {
                doc = None;
            }
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() && rest[name.len()..].starts_with('(') {
            out.push(Helper {
                name,
                signature: rest.trim_end_matches('{').trim_end().to_owned(),
                doc: doc.take().and_then(|lines| docblock_summary(&lines)),
            });
        }
    }
    out
}

/// The first paragraph of a docblock's lines, before any tag.
fn docblock_summary(lines: &[&str]) -> Option<String> {
    let mut summary: Vec<&str> = Vec::new();
    for line in lines {
        let text = line
            .trim_start_matches("/**")
            .trim_end_matches("*/")
            .trim()
            .trim_start_matches('*')
            .trim();
        if text.starts_with('@') || (text.is_empty() && !summary.is_empty()) {
            break;
        }
        if !text.is_empty() {
            summary.push(text);
        }
    }
    (!summary.is_empty()).then(|| summary.join(" "))
}

/// `'Alias' => Some\Class::class` pairs in PHP source, resolving short names through its `use`
/// imports and `namespace`.
pub fn class_aliases(source: &str) -> Vec<(String, String)> {
    let mut namespace = String::new();
    let mut imports = HashMap::new();
    let mut out = Vec::new();
    for line in source.lines() {
        let line = line.trim();
        if let Some(ns) = line.strip_prefix("namespace ") {
            namespace = ns.trim_end_matches(';').trim().to_owned();
        } else if let Some(import) = line.strip_prefix("use ")
            && let Some(import) = import.strip_suffix(';')
        {
            let short = import.rsplit('\\').next().unwrap_or(import);
            imports.insert(short.to_owned(), import.to_owned());
        } else if let Some(rest) = line.strip_prefix('\'')
            && let Some((alias, target)) = rest.split_once("' => ")
            && let Some(class) = target.trim_end_matches(',').strip_suffix("::class")
        {
            let class = class.trim_start_matches('\\');
            let fqcn = if class.contains('\\') {
                class.to_owned()
            } else if let Some(full) = imports.get(class) {
                full.clone()
            } else if namespace.is_empty() {
                class.to_owned()
            } else {
                format!("{namespace}\\{class}")
            };
            out.push((alias.to_owned(), fqcn));
        }
    }
    out
}

/// Laravel's helpers and facade aliases, when `project` has the framework installed.
pub fn laravel(project: &Path) -> Vec<Item> {
    let illuminate = project.join("vendor/laravel/framework/src/Illuminate");
    let Ok(dirs) = std::fs::read_dir(&illuminate) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut dirs: Vec<PathBuf> = dirs.filter_map(|d| Some(d.ok()?.path())).collect();
    dirs.sort();
    for dir in dirs {
        if let Ok(source) = std::fs::read_to_string(dir.join("helpers.php")) {
            for helper in helper_functions(&source) {
                let mut item = Item::new(Kind::Function, helper.name, priority::FUNCTION)
                    .detail(format!("{} · Laravel", helper.signature));
                item.doc = helper.doc;
                items.push(item);
            }
        }
    }
    let mut aliases = Vec::new();
    for source in [
        illuminate.join("Support/Facades/Facade.php"),
        project.join("config/app.php"),
    ] {
        if let Ok(text) = std::fs::read_to_string(source) {
            aliases.extend(class_aliases(&text));
        }
    }
    for (alias, fqcn) in aliases {
        items.push(Item::class_named(&alias, &fqcn, priority::PROJECT_CLASS));
    }
    items
}

/// Classes in `vendor/composer/autoload_classmap.php`, with whether each lives in the project
/// (`$baseDir`) rather than `vendor`.
pub fn classmap(source: &str) -> Vec<(String, bool)> {
    source
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix('\'')?;
            let (class, path) = rest.split_once("' => ")?;
            Some((class.replace("\\\\", "\\"), path.starts_with("$baseDir")))
        })
        .collect()
}

/// Root `autoload.psr-4` prefixes and folders from `composer.json`.
pub fn psr4_roots(composer_json: &str) -> Vec<(String, String)> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(composer_json) else {
        return Vec::new();
    };
    let Some(map) = json["autoload"]["psr-4"].as_object() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (prefix, dirs) in map {
        let dirs = match dirs {
            serde_json::Value::String(dir) => vec![dir.clone()],
            serde_json::Value::Array(list) => list
                .iter()
                .filter_map(|d| d.as_str().map(String::from))
                .collect(),
            _ => Vec::new(),
        };
        for dir in dirs {
            out.push((prefix.clone(), dir));
        }
    }
    out
}

const MAX_SCANNED_FILES: usize = 20_000;

/// Class names for the `*.php` files under a PSR-4 folder (files starting with a capital).
pub fn scan_psr4(prefix: &str, dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_owned(), prefix.trim_end_matches('\\').to_owned())];
    let mut seen = 0;
    while let Some((dir, namespace)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_SCANNED_FILES {
                return out;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let join = |part: &str| {
                if namespace.is_empty() {
                    part.to_owned()
                } else {
                    format!("{namespace}\\{part}")
                }
            };
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    stack.push((path, join(&name)));
                }
            } else if let Some(stem) = name.strip_suffix(".php")
                && stem.starts_with(|c: char| c.is_ascii_uppercase())
                && stem.chars().all(|c| c.is_alphanumeric() || c == '_')
            {
                out.push(join(stem));
            }
        }
    }
    out
}

/// Project and vendor classes: the classmap plus a scan of the root PSR-4 folders.
pub fn classes(project: &Path) -> Vec<Item> {
    let mut items = Vec::new();
    if let Ok(composer) = std::fs::read_to_string(project.join("composer.json")) {
        for (prefix, dir) in psr4_roots(&composer) {
            for class in scan_psr4(&prefix, &project.join(dir)) {
                items.push(Item::class(&class, priority::PROJECT_CLASS));
            }
        }
    }
    if let Ok(source) =
        std::fs::read_to_string(project.join("vendor/composer/autoload_classmap.php"))
    {
        for (class, local) in classmap(&source) {
            let priority = if local {
                priority::PROJECT_CLASS
            } else {
                priority::VENDOR_CLASS
            };
            items.push(Item::class(&class, priority));
        }
    }
    items
}

pub fn snippets(snippets: &[Snippet]) -> Vec<Item> {
    snippets
        .iter()
        .map(|s| {
            let code = s.code.trim_start();
            let code = code.strip_prefix("<?php").unwrap_or(code).trim();
            let mut item = Item::new(Kind::Snippet, &s.label, priority::SNIPPET)
                .insert(strip_placeholders(code));
            item.detail = Some(s.description.clone().unwrap_or_else(|| "snippet".into()));
            item
        })
        .collect()
}

/// What a tab's index is built from.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    pub project: Option<PathBuf>,
    pub php: Option<PathBuf>,
    pub cache_dir: PathBuf,
    pub snippets: Vec<Snippet>,
}

/// Builds the full index (blocking: reads files and may run PHP once per binary).
pub fn build(inputs: &Inputs) -> Index {
    let started = Instant::now();
    let mut items = keywords();
    items.extend(snippets(&inputs.snippets));
    if let Some(project) = &inputs.project {
        items.extend(laravel(project));
        items.extend(classes(project));
    }
    if let Some(php) = &inputs.php {
        match Builtins::load(php, &inputs.cache_dir) {
            Ok(builtins) => items.extend(builtins.items()),
            Err(error) => eprintln!("tinker-rs: no PHP built-ins for completion: {error}"),
        }
    }
    let index = Index::new(items);
    if crate::app::timing_enabled() {
        eprintln!(
            "[timing] completion index: {} items in {:?}",
            index.len(),
            started.elapsed()
        );
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_classmap() {
        let source = r#"<?php
return array(
    'App\\Models\\User' => $baseDir . '/app/Models/User.php',
    'Brick\\Math\\BigDecimal' => $vendorDir . '/brick/math/src/BigDecimal.php',
);"#;
        assert_eq!(
            classmap(source),
            [
                ("App\\Models\\User".to_owned(), true),
                ("Brick\\Math\\BigDecimal".to_owned(), false)
            ]
        );
    }

    #[test]
    fn reads_psr4_roots_and_scans_them() {
        let roots = psr4_roots(
            r#"{"autoload": {"psr-4": {"App\\": "app/", "Lib\\": ["src/", "lib/"]}},
                "autoload-dev": {"psr-4": {"Tests\\": "tests/"}}}"#,
        );
        assert_eq!(
            roots,
            [
                ("App\\".to_owned(), "app/".to_owned()),
                ("Lib\\".to_owned(), "src/".to_owned()),
                ("Lib\\".to_owned(), "lib/".to_owned()),
            ]
        );

        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        std::fs::create_dir_all(app.join("Models/Concerns")).unwrap();
        std::fs::create_dir_all(app.join("views")).unwrap();
        for file in [
            "Models/User.php",
            "Models/Concerns/HasName.php",
            "views/Hidden.php",
            "helpers.php",
            "Models/readme.md",
        ] {
            std::fs::write(app.join(file), "<?php").unwrap();
        }
        let mut found = scan_psr4("App\\", &app);
        found.sort();
        assert_eq!(
            found,
            ["App\\Models\\Concerns\\HasName", "App\\Models\\User"]
        );
    }

    #[test]
    fn extracts_helpers_and_aliases() {
        let helpers = "if (! function_exists('collect')) {\n    /**\n     * Create a collection\n     * from the value.\n     *\n     * More.\n     * @param  mixed  $value\n     */\n    function collect($value = []): Collection\n    {\n    }\n}\nif (! function_exists('e')) {\n    function e($value)\n";
        assert_eq!(
            helper_functions(helpers),
            [
                Helper {
                    name: "collect".into(),
                    signature: "collect($value = []): Collection".into(),
                    doc: Some("Create a collection from the value.".into()),
                },
                Helper {
                    name: "e".into(),
                    signature: "e($value)".into(),
                    doc: None,
                },
            ]
        );
        assert_eq!(
            docblock_summary(&["/** One line. */"]).as_deref(),
            Some("One line.")
        );
        let facade = "<?php\nnamespace Illuminate\\Support\\Facades;\nuse Illuminate\\Support\\Str;\n\
            return [\n    'Str' => Str::class,\n    'DB' => DB::class,\n    'Mine' => \\App\\Mine::class,\n];";
        assert_eq!(
            class_aliases(facade),
            [
                ("Str".to_owned(), "Illuminate\\Support\\Str".to_owned()),
                (
                    "DB".to_owned(),
                    "Illuminate\\Support\\Facades\\DB".to_owned()
                ),
                ("Mine".to_owned(), "App\\Mine".to_owned()),
            ]
        );
    }

    #[test]
    fn snippet_bodies_lose_the_open_tag_and_placeholders() {
        let snippet = tinker_core::snippets::parse(
            "latest",
            "<?php\n/**\n * @label Latest users\n */\nUser::latest()->take(${1:5})->get();\n",
            PathBuf::from("latest.php"),
            tinker_core::snippets::SnippetScope::Global,
        );
        let items = snippets(&[snippet]);
        assert_eq!(items[0].label, "Latest users");
        assert_eq!(items[0].insert_text(), "User::latest()->take(5)->get();");
    }

    fn php() -> Option<PathBuf> {
        tinker_core::detect::PhpDetector::new()
            .detect(None)
            .map(|p| p.path)
    }

    #[test]
    fn builtins_come_from_php_and_are_cached_on_disk() {
        let Some(php) = php() else {
            eprintln!("skipping: no PHP found");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let started = Instant::now();
        let builtins = Builtins::load(&php, dir.path()).unwrap();
        eprintln!(
            "builtins: {} functions, {} constants in {:?}",
            builtins.functions.len(),
            builtins.constants.len(),
            started.elapsed()
        );
        assert!(builtins.functions.iter().any(|(n, _)| n == "array_map"));
        assert!(builtins.constants.iter().any(|(n, _)| n == "PHP_EOL"));
        let file = cache_file(&php, dir.path());
        assert!(file.exists());

        let fake = Builtins {
            functions: vec![("cached_fn".into(), "()".into())],
            constants: Vec::new(),
        };
        let other = tempfile::tempdir().unwrap();
        std::fs::write(
            cache_file(&php, other.path()),
            serde_json::to_vec(&fake).unwrap(),
        )
        .unwrap();
        assert_eq!(*Builtins::load(&php, other.path()).unwrap(), fake);
        let items = fake.items();
        assert_eq!(items[0].detail.as_deref(), Some("cached_fn()"));
    }

    #[test]
    fn keywords_are_not_repeated_as_functions() {
        let builtins = Builtins {
            functions: vec![("exit".into(), "()".into()), ("strlen".into(), "()".into())],
            constants: vec![("E_ALL".into(), "Core".into())],
        };
        let labels: Vec<_> = builtins.items().into_iter().map(|i| i.label).collect();
        assert_eq!(labels, ["strlen", "E_ALL"]);
    }

    #[test]
    fn indexes_the_laravel_fixture_quickly() {
        let Some(project) = crate::completion::laravel_fixture() else {
            return;
        };
        let cache = tempfile::tempdir().unwrap();
        let inputs = Inputs {
            project: Some(project),
            php: php(),
            cache_dir: cache.path().to_owned(),
            snippets: Vec::new(),
        };
        let cold = Instant::now();
        build(&inputs);
        let cold = cold.elapsed();
        let warm = Instant::now();
        let index = build(&inputs);
        let warm = warm.elapsed();
        eprintln!(
            "fixture index: {} items, cold {cold:?}, warm {warm:?}",
            index.len()
        );

        let found = crate::completion::complete(&index, "Use", 3, false).unwrap();
        assert_eq!(found.items[0].label, "User");
        assert_eq!(found.items[0].detail.as_deref(), Some("App\\Models\\User"));
        let labels = |q: &str| -> Vec<String> {
            crate::completion::complete(&index, q, q.len(), false)
                .map(|c| c.items.into_iter().map(|i| i.label).collect())
                .unwrap_or_default()
        };
        assert!(labels("coll").contains(&"collect".to_owned()));
        assert!(labels("DB").contains(&"DB".to_owned()));
        assert!(labels("Str").contains(&"Str".to_owned()));

        let mut worst = std::time::Duration::ZERO;
        let mut total = std::time::Duration::ZERO;
        let queries = [
            "ar",
            "arr",
            "array_m",
            "Us",
            "Use",
            "Coll",
            "coll",
            "str",
            "xyzq",
            "qz",
            "App\\",
            "App\\Mo",
            "\\Illuminate\\Sup",
            "cfg",
            "abc",
            "zz",
        ];
        let text = "<?php\n$users = App\\Models\\User::all();\n".repeat(20);
        for q in queries {
            let code = format!("{text}{q}");
            let started = Instant::now();
            crate::completion::complete(&index, &code, code.len(), false);
            let took = started.elapsed();
            worst = worst.max(took);
            total += took;
        }
        eprintln!(
            "per keystroke: mean {:?}, worst {worst:?}",
            total / queries.len() as u32
        );
    }
}
