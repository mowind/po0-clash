#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod controller_acl;
mod netwatch_route;
#[cfg(windows)]
mod shell;
mod tray_text;

fn main() {
    #[cfg(windows)]
    shell::run();
}
