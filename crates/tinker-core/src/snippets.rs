//! Snippet files: `*.php` with an optional leading docblock carrying `@label` and `@description`.
//!
//! ```php
//! <?php
//! /**
//!  * @label Latest users
//!  * @description The five newest accounts
//!  */
//! User::latest()->take(5)->get();
//! ```

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnippetScope {
    /// The app's config dir.
    Global,
    /// A project's `.tinker-rs/snippets` or `.tinkerwell/snippets`.
    Project,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    /// `@label`, else the file name without `.php`.
    pub label: String,
    pub description: Option<String>,
    /// File contents without the docblock (keeps `<?php`).
    pub code: String,
    pub path: PathBuf,
    pub scope: SnippetScope,
}

/// Every `*.php` file directly in `dir` (missing dir = none), unsorted.
pub fn load_dir(dir: &Path, scope: SnippetScope) -> Vec<Snippet> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "php") && p.is_file())
        .filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            let name = path.file_stem()?.to_string_lossy().into_owned();
            Some(parse(&name, &text, path, scope))
        })
        .collect()
}

/// Parses one snippet file's text.
pub fn parse(name: &str, text: &str, path: PathBuf, scope: SnippetScope) -> Snippet {
    let (doc, code) = split_docblock(text);
    let mut label = None;
    let mut description: Option<String> = None;
    let mut in_description = false;
    for line in doc.lines() {
        let line = line.trim().trim_start_matches("/**").trim_end_matches("*/");
        let line = line.trim().trim_start_matches('*').trim();
        if let Some(rest) = line.strip_prefix("@label") {
            label = Some(rest.trim().to_owned()).filter(|l| !l.is_empty());
            in_description = false;
        } else if let Some(rest) = line.strip_prefix("@description") {
            description = Some(rest.trim().to_owned());
            in_description = true;
        } else if line.starts_with('@') || line.is_empty() {
            in_description = false;
        } else if in_description && let Some(d) = description.as_mut() {
            d.push(' ');
            d.push_str(line);
        }
    }
    Snippet {
        label: label.unwrap_or_else(|| name.to_owned()),
        description: description.filter(|d| !d.is_empty()),
        code,
        path,
        scope,
    }
}

/// Writes `code` as a new snippet file in `dir` (named after `label`, never overwriting).
pub fn save(dir: &Path, label: &str, code: &str) -> std::io::Result<PathBuf> {
    let label = label.trim();
    let mut stem: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    stem = stem
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if stem.is_empty() {
        stem = "snippet".into();
    }
    std::fs::create_dir_all(dir)?;
    let mut path = dir.join(format!("{stem}.php"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.php"));
        n += 1;
    }
    let body = code.trim_start();
    let body = body.strip_prefix("<?php").unwrap_or(body).trim_start();
    let label = label.replace("*/", "");
    std::fs::write(&path, format!("<?php\n/**\n * @label {label}\n */\n{body}"))?;
    Ok(path)
}

/// Splits off the first docblock if it is the first thing after `<?php`.
fn split_docblock(text: &str) -> (&str, String) {
    let (open, rest) = match text.trim_start().strip_prefix("<?php") {
        Some(rest) => ("<?php", rest),
        None => ("", text.trim_start()),
    };
    let body = rest.trim_start();
    if body.starts_with("/**")
        && let Some(end) = body.find("*/")
    {
        let doc = &body[..end + 2];
        let after = body[end + 2..].trim_start_matches([' ', '\t', '\r', '\n']);
        let code = if open.is_empty() {
            after.to_owned()
        } else {
            format!("{open}\n\n{after}")
        };
        return (doc, code);
    }
    ("", text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Storage;

    fn snippet(name: &str, text: &str) -> Snippet {
        parse(name, text, PathBuf::from(name), SnippetScope::Global)
    }

    #[test]
    fn parses_label_and_description() {
        let s = snippet(
            "latest",
            "<?php\n/**\n * @label Latest users\n * @description The five newest\n *   accounts\n * @author me\n */\nUser::latest()->take(5)->get();\n",
        );
        assert_eq!(s.label, "Latest users");
        assert_eq!(s.description.as_deref(), Some("The five newest accounts"));
        assert_eq!(s.code, "<?php\n\nUser::latest()->take(5)->get();\n");
    }

    #[test]
    fn single_line_docblock_and_no_open_tag() {
        let s = snippet("x", "/** @label One liner */\n1 + 1;");
        assert_eq!(s.label, "One liner");
        assert_eq!(s.description, None);
        assert_eq!(s.code, "1 + 1;");
    }

    #[test]
    fn without_docblock_uses_file_name() {
        let text = "<?php\n// just code\n$x = 1;\n/** @label not this */\n";
        let s = snippet("plain", text);
        assert_eq!(s.label, "plain");
        assert_eq!(s.description, None);
        assert_eq!(s.code, text);
    }

    #[test]
    fn saved_snippets_round_trip_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let first = save(
            dir.path(),
            "Latest users!",
            "<?php\n\nUser::latest()->first();",
        )
        .unwrap();
        let second = save(dir.path(), "Latest users!", "1;").unwrap();
        assert_eq!(first.file_name().unwrap(), "latest-users.php");
        assert_eq!(second.file_name().unwrap(), "latest-users-2.php");
        let loaded = load_dir(dir.path(), SnippetScope::Global);
        assert_eq!(loaded.len(), 2);
        let s = loaded.iter().find(|s| s.path == first).unwrap();
        assert_eq!(s.label, "Latest users!");
        assert_eq!(s.code, "<?php\n\nUser::latest()->first();");
    }

    #[test]
    fn storage_lists_project_then_global_snippets() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::at(dir.path().join("store"));
        let project = dir.path().join("app");
        let write = |path: PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            project.join(".tinker-rs/snippets/b.php"),
            "<?php /** @label Beta */ 2;",
        );
        write(project.join(".tinkerwell/snippets/a.php"), "<?php 1;");
        write(project.join(".tinker-rs/snippets/notes.txt"), "ignored");
        write(storage.global_snippets_dir().join("g.php"), "<?php 3;");

        let labels: Vec<_> = storage
            .snippets(Some(&project))
            .into_iter()
            .map(|s| (s.label, s.scope))
            .collect();
        assert_eq!(
            labels,
            [
                ("a".to_owned(), SnippetScope::Project),
                ("Beta".to_owned(), SnippetScope::Project),
                ("g".to_owned(), SnippetScope::Global),
            ]
        );
        assert_eq!(storage.snippets(None).len(), 1);
    }
}
