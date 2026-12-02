//! The editor's completion provider: ranks [`super::Index`] synchronously on each request, and
//! asks the target's introspection worker about members after `->` / `::` (async on first use).

use super::context::{self, Site};
use super::{Index, Item, Kind, infer};
use gpui_kit::component::input::{CompletionProvider, Rope, RopeExt};
use gpui_kit::{App, AppContext, Global, Result, Task, Window};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, Documentation, Range, TextEdit,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use tinker_core::runtime::Session;

/// The `autocomplete` setting: suggest while typing. Ctrl+Space works either way.
pub struct Autocomplete(pub bool);

impl Global for Autocomplete {}

fn enabled(cx: &App) -> bool {
    cx.try_global::<Autocomplete>().is_none_or(|a| a.0)
}

/// A tab's index, replaced when a fresh build finishes.
pub type SharedIndex = Rc<RefCell<Arc<Index>>>;

/// A tab's session, once open (member completions need its introspector).
pub type SharedSession = Rc<RefCell<Option<Arc<Session>>>>;

pub struct PhpCompletionProvider {
    pub index: SharedIndex,
    pub session: SharedSession,
}

impl PhpCompletionProvider {
    /// The response for `text` at byte `offset`.
    pub fn items(&self, text: &Rope, offset: usize, invoked: bool) -> Vec<CompletionItem> {
        let index = self.index.borrow().clone();
        let source = text.to_string();
        let Some(found) = super::complete(&index, &source, offset, invoked) else {
            return Vec::new();
        };
        let range = Range::new(
            text.offset_to_position(found.start),
            text.offset_to_position(offset),
        );
        lsp_items(found.items, range)
    }

    /// Member suggestions at a `->` / `::` site: ready when cached, else asked of PHP.
    pub fn member_items(&self, text: &Rope, offset: usize, cx: &App) -> Task<Vec<CompletionItem>> {
        let source = text.to_string();
        let Site::Member { start, word } = context::site(&source, offset) else {
            return Task::ready(Vec::new());
        };
        let session = self.session.borrow().clone();
        let (Some(session), Some(target)) = (session, infer::target(&source, start)) else {
            return Task::ready(Vec::new());
        };
        let Some(introspector) = session.introspector().cloned() else {
            return Task::ready(Vec::new());
        };
        let range = Range::new(
            text.offset_to_position(start),
            text.offset_to_position(offset),
        );
        let word = word.to_owned();
        let model = target.model.as_deref();
        if let Some(found) = introspector.cached_members(&target.class, target.is_static, model) {
            return Task::ready(lsp_items(
                super::members(&found.items, target.is_static, &word),
                range,
            ));
        }
        cx.background_spawn(async move {
            let model = target.model.as_deref();
            match introspector.members(&target.class, target.is_static, model) {
                Ok(found) => {
                    lsp_items(super::members(&found.items, target.is_static, &word), range)
                }
                Err(_) => Vec::new(),
            }
        })
    }
}

fn lsp_items(items: Vec<Item>, range: Range) -> Vec<CompletionItem> {
    items
        .into_iter()
        .enumerate()
        .map(|(rank, item)| lsp_item(item, rank, range))
        .collect()
}

fn lsp_item(item: Item, rank: usize, range: Range) -> CompletionItem {
    let kind = match item.kind {
        Kind::Keyword => CompletionItemKind::KEYWORD,
        Kind::Function => CompletionItemKind::FUNCTION,
        Kind::Constant => CompletionItemKind::CONSTANT,
        Kind::Class => CompletionItemKind::CLASS,
        Kind::Snippet => CompletionItemKind::SNIPPET,
        Kind::Variable => CompletionItemKind::VARIABLE,
        Kind::Method => CompletionItemKind::METHOD,
        Kind::Property => CompletionItemKind::PROPERTY,
        Kind::Column => CompletionItemKind::FIELD,
        Kind::Relation => CompletionItemKind::REFERENCE,
        Kind::Scope => CompletionItemKind::FUNCTION,
    };
    CompletionItem {
        text_edit: Some(CompletionTextEdit::Edit(TextEdit {
            range,
            new_text: item.insert_text().to_owned(),
        })),
        label: item.label,
        kind: Some(kind),
        detail: item.detail,
        documentation: item.doc.map(Documentation::String),
        sort_text: Some(format!("{rank:03}")),
        ..Default::default()
    }
}

impl CompletionProvider for PhpCompletionProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let invoked = trigger.trigger_kind == CompletionTriggerKind::INVOKED;
        if !invoked && !enabled(cx) {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        let members = self.member_items(text, offset, cx);
        let items = self.items(text, offset, invoked);
        cx.background_spawn(async move {
            let members = members.await;
            Ok(CompletionResponse::Array(if members.is_empty() {
                items
            } else {
                members
            }))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
        !new_text.is_empty()
            && (new_text
                .chars()
                .all(|c| super::context::is_name_char(c) || c == '$')
                || new_text.ends_with('>')
                || new_text.ends_with(':'))
            && enabled(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_replace_the_word_in_utf16_positions() {
        let index = Index::new([Item::class("App\\Models\\User", 2)]);
        let provider = PhpCompletionProvider {
            index: Rc::new(RefCell::new(Arc::new(index))),
            session: SharedSession::default(),
        };
        let text = Rope::from("$é = 1;\nfoo(Us");
        let items = provider.items(&text, text.len(), false);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, Some(CompletionItemKind::CLASS));
        let Some(CompletionTextEdit::Edit(edit)) = &items[0].text_edit else {
            panic!("no edit");
        };
        assert_eq!(edit.new_text, "User");
        assert_eq!((edit.range.start.line, edit.range.start.character), (1, 4));
        assert_eq!((edit.range.end.line, edit.range.end.character), (1, 6));
    }
}
