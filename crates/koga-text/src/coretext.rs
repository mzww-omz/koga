//! Font family resolution through CoreText (macOS).
//!
//! CoreText is the font-configuration authority on macOS: it maintains
//! the system font cascade list — the ordered set of fallback fonts the
//! system uses when the primary font lacks a glyph. Every native macOS
//! application (Terminal.app, iTerm2, Ghostty) gets its per-character
//! fallback from this cascade.
//!
//! Without CoreText, koga's fontdb scan picks fallback fonts in
//! arbitrary order — which made Braille patterns resolve to non-
//! monospace fonts with wrong cell metrics, and Powerline PUA
//! codepoints resolve to whichever font fontdb happened to iterate
//! first (Phase VII root-cause analysis).
//!
//! This module mirrors the `fontconfig` module's interface
//! (`resolve` / `resolve_char` returning `ResolvedFont`) so the shared
//! `FontSystem::resolve_char` logic stays platform-independent.
//!
//! Implementation: FFI to CoreText's `CTFontCreateForString`, which
//! takes a base font and a string and returns the system-cascade font
//! best suited to render it. The returned font's file URL is extracted
//! via `kCTFontURLAttribute` and loaded through the same path as
//! fontconfig results.
//!
//! Status: compile-verified via `cargo check --target
//! aarch64-apple-darwin`. Not run on macOS hardware — see
//! docs/MACOS.md and docs/verification/phase-vii/macos/.

#![cfg(target_os = "macos")]

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// A CoreText resolution result (same shape as fontconfig's).
#[derive(Clone, Debug)]
pub struct ResolvedFont {
    /// First family name of the matched face.
    pub family: String,
    /// Font file path.
    pub file: PathBuf,
    /// Face index within the file (for .ttc collections).
    pub index: u32,
}

// -- CoreFoundation / CoreText FFI --------------------------------------

type CFTypeRef = *const std::ffi::c_void;
type CFStringRef = *const std::ffi::c_void;
type CTFontRef = *const std::ffi::c_void;
type CFURLRef = *const std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CFRange {
    location: isize,
    length: isize,
}

/// kCFStringEncodingUTF8 = 0x08000100.
const KCF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(
        alloc: *const std::ffi::c_void,
        str: *const std::ffi::c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFStringGetCString(
        str: CFStringRef,
        buffer: *mut std::ffi::c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
    fn CFURLGetFileSystemRepresentation(
        url: CFURLRef,
        resolve_against_base: bool,
        buffer: *mut u8,
        max_length: isize,
    ) -> bool;
    fn CFRelease(cf: CFTypeRef);
}

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    fn CTFontCreateWithName(
        name: CFStringRef,
        size: f64,
        matrix: *const std::ffi::c_void,
    ) -> CTFontRef;
    fn CTFontCreateForString(
        current_font: CTFontRef,
        string: CFStringRef,
        range: CFRange,
    ) -> CTFontRef;
    fn CTFontCopyFamilyName(font: CTFontRef) -> CFStringRef;
    fn CTFontCopyAttribute(font: CTFontRef, attribute: CFStringRef) -> CFTypeRef;
}

/// `kCTFontURLAttribute` — the CFString constant exported by CoreText.
/// We reference it via a static to avoid linking issues with the
/// constant's symbol name.
fn ct_font_url_attribute() -> CFStringRef {
    // kCTFontURLAttribute is an exported CFStringRef constant. We
    // declare it as an extern static.
    #[link(name = "CoreText", kind = "framework")]
    extern "C" {
        static kCTFontURLAttribute: CFStringRef;
    }
    // SAFETY: kCTFontURLAttribute is a read-only CoreText constant,
    // valid for the lifetime of the process.
    unsafe { kCTFontURLAttribute }
}

// -- Safe wrappers -------------------------------------------------------

fn cf_string_from_rust(s: &str) -> Option<CFStringRef> {
    let c_str = CString::new(s).ok()?;
    // SAFETY: c_str is a valid NUL-terminated string; the returned
    // CFStringRef is owned by us and must be CFRelease'd.
    let ref_ = unsafe {
        CFStringCreateWithCString(std::ptr::null(), c_str.as_ptr(), KCF_STRING_ENCODING_UTF8)
    };
    if ref_.is_null() {
        None
    } else {
        Some(ref_)
    }
}

fn rust_string_from_cf(cf: CFStringRef) -> Option<String> {
    if cf.is_null() {
        return None;
    }
    let mut buf = vec![0u8; 1024];
    // SAFETY: buf is a valid writable buffer of the given size.
    let ok = unsafe {
        CFStringGetCString(
            cf,
            buf.as_mut_ptr() as *mut std::ffi::c_char,
            buf.len() as isize,
            KCF_STRING_ENCODING_UTF8,
        )
    };
    if !ok {
        return None;
    }
    // SAFETY: buf contains a NUL-terminated C string on success.
    let c_str = unsafe { CStr::from_ptr(buf.as_ptr() as *const std::ffi::c_char) };
    Some(c_str.to_string_lossy().into_owned())
}

fn path_from_cf_url(url: CFURLRef) -> Option<PathBuf> {
    if url.is_null() {
        return None;
    }
    let mut buf = vec![0u8; 4096];
    // SAFETY: buf is a valid writable buffer of the given size.
    let ok = unsafe {
        CFURLGetFileSystemRepresentation(url, true, buf.as_mut_ptr(), buf.len() as isize)
    };
    if !ok {
        return None;
    }
    let nul = buf.iter().position(|&b| b == 0)?;
    let path = std::str::from_utf8(&buf[..nul]).ok()?;
    Some(PathBuf::from(path))
}

struct CfGuard(CFTypeRef);
impl Drop for CfGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: self.0 is a valid CF object owned by us.
            unsafe { CFRelease(self.0) };
        }
    }
}

// -- Resolution cache ----------------------------------------------------

type CacheKey = (String, bool, bool);
type ResolutionCache = HashMap<CacheKey, Option<ResolvedFont>>;

fn cache() -> &'static Mutex<ResolutionCache> {
    static CACHE: OnceLock<Mutex<ResolutionCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Resolve `family` through CoreText font matching.
///
/// Returns `None` when the family is unknown to CoreText, preserving
/// the caller's fallback-chain semantics (same contract as
/// `fontconfig::resolve`).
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

/// Resolve a font covering the character `c` through CoreText's system
/// font cascade — the same per-character fallback every native macOS
/// application uses. This is the macOS equivalent of
/// `fontconfig::resolve_char`.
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
    // Create a base font (the system default at a nominal size). The
    // cascade from this base gives the system-recommended fallback.
    let base_name = if bold {
        "Menlo-Bold"
    } else if italic {
        "Menlo-Italic"
    } else {
        "Menlo-Regular"
    };
    let base_name_cf = cf_string_from_rust(base_name)?;
    let _guard_base_name = CfGuard(base_name_cf as CFTypeRef);
    // SAFETY: base_name_cf is a valid CFString; null matrix = identity.
    let base_font = unsafe { CTFontCreateWithName(base_name_cf, 12.0, std::ptr::null()) };
    if base_font.is_null() {
        return None;
    }
    let _guard_base_font = CfGuard(base_font as CFTypeRef);

    // Create a CFString containing just the target character.
    let mut buf = [0u8; 4];
    let char_str = c.encode_utf8(&mut buf);
    let char_cf = cf_string_from_rust(char_str)?;
    let _guard_char = CfGuard(char_cf as CFTypeRef);

    // Ask CoreText for the best cascade font for this character.
    let range = CFRange {
        location: 0,
        length: char_str.len() as isize,
    };
    // SAFETY: base_font and char_cf are valid; range covers the whole
    // string. Returns a new CTFontRef owned by us.
    let cascade_font = unsafe { CTFontCreateForString(base_font, char_cf, range) };
    if cascade_font.is_null() {
        return None;
    }
    let _guard_cascade = CfGuard(cascade_font as CFTypeRef);

    // Extract the family name.
    // SAFETY: cascade_font is valid; returns a new CFStringRef.
    let family_cf = unsafe { CTFontCopyFamilyName(cascade_font) };
    let _guard_family = CfGuard(family_cf as CFTypeRef);
    let family = rust_string_from_cf(family_cf)?;

    // Extract the font file URL.
    let url_attr = ct_font_url_attribute();
    // SAFETY: cascade_font is valid; url_attr is a valid CFString
    // constant. Returns a new CFTypeRef (CFURLRef) owned by us.
    let url = unsafe { CTFontCopyAttribute(cascade_font, url_attr) };
    let _guard_url = CfGuard(url);
    let file = path_from_cf_url(url as CFURLRef)?;

    if family.is_empty() || !file.is_file() {
        return None;
    }

    // Verify the matched font actually covers the char (CoreText
    // cascade is authoritative, but double-check before caching, and
    // reject .notdef mappings).
    let data = std::fs::read(&file).ok()?;
    let face = ttf_parser::Face::parse(&data, 0).ok()?;
    match face.glyph_index(c) {
        Some(g) if g.0 != 0 => {}
        _ => return None,
    }

    Some(ResolvedFont {
        family,
        file,
        index: 0,
    })
}

fn resolve_uncached(family: &str, bold: bool, italic: bool) -> Option<ResolvedFont> {
    // Build the PostScript-style name CoreText expects.
    let ps_name = match (bold, italic) {
        (true, true) => format!("{}-BoldItalic", family.replace(' ', "")),
        (true, false) => format!("{}-Bold", family.replace(' ', "")),
        (false, true) => format!("{}-Italic", family.replace(' ', "")),
        (false, false) => family.to_string(),
    };
    let name_cf = cf_string_from_rust(&ps_name)?;
    let _guard_name = CfGuard(name_cf as CFTypeRef);
    // SAFETY: name_cf is a valid CFString; null matrix = identity.
    let font = unsafe { CTFontCreateWithName(name_cf, 12.0, std::ptr::null()) };
    if font.is_null() {
        return None;
    }
    let _guard_font = CfGuard(font as CFTypeRef);

    // SAFETY: font is valid; returns a new CFStringRef.
    let family_cf = unsafe { CTFontCopyFamilyName(font) };
    let _guard_family = CfGuard(family_cf as CFTypeRef);
    let matched_family = rust_string_from_cf(family_cf)?;

    let url_attr = ct_font_url_attribute();
    // SAFETY: font is valid; returns a new CFTypeRef owned by us.
    let url = unsafe { CTFontCopyAttribute(font, url_attr) };
    let _guard_url = CfGuard(url);
    let file = path_from_cf_url(url as CFURLRef)?;

    if matched_family.is_empty() || !file.is_file() {
        return None;
    }

    // For specific (non-generic) families, verify the match is actually
    // the requested family — same contract as fontconfig::resolve.
    const GENERIC: &[&str] = &[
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
    let generic = GENERIC.iter().any(|a| family.eq_ignore_ascii_case(a));
    if !generic && !matched_family.eq_ignore_ascii_case(family) {
        return None;
    }

    Some(ResolvedFont {
        family: matched_family,
        file,
        index: 0,
    })
}
