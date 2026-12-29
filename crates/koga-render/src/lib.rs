//! # koga-render
//!
//! The shared render model (Phase K.1 / P2). Converts terminal state +
//! typography into a backend-agnostic [`Scene`]: a flat list of
//! rectangles and atlas-glyph quads in pixel coordinates, in z-order.
//!
//! Both the OpenGL backend ([`koga-render-gl`]) and the Metal backend
//! consume this same scene — neither interprets terminal state itself,
//! which guarantees consistent output across backends.
//!
//! Z-order (back to front):
//! ```text
//! clear color → cell backgrounds → selection → glyphs →
//! text decorations → cursor → IME composition
//! ```
//!
//! No GPU API types appear here. Coordinates are physical pixels;
//! backends apply their own projection.

use koga_core::cell::{Flags, UnderlineStyle};
use koga_core::color::{Color, Rgb};
use koga_core::cursor::CursorStyle;
use koga_core::grid::Line;
use koga_core::selection::Selection;
use koga_core::terminal::Terminal;
use koga_text::{CachedGlyph, FontSystem};

/// RGBA color with straight (non-premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Default for Rgba {
    fn default() -> Self {
        Rgba::new(0.0, 0.0, 0.0, 1.0)
    }
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Rgba {
        Rgba { r, g, b, a }
    }

    pub fn from_rgb(c: Rgb, a: f32) -> Rgba {
        Rgba {
            r: c.r as f32 / 255.0,
            g: c.g as f32 / 255.0,
            b: c.b as f32 / 255.0,
            a,
        }
    }

    pub fn with_alpha(self, a: f32) -> Rgba {
        Rgba { a, ..self }
    }
}

/// One draw command in the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RenderItem {
    /// Solid rectangle (cell background, selection, cursor, decoration).
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgba,
    },
    /// Solid rectangle drawn AFTER all glyphs and images (top z-order).
    /// For overlay UI (e.g. the search bar) whose background must cover
    /// terminal text; backends batch these separately from `Rect`.
    OverlayRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgba,
    },
    /// Textured quad from a glyph atlas page (coverage in the alpha
    /// channel; `color` tints it).
    Glyph {
        page: u32,
        /// UV rect in atlas pixels (u0, v0, u1, v1).
        u0: f32,
        v0: f32,
        u1: f32,
        v1: f32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgba,
    },
    /// Textured quad from a glyph atlas page, drawn AFTER `OverlayRect`
    /// (top z-order). For overlay UI text (e.g. the search bar query)
    /// that must sit on top of its own overlay background.
    OverlayGlyph {
        page: u32,
        /// UV rect in atlas pixels (u0, v0, u1, v1).
        u0: f32,
        v0: f32,
        u1: f32,
        v1: f32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgba,
    },
    /// Textured quad from a COLOR glyph atlas page (RGBA texels; no
    /// tinting — the texture carries the color, e.g. color emoji).
    /// Drawn after monochrome glyphs.
    ColorGlyph {
        page: u32,
        /// UV rect in atlas pixels (u0, v0, u1, v1).
        u0: f32,
        v0: f32,
        u1: f32,
        v1: f32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
}

/// A decoded RGBA image shared into the scene. Cloning is cheap (Arc);
/// renderers upload it to a GPU texture keyed by `id` and re-upload
/// when the id changes.
#[derive(Clone, Debug)]
pub struct SceneImage {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    /// RGBA8 pixels, row-major, width*height*4 bytes.
    pub rgba: std::sync::Arc<Vec<u8>>,
}

/// Which layer an image draws on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ImageLayer {
    /// Behind all terminal content (background images).
    #[default]
    Background,
    /// Above text and glyphs (terminal-received inline images:
    /// SIXEL / Kitty / iTerm2).
    AboveText,
}

/// One placed image draw command. Background-layer images are drawn
/// after the clear color and before all `items`; AboveText images are
/// drawn after glyphs.
#[derive(Clone, Debug)]
pub struct PlacedImage {
    pub image: SceneImage,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub opacity: f32,
    pub layer: ImageLayer,
    /// UV rect in image pixels (u0, v0, u1, v1). Full image for
    /// unclipped placements; sub-rect when clipped so the image crops
    /// instead of squashing.
    pub uv: [f32; 4],
}

/// A complete frame description.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub clear_color: Rgba,
    /// Background images, drawn first (behind everything else).
    pub images: Vec<PlacedImage>,
    pub items: Vec<RenderItem>,
    pub width_px: u32,
    pub height_px: u32,
}

impl Scene {
    pub fn rect_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i, RenderItem::Rect { .. }))
            .count()
    }

    pub fn glyph_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    RenderItem::Glyph { .. } | RenderItem::OverlayGlyph { .. }
                )
            })
            .count()
    }
}

/// Rendering configuration (converted from TOML config by the app).
#[derive(Clone, Debug)]
pub struct RenderConfig {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor_color: Rgb,
    pub cursor_text_color: Rgb,
    pub selection_background: Rgba,
    pub selection_foreground: Option<Rgb>,
    /// 16 ANSI colors.
    pub palette: [Rgb; 16],
    /// Padding in physical pixels [x, y].
    pub padding: [f32; 2],
    pub bold_uses_bright_colors: bool,
    pub dim_opacity: f32,
    pub cursor_style: CursorStyle,
    pub cursor_blinking: bool,
    /// Background opacity multiplier for the clear color.
    pub background_opacity: f32,
    /// Decoded background image (None = disabled, zero runtime cost).
    pub background_image: Option<SceneImage>,
    pub background_image_opacity: f32,
    pub background_image_scaling: ImageScaling,
    pub background_image_position: ImagePosition,
}

/// How a background image is scaled to the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ImageScaling {
    /// Scale to cover the window, preserving aspect ratio (crops).
    #[default]
    Cover,
    /// Scale to fit inside the window, preserving aspect ratio.
    Contain,
    /// Scale independently on each axis (distorts).
    Stretch,
    /// No scaling; placed at the configured position.
    Center,
    /// Repeat at native size across the window.
    Tile,
}

/// Where a non-covering background image is anchored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ImagePosition {
    #[default]
    Center,
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Default for RenderConfig {
    fn default() -> Self {
        RenderConfig {
            foreground: Rgb::new(0xe5, 0xe5, 0xe5),
            background: Rgb::new(0x00, 0x00, 0x00),
            cursor_color: Rgb::new(0xe5, 0xe5, 0xe5),
            cursor_text_color: Rgb::new(0x00, 0x00, 0x00),
            selection_background: Rgba::new(0.25, 0.25, 0.25, 0.6),
            selection_foreground: None,
            palette: koga_core::color::DEFAULT_PALETTE,
            padding: [4.0, 4.0],
            bold_uses_bright_colors: false,
            dim_opacity: 0.66,
            cursor_style: CursorStyle::Block,
            cursor_blinking: true,
            background_opacity: 1.0,
            background_image: None,
            background_image_opacity: 1.0,
            background_image_scaling: ImageScaling::Cover,
            background_image_position: ImagePosition::Center,
        }
    }
}

/// IME composition state for rendering the preedit string.
#[derive(Clone, Debug, Default)]
pub struct ImeComposition {
    pub preedit: String,
    /// Byte offset of the cursor within the preedit (for the caret).
    pub cursor_byte: Option<usize>,
}

impl ImeComposition {
    pub fn caret_column(&self, policy: koga_core::unicode::WidthPolicy) -> Option<usize> {
        let prefix = self.preedit.get(..self.cursor_byte?)?;
        Some(prefix.chars().map(|c| policy.char_width(c)).sum())
    }
}

/// One tab in the tab bar (app-level UI rendered into the shared scene).
#[derive(Clone, Debug, PartialEq)]
pub struct TabInfo {
    pub title: String,
    pub active: bool,
}

/// Tab bar description for the shared render model. When present,
/// `build_scene` reserves `height_px` at the top of the frame and draws
/// a minimal monochrome tab bar there. Both GPU backends consume the
/// resulting items identically.
#[derive(Clone, Debug, Default)]
pub struct TabBar {
    pub tabs: Vec<TabInfo>,
    pub height_px: f32,
}

/// Search overlay state: match highlights plus the minimal search bar.
#[derive(Clone, Debug, Default)]
pub struct SearchView {
    /// Inclusive cell ranges in screen order, including wrapped matches.
    pub ranges: Vec<koga_core::search::Match>,
    /// Index into `ranges` of the current match (drawn brighter).
    pub current: Option<usize>,
    /// The query text shown in the bar.
    pub query: String,
    /// Total matches found (equals ranges.len() unless capped).
    pub total: usize,
    /// True when the result list was truncated at the app's cap.
    pub capped: bool,
    /// Case-insensitive matching is active (shown as an indicator).
    pub case_insensitive: bool,
}

/// Per-frame view state: scrollback offset, selection, IME, time.
#[derive(Clone, Debug, Default)]
pub struct ViewState {
    /// Lines scrolled up into scrollback (0 = live view at bottom).
    pub scroll_offset: usize,
    pub selection: Option<Selection>,
    pub ime: Option<ImeComposition>,
    /// Seconds, for cursor blink phase.
    pub time_seconds: f32,
    pub focused: bool,
    /// Tab bar overlay; None hides it (single-tab mode).
    pub tab_bar: Option<TabBar>,
    /// Search overlay; None when the search bar is closed.
    pub search: Option<SearchView>,
}

/// The xterm 256-color palette (16 system + 216 cube + 24 grays).
pub fn xterm_palette(idx: u8, system: &[Rgb; 16]) -> Rgb {
    match idx {
        0..=15 => system[idx as usize],
        16..=231 => {
            let n = idx - 16;
            let r = n / 36;
            let g = (n % 36) / 6;
            let b = n % 6;
            let conv = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Rgb::new(conv(r), conv(g), conv(b))
        }
        232..=255 => {
            let v = 8 + (idx - 232) * 10;
            Rgb::new(v, v, v)
        }
    }
}

/// Resolve a cell Color to RGBA using the config palette and the
/// terminal's dynamic color overrides (OSC 4/10/11/12).
pub fn resolve_color(color: Color, cfg: &RenderConfig, term: &Terminal, foreground: bool) -> Rgba {
    let rgb = match color {
        Color::Spec(c) => c,
        Color::Indexed(i) => xterm_palette(i, &cfg.palette),
        Color::Named(i) => {
            // Dynamic palette overrides (OSC 4) win over config.
            term.colors.palette_color(i as usize)
        }
        Color::Foreground => term.colors.foreground(),
        Color::Background => term.colors.background(),
        Color::Cursor => term.colors.cursor(),
    };
    let _ = foreground;
    Rgba::from_rgb(rgb, 1.0)
}

/// Build a scene for the current terminal state and view.
///
/// `view.scroll_offset` shifts the viewport into scrollback (negative
/// line indices); the cursor is only drawn at offset 0. The font system
/// is mutated (glyph cache fills).
pub fn build_scene(
    term: &Terminal,
    fs: &mut FontSystem,
    cfg: &RenderConfig,
    view: &ViewState,
) -> Scene {
    let m = fs.metrics();
    let cw = m.cell_width;
    let ch = m.cell_height;
    let pad_x = cfg.padding[0];
    // The tab bar (if any) occupies the top `bar_h` pixels; all terminal
    // content is shifted down by re-basing pad_y.
    let bar_h = view.tab_bar.as_ref().map(|t| t.height_px).unwrap_or(0.0);
    let pad_y = cfg.padding[1] + bar_h;
    let cols = term.cols();
    let rows = term.rows();
    let width_px = (pad_x * 2.0 + cols as f32 * cw).ceil() as u32;
    let height_px = (bar_h + cfg.padding[1] * 2.0 + rows as f32 * ch).ceil() as u32;

    let mut scene = Scene {
        clear_color: Rgba::from_rgb(term.colors.background(), cfg.background_opacity),
        images: Vec::new(),
        items: Vec::with_capacity(cols * rows / 2),
        width_px,
        height_px,
    };

    // Background image(s): decoded once by the app, placed here per
    // frame (placement math only; no decoding or filtering per frame).
    if let Some(img) = &cfg.background_image {
        place_background_image(&mut scene, cfg, img, width_px as f32, height_px as f32);
    }

    // Tab bar is drawn first (bottom of the z-order); terminal content
    // never overlaps its area because of the pad_y shift above.
    if let Some(bar) = &view.tab_bar {
        push_tab_bar(&mut scene, fs, cfg, bar, width_px, cw, ch, m.baseline);
    }

    let grid = term.grid();
    let modes = &term.modes;
    let scroll = view.scroll_offset as isize;

    // Selection range (normalized), if any.
    let sel = view.selection.as_ref().map(|s| s.normalized());

    // Search match ranges for the displayed lines, looked up per row
    // (ranges are sorted by line; binary search keeps this cheap even
    // with the app's full result cap).
    let search = view.search.as_ref();
    let match_color = cfg.selection_background;
    let current_color = Rgba::new(
        (match_color.r + 0.25).min(1.0),
        (match_color.g + 0.25).min(1.0),
        (match_color.b + 0.25).min(1.0),
        (match_color.a + 0.25).min(1.0),
    );
    let ranges_for = |line: koga_core::grid::Line| -> (usize, usize) {
        let Some(sv) = search else { return (0, 0) };
        let lo = sv.ranges.partition_point(|m| m.end.line < line);
        let hi = sv.ranges.partition_point(|m| m.start.line <= line);
        (lo, hi)
    };

    // Line displayed at screen row `row_idx` (may be a history line).
    let view_line = |row_idx: usize| Line(row_idx as isize - scroll);

    // Pass 1: cell backgrounds + selection + search highlights.
    for row_idx in 0..rows {
        let line = view_line(row_idx);
        let Some(row) = grid.line(line) else { continue };
        // Match ranges on this line (empty when search is closed).
        let (mlo, mhi) = ranges_for(line);
        for col in 0..cols {
            let cell = row.cell(col);
            if cell.is_wide_spacer() {
                continue;
            }
            let span = if cell.is_wide_char() { 2 } else { 1 };
            let (x, y, w, h) = snap_cell(pad_x, pad_y, col, row_idx, span, cw, ch);

            // Background color (with inverse video swap).
            let mut bg = cell.bg;
            let mut fg = cell.fg;
            if cell.flags.contains(Flags::INVERSE) || modes.reverse_video {
                std::mem::swap(&mut bg, &mut fg);
            }
            let is_default_bg = bg == Color::Background;
            if !is_default_bg {
                let color = resolve_color(bg, cfg, term, false);
                scene.items.push(RenderItem::Rect { x, y, w, h, color });
            }

            // Selection highlight.
            if let Some((start, end)) = sel {
                let point = koga_core::grid::Point::new(line, col);
                if point >= start && point <= end {
                    scene.items.push(RenderItem::Rect {
                        x,
                        y,
                        w,
                        h,
                        color: cfg.selection_background,
                    });
                }
            }

            // Search match highlight.
            if mlo < mhi {
                if let Some(sv) = search {
                    for (i, hit) in sv.ranges[mlo..mhi].iter().enumerate() {
                        let point = koga_core::Point::new(line, col);
                        if point >= hit.start && point <= hit.end {
                            scene.items.push(RenderItem::Rect {
                                x,
                                y,
                                w,
                                h,
                                color: if sv.current == Some(mlo + i) {
                                    current_color
                                } else {
                                    match_color
                                },
                            });
                            break;
                        }
                    }
                }
            }
        }
    }

    // Pass 2: glyphs, row by row, run by run (runs = contiguous cells
    // with identical style attributes).
    for row_idx in 0..rows {
        let line = view_line(row_idx);
        if grid.line(line).is_none() {
            continue;
        }
        let y = pad_y + row_idx as f32 * ch;
        build_row_glyphs(
            term, fs, cfg, &mut scene, line, row_idx, y, cw, ch, pad_x, sel,
        );
    }

    // Pass 3: text decorations (underline, strikethrough).
    for row_idx in 0..rows {
        let line = view_line(row_idx);
        let Some(row) = grid.line(line) else { continue };
        for col in 0..cols {
            let cell = row.cell(col);
            if cell.is_wide_spacer() {
                continue;
            }
            let span = if cell.is_wide_char() { 2 } else { 1 };
            let (x, y, w, h) = snap_cell(pad_x, pad_y, col, row_idx, span, cw, ch);
            let style = cell.flags.underline();
            if style != UnderlineStyle::None {
                let color = if cell.flags.contains(Flags::UNDERLINE_COLOR) {
                    resolve_color(cell.underline_color, cfg, term, false)
                } else {
                    resolve_color(cell.fg, cfg, term, true)
                };
                push_underline(&mut scene, style, x, y, w, h, color);
            }
            if cell.flags.contains(Flags::STRIKETHROUGH) {
                let color = resolve_color(cell.fg, cfg, term, true);
                let sy = y + (h * 0.55).round();
                scene.items.push(RenderItem::Rect {
                    x,
                    y: sy,
                    w,
                    h: (h * 0.06).round().max(1.0),
                    color,
                });
            }
        }
    }

    // Pass 4: cursor (only in the live view). Visibility is the
    // conjunction of the cursor's own state (DECSCUSR hidden style) and
    // DECTCEM mode 25 — both must allow it (verified against kitty and
    // xterm: CSI ? 25 l hides the cursor visually).
    if view.scroll_offset == 0
        && term.cursor().visible
        && view.ime.as_ref().is_none_or(|ime| ime.preedit.is_empty())
        && term.modes.cursor_visible
        && (view.focused || cfg.cursor_style != CursorStyle::Hidden)
    {
        push_cursor(
            term,
            cfg,
            &mut scene,
            cw,
            ch,
            pad_x,
            pad_y,
            view.time_seconds,
            view.focused,
        );
    }

    // Pass 4b: terminal-received inline images (SIXEL/Kitty/iTerm2),
    // drawn above text. Rectangles are clipped to the content area.
    {
        let scroll = view.scroll_offset as isize;
        let content_x0 = pad_x;
        let content_y0 = pad_y;
        let content_x1 = pad_x + cols as f32 * cw;
        let content_y1 = pad_y + rows as f32 * ch;
        for rp in term.resolved_placements() {
            let row_idx = rp.line.0 + scroll;
            if row_idx < 0 || row_idx >= rows as isize {
                continue;
            }
            let (w, h) = match rp.size {
                koga_core::image::ImageSize::Cells { w, h } => (w as f32 * cw, h as f32 * ch),
                koga_core::image::ImageSize::Pixels { w, h } => (w as f32, h as f32),
                koga_core::image::ImageSize::Auto => {
                    (rp.image.width as f32, rp.image.height as f32)
                }
            };
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let x = content_x0 + rp.col as f32 * cw;
            let y = content_y0 + row_idx as f32 * ch;
            // Clip to the content area, adjusting UVs so the image
            // crops instead of squashing.
            let x0 = x.max(content_x0);
            let y0 = y.max(content_y0);
            let x1 = (x + w).min(content_x1);
            let y1 = (y + h).min(content_y1);
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let iw = rp.image.width as f32;
            let ih = rp.image.height as f32;
            let uv = [
                (x0 - x) / w * iw,
                (y0 - y) / h * ih,
                (x1 - x) / w * iw,
                (y1 - y) / h * ih,
            ];
            scene.images.push(PlacedImage {
                image: SceneImage {
                    id: rp.image.id,
                    width: rp.image.width,
                    height: rp.image.height,
                    rgba: rp.image.rgba.clone(),
                },
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
                opacity: 1.0,
                layer: ImageLayer::AboveText,
                uv,
            });
        }
    }

    // Pass 5: IME composition (preedit drawn at cursor, underlined).
    if view.scroll_offset == 0 {
        if let Some(ime) = &view.ime {
            if !ime.preedit.is_empty() {
                push_ime(term, fs, cfg, &mut scene, ime, cw, ch, pad_x, pad_y);
            }
        }
    }

    // Pass 6: search bar overlay (top z-order) at the bottom edge.
    if let Some(sv) = &view.search {
        push_search_bar(
            &mut scene, fs, cfg, sv, width_px, height_px, cw, ch, m.baseline, pad_x,
        );
    }

    scene
}

/// Draw the minimal search bar: a bottom-edge overlay with the query
/// on the left and the match counter on the right. Monochrome, one
/// cell of height plus a small margin, no decorative elements.
#[allow(clippy::too_many_arguments)]
fn push_search_bar(
    scene: &mut Scene,
    fs: &mut FontSystem,
    cfg: &RenderConfig,
    sv: &SearchView,
    width_px: u32,
    height_px: u32,
    cw: f32,
    ch: f32,
    baseline: f32,
    pad_x: f32,
) {
    let bar_h = ch + 4.0;
    let y0 = height_px as f32 - bar_h;
    if y0 < 0.0 {
        return;
    }
    let bg = cfg.background;
    let fg = cfg.foreground;
    let bar_bg = mix_rgb(bg, fg, 0.10);
    let border = mix_rgb(bg, fg, 0.28);
    let dim_fg = mix_rgb(bg, fg, 0.55);

    scene.items.push(RenderItem::OverlayRect {
        x: 0.0,
        y: y0,
        w: width_px as f32,
        h: bar_h,
        color: Rgba::from_rgb(bar_bg, 1.0),
    });
    scene.items.push(RenderItem::OverlayRect {
        x: 0.0,
        y: y0,
        w: width_px as f32,
        h: 1.0,
        color: Rgba::from_rgb(border, 1.0),
    });

    let text_y = y0 + (bar_h - ch) * 0.5;
    let pad = pad_x.max(cw * 0.5);

    // Match counter, right-aligned.
    let counter = if sv.query.is_empty() {
        String::new()
    } else if sv.total == 0 {
        "0/0".to_string()
    } else {
        let cur = sv.current.map(|i| i + 1).unwrap_or(0);
        format!("{}/{}{}", cur, sv.total, if sv.capped { "+" } else { "" })
    };
    let mut counter_w = 0.0;
    if !counter.is_empty() {
        if let Some((shaped, face)) = shape_ui_text(fs, &counter) {
            counter_w = shaped.iter().map(|g| g.x_advance).sum::<f32>() + cw;
            emit_ui_text(
                scene,
                fs,
                &shaped,
                face,
                &counter,
                width_px as f32 - pad - counter_w + cw * 0.5,
                text_y,
                Rgba::from_rgb(dim_fg, 1.0),
                counter_w,
                baseline,
                true,
            );
        }
    }

    // Query text, left-aligned, clipped before the counter.
    let query_text = format!(
        "/ {}{}",
        sv.query,
        if sv.case_insensitive { "  [aa]" } else { "" }
    );
    if let Some((shaped, face)) = shape_ui_text(fs, &query_text) {
        let max_w = (width_px as f32 - pad * 2.0 - counter_w - cw).max(cw);
        emit_ui_text(
            scene,
            fs,
            &shaped,
            face,
            &query_text,
            pad,
            text_y,
            Rgba::from_rgb(fg, 1.0),
            max_w,
            baseline,
            true,
        );
    }
}

/// Compute the placed quads for the configured background image.
/// Pure placement math over the already-decoded pixels.
fn place_background_image(
    scene: &mut Scene,
    cfg: &RenderConfig,
    img: &SceneImage,
    win_w: f32,
    win_h: f32,
) {
    let iw = img.width as f32;
    let ih = img.height as f32;
    if iw <= 0.0 || ih <= 0.0 || win_w <= 0.0 || win_h <= 0.0 {
        return;
    }
    let opacity = cfg.background_image_opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 {
        return;
    }
    let push = |scene: &mut Scene, x: f32, y: f32, w: f32, h: f32| {
        scene.images.push(PlacedImage {
            image: img.clone(),
            x,
            y,
            w,
            h,
            opacity,
            layer: ImageLayer::Background,
            uv: [0.0, 0.0, img.width as f32, img.height as f32],
        });
    };
    match cfg.background_image_scaling {
        ImageScaling::Stretch => push(scene, 0.0, 0.0, win_w, win_h),
        ImageScaling::Cover | ImageScaling::Contain => {
            let scale = if cfg.background_image_scaling == ImageScaling::Cover {
                (win_w / iw).max(win_h / ih)
            } else {
                (win_w / iw).min(win_h / ih)
            };
            let (w, h) = (iw * scale, ih * scale);
            let (x, y) = anchor_offset(cfg.background_image_position, win_w, win_h, w, h);
            push(scene, x, y, w, h);
        }
        ImageScaling::Center => {
            let (x, y) = anchor_offset(cfg.background_image_position, win_w, win_h, iw, ih);
            push(scene, x, y, iw, ih);
        }
        ImageScaling::Tile => {
            let mut y = 0.0;
            while y < win_h {
                let mut x = 0.0;
                while x < win_w {
                    push(scene, x, y, iw.min(win_w - x), ih.min(win_h - y));
                    x += iw;
                }
                y += ih;
            }
        }
    }
}

/// Top-left offset for an anchored image of size (w, h) in a window of
/// size (win_w, win_h).
fn anchor_offset(pos: ImagePosition, win_w: f32, win_h: f32, w: f32, h: f32) -> (f32, f32) {
    let x = match pos {
        ImagePosition::Left | ImagePosition::TopLeft | ImagePosition::BottomLeft => 0.0,
        ImagePosition::Right | ImagePosition::TopRight | ImagePosition::BottomRight => win_w - w,
        _ => (win_w - w) / 2.0,
    };
    let y = match pos {
        ImagePosition::Top | ImagePosition::TopLeft | ImagePosition::TopRight => 0.0,
        ImagePosition::Bottom | ImagePosition::BottomLeft | ImagePosition::BottomRight => win_h - h,
        _ => (win_h - h) / 2.0,
    };
    (x, y)
}

/// Scale an RGB color's channels by a factor (clamped).
fn scale_rgb(c: Rgb, f: f32) -> Rgb {
    let s = |v: u8| (v as f32 * f).clamp(0.0, 255.0) as u8;
    Rgb::new(s(c.r), s(c.g), s(c.b))
}

/// Linear mix of two RGB colors; t=0 gives a, t=1 gives b.
fn mix_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).clamp(0.0, 255.0) as u8;
    Rgb::new(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

/// Draw the minimal monochrome tab bar: bar background, one rect per
/// tab (active tab slightly lighter), 1px separators, and title text.
/// No buttons, badges, or decorations. Colors derive from the
/// configured background/foreground so the bar follows light and dark
/// configurations without dedicated options.
#[allow(clippy::too_many_arguments)]
fn push_tab_bar(
    scene: &mut Scene,
    fs: &mut FontSystem,
    cfg: &RenderConfig,
    bar: &TabBar,
    width_px: u32,
    cw: f32,
    ch: f32,
    baseline: f32,
) {
    let h = bar.height_px;
    if h <= 0.0 || bar.tabs.is_empty() {
        return;
    }
    let bg = cfg.background;
    let fg = cfg.foreground;
    let bar_bg = scale_rgb(bg, 0.82);
    let active_bg = mix_rgb(bg, fg, 0.14);
    let separator = mix_rgb(bg, fg, 0.18);
    let inactive_fg = mix_rgb(bg, fg, 0.55);

    scene.items.push(RenderItem::Rect {
        x: 0.0,
        y: 0.0,
        w: width_px as f32,
        h,
        color: Rgba::from_rgb(bar_bg, 1.0),
    });

    let pad = cw;
    let max_title_w = cw * 24.0;
    let mut x = 0.0f32;
    for (i, tab) in bar.tabs.iter().enumerate() {
        // Shape first to measure, then draw the rect, then the glyphs.
        let Some((shaped, base_face)) = shape_ui_text(fs, &tab.title) else {
            continue;
        };
        let title_w = shaped
            .iter()
            .map(|g| g.x_advance)
            .sum::<f32>()
            .min(max_title_w);
        let w = title_w + pad * 2.0;

        if i > 0 {
            scene.items.push(RenderItem::Rect {
                x: x.round(),
                y: (h * 0.2).round(),
                w: 1.0,
                h: (h * 0.6).round(),
                color: Rgba::from_rgb(separator, 1.0),
            });
        }
        if tab.active {
            scene.items.push(RenderItem::Rect {
                x: x.round(),
                y: 0.0,
                w: w.round(),
                h,
                color: Rgba::from_rgb(active_bg, 1.0),
            });
        }
        let color = Rgba::from_rgb(if tab.active { fg } else { inactive_fg }, 1.0);
        let text_y = (h - ch) * 0.5;
        emit_ui_text(
            scene,
            fs,
            &shaped,
            base_face,
            &tab.title,
            x + pad,
            text_y,
            color,
            max_title_w,
            baseline,
            false,
        );
        x += w;
    }
}

/// Shape one line of UI text with the primary face. Returns the shaped
/// glyphs and the base face id.
fn shape_ui_text(
    fs: &mut FontSystem,
    text: &str,
) -> Option<(Vec<koga_text::ShapedGlyph>, koga_text::FaceId)> {
    let first = text.chars().next().unwrap_or(' ');
    let face = fs.resolve_char(first, false, false)?;
    let shaped = fs.shape(face, text);
    Some((shaped, face))
}

/// Emit previously-shaped UI text glyphs at (`x`, `y_top`), clipped to
/// `max_width` pixels of advance. Fallback faces are resolved per
/// cluster, mirroring the terminal cell text path.
#[allow(clippy::too_many_arguments)]
fn emit_ui_text(
    scene: &mut Scene,
    fs: &mut FontSystem,
    shaped: &[koga_text::ShapedGlyph],
    base_face: koga_text::FaceId,
    text: &str,
    x: f32,
    y_top: f32,
    color: Rgba,
    max_width: f32,
    baseline: f32,
    overlay: bool,
) {
    let mut pen = x;
    for sg in shaped {
        if pen - x + sg.x_advance > max_width {
            break;
        }
        let cluster = sg.cluster as usize;
        let ch_first = text
            .get(cluster..)
            .and_then(|t| t.chars().next())
            .unwrap_or(' ');
        let face_id = fs.resolve_char(ch_first, false, false).unwrap_or(base_face);
        let Some(cached) = fs.rasterize(face_id, sg.glyph_id) else {
            pen += sg.x_advance;
            continue;
        };
        if cached.page != u32::MAX && cached.width > 0 && cached.height > 0 {
            let (u0, v0, u1, v1) = cached.uv_rect();
            let gx = (pen + sg.x_offset + cached.bearing_x).round();
            let baseline_y = y_top + baseline;
            let gy = (baseline_y - (cached.bearing_y + cached.height as f32) - sg.y_offset).round();
            let (w, h) = (cached.width as f32, cached.height as f32);
            if overlay {
                scene.items.push(RenderItem::OverlayGlyph {
                    page: cached.page,
                    u0,
                    v0,
                    u1,
                    v1,
                    x: gx,
                    y: gy,
                    w,
                    h,
                    color,
                });
            } else {
                scene.items.push(RenderItem::Glyph {
                    page: cached.page,
                    u0,
                    v0,
                    u1,
                    v1,
                    x: gx,
                    y: gy,
                    w,
                    h,
                    color,
                });
            }
        }
        pen += sg.x_advance;
    }
}

/// Resolve the foreground color for one cell, mirroring the run-path
/// logic (inverse swap, selection foreground override, dim, bold uses
/// bright colors). Used by the procedural box-drawing path.
#[allow(clippy::too_many_arguments)]
fn cell_fg_color(
    cell: &koga_core::cell::Cell,
    inverse: bool,
    dim: bool,
    bold: bool,
    cfg: &RenderConfig,
    term: &Terminal,
    sel: Option<(koga_core::grid::Point, koga_core::grid::Point)>,
    line: Line,
    col: usize,
) -> Rgba {
    let mut fg_color = if inverse { cell.bg } else { cell.fg };
    if let Some((start, end)) = sel {
        let p = koga_core::grid::Point::new(line, col);
        if p >= start && p <= end {
            if let Some(sf) = cfg.selection_foreground {
                fg_color = Color::Spec(sf);
            }
        }
    }
    let mut color = resolve_color(fg_color, cfg, term, true);
    if dim {
        color = color.with_alpha(color.a * cfg.dim_opacity);
    }
    if bold && cfg.bold_uses_bright_colors {
        if let Color::Named(n) = fg_color {
            if n < 8 {
                color = resolve_color(Color::Named(n + 8), cfg, term, true);
            }
        }
    }
    color
}

/// Emit glyph quads for one row. Cells are grouped into runs of
/// identical style; each run is shaped once. Glyph positions snap to
/// cell boundaries so fallback fonts cannot break grid alignment;
/// multi-cell ligatures draw once and consume the covered cells.
#[allow(clippy::too_many_arguments)]
fn build_row_glyphs(
    term: &Terminal,
    fs: &mut FontSystem,
    cfg: &RenderConfig,
    scene: &mut Scene,
    line: Line,
    _row_idx: usize,
    y: f32,
    cw: f32,
    ch: f32,
    pad_x: f32,
    sel: Option<(koga_core::grid::Point, koga_core::grid::Point)>,
) {
    let grid = term.grid();
    let Some(row) = grid.line(line) else {
        return;
    };
    let cols = term.cols();
    let m = fs.metrics();
    let baseline = m.baseline;

    let mut col = 0usize;
    while col < cols {
        let cell = row.cell(col);
        if cell.is_wide_spacer() || cell.c == ' ' || cell.flags.contains(Flags::HIDDEN) {
            col += 1;
            continue;
        }
        // Color emoji fast path: a color-bitmap glyph is drawn directly
        // from the color atlas and breaks the monochrome run. The whole
        // grapheme cluster is shaped so emoji sequences (modifiers,
        // ZWJ, flags, keycaps) render as one combined glyph.
        {
            let cluster = row.cluster_at(col);
            let has_vs16 = cluster.contains(&'\u{FE0F}');
            let box_w = if cell.is_wide_char() { cw * 2.0 } else { cw };
            if let Some(cg) = fs.color_glyph_cluster(&cluster, box_w, ch, has_vs16) {
                let p = cg.placement;
                scene.items.push(RenderItem::ColorGlyph {
                    page: p.page,
                    u0: (p.x + 1) as f32,
                    v0: (p.y + 1) as f32,
                    u1: (p.x + 1 + p.w) as f32,
                    v1: (p.y + 1 + p.h) as f32,
                    x: (pad_x + col as f32 * cw + cg.offset_x).round(),
                    y: (y + cg.offset_y).round(),
                    w: cg.w,
                    h: cg.h,
                });
                col += if cell.is_wide_char() { 2 } else { 1 };
                continue;
            }
        }
        // Procedural box drawing / block elements: exact pixel geometry
        // on the snapped cell grid (see boxes.rs). Font rendering of
        // these glyphs is unhinted in koga and comes out dim and
        // blurred compared to reference terminals.
        if boxes::is_procedural(cell.c) && row.cluster_at(col).len() == 1 {
            let span = if cell.is_wide_char() { 2usize } else { 1usize };
            let x0 = (pad_x + col as f32 * cw).round() as i32;
            let x1 = (pad_x + (col + span) as f32 * cw).round() as i32;
            let y0 = y.round() as i32;
            let y1 = (y + ch).round() as i32;
            let bold = cell.flags.contains(Flags::BOLD);
            let dim = cell.flags.contains(Flags::DIM);
            let inverse = cell.flags.contains(Flags::INVERSE) || term.modes.reverse_video;
            let color = cell_fg_color(cell, inverse, dim, bold, cfg, term, sel, line, col);
            if boxes::procedural_cell(cell.c, x0, y0, x1 - x0, y1 - y0, color, &mut scene.items) {
                col += span;
                continue;
            }
        }
        // Determine style key for run grouping.
        let bold = cell.flags.contains(Flags::BOLD);
        let italic = cell.flags.contains(Flags::ITALIC);
        let dim = cell.flags.contains(Flags::DIM);
        let inverse = cell.flags.contains(Flags::INVERSE) || term.modes.reverse_video;

        // Collect the run: consecutive cells with same style.
        let Some(base_face) = fs.resolve_char(cell.c, bold, italic) else {
            col += 1;
            continue;
        };
        let run_start = col;
        let mut run_end = col + 1;
        while run_end < cols {
            let c = row.cell(run_end);
            if c.is_wide_spacer() {
                run_end += 1;
                continue;
            }
            // Emoji-presentation cells are drawn via the color path by
            // the outer loop; end the mono run here.
            if koga_text::is_emoji_presentation(c.c)
                || row.cluster_at(run_end).contains(&'\u{FE0F}')
                || boxes::is_procedural(c.c)
            {
                break;
            }
            let same = c.flags.contains(Flags::BOLD) == bold
                && c.flags.contains(Flags::ITALIC) == italic
                && c.flags.contains(Flags::DIM) == dim
                && (c.flags.contains(Flags::INVERSE) || term.modes.reverse_video) == inverse
                && c.fg == cell.fg;
            if !same
                || c.c == ' '
                || c.flags.contains(Flags::HIDDEN)
                || (inverse && c.bg != cell.bg)
                || fs.resolve_char(c.c, bold, italic) != Some(base_face)
            {
                break;
            }
            run_end += 1;
        }

        // Build run text + byte-offset→col map.
        let mut text = String::new();
        let mut byte_to_col: Vec<(usize, usize)> = Vec::new(); // (byte_off, col)
        let mut c2 = run_start;
        while c2 < run_end {
            let c = row.cell(c2);
            if c.is_wide_spacer() {
                c2 += 1;
                continue;
            }
            byte_to_col.push((text.len(), c2));
            for ch2 in row.cluster_at(c2) {
                text.push(ch2);
            }
            c2 += if c.is_wide_char() { 2 } else { 1 };
        }
        if text.is_empty() {
            col = run_end;
            continue;
        }

        // Resolve a face per cluster and split the run into
        // face-homogeneous sub-runs. Glyph IDs are font-specific, so
        // each sub-run must be shaped with the same face it is
        // rasterized with: shaping a mixed-script run with one face
        // and rasterizing its glyph IDs with another renders .notdef
        // boxes (found by screenshot diff — "AB中C" rendered 中 as a
        // box because DejaVu shaped it as glyph 0 and WenQuanYi's
        // glyph 0 was then drawn). Run collection also stops at face
        // changes; keeping the sub-run loop makes that invariant
        // explicit and preserves ligatures within each face.
        struct Cluster {
            off: usize,
            len: usize,
            face: koga_text::FaceId,
        }
        let mut clusters: Vec<Cluster> = Vec::with_capacity(byte_to_col.len());
        for (idx, (off, _)) in byte_to_col.iter().enumerate() {
            let next_off = byte_to_col
                .get(idx + 1)
                .map(|(o, _)| *o)
                .unwrap_or(text.len());
            let ch_first = text[*off..next_off].chars().next().unwrap_or(' ');
            let Some(face) = fs.resolve_char(ch_first, bold, italic) else {
                continue;
            };
            clusters.push(Cluster {
                off: *off,
                len: next_off - *off,
                face,
            });
        }
        if clusters.is_empty() {
            col = run_end;
            continue;
        }

        // Foreground color for the run.
        let mut fg_color = cell.fg;
        let mut bg_color = cell.bg;
        if inverse {
            std::mem::swap(&mut fg_color, &mut bg_color);
        }
        // Selection foreground override.
        if let Some((start, end)) = sel {
            let p = koga_core::grid::Point::new(line, run_start);
            if p >= start && p <= end {
                if let Some(sf) = cfg.selection_foreground {
                    fg_color = Color::Spec(sf);
                }
            }
        }
        let mut color = resolve_color(fg_color, cfg, term, true);
        if dim {
            color = color.with_alpha(color.a * cfg.dim_opacity);
        }
        if bold && cfg.bold_uses_bright_colors {
            if let Color::Named(n) = fg_color {
                if n < 8 {
                    color = resolve_color(Color::Named(n + 8), cfg, term, true);
                }
            }
        }

        // Emit glyphs sub-run by sub-run (consecutive clusters sharing
        // a face), so shaping and rasterization always use the same
        // font. Ligatures still form within a sub-run.
        let mut consumed_until_col = run_start;
        let mut i = 0;
        while i < clusters.len() {
            let face = clusters[i].face;
            let sub_start = i;
            while i < clusters.len() && clusters[i].face == face {
                i += 1;
            }
            let sub_end = i; // exclusive
            let byte_start = clusters[sub_start].off;
            let byte_end = clusters[sub_end - 1].off + clusters[sub_end - 1].len;
            let shaped = fs.shape_cached(face, &text[byte_start..byte_end]);

            for (gi, sg) in shaped.iter().enumerate() {
                let cluster = byte_start + sg.cluster as usize;
                // Find the cell for this cluster.
                let cell_col = byte_to_col
                    .iter()
                    .rev()
                    .find(|(off, _)| *off <= cluster)
                    .map(|(_, c)| *c)
                    .unwrap_or(run_start);
                if cell_col < consumed_until_col {
                    continue; // covered by a previous ligature glyph
                }
                // Next cluster boundary = end of this glyph's source
                // text (within the sub-run).
                let next_cluster = shaped
                    .get(gi + 1)
                    .map(|n| byte_start + n.cluster as usize)
                    .unwrap_or(byte_end);
                let glyph_text_end_col = byte_to_col
                    .iter()
                    .rev()
                    .find(|(off, _)| *off < next_cluster)
                    .map(|(_, c)| *c)
                    .unwrap_or(cell_col);

                let Some(cached) = fs.rasterize(face, sg.glyph_id) else {
                    continue;
                };
                if cached.width == 0 || cached.height == 0 {
                    consumed_until_col = glyph_text_end_col.max(cell_col + 1);
                    continue;
                }
                emit_glyph(
                    scene,
                    &cached,
                    sg,
                    cell_col,
                    glyph_text_end_col,
                    x_of(cell_col, pad_x, cw),
                    y,
                    baseline,
                    cw,
                    color,
                );
                consumed_until_col = glyph_text_end_col.max(cell_col + 1);
            }
        }
        col = run_end.max(consumed_until_col);
    }
}

fn x_of(col: usize, pad_x: f32, cw: f32) -> f32 {
    pad_x + col as f32 * cw
}

/// Cell rectangle snapped to whole pixels. Edges are rounded (not the
/// origin plus a rounded size) so adjacent cells share exact
/// boundaries — no seams or overlaps even with fractional cell metrics
/// or MSAA — and glyph quads sampled from the atlas with LINEAR
/// filtering stay crisp instead of being bilinearly resampled at
/// fractional offsets (which softened every glyph: coverage peaks never
/// reached full intensity and ink spread into neighboring pixels; found
/// by screenshot diff against kitty, which draws at integer positions).
fn snap_cell(
    pad_x: f32,
    pad_y: f32,
    col: usize,
    row: usize,
    span: usize,
    cw: f32,
    ch: f32,
) -> (f32, f32, f32, f32) {
    let x0 = (pad_x + col as f32 * cw).round();
    let x1 = (pad_x + (col + span) as f32 * cw).round();
    let y0 = (pad_y + row as f32 * ch).round();
    let y1 = (pad_y + (row + 1) as f32 * ch).round();
    (x0, y0, x1 - x0, y1 - y0)
}

/// Emit one glyph quad. Position: cell-snapped x + shaping offset +
/// bearing; y from baseline and fontdue's ymin semantics (ymin is the
/// bitmap bottom relative to baseline, positive up).
#[allow(clippy::too_many_arguments)]
fn emit_glyph(
    scene: &mut Scene,
    cached: &CachedGlyph,
    sg: &koga_text::ShapedGlyph,
    _cell_col: usize,
    end_col: usize,
    cell_x: f32,
    cell_y: f32,
    baseline: f32,
    cw: f32,
    color: Rgba,
) {
    let (u0, v0, u1, v1) = cached.uv_rect();
    // Horizontal: snap to the cell, apply shaping offset and bearing.
    // The quad origin is rounded to whole pixels: at fractional origins
    // the backends' LINEAR atlas sampling bilinearly resamples the
    // glyph, softening every glyph (coverage peaks never reach full
    // intensity). Verified by screenshot diff against kitty.
    let x = (cell_x + sg.x_offset + cached.bearing_x).round();
    // Vertical: fontdue ymin = distance from baseline to bitmap bottom
    // (positive up). Bitmap top in screen coords (y down):
    //   top = baseline_y - (ymin + height)
    let baseline_y = cell_y + baseline;
    let y = (baseline_y - (cached.bearing_y + cached.height as f32) - sg.y_offset).round();
    // Width: glyph bitmap width; for multi-cell ligatures the bitmap
    // already spans the full ligature, so no scaling is needed.
    let w = cached.width as f32;
    let h = cached.height as f32;
    let _ = (end_col, cw);
    if cached.page == u32::MAX {
        return;
    }
    scene.items.push(RenderItem::Glyph {
        page: cached.page,
        u0,
        v0,
        u1,
        v1,
        x,
        y,
        w,
        h,
        color,
    });
}

/// Push underline decoration rects for a style.
fn push_underline(
    scene: &mut Scene,
    style: UnderlineStyle,
    x: f32,
    y: f32,
    w: f32,
    ch: f32,
    color: Rgba,
) {
    // `ch` here is the snapped cell height; round derived offsets so
    // decoration rects land on whole pixels.
    let thickness = (ch * 0.06).round().max(1.0);
    let uy = y + (ch * 0.92).round();
    match style {
        UnderlineStyle::None => {}
        UnderlineStyle::Single => {
            scene.items.push(RenderItem::Rect {
                x,
                y: uy,
                w,
                h: thickness,
                color,
            });
        }
        UnderlineStyle::Double => {
            scene.items.push(RenderItem::Rect {
                x,
                y: uy - thickness * 2.0,
                w,
                h: thickness,
                color,
            });
            scene.items.push(RenderItem::Rect {
                x,
                y: uy,
                w,
                h: thickness,
                color,
            });
        }
        UnderlineStyle::Dashed => {
            let dash = (w / 4.0).round().max(1.0);
            let mut cx = x;
            while cx < x + w {
                let dw = dash.min(x + w - cx);
                scene.items.push(RenderItem::Rect {
                    x: cx,
                    y: uy,
                    w: (dw * 0.6).round().max(1.0),
                    h: thickness,
                    color,
                });
                cx += dash;
            }
        }
        UnderlineStyle::Dotted => {
            let dot = (thickness * 1.5).round().max(1.0);
            let step = (dot * 2.5).round().max(1.0);
            let mut cx = x;
            while cx < x + w {
                scene.items.push(RenderItem::Rect {
                    x: cx,
                    y: uy,
                    w: dot.min(x + w - cx),
                    h: thickness,
                    color,
                });
                cx += step;
            }
        }
        UnderlineStyle::Curly => {
            // Approximate a wave with short alternating rects.
            let seg = (w / 8.0).round().max(2.0);
            let amp = (thickness * 1.5).round().max(1.0);
            let mut cx = x;
            let mut up = true;
            while cx < x + w {
                let sw = seg.min(x + w - cx);
                let oy = if up { -amp } else { (amp * 0.5).round() };
                scene.items.push(RenderItem::Rect {
                    x: cx,
                    y: uy + oy,
                    w: sw,
                    h: thickness,
                    color,
                });
                cx += sw;
                up = !up;
            }
        }
    }
}

/// Push the cursor rendering.
#[allow(clippy::too_many_arguments)]
fn push_cursor(
    term: &Terminal,
    cfg: &RenderConfig,
    scene: &mut Scene,
    cw: f32,
    ch: f32,
    pad_x: f32,
    pad_y: f32,
    time_seconds: f32,
    focused: bool,
) {
    let cursor = term.cursor();
    let style = if focused {
        cursor.style
    } else {
        // Unfocused: hollow block.
        CursorStyle::Block
    };
    // Blink: visible during the first half of each interval.
    if cfg.cursor_blinking && style.blinking() {
        let phase = (time_seconds * 2.0) % 2.0;
        if phase >= 1.0 {
            return;
        }
    }
    let col = cursor.point.col;
    let row = cursor.point.line.0.max(0) as usize;
    if row >= term.rows() || col >= term.cols() {
        return;
    }
    // Wide char under cursor occupies two cells.
    let span = {
        let row_ref = term.grid().screen_line(Line(row as isize));
        if row_ref.cell(col).is_wide_char() {
            2
        } else {
            1
        }
    };
    let (x, y, w, h) = snap_cell(pad_x, pad_y, col, row, span, cw, ch);
    let color = Rgba::from_rgb(term.colors.cursor(), 1.0);
    match style.shape() {
        CursorStyle::Block | CursorStyle::BlinkingBlock => {
            if focused {
                scene.items.push(RenderItem::Rect { x, y, w, h, color });
            } else {
                // Hollow: outline only.
                let t = 2.0;
                scene.items.push(RenderItem::Rect {
                    x,
                    y,
                    w,
                    h: t,
                    color,
                });
                scene.items.push(RenderItem::Rect {
                    x,
                    y: y + h - t,
                    w,
                    h: t,
                    color,
                });
                scene.items.push(RenderItem::Rect {
                    x,
                    y,
                    w: t,
                    h,
                    color,
                });
                scene.items.push(RenderItem::Rect {
                    x: x + w - t,
                    y,
                    w: t,
                    h,
                    color,
                });
            }
        }
        CursorStyle::Underline | CursorStyle::BlinkingUnderline => {
            scene.items.push(RenderItem::Rect {
                x,
                y: y + h - 2.0,
                w,
                h: 2.0,
                color,
            });
        }
        CursorStyle::Beam | CursorStyle::BlinkingBeam => {
            scene.items.push(RenderItem::Rect {
                x,
                y,
                w: 2.0,
                h,
                color,
            });
        }
        CursorStyle::Hidden => {}
    }
}

/// Push IME preedit text at the cursor position with an underline.
#[allow(clippy::too_many_arguments)]
fn push_ime(
    term: &Terminal,
    fs: &mut FontSystem,
    cfg: &RenderConfig,
    scene: &mut Scene,
    ime: &ImeComposition,
    cw: f32,
    ch: f32,
    pad_x: f32,
    pad_y: f32,
) {
    let cursor = term.cursor();
    let col = cursor.point.col;
    let row = cursor.point.line.0.max(0) as usize;
    if row >= term.rows() {
        return;
    }
    let x0 = pad_x + col as f32 * cw;
    let y = pad_y + row as f32 * ch;
    let m = fs.metrics();
    let color = Rgba::from_rgb(cfg.foreground, 1.0);

    // Background band behind the composition.
    let policy = term.width_policy();
    let width = ime
        .preedit
        .chars()
        .map(|c| policy.char_width(c))
        .sum::<usize>() as f32
        * cw;
    scene.items.push(RenderItem::OverlayRect {
        x: x0,
        y,
        w: width.max(cw),
        h: ch,
        color: Rgba::from_rgb(cfg.background, 1.0),
    });

    // Draw preedit glyphs cell by cell (composition is transient; cell
    // snapping keeps it simple and aligned).
    let mut cx = x0;
    for c in ime.preedit.chars() {
        let advance = policy.char_width(c) as f32 * cw;
        let Some(face) = fs.resolve_char(c, false, false) else {
            cx += advance;
            continue;
        };
        let gid = fs.face_glyph(face, c);
        if let Some(cached) = fs.rasterize(face, gid) {
            if cached.width > 0 && cached.height > 0 && cached.page != u32::MAX {
                let (u0, v0, u1, v1) = cached.uv_rect();
                let gx = (cx + cached.bearing_x).round();
                let gy = (y + m.baseline - (cached.bearing_y + cached.height as f32)).round();
                scene.items.push(RenderItem::OverlayGlyph {
                    page: cached.page,
                    u0,
                    v0,
                    u1,
                    v1,
                    x: gx,
                    y: gy,
                    w: cached.width as f32,
                    h: cached.height as f32,
                    color,
                });
            }
        }
        cx += advance;
    }
    // Underline the whole composition.
    scene.items.push(RenderItem::OverlayRect {
        x: x0,
        y: y + ch - 2.0,
        w: width.max(cw),
        h: 1.5,
        color,
    });
    if let Some(caret) = ime.caret_column(policy) {
        scene.items.push(RenderItem::OverlayRect {
            x: x0 + caret as f32 * cw,
            y,
            w: 2.0,
            h: ch,
            color,
        });
    }
}

/// Floats per rect vertex: x, y, r, g, b, a.
pub const RECT_VERTEX_FLOATS: usize = 6;
/// Floats per glyph vertex: x, y, u, v, r, g, b, a.
pub const GLYPH_VERTEX_FLOATS: usize = 8;

/// Push a solid-color quad as 6 vertices (2 triangles) into `out`.
///
/// Shared by all renderer backends so that geometry is identical between
/// OpenGL and Metal. Coordinates are top-left-origin pixels.
pub fn push_rect_verts(out: &mut Vec<f32>, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
    let (r, g, b, a) = (c.r, c.g, c.b, c.a);
    let x1 = x + w;
    let y1 = y + h;
    let verts = [(x, y), (x1, y), (x, y1), (x, y1), (x1, y), (x1, y1)];
    for (vx, vy) in verts {
        out.extend_from_slice(&[vx, vy, r, g, b, a]);
    }
}

/// Push a textured glyph quad as 6 vertices (2 triangles) into `out`.
///
/// `u0/v0/u1/v1` are atlas-space pixel coordinates. Shared by all renderer
/// backends; see [`push_rect_verts`].
#[allow(clippy::too_many_arguments)]
pub fn push_glyph_verts(
    out: &mut Vec<f32>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    c: Rgba,
) {
    let (r, g, b, a) = (c.r, c.g, c.b, c.a);
    let x1 = x + w;
    let y1 = y + h;
    let verts = [
        (x, y, u0, v0),
        (x1, y, u1, v0),
        (x, y1, u0, v1),
        (x, y1, u0, v1),
        (x1, y, u1, v0),
        (x1, y1, u1, v1),
    ];
    for (vx, vy, tu, tv) in verts {
        out.extend_from_slice(&[vx, vy, tu, tv, r, g, b, a]);
    }
}

pub mod boxes;
#[cfg(test)]
pub mod raster;

#[cfg(test)]
mod tests;
