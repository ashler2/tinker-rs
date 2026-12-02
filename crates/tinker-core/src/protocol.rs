//! Wire protocol between core and the PHP runner. Mirrors `php/PROTOCOL.md`.
//!
//! Core writes length-prefixed frames to PHP's stdin; PHP writes one JSON event per stdout line,
//! each prefixed with [`MARKER`]. Lines without the marker are stray output.

use serde::{Deserialize, Serialize};

/// Prefix on every event line PHP writes (ASCII record separator + `TRS `).
pub const MARKER: &str = "\x1eTRS ";

pub fn frame(body: &[u8]) -> Vec<u8> {
    let mut out = format!("{}\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Event(Box<Event>),
    /// Output that bypassed capture (e.g. `fwrite(STDOUT)`), without the trailing newline.
    Raw(String),
    /// A marked line that didn't parse; kept so callers can report it.
    Invalid {
        line: String,
        error: String,
    },
}

pub fn parse_line(line: &str) -> Line {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    match line.strip_prefix(MARKER) {
        None => Line::Raw(line.to_owned()),
        Some(json) => match serde_json::from_str(json) {
            Ok(event) => Line::Event(Box::new(event)),
            Err(error) => Line::Invalid {
                line: line.to_owned(),
                error: error.to_string(),
            },
        },
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Config(Config),
    Run {
        code: String,
    },
    /// Sent instead of `run`: the process stays in introspection mode and answers each one.
    Introspect(Introspect),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Introspect {
    pub id: u64,
    pub op: IntrospectOp,
    pub class: String,
    #[serde(rename = "static", default)]
    pub is_static: bool,
    /// For a `members` request on an Eloquent builder: the model whose scopes to add.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntrospectOp {
    /// Methods, properties and constants (plus columns, relations and scopes for models).
    Members,
    /// A short class name to its fully qualified name.
    Resolve,
    /// A class's kind and docblock.
    ClassDoc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntrospectResult {
    pub id: u64,
    /// Resolved class name (`null` when `resolve` finds nothing).
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub items: Vec<Member>,
    /// `class_doc`: `class`, `interface`, `trait`, `enum`, ...
    #[serde(default)]
    pub kind: Option<String>,
    /// `class_doc`: first paragraph of the class docblock.
    #[serde(default)]
    pub doc: Option<String>,
    /// `class_doc`: the docblock's next paragraph.
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    pub kind: MemberKind,
    /// Signature, column type or relation class.
    #[serde(default)]
    pub detail: Option<String>,
    /// First paragraph of the docblock.
    #[serde(default)]
    pub doc: Option<String>,
    /// The docblock's next paragraph (methods only, shortened).
    #[serde(default)]
    pub description: Option<String>,
    #[serde(rename = "static", default)]
    pub is_static: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberKind {
    Method,
    Property,
    Constant,
    Column,
    Relation,
    Scope,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Project root on the target machine; `None` runs plain PHP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Force a driver (`laravel`, `testbench`, `composer`, `bare`) instead of detecting one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    #[serde(default)]
    pub limits: Limits,
}

/// Serialiser limits. Anything cut short is flagged `truncated`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub max_depth: u32,
    pub max_items: u32,
    pub max_string: u32,
    /// Node budget per value tree (scaled up for a top-level list, see `max_rows`).
    pub max_nodes: u32,
    /// Item limit for a top-level list (table rows); nested containers use `max_items`.
    #[serde(default = "default_max_rows")]
    pub max_rows: u32,
}

/// Default for [`Limits::max_rows`] and the `max_rows` setting.
pub const DEFAULT_MAX_ROWS: u32 = 5_000;

fn default_max_rows() -> u32 {
    DEFAULT_MAX_ROWS
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_depth: 10,
            max_items: 200,
            max_string: 10_000,
            max_nodes: 5_000,
            max_rows: DEFAULT_MAX_ROWS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Ready(Ready),
    /// Captured user output (echo, print, var_dump...), in order with the other events.
    Output {
        text: String,
    },
    Dump(Dump),
    Query(Query),
    Warning(Warning),
    /// A Laravel log message (`Log::info()`, `logger()`...), from the `MessageLogged` event.
    Log {
        /// PSR-3 level: `debug`, `info`, `notice`, `warning`, `error`, `critical`, `alert`, `emergency`.
        level: String,
        message: String,
        /// Channel that logged it (`stack`, `single`...), when known.
        #[serde(default)]
        channel: Option<String>,
        /// Editor line that led to the log call.
        #[serde(default)]
        line: Option<u32>,
    },
    /// Value of the last expression (or of an explicit top-level `return`).
    Result {
        value: Node,
    },
    Error(ErrorEvent),
    Done(Done),
    IntrospectResult(IntrospectResult),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ready {
    pub driver: String,
    pub framework: Option<Framework>,
    pub php: String,
    /// From runner start to ready (excludes PHP process start-up).
    pub boot_ms: f64,
    pub project: Option<String>,
    pub pid: u32,
    /// Laravel's `app()->environment()` (`local`, `staging`, `production`...).
    #[serde(default)]
    pub app_env: Option<String>,
    /// The default database connection, from config (not connected).
    #[serde(default)]
    pub database: Option<Database>,
    /// Set by the Testbench driver.
    #[serde(default)]
    pub testbench: Option<TestbenchInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Database {
    /// `sqlite`, `mysql`, `pgsql`...
    pub driver: String,
    /// Database name; the file name for SQLite paths.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestbenchInfo {
    pub version: String,
    /// Loaded service providers outside `Illuminate\`, `Orchestra\` and `App\` (the package's own).
    pub providers: Vec<String>,
    /// Whether the `migrations` table exists; `None` without a usable database.
    #[serde(default)]
    pub migrated: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Framework {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dump {
    pub value: Node,
    /// Named-argument label, `dump(user: $u)`.
    #[serde(default)]
    pub label: Option<String>,
    /// Editor line that (directly or through project code) made the call.
    #[serde(default)]
    pub line: Option<u32>,
    /// Call site when `dump()` is in a project file rather than the editor.
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub file_line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Query {
    pub sql: String,
    /// SQL with bindings substituted, when the framework supports it.
    #[serde(default)]
    pub raw_sql: Option<String>,
    pub bindings: Vec<Node>,
    pub time_ms: f64,
    #[serde(default)]
    pub connection: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warning {
    /// `warning`, `notice`, `deprecated` or `error`.
    pub level: String,
    pub message: String,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub editor_line: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Boot,
    Run,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorEvent {
    pub phase: Phase,
    /// A PHP fatal error (no exception object; no frames).
    pub fatal: bool,
    pub exception: Exception,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exception {
    pub class: String,
    pub message: String,
    pub code: String,
    /// Set when thrown outside the editor code.
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    /// Where in the editor: the throw site, or the editor line that called into the throwing code.
    #[serde(default)]
    pub editor_line: Option<u32>,
    #[serde(default)]
    pub frames: Vec<StackFrame>,
    #[serde(default)]
    pub previous: Option<Box<Exception>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StackFrame {
    /// `Class->method`, `Class::method` or `function`.
    pub call: String,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub editor_line: Option<u32>,
    #[serde(default)]
    pub vendor: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoneStatus {
    Ok,
    Error,
    /// The code called `exit()` / `dd()`.
    Exit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    pub status: DoneStatus,
    pub duration_ms: f64,
    /// Peak memory during the run, in bytes (PHP 8.2+; whole process before that).
    pub memory_peak: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Node {
    Null,
    Bool {
        v: bool,
    },
    Int {
        v: i64,
    },
    /// PHP's own representation (`1.5`, `1.0E+25`, `INF`, `NAN`).
    Float {
        v: String,
    },
    String {
        v: String,
        len: usize,
        #[serde(default)]
        truncated: bool,
    },
    Array(Items),
    Collection {
        class: String,
        id: u64,
        #[serde(flatten)]
        items: Items,
    },
    Model {
        class: String,
        id: u64,
        exists: bool,
        /// Attributes minus the model's `$hidden` ones.
        attributes: Vec<Item>,
        relations: Vec<Item>,
        /// The model's `$hidden` attributes, kept apart so the UI can mask them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        hidden: Vec<Item>,
        #[serde(default)]
        truncated: bool,
    },
    Object {
        class: String,
        id: u64,
        props: Vec<Prop>,
        #[serde(default)]
        truncated: bool,
    },
    /// An object already shown elsewhere in this tree (cycle or repeat), by `id`.
    Ref {
        class: String,
        id: u64,
    },
    Closure {
        id: u64,
        /// Parameter list, e.g. `int $a, ...$rest`.
        params: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        file: Option<String>,
        #[serde(default)]
        line: Option<u32>,
        #[serde(default)]
        editor_line: Option<u32>,
        /// Class of the bound `$this`.
        #[serde(default)]
        this: Option<String>,
    },
    Enum {
        class: String,
        case: String,
        #[serde(default)]
        value: Option<Box<Node>>,
    },
    #[serde(rename = "datetime")]
    DateTime {
        class: String,
        /// `Y-m-d H:i:s.u`
        v: String,
        tz: String,
    },
    Resource {
        kind: String,
        id: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Items {
    /// Full element count (`items` may be shorter when truncated).
    pub count: usize,
    pub list: bool,
    pub items: Vec<Item>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub table: Option<Table>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub k: Key,
    pub v: Node,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Key {
    Int(i64),
    Str(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    pub name: String,
    pub vis: Visibility,
    /// Declaring class of a private property inherited from a parent.
    #[serde(default)]
    pub owner: Option<String>,
    pub v: Node,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Public,
    Protected,
    Private,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    /// Row keys, minus model `$hidden` attributes.
    pub columns: Vec<String>,
    /// `$hidden` attributes present on the rows (their values are in each model's `hidden`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

impl Node {
    /// A copy with every model's `$hidden` values and every table's hidden column list removed,
    /// for anything that leaves the UI (smoke output, saved runs).
    pub fn without_hidden(&self) -> Node {
        let mut node = self.clone();
        node.strip_hidden();
        node
    }

    /// A copy with each model's `$hidden` attributes moved into `attributes` and table hidden
    /// columns appended to `columns`, for showing or copying a value the user revealed.
    pub fn revealed(&self) -> Node {
        let mut node = self.clone();
        node.reveal();
        node
    }

    fn reveal(&mut self) {
        let reveal_items = |items: &mut [Item]| items.iter_mut().for_each(|i| i.v.reveal());
        match self {
            Node::Array(items) | Node::Collection { items, .. } => {
                reveal_items(&mut items.items);
                if let Some(table) = &mut items.table {
                    let hidden = std::mem::take(&mut table.hidden);
                    table.columns.extend(hidden);
                }
            }
            Node::Model {
                attributes,
                relations,
                hidden,
                ..
            } => {
                attributes.append(hidden);
                reveal_items(attributes);
                reveal_items(relations);
            }
            Node::Object { props, .. } => props.iter_mut().for_each(|p| p.v.reveal()),
            Node::Enum { value: Some(v), .. } => v.reveal(),
            _ => {}
        }
    }

    fn strip_hidden(&mut self) {
        let strip_items = |items: &mut [Item]| items.iter_mut().for_each(|i| i.v.strip_hidden());
        match self {
            Node::Array(items) | Node::Collection { items, .. } => {
                strip_items(&mut items.items);
                if let Some(table) = &mut items.table {
                    table.hidden.clear();
                }
            }
            Node::Model {
                attributes,
                relations,
                hidden,
                ..
            } => {
                hidden.clear();
                strip_items(attributes);
                strip_items(relations);
            }
            Node::Object { props, .. } => props.iter_mut().for_each(|p| p.v.strip_hidden()),
            Node::Enum { value: Some(v), .. } => v.strip_hidden(),
            _ => {}
        }
    }

    pub fn items(&self) -> Option<&Items> {
        match self {
            Node::Array(items) | Node::Collection { items, .. } => Some(items),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        fn find<'a>(items: &'a [Item], key: &str) -> Option<&'a Node> {
            items
                .iter()
                .find(|item| match &item.k {
                    Key::Str(k) => k == key,
                    Key::Int(i) => i.to_string() == key,
                })
                .map(|item| &item.v)
        }
        match self {
            Node::Array(items) | Node::Collection { items, .. } => find(&items.items, key),
            Node::Model {
                attributes,
                relations,
                ..
            } => find(attributes, key).or_else(|| find(relations, key)),
            Node::Object { props, .. } => props.iter().find(|p| p.name == key).map(|p| &p.v),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_length_prefixed() {
        assert_eq!(frame(b"{\"a\":1}"), b"7\n{\"a\":1}");
        assert_eq!(frame("é".as_bytes()), "2\né".as_bytes());
    }

    #[test]
    fn unmarked_lines_are_raw() {
        assert_eq!(parse_line("hello\n"), Line::Raw("hello".into()));
    }

    #[test]
    fn parses_events_and_nested_nodes() {
        let line = format!(
            "{MARKER}{}",
            r#"{"type":"result","value":{"t":"collection","class":"C","id":3,"count":1,"list":true,"items":[{"k":0,"v":{"t":"array","count":1,"list":false,"items":[{"k":"a","v":{"t":"float","v":"1.5"}}],"table":null}}],"table":{"columns":["a"]}}}"#
        );
        let Line::Event(event) = parse_line(&line) else {
            panic!("expected event");
        };
        let Event::Result { value } = *event else {
            panic!("expected result");
        };
        let items = value.items().unwrap();
        assert_eq!(items.table.as_ref().unwrap().columns, vec!["a"]);
        assert_eq!(
            value.get("0").unwrap().get("a"),
            Some(&Node::Float { v: "1.5".into() })
        );
    }

    #[test]
    fn bad_marked_lines_are_invalid() {
        assert!(matches!(
            parse_line(&format!("{MARKER}{{nope")),
            Line::Invalid { .. }
        ));
    }

    #[test]
    fn without_hidden_drops_hidden_values_at_any_depth() {
        let secret = Node::String {
            v: "s3cret".into(),
            len: 6,
            truncated: false,
        };
        let model = Node::Model {
            class: "User".into(),
            id: 1,
            exists: true,
            attributes: vec![],
            relations: vec![],
            hidden: vec![Item {
                k: Key::Str("password".into()),
                v: secret,
            }],
            truncated: false,
        };
        let list = Node::Array(Items {
            count: 1,
            list: true,
            items: vec![Item {
                k: Key::Int(0),
                v: model,
            }],
            truncated: false,
            table: Some(Table {
                columns: vec![],
                hidden: vec!["password".into()],
            }),
        });
        let revealed = list.revealed();
        assert_eq!(
            revealed.items().unwrap().table.as_ref().unwrap().columns,
            ["password"]
        );
        assert_eq!(
            revealed.get("0").unwrap().get("password"),
            list.get("0").and_then(|m| match m {
                Node::Model { hidden, .. } => hidden.first().map(|i| &i.v),
                _ => None,
            })
        );
        let json = serde_json::to_string(&list.without_hidden()).unwrap();
        assert!(
            !json.contains("s3cret") && !json.contains("password"),
            "{json}"
        );
        assert!(serde_json::to_string(&list).unwrap().contains("s3cret"));
    }

    #[test]
    fn requests_serialise_with_type_tag() {
        let json = serde_json::to_value(Request::Run { code: "1".into() }).unwrap();
        assert_eq!(json, serde_json::json!({"type": "run", "code": "1"}));
        let json = serde_json::to_value(Request::Config(Config::default())).unwrap();
        assert_eq!(json["type"], "config");
        assert_eq!(json["limits"]["max_depth"], 10);
    }
}
