//! `cargo run -p tinker-core --example run -- <php> <code> [project]`: prints each event as JSON.

use std::path::Path;
use std::time::Duration;
use tinker_core::protocol::Config;
use tinker_core::worker::run_once;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let config = Config {
        project: args.get(3).cloned(),
        ..Config::default()
    };
    match run_once(
        Path::new(&args[1]),
        &config,
        &args[2],
        Duration::from_secs(30),
    ) {
        Ok((ready, out)) => {
            println!("{}", serde_json::to_string(&ready).unwrap());
            for event in &out.events {
                println!("{}", serde_json::to_string(event).unwrap());
            }
            for line in &out.raw {
                println!("RAW {line}");
            }
            if !out.stderr.is_empty() {
                println!("STDERR {}", out.stderr);
            }
        }
        Err(e) => println!("ERR {e}"),
    }
}
