#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(err) = voxi_desktop::run() {
        eprintln!("voxi startup failed: {err}");
        std::process::exit(1);
    }
}
