//! What the caret is completing: the word before it, and whether it is in code at all.

use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Site<'a> {
    /// A name (`arr`, `App\Mo`, `$us`) that starts at byte `start`.
    Word { start: usize, word: &'a str },
    /// After `->`, `?->` or `::`.
    Member { start: usize, word: &'a str },
    /// In a string or comment, or not after a name.
    Nothing,
}

pub fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\\' || !c.is_ascii()
}

/// The completion site at byte `offset` of `text`.
pub fn site(text: &str, offset: usize) -> Site<'_> {
    if offset > text.len() || !text.is_char_boundary(offset) || !in_code(text, offset) {
        return Site::Nothing;
    }
    let before = &text[..offset];
    let mut start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_name_char(*c))
        .last()
        .map_or(offset, |(i, _)| i);
    if before[..start].ends_with('$') && !before[start..].contains('\\') {
        start -= 1;
    }
    let word = &text[start..offset];
    if word
        .trim_start_matches('$')
        .starts_with(|c: char| c.is_ascii_digit())
    {
        return Site::Nothing;
    }
    let lead = before[..start].trim_end();
    if lead.ends_with("->") || lead.ends_with("::") {
        return Site::Member { start, word };
    }
    Site::Word { start, word }
}

/// Whether byte `offset` is in PHP code rather than inside a string, comment or heredoc.
pub fn in_code(text: &str, offset: usize) -> bool {
    let b = text.as_bytes();
    let end = offset.min(b.len());
    let mut i = 0;
    while i < end {
        match b[i] {
            q @ (b'\'' | b'"' | b'`') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                if i >= end {
                    return false;
                }
                i += 1;
            }
            b'#' if b.get(i + 1) != Some(&b'[') => match line_end(b, i) {
                Some(next) if next < end => i = next,
                _ => return false,
            },
            b'/' if b.get(i + 1) == Some(&b'/') => match line_end(b, i) {
                Some(next) if next < end => i = next,
                _ => return false,
            },
            b'/' if b.get(i + 1) == Some(&b'*') => match find(b, i + 2, b"*/") {
                Some(close) if close + 2 <= end => i = close + 2,
                _ => return false,
            },
            b'<' if b[i..].starts_with(b"<<<") => match heredoc_end(text, i) {
                Some(next) if next <= end => i = next,
                _ => return false,
            },
            _ => i += 1,
        }
    }
    true
}

fn line_end(b: &[u8], from: usize) -> Option<usize> {
    find(b, from, b"\n")
}

fn find(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    b.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// Byte offset just past the closing marker of the heredoc/nowdoc opening at `at`.
fn heredoc_end(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at + 3..];
    let line_len = rest.find('\n')?;
    let id = rest[..line_len].trim().trim_matches(['\'', '"']);
    if id.is_empty() || !id.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let mut pos = at + 3 + line_len + 1;
    for line in text[pos..].split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(after) = trimmed.strip_prefix(id)
            && !after.starts_with(|c: char| c.is_alphanumeric() || c == '_')
        {
            return Some(pos + (line.len() - trimmed.len()) + id.len());
        }
        pos += line.len();
    }
    None
}

/// `$names` used in `text`, except the one being typed at `skip` (its start).
pub fn variables(text: &str, skip: Option<usize>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (i, _) in text.match_indices('$') {
        if Some(i) == skip {
            continue;
        }
        let name: String = text[i + 1..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || !c.is_ascii())
            .collect();
        if name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
            out.insert(format!("${name}"));
        }
    }
    out
}

/// Removes editor-snippet tab stops: `${1:text}` -> `text`, `${2}` and `$0` -> nothing.
pub fn strip_placeholders(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            rest = &after[digits..];
            continue;
        }
        if let Some(inner) = after.strip_prefix('{') {
            let digits = inner.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0
                && let Some(close) = matching_brace(&inner[digits..])
            {
                let body = &inner[digits..digits + close];
                out.push_str(&strip_placeholders(body.strip_prefix(':').unwrap_or("")));
                rest = &inner[digits + close + 1..];
                continue;
            }
        }
        out.push('$');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn matching_brace(text: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some(i),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_end(text: &str) -> Site<'_> {
        site(text, text.len())
    }

    #[test]
    fn finds_the_word_before_the_caret() {
        assert_eq!(
            at_end("<?php\narr"),
            Site::Word {
                start: 6,
                word: "arr"
            }
        );
        assert_eq!(
            at_end("x(App\\Mo"),
            Site::Word {
                start: 2,
                word: "App\\Mo"
            }
        );
        assert_eq!(
            at_end("\\Illu"),
            Site::Word {
                start: 0,
                word: "\\Illu"
            }
        );
        assert_eq!(
            at_end("echo $us"),
            Site::Word {
                start: 5,
                word: "$us"
            }
        );
        assert_eq!(at_end("f("), Site::Word { start: 2, word: "" });
        assert_eq!(at_end("1 + 12"), Site::Nothing);
        assert_eq!(
            site("strlen", 3),
            Site::Word {
                start: 0,
                word: "str"
            }
        );
    }

    #[test]
    fn members_are_their_own_site() {
        assert_eq!(
            at_end("$user->na"),
            Site::Member {
                start: 7,
                word: "na"
            }
        );
        assert_eq!(at_end("$user?->"), Site::Member { start: 8, word: "" });
        assert_eq!(
            at_end("User::wh"),
            Site::Member {
                start: 6,
                word: "wh"
            }
        );
        assert_eq!(
            at_end("Foo::$ba"),
            Site::Member {
                start: 5,
                word: "$ba"
            }
        );
    }

    #[test]
    fn strings_and_comments_are_skipped() {
        assert_eq!(at_end("'arr"), Site::Nothing);
        assert_eq!(at_end("\"it's arr"), Site::Nothing);
        assert_eq!(
            at_end("'a\\'b' . arr"),
            Site::Word {
                start: 9,
                word: "arr"
            }
        );
        assert_eq!(at_end("// arr"), Site::Nothing);
        assert_eq!(at_end("# arr"), Site::Nothing);
        assert_eq!(
            at_end("#[Attr]\narr"),
            Site::Word {
                start: 8,
                word: "arr"
            }
        );
        assert_eq!(
            at_end("// x\narr"),
            Site::Word {
                start: 5,
                word: "arr"
            }
        );
        assert_eq!(at_end("/* arr"), Site::Nothing);
        assert_eq!(
            at_end("/* x */ arr"),
            Site::Word {
                start: 8,
                word: "arr"
            }
        );
        assert_eq!(at_end("$s = <<<EOT\nhello arr"), Site::Nothing);
        assert_eq!(
            at_end("$s = <<<'EOT'\nhi\n  EOT;\narr"),
            Site::Word {
                start: 24,
                word: "arr"
            }
        );
    }

    #[test]
    fn collects_variables() {
        let vars = variables("$users = 1; $u2 = $users; $x", Some(26));
        assert_eq!(
            vars.into_iter().collect::<Vec<_>>(),
            ["$u2", "$users"].map(String::from)
        );
        assert!(variables("$1 $", None).is_empty());
    }

    #[test]
    fn strips_snippet_placeholders() {
        assert_eq!(
            strip_placeholders("foreach (${1:$items} as $item) {$0}"),
            "foreach ($items as $item) {}"
        );
        assert_eq!(strip_placeholders("a${2}b$1c"), "abc");
        assert_eq!(strip_placeholders("${1:{${2:x}}}"), "{x}");
        assert_eq!(strip_placeholders("\"{$a} ${b}\" $"), "\"{$a} ${b}\" $");
    }
}
