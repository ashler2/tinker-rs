mod app;
mod cli;
mod state;
mod views;

use clap::Parser;
use std::time::Instant;

fn main() {
    let started = Instant::now();
    let cli = cli::Cli::parse();

    match cli.smoke {
        Some(code) => cli::run_smoke(code, cli.project),
        None => app::run(started),
    }
}
