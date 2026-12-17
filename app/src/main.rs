#![windows_subsystem = "windows"]

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let mode = args.first().and_then(|s| s.to_str()).unwrap_or("");
    if matches!(
        mode,
        "--verify-update" | "--verify-rust-update" | "--check-rust-update" | "--build-rust-feed"
    ) {
        if let Err(error) = updates::command(mode, &args[1..]) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if mode == "--mcp-stdio" {
        if args.len() != 1 || mcp::stdio().is_err() {
            std::process::exit(1);
        }
        return;
    }
    if mode == "--ui" {
        if args.len() != 1 || webui::run().is_err() {
            std::process::exit(1);
        }
        return;
    }
    if let Err(error) = desktop::run(&args) {
        eprintln!("{error}");
        if !matches!(
            mode,
            "--performance-check"
                | "--startup-check"
                | "--snapshot"
                | "--import-data"
                | "--update-ready"
        ) {
            use windows::{
                Win32::UI::WindowsAndMessaging::*,
                core::{HSTRING, w},
            };
            unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(error.to_string()),
                    w!("ValorantToxicTamer · Rust"),
                    MB_ICONERROR | MB_OK,
                );
            }
        }
        std::process::exit(1);
    }
}

mod desktop;
mod mcp;
mod updates;
mod webui;
