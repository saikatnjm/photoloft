//! Renders Photoloft's logo into every file the app, the installers, the website and Rustyard need.
//! Run from the repository root:
//!   cargo run --release --manifest-path tools/icongen/Cargo.toml
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::ExtendedColorType;
use resvg::{tiny_skia, usvg};
use std::path::Path;

fn render(svg: &str, w: u32, h: u32, out: &str) -> Vec<u8> {
    let mut opt = usvg::Options::default();
    opt.fontdb_mut().load_system_fonts();
    let data = std::fs::read(svg).unwrap_or_else(|e| panic!("{svg}: {e}"));
    let tree = usvg::Tree::from_data(&data, &opt).unwrap_or_else(|e| panic!("{svg}: {e}"));
    let mut pixmap = tiny_skia::Pixmap::new(w, h).expect("size");
    let size = tree.size();
    let ts = tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    resvg::render(&tree, ts, &mut pixmap.as_mut());
    let png = pixmap.encode_png().expect("png");
    if let Some(dir) = Path::new(out).parent() {
        std::fs::create_dir_all(dir).expect("folder");
    }
    std::fs::write(out, &png).unwrap_or_else(|e| panic!("{out}: {e}"));
    println!("{out}  ({w}x{h}, {} KB)", png.len().div_ceil(1024));
    png
}

/// The full mark from 64 px up; the bolder small mark below that.
fn icon(size: u32, out: &str) -> Vec<u8> {
    let svg = if size <= 48 { "packaging/icon-small.svg" } else { "packaging/icon.svg" };
    render(svg, size, size, out)
}

fn main() {
    let mut frames = Vec::new();
    for size in [16, 24, 32, 48, 64, 128, 256, 512, 1024] {
        let png = icon(size, &format!("packaging/icons/icon-{size}.png"));
        if size <= 256 {
            let rgba = image::load_from_memory(&png).expect("decode").to_rgba8(); // as_png wants raw pixels
            frames.push(IcoFrame::as_png(rgba.as_raw(), size, size, ExtendedColorType::Rgba8).expect("ico frame"));
        }
    }
    let ico = std::fs::File::create("packaging/photoloft.ico").expect("ico");
    IcoEncoder::new(ico).encode_images(&frames).expect("ico");
    println!("packaging/photoloft.ico  ({} sizes)", frames.len());

    icon(1024, "packaging/icon-1024.png"); // the Rustyard listing's icon
    icon(180, "docs/apple-touch-icon.png");
    icon(48, "docs/favicon-48.png");
    std::fs::copy("packaging/icon.svg", "docs/icon.svg").expect("site icon");
    render("packaging/og-image.svg", 1200, 630, "docs/og-image.png");
}
