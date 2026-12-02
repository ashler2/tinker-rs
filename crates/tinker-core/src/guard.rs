//! Whether to confirm a run before it starts.

use crate::environment::Environment;
use crate::write_scan::WriteHit;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guard {
    /// Run straight away.
    None,
    /// A sheet confirmed with ↵.
    Light,
    /// A dialog that needs the host typed in.
    Typed,
}

/// The confirmation a run needs.
///
/// Production: possible writes always need the typed confirm; otherwise only the first run per
/// connection per launch gets the light sheet. Staging: destructive calls need the typed confirm,
/// other writes the light one only when `confirm_writes` is on. Local never asks.
pub fn decide(
    env: Environment,
    first_run_this_launch: bool,
    hits: &[WriteHit],
    confirm_writes: bool,
) -> Guard {
    match env {
        Environment::Local => Guard::None,
        Environment::Production if !hits.is_empty() => Guard::Typed,
        Environment::Production if first_run_this_launch => Guard::Light,
        Environment::Production => Guard::None,
        Environment::Staging if hits.iter().any(|h| h.destructive) => Guard::Typed,
        Environment::Staging if !hits.is_empty() && confirm_writes => Guard::Light,
        Environment::Staging => Guard::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Environment::*;

    fn hit(destructive: bool) -> WriteHit {
        WriteHit {
            line: 1,
            call: "x".into(),
            destructive,
        }
    }

    #[test]
    fn decision_table() {
        let none: &[WriteHit] = &[];
        let write = &[hit(false)][..];
        let destructive = &[hit(false), hit(true)][..];
        #[rustfmt::skip]
        let cases = [
            (Production, true, none, false, Guard::Light),
            (Production, false, none, false, Guard::None),
            (Production, false, none, true, Guard::None),
            (Production, true, write, false, Guard::Typed),
            (Production, false, write, false, Guard::Typed),
            (Production, false, destructive, false, Guard::Typed),
            (Staging, true, none, true, Guard::None),
            (Staging, true, write, false, Guard::None),
            (Staging, false, write, true, Guard::Light),
            (Staging, false, destructive, false, Guard::Typed),
            (Staging, true, destructive, true, Guard::Typed),
            (Local, true, none, true, Guard::None),
            (Local, true, write, true, Guard::None),
            (Local, true, destructive, true, Guard::None),
        ];
        for (env, first, hits, confirm, expected) in cases {
            assert_eq!(
                decide(env, first, hits, confirm),
                expected,
                "{env:?} first={first} hits={hits:?} confirm={confirm}"
            );
        }
    }
}
