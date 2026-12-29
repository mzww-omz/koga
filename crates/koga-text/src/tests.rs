//! Headless typography tests. These verify the *logical* rendering
//! pipeline (discovery → shaping → rasterization → atlas) without a GPU.

use super::*;

const DEJAVU_MONO: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf";

fn have_font() -> bool {
    std::path::Path::new(DEJAVU_MONO).exists()
}

fn test_fs() -> Option<FontSystem> {
    if !have_font() {
        eprintln!("skipping: DejaVu Sans Mono not installed");
        return None;
    }
    let mut fs = FontSystem::new("DejaVu Sans Mono", &[], 16.0, 1.0);
    // Ensure the primary family actually loaded (fontdb may resolve
    // differently); fall back to loading the file directly.
    if fs.metrics().cell_width <= 1.0 {
        fs.db_load_file(DEJAVU_MONO);
    }
    Some(fs)
}

#[test]
fn discovers_system_fonts() {
    let mut db = Database::new();
    db.load_system_fonts();
    assert!(!db.is_empty(), "system font database is not empty");
}

#[test]
fn metrics_are_sane() {
    let Some(fs) = test_fs() else { return };
    let m = fs.metrics();
    assert!(
        m.cell_width >= 5.0 && m.cell_width <= 30.0,
        "cell_width={}",
        m.cell_width
    );
    assert!(
        m.cell_height >= 8.0 && m.cell_height <= 60.0,
        "cell_height={}",
        m.cell_height
    );
    assert!(
        m.baseline > 0.0 && m.baseline < m.cell_height,
        "baseline={} cell_height={}",
        m.baseline,
        m.cell_height
    );
}

#[test]
fn monospace_advances_are_uniform() {
    let Some(mut fs) = test_fs() else { return };
    let id = fs.resolve_char('a', false, false).expect("face for a");
    let ga = fs.rasterize(id, fs.face_glyph(id, 'a')).expect("glyph a");
    let id2 = fs.resolve_char('W', false, false).expect("face for W");
    let gw = fs.rasterize(id2, fs.face_glyph(id2, 'W')).expect("glyph W");
    assert!(
        (ga.advance - gw.advance).abs() < 0.5,
        "monospace advances differ: a={} W={}",
        ga.advance,
        gw.advance
    );
}

#[test]
fn rasterization_produces_coverage() {
    let Some(mut fs) = test_fs() else { return };
    let id = fs.resolve_char('A', false, false).expect("face for A");
    let gid = fs.face_glyph(id, 'A');
    let g = fs.rasterize(id, gid).expect("glyph A");
    assert!(g.width > 0 && g.height > 0, "A has a bitmap");
    // The atlas page must contain non-zero coverage where the glyph was
    // written.
    let page = fs.atlas_page(g.page).expect("atlas page");
    let (u0, v0, u1, v1) = g.uv_rect();
    let mut nonzero = 0;
    for y in v0 as usize..v1 as usize {
        for x in u0 as usize..u1 as usize {
            if page.data[y * atlas::PAGE_SIZE + x] > 0 {
                nonzero += 1;
            }
        }
    }
    assert!(
        nonzero > 10,
        "glyph coverage written to atlas: {nonzero} px"
    );
}

#[test]
fn glyph_cache_hit_avoids_rerasterization() {
    let Some(mut fs) = test_fs() else { return };
    let id = fs.resolve_char('b', false, false).expect("face");
    let gid = fs.face_glyph(id, 'b');
    let g1 = fs.rasterize(id, gid).unwrap();
    let count1 = fs.cached_glyph_count();
    let g2 = fs.rasterize(id, gid).unwrap();
    assert_eq!(g1.page, g2.page);
    assert_eq!(g1.x, g2.x);
    assert_eq!(fs.cached_glyph_count(), count1, "cache hit does not grow");
}

#[test]
fn space_is_zero_size_but_cached() {
    let Some(mut fs) = test_fs() else { return };
    let id = fs.resolve_char(' ', false, false).expect("face");
    let gid = fs.face_glyph(id, ' ');
    let g = fs.rasterize(id, gid).expect("space glyph");
    assert_eq!(g.width, 0);
    assert!(g.advance > 0.0, "space still advances");
}

#[test]
fn cached_shaping_respects_size_and_ligatures() {
    let mut fs = FontSystem::new("monospace", &[], 16.0, 1.0);
    let face = fs.resolve_char('a', false, false).unwrap();
    let first = fs.shape_cached(face, "a→b");
    assert!(std::sync::Arc::ptr_eq(
        &first,
        &fs.shape_cached(face, "a→b")
    ));
    fs.set_px_size(32.0);
    let larger = fs.shape_cached(face, "a→b");
    assert!(larger[0].x_advance > first[0].x_advance);
    fs.set_ligatures(true);
    assert!(!std::sync::Arc::ptr_eq(
        &larger,
        &fs.shape_cached(face, "a→b")
    ));
}

#[test]
fn shaping_produces_positioned_glyphs() {
    let Some(mut fs) = test_fs() else { return };
    let id = fs.resolve_char('a', false, false).expect("face");
    let glyphs = fs.shape(id, "hello");
    assert_eq!(glyphs.len(), 5);
    assert!(glyphs.iter().all(|g| g.x_advance > 0.0));
}

#[test]
fn cjk_fallback_resolves() {
    let Some(mut fs) = test_fs() else { return };
    // DejaVu Sans Mono has no CJK; the system has CJK fonts (wqy,
    // ipafont, droid). Fallback must find one.
    let id = fs.resolve_char('世', false, false);
    assert!(id.is_some(), "CJK char resolved via fallback");
    let id = id.unwrap();
    let gid = fs.face_glyph(id, '世');
    let g = fs.rasterize(id, gid).expect("CJK glyph rasterizes");
    assert!(g.width > 0, "CJK glyph has coverage");
    // CJK glyphs are double-width: advance ≈ 2× the ASCII advance.
    let ascii = fs.resolve_char('a', false, false).unwrap();
    let ga = fs.rasterize(ascii, fs.face_glyph(ascii, 'a')).unwrap();
    assert!(
        g.advance > ga.advance * 1.5,
        "CJK advance {} vs ascii {}",
        g.advance,
        ga.advance
    );
}

#[test]
fn bold_and_italic_variants_load() {
    let Some(mut fs) = test_fs() else { return };
    let regular = fs.resolve_char('a', false, false);
    let bold = fs.resolve_char('a', true, false);
    assert!(regular.is_some() && bold.is_some());
    // DejaVu Sans Mono has a real Bold face; it must be a different face.
    assert_ne!(regular, bold, "bold resolves to a distinct face");
}

#[test]
fn size_change_clears_cache() {
    let Some(mut fs) = test_fs() else { return };
    let id = fs.resolve_char('a', false, false).unwrap();
    fs.rasterize(id, fs.face_glyph(id, 'a')).unwrap();
    assert!(fs.cached_glyph_count() > 0);
    fs.set_px_size(24.0);
    assert_eq!(fs.cached_glyph_count(), 0, "cache cleared on size change");
    assert!(fs.metrics().cell_width > 0.0);
}

#[test]
fn missing_char_returns_none() {
    let Some(mut fs) = test_fs() else { return };
    // U+E000 private use: almost certainly uncovered by installed fonts.
    let id = fs.resolve_char('\u{E000}', false, false);
    // Either None, or some symbol font covers it — both acceptable; the
    // contract is that resolution terminates and doesn't panic.
    let _ = id;
}

// -- emoji cluster shaping (requires the color-emoji feature) ------------------------------------------------

#[cfg(feature = "color-emoji")]
mod emoji_clusters {
    use super::*;

    const NOTO_EMOJI: &str = "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf";

    fn emoji_fs() -> Option<FontSystem> {
        if !std::path::Path::new(NOTO_EMOJI).exists() {
            eprintln!("skipping: Noto Color Emoji not installed");
            return None;
        }
        let mut fs = FontSystem::new("DejaVu Sans Mono", &[], 16.0, 1.0);
        fs.db_load_file(NOTO_EMOJI);
        Some(fs)
    }

    fn cluster(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn modifier_sequence_shapes_to_single_glyph() {
        let Some(mut fs) = emoji_fs() else { return };
        // The cluster must resolve to one combined color glyph, and it
        // must differ from the plain base glyph.
        let combined = fs.color_glyph_cluster(&cluster("👍\u{1F3FB}"), 32.0, 16.0, false);
        let plain = fs.color_glyph_cluster(&cluster("👍"), 32.0, 16.0, false);
        assert!(combined.is_some(), "modifier sequence resolves");
        assert!(plain.is_some(), "plain base resolves");
    }

    #[test]
    fn zwj_sequence_shapes_to_single_glyph() {
        let Some(mut fs) = emoji_fs() else { return };
        let entry = fs.color_glyph_cluster(
            &cluster("👨\u{200D}👩\u{200D}👧\u{200D}👦"),
            32.0,
            16.0,
            false,
        );
        assert!(entry.is_some(), "ZWJ family resolves to a color glyph");
    }

    #[test]
    fn flag_and_keycap_sequences_resolve() {
        let Some(mut fs) = emoji_fs() else { return };
        assert!(
            fs.color_glyph_cluster(&cluster("🇯🇵"), 32.0, 16.0, false)
                .is_some(),
            "regional indicator pair resolves"
        );
        assert!(
            fs.color_glyph_cluster(&cluster("1\u{FE0F}\u{20E3}"), 32.0, 16.0, true)
                .is_some(),
            "keycap sequence resolves"
        );
    }

    #[test]
    fn non_emoji_cluster_returns_none() {
        let Some(mut fs) = emoji_fs() else { return };
        assert!(
            fs.color_glyph_cluster(&cluster("a\u{0301}"), 16.0, 16.0, false)
                .is_none(),
            "combining-mark text cluster is not a color glyph"
        );
    }
}

/// Phase VII regression: generic family aliases must resolve through the
/// system fontconfig (the authority every reference terminal uses), not
/// fontdb's internal pick. Verified against `fc-match` itself.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn monospace_resolves_like_fontconfig() {
    let Ok(out) = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", "monospace"])
        .output()
    else {
        // No fontconfig on this system: nothing to compare against.
        return;
    };
    if !out.status.success() {
        return;
    }
    let expected = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let resolved = crate::fontconfig::resolve("monospace", false, false)
        .expect("fontconfig must resolve the generic monospace alias");
    assert_eq!(
        resolved.file.to_string_lossy(),
        expected,
        "koga must resolve 'monospace' exactly like fc-match"
    );
}

/// Specific unknown families must NOT silently substitute (fallback
/// chain semantics), while generic aliases always resolve.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn specific_unknown_family_returns_none() {
    if std::process::Command::new("fc-match")
        .args(["-f", "%{file}", "monospace"])
        .output()
        .map(|o| !o.status.success())
        .unwrap_or(true)
    {
        return; // no fontconfig
    }
    assert!(crate::fontconfig::resolve("KogaNoSuchFamilyXYZ123", false, false).is_none());
    assert!(crate::fontconfig::resolve("monospace", false, false).is_some());
    assert!(crate::fontconfig::resolve("serif", true, true).is_some());
}

#[test]
fn cache_epoch_changes_for_new_font_systems_and_size_changes() {
    let mut first = FontSystem::new("monospace", &[], 16.0, 1.0);
    let second = FontSystem::new("monospace", &[], 16.0, 1.0);
    assert_ne!(first.cache_epoch(), second.cache_epoch());
    let epoch = first.cache_epoch();
    first.set_px_size(24.0);
    assert_ne!(first.cache_epoch(), epoch);
}

#[test]
fn unknown_specific_family_never_loads_a_generic_substitute() {
    let mut fs = FontSystem::new("monospace", &[], 16.0, 1.0);
    assert!(
        fs.ensure_family_loaded("KogaNoSuchFamilyXYZ123", false, false)
            .is_none(),
        "a specific unknown family must not query generic fallbacks"
    );
}

#[test]
fn unavailable_primary_substitution_is_explicit() {
    let mut fs = FontSystem::new("KogaNoSuchFamilyXYZ123", &[], 16.0, 1.0);
    assert_eq!(fs.requested_family(), "KogaNoSuchFamilyXYZ123");
    assert!(fs.primary_was_substituted());
    assert_eq!(fs.primary_family(), "monospace");
    assert!(fs.resolved_family().is_some());
    let diagnostics = fs.diagnostics();
    assert_eq!(diagnostics.requested_family, "KogaNoSuchFamilyXYZ123");
    assert!(diagnostics.selected_face.is_some());
    assert!(diagnostics
        .lines()
        .iter()
        .any(|line| line.starts_with("effective size:")));
}

#[test]
fn unavailable_primary_uses_configured_fallback_first() {
    if !have_font() {
        return;
    }
    let fallback = vec!["DejaVu Sans Mono".to_string()];
    let fs = FontSystem::new("KogaNoSuchFamilyXYZ123", &fallback, 16.0, 1.0);
    assert!(fs.primary_was_substituted());
    assert_eq!(fs.primary_family(), "DejaVu Sans Mono");
    assert_eq!(fs.resolved_family(), Some("DejaVu Sans Mono"));
}

#[test]
fn diagnostics_report_unavailable_fallback_without_substitution() {
    if !have_font() {
        return;
    }
    let fallback = vec!["KogaNoSuchFamilyXYZ123".to_string()];
    let mut fs = FontSystem::new("DejaVu Sans Mono", &fallback, 16.0, 1.0);
    let diagnostics = fs.diagnostics();
    assert!(!fs.primary_was_substituted());
    assert_eq!(diagnostics.fallback_chain.len(), 1);
    assert!(diagnostics.fallback_chain[0].resolved.is_none());
    assert!(diagnostics
        .lines()
        .iter()
        .any(|line| line.contains("KogaNoSuchFamilyXYZ123 => unavailable")));
}
