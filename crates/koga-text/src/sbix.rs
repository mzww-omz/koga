//! sbix color glyph support (Apple Color Emoji on macOS).
//!
//! sbix strikes store per-glyph images (PNG, JPEG, or TIFF) with a
//! per-glyph origin offset. Apple Color Emoji uses the `png ` graphic
//! type, which feeds the same PNG decode path as CBDT/CBLC
//! (Noto Color Emoji), so both font formats share one rasterization
//! pipeline in `FontSystem`.
//!
//! Layout (verified against the OpenType spec):
//! - sbix header: version u16 (=1), flags u16, numStrikes u32,
//!   strikeOffsets u32[numStrikes] (from table start).
//! - Strike: ppem u16, resolution u16, glyphDataOffsets
//!   u32[numGlyphs+1] (from strike start).
//! - Glyph data: originOffsetX i16, originOffsetY i16, graphicType
//!   4 bytes (`png `, `jpg `, `tif `), then image bytes up to the next
//!   glyph's offset.
//!
//! Only PNG graphic types are decoded; others are skipped safely.

use crate::cbdt::ColorGlyphImage;

/// A parsed sbix font: strike table locations.
pub struct SbixFont {
    /// Absolute offset of the sbix table in the font file.
    table_off: usize,
    /// Strike records: (offset from table start, ppem).
    strikes: Vec<(usize, u16)>,
    /// Number of glyphs (from maxp, needed to bound offset arrays).
    num_glyphs: u16,
}

fn u16_at(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn i16_at(data: &[u8], off: usize) -> Option<i16> {
    data.get(off..off + 2)
        .map(|b| i16::from_be_bytes([b[0], b[1]]))
}

fn u32_at(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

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

impl SbixFont {
    /// Parse the sbix table. Returns None when absent or malformed.
    pub fn parse(font: &[u8]) -> Option<SbixFont> {
        let (table_off, table_len) = table_record(font, b"sbix")?;
        let t = font.get(table_off..table_off + table_len)?;
        if u16_at(t, 0)? != 1 {
            return None; // version 1 only
        }
        let num_strikes = u32_at(t, 4)? as usize;
        if num_strikes == 0 || num_strikes > 64 {
            return None;
        }
        let num_glyphs = table_record(font, b"maxp")
            .and_then(|(off, _)| u16_at(font, off + 4))
            .unwrap_or(0);
        let mut strikes = Vec::with_capacity(num_strikes);
        for i in 0..num_strikes {
            let off = u32_at(t, 8 + i * 4)? as usize;
            let ppem = u16_at(t, off)?;
            // Validate the strike header and offset array bounds.
            let n = num_glyphs as usize + 1;
            let arr_end = off.checked_add(4 + n * 4)?;
            if arr_end > t.len() {
                return None;
            }
            strikes.push((off, ppem));
        }
        Some(SbixFont {
            table_off,
            strikes,
            num_glyphs,
        })
    }

    /// Extract a glyph's PNG, choosing the strike whose ppem is closest
    /// to `target_px` (preferring the largest strike not exceeding it,
    /// else the smallest available).
    pub fn glyph_png<'a>(
        &self,
        font: &'a [u8],
        glyph_id: u32,
        target_px: u32,
    ) -> Option<ColorGlyphImage<'a>> {
        if glyph_id >= self.num_glyphs as u32 {
            return None;
        }
        let t = font.get(self.table_off..)?;
        // Strike choice: the largest ppem not exceeding the target;
        // if all strikes are larger, the smallest one.
        let target = target_px.min(u16::MAX as u32) as u16;
        let mut best: Option<(usize, u16)> = None;
        for &(off, ppem) in &self.strikes {
            let better = match best {
                None => true,
                Some((_, bp)) => {
                    if bp <= target {
                        // Current best fits: prefer a larger fitting ppem.
                        ppem <= target && ppem > bp
                    } else {
                        // Current best overshoots: prefer a smaller ppem,
                        // or any fitting ppem.
                        ppem < bp
                    }
                }
            };
            if better {
                best = Some((off, ppem));
            }
        }
        let (strike_off, _) = best?;
        let gid = glyph_id as usize;
        let n = self.num_glyphs as usize + 1;
        if strike_off + 4 + n * 4 > t.len() {
            return None;
        }
        let start = u32_at(t, strike_off + 4 + gid * 4)? as usize;
        let end = u32_at(t, strike_off + 4 + (gid + 1) * 4)? as usize;
        if end <= start {
            return None; // empty glyph slot
        }
        let rec = t.get(strike_off + start..strike_off + end)?;
        if rec.len() < 8 {
            return None;
        }
        let origin_x = i16_at(rec, 0)? as i32;
        let origin_y = i16_at(rec, 2)? as i32;
        let graphic_type = rec.get(4..8)?;
        if graphic_type != b"png " {
            return None; // jpg/tiff unsupported in v1
        }
        let png = rec.get(8..)?;
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        // Image dimensions come from the PNG IHDR.
        let (w, h) = png_dimensions(png)?;
        Some(ColorGlyphImage {
            width: w,
            height: h,
            bearing_x: origin_x,
            bearing_y: origin_y,
            advance: 0,
            png,
        })
    }
}

/// Read width/height from a PNG IHDR (bytes 16..24).
fn png_dimensions(png: &[u8]) -> Option<(usize, usize)> {
    let ihdr = png.get(16..24)?;
    let w = u32::from_be_bytes([ihdr[0], ihdr[1], ihdr[2], ihdr[3]]) as usize;
    let h = u32::from_be_bytes([ihdr[4], ihdr[5], ihdr[6], ihdr[7]]) as usize;
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    Some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal synthetic font with one sbix strike containing
    /// one PNG glyph, to test the parser without Apple fonts.
    fn synthetic_sbix_font(png: &[u8]) -> Vec<u8> {
        let num_glyphs: u16 = 2;
        // sbix table: header(8) + strikeOffsets(4) + strike
        // strike: ppem(2) + res(2) + offsets(3*4) + glyph0 data + glyph1(empty)
        let glyph_data = {
            let mut g = Vec::new();
            g.extend_from_slice(&10i16.to_be_bytes()); // originX
            g.extend_from_slice(&20i16.to_be_bytes()); // originY
            g.extend_from_slice(b"png ");
            g.extend_from_slice(png);
            g
        };
        let strike_len = 4 + (num_glyphs as usize + 1) * 4 + glyph_data.len();
        let sbix_len = 8 + 4 + strike_len;

        // sfnt header: 2 tables (maxp, sbix)
        let mut font = Vec::new();
        font.extend_from_slice(&0x00010000u32.to_be_bytes()); // version
        font.extend_from_slice(&2u16.to_be_bytes()); // numTables
        font.extend_from_slice(&16u16.to_be_bytes()); // searchRange (unused)
        font.extend_from_slice(&0u16.to_be_bytes());
        font.extend_from_slice(&0u16.to_be_bytes());
        let maxp_off = 12 + 2 * 16;
        let maxp_len = 6u32;
        let sbix_off = maxp_off + maxp_len as usize;
        // maxp record
        font.extend_from_slice(b"maxp");
        font.extend_from_slice(&0u32.to_be_bytes());
        font.extend_from_slice(&(maxp_off as u32).to_be_bytes());
        font.extend_from_slice(&maxp_len.to_be_bytes());
        // sbix record
        font.extend_from_slice(b"sbix");
        font.extend_from_slice(&0u32.to_be_bytes());
        font.extend_from_slice(&(sbix_off as u32).to_be_bytes());
        font.extend_from_slice(&(sbix_len as u32).to_be_bytes());
        // maxp data: version + numGlyphs
        font.extend_from_slice(&0x00005000u32.to_be_bytes());
        font.extend_from_slice(&num_glyphs.to_be_bytes());
        // sbix data
        let sbix_start = font.len();
        font.extend_from_slice(&1u16.to_be_bytes()); // version
        font.extend_from_slice(&1u16.to_be_bytes()); // flags
        font.extend_from_slice(&1u32.to_be_bytes()); // numStrikes
        font.extend_from_slice(&12u32.to_be_bytes()); // strike offset (from sbix start)
                                                      // strike at sbix_start + 12
        font.extend_from_slice(&128u16.to_be_bytes()); // ppem
        font.extend_from_slice(&72u16.to_be_bytes()); // resolution
        let offsets_base = font.len();
        // glyph 0 offset (from strike start = sbix_start+12): header 4 + 3*4 = 16
        font.extend_from_slice(&16u32.to_be_bytes());
        // glyph 1 offset = end of glyph 0 data
        font.extend_from_slice(&(16 + glyph_data.len() as u32).to_be_bytes());
        // sentinel (numGlyphs+1 entries: we wrote 2, need 3)
        font.extend_from_slice(&(16 + glyph_data.len() as u32).to_be_bytes());
        debug_assert_eq!(font.len() - (sbix_start + 12), 4 + 3 * 4);
        let _ = offsets_base;
        font.extend_from_slice(&glyph_data);
        font
    }

    /// Minimal valid 1x1 PNG (accepted by the dimension sniffer; full
    /// decode is tested through the CBDT path with real fonts).
    fn tiny_png() -> Vec<u8> {
        // 1x1 PNG header + IHDR; enough for png_dimensions.
        let mut v = vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, b'I', b'H', b'D', b'R',
        ];
        v.extend_from_slice(&1u32.to_be_bytes()); // width
        v.extend_from_slice(&1u32.to_be_bytes()); // height
        v.extend_from_slice(&[8, 6, 0, 0, 0]);
        v
    }

    #[test]
    fn parses_synthetic_sbix() {
        let font = synthetic_sbix_font(&tiny_png());
        let sbix = SbixFont::parse(&font).expect("parse sbix");
        let img = sbix.glyph_png(&font, 0, 128).expect("glyph 0 png");
        assert_eq!((img.width, img.height), (1, 1));
        assert_eq!(img.bearing_x, 10);
        assert_eq!(img.bearing_y, 20);
        // Glyph 1 has an empty slot.
        assert!(sbix.glyph_png(&font, 1, 128).is_none());
        // Out of range glyph.
        assert!(sbix.glyph_png(&font, 5, 128).is_none());
    }

    #[test]
    fn rejects_garbage() {
        assert!(SbixFont::parse(b"").is_none());
        assert!(SbixFont::parse(b"not a font at all").is_none());
        let mut font = synthetic_sbix_font(&tiny_png());
        // Truncations must not panic.
        for len in [0, 12, 30, 50, font.len() - 1] {
            let _ = SbixFont::parse(&font[..len]);
        }
        // Corrupt the sbix tag.
        let pos = font
            .windows(4)
            .position(|w| w == b"sbix")
            .expect("sbix tag");
        font[pos] = b'X';
        assert!(SbixFont::parse(&font).is_none());
    }
}
