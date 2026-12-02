//! Editor completions: the candidate index, where the caret is and how matches are ranked.
//! The editor glue is in [`provider`].

pub mod context;
pub mod hover;
pub mod infer;
pub mod provider;
pub mod sources;

use context::Site;
use std::collections::HashSet;
use tinker_core::protocol::{Member, MemberKind};

/// Most suggestions returned for one request.
pub const LIMIT: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Keyword,
    Function,
    Constant,
    Class,
    Snippet,
    Variable,
    Method,
    Property,
    Column,
    Relation,
    Scope,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub label: String,
    pub kind: Kind,
    pub detail: Option<String>,
    /// Docblock summary.
    pub doc: Option<String>,
    /// Inserted instead of `label`.
    pub insert: Option<String>,
    /// Fully qualified name of a class.
    pub fqcn: Option<String>,
    /// Lower sorts first among equally good matches.
    pub priority: u8,
    lower: String,
    fqcn_lower: Option<String>,
}

impl Item {
    pub fn new(kind: Kind, label: impl Into<String>, priority: u8) -> Self {
        let label = label.into();
        Self {
            lower: label.to_lowercase(),
            label,
            kind,
            detail: None,
            doc: None,
            insert: None,
            fqcn: None,
            priority,
            fqcn_lower: None,
        }
    }

    /// A class shown by its short name, with the full name as detail.
    pub fn class(fqcn: &str, priority: u8) -> Self {
        let fqcn = fqcn.trim_start_matches('\\');
        Self::class_named(fqcn.rsplit('\\').next().unwrap_or(fqcn), fqcn, priority)
    }

    /// A class under another name (a facade alias such as `DB`).
    pub fn class_named(label: &str, fqcn: &str, priority: u8) -> Self {
        let fqcn = fqcn.trim_start_matches('\\');
        let mut item = Self::new(Kind::Class, label, priority).detail(fqcn);
        item.fqcn_lower = Some(fqcn.to_lowercase());
        item.fqcn = Some(fqcn.to_owned());
        item
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into()).filter(|d: &String| !d.is_empty());
        self
    }

    pub fn insert(mut self, insert: impl Into<String>) -> Self {
        self.insert = Some(insert.into());
        self
    }

    pub fn insert_text(&self) -> &str {
        self.insert.as_deref().unwrap_or(&self.label)
    }
}

/// Every static candidate for one tab.
#[derive(Debug, Default)]
pub struct Index {
    items: Vec<Item>,
}

impl Index {
    /// Drops duplicates (same kind, label and detail); earlier items win.
    pub fn new(items: impl IntoIterator<Item = Item>) -> Self {
        let mut seen = HashSet::new();
        let items = items
            .into_iter()
            .filter(|i| seen.insert((i.kind, i.label.clone(), i.detail.clone())))
            .collect();
        Self { items }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }
}

/// Suggestions for the word that starts at `start` and ends at the caret.
#[derive(Debug, PartialEq)]
pub struct Completion {
    pub start: usize,
    pub items: Vec<Item>,
}

/// Ranked suggestions from a class's members for the `word` typed after `->` / `::`.
pub fn members(found: &[Member], is_static: bool, word: &str) -> Vec<Item> {
    let mut items: Vec<Item> = found
        .iter()
        .map(|member| {
            let (kind, priority) = match member.kind {
                MemberKind::Column => (Kind::Column, 0),
                MemberKind::Relation => (Kind::Relation, 1),
                MemberKind::Scope => (Kind::Scope, 1),
                MemberKind::Property => (Kind::Property, 2),
                MemberKind::Method => (Kind::Method, 3),
                MemberKind::Constant => (Kind::Constant, 3),
            };
            let mut item = Item::new(kind, &member.name, priority);
            item.detail = member.detail.clone().filter(|d| !d.is_empty());
            item.doc = member.doc.clone();
            let callable = matches!(kind, Kind::Method | Kind::Scope);
            if callable && item.detail.as_deref().is_some_and(|d| d.starts_with("()")) {
                item.insert = Some(format!("{}()", member.name));
            }
            item
        })
        .collect();
    if is_static {
        items.push(Item::new(Kind::Keyword, "class", 4).detail("class name"));
    }
    rank(&Index::new(items).items, word, Field::Label)
}

/// Superglobals offered after `$` even before they appear in the code.
const SUPERGLOBALS: [&str; 9] = [
    "$GLOBALS",
    "$_SERVER",
    "$_GET",
    "$_POST",
    "$_FILES",
    "$_COOKIE",
    "$_SESSION",
    "$_REQUEST",
    "$_ENV",
];

/// Suggestions at byte `offset`. `invoked` is an explicit request (Ctrl+Space), which also
/// works on an empty or one-letter word; typing needs two letters, one after `$`, or a `\`.
pub fn complete(index: &Index, text: &str, offset: usize, invoked: bool) -> Option<Completion> {
    let Site::Word { start, word } = context::site(text, offset) else {
        return None;
    };
    let name = word.trim_start_matches(['$', '\\']);
    let typed_enough = word.ends_with('\\')
        || name.chars().count() >= 2
        || (word.starts_with('$') && !name.is_empty());
    if !invoked && !typed_enough {
        return None;
    }
    let items = if word.starts_with('$') {
        let vars: Vec<Item> = context::variables(text, Some(start))
            .into_iter()
            .chain(SUPERGLOBALS.map(String::from))
            .map(|v| Item::new(Kind::Variable, v, 0))
            .collect();
        rank(&Index::new(vars).items, word, Field::Label)
    } else if word.contains('\\') {
        let qualified = word.trim_start_matches('\\');
        let lead = if word.starts_with('\\') { "\\" } else { "" };
        rank(&index.items, qualified, Field::Fqcn)
            .into_iter()
            .map(|item| {
                let fqcn = item.fqcn.clone().unwrap_or_default();
                Item {
                    insert: Some(format!("{lead}{fqcn}")),
                    label: fqcn,
                    ..item
                }
            })
            .collect()
    } else {
        rank(&index.items, word, Field::Label)
    };
    (!items.is_empty()).then_some(Completion { start, items })
}

#[derive(Clone, Copy)]
enum Field {
    Label,
    Fqcn,
}

impl Field {
    fn of(self, item: &Item) -> Option<(&str, &str)> {
        match self {
            Field::Label => Some((&item.label, &item.lower)),
            Field::Fqcn => Some((item.fqcn.as_deref()?, item.fqcn_lower.as_deref()?)),
        }
    }
}

/// Exact-case prefix matches, then other prefix matches (shortest, then by priority), then
/// fuzzy matches by the palette's scorer; at most [`LIMIT`].
fn rank(items: &[Item], query: &str, field: Field) -> Vec<Item> {
    let lower = query.to_lowercase();
    let mut prefix: Vec<(bool, usize, u8, &str, &Item)> = Vec::new();
    for item in items {
        let Some((text, text_lower)) = field.of(item) else {
            continue;
        };
        if text_lower.starts_with(&lower) {
            let exact = text.starts_with(query);
            prefix.push((!exact, text.len(), item.priority, text, item));
        }
    }
    prefix.sort_unstable_by(|a, b| (a.0, a.1, a.2, a.3).cmp(&(b.0, b.1, b.2, b.3)));
    let mut out: Vec<Item> = prefix
        .into_iter()
        .take(LIMIT)
        .map(|p| p.4.clone())
        .collect();
    if out.len() >= LIMIT || lower.chars().count() < 2 {
        return out;
    }
    let mut fuzzy: Vec<(i32, u8, &str, &Item)> = items
        .iter()
        .filter_map(|item| {
            let (text, text_lower) = field.of(item)?;
            if text_lower.starts_with(&lower) || !subsequence(&lower, text_lower) {
                return None;
            }
            let score = crate::palette::score(query, text)?;
            Some((score, item.priority, text, item))
        })
        .collect();
    fuzzy.sort_unstable_by(|a, b| (b.0, a.1, a.2).cmp(&(a.0, b.1, b.2)));
    out.extend(
        fuzzy
            .into_iter()
            .take(LIMIT - out.len())
            .map(|f| f.3.clone()),
    );
    out
}

fn subsequence(pattern: &str, text: &str) -> bool {
    let mut text = text.bytes();
    pattern.bytes().all(|p| text.any(|t| t == p))
}

/// The Laravel fixture app: `TINKER_FIXTURE`, else `target/fixtures/laravel`.
#[cfg(test)]
pub fn laravel_fixture() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("TINKER_FIXTURE").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/laravel"),
        std::path::PathBuf::from,
    );
    let found = path.join("artisan").exists();
    if !found {
        eprintln!("skipping: Laravel fixture missing at {}", path.display());
    }
    found.then(|| tinker_core::runtime::canonical_project(&path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Index {
        Index::new([
            Item::new(Kind::Keyword, "array", 1),
            Item::new(Kind::Function, "array_map", 2),
            Item::new(Kind::Function, "array_filter", 2),
            Item::new(Kind::Function, "in_array", 2),
            Item::new(Kind::Function, "usleep", 2),
            Item::new(Kind::Keyword, "use", 1),
            Item::class("App\\Models\\User", 2),
            Item::class("Illuminate\\Foundation\\Auth\\User", 4),
            Item::class("Database\\Factories\\UserFactory", 2),
            Item::class("Illuminate\\Support\\Arr", 4),
        ])
    }

    fn labels(found: Option<Completion>) -> Vec<String> {
        found
            .map(|c| c.items.into_iter().map(|i| i.label).collect())
            .unwrap_or_default()
    }

    #[test]
    fn prefix_matches_come_first_then_fuzzy() {
        let found = labels(complete(&index(), "arr", 3, false));
        assert_eq!(
            found,
            ["array", "array_map", "array_filter", "Arr", "in_array"]
        );
    }

    #[test]
    fn matching_case_wins_and_priority_breaks_ties() {
        let found = complete(&index(), "Use", 3, false).unwrap();
        let first = &found.items[0];
        assert_eq!(first.label, "User");
        assert_eq!(first.detail.as_deref(), Some("App\\Models\\User"));
        assert_eq!(
            found.items[1].detail.as_deref(),
            Some("Illuminate\\Foundation\\Auth\\User")
        );
        assert_eq!(found.items[2].label, "UserFactory");
        assert_eq!(found.items[3].label, "use");
    }

    #[test]
    fn typing_needs_two_letters_but_invoking_does_not() {
        assert_eq!(complete(&index(), "a", 1, false), None);
        assert!(complete(&index(), "a", 1, true).is_some());
        assert_eq!(complete(&index(), "x(", 2, true).unwrap().start, 2);
    }

    #[test]
    fn namespaces_match_and_insert_full_names() {
        let found = complete(&index(), "\\App\\M", 6, false).unwrap();
        assert_eq!(found.start, 0);
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].label, "App\\Models\\User");
        assert_eq!(found.items[0].insert_text(), "\\App\\Models\\User");
        assert!(complete(&index(), "Illuminate\\", 11, false).is_some());
    }

    #[test]
    fn variables_come_from_the_code() {
        let text = "$users = []; $count = 1;\n$u";
        let found = labels(complete(&index(), text, text.len(), false));
        assert_eq!(found[0], "$users");
        assert!(!found.contains(&"$u".to_owned()));
        let text = "$users = []; $";
        assert!(complete(&index(), text, text.len(), false).is_none());
        assert!(complete(&index(), text, text.len(), true).is_some());
    }

    #[test]
    fn nothing_in_strings_comments_or_after_members() {
        assert_eq!(complete(&index(), "'arr", 4, true), None);
        assert_eq!(complete(&index(), "// arr", 6, true), None);
        assert_eq!(complete(&index(), "$x->arr", 7, true), None);
        assert_eq!(complete(&index(), "Foo::arr", 8, true), None);
    }

    #[test]
    fn results_are_capped() {
        let many = Index::new((0..200).map(|i| Item::new(Kind::Function, format!("fn_{i}"), 2)));
        assert_eq!(complete(&many, "fn", 2, false).unwrap().items.len(), LIMIT);
        assert_eq!(complete(&many, "f9", 2, false).unwrap().items.len(), 38);
    }

    #[test]
    fn members_rank_columns_first_and_call_empty_methods() {
        let member = |name: &str, kind, detail: &str| Member {
            name: name.into(),
            kind,
            detail: Some(detail.into()),
            doc: None,
            description: None,
            is_static: false,
        };
        let found = [
            member("email", MemberKind::Column, "varchar"),
            member("emailVerified", MemberKind::Method, "(): bool"),
            member("save", MemberKind::Method, "(array $options = []): bool"),
            member("posts", MemberKind::Relation, "HasMany"),
        ];
        let items = members(&found, false, "em");
        assert_eq!(items[0].kind, Kind::Column);
        assert_eq!(items[1].insert_text(), "emailVerified()");
        assert!(
            members(&found, false, "")
                .iter()
                .all(|i| i.label != "class")
        );
        let save = members(&found, true, "sa");
        assert_eq!(save[0].insert_text(), "save");
        assert!(
            members(&found, true, "cla")
                .iter()
                .any(|i| i.label == "class")
        );
    }

    #[test]
    fn duplicates_are_dropped() {
        let index = Index::new([
            Item::class("App\\Models\\User", 2),
            Item::class("App\\Models\\User", 4),
        ]);
        assert_eq!(index.len(), 1);
        assert_eq!(index.items[0].priority, 2);
    }
}
