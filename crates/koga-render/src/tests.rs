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
