//! The table view of a list result: cells, sorting, filtering and CSV/JSON export.

use crate::plain;
use serde_json::{Map, Value};
use std::cmp::Ordering;
use tinker_core::protocol::{Item, Node};

#[derive(Debug, Clone, PartialEq)]
pub struct TableData {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Node>>,
    /// Rows in the PHP value; more than `rows.len()` when the runner cut the list short.
    pub total: usize,
    /// `$hidden` model attributes left out of `columns`.
    pub hidden: Vec<String>,
    /// Short display text per cell, lowercased copy for filtering alongside.
    texts: Vec<Vec<String>>,
    search: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub column: usize,
    pub ascending: bool,
}

impl Sort {
    /// Clicking a column sorts by it ascending, then descending, then not at all.
    pub fn cycle(current: Option<Sort>, column: usize) -> Option<Sort> {
        match current {
            Some(s) if s.column == column && s.ascending => Some(Sort {
                column,
                ascending: false,
            }),
            Some(s) if s.column == column => None,
            _ => Some(Sort {
                column,
                ascending: true,
            }),
        }
    }
}

const MAX_CELL_CHARS: usize = 120;

impl TableData {
    /// A table for a list the runner marked with `table: {columns}`.
    pub fn from_node(node: &Node) -> Option<Self> {
        let items = match node {
            Node::Array(items) | Node::Collection { items, .. } => items,
            _ => return None,
        };
        let table = items.table.as_ref()?;
        let columns = table.columns.clone();
        let rows: Vec<Vec<Node>> = items
            .items
            .iter()
            .map(|item| {
                let fields = fields(&item.v);
                columns
                    .iter()
                    .map(|column| {
                        fields
                            .iter()
                            .find(|(k, _)| k == column)
                            .map_or(Node::Null, |(_, v)| (*v).clone())
                    })
                    .collect()
            })
            .collect();
        let texts: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(cell_text).collect())
            .collect();
        let search = texts
            .iter()
            .map(|row| row.join("\u{1f}").to_lowercase())
            .collect();
        Some(Self {
            columns,
            hidden: table.hidden.clone(),
            total: items.count.max(rows.len()),
            rows,
            texts,
            search,
        })
    }

    pub fn row_texts(&self, row: usize) -> &[String] {
        &self.texts[row]
    }

    /// Row indexes matching `filter` (case-insensitive, any cell), in `sort` order.
    pub fn view(&self, sort: Option<Sort>, filter: &str) -> Vec<usize> {
        let filter = filter.trim().to_lowercase();
        let mut rows: Vec<usize> = (0..self.rows.len())
            .filter(|&i| filter.is_empty() || self.search[i].contains(&filter))
            .collect();
        if let Some(sort) = sort.filter(|s| s.column < self.columns.len()) {
            rows.sort_by(|&a, &b| {
                let order = compare(
                    &self.rows[a][sort.column],
                    &self.rows[b][sort.column],
                    &self.texts[a][sort.column],
                    &self.texts[b][sort.column],
                );
                if sort.ascending {
                    order
                } else {
                    order.reverse()
                }
            });
        }
        rows
    }

    /// Row count for the table header: `5,000 rows`, or `42 of 5,000` while filtered.
    pub fn count_label(&self, shown: usize) -> String {
        let loaded = self.rows.len();
        if shown == loaded {
            let plural = if loaded == 1 { "" } else { "s" };
            format!("{} row{plural}", thousands(loaded))
        } else {
            format!("{} of {}", thousands(shown), thousands(loaded))
        }
    }

    /// `Returned 12,000 rows, showing the first 5,000.` when the runner cut the list short.
    pub fn truncation_note(&self) -> Option<String> {
        (self.total > self.rows.len()).then(|| {
            format!(
                "Returned {} rows, showing the first {}.",
                thousands(self.total),
                thousands(self.rows.len())
            )
        })
    }

    /// Display width of each column in characters (header and the first rows), clamped.
    pub fn column_chars(&self) -> Vec<usize> {
        (0..self.columns.len())
            .map(|c| {
                let widest = self
                    .texts
                    .iter()
                    .take(200)
                    .map(|row| row[c].chars().count())
                    .max()
                    .unwrap_or(0);
                widest.max(self.columns[c].chars().count() + 2).clamp(4, 40)
            })
            .collect()
    }

    /// `rows` as CSV with a header line (RFC 4180 quoting, nested values as JSON).
    pub fn csv(&self, rows: &[usize]) -> String {
        let mut out = String::new();
        push_csv_line(&mut out, self.columns.iter().map(String::as_str));
        for &row in rows {
            let cells: Vec<String> = self.rows[row].iter().map(csv_value).collect();
            push_csv_line(&mut out, cells.iter().map(String::as_str));
        }
        out
    }

    /// One row as a pretty JSON object keyed by column.
    pub fn row_json(&self, row: usize) -> String {
        let object: Map<String, Value> = self
            .columns
            .iter()
            .zip(&self.rows[row])
            .map(|(column, node)| (column.clone(), json(node)))
            .collect();
        serde_json::to_string_pretty(&Value::Object(object)).unwrap_or_default()
    }
}

/// What "copy value" puts on the clipboard: strings as they are, other scalars as PHP prints
/// them, containers as pretty JSON.
pub fn copy_text(node: &Node) -> String {
    match node {
        Node::String { v, .. } => v.clone(),
        Node::Null | Node::Bool { .. } | Node::Int { .. } | Node::Float { .. } => {
            crate::plain::value(node)
        }
        Node::DateTime { v, .. } => v.clone(),
        Node::Enum { .. } | Node::Closure { .. } | Node::Resource { .. } | Node::Ref { .. } => {
            crate::plain::value(node)
        }
        _ => serde_json::to_string_pretty(&json(node)).unwrap_or_default(),
    }
}

/// `12000` as `12,000`.
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Byte ranges of `filter` in `text`, ignoring case (none when lowercasing changes lengths).
pub fn match_ranges(text: &str, filter: &str) -> Vec<std::ops::Range<usize>> {
    let filter = filter.trim().to_lowercase();
    let lower = text.to_lowercase();
    if filter.is_empty() || lower.len() != text.len() {
        return Vec::new();
    }
    lower
        .match_indices(&filter)
        .map(|(start, m)| start..start + m.len())
        .filter(|range| text.is_char_boundary(range.start) && text.is_char_boundary(range.end))
        .collect()
}

fn item_fields(items: &[Item]) -> Vec<(String, &Node)> {
    items
        .iter()
        .map(|i| (plain::key_name(&i.k), &i.v))
        .collect()
}

fn fields(node: &Node) -> Vec<(String, &Node)> {
    match node {
        Node::Array(list) => item_fields(&list.items),
        Node::Model { attributes, .. } => item_fields(attributes),
        Node::Object { props, .. } => props.iter().map(|p| (p.name.clone(), &p.v)).collect(),
        _ => Vec::new(),
    }
}

fn short_class(class: &str) -> &str {
    class.rsplit('\\').next().unwrap_or(class)
}

/// Short text for a table cell: scalars as-is, containers as `[n]` / `{n}`, objects by class.
pub fn cell_text(node: &Node) -> String {
    match node {
        Node::Null => "null".into(),
        Node::Bool { v } => v.to_string(),
        Node::Int { v } => v.to_string(),
        Node::Float { v } => plain::float(v),
        Node::String { v, .. } => {
            let one_line: String = v
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(MAX_CELL_CHARS + 1)
                .collect();
            if one_line.chars().count() > MAX_CELL_CHARS {
                let cut: String = one_line.chars().take(MAX_CELL_CHARS - 1).collect();
                format!("{cut}…")
            } else {
                one_line
            }
        }
        Node::Array(items) if items.list => format!("[{}]", items.count),
        Node::Array(items) => format!("{{{}}}", items.count),
        Node::Collection { class, items, .. } => format!("{}[{}]", short_class(class), items.count),
        Node::Model { class, .. } | Node::Object { class, .. } | Node::Ref { class, .. } => {
            short_class(class).to_owned()
        }
        Node::Closure { .. } => "Closure".into(),
        Node::Enum { class, case, .. } => format!("{}::{case}", short_class(class)),
        Node::DateTime { v, .. } => v.strip_suffix(".000000").unwrap_or(v).to_owned(),
        Node::Resource { kind, .. } => format!("resource({kind})"),
    }
}

fn number(node: &Node) -> Option<f64> {
    match node {
        Node::Int { v } => Some(*v as f64),
        Node::Float { v } => v.parse().ok(),
        _ => None,
    }
}

/// Nulls first, numbers numerically, everything else by text (case-insensitive).
fn compare(a: &Node, b: &Node, a_text: &str, b_text: &str) -> Ordering {
    match (a, b) {
        (Node::Null, Node::Null) => Ordering::Equal,
        (Node::Null, _) => Ordering::Less,
        (_, Node::Null) => Ordering::Greater,
        _ => match (number(a), number(b)) {
            (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
            _ => a_text
                .to_lowercase()
                .cmp(&b_text.to_lowercase())
                .then_with(|| a_text.cmp(b_text)),
        },
    }
}

fn csv_value(node: &Node) -> String {
    match node {
        Node::Null => String::new(),
        Node::String { v, .. } => v.clone(),
        Node::DateTime { v, .. } => v.clone(),
        Node::Bool { .. } | Node::Int { .. } | Node::Float { .. } => cell_text(node),
        Node::Enum { value: Some(v), .. } => csv_value(v),
        Node::Enum { .. } | Node::Closure { .. } | Node::Resource { .. } | Node::Ref { .. } => {
            cell_text(node)
        }
        _ => json(node).to_string(),
    }
}

fn push_csv_line<'a>(out: &mut String, cells: impl Iterator<Item = &'a str>) {
    let line: Vec<String> = cells
        .map(|cell| {
            if cell.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", cell.replace('"', "\"\""))
            } else {
                cell.to_owned()
            }
        })
        .collect();
    out.push_str(&line.join(","));
    out.push_str("\r\n");
}

fn items_json(items: &[Item], list: bool) -> Value {
    if list {
        Value::Array(items.iter().map(|i| json(&i.v)).collect())
    } else {
        Value::Object(
            items
                .iter()
                .map(|i| (plain::key_name(&i.k), json(&i.v)))
                .collect(),
        )
    }
}

/// Plain JSON for a value (objects become their properties, refs and closures a label).
pub fn json(node: &Node) -> Value {
    match node {
        Node::Null => Value::Null,
        Node::Bool { v } => Value::Bool(*v),
        Node::Int { v } => Value::from(*v),
        Node::Float { v } => v
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map_or_else(|| Value::String(v.clone()), Value::Number),
        Node::String { v, .. } => Value::String(v.clone()),
        Node::Array(items) | Node::Collection { items, .. } => items_json(&items.items, items.list),
        Node::Model {
            attributes,
            relations,
            ..
        } => {
            let mut object = match items_json(attributes, false) {
                Value::Object(map) => map,
                _ => Map::new(),
            };
            for relation in relations {
                object.insert(plain::key_name(&relation.k), json(&relation.v));
            }
            Value::Object(object)
        }
        Node::Object { props, .. } => {
            Value::Object(props.iter().map(|p| (p.name.clone(), json(&p.v))).collect())
        }
        Node::Enum {
            value: Some(value), ..
        } => json(value),
        Node::DateTime { v, .. } => Value::String(v.clone()),
        _ => Value::String(cell_text(node)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_core::protocol::{Items, Key, Table};

    fn s(v: &str) -> Node {
        Node::String {
            v: v.into(),
            len: v.len(),
            truncated: false,
        }
    }

    fn assoc(pairs: Vec<(&str, Node)>) -> Node {
        Node::Array(Items {
            count: pairs.len(),
            list: false,
            items: pairs
                .into_iter()
                .map(|(k, v)| Item {
                    k: Key::Str(k.into()),
                    v,
                })
                .collect(),
            truncated: false,
            table: None,
        })
    }

    fn list(values: Vec<Node>, columns: Option<&[&str]>) -> Node {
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
            table: columns.map(|c| Table {
                columns: c.iter().map(|c| c.to_string()).collect(),
                hidden: vec![],
            }),
        })
    }

    fn people() -> TableData {
        let row = |id: i64, name: &str, tags: Node| {
            assoc(vec![
                ("id", Node::Int { v: id }),
                ("name", s(name)),
                ("tags", tags),
            ])
        };
        let node = list(
            vec![
                row(10, "bob", list(vec![s("a"), s("b")], None)),
                row(9, "Alice", Node::Null),
                row(100, "carol, \"cc\"", assoc(vec![("x", Node::Int { v: 1 })])),
            ],
            Some(&["id", "name", "tags"]),
        );
        TableData::from_node(&node).unwrap()
    }

    #[test]
    fn only_marked_lists_become_tables() {
        assert!(TableData::from_node(&list(vec![Node::Null], None)).is_none());
        assert!(TableData::from_node(&Node::Int { v: 1 }).is_none());
        let table = people();
        assert_eq!(table.columns, ["id", "name", "tags"]);
        assert_eq!(table.rows.len(), 3);
    }

    #[test]
    fn count_label_marks_filtered_and_truncated_tables() {
        let mut table = people();
        assert_eq!(table.count_label(3), "3 rows");
        assert_eq!(table.count_label(1), "1 of 3");
        assert_eq!(table.truncation_note(), None);
        table.total = 12_000;
        assert_eq!(
            table.truncation_note().unwrap(),
            "Returned 12,000 rows, showing the first 3."
        );
        assert_eq!(thousands(5000), "5,000");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_234_567), "1,234,567");

        let Node::Array(mut items) = list(vec![assoc(vec![("id", Node::Null)])], Some(&["id"]))
        else {
            unreachable!()
        };
        items.count = 40;
        items.truncated = true;
        assert_eq!(TableData::from_node(&Node::Array(items)).unwrap().total, 40);
    }

    #[test]
    fn cells_summarise_nested_values() {
        let table = people();
        assert_eq!(table.row_texts(0), ["10", "bob", "[2]"]);
        assert_eq!(table.row_texts(1)[2], "null");
        assert_eq!(table.row_texts(2)[2], "{1}");
        let model = Node::Model {
            class: "App\\Models\\User".into(),
            id: 1,
            exists: true,
            attributes: vec![],
            relations: vec![],
            hidden: vec![],
            truncated: false,
        };
        assert_eq!(cell_text(&model), "User");
        assert_eq!(cell_text(&s("a\nb")), "a b");
        assert_eq!(
            cell_text(&s(&"x".repeat(500))).chars().count(),
            MAX_CELL_CHARS
        );
    }

    #[test]
    fn sorts_numbers_numerically_and_text_case_insensitively() {
        let table = people();
        let by = |column, ascending| table.view(Some(Sort { column, ascending }), "");
        assert_eq!(by(0, true), [1, 0, 2]);
        assert_eq!(by(0, false), [2, 0, 1]);
        assert_eq!(by(1, true), [1, 0, 2]);
        assert_eq!(by(2, true)[0], 1, "nulls first");
        assert_eq!(table.view(None, ""), [0, 1, 2]);
    }

    #[test]
    fn sort_cycles_through_directions() {
        let asc = Sort::cycle(None, 1);
        assert_eq!(
            asc,
            Some(Sort {
                column: 1,
                ascending: true
            })
        );
        let desc = Sort::cycle(asc, 1);
        assert_eq!(
            desc,
            Some(Sort {
                column: 1,
                ascending: false
            })
        );
        assert_eq!(Sort::cycle(desc, 1), None);
        assert_eq!(Sort::cycle(desc, 0).unwrap().column, 0);
    }

    #[test]
    fn filters_any_cell_case_insensitively() {
        let table = people();
        assert_eq!(table.view(None, "ALI"), [1]);
        assert_eq!(table.view(None, "10"), [0, 2]);
        assert_eq!(table.view(None, " "), [0, 1, 2]);
        assert!(table.view(None, "nobody").is_empty());
    }

    #[test]
    fn filter_matches_are_found_case_insensitively() {
        assert_eq!(match_ranges("ava.price@acme.test", "@ACME"), vec![9..14]);
        assert!(match_ranges("x", "").is_empty());
        assert_eq!(match_ranges("aXa", "a"), [0..1, 2..3]);
    }

    #[test]
    fn hidden_columns_stay_out_until_revealed() {
        let model = Node::Model {
            class: "User".into(),
            id: 1,
            exists: true,
            attributes: vec![Item {
                k: Key::Str("id".into()),
                v: Node::Int { v: 1 },
            }],
            relations: vec![],
            hidden: vec![Item {
                k: Key::Str("password".into()),
                v: s("hash"),
            }],
            truncated: false,
        };
        let Node::Array(mut items) = list(vec![model], Some(&["id"])) else {
            unreachable!()
        };
        items.table.as_mut().unwrap().hidden = vec!["password".into()];
        let node = Node::Array(items);
        let masked = TableData::from_node(&node).unwrap();
        assert_eq!(masked.hidden, ["password"]);
        assert_eq!(masked.row_json(0), "{\n  \"id\": 1\n}");
        assert!(!masked.csv(&[0]).contains("hash"));

        let shown = TableData::from_node(&node.revealed()).unwrap();
        assert_eq!(shown.columns, ["id", "password"]);
        assert!(shown.row_json(0).contains("hash"));
    }

    #[test]
    fn csv_quotes_and_encodes_nested_values() {
        let table = people();
        let expected = concat!(
            "id,name,tags\r\n",
            "10,bob,\"[\"\"a\"\",\"\"b\"\"]\"\r\n",
            "9,Alice,\r\n",
            "100,\"carol, \"\"cc\"\"\",\"{\"\"x\"\":1}\"\r\n",
        );
        assert_eq!(table.csv(&[0, 1, 2]), expected);
    }

    #[test]
    fn row_json_keeps_column_order() {
        let table = people();
        assert_eq!(
            table.row_json(0),
            "{\n  \"id\": 10,\n  \"name\": \"bob\",\n  \"tags\": [\n    \"a\",\n    \"b\"\n  ]\n}"
        );
    }

    #[test]
    fn column_widths_fit_content_within_limits() {
        let table = people();
        assert_eq!(table.column_chars(), [4, 11, 6]);
    }
}
