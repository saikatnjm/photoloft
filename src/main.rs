//! Photoloft: a fast, local-first photo organizer drawn natively with egui (no WebView, no cloud).
//! It indexes the photos in the folders you choose, where they already are, and edits them
//! without ever touching the original files.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod albums;
mod app;
mod backup;
mod compare;
mod dupes;
mod dupes_ui;
mod edits;
mod export;
mod formats;
mod icons;
mod info;
mod library;
mod loupe;
mod paths;
mod picasa;
mod raw;
mod search;
mod slideshow;
mod tags;
mod takeout;
mod takeout_ui;
mod theme;
mod thumbs;
mod trash;
mod viewer;
mod zip;

use eframe::egui;

const SIGNATURE: &str = r#"
  ___      _ _         _
 / __| __ _(_) |____ _| |_
 \__ \/ _` | | / / _` |  _|
 |___/\__,_|_|_\_\__,_|\__|

        .-"""-.
       /  o o  \      Photoloft - your photos, at home on your computer.
       \   ^   /      (the sloth sorted 10,000 photos. it took a nap after each one.)
        '-...-'
       /|     |\
  Built by Saikat · https://saikatroy.netlify.app/ · https://buymeacoffee.com/njmsaikat · https://github.com/saikatnjm
"#;

/// The petal loft logo for the title bar, taskbar and dock (6 KB, built into the binary).
fn window_icon() -> egui::IconData {
    let png = include_bytes!("../packaging/icons/icon-256.png");
    match image::load_from_memory(png) {
        Ok(img) => {
            let img = img.to_rgba8();
            egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
        }
        Err(_) => egui::IconData::default(),
    }
}

fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--version") {
        println!("photoloft {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    println!("{SIGNATURE}");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([760.0, 480.0])
            .with_title("Photoloft")
            .with_app_id("photoloft")
            .with_drag_and_drop(true)
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native("Photoloft", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
