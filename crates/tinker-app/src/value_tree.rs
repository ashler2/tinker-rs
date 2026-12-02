//! Flattens a value tree into display rows for the collapsible result view.

use crate::plain;
use std::collections::HashMap;
use tinker_core::protocol::{Item, Items, Node, Visibility};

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
}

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

pub fn rows(node: &Node, expansion: &Expansion) -> Vec<Row> {
    let mut out = Vec::new();
    push(&mut out, node, None, None, "0".into(), 0, 1, expansion);
    out
}

struct Child<'a> {
    key: String,
    visibility: Option<&'static str>,
    node: &'a Node,
}

#[allow(clippy::too_many_arguments)]
fn push(
    out: &mut Vec<Row>,
    node: &Node,
    key: Option<String>,
    visibility: Option<&'static str>,
    path: String,
    depth: usize,
    siblings: usize,
    expansion: &Expansion,
) {
    let children = children(node);
    let expandable = !children.is_empty();
    let expanded = expandable && expansion.is_expanded(&path, default_expanded(depth, siblings));
    let (badge, class, text) = describe(node);
    out.push(Row {
        path: path.clone(),
        depth,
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
        more: None,
    });
    if expanded {
        let count = children.len();
        let limit = expansion.limit(&path);
        for (i, child) in children.into_iter().enumerate().take(limit) {
            push(
                out,
                child.node,
                Some(child.key),
                child.visibility,
                format!("{path}/{i}"),
                depth + 1,
                count,
                expansion,
            );
        }
        if count > limit {
            out.push(Row {
                path: format!("{path}/more"),
                depth: depth + 1,
                key: None,
                visibility: None,
                badge: "",
                class: None,
                text: format!(
                    "Show {} more ({} hidden)",
                    CHILD_PAGE.min(count - limit),
                    count - limit
                ),
                expandable: false,
                expanded: false,
                truncated: None,
                object_id: None,
                ref_id: None,
                more: Some(count - limit),
            });
        }
    }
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

fn items_children(items: &[Item]) -> Vec<Child<'_>> {
    items
        .iter()
        .map(|item| Child {
            key: plain::key_name(&item.k),
            visibility: None,
            node: &item.v,
        })
        .collect()
}

fn children(node: &Node) -> Vec<Child<'_>> {
    match node {
        Node::Array(items) | Node::Collection { items, .. } => items_children(&items.items),
        Node::Model {
            attributes,
            relations,
            ..
        } => {
            let mut out = items_children(attributes);
            out.extend(items_children(relations));
            out
        }
        Node::Object { props, .. } => props
            .iter()
            .map(|p| Child {
                key: p.name.clone(),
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
    use tinker_core::protocol::{Key, Prop};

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
        let rows = rows(&Node::Int { v: 2 }, &Expansion::default());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].badge, "int");
        assert_eq!(rows[0].text, "2");
        assert!(!rows[0].expandable);
    }

    #[test]
    fn default_depth_opens_root_and_small_children() {
        let small = list(vec![list(vec![Node::Null]), list(vec![Node::Null])]);
        let rows_small = rows(&small, &Expansion::default());
        assert_eq!(rows_small.len(), 5);
        assert_eq!(rows_small[0].text, "2 items");
        assert!(rows_small[1].expanded);
        assert_eq!(rows_small[2].path, "0/0/0");
        assert_eq!(rows_small[2].depth, 2);

        let big = list((0..5).map(|_| list(vec![Node::Null])).collect());
        let rows_big = rows(&big, &Expansion::default());
        assert_eq!(rows_big.len(), 6);
        assert!(rows_big[1].expandable && !rows_big[1].expanded);
    }

    #[test]
    fn toggling_overrides_the_default() {
        let value = list(vec![list(vec![Node::Null])]);
        let mut expansion = Expansion::default();
        expansion.set("0", false);
        assert_eq!(rows(&value, &expansion).len(), 1);
        expansion.set("0", true);
        expansion.set("0/0", false);
        let rows = rows(&value, &expansion);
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
        let rows = rows(&value, &Expansion::default());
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
        let rows = rows(&value, &Expansion::default());
        assert_eq!(rows[0].truncated.as_deref(), Some("truncated"));
        assert_eq!(rows[0].text, "500 items");
        assert!(!rows[0].expandable);

        let partial = list((0..3).map(|v| Node::Int { v }).collect());
        let Node::Array(mut items) = partial else {
            unreachable!()
        };
        items.count = 12_000;
        items.truncated = true;
        let partial = super::rows(&Node::Array(items), &Expansion::default());
        assert_eq!(partial[0].truncated.as_deref(), Some("showing 3 of 12000"));
    }

    #[test]
    fn long_containers_page_their_children() {
        let value = list((0..5000).map(|v| Node::Int { v }).collect());
        let mut expansion = Expansion::default();
        let shown = rows(&value, &expansion);
        assert_eq!(shown.len(), 1 + CHILD_PAGE + 1);
        let more = shown.last().unwrap();
        assert_eq!(more.more, Some(5000 - CHILD_PAGE));
        assert_eq!(more.path, "0/more");
        assert_eq!(more.text, "Show 100 more (4900 hidden)");

        expansion.show_more("0");
        assert_eq!(rows(&value, &expansion).len(), 1 + 2 * CHILD_PAGE + 1);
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
        let rows = rows(&value, &expansion);
        assert!(
            rows.iter()
                .any(|r| r.path == path && r.object_id == Some(7))
        );
    }
}
