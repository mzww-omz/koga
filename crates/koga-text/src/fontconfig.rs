//! Font family resolution through the system fontconfig (Linux/FreeBSD).
//!
//! fontconfig is the font-configuration authority on these platforms:
//! every other terminal emulator (kitty, alacritty, wezterm, ...) asks it
//! where a family name resolves. fontdb alone ignores `/etc/fonts/`
//! configuration, user aliases (`~/.config/fontconfig`) and the generic
//! family mapping — which made koga render "monospace" with an arbitrary
//! font (FreeMono) where the system, and every reference terminal, uses
//! the configured monospace font (DejaVu Sans Mono).
//!
//! Resolution shells out to `fc-match` — the reference CLI for the
//! fontconfig library, present on any fontconfig system — and caches
//! results, so no new build dependency is introduced. When fc-match is
//! unavailable, or a *specific* family is unknown to fontconfig, callers
//! fall back to fontdb.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

/// A fontconfig resolution result.
#[derive(Clone, Debug)]
pub struct ResolvedFont {
    /// First family name of the matched face.
    pub family: String,
    /// Font file path.
    pub file: PathBuf,
    /// Face index within the file (for .ttc collections).
    pub index: u32,
}

/// Generic family aliases that fontconfig always resolves to some
/// concrete font. A *specific* family must match by name instead, so the
/// caller's fallback chain keeps its meaning.
const GENERIC_ALIASES: &[&str] = &[
    "monospace",
    "sans-serif",
    "serif",
    "system-ui",
    "emoji",
    "math",
    "cursive",
    "fantasy",
    "fangsong",
];

type CacheKey = (String, bool, bool);
type ResolutionCache = HashMap<CacheKey, Option<ResolvedFont>>;

fn cache() -> &'static Mutex<ResolutionCache> {
    static CACHE: OnceLock<Mutex<ResolutionCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Resolve `family` (with weight/slant) through fontconfig.
///
/// Returns `None` when fc-match is unavailable (non-fontconfig system) or
/// when `family` is a specific name fontconfig cannot match — preserving
/// the caller's fallback-chain semantics instead of silently substituting
/// an unrelated font.
pub fn resolve(family: &str, bold: bool, italic: bool) -> Option<ResolvedFont> {
    let key = (family.to_string(), bold, italic);
    if let Some(hit) = cache().lock().ok()?.get(&key) {
        return hit.clone();
    }
    let result = resolve_uncached(family, bold, italic);
    if let Ok(mut c) = cache().lock() {
        c.insert(key, result.clone());
    }
    result
}

/// Resolve a font covering the character `c` through fontconfig's
/// charset matching — the same per-character fallback kitty and other
/// reference terminals use. Without this, koga's fontdb iteration
/// picks fonts in arbitrary order (e.g. Unifont, whose CJK glyphs are
/// bitmap-only and rasterize to nothing, or IPAGothic) instead of the
/// system-configured fallback (found by screenshot diff vs kitty:
/// missing CJK glyphs and wrong glyph shapes).
pub fn resolve_char(c: char, bold: bool, italic: bool) -> Option<ResolvedFont> {
    let key = (format!("U+{:04X}", c as u32), bold, italic);
    if let Some(hit) = cache().lock().ok()?.get(&key) {
        return hit.clone();
    }
    let result = resolve_char_uncached(c, bold, italic);
    if let Ok(mut cache) = cache().lock() {
        cache.insert(key, result.clone());
    }
    result
}

fn resolve_char_uncached(c: char, bold: bool, italic: bool) -> Option<ResolvedFont> {
    // Prefer a monospace font covering the char; fontconfig falls back
    // to any covering font when no monospace one exists.
    let pattern = format!(
        "monospace:charset={:x}:weight={}:slant={}",
        c as u32,
        if bold { 200 } else { 80 },
        if italic { 100 } else { 0 }
    );
    let out = Command::new("fc-match")
        .arg("-f")
        .arg("%{family}\n%{file}\n%{index}\n")
        .arg(&pattern)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let matched_family = lines.next()?.split(',').next()?.trim().to_string();
    let file = PathBuf::from(lines.next()?.trim());
    let index: u32 = lines.next()?.trim().parse().ok()?;
    if matched_family.is_empty() || !file.is_file() {
        return None;
    }
    // Verify the match actually covers the char (fontconfig charset
    // matching is authoritative, but double-check before caching).
    // Reject .notdef (glyph 0) mappings: a cmap entry pointing at
    // .notdef is not real coverage.
    let data = std::fs::read(&file).ok()?;
    let face = ttf_parser::Face::parse(&data, index).ok()?;
    match face.glyph_index(c) {
        Some(g) if g.0 != 0 => {}
        _ => return None,
    }
    Some(ResolvedFont {
        family: matched_family,
        file,
        index,
    })
}

fn resolve_uncached(family: &str, bold: bool, italic: bool) -> Option<ResolvedFont> {
    // fontconfig pattern weights: FC_WEIGHT_REGULAR=80, FC_WEIGHT_BOLD=200;
    // slants: FC_SLANT_ROMAN=0, FC_SLANT_ITALIC=100.
    let pattern = format!(
        "{}:weight={}:slant={}",
        family,
        if bold { 200 } else { 80 },
        if italic { 100 } else { 0 }
    );
    let out = Command::new("fc-match")
        .arg("-f")
        .arg("%{family}\n%{file}\n%{index}\n")
        .arg(&pattern)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    // %{family} is a comma-separated list; the first entry is primary.
    let matched_family = lines.next()?.split(',').next()?.trim().to_string();
    let file = PathBuf::from(lines.next()?.trim());
    let index: u32 = lines.next()?.trim().parse().ok()?;
    if matched_family.is_empty() || !file.is_file() {
        return None;
    }
    let generic = GENERIC_ALIASES
        .iter()
        .any(|a| family.eq_ignore_ascii_case(a));
    if !generic && !matched_family.eq_ignore_ascii_case(family) {
        // Specific family unknown to fontconfig: report None so the
        // caller walks its fallback list.
        return None;
    }
    Some(ResolvedFont {
        family: matched_family,
        file,
        index,
    })
}
