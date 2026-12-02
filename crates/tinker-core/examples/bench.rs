//! `cargo run -p tinker-core --example bench -- [project] [code]`: cold vs warm round trips.

use std::time::Duration;
use tinker_core::runtime::{Runtime, RuntimeOptions, TargetSpec};
use tinker_core::storage::Storage;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let spec = match args.get(1).filter(|p| !p.is_empty()) {
        Some(project) => TargetSpec::local(project),
        None => TargetSpec::sandbox(),
    };
    let code = args.get(2).map(String::as_str).unwrap_or("<?php 1 + 1");
    let dir = std::env::temp_dir().join(format!("tinker-rs-bench-{}", std::process::id()));
    for prewarm in [false, true] {
        let options = RuntimeOptions {
            prewarm,
            watch: false,
            ..RuntimeOptions::default()
        };
        let runtime = Runtime::with_options(Storage::at(&dir), options);
        let session = runtime.open(spec.clone()).expect("open");
        for i in 0..6 {
            session.wait_until_warm(Duration::from_secs(30));
            let report = session.run(code).wait();
            let t = &report.summary.timings;
            if let Some(e) = report.output.error() {
                println!("ERR {:?} {}", e.exception.class, e.exception.message);
            }
            if i > 0 {
                println!(
                    "{} total {:>6.1} ms  run {:>6.1} ms  php {:>5.2} ms  spawn->ready {:>6.1} ms  {:?}",
                    if t.warm { "warm" } else { "cold" },
                    t.total.as_secs_f64() * 1e3,
                    t.run.unwrap_or_default().as_secs_f64() * 1e3,
                    t.php_ms.unwrap_or_default(),
                    t.spawn_to_ready.unwrap_or_default().as_secs_f64() * 1e3,
                    report.summary.outcome,
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
