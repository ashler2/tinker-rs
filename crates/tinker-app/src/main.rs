mod app;
mod state;
mod views;

use std::time::Instant;

fn main() {
    app::run(Instant::now());
}
