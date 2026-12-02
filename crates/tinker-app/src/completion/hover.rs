//! Hover docs: the signature and docblock of the function, class or member under the pointer,
//! from the same index and introspection answers that completions use.

use super::context::{in_code, is_name_char};
use super::provider::{SharedIndex, SharedSession};
use super::{Index, Item, infer};
use gpui_kit::component::input::{HoverProvider, Rope, RopeExt};
use gpui_kit::{App, AppContext, Result, Task, Window};
use lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Range};
use std::ops::Range as Span;
use tinker_core::introspect::{ClassDoc, Introspector};
use tinker_core::protocol::{Member, MemberKind};

/// What the pointer is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target<'a> {
    /// A name after `->`, `?->` or `::`; the receiver is inferred from the text before `span`.
    Member { span: Span<usize>, name: &'a str },
    /// A function or class name (possibly qualified).
    Name {
        span: Span<usize>,
        name: &'a str,
        call: bool,
    },
}

/// The hover target at byte `offset` of `text`.
pub fn target(text: &str, offset: usize) -> Option<Target<'_>> {
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let mut start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_name_char(*c))
        .last()
        .map_or(offset, |(i, _)| i);
    let end = offset
        + text[offset..]
            .char_indices()
            .find(|(_, c)| !is_name_char(*c))
            .map_or(text.len() - offset, |(i, _)| i);
    if text[..start].ends_with('$') {
        start -= 1;
    }
    let name = text[start..end].trim_end_matches('\\');
    let end = start + name.len();
    let bare = name.trim_start_matches(['$', '\\']);
    if bare.is_empty() || bare.starts_with(|c: char| c.is_ascii_digit()) || !in_code(text, start) {
        return None;
    }
    let lead = text[..start].trim_end();
    if lead.ends_with("->") || lead.ends_with("::") {
        return Some(Target::Member {
            span: start..end,
            name,
        });
    }
    if name.starts_with('$') {
        return None;
    }
    let call = text[end..].trim_start().starts_with('(');
    Some(Target::Name {
        span: start..end,
        name,
        call,
    })
}

pub struct PhpHoverProvider {
    pub index: SharedIndex,
    pub session: SharedSession,
}

impl PhpHoverProvider {
    fn introspector(&self) -> Option<Introspector> {
        self.session.borrow().as_ref()?.introspector().cloned()
    }

    /// Markdown for byte `offset` of `source` with its span: ready when known locally or cached,
    /// else asked of PHP in the background.
    pub fn markdown(
        &self,
        source: &str,
        offset: usize,
        cx: &App,
    ) -> Option<(Span<usize>, Task<Option<String>>)> {
        match target(source, offset)? {
            Target::Member { span, name } => {
                let target = infer::target(source, span.start)?;
                let introspector = self.introspector()?;
                let name = name.to_owned();
                let model = target.model.as_deref();
                if let Some(found) =
                    introspector.cached_members(&target.class, target.is_static, model)
                {
                    let text = member(&found.class, target.is_static, &found.items, &name);
                    return Some((span, Task::ready(text)));
                }
                let task = cx.background_spawn(async move {
                    let model = target.model.as_deref();
                    let found = introspector
                        .members(&target.class, target.is_static, model)
                        .ok()?;
                    member(&found.class, target.is_static, &found.items, &name)
                });
                Some((span, task))
            }
            Target::Name { span, name, call } => {
                let index = self.index.borrow().clone();
                if index.is_keyword(name) {
                    return None;
                }
                let function = index.function(name.trim_start_matches('\\'));
                if call && let Some(item) = function {
                    return Some((span, Task::ready(Some(function_doc(item)))));
                }
                let class = infer::class_name(source, name);
                let known = index.class(&class).and_then(|i| i.fqcn.clone());
                let Some(introspector) = self.introspector() else {
                    let text = known.map(|fqcn| class_doc(&fqcn_only(fqcn)));
                    let text = text.or_else(|| function.map(function_doc));
                    return text.map(|text| (span, Task::ready(Some(text))));
                };
                let fallback = known
                    .map(|fqcn| class_doc(&fqcn_only(fqcn)))
                    .or_else(|| function.map(function_doc));
                if let Some(found) = introspector.cached_class_doc(&class) {
                    return Some((span, Task::ready(Some(class_doc(&found)))));
                }
                let task = cx.background_spawn(async move {
                    match introspector.class_doc(&class) {
                        Ok(found) => Some(class_doc(&found)),
                        Err(_) => fallback,
                    }
                });
                Some((span, task))
            }
        }
    }
}

impl HoverProvider for PhpHoverProvider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let source = text.to_string();
        let Some((span, markdown)) = self.markdown(&source, offset, cx) else {
            return Task::ready(Ok(None));
        };
        let range = Range::new(
            text.offset_to_position(span.start),
            text.offset_to_position(span.end),
        );
        cx.background_spawn(async move {
            Ok(markdown.await.map(|value| Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: Some(range),
            }))
        })
    }
}

fn fqcn_only(class: String) -> ClassDoc {
    ClassDoc {
        class,
        kind: "class".into(),
        doc: None,
        description: None,
    }
}

fn code(signature: &str) -> String {
    format!("```php\n{signature}\n```")
}

fn with_docs<const N: usize>(mut text: String, docs: [Option<&str>; N]) -> String {
    for doc in docs.into_iter().flatten() {
        text.push_str("\n\n");
        text.push_str(doc);
    }
    text
}

/// A built-in or Laravel helper function from the index.
pub fn function_doc(item: &Item) -> String {
    let detail = item.detail.as_deref().unwrap_or(&item.label);
    let (signature, laravel) = match detail.strip_suffix(" · Laravel") {
        Some(signature) => (signature, true),
        None => (detail, false),
    };
    let text = with_docs(
        code(&format!("function {signature}")),
        [item.doc.as_deref()],
    );
    if laravel {
        with_docs(text, [Some("_Laravel helper_")])
    } else {
        text
    }
}

pub fn class_doc(doc: &ClassDoc) -> String {
    with_docs(
        code(&format!("{} {}", doc.kind, doc.class)),
        [doc.doc.as_deref(), doc.description.as_deref()],
    )
}

/// The member `name` of `class` from an introspection answer.
pub fn member(class: &str, is_static: bool, items: &[Member], name: &str) -> Option<String> {
    let found = items
        .iter()
        .find(|m| m.name == name)
        .or_else(|| items.iter().find(|m| m.name.eq_ignore_ascii_case(name)))?;
    let op = if is_static { "::" } else { "->" };
    let detail = found.detail.as_deref().unwrap_or("");
    let name = &found.name;
    let (signature, label) = match found.kind {
        MemberKind::Method => (format!("{class}{op}{name}{detail}"), None),
        MemberKind::Scope => (format!("{class}{op}{name}{detail}"), Some("scope")),
        MemberKind::Relation => (format!("{class}->{name}(): {detail}"), Some("relation")),
        MemberKind::Constant => (format!("{class}::{name} = {detail}"), None),
        MemberKind::Property | MemberKind::Column if detail.is_empty() => {
            (format!("{class}{op}{name}"), None)
        }
        MemberKind::Property => (format!("{class}{op}{name}: {detail}"), None),
        MemberKind::Column => (format!("{class}{op}{name}: {detail}"), Some("column")),
    };
    let label = label.map(|l| format!("_{l}_"));
    Some(with_docs(
        code(&signature),
        [
            label.as_deref(),
            found.doc.as_deref(),
            found.description.as_deref(),
        ],
    ))
}

impl Index {
    /// A function by name (PHP function names ignore case).
    pub fn function(&self, name: &str) -> Option<&Item> {
        self.items
            .iter()
            .find(|i| i.kind == super::Kind::Function && i.label.eq_ignore_ascii_case(name))
    }

    pub fn is_keyword(&self, name: &str) -> bool {
        self.items
            .iter()
            .any(|i| i.kind == super::Kind::Keyword && i.label.eq_ignore_ascii_case(name))
    }

    /// A class by fully qualified name, or by short name (project classes first).
    pub fn class(&self, name: &str) -> Option<&Item> {
        let classes = self.items.iter().filter(|i| i.kind == super::Kind::Class);
        if name.contains('\\') {
            return classes
                .filter(|i| {
                    i.fqcn
                        .as_deref()
                        .is_some_and(|f| f.eq_ignore_ascii_case(name))
                })
                .min_by_key(|i| i.priority);
        }
        classes
            .filter(|i| i.label.eq_ignore_ascii_case(name))
            .min_by_key(|i| i.priority)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::completion::Kind;

    fn at(text: &str, needle: &str) -> Option<Target<'static>> {
        let text: &'static str = Box::leak(text.to_owned().into_boxed_str());
        target(text, text.find(needle).unwrap() + 1)
    }

    fn name(span: Span<usize>, name: &str, call: bool) -> Option<Target<'_>> {
        Some(Target::Name { span, name, call })
    }

    #[test]
    fn finds_the_word_under_the_pointer() {
        assert_eq!(
            at("array_map($f, $a);", "rray"),
            name(0..9, "array_map", true)
        );
        assert_eq!(
            at("$x = new \\App\\Models\\User;", "Models"),
            name(9..25, "\\App\\Models\\User", false)
        );
        assert_eq!(at("User::find(1)", "ser"), name(0..4, "User", false));
        assert_eq!(target("strlen", 6), name(0..6, "strlen", false));
        assert_eq!(at("$users = 1;", "users"), None);
        assert_eq!(at("echo 'array_map';", "rray"), None);
        assert_eq!(at("// array_map", "rray"), None);
        assert_eq!(at("1 + 23", "23"), None);
        assert_eq!(at("f( )", " )"), None);
    }

    #[test]
    fn members_carry_the_chain_before_them() {
        let text = "$u = User::first();\n$u->email;";
        let Some(Target::Member { span, name }) = at(text, "mail") else {
            panic!("no member");
        };
        assert_eq!(name, "email");
        assert_eq!(
            infer::target(text, span.start).unwrap().class,
            "User".to_owned()
        );
        assert!(matches!(
            at("User::where('a', 1)->first();", "irst"),
            Some(Target::Member { name: "first", .. })
        ));
        assert!(matches!(
            at("Foo::$bar;", "bar"),
            Some(Target::Member { name: "$bar", .. })
        ));
        assert!(matches!(
            at("DB::table('x');", "able"),
            Some(Target::Member { name: "table", .. })
        ));
    }

    fn member_of(kind: MemberKind, name: &str, detail: &str, doc: Option<&str>) -> Member {
        Member {
            name: name.into(),
            kind,
            detail: Some(detail.into()),
            doc: doc.map(Into::into),
            description: doc.map(|_| "More.".into()),
            is_static: false,
        }
    }

    #[test]
    fn formats_members_by_kind() {
        let items = [
            member_of(
                MemberKind::Method,
                "save",
                "(array $options = []): bool",
                Some("Save."),
            ),
            member_of(MemberKind::Column, "email", "varchar", None),
        ];
        assert_eq!(
            member("App\\User", false, &items, "save").unwrap(),
            "```php\nApp\\User->save(array $options = []): bool\n```\n\nSave.\n\nMore."
        );
        assert_eq!(
            member("App\\User", false, &items, "email").unwrap(),
            "```php\nApp\\User->email: varchar\n```\n\n_column_"
        );
        assert_eq!(member("App\\User", false, &items, "nope"), None);
    }

    #[test]
    fn formats_functions_and_classes() {
        let builtin = Item::new(Kind::Function, "strlen", 3).detail("strlen(string $string): int");
        assert_eq!(
            function_doc(&builtin),
            "```php\nfunction strlen(string $string): int\n```"
        );
        let mut helper =
            Item::new(Kind::Function, "collect", 3).detail("collect($value = []) · Laravel");
        helper.doc = Some("Create a collection.".into());
        assert_eq!(
            function_doc(&helper),
            "```php\nfunction collect($value = [])\n```\n\nCreate a collection.\n\n_Laravel helper_"
        );
        let index = Index::new([
            builtin,
            Item::class("Illuminate\\Foundation\\Auth\\User", 5),
            Item::class("App\\Models\\User", 2),
        ]);
        assert_eq!(index.function("STRLEN").unwrap().label, "strlen");
        assert_eq!(
            index.class("User").unwrap().fqcn.as_deref(),
            Some("App\\Models\\User")
        );
        assert!(index.class("illuminate\\foundation\\auth\\user").is_some());
    }
}
