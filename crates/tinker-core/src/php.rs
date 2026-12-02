//! The embedded PHP side: the `-r` loader and the runner script it evals.

use std::sync::OnceLock;

/// One-liner for `php -r`. Reads one frame (the runner) from stdin and evals it.
///
/// It contains no quotes, `$` or spaces, so it can be passed as a plain argv entry (local,
/// `docker exec`) or inside single quotes in a remote shell command (`ssh host "php -r '<loader>'"`).
pub const LOADER: &str = include_str!("../../../php/loader.txt").trim_ascii_end();

/// Runner sources in load order; each starts with `<?php` (stripped when joined).
const SOURCES: [&str; 8] = [
    include_str!("../../../php/protocol.php"),
    include_str!("../../../php/code.php"),
    include_str!("../../../php/serializer.php"),
    include_str!("../../../php/capture.php"),
    include_str!("../../../php/drivers.php"),
    include_str!("../../../php/aliases.php"),
    include_str!("../../../php/introspect.php"),
    include_str!("../../../php/runner.php"),
];

/// The runner as one eval-able script (no open tag). Send it as the first stdin frame.
pub fn runner_script() -> &'static str {
    static SCRIPT: OnceLock<String> = OnceLock::new();
    SCRIPT.get_or_init(|| {
        SOURCES
            .iter()
            .map(|source| source.strip_prefix("<?php").unwrap_or(source))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_is_shell_safe() {
        assert!(!LOADER.is_empty());
        assert!(
            !LOADER.contains(['\'', '"', '$', ' ', '\n', '`', '\\']),
            "{LOADER}"
        );
    }

    #[test]
    fn runner_has_no_open_tags() {
        let script = runner_script();
        assert!(!script.lines().any(|line| line.starts_with("<?php")));
        assert!(script.trim_end().ends_with("Runner::main();"));
    }
}
