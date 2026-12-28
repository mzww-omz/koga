//! Glyph atlas: CPU-side coverage bitmaps, shelf-packed into fixed-size
//! pages. Bounded memory: a maximum page count with LRU page eviction
//! prevents unbounded growth when displaying many distinct glyphs
//! (e.g. large CJK corpora).

use std::collections::HashMap;

/// Atlas page dimension in pixels (R8 coverage, one byte per pixel).
pub const PAGE_SIZE: usize = 1024;
/// Maximum number of atlas pages before the least-recently-used page is
/// evicted. 8 pages × 1 MiB = 8 MiB bound.
pub const MAX_PAGES: usize = 8;

/// One atlas page: a PAGE_SIZE×PAGE_SIZE R8 coverage bitmap plus the
/// shelf allocator state.
pub struct AtlasPage {
    pub data: Vec<u8>,
    /// Shelf packing: current shelf y, shelf height, next x on shelf.
    shelf_y: usize,
    shelf_height: usize,
    shelf_x: usize,
    /// Last-use counter for LRU eviction.
    pub last_used: u64,
    /// Generation: incremented when the page is cleared (evicted), so
    /// backends know to re-upload.
    pub generation: u64,
    /// Incremented on every glyph write; backends compare against their
    /// last-uploaded value to know when re-upload is needed.
    pub write_counter: u64,
}

impl AtlasPage {
    fn new() -> AtlasPage {
        AtlasPage {
            data: vec![0u8; PAGE_SIZE * PAGE_SIZE],
            shelf_y: 0,
            shelf_height: 0,
            shelf_x: 0,
            last_used: 0,
            generation: 0,
            write_counter: 0,
        }
    }

    /// Try to allocate a (w×h) region; returns (x, y) or None if full.
    fn alloc(&mut self, w: usize, h: usize) -> Option<(usize, usize)> {
        if w == 0 || h == 0 || w > PAGE_SIZE || h > PAGE_SIZE {
            return None;
        }
        // Add 1px padding around glyphs to avoid bleeding with linear
        // filtering.
        let w = w + 2;
        let h = h + 2;
        if self.shelf_x + w > PAGE_SIZE {
            // New shelf.
            self.shelf_y += self.shelf_height;
            self.shelf_x = 0;
            self.shelf_height = 0;
        }
        if self.shelf_y + h > PAGE_SIZE {
            return None; // page full
        }
        let pos = (self.shelf_x, self.shelf_y);
        self.shelf_x += w;
        self.shelf_height = self.shelf_height.max(h);
        Some(pos)
    }

    fn write(&mut self, x: usize, y: usize, w: usize, h: usize, bitmap: &[u8]) {
        self.write_counter += 1;
        // Glyph was allocated with 1px padding; write at (x+1, y+1).
        for row in 0..h {
            let dst = (y + 1 + row) * PAGE_SIZE + (x + 1);
            let src = row * w;
            self.data[dst..dst + w].copy_from_slice(&bitmap[src..src + w]);
        }
    }

    fn clear(&mut self) {
        for b in self.data.iter_mut() {
            *b = 0;
        }
        self.shelf_y = 0;
        self.shelf_height = 0;
        self.shelf_x = 0;
        self.generation += 1;
        self.write_counter += 1;
    }
}

/// A glyph cached in the atlas.
#[derive(Clone, Debug)]
pub struct CachedGlyph {
    pub face_id: usize,
    pub glyph_id: u32,
    pub px_size: f32,
    /// Atlas page index; u32::MAX for zero-size (whitespace) glyphs.
    pub page: u32,
    /// Position within the page (top-left of the padded region).
    pub x: usize,
    pub y: usize,
    /// Glyph bitmap size (without padding).
    pub width: usize,
    pub height: usize,
    /// Horizontal bearing from pen position to bitmap left, in pixels.
    pub bearing_x: f32,
    /// Vertical bearing from baseline to bitmap BOTTOM (fontdue ymin is
    /// relative to baseline, positive up; bitmap top = baseline - (ymin +
    /// height)).
    pub bearing_y: f32,
    /// Advance width in pixels.
    pub advance: f32,
}

impl CachedGlyph {
    /// UV rectangle (u0, v0, u1, v1) within the atlas page, in pixels.
    /// Accounts for the 1px padding written by the atlas.
    pub fn uv_rect(&self) -> (f32, f32, f32, f32) {
        (
            (self.x + 1) as f32,
            (self.y + 1) as f32,
            (self.x + 1 + self.width) as f32,
            (self.y + 1 + self.height) as f32,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    face_id: usize,
    glyph_id: u32,
    px_bits: u32,
}

/// The glyph cache: hash map + page pool with LRU eviction.
pub struct GlyphCache {
    map: HashMap<GlyphKey, CachedGlyph>,
    pages: Vec<AtlasPage>,
    /// Maps glyph key → page index for eviction bookkeeping.
    key_page: HashMap<GlyphKey, u32>,
    clock: u64,
    px_size: f32,
}

impl GlyphCache {
    pub fn new() -> GlyphCache {
        GlyphCache {
            map: HashMap::new(),
            pages: Vec::new(),
            key_page: HashMap::new(),
            clock: 0,
            px_size: 0.0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn page(&self, idx: u32) -> Option<&AtlasPage> {
        self.pages.get(idx as usize)
    }

    pub fn page_mut(&mut self, idx: u32) -> Option<&mut AtlasPage> {
        self.pages.get_mut(idx as usize)
    }

    fn key(face_id: usize, glyph_id: u32, px: f32) -> GlyphKey {
        GlyphKey {
            face_id,
            glyph_id,
            px_bits: px.to_bits(),
        }
    }

    pub fn get(&mut self, face_id: usize, glyph_id: u32, px: f32) -> Option<&CachedGlyph> {
        let key = Self::key(face_id, glyph_id, px);
        self.clock += 1;
        let clock = self.clock;
        if let Some(page_idx) = self.key_page.get(&key) {
            if let Some(page) = self.pages.get_mut(*page_idx as usize) {
                page.last_used = clock;
            }
        }
        self.map.get(&key)
    }

    /// Insert a zero-bitmap glyph (whitespace).
    pub fn insert(&mut self, glyph: CachedGlyph, _bitmap: Vec<u8>) {
        let key = Self::key(glyph.face_id, glyph.glyph_id, glyph.px_size);
        self.map.insert(key, glyph);
    }

    /// Allocate space in the atlas and write the bitmap. Evicts the LRU
    /// page when all pages are full.
    pub fn alloc(
        &mut self,
        face_id: usize,
        glyph_id: u32,
        px: f32,
        w: usize,
        h: usize,
        bitmap: &[u8],
    ) -> CachedGlyph {
        let key = Self::key(face_id, glyph_id, px);
        self.clock += 1;
        self.px_size = px;

        // Try existing pages (most recently used first).
        let mut order: Vec<usize> = (0..self.pages.len()).collect();
        order.sort_by_key(|i| std::cmp::Reverse(self.pages[*i].last_used));
        for idx in order {
            if let Some((x, y)) = self.pages[idx].alloc(w, h) {
                self.pages[idx].write(x, y, w, h, bitmap);
                self.pages[idx].last_used = self.clock;
                let glyph = CachedGlyph {
                    face_id,
                    glyph_id,
                    px_size: px,
                    page: idx as u32,
                    x,
                    y,
                    width: w,
                    height: h,
                    bearing_x: 0.0,
                    bearing_y: 0.0,
                    advance: 0.0,
                };
                self.map.insert(key, glyph.clone());
                self.key_page.insert(key, idx as u32);
                return glyph;
            }
        }

        // Need a new page (or evict LRU).
        let idx = if self.pages.len() < MAX_PAGES {
            self.pages.push(AtlasPage::new());
            self.pages.len() - 1
        } else {
            // Evict least-recently-used page: remove its glyphs.
            let lru = (0..self.pages.len())
                .min_by_key(|i| self.pages[*i].last_used)
                .unwrap_or(0);
            let evicted: Vec<GlyphKey> = self
                .key_page
                .iter()
                .filter(|(_, p)| **p == lru as u32)
                .map(|(k, _)| *k)
                .collect();
            for k in evicted {
                self.map.remove(&k);
                self.key_page.remove(&k);
            }
            self.pages[lru].clear();
            lru
        };

        let (x, y) = self.pages[idx]
            .alloc(w, h)
            .expect("fresh page must fit any glyph up to PAGE_SIZE");
        self.pages[idx].write(x, y, w, h, bitmap);
        self.pages[idx].last_used = self.clock;
        let glyph = CachedGlyph {
            face_id,
            glyph_id,
            px_size: px,
            page: idx as u32,
            x,
            y,
            width: w,
            height: h,
            bearing_x: 0.0,
            bearing_y: 0.0,
            advance: 0.0,
        };
        self.map.insert(key, glyph.clone());
        self.key_page.insert(key, idx as u32);
        glyph
    }

    /// Update metrics on an already-inserted glyph (alloc inserts with
    /// placeholder metrics; the caller fills real ones).
    pub fn update_metrics(&mut self, glyph: &CachedGlyph) {
        let key = Self::key(glyph.face_id, glyph.glyph_id, glyph.px_size);
        if let Some(g) = self.map.get_mut(&key) {
            *g = glyph.clone();
        }
    }

    /// Clear everything (font size change, DPI change).
    pub fn clear(&mut self) {
        self.map.clear();
        self.key_page.clear();
        self.pages.clear();
    }
}

impl Default for GlyphCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_packing_allocates_without_overlap() {
        let mut page = AtlasPage::new();
        let (x1, y1) = page.alloc(10, 10).unwrap();
        let (x2, y2) = page.alloc(10, 10).unwrap();
        assert_eq!((x1, y1), (0, 0));
        assert!(x2 >= 12, "second glyph after padding: x2={x2}");
        assert_eq!(y2, 0, "same shelf");
    }

    #[test]
    fn page_full_returns_none() {
        let mut page = AtlasPage::new();
        // Fill the page with tall glyphs.
        let mut count = 0;
        while page.alloc(100, 100).is_some() {
            count += 1;
            assert!(count < 200, "runaway allocation");
        }
        assert!(count > 50, "page should hold many glyphs, got {count}");
    }

    #[test]
    fn cache_evicts_lru_page_when_bounded() {
        let mut cache = GlyphCache::new();
        // Fill more glyphs than MAX_PAGES can hold.
        let bitmap = vec![0xFFu8; 64 * 64];
        let mut n = 0u32;
        loop {
            let g = cache.alloc(0, n, 16.0, 64, 64, &bitmap);
            cache.update_metrics(&CachedGlyph { advance: 8.0, ..g });
            n += 1;
            if cache.page_count() >= MAX_PAGES && n > 2000 {
                break;
            }
            if n > 100_000 {
                panic!("runaway");
            }
        }
        assert!(cache.page_count() <= MAX_PAGES, "pages bounded");
        assert!(
            cache.len() < n as usize,
            "eviction removed old glyphs: {} < {}",
            cache.len(),
            n
        );
    }

    #[test]
    fn whitespace_glyphs_are_cached_without_atlas_space() {
        let mut cache = GlyphCache::new();
        let g = CachedGlyph {
            face_id: 0,
            glyph_id: 3,
            px_size: 16.0,
            page: u32::MAX,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            bearing_x: 0.0,
            bearing_y: 0.0,
            advance: 8.0,
        };
        cache.insert(g.clone(), Vec::new());
        assert_eq!(cache.page_count(), 0);
        assert!(cache.get(0, 3, 16.0).is_some());
    }

    #[test]
    fn clear_removes_everything() {
        let mut cache = GlyphCache::new();
        let bitmap = vec![0xFFu8; 16 * 16];
        cache.alloc(0, 1, 16.0, 16, 16, &bitmap);
        assert!(!cache.is_empty());
        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.page_count(), 0);
    }
}
