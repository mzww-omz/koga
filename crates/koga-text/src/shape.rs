//! Text shaping via rustybuzz (HarfBuzz port).
//!
//! Shaping happens per *run* (contiguous same-style cells). The terminal
//! grid remains the layout authority: shaped glyph advances are used for
//! positioning within the run, but cell boundaries still determine which
//! cells exist. Multi-cell ligatures are emitted once at their first
//! cell; the render model marks covered cells as consumed.

/// One shaped glyph with its position within the run.
#[derive(Clone, Copy, Debug)]
pub struct ShapedGlyph {
    /// Glyph ID in the face (ttf-parser/rustybuzz glyph id; fontdue
    /// `rasterize_indexed` accepts the same ids).
    pub glyph_id: u32,
    /// Byte offset of the source cluster in the run text.
    pub cluster: u32,
    /// Pen advance after this glyph, in font units scaled by the caller
    /// (rustybuzz returns pixels when the face upem is scaled — we shape
    /// at upem scale and scale by px_size/upem at raster time; see
    /// `shape_run` which normalizes to pixels via `px_scale`).
    pub x_advance: f32,
    pub y_advance: f32,
    pub x_offset: f32,
    pub y_offset: f32,
}

/// Shape a text run. `px_scale` converts font units to pixels
/// (px_size / face.units_per_em). Ligatures (`liga`, `clig`, `calt`)
/// are enabled when `ligatures` is true.
pub fn shape_run(
    face: &rustybuzz::Face,
    text: &str,
    ligatures: bool,
    px_scale: f32,
) -> Vec<ShapedGlyph> {
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();

    let features: &[rustybuzz::Feature] = if ligatures {
        &[
            rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"liga"), 1, ..),
            rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"clig"), 1, ..),
            rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"calt"), 1, ..),
        ]
    } else {
        &[
            rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"liga"), 0, ..),
            rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"clig"), 0, ..),
            rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"calt"), 0, ..),
        ]
    };

    let output = rustybuzz::shape(face, features, buffer);
    let infos = output.glyph_infos();
    let positions = output.glyph_positions();

    infos
        .iter()
        .zip(positions.iter())
        .map(|(info, pos)| ShapedGlyph {
            glyph_id: info.glyph_id,
            cluster: info.cluster,
            x_advance: pos.x_advance as f32 * px_scale,
            y_advance: pos.y_advance as f32 * px_scale,
            x_offset: pos.x_offset as f32 * px_scale,
            y_offset: pos.y_offset as f32 * px_scale,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_test_face() -> Option<(Vec<u8>, u32)> {
        // DejaVu Sans Mono ships on most Linux dev machines and in this
        // container; tests skip gracefully when absent.
        let path = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf";
        let data = std::fs::read(path).ok()?;
        Some((data, 0))
    }

    #[test]
    fn shapes_ascii_run() {
        let Some((data, index)) = load_test_face() else {
            eprintln!("skipping: DejaVu Sans Mono not installed");
            return;
        };
        let face = rustybuzz::Face::from_slice(&data, index).unwrap();
        let upem = face.units_per_em() as f32;
        let glyphs = shape_run(&face, "abc", false, 16.0 / upem);
        assert_eq!(glyphs.len(), 3, "one glyph per char without ligatures");
        assert!(glyphs.iter().all(|g| g.x_advance > 0.0));
        // Monospace: equal advances.
        assert!((glyphs[0].x_advance - glyphs[1].x_advance).abs() < 0.01);
    }

    #[test]
    fn cluster_offsets_are_byte_offsets() {
        let Some((data, index)) = load_test_face() else {
            return;
        };
        let face = rustybuzz::Face::from_slice(&data, index).unwrap();
        let upem = face.units_per_em() as f32;
        // Multi-byte UTF-8: cluster must be the BYTE offset.
        let glyphs = shape_run(&face, "aé", false, 16.0 / upem);
        assert_eq!(glyphs.len(), 2);
        assert_eq!(glyphs[0].cluster, 0);
        assert_eq!(glyphs[1].cluster, 1, "é starts at byte 1");
    }

    #[test]
    fn disabling_ligatures_changes_nothing_for_plain_ascii() {
        let Some((data, index)) = load_test_face() else {
            return;
        };
        let face = rustybuzz::Face::from_slice(&data, index).unwrap();
        let upem = face.units_per_em() as f32;
        let a = shape_run(&face, "abc", true, 16.0 / upem);
        let b = shape_run(&face, "abc", false, 16.0 / upem);
        assert_eq!(a.len(), b.len());
    }
}
