//! Guesses the class before `->` / `::` from the editor text alone (no PHP runs).
//!
//! Knows `Foo::`, `new Foo`, `$x = <expr>;` assignments, `use` imports and the common Eloquent
//! shapes: `find*`/`first*`/`create` give a model, `query`/`where*`/... a builder of it,
//! `get`/`all` a collection. Anything else is unknown, so no suggestions beat wrong ones.

use std::collections::HashMap;

pub const ELOQUENT_BUILDER: &str = "Illuminate\\Database\\Eloquent\\Builder";
pub const ELOQUENT_COLLECTION: &str = "Illuminate\\Database\\Eloquent\\Collection";

/// What to ask the introspector for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Class as written (short names are resolved by PHP).
    pub class: String,
    pub is_static: bool,
    /// The model of an Eloquent builder, for its scopes.
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Ty {
    /// `Foo` itself, before `::`.
    Class(String),
    Instance(String),
    Builder(String),
    Collection(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Base {
    Name(String),
    Var(String),
    New(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Segment {
    is_static: bool,
    name: String,
    call: bool,
}

const MAX_DEPTH: u8 = 4;

const MODEL_RETURNING: &[&str] = &[
    "create",
    "make",
    "forceCreate",
    "firstOrCreate",
    "firstOrNew",
    "updateOrCreate",
    "findOrNew",
    "sole",
    "fresh",
    "replicate",
];

const BUILDER_RETURNING: &[&str] = &[
    "query",
    "newQuery",
    "select",
    "addSelect",
    "latest",
    "oldest",
    "limit",
    "take",
    "skip",
    "offset",
    "has",
    "doesntHave",
    "distinct",
    "groupBy",
    "having",
    "join",
    "leftJoin",
    "withTrashed",
    "onlyTrashed",
    "inRandomOrder",
    "lockForUpdate",
];

/// The member target for a member site whose word starts at `start`.
pub fn target(text: &str, start: usize) -> Option<Target> {
    let before = text[..start].trim_end();
    let (end, is_static) = if let Some(rest) = before.strip_suffix("::") {
        (rest.len(), true)
    } else if let Some(rest) = before.strip_suffix("?->") {
        (rest.len(), false)
    } else {
        (before.strip_suffix("->")?.len(), false)
    };
    let imports = imports(text);
    let ty = expression(text, end, &imports, 0)?;
    match (ty, is_static) {
        (Ty::Class(class), true) => Some(Target {
            class,
            is_static: true,
            model: None,
        }),
        (Ty::Instance(class), false) => Some(Target {
            class,
            is_static: false,
            model: None,
        }),
        (Ty::Builder(model), false) => Some(Target {
            class: ELOQUENT_BUILDER.into(),
            is_static: false,
            model: Some(model),
        }),
        (Ty::Collection(_), false) => Some(Target {
            class: ELOQUENT_COLLECTION.into(),
            is_static: false,
            model: None,
        }),
        _ => None,
    }
}

/// Type of the expression that ends at byte `end`.
fn expression(text: &str, end: usize, imports: &HashMap<String, String>, depth: u8) -> Option<Ty> {
    let (base, segments) = chain(text, end)?;
    let mut ty = match base {
        Base::Name(name) => Ty::Class(import(&name, imports)),
        Base::New(name) => Ty::Instance(import(&name, imports)),
        Base::Var(var) => variable(text, end, &var, imports, depth)?,
    };
    for segment in segments {
        ty = step(ty, &segment)?;
    }
    Some(ty)
}

fn step(ty: Ty, segment: &Segment) -> Option<Ty> {
    let name = segment.name.as_str();
    if !segment.call {
        return None;
    }
    match ty {
        Ty::Class(class) if segment.is_static => eloquent(class, name),
        Ty::Builder(model) if !segment.is_static => eloquent(model, name),
        Ty::Instance(class) if !segment.is_static && MODEL_RETURNING.contains(&name) => {
            Some(Ty::Instance(class))
        }
        _ => None,
    }
}

/// What a static model call or a builder call returns.
fn eloquent(model: String, method: &str) -> Option<Ty> {
    if method.starts_with("find")
        || method.starts_with("first")
        || MODEL_RETURNING.contains(&method)
    {
        Some(Ty::Instance(model))
    } else if matches!(method, "get" | "all" | "findMany" | "cursor" | "lazy") {
        Some(Ty::Collection(model))
    } else if method.starts_with("where")
        || method.starts_with("orWhere")
        || method.starts_with("orderBy")
        || method.starts_with("with")
        || BUILDER_RETURNING.contains(&method)
    {
        Some(Ty::Builder(model))
    } else {
        None
    }
}

/// Type of `$var` from its last plain assignment before `end`.
fn variable(
    text: &str,
    end: usize,
    var: &str,
    imports: &HashMap<String, String>,
    depth: u8,
) -> Option<Ty> {
    if var == "$this" || depth >= MAX_DEPTH {
        return None;
    }
    let mut found = None;
    for (at, _) in text[..end].match_indices(var) {
        let after = &text[at + var.len()..end];
        if after.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let rest = after.trim_start();
        if rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>") {
            let rhs = at + var.len() + (after.len() - rest.len()) + 1;
            found = Some(rhs);
        }
    }
    let rhs = found?;
    let rhs_end = statement_end(text, rhs).min(end);
    let trimmed = text[rhs..rhs_end].trim_end();
    if trimmed.trim().is_empty() {
        return None;
    }
    let ty = expression(text, rhs + trimmed.len(), imports, depth + 1)?;
    match ty {
        Ty::Class(_) => None,
        ty => Some(ty),
    }
}

/// The `;` that ends the statement starting at `from` (or the end of the text).
fn statement_end(text: &str, from: usize) -> usize {
    let b = text.as_bytes();
    let mut depth = 0i32;
    let mut i = from;
    while i < b.len() {
        match b[i] {
            q @ (b'\'' | b'"') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b';' if depth <= 0 => return i,
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// Parses `base(->|::)name(...)...` backwards from `end`.
fn chain(text: &str, end: usize) -> Option<(Base, Vec<Segment>)> {
    let mut segments = Vec::new();
    let mut pos = end;
    loop {
        pos = text[..pos].trim_end().len();
        let call = text[..pos].ends_with(')');
        if call {
            let open = matching_open(text, pos - 1)?;
            let inner = text[open + 1..pos - 1].trim();
            pos = open;
            if let Some(class) = inner.strip_prefix("new ").map(str::trim) {
                let before = text[..pos].trim_end();
                if !before.ends_with(|c: char| super::context::is_name_char(c) || c == '$') {
                    let class = class.split('(').next().unwrap_or(class).trim();
                    if is_class_name(class) {
                        segments.reverse();
                        return Some((Base::New(class.to_owned()), segments));
                    }
                    return None;
                }
            }
        }
        let name_start = text[..pos]
            .char_indices()
            .rev()
            .take_while(|(_, c)| super::context::is_name_char(*c))
            .last()
            .map_or(pos, |(i, _)| i);
        let mut name_start = name_start;
        if text[..name_start].ends_with('$') {
            name_start -= 1;
        }
        let name = &text[name_start..pos];
        if name.is_empty() {
            return None;
        }
        let before = text[..name_start].trim_end();
        let op = if before.ends_with("::") {
            Some((true, 2))
        } else if before.ends_with("?->") {
            Some((false, 3))
        } else if before.ends_with("->") {
            Some((false, 2))
        } else {
            None
        };
        if let Some((is_static, len)) = op {
            segments.push(Segment {
                is_static,
                name: name.to_owned(),
                call,
            });
            pos = before.len() - len;
            continue;
        }
        segments.reverse();
        if let Some(var) = name.strip_prefix('$') {
            return (!call && !var.is_empty()).then(|| (Base::Var(name.to_owned()), segments));
        }
        if before
            .strip_suffix("new")
            .is_some_and(|b| !b.ends_with(|c: char| super::context::is_name_char(c) || c == '$'))
        {
            return is_class_name(name).then(|| (Base::New(name.to_owned()), segments));
        }
        if call || !is_class_name(name) {
            return None;
        }
        return Some((Base::Name(name.to_owned()), segments));
    }
}

fn is_class_name(name: &str) -> bool {
    let name = name.trim_start_matches('\\');
    !name.is_empty()
        && name
            .split('\\')
            .all(|part| part.starts_with(|c: char| c.is_alphabetic() || c == '_'))
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "self" | "static" | "parent"
        )
}

/// The `(` matching the `)` at byte `close`.
fn matching_open(text: &str, close: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut depth = 0;
    let mut i = close + 1;
    while i > 0 {
        i -= 1;
        match b[i] {
            q @ (b'\'' | b'"') => {
                while i > 0 {
                    i -= 1;
                    if b[i] == q && (i == 0 || b[i - 1] != b'\\') {
                        break;
                    }
                }
            }
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `use Foo\Bar;` and `use Foo\Bar as Baz;` in the editor text, by lower-case alias.
fn imports(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for statement in text.split(';') {
        let Some(rest) = statement.trim().strip_prefix("use ") else {
            continue;
        };
        for part in rest.split(',') {
            let mut words = part.split_whitespace();
            let Some(class) = words.next() else { continue };
            let class = class.trim_start_matches('\\');
            let alias = match (words.next(), words.next()) {
                (Some(r#as), Some(alias)) if r#as.eq_ignore_ascii_case("as") => alias,
                _ => class.rsplit('\\').next().unwrap_or(class),
            };
            if is_class_name(class) {
                out.insert(alias.to_lowercase(), class.to_owned());
            }
        }
    }
    out
}

/// `name` as written in `text`, with its `use` import applied.
pub fn class_name(text: &str, name: &str) -> String {
    import(name, &imports(text))
}

fn import(name: &str, imports: &HashMap<String, String>) -> String {
    if name.contains('\\') {
        return name.trim_start_matches('\\').to_owned();
    }
    imports
        .get(&name.to_lowercase())
        .cloned()
        .unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_end(text: &str) -> Option<Target> {
        target(text, text.len())
    }

    fn statics(class: &str) -> Option<Target> {
        Some(Target {
            class: class.into(),
            is_static: true,
            model: None,
        })
    }

    fn instance(class: &str) -> Option<Target> {
        Some(Target {
            class: class.into(),
            is_static: false,
            model: None,
        })
    }

    fn builder(model: &str) -> Option<Target> {
        Some(Target {
            class: ELOQUENT_BUILDER.into(),
            is_static: false,
            model: Some(model.into()),
        })
    }

    #[test]
    fn class_names_before_double_colon() {
        assert_eq!(at_end("User::"), statics("User"));
        assert_eq!(
            at_end("<?php\nfoo(\\App\\Models\\User::"),
            statics("App\\Models\\User")
        );
        assert_eq!(at_end("$x = DB::"), statics("DB"));
        assert_eq!(at_end("static::"), None);
        assert_eq!(at_end("$x::"), None);
    }

    #[test]
    fn word_start_is_after_the_operator() {
        let text = "User::wh";
        assert_eq!(target(text, 6), statics("User"));
        assert_eq!(target("$u = new Foo;\n$u -> na", 20), instance("Foo"));
    }

    #[test]
    fn new_expressions() {
        assert_eq!(at_end("(new Foo)->"), instance("Foo"));
        assert_eq!(at_end("(new Foo(1, 2))->"), instance("Foo"));
        assert_eq!(at_end("new Foo()->"), instance("Foo"));
        assert_eq!(
            at_end("$f = new \\App\\Foo($a);\n$f->"),
            instance("App\\Foo")
        );
    }

    #[test]
    fn variables_take_their_last_assignment() {
        let text = "$u = new Foo;\n$u = User::first();\n$u->";
        assert_eq!(at_end(text), instance("User"));
        assert_eq!(
            at_end("$u = User::find(1);\nif ($u == null) {}\n$u?->"),
            instance("User")
        );
        assert_eq!(at_end("$users->"), None);
        assert_eq!(at_end("$this->"), None);
        assert_eq!(at_end("$n = count($a);\n$n->"), None);
        assert_eq!(at_end("$u = User::class;\n$u->"), None);
    }

    #[test]
    fn eloquent_shapes() {
        assert_eq!(at_end("User::query()->"), builder("User"));
        assert_eq!(
            at_end("User::where('a', 1)->orderBy('b')->"),
            builder("User")
        );
        assert_eq!(
            at_end("User::with(['posts'])->where('x', ')')->"),
            builder("User")
        );
        assert_eq!(at_end("User::where('a', 1)->first()->"), instance("User"));
        assert_eq!(at_end("User::findOrFail(1)->"), instance("User"));
        assert_eq!(at_end("User::create([])->"), instance("User"));
        assert_eq!(at_end("$q = User::query();\n$q->"), builder("User"));
        assert_eq!(
            at_end("$all = User::all();\n$all->"),
            Some(Target {
                class: ELOQUENT_COLLECTION.into(),
                is_static: false,
                model: None,
            })
        );
        assert_eq!(at_end("User::where('a', 1)->count()->"), None);
        assert_eq!(at_end("User::unknownThing()->"), None);
        assert_eq!(at_end("helper()->"), None);
    }

    #[test]
    fn chained_assignments() {
        let text = "$q = User::query();\n$u = $q->where('a', 1)->first();\n$u->";
        assert_eq!(at_end(text), instance("User"));
    }

    #[test]
    fn use_imports_are_applied() {
        let text = "use App\\Models\\User as Member;\nuse Illuminate\\Support\\Str;\nMember::";
        assert_eq!(at_end(text), statics("App\\Models\\User"));
        assert_eq!(
            at_end("use Illuminate\\Support\\Str;\nStr::"),
            statics("Illuminate\\Support\\Str")
        );
    }
}
