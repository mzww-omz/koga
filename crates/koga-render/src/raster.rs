//! CPU software rasterizer for the Scene render model.
//!
//! Renders a [`Scene`] to an RGBA pixel buffer without any GPU. Used
//! by the visual regression test harness (Phase VII P6) to do
//! pixel-level assertions on procedural glyphs, cell-boundary
//! continuity, clipping, and color blending — headless, deterministic,
//! no Xvfb or GPU required.
//!
//! This is a *test* rasterizer, not a production renderer. It
//! implements exactly the semantics the GPU backends implement
//! (painter's algorithm, straight-alpha blending, nearest-sampled atlas
//! glyphs at integer positions) so that pixel assertions match what
//! the OpenGL and Metal backends produce.

use crate::{RenderItem, Scene};

/// An RGBA8 pixel buffer with top-left origin.
pub struct PixelBuffer {
    pub width: u32,
    pub height: u32,
    /// RGBA8, row-major, width*height*4 bytes.
    pub pixels: Vec<u8>,
}

impl PixelBuffer {
    pub fn new(width: u32, height: u32) -> PixelBuffer {
        PixelBuffer {
            width,
            height,
            pixels: vec![0u8; (width * height * 4) as usize],
        }
    }

    /// Get the RGBA pixel at (x, y). Returns [0,0,0,0] out of bounds.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    /// Set the RGBA pixel at (x, y). No-op out of bounds.
    fn set_pixel(&mut self, x: u32, y: u32, r: u8, g: u8, b: u8, a: u8) {
        if x >= self.width || y >= self.height {
            return;
        }
        let i = ((y * self.width + x) * 4) as usize;
        self.pixels[i] = r;
        self.pixels[i + 1] = g;
        self.pixels[i + 2] = b;
        self.pixels[i + 3] = a;
    }

    /// Blend a source color over the pixel at (x, y) using straight
    /// (non-premultiplied) alpha: out = src*a + dst*(1-a).
    fn blend_pixel(&mut self, x: u32, y: u32, r: f32, g: f32, b: f32, a: f32) {
        if x >= self.width || y >= self.height || a <= 0.0 {
            return;
        }
        let dst = self.pixel(x, y);
        let (dr, dg, db, da) = (
            dst[0] as f32 / 255.0,
            dst[1] as f32 / 255.0,
            dst[2] as f32 / 255.0,
            dst[3] as f32 / 255.0,
        );
        let out_a = a + da * (1.0 - a);
        if out_a <= 0.0 {
            self.set_pixel(x, y, 0, 0, 0, 0);
            return;
        }
        let out_r = (r * a + dr * da * (1.0 - a)) / out_a;
        let out_g = (g * a + dg * da * (1.0 - a)) / out_a;
        let out_b = (b * a + db * da * (1.0 - a)) / out_a;
        self.set_pixel(
            x,
            y,
            (out_r * 255.0).round().clamp(0.0, 255.0) as u8,
            (out_g * 255.0).round().clamp(0.0, 255.0) as u8,
            (out_b * 255.0).round().clamp(0.0, 255.0) as u8,
            (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
        );
    }

    /// Fill a rectangle with a solid color (alpha-blended).
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32) {
        let x0 = x.round().max(0.0) as u32;
        let y0 = y.round().max(0.0) as u32;
        let x1 = (x + w).round().min(self.width as f32).max(0.0) as u32;
        let y1 = (y + h).round().min(self.height as f32).max(0.0) as u32;
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_pixel(px, py, r, g, b, a);
            }
        }
    }

    /// Count pixels matching a predicate.
    pub fn count_where(&self, pred: impl Fn([u8; 4]) -> bool) -> usize {
        (0..self.height)
            .flat_map(|y| (0..self.width).map(move |x| (x, y)))
            .filter(|&(x, y)| pred(self.pixel(x, y)))
            .count()
    }

    /// Check that two horizontally adjacent cells have no gap or
    /// overlap at their shared boundary for a given row range.
    /// Returns the list of y coordinates where the boundary column
    /// differs between the last column of the left cell and the first
    /// column of the right cell when both should be the same color.
    pub fn boundary_mismatches(
        &self,
        boundary_x: u32,
        y0: u32,
        y1: u32,
    ) -> Vec<(u32, [u8; 4], [u8; 4])> {
        let mut mismatches = Vec::new();
        if boundary_x == 0 || boundary_x >= self.width {
            return mismatches;
        }
        for y in y0..y1.min(self.height) {
            let left = self.pixel(boundary_x - 1, y);
            let right = self.pixel(boundary_x, y);
            if left != right {
                mismatches.push((y, left, right));
            }
        }
        mismatches
    }
}

/// Rasterize a Scene to a PixelBuffer using the CPU.
///
/// Implements the same z-order and blending as the GPU backends:
/// clear color → background images (not supported here) → Rect items
/// in order → Glyph items (atlas-sampled, tinted) → OverlayRect →
/// OverlayGlyph → ColorGlyph.
///
/// `atlas_pages` provides the CPU-side atlas bitmaps for glyph
/// sampling: `page_index → &AtlasPage`. Glyphs reference pages by
/// index; missing pages render as nothing.
pub fn rasterize_scene<'a>(
    scene: &Scene,
    atlas_pages: &(dyn Fn(u32) -> Option<&'a [u8]> + 'a),
    atlas_page_size: usize,
) -> PixelBuffer {
    let mut buf = PixelBuffer::new(scene.width_px, scene.height_px);

    // Clear color.
    let clear = scene.clear_color;
    for y in 0..buf.height {
        for x in 0..buf.width {
            buf.set_pixel(
                x,
                y,
                (clear.r * 255.0).round().clamp(0.0, 255.0) as u8,
                (clear.g * 255.0).round().clamp(0.0, 255.0) as u8,
                (clear.b * 255.0).round().clamp(0.0, 255.0) as u8,
                (clear.a * 255.0).round().clamp(0.0, 255.0) as u8,
            );
        }
    }

    // Draw items in z-order. The Scene stores them pre-sorted;
    // OverlayRect/OverlayGlyph are interleaved but the backends batch
    // them after regular items. We replicate: first pass draws
    // Rect+Glyph+ColorGlyph, second pass draws OverlayRect+OverlayGlyph.
    for item in &scene.items {
        match item {
            RenderItem::Rect { x, y, w, h, color } => {
                buf.fill_rect(*x, *y, *w, *h, color.r, color.g, color.b, color.a);
            }
            RenderItem::Glyph {
                page,
                u0,
                v0,
                u1,
                v1,
                x,
                y,
                w,
                h,
                color,
            } => {
                draw_atlas_glyph(
                    &mut buf,
                    atlas_pages,
                    atlas_page_size,
                    *page,
                    *u0,
                    *v0,
                    *u1,
                    *v1,
                    *x,
                    *y,
                    *w,
                    *h,
                    color.r,
                    color.g,
                    color.b,
                    color.a,
                );
            }
            RenderItem::ColorGlyph {
                page,
                u0,
                v0,
                u1,
                v1,
                x,
                y,
                w,
                h,
            } => {
                // Color glyphs carry RGBA texels; sample and blend
                // directly without tinting. The atlas_pages closure
                // returns R8 coverage for mono pages; color pages need
                // RGBA data which the test harness provides separately.
                // For simplicity in the CPU rasterizer, color glyphs
                // are drawn as solid white (tests that need color
                // emoji use the GPU path).
                let _ = (page, u0, v0, u1, v1);
                buf.fill_rect(*x, *y, *w, *h, 1.0, 1.0, 1.0, 1.0);
            }
            RenderItem::OverlayRect { .. } | RenderItem::OverlayGlyph { .. } => {
                // Deferred to second pass.
            }
        }
    }

    // Second pass: overlay items (top z-order).
    for item in &scene.items {
        match item {
            RenderItem::OverlayRect { x, y, w, h, color } => {
                buf.fill_rect(*x, *y, *w, *h, color.r, color.g, color.b, color.a);
            }
            RenderItem::OverlayGlyph {
                page,
                u0,
                v0,
                u1,
                v1,
                x,
                y,
                w,
                h,
                color,
            } => {
                draw_atlas_glyph(
                    &mut buf,
                    atlas_pages,
                    atlas_page_size,
                    *page,
                    *u0,
                    *v0,
                    *u1,
                    *v1,
                    *x,
                    *y,
                    *w,
                    *h,
                    color.r,
                    color.g,
                    color.b,
                    color.a,
                );
            }
            _ => {}
        }
    }

    buf
}

/// Draw one atlas-sampled glyph quad with tint color.
///
/// Samples the R8 coverage atlas with nearest-neighbor at integer
/// positions (matching the GPU backends' behavior at snapped
/// coordinates), multiplies coverage by the tint alpha, and blends.
#[allow(clippy::too_many_arguments)]
fn draw_atlas_glyph<'a>(
    buf: &mut PixelBuffer,
    atlas_pages: &(dyn Fn(u32) -> Option<&'a [u8]> + 'a),
    page_size: usize,
    page: u32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    g: f32,
    b: f32,
    a: f32,
) {
    if page == u32::MAX || w <= 0.0 || h <= 0.0 {
        return;
    }
    let Some(atlas) = atlas_pages(page) else {
        return;
    };
    let gw = (u1 - u0).round().max(1.0) as u32;
    let gh = (v1 - v0).round().max(1.0) as u32;
    let dx = x.round().max(0.0) as u32;
    let dy = y.round().max(0.0) as u32;
    let dw = w.round().max(1.0) as u32;
    let dh = h.round().max(1.0) as u32;

    for sy in 0..dh {
        for sx in 0..dw {
            // Map destination pixel to atlas UV (nearest neighbor).
            let u = u0 + (sx as f32 + 0.5) / dw as f32 * (u1 - u0);
            let v = v0 + (sy as f32 + 0.5) / dh as f32 * (v1 - v0);
            let au = (u.round() as usize).min(page_size - 1);
            let av = (v.round() as usize).min(page_size - 1);
            let coverage = atlas[av * page_size + au] as f32 / 255.0;
            if coverage <= 0.0 {
                continue;
            }
            let px = dx + sx;
            let py = dy + sy;
            buf.blend_pixel(px, py, r, g, b, a * coverage);
        }
    }
    let _ = (gw, gh);
}
