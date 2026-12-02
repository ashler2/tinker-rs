//! Command palette entries, query prefixes and fuzzy ranking.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Commands,
    Snippets,
    Projects,
    Connections,
    History,
}

impl Group {
    /// Display order.
    pub const ALL: [Group; 5] = [
        Group::Commands,
        Group::Snippets,
        Group::History,
        Group::Projects,
        Group::Connections,
    ];

    pub fn prefix(self) -> Option<char> {
        match self {
            Group::Commands => None,
            Group::Snippets => Some('#'),
            Group::Projects => Some('/'),
            Group::Connections => Some('@'),
            Group::History => Some('!'),
        }
    }

    /// Group label above its rows.
    pub fn title(self) -> &'static str {
        match self {
            Group::Commands => "Commands",
            Group::Snippets => "Snippets",
            Group::Projects => "Projects",
            Group::Connections => "Connections",
            Group::History => "History",
        }
    }

    /// Footer word for the prefix.
    pub fn noun(self) -> &'static str {
        match self {
            Group::Commands => "commands",
            Group::Snippets => "snippets",
            Group::Projects => "projects",
            Group::Connections => "connections",
            Group::History => "history",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Command(&'static str),
    Snippet(usize),
    Sandbox,
    Project(String),
    Local,
    Connection(usize),
    History(usize),
    /// Run a tab's run `n` again.
    Rerun(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub group: Group,
    pub label: String,
    pub detail: Option<String>,
    /// Shortcut shown on the right for commands.
    pub hint: Option<String>,
    pub target: Target,
}

impl Entry {
    pub fn new(group: Group, label: impl Into<String>, target: Target) -> Self {
        Self {
            group,
            label: label.into(),
            detail: None,
            hint: None,
            target,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into()).filter(|d: &String| !d.is_empty());
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into()).filter(|h: &String| !h.is_empty());
        self
    }

    fn score(&self, pattern: &str) -> Option<i32> {
        let label = score(pattern, &self.label);
        let detail = self
            .detail
            .as_deref()
            .and_then(|d| score(pattern, d))
            .map(|s| s - 20);
        label.max(detail)
    }
}

/// How many matches from each non-command group an unprefixed query shows.
pub const OTHER_GROUP_LIMIT: usize = 3;

/// Splits a leading group prefix (`#`, `/`, `@`, `!`) off the query.
pub fn parse(query: &str) -> (Option<Group>, &str) {
    let query = query.trim_start();
    for group in Group::ALL {
        if let Some(prefix) = group.prefix()
            && let Some(rest) = query.strip_prefix(prefix)
        {
            return (Some(group), rest.trim());
        }
    }
    (None, query.trim())
}

/// Indexes into `entries` to show for `query`, best first.
///
/// A prefix limits the list to that group. Without one, commands come first, followed by the
/// best few matches from each other group once something is typed. Only the newest re-run is
/// listed unless the query names a run (`3`, `#3`, `re-run 3`), which puts that run first.
pub fn search(entries: &[Entry], query: &str) -> Vec<usize> {
    let number = run_number(query);
    let mut out: Vec<usize> = number
        .and_then(|n| entries.iter().position(|e| e.target == Target::Rerun(n)))
        .into_iter()
        .collect();
    match parse(query) {
        (Some(group), text) => out.extend(rank(entries, group, text, usize::MAX)),
        (None, text) => {
            out.extend(rank(entries, Group::Commands, text, usize::MAX));
            if !text.is_empty() {
                for group in &Group::ALL[1..] {
                    out.extend(rank(entries, *group, text, OTHER_GROUP_LIMIT));
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut reruns = 0;
    out.retain(|&i| {
        seen.insert(i)
            && match entries[i].target {
                Target::Rerun(n) if number.is_some() => Some(n) == number,
                Target::Rerun(_) => {
                    reruns += 1;
                    reruns <= RERUN_LIMIT
                }
                _ => true,
            }
    });
    out
}

/// How many `Re-run #n` rows a query that names no run shows.
pub const RERUN_LIMIT: usize = 1;

/// The run a query names: `3`, `#3`, `re-run 3` or `rerun #3`.
pub fn run_number(query: &str) -> Option<u32> {
    let query = query.trim().to_lowercase();
    let rest = ["re-run", "rerun", "re run"]
        .iter()
        .find_map(|p| query.strip_prefix(p))
        .unwrap_or(&query)
        .trim_start();
    let rest = rest.strip_prefix('#').unwrap_or(rest).trim();
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse().ok()
}

fn rank(entries: &[Entry], group: Group, text: &str, limit: usize) -> Vec<usize> {
    let in_group = entries.iter().enumerate().filter(|(_, e)| e.group == group);
    if text.is_empty() {
        return in_group.map(|(i, _)| i).take(limit).collect();
    }
    let mut scored: Vec<(i32, usize)> = in_group
        .filter_map(|(i, e)| {
            let score = e.score(text)?;
            // Commands keep their own order within a tier, so "re" lists Run code before
            // Recent projects, as the palette frame does.
            Some(match group {
                Group::Commands => (-tier(text, &e.label), i),
                _ => (score, i),
            })
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, i)| i).take(limit).collect()
}

/// 0 when the match starts the label, 1 when it starts a later word, 2 for any other match
/// and 3 when only the detail matches.
fn tier(pattern: &str, label: &str) -> i32 {
    let Some(start) = match_start(pattern, label) else {
        return 3;
    };
    let chars: Vec<char> = label.chars().collect();
    let pattern: String = pattern
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let lower = label.to_lowercase();
    if start == 0 {
        0
    } else if lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| !word.is_empty() && word.starts_with(&pattern))
        || !chars[start - 1].is_alphanumeric()
    {
        1
    } else {
        2
    }
}

/// Where the first pattern character lands in a fuzzy match of `label`.
fn match_start(pattern: &str, label: &str) -> Option<usize> {
    score(pattern, label)?;
    let first = pattern
        .chars()
        .find(|c| !c.is_whitespace())?
        .to_lowercase()
        .next()?;
    label
        .chars()
        .position(|c| c.to_lowercase().next() == Some(first))
}

/// Case-insensitive fuzzy score of `pattern` against `text`; `None` when not every pattern
/// character appears in order. Substrings beat scattered matches, and matches at word starts
/// and near the beginning score higher.
pub fn score(pattern: &str, text: &str) -> Option<i32> {
    let pattern: Vec<char> = pattern
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if pattern.is_empty() {
        return Some(0);
    }
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let word_start = |i: usize| {
        i == 0
            || !chars[i - 1].is_alphanumeric()
            || (chars[i - 1].is_lowercase() && chars[i].is_uppercase())
    };
    let length_penalty = (chars.len() as i32).min(100) / 4;

    if let Some(start) = (0..lower.len()).find(|&i| lower[i..].starts_with(&pattern)) {
        let mut total = 1000 - start as i32 * 2 - length_penalty;
        if word_start(start) {
            total += 100;
        }
        return Some(total);
    }

    let mut total = 0;
    let mut from = 0;
    let mut previous: Option<usize> = None;
    for wanted in pattern {
        let at = (from..lower.len()).find(|&i| lower[i] == wanted)?;
        total += 10;
        if word_start(at) {
            total += 30;
        }
        match previous {
            Some(p) if at == p + 1 => total += 20,
            Some(p) => total -= ((at - p - 1) as i32).min(10),
            None => total -= (at as i32).min(20),
        }
        previous = Some(at);
        from = at + 1;
    }
    Some(total - length_penalty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<Entry> {
        vec![
            Entry::new(Group::Commands, "Run code", Target::Command("run")).hint("⌘R"),
            Entry::new(Group::Commands, "New tab", Target::Command("new_tab")),
            Entry::new(Group::Commands, "Close tab", Target::Command("close_tab")),
            Entry::new(Group::Snippets, "Count users", Target::Snippet(0)),
            Entry::new(Group::Snippets, "Recent orders", Target::Snippet(1)),
            Entry::new(Group::Projects, "Sandbox", Target::Sandbox),
            Entry::new(Group::Projects, "shop", Target::Project("/s/shop".into()))
                .detail("~/Sites/shop"),
            Entry::new(Group::Connections, "Local", Target::Local),
            Entry::new(Group::History, "User::count()", Target::History(0)),
        ]
    }

    fn labels(entries: &[Entry], query: &str) -> Vec<String> {
        search(entries, query)
            .into_iter()
            .map(|i| entries[i].label.clone())
            .collect()
    }

    #[test]
    fn parses_prefixes() {
        assert_eq!(parse("#count "), (Some(Group::Snippets), "count"));
        assert_eq!(parse(" / shop"), (Some(Group::Projects), "shop"));
        assert_eq!(parse("@"), (Some(Group::Connections), ""));
        assert_eq!(parse("!user"), (Some(Group::History), "user"));
        assert_eq!(parse("run"), (None, "run"));
    }

    #[test]
    fn empty_query_lists_commands_in_order() {
        assert_eq!(labels(&entries(), ""), ["Run code", "New tab", "Close tab"]);
    }

    #[test]
    fn prefix_limits_to_its_group() {
        let e = entries();
        assert_eq!(labels(&e, "#"), ["Count users", "Recent orders"]);
        assert_eq!(labels(&e, "#ord"), ["Recent orders"]);
        assert_eq!(labels(&e, "/"), ["Sandbox", "shop"]);
        assert_eq!(labels(&e, "@loc"), ["Local"]);
        assert_eq!(labels(&e, "!count"), ["User::count()"]);
    }

    #[test]
    fn plain_query_ranks_commands_then_other_groups() {
        let e = entries();
        assert_eq!(labels(&e, "tab"), ["New tab", "Close tab"]);
        assert_eq!(
            labels(&e, "count"),
            ["Count users", "User::count()"],
            "no command matches, so other groups fill in"
        );
        assert_eq!(labels(&e, "sites"), ["shop"], "details match too");
    }

    #[test]
    fn scores_prefer_substrings_word_starts_and_early_matches() {
        assert!(score("tab", "New tab") > score("nt", "New tab"));
        assert!(score("cl", "Close tab") > score("cl", "Recycle"));
        assert!(score("rc", "Run code") > score("rc", "Recent orders"));
        assert!(score("nt", "New tab").is_some());
        assert_eq!(score("xyz", "New tab"), None);
        assert_eq!(score("ba", "ab"), None);
        assert!(score("RUN", "run code").is_some());
    }

    fn with_runs() -> Vec<Entry> {
        let mut out = Vec::new();
        for command in crate::keymap::COMMANDS {
            out.push(Entry::new(
                Group::Commands,
                command.label,
                Target::Command(command.name),
            ));
            if command.name == "run_selection" {
                for n in (1..=5).rev() {
                    out.push(Entry::new(
                        Group::Commands,
                        format!("Re-run #{n} 10:4{n}"),
                        Target::Rerun(n),
                    ));
                }
            }
        }
        out.push(Entry::new(
            Group::Snippets,
            "Recent users",
            Target::Snippet(0),
        ));
        out.push(Entry::new(Group::Snippets, "Snippet 3", Target::Snippet(1)));
        out
    }

    #[test]
    fn re_lists_run_commands_and_only_the_newest_rerun() {
        let e = with_runs();
        assert_eq!(
            labels(&e, "re")[..6],
            [
                "Run code",
                "Run selection",
                "Re-run #5 10:45",
                "Recent projects",
                "Focus results",
                "Previous tab",
            ]
        );
        assert_eq!(
            labels(&e, "")
                .iter()
                .filter(|l| l.starts_with("Re-run"))
                .count(),
            RERUN_LIMIT
        );
    }

    #[test]
    fn naming_a_run_finds_it() {
        let e = with_runs();
        for query in ["re-run 3", "Re-run #3", "rerun 3", "#3", "3"] {
            let found = labels(&e, query);
            assert_eq!(found[0], "Re-run #3 10:43", "{query}");
            assert_eq!(
                found.iter().filter(|l| l.starts_with("Re-run")).count(),
                1,
                "{query}"
            );
        }
        assert!(labels(&e, "#3").contains(&"Snippet 3".to_owned()));
        assert_eq!(run_number("re-run"), None);
        assert_eq!(run_number("#ord"), None);
    }

    #[test]
    fn other_groups_are_capped() {
        let many: Vec<Entry> = (0..10)
            .map(|i| Entry::new(Group::Snippets, format!("snip {i}"), Target::Snippet(i)))
            .collect();
        assert_eq!(search(&many, "snip").len(), OTHER_GROUP_LIMIT);
        assert_eq!(search(&many, "#snip").len(), 10);
    }
}
