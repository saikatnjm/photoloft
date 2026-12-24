//! The loupe: a round magnifier under the pointer showing the picture's own pixels.
use crate::theme;
use eframe::egui::{self, pos2, vec2, Color32, ColorImage, Pos2, Rect, Shadow, Shape, Stroke, TextureHandle, TextureOptions, Vec2};
use image::RgbaImage;

/// Across, in points.
pub const DIAMETER: f32 = 220.0;

/// Screen pixels per picture pixel in the loupe: 100 %, or 200 % if the photo is already shown that big.
pub fn scale(shown_px: f32, full_px: f32) -> f32 {
    if shown_px >= full_px * 0.999 {
        2.0
    } else {
        1.0
    }
}

/// The square of the picture (x, y, side) the loupe shows for the point `at` (0..1),
/// kept inside the picture at its edges.
pub fn source(image: [u32; 2], at: Vec2, loupe_px: f32, scale: f32) -> [u32; 3] {
    let side = ((loupe_px / scale).round() as u32).clamp(1, image[0].min(image[1]).max(1));
    let start = |at: f32, len: u32| (at * len as f32 - side as f32 / 2.0).round().clamp(0.0, len.saturating_sub(side) as f32) as u32;
    [start(at.x, image[0]), start(at.y, image[1]), side]
}

/// The pixels on show, uploaded again only when they change.
#[derive(Default)]
pub struct Loupe {
    tex: Option<(([u32; 3], usize), TextureHandle)>,
}

impl Loupe {
    /// Draws the loupe at `pointer` over the photo drawn in `shown`.
    pub fn paint(&mut self, ctx: &egui::Context, img: &RgbaImage, shown: Rect, pointer: Pos2) {
        let ppp = ctx.pixels_per_point();
        let size = [img.width(), img.height()];
        let at = (pointer - shown.min) / shown.size();
        let rect = source(size, at, DIAMETER * ppp, scale(shown.width() * ppp, size[0] as f32));
        // The buffer's address tells the preview and the full picture apart.
        let key = (rect, img.as_raw().as_ptr() as usize);
        if self.tex.as_ref().is_none_or(|t| t.0 != key) {
            let [x, y, side] = rect;
            let wide = side as usize; // never more than the picture, see `source`
            let mut rgba = Vec::with_capacity(wide * wide * 4);
            for row in y..y + side {
                let from = (row as usize * size[0] as usize + x as usize) * 4;
                rgba.extend_from_slice(&img.as_raw()[from..from + wide * 4]);
            }
            let pixels = ColorImage::from_rgba_unmultiplied([wide, wide], &rgba);
            self.tex = Some((key, ctx.load_texture("loupe", pixels, TextureOptions::NEAREST)));
        }
        let Some((_, tex)) = &self.tex else { return };
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("loupe")));
        let r = DIAMETER / 2.0;
        let circle = Rect::from_center_size(pointer, Vec2::splat(DIAMETER));
        let shadow = Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(140) };
        painter.add(shadow.as_shape(circle, r as u8));
        painter.circle_filled(pointer, r, theme::bg());
        const STEPS: u32 = 72;
        let mut mesh = egui::Mesh::with_texture(tex.id());
        let mut vertex = |d: Vec2| {
            mesh.vertices.push(egui::epaint::Vertex { pos: pointer + d * r, uv: pos2(0.5, 0.5) + d * 0.5, color: Color32::WHITE });
        };
        vertex(Vec2::ZERO);
        for k in 0..STEPS {
            let a = k as f32 / STEPS as f32 * std::f32::consts::TAU;
            vertex(vec2(a.cos(), a.sin()));
        }
        for k in 0..STEPS {
            mesh.add_triangle(0, 1 + k, 1 + (k + 1) % STEPS);
        }
        painter.add(Shape::mesh(mesh));
        painter.circle_stroke(pointer, r, Stroke::new(1.5, Color32::from_white_alpha(210)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_square_stays_inside_the_picture() {
        let img = [6000, 4000];
        assert_eq!(source(img, vec2(0.5, 0.5), 220.0, 1.0), [2890, 1890, 220]);
        assert_eq!(source(img, vec2(0.0, 0.0), 220.0, 1.0), [0, 0, 220]);
        assert_eq!(source(img, vec2(1.0, 1.0), 220.0, 1.0), [5780, 3780, 220]);
        assert_eq!(source(img, vec2(0.5, 0.5), 220.0, 2.0), [2945, 1945, 110]);
        // A picture smaller than the loupe: all of its short side.
        assert_eq!(source([300, 100], vec2(1.0, 0.5), 440.0, 1.0), [200, 0, 100]);
    }

    #[test]
    fn doubles_only_when_already_at_full_size() {
        assert_eq!(scale(1200.0, 6000.0), 1.0);
        assert_eq!(scale(6000.0, 6000.0), 2.0);
        assert_eq!(scale(900.0, 600.0), 2.0);
    }
}
