//! The editor's completion provider: ranks [`super::Index`] synchronously on each request.

use super::{Index, Item, Kind};
use gpui_kit::component::input::{CompletionProvider, Rope, RopeExt};
use gpui_kit::{App, Global, Result, Task, Window};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, Range, TextEdit,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// The `autocomplete` setting: suggest while typing. Ctrl+Space works either way.
pub struct Autocomplete(pub bool);

impl Global for Autocomplete {}

fn enabled(cx: &App) -> bool {
    cx.try_global::<Autocomplete>().is_none_or(|a| a.0)
}

/// A tab's index, replaced when a fresh build finishes.
pub type SharedIndex = Rc<RefCell<Arc<Index>>>;

pub struct PhpCompletionProvider {
    pub index: SharedIndex,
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
        found
            .items
            .into_iter()
            .enumerate()
            .map(|(rank, item)| lsp_item(item, rank, range))
            .collect()
    }
}

fn lsp_item(item: Item, rank: usize, range: Range) -> CompletionItem {
    let kind = match item.kind {
        Kind::Keyword => CompletionItemKind::KEYWORD,
        Kind::Function => CompletionItemKind::FUNCTION,
        Kind::Constant => CompletionItemKind::CONSTANT,
        Kind::Class => CompletionItemKind::CLASS,
        Kind::Snippet => CompletionItemKind::SNIPPET,
        Kind::Variable => CompletionItemKind::VARIABLE,
    };
    CompletionItem {
        text_edit: Some(CompletionTextEdit::Edit(TextEdit {
            range,
            new_text: item.insert_text().to_owned(),
        })),
        label: item.label,
        kind: Some(kind),
        detail: item.detail,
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
        let items = if invoked || enabled(cx) {
            self.items(text, offset, invoked)
        } else {
            Vec::new()
        };
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
        let mut chars = new_text.chars();
        let single = chars.next().filter(|_| chars.next().is_none());
        single.is_some_and(|c| super::context::is_name_char(c) || c == '$') && enabled(cx)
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
