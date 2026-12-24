//! Run: cargo run --release -p po0-core --example control_plane_bench -- [--out path.json] [--case name]
//! Without --case it runs every case in a fresh subprocess and writes target/control_plane_bench_results.json.

#![allow(dead_code)]

#[cfg(unix)]
#[path = "../src/config.rs"]
mod config;
#[cfg(unix)]
#[rustfmt::skip]
#[path = "../src/engine/controller.rs"]
mod controller;
#[cfg(unix)]
#[path = "../src/error.rs"]
mod error;
#[cfg(unix)]
#[path = "../src/logfile.rs"]
mod logfile;
#[cfg(unix)]
#[path = "../src/model.rs"]
mod model;
#[cfg(unix)]
#[path = "../src/engine/monitor.rs"]
mod monitor;
#[cfg(unix)]
#[path = "../src/options.rs"]
mod options;
#[cfg(unix)]
#[path = "../src/resources.rs"]
mod resources;
#[cfg(unix)]
#[path = "../src/script/mod.rs"]
mod script;
#[cfg(unix)]
#[path = "../src/util.rs"]
mod util;

#[cfg(unix)]
use controller::Controller;

#[cfg(unix)]
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(unix)]
#[path = "control_plane_bench/bench.rs"]
mod bench;

#[cfg(unix)]
fn main() {
    bench::main();
}

#[cfg(not(unix))]
fn main() {}
