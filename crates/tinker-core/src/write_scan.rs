//! Finds calls in PHP code that probably write to the database, ignoring comments and strings.
//!
//! This is a heuristic: it reports "possible writes", never proof that code is read-only.

/// A write-like call in the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteHit {
    /// 1-based line of the method name.
    pub line: u32,
    /// The method as written, prefixed with its class for static calls (`update`, `Order::truncate`).
    pub call: String,
    /// Destroys data or schema (`truncate`, `forceDelete`, `DB::statement`, `Schema::drop*`, ...).
    pub destructive: bool,
}

const WRITES: &[&str] = &[
    "update",
    "save",
    "delete",
    "destroy",
    "upsert",
    "firstorcreate",
    "updateorcreate",
    "updateorinsert",
    "increment",
    "decrement",
    "touch",
    "push",
    "attach",
    "detach",
];
const WRITE_PREFIXES: &[&str] = &["insert", "create", "sync"];
const DESTRUCTIVE: &[&str] = &["truncate", "forcedelete", "dropifexists"];

/// Write-like calls in `code`, in source order.
pub fn scan(code: &str) -> Vec<WriteHit> {
    let tokens = tokenize(code);
    let mut hits = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let Tok::Ident(name) = &token.tok else {
            continue;
        };
        if !matches!(tokens.get(i + 1).map(|t| &t.tok), Some(Tok::LParen)) {
            continue;
        }
        let class = match i.checked_sub(1).map(|p| &tokens[p].tok) {
            Some(Tok::Arrow) => None,
            Some(Tok::DoubleColon) => match i.checked_sub(2).map(|p| &tokens[p].tok) {
                Some(Tok::Ident(class)) => Some(class.rsplit('\\').next().unwrap_or(class)),
                _ => Some(""),
            },
            _ => continue,
        };
        if let Some(destructive) = classify(class, name) {
            let call = match class {
                Some(class) if !class.is_empty() => format!("{class}::{name}"),
                _ => name.clone(),
            };
            hits.push(WriteHit {
                line: token.line,
                call,
                destructive,
            });
        }
    }
    hits
}

/// `Some(destructive)` for a write call, `None` otherwise. `class` is `Some` for `::` calls.
fn classify(class: Option<&str>, method: &str) -> Option<bool> {
    let method = method.to_ascii_lowercase();
    let class = class.map(str::to_ascii_lowercase);
    match class.as_deref() {
        Some("db") if method == "statement" || method == "unprepared" => return Some(true),
        Some("schema") if method.starts_with("drop") => return Some(true),
        Some("artisan") if method == "call" => return Some(false),
        _ => {}
    }
    if DESTRUCTIVE.contains(&method.as_str()) {
        Some(true)
    } else if WRITES.contains(&method.as_str())
        || WRITE_PREFIXES.iter().any(|p| method.starts_with(p))
    {
        Some(false)
    } else {
        None
    }
}

#[derive(Debug, PartialEq)]
enum Tok {
    Ident(String),
    Arrow,
    DoubleColon,
    LParen,
    Other,
}

struct Token {
    tok: Tok,
    line: u32,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident(b: u8) -> bool {
    is_ident_start(b) || b.is_ascii_digit()
}

/// Code tokens only: comments, strings, heredocs and variables are skipped. Qualified names
/// (`\App\Models\User`) come out as one identifier.
fn tokenize(code: &str) -> Vec<Token> {
    let s = code.as_bytes();
    let mut tokens = Vec::new();
    let mut line = 1u32;
    let mut i = 0;
    let newlines =
        |from: usize, to: usize| s[from..to].iter().filter(|&&b| b == b'\n').count() as u32;
    while i < s.len() {
        let b = s[i];
        let start = i;
        match b {
            b'\n' => {
                line += 1;
                i += 1;
                continue;
            }
            b'#' if s.get(i + 1) == Some(&b'[') => i += 1,
            b'#' => {
                i = line_end(s, i);
                continue;
            }
            b'/' if s.get(i + 1) == Some(&b'/') => {
                i = line_end(s, i);
                continue;
            }
            b'/' if s.get(i + 1) == Some(&b'*') => {
                i = find(s, i + 2, b"*/").map_or(s.len(), |e| e + 2);
            }
            b'\'' | b'"' | b'`' => i = string_end(s, i),
            b'<' if s[i..].starts_with(b"<<<") => match heredoc_end(s, i) {
                Some(end) => i = end,
                None => {
                    tokens.push(Token {
                        tok: Tok::Other,
                        line,
                    });
                    i += 3;
                }
            },
            b'$' if s.get(i + 1).is_some_and(|&c| is_ident_start(c)) => {
                i += 1;
                while i < s.len() && is_ident(s[i]) {
                    i += 1;
                }
                tokens.push(Token {
                    tok: Tok::Other,
                    line,
                });
            }
            b'-' if s.get(i + 1) == Some(&b'>') => {
                tokens.push(Token {
                    tok: Tok::Arrow,
                    line,
                });
                i += 2;
            }
            b':' if s.get(i + 1) == Some(&b':') => {
                tokens.push(Token {
                    tok: Tok::DoubleColon,
                    line,
                });
                i += 2;
            }
            b'(' => {
                tokens.push(Token {
                    tok: Tok::LParen,
                    line,
                });
                i += 1;
            }
            _ if b == b'\\' || is_ident_start(b) => {
                while i < s.len() && (is_ident(s[i]) || s[i] == b'\\') {
                    i += 1;
                }
                let name = String::from_utf8_lossy(&s[start..i]).into_owned();
                tokens.push(Token {
                    tok: Tok::Ident(name),
                    line,
                });
            }
            _ if b.is_ascii_whitespace() => i += 1,
            _ => {
                tokens.push(Token {
                    tok: Tok::Other,
                    line,
                });
                i += 1;
            }
        }
        if i > start + 1 {
            line += newlines(start, i);
        }
    }
    tokens
}

fn find(s: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    s.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// Index of the `\n` ending a `//` or `#` comment (or the end of the code).
fn line_end(s: &[u8], from: usize) -> usize {
    s[from..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(s.len(), |p| p + from)
}

/// Index just past the closing quote of the string starting at `from`.
fn string_end(s: &[u8], from: usize) -> usize {
    let quote = s[from];
    let mut i = from + 1;
    while i < s.len() {
        match s[i] {
            b'\\' => i += 2,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    s.len()
}

/// Index just past a heredoc/nowdoc's closing identifier, or `None` if `<<<` doesn't start one.
fn heredoc_end(s: &[u8], from: usize) -> Option<usize> {
    let mut i = from + 3;
    while s.get(i).is_some_and(|&b| b == b' ' || b == b'\t') {
        i += 1;
    }
    let quote = s.get(i).copied().filter(|&b| b == b'\'' || b == b'"');
    if quote.is_some() {
        i += 1;
    }
    let id_start = i;
    while s.get(i).is_some_and(|&b| is_ident(b)) {
        i += 1;
    }
    let id = &s[id_start..i];
    if id.is_empty() || !is_ident_start(id[0]) {
        return None;
    }
    if let Some(q) = quote {
        if s.get(i) != Some(&q) {
            return None;
        }
        i += 1;
    }
    if s.get(i) == Some(&b'\r') {
        i += 1;
    }
    if s.get(i) != Some(&b'\n') {
        return None;
    }
    let mut pos = i + 1;
    while pos < s.len() {
        let mut j = pos;
        while s.get(j).is_some_and(|&b| b == b' ' || b == b'\t') {
            j += 1;
        }
        if s[j..].starts_with(id) && !s.get(j + id.len()).is_some_and(|&b| is_ident(b)) {
            return Some(j + id.len());
        }
        pos = line_end(s, pos) + 1;
    }
    Some(s.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calls(code: &str) -> Vec<(u32, String, bool)> {
        scan(code)
            .into_iter()
            .map(|h| (h.line, h.call, h.destructive))
            .collect()
    }

    #[test]
    fn finds_method_call_on_its_line() {
        let code = "<?php\n$o->update(['paid' => true]);\n";
        assert_eq!(calls(code), [(2, "update".into(), false)]);
    }

    #[test]
    fn properties_and_lookalikes_are_not_calls() {
        assert!(scan("$o->updated_at;\n$o->update;\n$o->updatedAt();").is_empty());
        assert!(scan("update($x); $delete();").is_empty());
        assert_eq!(calls("$o?->delete();"), [(1, "delete".into(), false)]);
    }

    #[test]
    fn comments_and_strings_are_skipped() {
        let code = r#"<?php
// $user->delete();
# $user->delete();
/* $user->delete();
   $user->delete(); */
$a = '$user->delete()';
$b = "it's $user->delete()";
$c = `ls ->delete()`;
$d = 'esc \' ->delete()';
#[Attribute] $e->save();
"#;
        assert_eq!(calls(code), [(10, "save".into(), false)]);
    }

    #[test]
    fn heredoc_and_nowdoc_are_skipped() {
        let code = "<?php\n$a = <<<SQL\n  ->delete()\n  SQL;\n$b = <<<'TXT'\n->delete()\nTXT;\n$c = <<<\"X\"\n->delete()\nX;\n$o->save();";
        assert_eq!(calls(code), [(11, "save".into(), false)]);
    }

    #[test]
    fn heredoc_closing_needs_a_whole_identifier() {
        let code = "$a = <<<END\nENDING ->delete()\nEND;\n$o->touch();";
        assert_eq!(calls(code), [(4, "touch".into(), false)]);
    }

    #[test]
    fn static_calls_carry_the_class() {
        assert_eq!(
            calls("Order::truncate();\n\\App\\Models\\User::create([]);"),
            [
                (1, "Order::truncate".into(), true),
                (2, "User::create".into(), false)
            ]
        );
    }

    #[test]
    fn destructive_calls() {
        let code = "DB::statement('x');\n\\Illuminate\\Support\\Facades\\DB::unprepared('y');\nSchema::drop('t');\nSchema::dropColumns('t', []);\n$s->dropIfExists('t');\n$u->forceDelete();";
        let hits = scan(code);
        assert_eq!(hits.len(), 6);
        assert!(hits.iter().all(|h| h.destructive), "{hits:?}");
        assert_eq!(hits[1].call, "DB::unprepared");
    }

    #[test]
    fn facade_calls_only_count_for_their_class() {
        assert!(scan("$x->statement('a'); Http::call(); $table->drop();").is_empty());
        assert_eq!(
            calls("Artisan::call('migrate');"),
            [(1, "Artisan::call".into(), false)]
        );
    }

    #[test]
    fn write_list_and_prefixes() {
        for method in [
            "update",
            "save",
            "delete",
            "destroy",
            "insert",
            "insertGetId",
            "insertOrIgnore",
            "upsert",
            "create",
            "createMany",
            "firstOrCreate",
            "updateOrCreate",
            "updateOrInsert",
            "increment",
            "decrement",
            "touch",
            "push",
            "sync",
            "syncWithoutDetaching",
            "attach",
            "detach",
        ] {
            let hits = scan(&format!("$m->{method}();"));
            assert_eq!(hits.len(), 1, "{method}");
            assert!(!hits[0].destructive, "{method}");
        }
        for method in [
            "first", "get", "find", "where", "updated", "saved", "pushed",
        ] {
            assert!(scan(&format!("$m->{method}();")).is_empty(), "{method}");
        }
    }

    #[test]
    fn multi_line_chains_report_the_method_line() {
        let code = "<?php\n\nUser::query()\n    ->where('active', false)\n    ->delete();\n\n/*\n*/\nPost::where('x', 1)\n  ->update(['y' => 2]);";
        assert_eq!(
            calls(code),
            [(5, "delete".into(), false), (10, "update".into(), false)]
        );
    }

    #[test]
    fn method_names_are_case_insensitive() {
        assert_eq!(calls("$m->Delete();"), [(1, "Delete".into(), false)]);
        assert!(calls("db::STATEMENT('x');")[0].2);
    }

    #[test]
    fn whitespace_before_the_paren_is_allowed() {
        assert_eq!(calls("$m->delete ();"), [(1, "delete".into(), false)]);
    }

    #[test]
    fn unterminated_constructs_do_not_panic() {
        for code in [
            "'abc", "\"abc\\", "/* x", "<<<", "<<<A", "<<<A\n", "$", "->", "::",
        ] {
            let _ = scan(code);
        }
    }
}
