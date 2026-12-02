//! Summary and grouping of a run's queries for the Queries tab.

use crate::protocol::Query;
use crate::sql::{self, SqlKind};
use std::collections::HashMap;

/// One query as it ran.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryItem {
    /// Position in the run (0-based).
    pub index: usize,
    pub query: Query,
    /// Took longer than the slow threshold.
    pub slow: bool,
    pub write: bool,
}

/// Queries with the same fingerprint run from the same editor line.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryGroup {
    pub fingerprint: String,
    pub line: Option<u32>,
    pub total_ms: f64,
    /// In run order; at least two.
    pub children: Vec<QueryItem>,
    /// Always true for now: a repeated query from one line is treated as an N+1.
    pub n_plus_one: bool,
}

impl QueryGroup {
    pub fn count(&self) -> usize {
        self.children.len()
    }

    pub fn any_slow(&self) -> bool {
        self.children.iter().any(|q| q.slow)
    }

    pub fn any_write(&self) -> bool {
        self.children.iter().any(|q| q.write)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum QueryRow {
    Single(QueryItem),
    Group(QueryGroup),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Analysis {
    /// Grouped view: groups sit where their first query ran.
    pub rows: Vec<QueryRow>,
    pub total_ms: f64,
    pub slowest_ms: f64,
    /// Number of groups.
    pub repeated: usize,
    /// Number of write queries.
    pub writes: usize,
    items: Vec<QueryItem>,
}

impl Analysis {
    /// Every query in run order (the "In order" view).
    pub fn in_order(&self) -> &[QueryItem] {
        &self.items
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn any_slow(&self) -> bool {
        self.items.iter().any(|q| q.slow)
    }
}

/// Analyses `queries`; a query is slow when it took more than `slow_ms`.
pub fn analyse(queries: &[Query], slow_ms: f64) -> Analysis {
    let items: Vec<QueryItem> = queries
        .iter()
        .enumerate()
        .map(|(index, query)| QueryItem {
            index,
            query: query.clone(),
            slow: query.time_ms > slow_ms,
            write: sql::kind(&query.sql) == SqlKind::Write,
        })
        .collect();

    let fingerprints: Vec<String> = queries.iter().map(|q| sql::fingerprint(&q.sql)).collect();
    let mut members: HashMap<(&str, Option<u32>), Vec<usize>> = HashMap::new();
    for (i, query) in queries.iter().enumerate() {
        members
            .entry((&fingerprints[i], query.line))
            .or_default()
            .push(i);
    }

    let mut rows = Vec::new();
    let mut repeated = 0;
    for (i, query) in queries.iter().enumerate() {
        let group = &members[&(fingerprints[i].as_str(), query.line)];
        if group.len() < 2 {
            rows.push(QueryRow::Single(items[i].clone()));
        } else if group[0] == i {
            repeated += 1;
            let children: Vec<QueryItem> = group.iter().map(|&j| items[j].clone()).collect();
            rows.push(QueryRow::Group(QueryGroup {
                fingerprint: fingerprints[i].clone(),
                line: query.line,
                total_ms: children.iter().map(|q| q.query.time_ms).sum(),
                children,
                n_plus_one: true,
            }));
        }
    }

    Analysis {
        rows,
        total_ms: queries.iter().map(|q| q.time_ms).sum(),
        slowest_ms: queries.iter().map(|q| q.time_ms).fold(0.0, f64::max),
        repeated,
        writes: items.iter().filter(|q| q.write).count(),
        items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(sql: &str, time_ms: f64, line: Option<u32>) -> Query {
        Query {
            sql: sql.into(),
            raw_sql: None,
            bindings: Vec::new(),
            time_ms,
            connection: None,
            line,
        }
    }

    /// Frame B: one users query, ten posts lookups from line 5, one update.
    fn frame_b() -> Vec<Query> {
        let mut queries = vec![q("select * from users limit 10", 1.2, Some(3))];
        for _ in 0..10 {
            queries.push(q(
                "select * from posts where user_id = ? limit 1",
                0.6,
                Some(5),
            ));
        }
        queries.push(q("update users set seen_at = ? where id = ?", 3.4, Some(8)));
        queries
    }

    #[test]
    fn groups_repeats_from_one_line_as_n_plus_one() {
        let analysis = analyse(&frame_b(), 100.0);
        assert_eq!(analysis.rows.len(), 3);
        assert_eq!(analysis.repeated, 1);
        let QueryRow::Group(group) = &analysis.rows[1] else {
            panic!("{:?}", analysis.rows[1]);
        };
        assert_eq!(group.count(), 10);
        assert_eq!(group.line, Some(5));
        assert!(group.n_plus_one);
        assert!((group.total_ms - 6.0).abs() < 1e-9);
        assert_eq!(group.children[0].index, 1);
        assert_eq!(
            group.fingerprint,
            "select * from posts where user_id = ? limit ?"
        );
    }

    #[test]
    fn flags_writes_and_counts_them() {
        let analysis = analyse(&frame_b(), 100.0);
        assert_eq!(analysis.writes, 1);
        let QueryRow::Single(update) = &analysis.rows[2] else {
            panic!();
        };
        assert!(update.write);
        assert_eq!(update.index, 11);
        let QueryRow::Single(first) = &analysis.rows[0] else {
            panic!();
        };
        assert!(!first.write);
    }

    #[test]
    fn totals_and_in_order() {
        let analysis = analyse(&frame_b(), 100.0);
        assert!((analysis.total_ms - 10.6).abs() < 1e-9);
        assert_eq!(analysis.slowest_ms, 3.4);
        assert_eq!(analysis.count(), 12);
        let order: Vec<usize> = analysis.in_order().iter().map(|q| q.index).collect();
        assert_eq!(order, (0..12).collect::<Vec<_>>());
    }

    #[test]
    fn slow_is_strictly_over_the_threshold() {
        let queries = [q("select 1", 100.0, None), q("select 2", 100.5, None)];
        let analysis = analyse(&queries, 100.0);
        let slow: Vec<bool> = analysis.in_order().iter().map(|q| q.slow).collect();
        assert_eq!(slow, [false, true]);
        assert!(analysis.any_slow());
        assert!(!analyse(&queries, 200.0).any_slow());
    }

    #[test]
    fn same_sql_on_different_lines_is_not_grouped() {
        let queries = [
            q("select * from t where id = 1", 1.0, Some(1)),
            q("select * from t where id = 2", 1.0, Some(2)),
        ];
        let analysis = analyse(&queries, 100.0);
        assert_eq!(analysis.repeated, 0);
        assert!(
            analysis
                .rows
                .iter()
                .all(|r| matches!(r, QueryRow::Single(_)))
        );
    }

    #[test]
    fn interleaved_groups_keep_first_position() {
        let queries = [
            q("select a", 1.0, Some(1)),
            q("select b", 1.0, Some(2)),
            q("select a", 1.0, Some(1)),
            q("select b", 1.0, Some(2)),
            q("select c", 1.0, Some(3)),
        ];
        let analysis = analyse(&queries, 100.0);
        let shape: Vec<(usize, usize)> = analysis
            .rows
            .iter()
            .map(|r| match r {
                QueryRow::Single(item) => (item.index, 1),
                QueryRow::Group(g) => (g.children[0].index, g.count()),
            })
            .collect();
        assert_eq!(shape, [(0, 2), (1, 2), (4, 1)]);
        assert_eq!(analysis.repeated, 2);
    }

    #[test]
    fn empty() {
        let analysis = analyse(&[], 100.0);
        assert!(analysis.rows.is_empty());
        assert_eq!(analysis.total_ms, 0.0);
        assert_eq!(analysis.slowest_ms, 0.0);
    }
}
