//! CBDT/CBLC color bitmap glyph support (OpenType color fonts).
//!
//! Parses the CBLC (bitmap location) and CBDT (bitmap data) tables of
//! color emoji fonts that store PNG-compressed strikes — Noto Color
//! Emoji (Linux/Android) and Segoe UI Emoji (Windows) both use this
//! format with imageFormat 17 (PNG). sbix (Apple Color Emoji) and
//! COLR/CPAL vector color fonts are NOT supported yet; see
//! docs/LIMITATIONS.md.
//!
//! Only what koga needs is implemented, with every read bounds-checked:
//! - one bitmap size table (the first strike),
//! - index sub table formats 1 and 3 (offset arrays),
//! - image format 17 (smallGlyphMetrics + length + PNG stream).
//!
//! Layout reference (verified against NotoColorEmoji.ttf):
//! - CBLC header: version u32, numSizes u32.
//! - BitmapSizeTable (48 bytes): indexSubTableArrayOffset u32 @0,
//!   indexTablesSize u32 @4, numberOfIndexSubTables u32 @8, colorRef u32
//!   @12, horiLineMetrics 12 bytes @16, vertLineMetrics 12 bytes @28,
//!   startGlyphIndex u16 @40, endGlyphIndex u16 @42, ppemX u8 @44,
//!   ppemY u8 @45, bitDepth u8 @46, flags i8 @47.
//! - IndexSubTableArray at CBLC+indexSubTableArrayOffset: per entry
//!   firstGlyph u16, lastGlyph u16, additionalOffset u32 (relative to
//!   the array start).
//! - Index sub table: indexFormat u16, imageFormat u16, imageDataOffset
//!   u32 (relative to CBDT start), then for formats 1/3 an offset array
//!   of (lastGlyph-firstGlyph+2) u32 entries; a glyph's image lives at
//!   CBDT + imageDataOffset + offsetArray[glyph-firstGlyph], with length
//!   to the next entry.
//! - Image record (format 17): height u8, width u8, bearingX i8,
//!   bearingY i8, advance u8, dataLength u32 BE, then PNG bytes.

/// A parsed CBLC strike: enough information to locate any glyph's PNG.
pub struct CblcStrike {
    /// Absolute offset of the CBLC table in the font file.
    cblc_off: usize,
    /// Absolute offset of the CBDT table in the font file.
    cbdt_off: usize,
    /// Index sub tables, sorted by first glyph.
    subs: Vec<IndexSub>,
    /// Strike ppem (design size); bitmaps are scaled from this.
    pub ppem_x: u8,
    pub ppem_y: u8,
}

struct IndexSub {
    first: u32,
    last: u32,
    /// Offset of the index sub table, relative to CBLC start.
    sub_off: usize,
}

/// One glyph's PNG image plus its metrics.
pub struct ColorGlyphImage<'a> {
    pub width: usize,
    pub height: usize,
    pub bearing_x: i32,
    /// Vertical distance from the baseline to the bitmap TOP (positive
    /// up), as stored in the font.
    pub bearing_y: i32,
    pub advance: i32,
    pub png: &'a [u8],
}

fn u16_at(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn u32_at(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Find a table's (offset, length) in an sfnt table directory.
fn table_record(data: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let num_tables = u16_at(data, 4)? as usize;
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        if data.get(rec..rec + 4)? == tag {
            let off = u32_at(data, rec + 8)? as usize;
            let len = u32_at(data, rec + 12)? as usize;
            if off.checked_add(len)? <= data.len() {
                return Some((off, len));
            }
            return None;
        }
    }
    None
}

impl CblcStrike {
    /// Parse the first bitmap strike of a font. Returns None if the font
    /// has no CBLC/CBDT tables or the structure is unsupported/malformed.
    pub fn parse(font: &[u8]) -> Option<CblcStrike> {
        let (cblc_off, cblc_len) = table_record(font, b"CBLC")?;
        let (cbdt_off, _cbdt_len) = table_record(font, b"CBDT")?;
        let c = font.get(cblc_off..cblc_off + cblc_len)?;
        if u32_at(c, 0)? != 0x0003_0000 {
            return None; // version 3.0 only
        }
        let num_sizes = u32_at(c, 4)? as usize;
        if num_sizes == 0 {
            return None;
        }
        // First BitmapSizeTable at offset 8, 48 bytes each.
        let bst = 8usize;
        let array_off = u32_at(c, bst)? as usize;
        let num_subs = u32_at(c, bst + 8)? as usize;
        let ppem_x = *c.get(bst + 44)?;
        let ppem_y = *c.get(bst + 45)?;
        if num_subs > 64 {
            return None; // sanity bound
        }
        // indexSubTableArrayOffset is relative to the CBLC table start.
        let array_start = array_off;
        let mut subs = Vec::with_capacity(num_subs);
        for i in 0..num_subs {
            let e = array_start.checked_add(i * 8)?;
            let first = u16_at(c, e)? as u32;
            let last = u16_at(c, e + 2)? as u32;
            let addl = u32_at(c, e + 4)? as usize;
            if first > last {
                return None;
            }
            let sub_off = array_start.checked_add(addl)?;
            // Validate the sub table header now so bad fonts fail fast.
            let index_format = u16_at(c, sub_off)?;
            let image_format = u16_at(c, sub_off + 2)?;
            if !matches!(index_format, 1 | 3) || image_format != 17 {
                return None; // only offset-array + PNG strikes supported
            }
            subs.push(IndexSub {
                first,
                last,
                sub_off,
            });
        }
        Some(CblcStrike {
            cblc_off,
            cbdt_off,
            subs,
            ppem_x,
            ppem_y,
        })
    }

    /// Look up a glyph's PNG image. `font` must be the same data passed
    /// to [`CblcStrike::parse`].
    pub fn glyph_png<'a>(&self, font: &'a [u8], glyph_id: u32) -> Option<ColorGlyphImage<'a>> {
        let sub = self
            .subs
            .iter()
            .find(|s| glyph_id >= s.first && glyph_id <= s.last)?;
        let c = font.get(self.cblc_off..)?;
        let d = font.get(self.cbdt_off..)?;
        let image_data_off = u32_at(c, sub.sub_off + 4)? as usize;
        // Offset array: (last - first + 2) u32 entries at sub_off + 8.
        let idx = (glyph_id - sub.first) as usize;
        let n_entries = (sub.last - sub.first) as usize + 2;
        if idx + 1 >= n_entries {
            return None;
        }
        let arr = sub.sub_off.checked_add(8)?;
        let rel_start = u32_at(c, arr + idx * 4)? as usize;
        let rel_end = u32_at(c, arr + (idx + 1) * 4)? as usize;
        if rel_end < rel_start {
            return None;
        }
        let start = image_data_off.checked_add(rel_start)?;
        let end = image_data_off.checked_add(rel_end)?;
        let rec = d.get(start..end)?;
        if rec.len() < 9 {
            return None;
        }
        // smallGlyphMetrics: height, width, bearingX, bearingY, advance.
        let height = rec[0] as usize;
        let width = rec[1] as usize;
        let bearing_x = rec[2] as i8 as i32;
        let bearing_y = rec[3] as i8 as i32;
        let advance = rec[4] as i32;
        let data_len = u32::from_be_bytes([rec[5], rec[6], rec[7], rec[8]]) as usize;
        let png = rec.get(9..9 + data_len)?;
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        Some(ColorGlyphImage {
            width,
            height,
            bearing_x,
            bearing_y,
            advance,
            png,
        })
    }
}

/// One RGBA atlas page for color glyphs (4 bytes per pixel).
pub const COLOR_PAGE_SIZE: usize = 1024;
/// Maximum color atlas pages: 2 × 4 MiB = 8 MiB GPU/CPU bound.
pub const MAX_COLOR_PAGES: usize = 2;
/// Bound on cached color glyphs (each up to a 2-cell box of RGBA).
pub const MAX_COLOR_GLYPH_CACHE: usize = 512;

pub struct ColorAtlasPage {
    pub data: Vec<u8>,
    shelf_y: usize,
    shelf_height: usize,
    shelf_x: usize,
    pub last_used: u64,
    pub generation: u64,
    pub write_counter: u64,
}

impl ColorAtlasPage {
    fn new() -> Self {
        ColorAtlasPage {
            data: vec![0u8; COLOR_PAGE_SIZE * COLOR_PAGE_SIZE * 4],
            shelf_y: 0,
            shelf_height: 0,
            shelf_x: 0,
            last_used: 0,
            generation: 0,
            write_counter: 0,
        }
    }

    fn clear(&mut self) {
        self.data.iter_mut().for_each(|b| *b = 0);
        self.shelf_y = 0;
        self.shelf_height = 0;
        self.shelf_x = 0;
        self.generation = self.generation.wrapping_add(1);
        self.write_counter = self.write_counter.wrapping_add(1);
    }

    fn alloc(&mut self, w: usize, h: usize) -> Option<(usize, usize)> {
        if w == 0 || h == 0 || w > COLOR_PAGE_SIZE || h > COLOR_PAGE_SIZE {
            return None;
        }
        let w = w + 2; // 1px padding against linear-filter bleeding
        let h = h + 2;
        if self.shelf_x + w > COLOR_PAGE_SIZE {
            self.shelf_y += self.shelf_height;
            self.shelf_x = 0;
            self.shelf_height = 0;
        }
        if self.shelf_y + h > COLOR_PAGE_SIZE {
            return None;
        }
        let pos = (self.shelf_x, self.shelf_y);
        self.shelf_x += w;
        self.shelf_height = self.shelf_height.max(h);
        Some(pos)
    }
}

/// Placement of a color glyph inside the color atlas.
#[derive(Clone, Copy)]
pub struct ColorGlyphPlacement {
    pub page: u32,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// Shelf-packed RGBA atlas for color (emoji) glyphs, with LRU page
/// eviction mirroring the monochrome atlas policy.
/// Shelf-packed RGBA atlas for color (emoji) glyphs, with LRU page
/// eviction mirroring the monochrome atlas policy.
#[derive(Default)]
pub struct ColorAtlas {
    pages: Vec<ColorAtlasPage>,
    clock: u64,
    /// Bumped whenever a page is evicted; cache entries from older
    /// epochs hold stale placements and must be re-rasterized.
    epoch: u64,
}

impl ColorAtlas {
    pub fn page(&self, page: u32) -> Option<&ColorAtlasPage> {
        self.pages.get(page as usize)
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Allocate and write an RGBA glyph bitmap. Returns None if the
    /// atlas is full (callers then reset cache + atlas).
    pub fn alloc(&mut self, w: usize, h: usize, rgba: &[u8]) -> Option<ColorGlyphPlacement> {
        if rgba.len() != w * h * 4 {
            return None;
        }
        self.clock = self.clock.wrapping_add(1);
        let clock = self.clock;
        // Try existing pages (least-recently-used first gets retried
        // last; simple linear scan is fine at this page count).
        for (i, page) in self.pages.iter_mut().enumerate() {
            if let Some((x, y)) = page.alloc(w, h) {
                page.last_used = clock;
                page.write_counter = page.write_counter.wrapping_add(1);
                let base = (y * COLOR_PAGE_SIZE + x) * 4;
                for row in 0..h {
                    let dst = base + row * COLOR_PAGE_SIZE * 4;
                    let src = row * w * 4;
                    page.data[dst..dst + w * 4].copy_from_slice(&rgba[src..src + w * 4]);
                }
                return Some(ColorGlyphPlacement {
                    page: i as u32,
                    x,
                    y,
                    w,
                    h,
                });
            }
        }
        // No space in existing pages: add a new page, or evict the
        // least-recently-used page and retry it (now empty).
        let target = if self.pages.len() < MAX_COLOR_PAGES {
            self.pages.push(ColorAtlasPage::new());
            self.pages.len() - 1
        } else {
            let lru = self
                .pages
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| p.last_used)
                .map(|(i, _)| i)?;
            self.pages[lru].clear();
            self.epoch = self.epoch.wrapping_add(1);
            lru
        };
        let page = &mut self.pages[target];
        let (x, y) = page.alloc(w, h)?;
        page.last_used = clock;
        page.write_counter = page.write_counter.wrapping_add(1);
        let base = (y * COLOR_PAGE_SIZE + x) * 4;
        for row in 0..h {
            let dst = base + row * COLOR_PAGE_SIZE * 4;
            let src = row * w * 4;
            page.data[dst..dst + w * 4].copy_from_slice(&rgba[src..src + w * 4]);
        }
        Some(ColorGlyphPlacement {
            page: target as u32,
            x,
            y,
            w,
            h,
        })
    }

    /// Drop all pages (used when the glyph cache is reset so no stale
    /// placements survive).
    pub fn reset(&mut self) {
        for p in &mut self.pages {
            p.clear();
        }
        self.epoch = self.epoch.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rejects_garbage_without_panicking() {
        // Random and truncated inputs must return None, never panic.
        assert!(CblcStrike::parse(b"").is_none());
        assert!(CblcStrike::parse(b"hello world").is_none());
        let mut rng = 0x12345678u64;
        let mut data = vec![0u8; 4096];
        for b in &mut data {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            *b = rng as u8;
        }
        assert!(CblcStrike::parse(&data).is_none());
        // Truncated versions of a real font must not panic either.
        if let Ok(font) = std::fs::read("/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf") {
            for len in [0, 4, 12, 100, 4096, 100_000, font.len() / 2] {
                let _ = CblcStrike::parse(&font[..len.min(font.len())]);
            }
            // Corrupt every byte of the CBLC header region in turn.
            if let Some((off, _)) = find_table(&font, b"CBLC") {
                for i in 0..64 {
                    let mut corrupted = font.clone();
                    if off + i < corrupted.len() {
                        corrupted[off + i] ^= 0xFF;
                        let _ = CblcStrike::parse(&corrupted);
                    }
                }
            }
        }
    }

    fn find_table(data: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
        let num = u16::from_be_bytes([data[4], data[5]]) as usize;
        for i in 0..num {
            let rec = 12 + i * 16;
            if data.get(rec..rec + 4)? == tag {
                let off = u32::from_be_bytes([
                    data[rec + 8],
                    data[rec + 9],
                    data[rec + 10],
                    data[rec + 11],
                ]) as usize;
                let len = u32::from_be_bytes([
                    data[rec + 12],
                    data[rec + 13],
                    data[rec + 14],
                    data[rec + 15],
                ]) as usize;
                return Some((off, len));
            }
        }
        None
    }

    /// Against the real Noto Color Emoji when installed (Linux dev
    /// environments); skipped silently elsewhere.
    #[test]
    fn system_noto_color_emoji_strike() {
        let Ok(font) = std::fs::read("/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf") else {
            eprintln!("Noto Color Emoji not installed; skipping");
            return;
        };
        let strike = CblcStrike::parse(&font).expect("parse CBLC");
        let face = ttf_parser::Face::parse(&font, 0).unwrap();
        let gid = face
            .glyph_index('\u{1F600}')
            .expect("grinning face in cmap")
            .0 as u32;
        let img = strike.glyph_png(&font, gid).expect("glyph png");
        assert_eq!((img.width, img.height), (136, 128));
        assert!(img.png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(img.bearing_y > 0);
        // A char not in the font must return None.
        let missing = face.glyph_index('\u{10FFFF}');
        assert!(missing.is_none() || strike.glyph_png(&font, missing.unwrap().0 as u32).is_none());
    }

    #[cfg(feature = "color-emoji")]
    #[test]
    fn system_noto_png_decodes_to_rgba() {
        let Ok(font) = std::fs::read("/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf") else {
            eprintln!("Noto Color Emoji not installed; skipping");
            return;
        };
        let strike = CblcStrike::parse(&font).unwrap();
        let face = ttf_parser::Face::parse(&font, 0).unwrap();
        let gid = face.glyph_index('\u{1F600}').unwrap().0 as u32;
        let img = strike.glyph_png(&font, gid).unwrap();
        let decoded = image::load_from_memory_with_format(img.png, image::ImageFormat::Png)
            .expect("decode")
            .to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (136, 128));
        // The grinning face must have some non-transparent, colored pixels.
        let colored = decoded
            .pixels()
            .filter(|p| p.0[3] > 0 && (p.0[0] != p.0[1] || p.0[1] != p.0[2]))
            .count();
        assert!(colored > 100, "expected colored pixels, got {colored}");
    }

    #[test]
    fn color_atlas_alloc_and_evict() {
        let mut atlas = ColorAtlas::default();
        let px = vec![0xAB; 4 * 4 * 4]; // 4x4 RGBA
        let p0 = atlas.alloc(4, 4, &px).expect("first alloc");
        assert_eq!(p0.page, 0);
        assert_eq!(atlas.page_count(), 1);
        // Page data round-trips.
        let page = atlas.page(0).unwrap();
        let base = (p0.y * COLOR_PAGE_SIZE + p0.x) * 4;
        assert_eq!(page.data[base], 0xAB);
        // Wrong-size input is rejected.
        assert!(atlas.alloc(4, 4, &px[..8]).is_none());
        // Epoch is stable until eviction.
        let epoch = atlas.epoch();
        assert_eq!(atlas.epoch(), epoch);
        // Fill both pages with big allocations to force eviction.
        let big = vec![0u8; 1000 * 1000 * 4];
        for _ in 0..8 {
            let _ = atlas.alloc(1000, 1000, &big);
        }
        assert!(atlas.page_count() <= MAX_COLOR_PAGES);
        assert!(atlas.epoch() > epoch, "eviction must bump the epoch");
    }
}
