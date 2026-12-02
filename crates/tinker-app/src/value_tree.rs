//! Flattens a value tree into display rows for the collapsible result view.

use crate::plain;
use std::collections::HashMap;
use tinker_core::protocol::{Item, Items, Key, Node, Visibility};

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Stable within one value: `/`-joined child indexes from the root.
    pub path: String,
    pub depth: usize,
    pub key: Option<String>,
    /// `protected` / `private` for object properties.
    pub visibility: Option<&'static str>,
    pub badge: &'static str,
    pub class: Option<String>,
    /// Scalar text, or a short description of a container (`3 items`).
    pub text: String,
    pub expandable: bool,
    pub expanded: bool,
    /// Set when the runner's limits left children out: `showing 200 of 5000` or `truncated`.
    pub truncated: Option<String>,
    /// Object id this row shows (target of ref links).
    pub object_id: Option<u64>,
    /// For refs: the object shown elsewhere in the tree.
    pub ref_id: Option<u64>,
    /// A "show more" row for the container at `path`, with this many children still hidden.
    pub more: Option<usize>,
    pub tone: Tone,
    /// PHP access from the card's value to this row, e.g. `->posts[0]->title`.
    pub access: String,
    /// The folded "hidden (n)" row of a model: the `$hidden` attribute names.
    pub masked: Option<Vec<String>>,
    /// A `$hidden` attribute (or inside one), shown only after reveal.
    pub secret: bool,
}

/// How a value is coloured: strings in the text colour, only numbers, bools and null tinted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Str,
    Num,
    Bool,
    Null,
    Other,
}

pub fn tone(node: &Node) -> Tone {
    match node {
        Node::String { .. } => Tone::Str,
        Node::Int { .. } | Node::Float { .. } => Tone::Num,
        Node::Bool { .. } => Tone::Bool,
        Node::Null => Tone::Null,
        _ => Tone::Other,
    }
}

/// Path segment of the folded `$hidden` row under a model.
pub const HIDDEN_SEGMENT: &str = "h";

/// Children shown per container before a "show more" row, and how many more each click adds.
pub const CHILD_PAGE: usize = 100;

/// What the user opened, closed or asked to see more of, by row path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expansion {
    open: HashMap<String, bool>,
    limits: HashMap<String, usize>,
}

impl Expansion {
    pub fn set(&mut self, path: &str, expanded: bool) {
        self.open.insert(path.to_owned(), expanded);
    }

    pub fn show_more(&mut self, path: &str) {
        let limit = self.limit(path) + CHILD_PAGE;
        self.limits.insert(path.to_owned(), limit);
    }

    /// Opens every container above `path` and pages far enough to show it.
    pub fn reveal(&mut self, path: &str) {
        let parts: Vec<&str> = path.split('/').collect();
        for end in 1..parts.len() {
            let parent = parts[..end].join("/");
            self.set(&parent, true);
            if let Ok(child) = parts[end].parse::<usize>()
                && child >= self.limit(&parent)
            {
                self.limits.insert(parent, child + 1);
            }
        }
    }

    fn is_expanded(&self, path: &str, default: bool) -> bool {
        self.open.get(path).copied().unwrap_or(default)
    }

    fn limit(&self, path: &str) -> usize {
        self.limits.get(path).copied().unwrap_or(CHILD_PAGE)
    }
}

/// The root is open; its children too when there are only a few of them.
fn default_expanded(depth: usize, siblings: usize) -> bool {
    depth == 0 || (depth == 1 && siblings <= 3)
}

/// The rows to show for `node`. `$hidden` attributes fold into one row per model and only
/// get rows of their own when `revealed`.
pub fn rows(node: &Node, expansion: &Expansion, revealed: bool) -> Vec<Row> {
    let mut out = Vec::new();
    let mut walk = Walk {
        out: &mut out,
        expansion,
        revealed,
    };
    walk.push(
        node,
        Entry {
            key: None,
            visibility: None,
            path: "0".into(),
            access: String::new(),
            depth: 0,
            siblings: 1,
            secret: false,
        },
    );
    out
}

struct Child<'a> {
    key: String,
    visibility: Option<&'static str>,
    access: String,
    node: &'a Node,
}

struct Entry {
    key: Option<String>,
    visibility: Option<&'static str>,
    path: String,
    access: String,
    depth: usize,
    siblings: usize,
    secret: bool,
}

struct Walk<'a> {
    out: &'a mut Vec<Row>,
    expansion: &'a Expansion,
    revealed: bool,
}

fn blank(path: String, depth: usize) -> Row {
    Row {
        path,
        depth,
        key: None,
        visibility: None,
        badge: "",
        class: None,
        text: String::new(),
        expandable: false,
        expanded: false,
        truncated: None,
        object_id: None,
        ref_id: None,
        more: None,
        tone: Tone::Other,
        access: String::new(),
        masked: None,
        secret: false,
    }
}

impl Walk<'_> {
    fn push(&mut self, node: &Node, entry: Entry) {
        let Entry {
            key,
            visibility,
            path,
            access,
            depth,
            siblings,
            secret,
        } = entry;
        let children = children(node);
        let hidden = hidden_items(node);
        let expandable = !children.is_empty() || !hidden.is_empty();
        let expanded = expandable
            && self
                .expansion
                .is_expanded(&path, default_expanded(depth, siblings));
        let (badge, class, text) = describe(node);
        self.out.push(Row {
            key,
            visibility,
            badge,
            class,
            text,
            expandable,
            expanded,
            truncated: truncation(node),
            object_id: object_id(node),
            ref_id: match node {
                Node::Ref { id, .. } => Some(*id),
                _ => None,
            },
            tone: tone(node),
            access: access.clone(),
            secret,
            ..blank(path.clone(), depth)
        });
        if !expanded {
            return;
        }
        let count = children.len();
        let limit = self.expansion.limit(&path);
        for (i, child) in children.into_iter().enumerate().take(limit) {
            self.push(
                child.node,
                Entry {
                    key: Some(child.key),
                    visibility: child.visibility,
                    path: format!("{path}/{i}"),
                    access: format!("{access}{}", child.access),
                    depth: depth + 1,
                    siblings: count,
                    secret,
                },
            );
        }
        if count > limit {
            self.out.push(Row {
                text: format!(
                    "Show {} more ({} hidden)",
                    CHILD_PAGE.min(count - limit),
                    count - limit
                ),
                more: Some(count - limit),
                ..blank(format!("{path}/more"), depth + 1)
            });
        }
        if hidden.is_empty() {
            return;
        }
        let names: Vec<String> = hidden.iter().map(|i| plain::key_name(&i.k)).collect();
        let fold = format!("{path}/{HIDDEN_SEGMENT}");
        self.out.push(Row {
            text: format!("hidden ({}) {}", names.len(), names.join(", ")),
            expandable: true,
            expanded: self.revealed,
            masked: Some(names),
            secret: true,
            ..blank(fold.clone(), depth + 1)
        });
        if self.revealed {
            for (i, item) in hidden.iter().enumerate() {
                let key = plain::key_name(&item.k);
                self.push(
                    &item.v,
                    Entry {
                        access: format!("{access}->{key}"),
                        key: Some(key),
                        visibility: None,
                        path: format!("{fold}/{i}"),
                        depth: depth + 2,
                        siblings: hidden.len(),
                        secret: true,
                    },
                );
            }
        }
    }
}

fn hidden_items(node: &Node) -> &[Item] {
    match node {
        Node::Model { hidden, .. } => hidden,
        _ => &[],
    }
}

/// The node a row path points at; `$hidden` values only when `revealed`.
pub fn node_at<'a>(root: &'a Node, path: &str, revealed: bool) -> Option<&'a Node> {
    let mut parts = path.split('/');
    if parts.next() != Some("0") {
        return None;
    }
    let mut node = root;
    while let Some(part) = parts.next() {
        if part == HIDDEN_SEGMENT {
            if !revealed {
                return None;
            }
            let index: usize = parts.next()?.parse().ok()?;
            node = &hidden_items(node).get(index)?.v;
            continue;
        }
        let index: usize = part.parse().ok()?;
        node = children(node).get(index)?.node;
    }
    Some(node)
}

/// The PHP access (`[0]->email`) from the root to the row at `path`.
pub fn access_path(root: &Node, path: &str, revealed: bool) -> Option<String> {
    let mut parts = path.split('/');
    if parts.next() != Some("0") {
        return None;
    }
    let mut node = root;
    let mut access = String::new();
    while let Some(part) = parts.next() {
        if part == HIDDEN_SEGMENT {
            if !revealed {
                return None;
            }
            let item = hidden_items(node).get(parts.next()?.parse::<usize>().ok()?)?;
            access.push_str(&format!("->{}", plain::key_name(&item.k)));
            node = &item.v;
            continue;
        }
        let child = children(node).into_iter().nth(part.parse().ok()?)?;
        access.push_str(&child.access);
        node = child.node;
    }
    Some(access)
}

/// Whether a row path is a `$hidden` value or inside one.
pub fn is_secret_path(path: &str) -> bool {
    path.split('/').any(|part| part == HIDDEN_SEGMENT)
}

/// Path of the row that shows object `id` in full (not as a ref).
pub fn find_object(node: &Node, id: u64) -> Option<String> {
    fn walk(node: &Node, id: u64, path: String) -> Option<String> {
        if object_id(node) == Some(id) {
            return Some(path);
        }
        children(node)
            .into_iter()
            .enumerate()
            .find_map(|(i, child)| walk(child.node, id, format!("{path}/{i}")))
    }
    walk(node, id, "0".into())
}

fn items_children(items: &[Item], property: bool) -> Vec<Child<'_>> {
    items
        .iter()
        .map(|item| {
            let key = plain::key_name(&item.k);
            let access = match (&item.k, property) {
                (_, true) => format!("->{key}"),
                (Key::Int(i), false) => format!("[{i}]"),
                (Key::Str(s), false) => format!("['{}']", s.replace('\'', "\\'")),
            };
            Child {
                key,
                visibility: None,
                access,
                node: &item.v,
            }
        })
        .collect()
}

fn children(node: &Node) -> Vec<Child<'_>> {
    match node {
        Node::Array(items) | Node::Collection { items, .. } => items_children(&items.items, false),
        Node::Model {
            attributes,
            relations,
            ..
        } => {
            let mut out = items_children(attributes, true);
            out.extend(items_children(relations, true));
            out
        }
        Node::Object { props, .. } => props
            .iter()
            .map(|p| Child {
                key: p.name.clone(),
                access: format!("->{}", p.name),
                visibility: match p.vis {
                    Visibility::Public => None,
                    Visibility::Protected => Some("protected"),
                    Visibility::Private => Some("private"),
                },
                node: &p.v,
            })
            .collect(),
        Node::Enum {
            value: Some(value), ..
        } => vec![Child {
            key: "value".into(),
            visibility: None,
            access: "->value".into(),
            node: value,
        }],
        _ => Vec::new(),
    }
}

fn count_text(items: &Items) -> String {
    match items.count {
        1 => "1 item".into(),
        n => format!("{n} items"),
    }
}

fn describe(node: &Node) -> (&'static str, Option<String>, String) {
    match node {
        Node::Null => ("null", None, "null".into()),
        Node::Bool { v } => ("bool", None, v.to_string()),
        Node::Int { v } => ("int", None, v.to_string()),
        Node::Float { v } => ("float", None, plain::float(v)),
        Node::String { v, len, truncated } => {
            let mut text = format!("\"{}\"", plain::escape(v));
            if *truncated {
                text.push_str(&format!("… ({len} bytes)"));
            }
            ("string", None, text)
        }
        Node::Array(items) => ("array", None, count_text(items)),
        Node::Collection { class, items, .. } => {
            ("collection", Some(class.clone()), count_text(items))
        }
        Node::Model {
            class,
            id,
            exists,
            attributes,
            ..
        } => {
            let key = attributes
                .iter()
                .find(|a| plain::key_name(&a.k) == "id")
                .map(|a| plain::value(&a.v));
            let text = match (exists, key) {
                (true, Some(key)) => format!("id {key} · #{id}"),
                (false, _) => format!("not saved · #{id}"),
                (true, None) => format!("#{id}"),
            };
            ("model", Some(class.clone()), text)
        }
        Node::Object { class, id, .. } => ("object", Some(class.clone()), format!("#{id}")),
        Node::Ref { class, id } => ("ref", Some(class.clone()), format!("→ #{id}")),
        Node::Closure {
            id,
            params,
            name,
            file,
            line,
            editor_line,
            ..
        } => {
            let mut text = format!("{} #{id}", plain::closure_name(name.as_deref(), params));
            match (file, line, editor_line) {
                (_, _, Some(l)) => text.push_str(&format!(" · line {l}")),
                (Some(f), Some(l), _) => text.push_str(&format!(" · {f}:{l}")),
                _ => {}
            }
            ("closure", None, text)
        }
        Node::Enum { class, case, .. } => ("enum", Some(class.clone()), case.clone()),
        Node::DateTime { class, v, tz } => ("date", Some(class.clone()), format!("{v} {tz}")),
        Node::Resource { kind, id } => ("resource", None, format!("{kind} #{id}")),
    }
}

fn truncation(node: &Node) -> Option<String> {
    match node {
        Node::Array(items) | Node::Collection { items, .. } => {
            let shown = items.items.len();
            match (shown < items.count, items.truncated) {
                (true, _) if shown > 0 => Some(format!("showing {shown} of {}", items.count)),
                (true, _) | (false, true) => Some("truncated".into()),
                _ => None,
            }
        }
        Node::Model { truncated, .. } | Node::Object { truncated, .. } if *truncated => {
            Some("truncated".into())
        }
        _ => None,
    }
}

fn object_id(node: &Node) -> Option<u64> {
    match node {
        Node::Collection { id, .. } | Node::Model { id, .. } | Node::Object { id, .. } => Some(*id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_core::protocol::Prop;

    fn list(values: Vec<Node>) -> Node {
        Node::Array(Items {
            count: values.len(),
            list: true,
            items: values
                .into_iter()
                .enumerate()
                .map(|(i, v)| Item {
                    k: Key::Int(i as i64),
                    v,
                })
                .collect(),
            truncated: false,
            table: None,
        })
    }

    #[test]
    fn scalars_are_single_rows() {
        let rows = rows(&Node::Int { v: 2 }, &Expansion::default(), false);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].badge, "int");
        assert_eq!(rows[0].text, "2");
        assert!(!rows[0].expandable);
    }

    #[test]
    fn default_depth_opens_root_and_small_children() {
        let small = list(vec![list(vec![Node::Null]), list(vec![Node::Null])]);
        let rows_small = rows(&small, &Expansion::default(), false);
        assert_eq!(rows_small.len(), 5);
        assert_eq!(rows_small[0].text, "2 items");
        assert!(rows_small[1].expanded);
        assert_eq!(rows_small[2].path, "0/0/0");
        assert_eq!(rows_small[2].depth, 2);

        let big = list((0..5).map(|_| list(vec![Node::Null])).collect());
        let rows_big = rows(&big, &Expansion::default(), false);
        assert_eq!(rows_big.len(), 6);
        assert!(rows_big[1].expandable && !rows_big[1].expanded);
    }

    #[test]
    fn toggling_overrides_the_default() {
        let value = list(vec![list(vec![Node::Null])]);
        let mut expansion = Expansion::default();
        expansion.set("0", false);
        assert_eq!(rows(&value, &expansion, false).len(), 1);
        expansion.set("0", true);
        expansion.set("0/0", false);
        let rows = rows(&value, &expansion, false);
        assert_eq!(rows.len(), 2);
        assert!(!rows[1].expanded);
    }

    #[test]
    fn objects_show_class_visibility_and_refs() {
        let value = Node::Object {
            class: "Node".into(),
            id: 4,
            props: vec![Prop {
                name: "parent".into(),
                vis: Visibility::Protected,
                owner: None,
                v: Node::Ref {
                    class: "Node".into(),
                    id: 4,
                },
            }],
            truncated: true,
        };
        let rows = rows(&value, &Expansion::default(), false);
        assert_eq!(rows[0].class.as_deref(), Some("Node"));
        assert_eq!(rows[0].object_id, Some(4));
        assert_eq!(rows[0].truncated.as_deref(), Some("truncated"));
        assert_eq!(rows[1].key.as_deref(), Some("parent"));
        assert_eq!(rows[1].visibility, Some("protected"));
        assert_eq!(rows[1].ref_id, Some(4));
        assert_eq!(rows[1].badge, "ref");
    }

    #[test]
    fn truncated_arrays_are_flagged() {
        let value = Node::Array(Items {
            count: 500,
            list: true,
            items: vec![],
            truncated: true,
            table: None,
        });
        let rows = rows(&value, &Expansion::default(), false);
        assert_eq!(rows[0].truncated.as_deref(), Some("truncated"));
        assert_eq!(rows[0].text, "500 items");
        assert!(!rows[0].expandable);

        let partial = list((0..3).map(|v| Node::Int { v }).collect());
        let Node::Array(mut items) = partial else {
            unreachable!()
        };
        items.count = 12_000;
        items.truncated = true;
        let partial = super::rows(&Node::Array(items), &Expansion::default(), false);
        assert_eq!(partial[0].truncated.as_deref(), Some("showing 3 of 12000"));
    }

    #[test]
    fn long_containers_page_their_children() {
        let value = list((0..5000).map(|v| Node::Int { v }).collect());
        let mut expansion = Expansion::default();
        let shown = rows(&value, &expansion, false);
        assert_eq!(shown.len(), 1 + CHILD_PAGE + 1);
        let more = shown.last().unwrap();
        assert_eq!(more.more, Some(5000 - CHILD_PAGE));
        assert_eq!(more.path, "0/more");
        assert_eq!(more.text, "Show 100 more (4900 hidden)");

        expansion.show_more("0");
        assert_eq!(
            rows(&value, &expansion, false).len(),
            1 + 2 * CHILD_PAGE + 1
        );
    }

    #[test]
    fn reveal_opens_parents_and_pages_to_the_object() {
        let target = Node::Object {
            class: "Target".into(),
            id: 7,
            props: vec![],
            truncated: false,
        };
        let mut inner: Vec<Node> = (0..150).map(|v| Node::Int { v }).collect();
        inner.push(target);
        let value = list(
            (0..5)
                .map(|_| list(vec![Node::Null]))
                .chain([list(inner)])
                .collect(),
        );
        let path = find_object(&value, 7).unwrap();
        assert_eq!(path, "0/5/150");
        assert_eq!(find_object(&value, 8), None);

        let mut expansion = Expansion::default();
        expansion.reveal(&path);
        let rows = rows(&value, &expansion, false);
        assert!(
            rows.iter()
                .any(|r| r.path == path && r.object_id == Some(7))
        );
    }

    fn s(v: &str) -> Node {
        Node::String {
            v: v.into(),
            len: v.len(),
            truncated: false,
        }
    }

    fn user() -> Node {
        let item = |k: &str, v| Item {
            k: Key::Str(k.into()),
            v,
        };
        Node::Model {
            class: "App\\Models\\User".into(),
            id: 1,
            exists: true,
            attributes: vec![item("id", Node::Int { v: 1 }), item("email", s("a@b.test"))],
            relations: vec![],
            hidden: vec![
                item("password", s("hash")),
                item("remember_token", s("tok")),
            ],
            truncated: false,
        }
    }

    #[test]
    fn hidden_attributes_fold_until_revealed() {
        let value = user();
        let masked = rows(&value, &Expansion::default(), false);
        let fold = masked.last().unwrap();
        assert_eq!(fold.path, "0/h");
        assert_eq!(fold.text, "hidden (2) password, remember_token");
        assert!(fold.secret && !fold.expanded);
        assert!(masked.iter().all(|r| !r.text.contains("hash")));
        assert_eq!(node_at(&value, "0/h/0", false), None);

        let shown = rows(&value, &Expansion::default(), true);
        let password = shown.iter().find(|r| r.path == "0/h/0").unwrap();
        assert_eq!(password.text, "\"hash\"");
        assert_eq!(password.access, "->password");
        assert!(password.secret);
        assert_eq!(node_at(&value, "0/h/0", true), Some(&s("hash")));
        assert!(is_secret_path("0/h/1") && !is_secret_path("0/1"));
    }

    #[test]
    fn rows_know_their_access_path_and_tone() {
        let value = list(vec![user()]);
        let mut expansion = Expansion::default();
        expansion.set("0/0", true);
        let rows = rows(&value, &expansion, false);
        let email = rows.iter().find(|r| r.path == "0/0/1").unwrap();
        assert_eq!(email.access, "[0]->email");
        assert_eq!(email.tone, Tone::Str);
        assert_eq!(
            rows.iter().find(|r| r.path == "0/0/0").unwrap().tone,
            Tone::Num
        );
        assert_eq!(node_at(&value, "0/0/1", false), Some(&s("a@b.test")));
        assert_eq!(access_path(&value, "0/0/1", false).unwrap(), "[0]->email");
        assert_eq!(access_path(&value, "0/0/h/0", false), None);
        assert_eq!(
            access_path(&value, "0/0/h/0", true).unwrap(),
            "[0]->password"
        );
    }
}
