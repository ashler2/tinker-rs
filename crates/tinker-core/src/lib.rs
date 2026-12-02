//! Code running engine for tinker-rs. No UI dependencies.
//!
//! Start at [`runtime::Runtime`]; see `README.md` in this crate.

pub mod detect;
pub mod environment;
pub mod guard;
pub mod introspect;
pub mod path_env;
pub mod php;
pub mod projects;
pub mod protocol;
pub mod queries;
pub mod runtime;
pub mod snippets;
pub mod sql;
pub mod storage;
pub mod transport;
pub mod watch;
pub mod worker;
pub mod write_scan;

/// PHP shown in a fresh editor.
pub const SAMPLE_CODE: &str =
    "<?php\n\n$greeting = 'Hello from tinker-rs';\n\nstrtoupper($greeting);\n";
