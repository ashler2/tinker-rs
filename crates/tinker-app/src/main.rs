mod app;
mod cli;
mod completion;
mod forms;
mod history;
mod keymap;
mod palette;
mod persist;
mod plain;
mod run_state;
mod table;
mod theme;
mod value_tree;
mod views;

use clap::Parser;
use std::time::Instant;

fn main() {
    let started = Instant::now();
    tinker_core::path_env::prepare();
    let cli = cli::Cli::parse();

    match cli.smoke {
        Some(code) => std::process::exit(cli::run_smoke(
            &code,
            cli.project.as_deref(),
            cli.php.as_deref(),
        )),
        None => app::run(started, cli.project),
    }
}
