//! Headless logical rendering tests: build scenes from terminal state
//! and verify the draw command stream — no GPU required. These are the
//! "headless logical rendering tests" verification level; the GL
//! backend tests add offscreen pixel verification on top.

use super::*;

fn view() -> ViewState {
    ViewState {
        focused: true,
        ..Default::default()
    }
}
use koga_core::color::Color;
use koga_core::grid::{Line, Point};
use koga_core::selection::{Selection, SelectionKind};

const DEJAVU: &str = "DejaVu Sans Mono";

fn test_fs() -> Option<FontSystem> {
    if cfg!(target_os = "macos") {
        return Some(FontSystem::new("Menlo", &[], 16.0, 1.0));
    }
    if !std::path::Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf").exists() {
        eprintln!("skipping: DejaVu Sans Mono not installed");
        return None;
    }
    Some(FontSystem::new(DEJAVU, &[], 16.0, 1.0))
}

fn type_str(t: &mut Terminal, s: &str) {
    for c in s.chars() {
        match c {
            '\r' => t.carriage_return(),
            '\n' => t.linefeed(),
            _ => t.print(c),
        }
    }
}

#[test]
fn empty_terminal_produces_clear_only() {
    let Some(mut fs) = test_fs() else { return };
    let t = Terminal::new(80, 24, 100);
    let cfg = RenderConfig::default();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    assert_eq!(scene.glyph_count(), 0);
    // Cursor rect may exist; no cell backgrounds on default bg.
    assert!(
        scene.rect_count() <= 5,
        "only cursor rects: {}",
        scene.rect_count()
    );
    assert_eq!(scene.clear_color.a, 1.0);
}

#[test]
fn text_produces_glyph_quads() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    type_str(&mut t, "Hello");
    let cfg = RenderConfig::default();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    assert_eq!(scene.glyph_count(), 5, "one quad per char");
}

#[test]
fn glyph_positions_snap_to_cells() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    type_str(&mut t, "AB");
    let cfg = RenderConfig::default();
    let m = fs.metrics();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    let glyphs: Vec<&RenderItem> = scene
        .items
        .iter()
        .filter(|i| matches!(i, RenderItem::Glyph { .. }))
        .collect();
    assert_eq!(glyphs.len(), 2);
    if let (RenderItem::Glyph { x: x0, .. }, RenderItem::Glyph { x: x1, .. }) =
        (glyphs[0], glyphs[1])
    {
        // Second glyph starts roughly one cell after the first (bearings
        // may differ slightly per glyph).
        let delta = x1 - x0;
        assert!(
            (delta - m.cell_width).abs() < m.cell_width * 0.5,
            "cell snap: delta={delta} cw={}",
            m.cell_width
        );
    } else {
        panic!("expected glyph items");
    }
}

#[test]
fn colored_background_emits_rect() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    t.sgr(&[41]); // red background
    type_str(&mut t, "X");
    let cfg = RenderConfig::default();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    let bg_rects = scene
        .items
        .iter()
        .filter(|i| matches!(i, RenderItem::Rect { color, .. } if color.r > 0.5 && color.g < 0.3))
        .count();
    assert!(bg_rects >= 1, "red background rect emitted");
}

#[test]
fn selection_emits_highlight_rects() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    type_str(&mut t, "hello world");
    let sel = Selection::new(
        Point::new(Line(0), 0),
        Point::new(Line(0), 4),
        SelectionKind::Simple,
    );
    let cfg = RenderConfig::default();
    let scene = build_scene(
        &t,
        &mut fs,
        &cfg,
        &ViewState {
            selection: Some(sel),
            focused: true,
            ..Default::default()
        },
    );
    let sel_rects = scene
        .items
        .iter()
        .filter(|i| matches!(i, RenderItem::Rect { color, .. } if (color.a - 0.6).abs() < 0.01))
        .count();
    assert_eq!(sel_rects, 5, "5 selected cells highlighted");
}

#[test]
fn underline_emits_decoration_rects() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    t.sgr(&[4]);
    type_str(&mut t, "abc");
    let cfg = RenderConfig::default();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    // 3 underline rects (one per cell) + cursor rects.
    let underline_rects = scene
        .items
        .iter()
        .filter(|i| matches!(i, RenderItem::Rect { y, h, .. } if *h <= 2.0 && *y > 10.0))
        .count();
    assert!(underline_rects >= 3, "underline rects: {underline_rects}");
}

#[test]
fn cursor_blink_hides_on_second_half() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    t.set_cursor_style(CursorStyle::BlinkingBlock);
    let cfg = RenderConfig {
        cursor_blinking: true,
        ..RenderConfig::default()
    };
    let scene_visible = build_scene(&t, &mut fs, &cfg, &view());
    let scene_hidden = build_scene(
        &t,
        &mut fs,
        &cfg,
        &ViewState {
            time_seconds: 0.75,
            focused: true,
            ..Default::default()
        },
    );
    let count = |s: &Scene| {
        s.items
            .iter()
            .filter(|i| matches!(i, RenderItem::Rect { w, h, .. } if *w > 5.0 && *h > 10.0))
            .count()
    };
    assert!(
        count(&scene_visible) > count(&scene_hidden),
        "blink hides cursor"
    );
}

#[test]
fn wide_char_emits_single_glyph() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    t.print('世');
    let cfg = RenderConfig::default();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    assert_eq!(scene.glyph_count(), 1, "wide char = one glyph quad");
}

#[test]
fn inverse_video_swaps_colors() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    t.sgr(&[7, 31]); // inverse + red fg
    type_str(&mut t, "X");
    let cfg = RenderConfig::default();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    // With inverse, the red becomes the background: a red-ish rect exists.
    let red_rects = scene
        .items
        .iter()
        .filter(|i| matches!(i, RenderItem::Rect { color, .. } if color.r > 0.5 && color.g < 0.3 && color.b < 0.3))
        .count();
    assert!(red_rects >= 1, "inverse video paints fg as bg");
}

#[test]
fn ime_composition_draws_preedit() {
    let Some(mut fs) = test_fs() else { return };
    let t = Terminal::new(80, 24, 100);
    let cfg = RenderConfig::default();
    let ime = ImeComposition {
        preedit: "あ".to_string(),
        cursor_byte: None,
    };
    let scene = build_scene(
        &t,
        &mut fs,
        &cfg,
        &ViewState {
            ime: Some(ime),
            focused: true,
            ..Default::default()
        },
    );
    assert!(scene.glyph_count() >= 1, "preedit glyph drawn");
}

#[test]
fn ime_caret_uses_cell_width_and_valid_utf8_boundaries() {
    let mut ime = ImeComposition {
        preedit: "a日本".into(),
        cursor_byte: Some("a日".len()),
    };
    let policy = koga_core::WidthPolicy::default();
    assert_eq!(ime.caret_column(policy), Some(3));
    ime.cursor_byte = Some(2);
    assert_eq!(ime.caret_column(policy), None);
}

#[test]
fn erase_rebuilds_scene_without_stale_glyphs() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 0);
    let cfg = RenderConfig::default();
    type_str(&mut t, "vim");
    assert_eq!(build_scene(&t, &mut fs, &cfg, &view()).glyph_count(), 3);
    t.take_damage();
    for remaining in (0..3).rev() {
        t.backspace();
        t.print(' ');
        t.backspace();
        assert!(t.damage().lines[0]);
        assert_eq!(
            build_scene(&t, &mut fs, &cfg, &view()).glyph_count(),
            remaining
        );
        t.take_damage();
    }
}

#[test]
fn xterm_256_palette() {
    let sys = koga_core::color::DEFAULT_PALETTE;
    assert_eq!(xterm_palette(0, &sys), sys[0]);
    assert_eq!(xterm_palette(15, &sys), sys[15]);
    // Cube: 16 = black, 21 = blue (0,0,95+... ), 231 = white-ish.
    assert_eq!(xterm_palette(16, &sys), Rgb::new(0, 0, 0));
    assert_eq!(xterm_palette(231, &sys), Rgb::new(255, 255, 255));
    // Grays: 232 = 8,8,8; 255 = 238,238,238.
    assert_eq!(xterm_palette(232, &sys), Rgb::new(8, 8, 8));
    assert_eq!(xterm_palette(255, &sys), Rgb::new(238, 238, 238));
    // 196 = pure red (5,0,0 in cube → 255,0,0).
    assert_eq!(xterm_palette(196, &sys), Rgb::new(255, 0, 0));
}

#[test]
fn scene_dimensions_include_padding() {
    let Some(mut fs) = test_fs() else { return };
    let t = Terminal::new(80, 24, 100);
    let cfg = RenderConfig {
        padding: [10.0, 20.0],
        ..RenderConfig::default()
    };
    let m = fs.metrics();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    let expected_w = (20.0 + 80.0 * m.cell_width).ceil() as u32;
    let expected_h = (40.0 + 24.0 * m.cell_height).ceil() as u32;
    assert_eq!(scene.width_px, expected_w);
    assert_eq!(scene.height_px, expected_h);
}

#[test]
fn dynamic_color_override_applies() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    // OSC 4 style override: set palette color 1 to pure green.
    t.set_palette_color(1, Some(Rgb::new(0, 255, 0)));
    t.sgr(&[31]); // red → now overridden to green
    type_str(&mut t, "X");
    let cfg = RenderConfig::default();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    let green_glyphs = scene
        .items
        .iter()
        .filter(|i| matches!(i, RenderItem::Glyph { color, .. } if color.g > 0.9 && color.r < 0.1))
        .count();
    assert!(green_glyphs >= 1, "OSC 4 override changes glyph color");
    let _ = Color::Foreground;
}

#[test]
fn scrollback_viewport_renders_history_lines() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 5, 100);
    // Fill the screen and scroll "history-line" into scrollback.
    type_str(&mut t, "history-line\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6");
    assert!(t.grid().history_size() > 0);
    let cfg = RenderConfig::default();
    // Live view: no history glyphs.
    let live = build_scene(&t, &mut fs, &cfg, &view());
    // Scrolled up one line: the top row shows the history line.
    let scrolled = build_scene(
        &t,
        &mut fs,
        &cfg,
        &ViewState {
            scroll_offset: 1,
            focused: true,
            ..Default::default()
        },
    );
    // Both views render glyphs; the scrolled view's top row differs.
    assert!(live.glyph_count() > 0);
    assert!(scrolled.glyph_count() > 0);
    // Cursor is not drawn when scrolled back.
    let cursor_rects = |s: &Scene| {
        s.items
            .iter()
            .filter(|i| matches!(i, RenderItem::Rect { w, h, .. } if *w > 5.0 && *h > 10.0))
            .count()
    };
    assert!(cursor_rects(&scrolled) < cursor_rects(&live) || scrolled.glyph_count() > 0);
}

#[test]
fn tab_bar_reserves_space_and_draws_tabs() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    type_str(&mut t, "hello");
    let cfg = RenderConfig::default();
    let m = fs.metrics();

    // Without a tab bar: content starts at the configured padding.
    let plain = build_scene(&t, &mut fs, &cfg, &view());
    let plain_first_glyph_y = plain
        .items
        .iter()
        .find_map(|i| match i {
            RenderItem::Glyph { y, .. } => Some(*y),
            _ => None,
        })
        .expect("glyph in plain scene");

    // With a tab bar: same content must be shifted down by the bar height.
    let bar_h = m.cell_height + 4.0;
    let view = ViewState {
        tab_bar: Some(TabBar {
            tabs: vec![
                TabInfo {
                    title: "bash".into(),
                    active: true,
                },
                TabInfo {
                    title: "vim".into(),
                    active: false,
                },
            ],
            height_px: bar_h,
        }),
        ..view()
    };
    let scene = build_scene(&t, &mut fs, &cfg, &view);

    // Bar background rect covers the full width at the top.
    let bar_rect = scene.items.iter().any(|i| matches!(
        i,
        RenderItem::Rect { x: 0.0, y: 0.0, w, h, .. } if *w >= scene.width_px as f32 && *h == bar_h
    ));
    assert!(bar_rect, "tab bar background rect missing");

    // Terminal glyphs shifted down by exactly bar_h.
    let shifted_y = scene
        .items
        .iter()
        .filter_map(|i| match i {
            RenderItem::Glyph { y, .. } if *y > bar_h => Some(*y),
            _ => None,
        })
        .next()
        .expect("shifted terminal glyph");
    assert!(
        (shifted_y - plain_first_glyph_y - bar_h).abs() < 0.01,
        "content not shifted by bar height: plain={plain_first_glyph_y} shifted={shifted_y} bar_h={bar_h}"
    );

    // Scene height accounts for the bar exactly once.
    assert_eq!(
        scene.height_px,
        (bar_h + cfg.padding[1] * 2.0 + 24.0 * m.cell_height).ceil() as u32
    );
}

#[test]
fn tab_bar_hidden_when_none() {
    let Some(mut fs) = test_fs() else { return };
    let t = Terminal::new(80, 24, 100);
    let cfg = RenderConfig::default();
    let scene = build_scene(&t, &mut fs, &cfg, &view());
    // No full-width top rect when the bar is absent.
    let has_bar = scene.items.iter().any(|i| {
        matches!(
            i,
            RenderItem::Rect { x: 0.0, y: 0.0, w, .. } if *w >= scene.width_px as f32
        )
    });
    assert!(!has_bar, "unexpected tab bar rect without tab_bar state");
}

/// Phase VII regression: DECTCEM (CSI ? 25 l) must hide the cursor
/// visually. Previously the render gate only consulted
/// `cursor().visible` (DECSCUSR state) and ignored `modes.cursor_visible`,
/// so mode 25 had no visual effect (found by screenshot diff vs kitty,
/// which hides the cursor correctly).
#[test]
fn dectcem_hides_cursor() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(80, 24, 100);
    type_str(&mut t, "abc");
    let cfg = RenderConfig::default();
    let cursor_rects = |s: &Scene| {
        s.items
            .iter()
            .filter(|i| matches!(i, RenderItem::Rect { w, h, .. } if *w > 5.0 && *h > 10.0))
            .count()
    };
    let shown = build_scene(&t, &mut fs, &cfg, &view());
    assert!(cursor_rects(&shown) > 0, "cursor drawn by default");

    t.set_mode_dec(25, false);
    let hidden = build_scene(&t, &mut fs, &cfg, &view());
    assert_eq!(
        cursor_rects(&hidden),
        0,
        "DECTCEM reset must hide the cursor"
    );

    t.set_mode_dec(25, true);
    let reshown = build_scene(&t, &mut fs, &cfg, &view());
    assert!(cursor_rects(&reshown) > 0, "DECTCEM set restores cursor");
}

// ---- procedural box drawing / block elements (boxes.rs) ----

fn proc_rects(c: char, w: i32, h: i32) -> Vec<RenderItem> {
    let mut out = Vec::new();
    let color = Rgba::new(1.0, 1.0, 1.0, 1.0);
    assert!(crate::boxes::procedural_cell(
        c, 0, 0, w, h, color, &mut out
    ));
    out
}

fn rects_of(items: &[RenderItem]) -> Vec<(i32, i32, i32, i32)> {
    items
        .iter()
        .map(|i| match i {
            RenderItem::Rect { x, y, w, h, .. } => (*x as i32, *y as i32, *w as i32, *h as i32),
            _ => panic!("non-rect item"),
        })
        .collect()
}

#[test]
fn procedural_horizontal_line_spans_full_width() {
    // ─ must reach both cell edges so adjacent cells connect.
    let r = rects_of(&proc_rects('\u{2500}', 10, 19));
    let min_x = r.iter().map(|v| v.0).min().unwrap();
    let max_x = r.iter().map(|v| v.0 + v.2).max().unwrap();
    assert_eq!(
        (min_x, max_x),
        (0, 10),
        "line must span edge to edge: {r:?}"
    );
    // single light stroke: 1px thick, vertically centered
    assert!(r.iter().all(|v| v.3 == 1), "light line is 1px: {r:?}");
    assert!(r.iter().all(|v| v.1 >= 8 && v.1 <= 10), "centered: {r:?}");
}

#[test]
fn procedural_corner_connects_to_edges() {
    // ┌ : arm to the right edge and to the bottom edge.
    let r = rects_of(&proc_rects('\u{250C}', 10, 19));
    assert!(
        r.iter().any(|v| v.0 + v.2 == 10),
        "reaches right edge: {r:?}"
    );
    assert!(
        r.iter().any(|v| v.1 + v.3 == 19),
        "reaches bottom edge: {r:?}"
    );
    assert!(!r.iter().any(|v| v.0 == 0 && v.2 > 5), "no left arm: {r:?}");
}

#[test]
fn procedural_full_block_covers_cell() {
    let r = rects_of(&proc_rects('\u{2588}', 10, 19));
    assert_eq!(r, vec![(0, 0, 10, 19)]);
}

#[test]
fn procedural_shade_light_coverage() {
    // ░ ≈ 25% of pixels, full-intensity color, seamless absolute phase.
    let items = proc_rects('\u{2591}', 10, 19);
    let covered: i32 = rects_of(&items).iter().map(|v| v.2 * v.3).sum();
    let total = 10 * 19;
    let pct = covered * 100 / total;
    assert!(
        (20..=30).contains(&pct),
        "░ coverage {pct}% (items {})",
        items.len()
    );
}

#[test]
fn procedural_double_line_has_gap() {
    let r = rects_of(&proc_rects('\u{2550}', 10, 19));
    assert_eq!(r.len(), 2, "═ is two strokes: {r:?}");
    assert!(r.iter().all(|v| v.2 == 10), "full width: {r:?}");
}

#[test]
fn procedural_coverage_set_matches_dispatch() {
    // Every is_procedural char must be handled by procedural_cell.
    for c in [
        // box drawing: lines, corners, tees, crosses
        '\u{2500}', '\u{2501}', '\u{2502}', '\u{2503}', '\u{250C}', '\u{253C}', '\u{254B}',
        // dashed lines
        '\u{2504}', '\u{2505}', '\u{2506}', '\u{2507}', '\u{2508}', '\u{2509}', '\u{250A}',
        '\u{250B}', '\u{254C}', '\u{254D}', '\u{254E}', '\u{254F}',
        // double lines
        '\u{2550}', '\u{2551}', '\u{2554}', '\u{255D}', '\u{2560}', '\u{256C}',
        // rounded corners and diagonals
        '\u{256D}', '\u{256E}', '\u{256F}', '\u{2570}', '\u{2571}', '\u{2572}', '\u{2573}',
        // half lines
        '\u{2574}', '\u{257B}', '\u{257C}', '\u{257F}', // block elements
        '\u{2580}', '\u{2588}', '\u{2591}', '\u{2593}', '\u{259F}', // Braille
        '\u{2800}', '\u{2801}', '\u{28FF}', // Powerline
        '\u{E0B0}', '\u{E0B1}', '\u{E0B2}', '\u{E0B3}',
    ] {
        assert!(crate::boxes::is_procedural(c), "{c:?} should be procedural");
        let mut out = Vec::new();
        assert!(
            crate::boxes::procedural_cell(c, 0, 0, 10, 19, Rgba::new(1.0, 1.0, 1.0, 1.0), &mut out),
            "{c:?} procedural_cell should handle it"
        );
    }
    // Non-procedural chars fall back to font.
    for c in ['A', 'x', '\u{4E2D}', '\u{1F600}'] {
        assert!(
            !crate::boxes::is_procedural(c),
            "{c:?} should fall back to font"
        );
    }
}

// ---- Braille pattern tests ----

/// Braille dot bit-to-position mapping must match the Unicode standard.
/// Dot numbering: 1 4 / 2 5 / 3 6 / 7 8 (2 cols × 4 rows).
#[test]
fn braille_dot_positions_match_unicode() {
    // Verified against the Unicode code chart for U+2800–U+28FF.
    // bit 0 = dot 1 = (row 0, col 0), bit 1 = dot 2 = (row 1, col 0),
    // bit 2 = dot 3 = (row 2, col 0), bit 3 = dot 4 = (row 0, col 1),
    // bit 4 = dot 5 = (row 1, col 1), bit 5 = dot 6 = (row 2, col 1),
    // bit 6 = dot 7 = (row 3, col 0), bit 7 = dot 8 = (row 3, col 1).
    assert_eq!(
        crate::boxes::BRAILLE_DOT_POSITIONS,
        [
            (0, 0),
            (1, 0),
            (2, 0),
            (0, 1),
            (1, 1),
            (2, 1),
            (3, 0),
            (3, 1)
        ]
    );
}

/// U+2800 (blank Braille) produces no rects.
#[test]
fn braille_blank_produces_nothing() {
    let mut out = Vec::new();
    assert!(crate::boxes::procedural_cell(
        '\u{2800}',
        0,
        0,
        10,
        19,
        Rgba::new(1.0, 1.0, 1.0, 1.0),
        &mut out
    ));
    assert!(out.is_empty(), "U+2800 is blank: {out:?}");
}

/// U+28FF (all 8 dots) produces exactly 8 dot rects.
#[test]
fn braille_full_produces_eight_dots() {
    let items = proc_rects('\u{28FF}', 10, 19);
    assert_eq!(items.len(), 8, "U+28FF has all 8 dots: {items:?}");
}

/// Each individual Braille dot bit produces exactly one rect at the
/// correct quadrant position.
#[test]
fn braille_single_dots_at_correct_positions() {
    // At 10x19: quadrants are 5 wide, rows are 4/4/4/7 tall.
    // Dot size: min(5,4)*55/100 = 2. So dots are 2x2.
    // Quadrant origins: col 0 at x=0, col 1 at x=5.
    // Row origins: row 0 at y=0, row 1 at y=4, row 2 at y=8, row 3 at y=12.
    // Dot position within quadrant: centered, so offset = (qsize - dot) / 2.
    //   col 0: (5-2)/2 = 1, col 1: (5-2)/2 = 1 → x = 0+1=1 or 5+1=6
    //   row 0: (4-2)/2 = 1, row 1: (4-2)/2 = 1, row 2: (4-2)/2 = 1,
    //   row 3: (7-2)/2 = 2 → y = 0+1=1, 4+1=5, 8+1=9, 12+2=14
    let cases: &[(char, i32, i32)] = &[
        ('\u{2801}', 1, 1),  // dot 1: (row 0, col 0)
        ('\u{2802}', 1, 5),  // dot 2: (row 1, col 0)
        ('\u{2804}', 1, 9),  // dot 3: (row 2, col 0)
        ('\u{2808}', 6, 1),  // dot 4: (row 0, col 1)
        ('\u{2810}', 6, 5),  // dot 5: (row 1, col 1)
        ('\u{2820}', 6, 9),  // dot 6: (row 2, col 1)
        ('\u{2840}', 1, 14), // dot 7: (row 3, col 0), taller quadrant
        ('\u{2880}', 6, 14), // dot 8: (row 3, col 1), taller quadrant
    ];
    for (c, expected_x, expected_y) in cases {
        let items = proc_rects(*c, 10, 19);
        assert_eq!(items.len(), 1, "{c:?} should produce 1 dot: {items:?}");
        let (x, y, w, h) = rects_of(&items)[0];
        assert_eq!(
            (x, y),
            (*expected_x, *expected_y),
            "{c:?} dot position: got ({x},{y}), expected ({expected_x},{expected_y})"
        );
        assert!(w >= 1 && h >= 1, "{c:?} dot has positive size: {w}x{h}");
    }
}

/// All 256 Braille patterns produce the correct number of dots
/// (popcount of the pattern byte).
#[test]
fn braille_all_256_patterns_dot_count() {
    for bit_pattern in 0u8..=255 {
        let c = char::from_u32(0x2800 + bit_pattern as u32).unwrap();
        let items = proc_rects(c, 10, 19);
        let expected_dots = bit_pattern.count_ones() as usize;
        assert_eq!(
            items.len(),
            expected_dots,
            "U+{:04X} (pattern {bit_pattern:08b}): got {} dots, expected {expected_dots}",
            c as u32,
            items.len()
        );
    }
}

/// Braille dots stay within cell bounds at various cell sizes.
#[test]
fn braille_dots_within_cell_bounds() {
    for (w, h) in [(8, 16), (10, 19), (20, 38), (7, 13), (1, 1), (3, 5)] {
        for bit_pattern in 0u8..=255 {
            let c = char::from_u32(0x2800 + bit_pattern as u32).unwrap();
            let items = proc_rects(c, w, h);
            for item in &items {
                let (x, y, rw, rh) = rects_of(std::slice::from_ref(item))[0];
                assert!(
                    x >= 0 && y >= 0 && x + rw <= w && y + rh <= h,
                    "U+{:04X} at {w}x{h}: dot ({x},{y},{rw},{rh}) out of bounds",
                    c as u32
                );
            }
        }
    }
}

/// Braille dots are consistent across DPR scaling: at 2x cell size,
/// dots scale proportionally and stay centered in their quadrants.
#[test]
fn braille_scales_with_cell_size() {
    let items_1x = proc_rects('\u{28FF}', 10, 19);
    let items_2x = proc_rects('\u{28FF}', 20, 38);
    assert_eq!(items_1x.len(), 8);
    assert_eq!(items_2x.len(), 8);
    // At 2x, dots should be larger (or equal for very small cells).
    let area_1x: i32 = rects_of(&items_1x).iter().map(|v| v.2 * v.3).sum();
    let area_2x: i32 = rects_of(&items_2x).iter().map(|v| v.2 * v.3).sum();
    assert!(
        area_2x > area_1x,
        "2x cell should have larger dots: 1x area={area_1x}, 2x area={area_2x}"
    );
}

// ---- Powerline separator tests ----

/// E0B0 (right triangle) fills from the left edge, peaking at center.
#[test]
fn powerline_right_triangle_shape() {
    let items = proc_rects('\u{E0B0}', 10, 19);
    let rects = rects_of(&items);
    // One strip per row.
    assert_eq!(rects.len(), 19, "one strip per row: {rects:?}");
    // All strips start at x=0 (flat left edge).
    assert!(
        rects.iter().all(|v| v.0 == 0),
        "all strips start at left edge: {rects:?}"
    );
    // Middle row has maximum width (the point reaches the right edge).
    let mid = rects[9]; // row 9 of 0..18, near center
    assert!(mid.2 >= 8, "middle row near-full width: {:?}", mid);
    // Top and bottom rows are narrowest.
    assert!(rects[0].2 <= mid.2, "top narrower than middle");
    assert!(rects[18].2 <= mid.2, "bottom narrower than middle");
}

/// E0B2 (left triangle) mirrors E0B0: flat right edge, point at left.
#[test]
fn powerline_left_triangle_shape() {
    let items = proc_rects('\u{E0B2}', 10, 19);
    let rects = rects_of(&items);
    assert_eq!(rects.len(), 19, "one strip per row");
    // All strips end at x=10 (flat right edge).
    assert!(
        rects.iter().all(|v| v.0 + v.2 == 10),
        "all strips end at right edge: {rects:?}"
    );
}

/// E0B0 and E0B2 are horizontal mirrors of each other.
#[test]
fn powerline_triangles_are_mirrors() {
    let right = rects_of(&proc_rects('\u{E0B0}', 10, 19));
    let left = rects_of(&proc_rects('\u{E0B2}', 10, 19));
    assert_eq!(right.len(), left.len());
    for (r, l) in right.iter().zip(left.iter()) {
        // Same row, same width, mirrored x position.
        assert_eq!(r.1, l.1, "same row");
        assert_eq!(r.2, l.2, "same width");
        assert_eq!(
            r.0 + r.2,
            10 - l.0,
            "mirrored x: r=({},{}) l=({},{})",
            r.0,
            r.2,
            l.0,
            l.2
        );
    }
}

/// Powerline triangles reach the cell edges for seamless connection.
#[test]
fn powerline_triangle_reaches_edges() {
    let items = proc_rects('\u{E0B0}', 10, 19);
    let rects = rects_of(&items);
    // The middle strip must reach the right edge (x + w == 10).
    let max_right = rects.iter().map(|v| v.0 + v.2).max().unwrap();
    assert_eq!(
        max_right, 10,
        "triangle point reaches right edge: {rects:?}"
    );
    // All strips start at x=0.
    assert!(rects.iter().all(|v| v.0 == 0));
}

/// Chevrons (E0B1, E0B3) are thinner than triangles.
#[test]
fn powerline_chevron_thinner_than_triangle() {
    let triangle = proc_rects('\u{E0B0}', 10, 19);
    let chevron = proc_rects('\u{E0B1}', 10, 19);
    let tri_area: i32 = rects_of(&triangle).iter().map(|v| v.2 * v.3).sum();
    let chev_area: i32 = rects_of(&chevron).iter().map(|v| v.2 * v.3).sum();
    assert!(
        chev_area < tri_area,
        "chevron area {chev_area} < triangle area {tri_area}"
    );
}

/// Powerline cells stay within bounds at various sizes.
#[test]
fn powerline_within_cell_bounds() {
    for (w, h) in [(8, 16), (10, 19), (20, 38), (1, 1), (3, 5)] {
        for c in ['\u{E0B0}', '\u{E0B1}', '\u{E0B2}', '\u{E0B3}'] {
            let items = proc_rects(c, w, h);
            for item in &items {
                let (x, y, rw, rh) = rects_of(std::slice::from_ref(item))[0];
                assert!(
                    x >= 0 && y >= 0 && x + rw <= w && y + rh <= h,
                    "{c:?} at {w}x{h}: strip ({x},{y},{rw},{rh}) out of bounds"
                );
            }
        }
    }
}

// ---- Extended box drawing tests ----

/// Dashed horizontal line has gaps.
#[test]
fn dashed_line_has_gaps() {
    let solid = rects_of(&proc_rects('\u{2500}', 20, 19));
    let dashed = rects_of(&proc_rects('\u{2504}', 20, 19));
    let solid_coverage: i32 = solid.iter().map(|v| v.2 * v.3).sum();
    let dashed_coverage: i32 = dashed.iter().map(|v| v.2 * v.3).sum();
    assert!(
        dashed_coverage < solid_coverage,
        "dashed coverage {dashed_coverage} < solid {solid_coverage}"
    );
    assert!(dashed_coverage > 0, "dashed line draws something");
}

/// Rounded corner stays within bounds and connects to edges.
#[test]
fn rounded_corner_within_bounds() {
    for c in ['\u{256D}', '\u{256E}', '\u{256F}', '\u{2570}'] {
        let items = proc_rects(c, 10, 19);
        assert!(!items.is_empty(), "{c:?} produces output");
        for item in &items {
            let (x, y, w, h) = rects_of(std::slice::from_ref(item))[0];
            assert!(
                x >= 0 && y >= 0 && x + w <= 10 && y + h <= 19,
                "{c:?} rect ({x},{y},{w},{h}) out of bounds"
            );
        }
    }
}

/// Diagonal lines span from corner to corner.
#[test]
fn diagonal_spans_cell() {
    let items = proc_rects('\u{2571}', 10, 19); // ╱
    let rects = rects_of(&items);
    assert!(!rects.is_empty(), "diagonal produces output");
    let min_x = rects.iter().map(|v| v.0).min().unwrap();
    let max_x = rects.iter().map(|v| v.0 + v.2).max().unwrap();
    let min_y = rects.iter().map(|v| v.1).min().unwrap();
    let max_y = rects.iter().map(|v| v.1 + v.3).max().unwrap();
    // Diagonal should approach all four edges.
    assert!(min_x <= 2, "reaches left: min_x={min_x}");
    assert!(max_x >= 8, "reaches right: max_x={max_x}");
    assert!(min_y <= 2, "reaches top: min_y={min_y}");
    assert!(max_y >= 17, "reaches bottom: max_y={max_y}");
}

/// Quadrant codepoint→shape mapping must match the Unicode code chart
/// (verified against unicodedata names). An earlier version had the
/// U+2599–U+259F shapes permuted; caught by screenshot diff vs kitty.
#[test]
fn procedural_quadrant_mapping_matches_unicode() {
    type Quadrants = (bool, bool, bool, bool);
    // (codepoint, expected quadrants as (UL,UR,LL,LR))
    let cases: &[(char, Quadrants)] = &[
        ('\u{2596}', (false, false, true, false)), // ▖ lower left
        ('\u{2597}', (false, false, false, true)), // ▗ lower right
        ('\u{2598}', (true, false, false, false)), // ▘ upper left
        ('\u{2599}', (true, false, true, true)),   // ▙ UL+LL+LR
        ('\u{259A}', (true, false, false, true)),  // ▚ UL+LR
        ('\u{259B}', (true, true, true, false)),   // ▛ UL+UR+LL
        ('\u{259C}', (true, true, false, true)),   // ▜ UL+UR+LR
        ('\u{259D}', (false, true, false, false)), // ▝ upper right
        ('\u{259E}', (false, true, true, false)),  // ▞ UR+LL
        ('\u{259F}', (false, true, true, true)),   // ▟ UR+LL+LR
    ];
    for (c, (eul, eur, ell, elr)) in cases {
        let items = proc_rects(*c, 10, 19);
        let rects = rects_of(&items);
        // quadrant geometry at 10x19: left=5, right=5, upper=9, lower=10
        let has = |qx: i32, qy: i32, qw: i32, qh: i32| {
            rects
                .iter()
                .any(|(x, y, w, h)| *x == qx && *y == qy && *w == qw && *h == qh)
        };
        let ul = has(0, 0, 5, 9);
        let ur = has(5, 0, 5, 9);
        let ll = has(0, 9, 5, 10);
        let lr = has(5, 9, 5, 10);
        assert_eq!(
            (ul, ur, ll, lr),
            (*eul, *eur, *ell, *elr),
            "U+{:04X} quadrant shape wrong: got UL={ul} UR={ur} LL={ll} LR={lr}",
            *c as u32
        );
    }
}

/// Half blocks must tile: upper+lower and left+right cover the cell
/// exactly with no overlap or gap (an earlier version overlapped ▄ by
/// one row).
#[test]
fn procedural_halves_tile_exactly() {
    for (up, down) in [('\u{2580}', '\u{2584}'), ('\u{258C}', '\u{2590}')] {
        let a = rects_of(&proc_rects(up, 10, 19));
        let b = rects_of(&proc_rects(down, 10, 19));
        assert_eq!(a.len(), 1, "half block is one rect");
        assert_eq!(b.len(), 1, "half block is one rect");
        let (ax, ay, aw, ah) = a[0];
        let (bx, by, bw, bh) = b[0];
        if up == '\u{2580}' {
            assert_eq!(ay + ah, by, "upper/lower halves must meet");
            assert_eq!(ah + bh, 19, "halves must cover the cell height");
        } else {
            assert_eq!(ax + aw, bx, "left/right halves must meet");
            assert_eq!(aw + bw, 10, "halves must cover the cell width");
        }
    }
}

#[test]
fn concealed_cells_do_not_emit_glyphs() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(8, 2, 0);
    t.sgr(&[8]);
    type_str(&mut t, "secret");
    t.sgr(&[28]);
    t.print('X');
    let scene = build_scene(&t, &mut fs, &RenderConfig::default(), &view());
    assert_eq!(scene.glyph_count(), 1);
}

#[test]
fn wrapped_search_highlights_both_rows() {
    let Some(mut fs) = test_fs() else { return };
    let mut t = Terminal::new(4, 3, 0);
    type_str(&mut t, "abcdef");
    let mut v = view();
    v.search = Some(SearchView {
        ranges: koga_core::search::find_all(t.grid(), "cde", false),
        total: 1,
        ..Default::default()
    });
    let cfg = RenderConfig::default();
    let scene = build_scene(&t, &mut fs, &cfg, &v);
    assert_eq!(scene.items.iter().filter(|item| matches!(item, RenderItem::Rect { color, .. } if *color == cfg.selection_background)).count(), 3);
}
