//! Text rendering of value trees, in the style of an interactive PHP shell.

use std::fmt::Write;
use tinker_core::protocol::{Item, Items, Key, Node, Visibility};

/// `= value`, as a shell prints a result.
pub fn result(node: &Node) -> String {
    format!("= {}", value(node))
}

pub fn value(node: &Node) -> String {
    let mut out = String::new();
    write_node(&mut out, node, 0);
    out
}

fn pad(depth: usize) -> String {
    "  ".repeat(depth)
}

fn write_node(out: &mut String, node: &Node, depth: usize) {
    match node {
        Node::Null => out.push_str("null"),
        Node::Bool { v } => out.push_str(if *v { "true" } else { "false" }),
        Node::Int { v } => write!(out, "{v}").unwrap(),
        Node::Float { v } => out.push_str(&float(v)),
        Node::String { v, len, truncated } => {
            write!(out, "\"{}\"", escape(v)).unwrap();
            if *truncated {
                write!(out, "… ({len} bytes)").unwrap();
            }
        }
        Node::Array(items) => write_array(out, items, depth),
        Node::Collection { class, id, items } => {
            write!(out, "{class} {{#{id}").unwrap();
            out.push('\n');
            write!(out, "{}  all: ", pad(depth)).unwrap();
            write_array(out, items, depth + 1);
            write!(out, ",\n{}}}", pad(depth)).unwrap();
        }
        Node::Model {
            class,
            id,
            attributes,
            relations,
            truncated,
            ..
        } => {
            let fields = attributes
                .iter()
                .chain(relations)
                .map(|item| (key_name(&item.k), &item.v));
            write_object(out, &format!("{class} {{#{id}"), fields, *truncated, depth);
        }
        Node::Object {
            class,
            id,
            props,
            truncated,
        } => {
            let fields = props.iter().map(|p| {
                let sigil = match p.vis {
                    Visibility::Public => '+',
                    Visibility::Protected => '#',
                    Visibility::Private => '-',
                };
                (format!("{sigil}{}", p.name), &p.v)
            });
            write_object(out, &format!("{class} {{#{id}"), fields, *truncated, depth);
        }
        Node::Ref { class, id } => write!(out, "{class} {{#{id} …}}").unwrap(),
        Node::Closure {
            id,
            params,
            name,
            file,
            line,
            editor_line,
            ..
        } => {
            write!(out, "{} {{#{id}", closure_name(name.as_deref(), params)).unwrap();
            match (file, line, editor_line) {
                (_, _, Some(l)) => write!(out, " line {l}").unwrap(),
                (Some(f), Some(l), _) => write!(out, " {f}:{l}").unwrap(),
                _ => {}
            }
            out.push_str(" …}");
        }
        Node::Enum { class, case, value } => {
            write!(out, "{class}::{case}").unwrap();
            if let Some(value) = value {
                out.push_str(" (");
                write_node(out, value, depth);
                out.push(')');
            }
        }
        Node::DateTime { class, v, tz } => write!(out, "{class} {{ {v} {tz} }}").unwrap(),
        Node::Resource { kind, id } => write!(out, "{kind} resource #{id}").unwrap(),
    }
}

fn write_array(out: &mut String, items: &Items, depth: usize) {
    if items.items.is_empty() && !items.truncated {
        out.push_str("[]");
        return;
    }
    out.push_str("[\n");
    for Item { k, v } in &items.items {
        out.push_str(&pad(depth + 1));
        if !items.list {
            match k {
                Key::Int(i) => write!(out, "{i} => ").unwrap(),
                Key::Str(s) => write!(out, "\"{}\" => ", escape(s)).unwrap(),
            }
        }
        write_node(out, v, depth + 1);
        out.push_str(",\n");
    }
    let shown = items.items.len();
    if items.truncated || shown < items.count {
        writeln!(out, "{}… {} more", pad(depth + 1), items.count - shown).unwrap();
    }
    write!(out, "{}]", pad(depth)).unwrap();
}

fn write_object<'a>(
    out: &mut String,
    head: &str,
    fields: impl Iterator<Item = (String, &'a Node)>,
    truncated: bool,
    depth: usize,
) {
    out.push_str(head);
    let mut any = false;
    for (name, node) in fields {
        if !any {
            out.push('\n');
            any = true;
        }
        write!(out, "{}{name}: ", pad(depth + 1)).unwrap();
        write_node(out, node, depth + 1);
        out.push_str(",\n");
    }
    if truncated {
        if !any {
            out.push_str(" …}");
            return;
        }
        writeln!(out, "{}…", pad(depth + 1)).unwrap();
    }
    if any {
        write!(out, "{}}}", pad(depth)).unwrap();
    } else {
        out.push('}');
    }
}

pub fn closure_name(name: Option<&str>, params: &str) -> String {
    match name {
        Some(name) if name != "{closure}" => format!("{name}({params})"),
        _ => format!("fn({params})"),
    }
}

pub fn key_name(key: &Key) -> String {
    match key {
        Key::Int(i) => i.to_string(),
        Key::Str(s) => s.clone(),
    }
}

pub fn float(v: &str) -> String {
    if v.chars().all(|c| c.is_ascii_digit() || c == '-') {
        format!("{v}.0")
    } else {
        v.to_owned()
    }
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => write!(out, "\\u{{{:x}}}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_core::protocol::Prop;

    fn s(v: &str) -> Node {
        Node::String {
            v: v.into(),
            len: v.len(),
            truncated: false,
        }
    }

    fn item(k: Key, v: Node) -> Item {
        Item { k, v }
    }

    #[test]
    fn scalars() {
        assert_eq!(result(&Node::Int { v: 2 }), "= 2");
        assert_eq!(value(&Node::Null), "null");
        assert_eq!(value(&Node::Bool { v: false }), "false");
        assert_eq!(value(&Node::Float { v: "2".into() }), "2.0");
        assert_eq!(value(&Node::Float { v: "1.5".into() }), "1.5");
        assert_eq!(value(&s("a\"b\n")), "\"a\\\"b\\n\"");
        let long = Node::String {
            v: "abc".into(),
            len: 50_000,
            truncated: true,
        };
        assert_eq!(value(&long), "\"abc\"… (50000 bytes)");
    }

    #[test]
    fn nested_arrays_indent_and_show_keys() {
        let node = Node::Array(Items {
            count: 3,
            list: false,
            items: vec![
                item(Key::Str("a".into()), Node::Int { v: 1 }),
                item(
                    Key::Int(5),
                    Node::Array(Items {
                        count: 1,
                        list: true,
                        items: vec![item(Key::Int(0), s("x"))],
                        truncated: false,
                        table: None,
                    }),
                ),
            ],
            truncated: true,
            table: None,
        });
        assert_eq!(
            value(&node),
            "[\n  \"a\" => 1,\n  5 => [\n    \"x\",\n  ],\n  … 1 more\n]"
        );
    }

    #[test]
    fn objects_models_and_refs() {
        let object = Node::Object {
            class: "Foo".into(),
            id: 7,
            props: vec![
                Prop {
                    name: "a".into(),
                    vis: Visibility::Public,
                    owner: None,
                    v: Node::Int { v: 1 },
                },
                Prop {
                    name: "self".into(),
                    vis: Visibility::Private,
                    owner: None,
                    v: Node::Ref {
                        class: "Foo".into(),
                        id: 7,
                    },
                },
            ],
            truncated: false,
        };
        assert_eq!(value(&object), "Foo {#7\n  +a: 1,\n  -self: Foo {#7 …},\n}");

        let model = Node::Model {
            class: "App\\Models\\User".into(),
            id: 3,
            exists: true,
            attributes: vec![item(Key::Str("id".into()), Node::Int { v: 1 })],
            relations: vec![],
            hidden: vec![],
            truncated: false,
        };
        assert_eq!(value(&model), "App\\Models\\User {#3\n  id: 1,\n}");

        let empty = Node::Object {
            class: "stdClass".into(),
            id: 1,
            props: vec![],
            truncated: false,
        };
        assert_eq!(value(&empty), "stdClass {#1}");
    }
}
