//! Read/write classification and fingerprints for SQL text reported by the runner.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqlKind {
    Read,
    Write,
}

const WRITE_KEYWORDS: &[&str] = &[
    "insert", "update", "delete", "replace", "truncate", "create", "alter", "drop", "rename",
];
const MAIN_KEYWORDS: &[&str] = &[
    "select", "insert", "update", "delete", "replace", "values", "table",
];

/// Whether the statement changes data or schema. `WITH` CTEs are classified by their main
/// statement; `SELECT … FOR UPDATE` is a read.
pub fn kind(sql: &str) -> SqlKind {
    let words = top_level_words(sql);
    let mut words = words.iter().map(String::as_str);
    let first = match words.next() {
        Some("with") => words.find(|w| MAIN_KEYWORDS.contains(w)),
        first => first,
    };
    match first {
        Some(word) if WRITE_KEYWORDS.contains(&word) => SqlKind::Write,
        _ => SqlKind::Read,
    }
}

/// Lowercased keywords and bare identifiers outside parentheses, strings and comments.
fn top_level_words(sql: &str) -> Vec<String> {
    let s = sql.as_bytes();
    let mut words = Vec::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b'-' if s.get(i + 1) == Some(&b'-') => i = line_end(s, i),
            b'#' => i = line_end(s, i),
            b'/' if s.get(i + 1) == Some(&b'*') => i = comment_end(s, i),
            b'\'' | b'"' | b'`' => i = quoted_end(s, i),
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'_') {
                    i += 1;
                }
                if depth == 0 {
                    words.push(sql[start..i].to_ascii_lowercase());
                }
            }
            _ => i += 1,
        }
    }
    words
}

/// Normalised SQL for grouping: lowercase, single spaces, `'strings'`, numbers and `?` become
/// `?`, and `in (?, ?, …)` becomes `in (?)`. Quoted identifiers are kept.
pub fn fingerprint(sql: &str) -> String {
    let s = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut space = false;
    let mut i = 0;
    while i < s.len() {
        let b = s[i];
        if b.is_ascii_whitespace() {
            space = true;
            i += 1;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        let start = i;
        match b {
            b'\'' => {
                i = quoted_end(s, i);
                out.push('?');
            }
            b'"' | b'`' => {
                i = quoted_end(s, i);
                out.push_str(&sql[start..i].to_lowercase());
            }
            b'0'..=b'9' => {
                while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'.') {
                    i += 1;
                }
                out.push('?');
            }
            b if b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 => {
                while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'_' || s[i] >= 0x80)
                {
                    i += 1;
                }
                out.push_str(&sql[start..i].to_lowercase());
            }
            b'(' if ends_with_word(&out, "in") => {
                i += 1;
                match placeholder_list_end(s, i) {
                    Some(end) => {
                        out.push_str("(?)");
                        i = end;
                    }
                    None => out.push('('),
                }
            }
            _ => {
                let len = sql[i..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&sql[i..i + len]);
                i += len;
            }
        }
    }
    out
}

fn ends_with_word(out: &str, word: &str) -> bool {
    let trimmed = out.trim_end();
    trimmed.ends_with(word)
        && !trimmed[..trimmed.len() - word.len()]
            .bytes()
            .next_back()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Index past the `)` when everything up to it is placeholders, literals, commas and spaces.
fn placeholder_list_end(s: &[u8], mut i: usize) -> Option<usize> {
    let mut items = 0;
    loop {
        while s
            .get(i)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b',')
        {
            i += 1;
        }
        match *s.get(i)? {
            b')' => return (items > 0).then_some(i + 1),
            b'?' => i += 1,
            b'\'' => i = quoted_end(s, i),
            b'-' | b'0'..=b'9' => {
                i += 1;
                while s
                    .get(i)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'.')
                {
                    i += 1;
                }
            }
            _ => return None,
        }
        items += 1;
    }
}

fn line_end(s: &[u8], from: usize) -> usize {
    s[from..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(s.len(), |p| p + from)
}

fn comment_end(s: &[u8], from: usize) -> usize {
    s[from + 2..]
        .windows(2)
        .position(|w| w == b"*/")
        .map_or(s.len(), |p| p + from + 4)
}

/// Index past the closing quote; handles backslash escapes and doubled quotes.
fn quoted_end(s: &[u8], from: usize) -> usize {
    let quote = s[from];
    let mut i = from + 1;
    while i < s.len() {
        match s[i] {
            b'\\' if quote == b'\'' => i += 2,
            c if c == quote && s.get(i + 1) == Some(&quote) => i += 2,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    s.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes() {
        for sql in [
            "insert into users (name) values (?)",
            "UPDATE `orders` SET paid = 1",
            "delete from \"users\" where id = ?",
            "replace into t values (1)",
            "truncate table orders",
            "create table t (id int)",
            "ALTER TABLE t ADD c int",
            "drop table if exists t",
            "rename table a to b",
        ] {
            assert_eq!(kind(sql), SqlKind::Write, "{sql}");
        }
    }

    #[test]
    fn reads() {
        for sql in [
            "select * from users",
            "select * from orders where id = ? for update",
            "select 'delete' as x",
            "show tables",
            "pragma foreign_keys",
            "explain select 1",
            "",
        ] {
            assert_eq!(kind(sql), SqlKind::Read, "{sql}");
        }
    }

    #[test]
    fn leading_comments_and_whitespace() {
        assert_eq!(
            kind("  \n\t-- note\n/* hi */ # x\n DELETE FROM t"),
            SqlKind::Write
        );
        assert_eq!(kind("/* delete */ select 1"), SqlKind::Read);
        assert_eq!(kind("(select 1) union (select 2)"), SqlKind::Read);
    }

    #[test]
    fn ctes_use_the_main_statement() {
        assert_eq!(
            kind("with recent as (delete from logs returning *) select * from recent"),
            SqlKind::Read
        );
        assert_eq!(
            kind("WITH a AS (SELECT 1), b (x) AS (SELECT 2) UPDATE t SET c = 1"),
            SqlKind::Write
        );
        assert_eq!(
            kind("with recursive n as (select 1 union all select n+1 from n) select * from n"),
            SqlKind::Read
        );
    }

    #[test]
    fn fingerprint_normalises() {
        assert_eq!(
            fingerprint("SELECT *  FROM `users`\n WHERE id = 42 AND name = 'O''Brien' AND x = ?"),
            "select * from `users` where id = ? and name = ? and x = ?"
        );
        assert_eq!(
            fingerprint("select * from \"Posts\" where score > 1.5"),
            "select * from \"posts\" where score > ?"
        );
    }

    #[test]
    fn fingerprint_collapses_in_lists() {
        let a = fingerprint("select * from t where id in (?, ?, ?)");
        let b = fingerprint("select * from t where id IN (1,2)");
        assert_eq!(a, "select * from t where id in (?)");
        assert_eq!(a, b);
        assert_eq!(
            fingerprint("select * from t where id in (select id from u)"),
            "select * from t where id in (select id from u)"
        );
        assert_eq!(
            fingerprint("select min(a) from t1"),
            "select min(a) from t1"
        );
    }

    #[test]
    fn same_query_different_values_share_a_fingerprint() {
        assert_eq!(
            fingerprint("select * from posts where user_id = 1 limit 1"),
            fingerprint("select * from posts where user_id = 27 limit 1")
        );
    }
}
