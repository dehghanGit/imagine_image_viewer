#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod image_ops;
#[cfg(target_os = "macos")]
mod macos;
mod settings;
mod state;
mod ui;

use std::path::PathBuf;

use app::ImagineApp;

fn parse_initial_path() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let s = arg.to_string_lossy();
        if s == "--imagine-open" {
            return args.next().map(PathBuf::from);
        }
        if !s.starts_with("-psn_") && !s.starts_with('-') {
            return Some(PathBuf::from(arg));
        }
    }
    None
}

fn main() -> eframe::Result<()> {
    #[cfg(target_os = "macos")]
    macos::install_prelaunch_open_handler();

    let initial_path: Option<PathBuf> = parse_initial_path();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1320.0, 840.0])
            .with_min_inner_size([720.0, 480.0])
            .with_title("Imagine — Rust Image Viewer & Studio")
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "Imagine",
        options,
        Box::new(move |cc| Ok(Box::new(ImagineApp::new(cc, initial_path)))),
    )
}
