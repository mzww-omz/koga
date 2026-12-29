//! # koga-text
//!
//! Typography pipeline (Phase J / P5):
//!
//! ```text
//! font discovery (fontdb) → face loading (fontdue + ttf-parser)
//!   → shaping (rustybuzz: ligatures, combining, CJK)
//!   → rasterization (fontdue, antialiased coverage bitmaps)
//!   → glyph atlas cache (CPU-side pages, shelf packing, bounded)
//!   → (GPU upload happens in the render backend, not here)
//! ```
//!
//! No GPU types leak into this crate; the atlas is plain CPU memory that
//! backends upload as textures. All logic is headless-testable.
//!
//! Color emoji: CBDT/CBLC PNG strikes (Noto Color Emoji, Segoe UI
//! Emoji) are decoded behind the `color-emoji` cargo feature (GUI
//! builds only). sbix (Apple Color Emoji) and COLR/CPAL are not yet
//! supported; emoji then fall back to monochrome outline fonts.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

static NEXT_CACHE_EPOCH: AtomicU64 = AtomicU64::new(1);

fn next_cache_epoch() -> u64 {
    NEXT_CACHE_EPOCH.fetch_add(1, Ordering::Relaxed)
}

use fontdb::{Database, Family, Query, Style, Weight};

pub mod atlas;
pub mod cbdt;
#[cfg(target_os = "macos")]
pub mod coretext;
#[cfg(all(unix, not(target_os = "macos")))]
pub mod fontconfig;
pub mod sbix;
pub mod shape;

pub use atlas::{AtlasPage, CachedGlyph, GlyphCache};
pub use shape::{shape_run, ShapedGlyph};

/// Identifier for a loaded face variant.
pub type FaceId = usize;

/// One loaded font face (a specific family+weight+style variant).
pub struct Face {
    pub id: FaceId,
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    post_script_name: String,
    source: String,
    data: Arc<[u8]>,
    index: u32,
    fontdue: fontdue::Font,
}

/// One-shot description of a selected font face. Constructing this is
/// intentionally explicit so normal rendering pays no logging cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceDiagnostics {
    pub family: String,
    pub post_script_name: String,
    pub source: String,
    pub bold: bool,
    pub italic: bool,
}

impl std::fmt::Display for FaceDiagnostics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let style = match (self.bold, self.italic) {
            (true, true) => "bold italic",
            (true, false) => "bold",
            (false, true) => "italic",
            (false, false) => "regular",
        };
        let name = if self.post_script_name.is_empty() {
            &self.family
        } else {
            &self.post_script_name
        };
        write!(f, "{} ({}, {}), {}", name, self.family, style, self.source)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FallbackDiagnostics {
    pub requested_family: String,
    pub resolved: Option<FaceDiagnostics>,
}

/// Font resolution snapshot for startup, reload, and `--diagnostics`.
#[derive(Clone, Debug, PartialEq)]
pub struct FontDiagnostics {
    pub requested_family: String,
    pub resolved_family: Option<String>,
    pub selected_face: Option<FaceDiagnostics>,
    pub fallback_chain: Vec<FallbackDiagnostics>,
    pub px_size: f32,
    pub cell_width: f32,
    pub cell_height: f32,
}

impl FontDiagnostics {
    /// Concise human-readable lines; no timestamps or per-frame data.
    pub fn lines(&self) -> Vec<String> {
        let fallback = if self.fallback_chain.is_empty() {
            "none".to_string()
        } else {
            self.fallback_chain
                .iter()
                .map(|entry| match &entry.resolved {
                    Some(face) => format!("{} => {}", entry.requested_family, face),
                    None => format!("{} => unavailable", entry.requested_family),
                })
                .collect::<Vec<_>>()
                .join("; ")
        };
        vec![
            format!("requested family: {:?}", self.requested_family),
            format!(
                "resolved family: {}",
                self.resolved_family.as_deref().unwrap_or("unavailable")
            ),
            format!(
                "selected face: {}",
                self.selected_face
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "unavailable".to_string())
            ),
            format!("fallback chain: {fallback}"),
            format!(
                "effective size: {:.2}px; cell {:.0}x{:.0}px",
                self.px_size, self.cell_width, self.cell_height
            ),
        ]
    }
}

impl Face {
    /// Glyph index for a char, if this face covers it.
    ///
    /// Returns `None` when the char is absent from the cmap **or** maps
    /// to glyph ID 0 (`.notdef`). A cmap entry pointing at .notdef is a
    /// font's way of saying "I have a slot for this codepoint but no
    /// real glyph" — treating it as coverage would render the .notdef
    /// box (or blank) instead of falling through to a font that actually
    /// covers the char. Found during Phase VII glyph audit: several CJK
    /// and symbol fonts map unused codepoints to glyph 0.
    pub fn glyph_index(&self, c: char) -> Option<u32> {
        let face = ttf_parser::Face::parse(&self.data, self.index).ok()?;
        match face.glyph_index(c) {
            Some(g) if g.0 != 0 => Some(g.0 as u32),
            _ => None,
        }
    }

    /// Raw glyph index including .notdef (glyph 0). Used by diagnostics
    /// to distinguish "not in cmap" from "mapped to .notdef".
    pub fn raw_glyph_index(&self, c: char) -> Option<u32> {
        let face = ttf_parser::Face::parse(&self.data, self.index).ok()?;
        face.glyph_index(c).map(|g| g.0 as u32)
    }

    fn rustybuzz_face(&self) -> Option<rustybuzz::Face<'_>> {
        rustybuzz::Face::from_slice(&self.data, self.index)
    }
}

fn format_font_source(source: &fontdb::Source) -> String {
    match source {
        fontdb::Source::Binary(_) => "<memory>".to_string(),
        fontdb::Source::File(path) => path.display().to_string(),
        fontdb::Source::SharedFile(path, _) => path.display().to_string(),
    }
}

#[cfg(unix)]
fn font_post_script_name(data: &[u8], index: u32) -> String {
    ttf_parser::Face::parse(data, index)
        .ok()
        .and_then(|face| {
            face.names()
                .into_iter()
                .find(|name| name.name_id == ttf_parser::name_id::POST_SCRIPT_NAME)
                .and_then(|name| name.to_string())
        })
        .unwrap_or_default()
}

/// Cell metrics derived from the primary font.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// Cell advance width in pixels.
    pub cell_width: f32,
    /// Cell height in pixels (line height).
    pub cell_height: f32,
    /// Distance from cell top to text baseline, in pixels.
    pub baseline: f32,
    /// Font size in pixels.
    pub px_size: f32,
}

/// The typography system: font database, loaded faces, glyph cache.
pub struct FontSystem {
    db: Database,
    faces: Vec<Face>,
    /// (family, bold, italic) → FaceId
    face_index: HashMap<(String, bool, bool), FaceId>,
    /// char → FaceId fallback resolution cache.
    char_face: HashMap<(char, bool, bool), Option<FaceId>>,
    /// Family actually used for primary metrics after any explicit substitution.
    primary_family: String,
    /// Originally requested family, retained for diagnostics and warnings.
    requested_family: String,
    /// Configured fallback families (tried in order).
    fallback_families: Vec<String>,
    pub cache: GlyphCache,
    /// Unique generation for GPU upload invalidation across FontSystem replacement.
    cache_epoch: u64,
    px_size: f32,
    line_height: f32,
    /// Extra pixels added to each cell's advance (config font.letter_spacing).
    letter_spacing: f32,
    metrics: Metrics,
    ligatures: bool,
    shaped_runs: HashMap<FaceId, HashMap<String, Arc<[ShapedGlyph]>>>,
    shaped_count: usize,
    // -- Color emoji (CBDT/CBLC) -----------------------------------------
    /// Color-bitmap faces discovered on demand (fontdue cannot load
    /// CBDT-only fonts: they have no outline tables).
    color_faces: Vec<ColorFace>,
    /// char → color face index (None = no color font covers it).
    color_char_face: HashMap<char, Option<usize>>,
    /// cluster string → (face, glyph) for multi-scalar emoji sequences.
    color_cluster_cache: HashMap<Box<str>, Option<(usize, u32)>>,
    /// (face, glyph, box_w, box_h) → placement cache.
    color_cache: HashMap<(usize, u32, u32, u32), ColorGlyphEntry>,
    color_atlas: cbdt::ColorAtlas,
}

/// A color-bitmap font face (CBDT/CBLC). Loaded lazily on first emoji.
/// `family`/`strike` are only read with the `color-emoji` feature.
#[allow(dead_code)]
struct ColorFace {
    family: String,
    data: Arc<[u8]>,
    face_index: u32,
    source: ColorSource,
}

/// Color bitmap table format of a face.
#[cfg_attr(not(feature = "color-emoji"), allow(dead_code))]
enum ColorSource {
    /// CBDT/CBLC (Noto Color Emoji, Segoe UI Emoji).
    Cbdt(cbdt::CblcStrike),
    /// sbix (Apple Color Emoji).
    Sbix(sbix::SbixFont),
}

/// A color glyph ready to draw: atlas placement plus where to put it
/// relative to the cell box's top-left corner.
#[derive(Clone, Copy)]
pub struct ColorGlyphEntry {
    pub placement: cbdt::ColorGlyphPlacement,
    /// Pixel offset from the cell box top-left to the bitmap top-left.
    pub offset_x: f32,
    pub offset_y: f32,
    /// Drawn size in pixels (already scaled to the cell box).
    pub w: f32,
    pub h: f32,
    /// Atlas epoch when cached; entries from older epochs are stale.
    epoch: u64,
}

impl FontSystem {
    /// Create a font system with system fonts loaded.
    pub fn new(
        primary_family: &str,
        fallback: &[String],
        px_size: f32,
        line_height: f32,
    ) -> FontSystem {
        let mut db = Database::new();
        db.load_system_fonts();
        let mut fs = FontSystem {
            db,
            faces: Vec::new(),
            face_index: HashMap::new(),
            char_face: HashMap::new(),
            primary_family: primary_family.to_string(),
            requested_family: primary_family.to_string(),
            fallback_families: fallback.to_vec(),
            cache: GlyphCache::new(),
            cache_epoch: next_cache_epoch(),
            px_size,
            line_height,
            letter_spacing: 0.0,
            metrics: Metrics {
                cell_width: 8.0,
                cell_height: 16.0,
                baseline: 12.0,
                px_size,
            },
            ligatures: false,
            shaped_runs: HashMap::new(),
            shaped_count: 0,
            color_faces: Vec::new(),
            color_char_face: HashMap::new(),
            color_cluster_cache: HashMap::new(),
            color_cache: HashMap::new(),
            color_atlas: cbdt::ColorAtlas::default(),
        };
        fs.ensure_family_loaded(primary_family, false, false);
        if fs.primary_face().is_none() {
            // An unavailable primary must never disappear into fontdb's
            // generic query. Prefer a configured fallback, then make the
            // final monospace substitution explicit to the caller.
            for family in fs.fallback_families.clone() {
                if fs.ensure_family_loaded(&family, false, false).is_some() {
                    fs.primary_family = family;
                    break;
                }
            }
        }
        if fs.primary_face().is_none() && !primary_family.eq_ignore_ascii_case("monospace") {
            fs.primary_family = "monospace".to_string();
            fs.ensure_family_loaded("monospace", false, false);
        }
        fs.recompute_metrics();
        fs
    }

    /// Originally requested primary family.
    pub fn requested_family(&self) -> &str {
        &self.requested_family
    }

    /// Primary family selected after configured fallback/substitution.
    pub fn primary_family(&self) -> &str {
        &self.primary_family
    }

    /// Regular primary face, if any font could be loaded.
    pub fn primary_face(&self) -> Option<FaceId> {
        self.face_index
            .get(&(self.primary_family.clone(), false, false))
            .copied()
    }

    /// Whether the requested primary was replaced by another family.
    pub fn primary_was_substituted(&self) -> bool {
        self.requested_family != self.primary_family
    }

    pub fn resolved_family(&self) -> Option<&str> {
        self.primary_face().map(|id| self.face(id).family.as_str())
    }

    /// Resolve and describe the primary and configured fallback chain.
    /// Call only for one-shot diagnostics: unresolved entries may invoke
    /// the platform font matcher and load font files.
    pub fn diagnostics(&mut self) -> FontDiagnostics {
        self.ensure_family_loaded(&self.primary_family.clone(), false, false);
        let selected_face = self.primary_face().map(|id| self.face_diagnostics(id));
        let fallback_chain = self
            .fallback_families
            .clone()
            .into_iter()
            .map(|family| {
                let resolved = self
                    .ensure_family_loaded(&family, false, false)
                    .map(|id| self.face_diagnostics(id));
                FallbackDiagnostics {
                    requested_family: family,
                    resolved,
                }
            })
            .collect();
        FontDiagnostics {
            requested_family: self.requested_family.clone(),
            resolved_family: self.resolved_family().map(str::to_string),
            selected_face,
            fallback_chain,
            px_size: self.px_size,
            cell_width: self.metrics.cell_width,
            cell_height: self.metrics.cell_height,
        }
    }

    fn face_diagnostics(&self, id: FaceId) -> FaceDiagnostics {
        let face = self.face(id);
        FaceDiagnostics {
            family: face.family.clone(),
            post_script_name: face.post_script_name.clone(),
            source: face.source.clone(),
            bold: face.bold,
            italic: face.italic,
        }
    }

    pub fn set_ligatures(&mut self, enabled: bool) {
        if self.ligatures != enabled {
            self.clear_shaped_runs();
            self.ligatures = enabled;
        }
    }

    pub fn ligatures(&self) -> bool {
        self.ligatures
    }

    /// Change the font size; clears the glyph cache and recomputes metrics.
    pub fn set_px_size(&mut self, px: f32) {
        if (px - self.px_size).abs() < 0.01 {
            return;
        }
        self.px_size = px;
        self.cache.clear();
        self.cache_epoch = next_cache_epoch();
        self.clear_shaped_runs();
        self.recompute_metrics();
    }

    pub fn px_size(&self) -> f32 {
        self.px_size
    }

    /// Changes whenever cached glyph identities may have changed. GPU
    /// backends use this in addition to per-page write counters.
    pub fn cache_epoch(&self) -> u64 {
        self.cache_epoch
    }

    /// Set extra per-cell advance in pixels. Glyph bitmaps are unaffected
    /// (positions snap to cells), so the raster cache stays valid.
    pub fn set_letter_spacing(&mut self, px: f32) {
        if (px - self.letter_spacing).abs() < 0.001 {
            return;
        }
        self.letter_spacing = px;
        self.recompute_metrics();
    }

    pub fn letter_spacing(&self) -> f32 {
        self.letter_spacing
    }

    pub fn metrics(&self) -> Metrics {
        self.metrics
    }

    /// Load a family variant (regular/bold/italic/bold-italic) if available.
    /// Returns the FaceId or None when the family is not installed.
    pub fn ensure_family_loaded(
        &mut self,
        family: &str,
        bold: bool,
        italic: bool,
    ) -> Option<FaceId> {
        let key = (family.to_string(), bold, italic);
        if let Some(id) = self.face_index.get(&key) {
            return Some(*id);
        }
        // Platform font-configuration authority first: on Linux/FreeBSD
        // ask fontconfig (the same resolution kitty/alacritty/wezterm
        // use) so generic aliases ("monospace") and user fontconfig
        // configuration are honored. On macOS ask CoreText (the system
        // font cascade every native app uses). Falls back to fontdb
        // below when the platform authority is unavailable or the
        // family is unknown to it.
        #[cfg(all(unix, not(target_os = "macos")))]
        if let Some(resolved) = fontconfig::resolve(family, bold, italic) {
            if let Some(id) = self.load_face_file(
                &resolved.file,
                resolved.index,
                &resolved.family,
                family,
                bold,
                italic,
            ) {
                return Some(id);
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(resolved) = coretext::resolve(family, bold, italic) {
            if let Some(id) = self.load_face_file(
                &resolved.file,
                resolved.index,
                &resolved.family,
                family,
                bold,
                italic,
            ) {
                return Some(id);
            }
        }
        // fontdb queries try each family in order. Supplying generic
        // families after a specific name would silently turn an unknown
        // family into an unrelated font, so specific names must be exact.
        let name = Family::Name(family);
        let generic = match family.to_ascii_lowercase().as_str() {
            "monospace" => Some(Family::Monospace),
            "sans-serif" | "system-ui" | "emoji" => Some(Family::SansSerif),
            "serif" | "math" | "fangsong" => Some(Family::Serif),
            "cursive" => Some(Family::Cursive),
            "fantasy" => Some(Family::Fantasy),
            _ => None,
        };
        let families = match &generic {
            Some(family) => std::slice::from_ref(family),
            None => std::slice::from_ref(&name),
        };
        let query = Query {
            families,
            weight: if bold { Weight::BOLD } else { Weight::NORMAL },
            style: if italic { Style::Italic } else { Style::Normal },
            ..Query::default()
        };
        let id = self.db.query(&query)?;
        let (data, index, face_family, post_script_name, source) =
            self.db.with_face_data(id, |data, index| {
                let info = self.db.face(id)?;
                let fam = info
                    .families
                    .first()
                    .map(|n| n.0.clone())
                    .unwrap_or_default();
                Some((
                    data.to_vec(),
                    index,
                    fam,
                    info.post_script_name.clone(),
                    format_font_source(&info.source),
                ))
            })??;
        let data: Arc<[u8]> = Arc::from(data.into_boxed_slice());
        let fontdue = fontdue::Font::from_bytes(
            data.clone(),
            fontdue::FontSettings {
                collection_index: index,
                ..Default::default()
            },
        )
        .ok()?;
        let face_id = self.faces.len();
        self.faces.push(Face {
            id: face_id,
            family: if face_family.is_empty() {
                family.to_string()
            } else {
                face_family
            },
            bold,
            italic,
            post_script_name,
            source,
            data,
            index,
            fontdue,
        });
        self.face_index.insert(key, face_id);
        Some(face_id)
    }

    /// Load a face directly from a font file (used by the fontconfig
    /// and CoreText resolution paths). `index` selects the face within
    /// .ttc collections. Returns None when the file cannot be parsed.
    #[cfg(unix)]
    #[allow(clippy::too_many_arguments)]
    fn load_face_file(
        &mut self,
        file: &std::path::Path,
        index: u32,
        face_family: &str,
        request_family: &str,
        bold: bool,
        italic: bool,
    ) -> Option<FaceId> {
        let key = (request_family.to_string(), bold, italic);
        if let Some(id) = self.face_index.get(&key) {
            return Some(*id);
        }
        let data: Arc<[u8]> = Arc::from(std::fs::read(file).ok()?.into_boxed_slice());
        let fontdue = fontdue::Font::from_bytes(
            data.clone(),
            fontdue::FontSettings {
                collection_index: index,
                ..fontdue::FontSettings::default()
            },
        )
        .ok()?;
        let face_id = self.faces.len();
        let post_script_name = font_post_script_name(&data, index);
        self.faces.push(Face {
            id: face_id,
            family: if face_family.is_empty() {
                request_family.to_string()
            } else {
                face_family.to_string()
            },
            bold,
            italic,
            post_script_name,
            source: file.display().to_string(),
            data,
            index,
            fontdue,
        });
        self.face_index.insert(key, face_id);
        Some(face_id)
    }

    fn face(&self, id: FaceId) -> &Face {
        &self.faces[id]
    }

    /// Resolve which face provides a glyph for `c` under the given style,
    /// walking primary → configured fallbacks → any installed font.
    pub fn resolve_char(&mut self, c: char, bold: bool, italic: bool) -> Option<FaceId> {
        let key = (c, bold, italic);
        if let Some(cached) = self.char_face.get(&key) {
            return *cached;
        }
        let primary = self.ensure_family_loaded(&self.primary_family.clone(), bold, italic);
        let mut result = primary.filter(|id| self.face(*id).glyph_index(c).is_some());

        if result.is_none() {
            for fam in self.fallback_families.clone() {
                if let Some(id) = self.ensure_family_loaded(&fam, bold, italic) {
                    if self.face(id).glyph_index(c).is_some() {
                        result = Some(id);
                        break;
                    }
                }
            }
        }
        if result.is_none() {
            result = self.faces.iter().position(|face| {
                face.bold == bold && face.italic == italic && face.glyph_index(c).is_some()
            });
        }
        if result.is_none() {
            // Last resort, platform authority first: ask the system
            // font authority for a font covering this char (fontconfig
            // on Linux, CoreText cascade on macOS — the same per-char
            // fallback kitty and native apps use). fontdb's own
            // iteration order picked arbitrary fonts — including
            // bitmap-only ones whose glyphs rasterize to nothing
            // (missing CJK glyphs vs kitty) and non-monospace fonts
            // with wrong cell metrics (missing Braille vs Ghostty).
            #[cfg(all(unix, not(target_os = "macos")))]
            if let Some(resolved) = fontconfig::resolve_char(c, bold, italic) {
                if let Some(id) = self.load_face_file(
                    &resolved.file,
                    resolved.index,
                    &resolved.family,
                    &resolved.family,
                    bold,
                    italic,
                ) {
                    if self.face(id).glyph_index(c).is_some() {
                        result = Some(id);
                    }
                }
            }
            #[cfg(target_os = "macos")]
            if let Some(resolved) = coretext::resolve_char(c, bold, italic) {
                if let Some(id) = self.load_face_file(
                    &resolved.file,
                    resolved.index,
                    &resolved.family,
                    &resolved.family,
                    bold,
                    italic,
                ) {
                    if self.face(id).glyph_index(c).is_some() {
                        result = Some(id);
                    }
                }
            }
            // Fallback: any installed font covering the char, in
            // fontdb's order (non-fontconfig platforms).
            if result.is_none() {
                // A database face already identifies its exact collection
                // index. Re-querying by family here scans the entire database
                // for each face on every uncached character.
                let candidates: Vec<_> = self
                    .db
                    .faces()
                    .filter(|f| !f.families.is_empty())
                    .map(|f| f.id)
                    .collect();
                for fid in candidates {
                    let loaded = self.db.with_face_data(fid, |data, index| {
                        let face = ttf_parser::Face::parse(data, index).ok()?;
                        // Reject .notdef (glyph 0) mappings — same rule as
                        // Face::glyph_index above.
                        match face.glyph_index(c) {
                            Some(g) if g.0 != 0 => {}
                            _ => return None,
                        }
                        let info = self.db.face(fid)?;
                        let fam = info
                            .families
                            .first()
                            .map(|n| n.0.clone())
                            .unwrap_or_default();
                        Some((
                            data.to_vec(),
                            index,
                            fam,
                            info.post_script_name.clone(),
                            format_font_source(&info.source),
                        ))
                    });
                    if let Some(Some((data, index, fam, post_script_name, source))) = loaded {
                        let data: Arc<[u8]> = Arc::from(data.into_boxed_slice());
                        if let Ok(fontdue) = fontdue::Font::from_bytes(
                            data.clone(),
                            fontdue::FontSettings {
                                collection_index: index,
                                ..Default::default()
                            },
                        ) {
                            let face_id = self.faces.len();
                            self.faces.push(Face {
                                id: face_id,
                                family: fam.clone(),
                                bold,
                                italic,
                                post_script_name,
                                source,
                                data,
                                index,
                                fontdue,
                            });

                            result = Some(face_id);
                            break;
                        }
                    }
                }
            }
        }
        self.char_face.insert(key, result);
        result
    }

    /// Diagnostic: trace the complete resolution path for one codepoint.
    /// Returns a human-readable report of every step: which faces were
    /// tried, whether each covers the char, and which face was selected.
    /// Used by `--diagnose-glyph` and tests; not on the hot path.
    pub fn diagnose_char(&mut self, c: char, bold: bool, italic: bool) -> Vec<String> {
        let mut lines = Vec::new();
        lines.push(format!(
            "=== Resolution path for U+{:04X} '{}' (bold={}, italic={}) ===",
            c as u32, c, bold, italic
        ));

        // Check cache first.
        let key = (c, bold, italic);
        if let Some(cached) = self.char_face.get(&key) {
            lines.push(format!("cached result: {:?}", cached));
            if let Some(id) = cached {
                let f = self.face(*id);
                lines.push(format!("  -> face #{}: {}", id, f.family));
            }
            return lines;
        }

        // Step 1: primary family.
        lines.push("step 1: primary family".to_string());
        let primary = self.ensure_family_loaded(&self.primary_family.clone(), bold, italic);
        match primary {
            Some(id) => {
                let f = self.face(id);
                let raw = f.raw_glyph_index(c);
                let filtered = f.glyph_index(c);
                lines.push(format!(
                    "  face #{}: {} (source: {})",
                    id, f.family, f.source
                ));
                lines.push(format!("    raw glyph_index: {:?}", raw));
                lines.push(format!("    filtered (rejects .notdef): {:?}", filtered));
                if filtered.is_some() {
                    lines.push(format!("  -> SELECTED face #{}", id));
                    return lines;
                }
            }
            None => lines.push("  primary family not loaded".to_string()),
        }

        // Step 2: configured fallback families.
        lines.push("step 2: configured fallback families".to_string());
        for fam in self.fallback_families.clone() {
            match self.ensure_family_loaded(&fam, bold, italic) {
                Some(id) => {
                    let f = self.face(id);
                    let raw = f.raw_glyph_index(c);
                    let filtered = f.glyph_index(c);
                    lines.push(format!("  fallback '{}': face #{} ({})", fam, id, f.family));
                    lines.push(format!("    raw: {:?}, filtered: {:?}", raw, filtered));
                    if filtered.is_some() {
                        lines.push(format!("  -> SELECTED face #{}", id));
                        return lines;
                    }
                }
                None => lines.push(format!("  fallback '{}': not available", fam)),
            }
        }

        // Step 3: already-loaded faces.
        lines.push("step 3: already-loaded faces".to_string());
        for face in self.faces.iter() {
            if face.bold == bold && face.italic == italic {
                let filtered = face.glyph_index(c);
                if filtered.is_some() {
                    lines.push(format!(
                        "  face #{}: {} -> glyph {:?}",
                        face.id, face.family, filtered
                    ));
                    lines.push(format!("  -> SELECTED face #{}", face.id));
                    return lines;
                }
            }
        }
        lines.push("  no loaded face covers this char".to_string());

        // Step 4: platform font authority (fontconfig on Linux, CoreText on macOS).
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            lines.push("step 4: fontconfig resolve_char".to_string());
            match fontconfig::resolve_char(c, bold, italic) {
                Some(resolved) => {
                    lines.push(format!(
                        "  fontconfig: {} -> {}",
                        resolved.family,
                        resolved.file.display()
                    ));
                    if let Some(id) = self.load_face_file(
                        &resolved.file,
                        resolved.index,
                        &resolved.family,
                        &resolved.family,
                        bold,
                        italic,
                    ) {
                        let f = self.face(id);
                        let filtered = f.glyph_index(c);
                        lines.push(format!(
                            "    loaded as face #{}, filtered: {:?}",
                            id, filtered
                        ));
                        if filtered.is_some() {
                            lines.push(format!("  -> SELECTED face #{}", id));
                            return lines;
                        }
                    }
                }
                None => lines.push("  fontconfig: no match".to_string()),
            }
        }
        #[cfg(target_os = "macos")]
        {
            lines.push("step 4: CoreText resolve_char (system cascade)".to_string());
            match coretext::resolve_char(c, bold, italic) {
                Some(resolved) => {
                    lines.push(format!(
                        "  CoreText: {} -> {}",
                        resolved.family,
                        resolved.file.display()
                    ));
                    if let Some(id) = self.load_face_file(
                        &resolved.file,
                        resolved.index,
                        &resolved.family,
                        &resolved.family,
                        bold,
                        italic,
                    ) {
                        let f = self.face(id);
                        let filtered = f.glyph_index(c);
                        lines.push(format!(
                            "    loaded as face #{}, filtered: {:?}",
                            id, filtered
                        ));
                        if filtered.is_some() {
                            lines.push(format!("  -> SELECTED face #{}", id));
                            return lines;
                        }
                    }
                }
                None => lines.push("  CoreText: no match".to_string()),
            }
        }

        // Step 5: full fontdb scan.
        lines.push("step 5: fontdb full scan".to_string());
        let candidates: Vec<_> = self
            .db
            .faces()
            .filter(|f| !f.families.is_empty())
            .map(|f| f.id)
            .collect();
        lines.push(format!("  scanning {} faces...", candidates.len()));
        for fid in candidates {
            let covered = self.db.with_face_data(fid, |data, index| {
                let face = ttf_parser::Face::parse(data, index).ok()?;
                match face.glyph_index(c) {
                    Some(g) if g.0 != 0 => Some(g.0 as u32),
                    _ => None,
                }
            });
            if let Some(Some(gid)) = covered {
                if let Some(info) = self.db.face(fid) {
                    let fam = info
                        .families
                        .first()
                        .map(|n| n.0.clone())
                        .unwrap_or_default();
                    lines.push(format!(
                        "  fontdb face {:?}: {} covers with glyph {}",
                        fid, fam, gid
                    ));
                }
            }
        }

        let result = self.resolve_char(c, bold, italic);
        lines.push(format!("final result: {:?}", result));
        if let Some(id) = result {
            let f = self.face(id);
            lines.push(format!("  -> face #{}: {} ({})", id, f.family, f.source));
        } else {
            lines.push("  -> NO FONT COVERS THIS CHAR (will render as .notdef/blank)".to_string());
        }
        lines
    }

    /// Recompute cell metrics from the primary regular face.
    fn recompute_metrics(&mut self) {
        let Some(id) = self.ensure_family_loaded(&self.primary_family.clone(), false, false) else {
            return;
        };
        let face = self.face(id);
        let px = self.px_size;
        // Cell width: integer, ceiled from the maximum ASCII advance —
        // exactly what kitty does (calc_cell_width in freetype.c) and
        // what xterm/alacritty/wezterm all do. Fractional cell widths
        // put every glyph quad and every box-drawing/block-element
        // pattern off the pixel grid; the backends' linear atlas
        // sampling then bilinearly resampled all text into a uniform
        // blur (coverage peaks never reached full intensity — found by
        // screenshot diff against kitty). letter_spacing is therefore
        // quantized to whole pixels along with the advance.
        let mut advance: f32 = 0.0;
        for code in 32u8..128 {
            let a = face.fontdue.rasterize(code as char, px).0.advance_width;
            if a > advance {
                advance = a;
            }
        }
        if advance <= 0.0 {
            advance = face.fontdue.rasterize('M', px).0.advance_width;
        }
        let line = face.fontdue.horizontal_line_metrics(px);
        let (ascent, descent) = match line {
            Some(m) => (m.ascent, m.descent),
            None => (px * 0.8, px * 0.2),
        };
        let cell_height = ((ascent - descent) * self.line_height).ceil().max(1.0);
        // Baseline sits at ascent from the top of the *unscaled* line box,
        // centered within the (possibly taller) cell. Rounded to whole
        // pixels like kitty's integer baseline.
        let content_height = ascent - descent;
        let top_pad = (cell_height - content_height) / 2.0;
        self.metrics = Metrics {
            cell_width: (advance + self.letter_spacing).ceil().max(1.0),
            cell_height,
            baseline: (top_pad + ascent).round(),
            px_size: px,
        };
    }

    /// Shape a text run with the given face and return positioned glyphs
    /// (advances/offsets in pixels).
    pub fn shape(&self, face_id: FaceId, text: &str) -> Vec<ShapedGlyph> {
        let face = self.face(face_id);
        let Some(rb_face) = face.rustybuzz_face() else {
            return Vec::new();
        };
        let upem = rb_face.units_per_em() as f32;
        let px_scale = if upem > 0.0 { self.px_size / upem } else { 1.0 };
        shape::shape_run(&rb_face, text, self.ligatures, px_scale)
    }

    fn clear_shaped_runs(&mut self) {
        self.shaped_runs.clear();
        self.shaped_count = 0;
    }

    /// Reuse unchanged runs across frames, including their cluster offsets.
    pub fn shape_cached(&mut self, face: FaceId, text: &str) -> Arc<[ShapedGlyph]> {
        if let Some(run) = self.shaped_runs.get(&face).and_then(|runs| runs.get(text)) {
            return Arc::clone(run);
        }
        let run: Arc<[ShapedGlyph]> = self.shape(face, text).into();
        if text.len() <= 1024 {
            if self.shaped_count >= 1024 {
                self.clear_shaped_runs();
            }
            self.shaped_runs
                .entry(face)
                .or_default()
                .insert(text.into(), Arc::clone(&run));
            self.shaped_count += 1;
        }
        run
    }

    /// Units-per-em of a face (for scale computations).
    pub fn face_upem(&self, face_id: FaceId) -> f32 {
        self.face(face_id)
            .rustybuzz_face()
            .map(|f| f.units_per_em() as f32)
            .unwrap_or(1000.0)
    }

    /// Rasterize a glyph into the atlas cache. Returns the cached glyph
    /// with atlas location and metrics, or None if rasterization fails.
    pub fn rasterize(&mut self, face_id: FaceId, glyph_id: u32) -> Option<CachedGlyph> {
        let px = self.px_size;
        if let Some(g) = self.cache.get(face_id, glyph_id, px) {
            return Some(g.clone());
        }
        let face = self.face(face_id);
        let (metrics, bitmap) = face.fontdue.rasterize_indexed(glyph_id as u16, px);
        if metrics.width == 0 || metrics.height == 0 {
            // Whitespace glyph: cache a zero-size entry so we don't
            // re-rasterize every frame.
            let g = CachedGlyph {
                face_id,
                glyph_id,
                px_size: px,
                page: u32::MAX,
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                bearing_x: metrics.xmin as f32,
                bearing_y: metrics.ymin as f32,
                advance: metrics.advance_width,
            };
            self.cache.insert(g.clone(), Vec::new());
            return Some(g);
        }
        let g = self.cache.alloc(
            face_id,
            glyph_id,
            px,
            metrics.width,
            metrics.height,
            &bitmap,
        );
        let g = CachedGlyph {
            bearing_x: metrics.xmin as f32,
            bearing_y: metrics.ymin as f32,
            advance: metrics.advance_width,
            ..g
        };
        // Re-insert with final metrics (alloc stored preliminary entry).
        self.cache.update_metrics(&g);
        Some(g)
    }

    /// Load a font file directly into the database (tests, explicit
    /// font paths from config).
    pub fn db_load_file(&mut self, path: &str) {
        self.db.load_font_file(path).ok();
        self.face_index.clear();
        self.char_face.clear();
        self.ensure_family_loaded(&self.primary_family.clone(), false, false);
        self.recompute_metrics();
    }

    /// Glyph index of a char in a specific face (0 when uncovered).
    pub fn face_glyph(&self, face_id: FaceId, c: char) -> u32 {
        self.face(face_id).glyph_index(c).unwrap_or(0)
    }

    /// Access an atlas page's CPU bitmap (for backend texture upload).
    pub fn atlas_page(&self, page: u32) -> Option<&AtlasPage> {
        self.cache.page(page)
    }

    /// Number of atlas pages currently allocated.
    pub fn atlas_page_count(&self) -> usize {
        self.cache.page_count()
    }

    /// Total cached glyph count (diagnostics).
    pub fn cached_glyph_count(&self) -> usize {
        self.cache.len()
    }

    // -- Color emoji (CBDT/CBLC) ------------------------------------------

    /// Access a color atlas page's CPU bitmap (backend texture upload).
    pub fn color_atlas_page(&self, page: u32) -> Option<&cbdt::ColorAtlasPage> {
        self.color_atlas.page(page)
    }

    /// Number of color atlas pages allocated (diagnostics).
    pub fn color_atlas_page_count(&self) -> usize {
        self.color_atlas.page_count()
    }

    /// Resolve a color (emoji) glyph for char `c` into a target pixel
    /// box of `box_w`×`box_h` (typically 2 cells × 1 cell for wide
    /// emoji). Returns None when no color bitmap font covers `c`, when
    /// `c` is not emoji-presentation, or when the `color-emoji` feature
    /// is disabled. `force` (VS16 in the cluster) overrides the
    /// emoji-presentation range check.
    pub fn color_glyph(
        &mut self,
        c: char,
        box_w: f32,
        box_h: f32,
        force: bool,
    ) -> Option<ColorGlyphEntry> {
        if !force && !is_emoji_presentation(c) {
            return None;
        }
        if box_w <= 0.0 || box_h <= 0.0 {
            return None;
        }
        let face_idx = self.color_face_for(c)?;
        let glyph_id = {
            let face = &self.color_faces[face_idx];
            ttf_parser::Face::parse(face.data.as_ref(), face.face_index)
                .ok()?
                .glyph_index(c)?
                .0 as u32
        };
        self.color_glyph_by_id(face_idx, glyph_id, box_w, box_h)
    }

    /// Cluster-aware variant of `color_glyph`: shapes the whole grapheme
    /// cluster (base + skin-tone modifiers / ZWJ / selectors / keycap)
    /// with the color face and rasterizes the resulting single glyph, so
    /// sequences like 👍🏻 or 👨‍👩‍👧‍👦 render as one combined image.
    /// Falls back to the base char's own glyph when shaping does not
    /// collapse the cluster to a single glyph.
    pub fn color_glyph_cluster(
        &mut self,
        cluster: &[char],
        box_w: f32,
        box_h: f32,
        force: bool,
    ) -> Option<ColorGlyphEntry> {
        let &base = cluster.first()?;
        if cluster.len() == 1 {
            return self.color_glyph(base, box_w, box_h, force);
        }
        if !force && !is_emoji_presentation(base) {
            return None;
        }
        if box_w <= 0.0 || box_h <= 0.0 {
            return None;
        }
        let (face_idx, glyph_id) = self.color_cluster_glyph(cluster, base)?;
        self.color_glyph_by_id(face_idx, glyph_id, box_w, box_h)
    }

    /// Shape an emoji cluster with its color face; returns (face, glyph)
    /// for the combined glyph, or the base char's glyph as fallback.
    fn color_cluster_glyph(&mut self, cluster: &[char], base: char) -> Option<(usize, u32)> {
        let face_idx = self.color_face_for(base)?;
        let key: String = cluster.iter().collect();
        if let Some(hit) = self.color_cluster_cache.get(key.as_str()) {
            return *hit;
        }
        let resolved = (|| {
            let face = &self.color_faces[face_idx];
            let rb_face = rustybuzz::Face::from_slice(face.data.as_ref(), face.face_index)?;
            let mut buffer = rustybuzz::UnicodeBuffer::new();
            buffer.push_str(&key);
            buffer.guess_segment_properties();
            let output = rustybuzz::shape(&rb_face, &[], buffer);
            let infos = output.glyph_infos();
            if infos.len() == 1 && infos[0].cluster == 0 {
                return Some((face_idx, infos[0].glyph_id as u32));
            }
            // Shaping did not collapse the cluster: use the base glyph.
            let gid = ttf_parser::Face::parse(face.data.as_ref(), face.face_index)
                .ok()?
                .glyph_index(base)?
                .0 as u32;
            Some((face_idx, gid))
        })();
        // Bound the cache; entries are small and recomputable.
        if self.color_cluster_cache.len() >= 4096 {
            self.color_cluster_cache.clear();
        }
        self.color_cluster_cache
            .insert(key.into_boxed_str(), resolved);
        resolved
    }

    /// Cache lookup + rasterization for a resolved (face, glyph) pair.
    fn color_glyph_by_id(
        &mut self,
        face_idx: usize,
        glyph_id: u32,
        box_w: f32,
        box_h: f32,
    ) -> Option<ColorGlyphEntry> {
        let key = (face_idx, glyph_id, box_w as u32, box_h as u32);
        let epoch = self.color_atlas.epoch();
        if let Some(e) = self.color_cache.get(&key) {
            if e.epoch == epoch {
                return Some(*e);
            }
        }
        let entry = self.rasterize_color_glyph(face_idx, glyph_id, box_w, box_h)?;
        // Bound the cache; on overflow reset cache + atlas together so
        // no stale placements survive.
        if self.color_cache.len() >= cbdt::MAX_COLOR_GLYPH_CACHE {
            self.color_cache.clear();
            self.color_atlas.reset();
        }
        self.color_cache.insert(key, entry);
        Some(entry)
    }

    /// Find (or discover and load) a color bitmap face covering `c`.
    fn color_face_for(&mut self, c: char) -> Option<usize> {
        if let Some(cached) = self.color_char_face.get(&c) {
            return *cached;
        }
        // Already-loaded color faces first.
        for (i, face) in self.color_faces.iter().enumerate() {
            if ttf_parser::Face::parse(face.data.as_ref(), face.face_index)
                .ok()
                .and_then(|f| f.glyph_index(c))
                .is_some()
            {
                self.color_char_face.insert(c, Some(i));
                return Some(i);
            }
        }
        // Discover: prefer well-known emoji families, then any fontdb
        // face with a CBLC table covering the char.
        let found = self.discover_color_face(c);
        self.color_char_face.insert(c, found);
        found
    }

    fn discover_color_face(&mut self, c: char) -> Option<usize> {
        const EMOJI_FAMILIES: &[&str] = &[
            "Noto Color Emoji",
            "Apple Color Emoji",
            "Segoe UI Emoji",
            "Noto Emoji",
            "Twemoji Mozilla",
            "EmojiOne Color",
        ];
        // Candidate fontdb IDs: known emoji families first, then every
        // other face (a full scan, cached per char so it happens at most
        // once per uncovered char).
        let mut candidates: Vec<fontdb::ID> = Vec::new();
        for fam in EMOJI_FAMILIES {
            let q = Query {
                families: &[Family::Name(fam)],
                ..Query::default()
            };
            if let Some(id) = self.db.query(&q) {
                candidates.push(id);
            }
        }
        candidates.extend(self.db.faces().map(|f| f.id));
        for fid in candidates {
            let loaded = self.db.with_face_data(fid, |data, index| {
                let face = ttf_parser::Face::parse(data, index).ok()?;
                face.glyph_index(c)?;
                let source = cbdt::CblcStrike::parse(data)
                    .map(ColorSource::Cbdt)
                    .or_else(|| sbix::SbixFont::parse(data).map(ColorSource::Sbix))?;
                let fam = self
                    .db
                    .face(fid)
                    .and_then(|f| f.families.first().map(|n| n.0.clone()))
                    .unwrap_or_default();
                Some((data.to_vec(), index, fam, source))
            });
            if let Some(Some((data, index, fam, source))) = loaded {
                let idx = self.color_faces.len();
                self.color_faces.push(ColorFace {
                    family: fam,
                    data: Arc::from(data.into_boxed_slice()),
                    face_index: index,
                    source,
                });
                return Some(idx);
            }
        }
        None
    }

    /// Decode, scale, and atlas-pack one color glyph.
    fn rasterize_color_glyph(
        &mut self,
        face_idx: usize,
        glyph_id: u32,
        box_w: f32,
        box_h: f32,
    ) -> Option<ColorGlyphEntry> {
        #[cfg(not(feature = "color-emoji"))]
        {
            let _ = (face_idx, glyph_id, box_w, box_h);
            None
        }
        #[cfg(feature = "color-emoji")]
        {
            let (png, img_w, img_h) = {
                let face = &self.color_faces[face_idx];
                let img = match &face.source {
                    ColorSource::Cbdt(strike) => strike.glyph_png(face.data.as_ref(), glyph_id)?,
                    ColorSource::Sbix(font) => {
                        font.glyph_png(face.data.as_ref(), glyph_id, box_w.max(box_h) as u32)?
                    }
                };
                (img.png.to_vec(), img.width, img.height)
            };
            if img_w == 0 || img_h == 0 {
                return None;
            }
            let decoded = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .ok()?
                .to_rgba8();
            // Scale to fit the box, preserving aspect ratio.
            let scale = (box_w / img_w as f32).min(box_h / img_h as f32);
            if !scale.is_finite() || scale <= 0.0 {
                return None;
            }
            let w = ((img_w as f32 * scale).round() as u32).max(1);
            let h = ((img_h as f32 * scale).round() as u32).max(1);
            let scaled =
                image::imageops::resize(&decoded, w, h, image::imageops::FilterType::Triangle);
            let rgba = scaled.into_raw();
            let placement = self.color_atlas.alloc(w as usize, h as usize, &rgba)?;
            Some(ColorGlyphEntry {
                placement,
                // Center the bitmap in the cell box.
                offset_x: (box_w - w as f32) / 2.0,
                offset_y: (box_h - h as f32) / 2.0,
                w: w as f32,
                h: h as f32,
                epoch: self.color_atlas.epoch(),
            })
        }
    }
}

/// Conservative emoji-presentation range check: chars that should use a
/// color emoji font when one covers them, even without VS16. Digits,
/// '#', '*' are deliberately excluded (keycap bases must stay text).
pub fn is_emoji_presentation(c: char) -> bool {
    let u = c as u32;
    matches!(
        u,
        0x1F000..=0x1FAFF       // emoji & pictographs, transport, flags
        | 0x2600..=0x27BF       // misc symbols + dingbats
        | 0x2B00..=0x2BFF       // arrows/stars block (emoji subset)
        | 0x2300..=0x23FF       // technical (⌚⌛⏰…)
        | 0x00A9 | 0x00AE       // © ®
        | 0x203C | 0x2049       // ‼ ⁉
        | 0x2122 | 0x2139       // ™ ℹ
        | 0x3030 | 0x303D       // 〰 〽
        | 0x3297 | 0x3299       // ㊗ ㊙
    )
}

#[cfg(test)]
mod tests;
