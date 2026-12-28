//! Terminal-received inline images (SIXEL / Kitty graphics / iTerm2).
//!
//! The protocol layer decodes wire formats into RGBA pixels and stores
//! them here; the render layer (`koga-render::build_scene`) resolves
//! placements to screen rectangles each frame. This crate stays
//! dependency-free: no image decoders, no GPU types.
//!
//! Anchoring: a placement records the grid's absolute line index (from
//! the oldest retained history line) plus the grid's history-eviction
//! counter at placement time. Because koga's absolute line numbering is
//! relative to the oldest *retained* line, evictions shift every index
//! down by one; the eviction counter lets us recompute the current
//! line lazily at access time without rebasing loops. Placements whose
//! anchor line has been evicted from history resolve to None and are
//! skipped by the renderer.
//!
//! Resource limits are enforced at `add_image` time; the protocol layer
//! maps rejections to protocol-level error responses.

use std::sync::Arc;

use crate::grid::Line;
use crate::terminal::GridKind;

/// Maximum image dimension (width or height) in pixels.
pub const MAX_IMAGE_DIM: u32 = 4096;
/// Maximum decoded bytes per image (RGBA).
pub const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
/// Maximum aggregate decoded bytes across all images of one terminal.
pub const MAX_AGGREGATE_IMAGE_BYTES: usize = 256 * 1024 * 1024;
/// Maximum stored images per terminal.
pub const MAX_IMAGES: usize = 128;
/// Maximum placements per terminal.
pub const MAX_PLACEMENTS: usize = 256;

/// Why an image was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    TooLarge,
    TooManyImages,
    AggregateLimit,
    BadDimensions,
}

/// Decoded image pixels owned by the terminal.
#[derive(Clone, Debug)]
pub struct TerminalImage {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    /// RGBA8, row-major, width*height*4 bytes.
    pub rgba: Arc<Vec<u8>>,
}

/// Requested display size of a placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageSize {
    /// Size in terminal cells (Kitty c/r, iTerm2 width=N).
    Cells { w: usize, h: usize },
    /// Size in pixels, drawn 1:1 (SIXEL native size).
    Pixels { w: u32, h: u32 },
    /// Natural pixel size of the image.
    Auto,
}

/// One placement of an image on a grid.
#[derive(Clone, Debug)]
pub struct ImagePlacement {
    pub placement_id: u64,
    pub image_id: u64,
    pub screen: GridKind,
    abs_line: usize,
    evictions_at_place: u64,
    pub col: usize,
    pub size: ImageSize,
    pub z: i32,
}

/// What to delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteSelector {
    All,
    /// All placements of one image id (Kitty d=i).
    Image(u64),
    /// One placement id (Kitty d=p).
    Placement(u64),
    /// Placements intersecting the visible screen (Kitty d=a uppercase).
    Visible,
    /// Placement at the cursor cell (Kitty d=c).
    Cursor,
}

/// A placement resolved against the grid's current state.
pub struct ResolvedPlacement<'a> {
    pub placement_id: u64,
    pub image: &'a TerminalImage,
    /// Current screen-relative line (negative = in scrollback).
    pub line: Line,
    pub col: usize,
    pub size: ImageSize,
    pub z: i32,
}

impl crate::terminal::Terminal {
    /// Store decoded image pixels, enforcing resource limits.
    pub fn add_image(&mut self, width: u32, height: u32, rgba: Vec<u8>) -> Result<u64, ImageError> {
        if width == 0
            || height == 0
            || width > MAX_IMAGE_DIM
            || height > MAX_IMAGE_DIM
            || rgba.len() != width as usize * height as usize * 4
        {
            return Err(ImageError::BadDimensions);
        }
        if rgba.len() > MAX_IMAGE_BYTES {
            return Err(ImageError::TooLarge);
        }
        if self.images.len() >= MAX_IMAGES {
            return Err(ImageError::TooManyImages);
        }
        if self.aggregate_image_bytes + rgba.len() > MAX_AGGREGATE_IMAGE_BYTES {
            return Err(ImageError::AggregateLimit);
        }
        self.next_image_id += 1;
        let id = self.next_image_id;
        self.aggregate_image_bytes += rgba.len();
        self.images.push(TerminalImage {
            id,
            width,
            height,
            rgba: Arc::new(rgba),
        });
        self.mark_full_damage();
        Ok(id)
    }

    /// Place an image at the cursor of the active grid.
    pub fn place_image(
        &mut self,
        image_id: u64,
        col: usize,
        size: ImageSize,
        z: i32,
    ) -> Option<u64> {
        if !self.images.iter().any(|i| i.id == image_id) {
            return None;
        }
        if self.placements.len() >= MAX_PLACEMENTS {
            return None;
        }
        let (abs_line, evictions) = {
            let grid = self.grid();
            (
                grid.line_to_absolute(self.cursor().point.line),
                grid.evictions,
            )
        };
        self.next_placement_id += 1;
        let placement_id = self.next_placement_id;
        self.placements.push(ImagePlacement {
            placement_id,
            image_id,
            screen: self.active_grid_kind(),
            abs_line,
            evictions_at_place: evictions,
            col,
            size,
            z,
        });
        self.mark_full_damage();
        Some(placement_id)
    }

    /// Delete placements matching `sel`. Returns the number removed.
    /// Images with no remaining placements are freed as well.
    pub fn delete_images(&mut self, sel: DeleteSelector) -> usize {
        let cursor_abs = {
            let grid = self.grid();
            grid.line_to_absolute(self.cursor().point.line)
        };
        let before = self.placements.len();
        // Collect ids first: the predicate borrows &self, so it cannot
        // run inside retain's &mut borrow.
        let doomed: std::collections::HashSet<u64> = self
            .placements
            .iter()
            .filter(|p| match sel {
                DeleteSelector::All => true,
                DeleteSelector::Image(id) => p.image_id == id,
                DeleteSelector::Placement(id) => p.placement_id == id,
                DeleteSelector::Visible => self.placement_visible(p),
                DeleteSelector::Cursor => {
                    p.screen == self.active_grid_kind() && self.placement_abs(p) == Some(cursor_abs)
                }
            })
            .map(|p| p.placement_id)
            .collect();
        self.placements
            .retain(|p| !doomed.contains(&p.placement_id));
        let removed = before - self.placements.len();
        if removed > 0 {
            self.collect_garbage_images();
            self.mark_full_damage();
        }
        removed
    }

    /// Drop placements and images (tab close, reset, resize-with-reflow).
    pub fn clear_images(&mut self) {
        if !self.placements.is_empty() || !self.images.is_empty() {
            self.placements.clear();
            self.images.clear();
            self.aggregate_image_bytes = 0;
            self.mark_full_damage();
        }
    }

    /// Resolve all placements of the active screen against current grid
    /// state. Placements whose anchor line was evicted from history are
    /// skipped.
    pub fn resolved_placements(&self) -> Vec<ResolvedPlacement<'_>> {
        let grid = self.grid();
        let mut out = Vec::new();
        for p in &self.placements {
            if p.screen != self.active_grid_kind() {
                continue;
            }
            // placement_abs already accounts for history evictions and
            // returns None when the anchor line was evicted.
            let Some(cur_abs) = self.placement_abs(p) else {
                continue;
            };
            let line = grid.absolute_to_line(cur_abs);
            if line.0 < -(grid.history_size() as isize) {
                continue;
            }
            let Some(image) = self.images.iter().find(|i| i.id == p.image_id) else {
                continue;
            };
            out.push(ResolvedPlacement {
                placement_id: p.placement_id,
                image,
                line,
                col: p.col,
                size: p.size,
                z: p.z,
            });
        }
        out.sort_by_key(|r| r.z);
        out
    }

    /// Number of stored images (diagnostics/tests).
    pub fn image_count(&self) -> usize {
        self.images.len()
    }

    /// Number of placements (diagnostics/tests).
    pub fn placement_count(&self) -> usize {
        self.placements.len()
    }

    fn placement_abs(&self, p: &ImagePlacement) -> Option<usize> {
        let grid = self.grid_of(p.screen);
        let shift = grid.evictions.saturating_sub(p.evictions_at_place) as usize;
        p.abs_line.checked_sub(shift)
    }

    fn placement_visible(&self, p: &ImagePlacement) -> bool {
        if p.screen != self.active_grid_kind() {
            return false;
        }
        let Some(cur_abs) = self.placement_abs(p) else {
            return false;
        };
        let line = self.grid().absolute_to_line(cur_abs);
        line.0 >= 0 && (line.0 as usize) < self.rows()
    }

    /// Free images that no placement references anymore.
    fn collect_garbage_images(&mut self) {
        self.images
            .retain(|img| self.placements.iter().any(|p| p.image_id == img.id));
        self.aggregate_image_bytes = self.images.iter().map(|i| i.rgba.len()).sum();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Terminal;

    fn rgba(w: u32, h: u32, byte: u8) -> Vec<u8> {
        vec![byte; (w * h * 4) as usize]
    }

    #[test]
    fn add_and_place_image() {
        let mut t = Terminal::new(80, 24, 100);
        let id = t.add_image(4, 4, rgba(4, 4, 0xFF)).unwrap();
        let pid = t
            .place_image(id, 0, ImageSize::Cells { w: 2, h: 2 }, 0)
            .unwrap();
        assert_eq!(t.image_count(), 1);
        assert_eq!(t.placement_count(), 1);
        let resolved = t.resolved_placements();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].placement_id, pid);
        assert_eq!(resolved[0].line.0, 0);
        assert_eq!(resolved[0].image.width, 4);
    }

    #[test]
    fn resource_limits_enforced() {
        let mut t = Terminal::new(80, 24, 100);
        // Bad dimensions.
        assert_eq!(
            t.add_image(0, 4, vec![]).unwrap_err(),
            ImageError::BadDimensions
        );
        assert_eq!(
            t.add_image(4, 4, vec![0; 10]).unwrap_err(),
            ImageError::BadDimensions
        );
        // Over max dimension.
        assert_eq!(
            t.add_image(MAX_IMAGE_DIM + 1, 4, rgba(MAX_IMAGE_DIM + 1, 4, 0))
                .unwrap_err(),
            ImageError::BadDimensions
        );
        // Too many images.
        for _ in 0..MAX_IMAGES {
            t.add_image(1, 1, rgba(1, 1, 0)).unwrap();
        }
        assert_eq!(
            t.add_image(1, 1, rgba(1, 1, 0)).unwrap_err(),
            ImageError::TooManyImages
        );
    }

    #[test]
    fn placement_scrolls_with_content() {
        let mut t = Terminal::new(80, 24, 100);
        let id = t.add_image(2, 2, rgba(2, 2, 0xFF)).unwrap();
        t.place_image(id, 0, ImageSize::Auto, 0).unwrap();
        // Scroll content up by printing past the bottom.
        for _ in 0..30 {
            t.linefeed();
        }
        let resolved = t.resolved_placements();
        assert_eq!(resolved.len(), 1);
        // The image line moved into scrollback (negative line).
        assert!(resolved[0].line.0 < 0);
    }

    #[test]
    fn evicted_anchor_line_is_skipped() {
        let mut t = Terminal::new(80, 4, 2); // tiny history
        let id = t.add_image(2, 2, rgba(2, 2, 0xFF)).unwrap();
        t.place_image(id, 0, ImageSize::Auto, 0).unwrap();
        // Push many lines so the anchor line is evicted from history.
        for _ in 0..20 {
            t.linefeed();
        }
        assert_eq!(t.resolved_placements().len(), 0);
    }

    #[test]
    fn delete_by_selector_and_gc() {
        let mut t = Terminal::new(80, 24, 100);
        let a = t.add_image(2, 2, rgba(2, 2, 1)).unwrap();
        let b = t.add_image(2, 2, rgba(2, 2, 2)).unwrap();
        t.place_image(a, 0, ImageSize::Auto, 0).unwrap();
        t.place_image(b, 0, ImageSize::Auto, 0).unwrap();
        assert_eq!(t.image_count(), 2);
        // Delete by image id frees the unreferenced image.
        assert_eq!(t.delete_images(DeleteSelector::Image(a)), 1);
        assert_eq!(t.image_count(), 1);
        assert_eq!(t.placement_count(), 1);
        // Delete all frees everything.
        assert_eq!(t.delete_images(DeleteSelector::All), 1);
        assert_eq!(t.image_count(), 0);
        assert_eq!(t.placement_count(), 0);
    }

    #[test]
    fn alternate_screen_separation() {
        let mut t = Terminal::new(80, 24, 100);
        let id = t.add_image(2, 2, rgba(2, 2, 0xFF)).unwrap();
        t.place_image(id, 0, ImageSize::Auto, 0).unwrap();
        // Switch to alternate screen (DECSET 1049): primary hidden.
        t.set_mode_dec(1049, true);
        assert_eq!(t.resolved_placements().len(), 0);
        // Place on alt screen: visible there.
        t.place_image(id, 0, ImageSize::Auto, 0).unwrap();
        assert_eq!(t.resolved_placements().len(), 1);
        // Back to primary: alt placement hidden, primary visible.
        t.set_mode_dec(1049, false);
        assert_eq!(t.resolved_placements().len(), 1);
    }

    #[test]
    fn resize_clears_placements() {
        let mut t = Terminal::new(80, 24, 100);
        let id = t.add_image(2, 2, rgba(2, 2, 0xFF)).unwrap();
        t.place_image(id, 0, ImageSize::Auto, 0).unwrap();
        t.resize(100, 30);
        assert_eq!(t.placement_count(), 0);
        assert_eq!(t.image_count(), 0);
    }
}
