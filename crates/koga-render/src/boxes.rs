//! Procedural rendering for box-drawing characters (solid lines of
//! U+2500–257F) and block elements (U+2580–259F).
//!
//! Why procedural: koga rasterizes font glyphs unhinted (fontdue),
//! which renders one-pixel box lines at ~80% intensity and blurs the
//! shade dither patterns — visibly dimmer and softer than reference
//! terminals (kitty hints via freetype; wezterm, foot and contour draw
//! these procedurally). Drawing them on the integer cell grid
//! guarantees full-intensity lines that connect seamlessly across cell
//! boundaries and exact shade patterns. Found by screenshot diff
//! against kitty (Phase VII).
//!
//! Covered: light/heavy single lines and corners/tees/cross, half
//! lines, double lines and double corners, all block elements and
//! shades. Not covered (fall back to font rendering): dashed lines,
//! arcs, diagonals, mixed single/double lines, mixed-thickness half
//! lines, and double tees/cross.

use crate::{RenderItem, Rgba};

/// Cell geometry in whole pixels (the scene builder snaps cells to
/// integer boundaries before calling this).
struct Ctx {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

fn rect(out: &mut Vec<RenderItem>, x: i32, y: i32, w: i32, h: i32, color: Rgba) {
    if w <= 0 || h <= 0 {
        return;
    }
    out.push(RenderItem::Rect {
        x: x as f32,
        y: y as f32,
        w: w as f32,
        h: h as f32,
        color,
    });
}

/// True when `c` is drawn procedurally. Must stay in sync with
/// `procedural_cell`'s match.
pub fn is_procedural(c: char) -> bool {
    matches!(
        c,
        // light single lines
        '\u{2500}' | '\u{2501}' | '\u{2502}' | '\u{2503}' | '\u{250C}' | '\u{250F}'
        | '\u{2510}' | '\u{2513}' | '\u{2514}' | '\u{2517}' | '\u{2518}' | '\u{251B}'
        | '\u{251C}' | '\u{2523}' | '\u{2524}' | '\u{252B}' | '\u{252C}' | '\u{2533}'
        | '\u{2534}' | '\u{253B}' | '\u{253C}' | '\u{254B}'
        // double lines and corners
        | '\u{2550}' | '\u{2551}' | '\u{2554}' | '\u{2557}' | '\u{255A}' | '\u{255D}'
        // half lines (uniform thickness)
        | '\u{2574}'..='\u{257B}'
        // all block elements and shades
        | '\u{2580}'..='\u{259F}'
    )
}

/// Draw single-style arms. `t` = stroke thickness; arms are (up, down,
/// left, right). A center square fills the junction; arms extend to the
/// exact cell edges so adjacent cells connect seamlessly.
#[allow(clippy::too_many_arguments)]
fn single_arms(
    ctx: &Ctx,
    t: i32,
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    color: Rgba,
    out: &mut Vec<RenderItem>,
) {
    let cx0 = ctx.x + (ctx.w - t) / 2;
    let cy0 = ctx.y + (ctx.h - t) / 2;
    rect(out, cx0, cy0, t, t, color);
    if right {
        rect(out, cx0 + t, cy0, ctx.x + ctx.w - (cx0 + t), t, color);
    }
    if left {
        rect(out, ctx.x, cy0, cx0 - ctx.x, t, color);
    }
    if down {
        rect(out, cx0, cy0 + t, t, ctx.y + ctx.h - (cy0 + t), color);
    }
    if up {
        rect(out, cx0, ctx.y, t, cy0 - ctx.y, color);
    }
}

/// Full-width double horizontal line (═).
fn double_h(ctx: &Ctx, t: i32, color: Rgba, out: &mut Vec<RenderItem>) {
    let by = ctx.y + (ctx.h - 3 * t) / 2;
    rect(out, ctx.x, by, ctx.w, t, color);
    rect(out, ctx.x, by + 2 * t, ctx.w, t, color);
}

/// Full-height double vertical line (║).
fn double_v(ctx: &Ctx, t: i32, color: Rgba, out: &mut Vec<RenderItem>) {
    let bx = ctx.x + (ctx.w - 3 * t) / 2;
    rect(out, bx, ctx.y, t, ctx.h, color);
    rect(out, bx + 2 * t, ctx.y, t, ctx.h, color);
}

/// Double corner. `right`/`down` select the corner: (true, true) = ╔,
/// (false, true) = ╗, (true, false) = ╚, (false, false) = ╝. Outer
/// strokes run to the cell edges; inner strokes stop at the band,
/// producing the classic mitered inner corner.
fn double_corner(
    ctx: &Ctx,
    t: i32,
    right: bool,
    down: bool,
    color: Rgba,
    out: &mut Vec<RenderItem>,
) {
    let bx = ctx.x + (ctx.w - 3 * t) / 2;
    let by = ctx.y + (ctx.h - 3 * t) / 2;
    let x_end = ctx.x + ctx.w;
    let y_end = ctx.y + ctx.h;
    // Horizontal strokes (top = outer when down, bottom = outer when up).
    let (h_outer_y, h_inner_y) = if down { (by, by + 2 * t) } else { (by + 2 * t, by) };
    // Vertical strokes (left = outer when right, right = outer when left).
    let (v_outer_x, v_inner_x) = if right { (bx, bx + 2 * t) } else { (bx + 2 * t, bx) };
    // Outer horizontal: from the vertical band's outer edge to the arm edge.
    let (hx0, hx1) = if right { (v_outer_x, x_end) } else { (ctx.x, v_outer_x + 3 * t) };
    rect(out, hx0, h_outer_y, hx1 - hx0, t, color);
    // Outer vertical: from the horizontal band's outer edge to the arm edge.
    let (vy0, vy1) = if down { (h_outer_y, y_end) } else { (ctx.y, h_outer_y + 3 * t) };
    rect(out, v_outer_x, vy0, t, vy1 - vy0, color);
    // Inner horizontal: starts past the vertical band.
    let (ix0, ix1) = if right { (bx + 3 * t, x_end) } else { (ctx.x, bx) };
    rect(out, ix0, h_inner_y, ix1 - ix0, t, color);
    // Inner vertical: starts past the horizontal band.
    let (iy0, iy1) = if down { (by + 3 * t, y_end) } else { (ctx.y, by) };
    rect(out, v_inner_x, iy0, t, iy1 - iy0, color);
}

/// Shade dither (░ 25%, ▒ 50%, ▓ 75%) with the pattern phase locked to
/// absolute pixel coordinates so it stays seamless across cell
/// boundaries regardless of cell size. Emits run-merged rects per pixel
/// row.
fn shade(ctx: &Ctx, kind: u8, color: Rgba, out: &mut Vec<RenderItem>) {
    for yy in ctx.y..ctx.y + ctx.h {
        let mut run: Option<i32> = None;
        for xx in ctx.x..ctx.x + ctx.w {
            let on = match kind {
                0 => xx.rem_euclid(2) == 0 && yy.rem_euclid(2) == 0,
                1 => (xx + yy).rem_euclid(2) == 0,
                _ => !(xx.rem_euclid(2) == 0 && yy.rem_euclid(2) == 0),
            };
            match (on, run) {
                (true, None) => run = Some(xx),
                (false, Some(x0)) => {
                    rect(out, x0, yy, xx - x0, 1, color);
                    run = None;
                }
                _ => {}
            }
        }
        if let Some(x0) = run {
            rect(out, x0, yy, ctx.x + ctx.w - x0, 1, color);
        }
    }
}

/// Draw the cell procedurally. Returns false when `c` is not covered
/// (caller falls back to font rendering). `x`, `y`, `w`, `h` must be
/// whole pixels.
pub fn procedural_cell(
    c: char,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: Rgba,
    out: &mut Vec<RenderItem>,
) -> bool {
    if w <= 0 || h <= 0 {
        return false;
    }
    let ctx = Ctx { x, y, w, h };
    let t = (w.min(h) / 8).max(1); // light stroke thickness
    let th = t * 2; // heavy stroke thickness
    match c {
        // ---- light single lines ----
        '\u{2500}' => single_arms(&ctx, t, false, false, true, true, color, out), // ─
        '\u{2502}' => single_arms(&ctx, t, true, true, false, false, color, out), // │
        '\u{250C}' => single_arms(&ctx, t, false, true, false, true, color, out), // ┌
        '\u{2510}' => single_arms(&ctx, t, false, true, true, false, color, out), // ┐
        '\u{2514}' => single_arms(&ctx, t, true, false, false, true, color, out), // └
        '\u{2518}' => single_arms(&ctx, t, true, false, true, false, color, out), // ┘
        '\u{251C}' => single_arms(&ctx, t, true, true, false, true, color, out),  // ├
        '\u{2524}' => single_arms(&ctx, t, true, true, true, false, color, out),  // ┤
        '\u{252C}' => single_arms(&ctx, t, false, true, true, true, color, out),  // ┬
        '\u{2534}' => single_arms(&ctx, t, true, false, true, true, color, out),  // ┴
        '\u{253C}' => single_arms(&ctx, t, true, true, true, true, color, out),   // ┼
        // ---- heavy single lines ----
        '\u{2501}' => single_arms(&ctx, th, false, false, true, true, color, out), // ━
        '\u{2503}' => single_arms(&ctx, th, true, true, false, false, color, out), // ┃
        '\u{250F}' => single_arms(&ctx, th, false, true, false, true, color, out), // ┏
        '\u{2513}' => single_arms(&ctx, th, false, true, true, false, color, out), // ┓
        '\u{2517}' => single_arms(&ctx, th, true, false, false, true, color, out), // ┗
        '\u{251B}' => single_arms(&ctx, th, true, false, true, false, color, out), // ┛
        '\u{2523}' => single_arms(&ctx, th, true, true, false, true, color, out),  // ┣
        '\u{252B}' => single_arms(&ctx, th, true, true, true, false, color, out),  // ┫
        '\u{2533}' => single_arms(&ctx, th, false, true, true, true, color, out),  // ┳
        '\u{253B}' => single_arms(&ctx, th, true, false, true, true, color, out),  // ┻
        '\u{254B}' => single_arms(&ctx, th, true, true, true, true, color, out),   // ╋
        // ---- half lines (uniform thickness) ----
        '\u{2574}' => single_arms(&ctx, t, false, false, true, false, color, out), // ╴
        '\u{2575}' => single_arms(&ctx, t, true, false, false, false, color, out), // ╵
        '\u{2576}' => single_arms(&ctx, t, false, false, false, true, color, out), // ╶
        '\u{2577}' => single_arms(&ctx, t, false, true, false, false, color, out), // ╷
        '\u{2578}' => single_arms(&ctx, th, false, false, true, false, color, out), // ╸
        '\u{2579}' => single_arms(&ctx, th, true, false, false, false, color, out), // ╹
        '\u{257A}' => single_arms(&ctx, th, false, false, false, true, color, out), // ╺
        '\u{257B}' => single_arms(&ctx, th, false, true, false, false, color, out), // ╻
        // ---- double lines and corners ----
        '\u{2550}' => double_h(&ctx, t, color, out),                               // ═
        '\u{2551}' => double_v(&ctx, t, color, out),                               // ║
        '\u{2554}' => double_corner(&ctx, t, true, true, color, out),              // ╔
        '\u{2557}' => double_corner(&ctx, t, false, true, color, out),             // ╗
        '\u{255A}' => double_corner(&ctx, t, true, false, color, out),             // ╚
        '\u{255D}' => double_corner(&ctx, t, false, false, color, out),            // ╝
        // ---- block elements ----
        '\u{2580}' => rect(out, x, y, w, (h + 1) / 2, color),                      // ▀ upper half
        '\u{2584}' => rect(out, x, y + h / 2, w, h - h / 2, color),                // ▄ lower half
        '\u{2588}' => rect(out, x, y, w, h, color),                                // █ full
        '\u{258C}' => rect(out, x, y, (w + 1) / 2, h, color),                      // ▌ left half
        '\u{2590}' => rect(out, x + w / 2, y, w - w / 2, h, color),                // ▐ right half
        '\u{2581}'..='\u{2587}' => {
            // ▁▂▃▄▅▆▇ lower n/8 blocks (n = 1..=7)
            let n = c as i32 - 0x2580;
            let hh = (h * n + 4) / 8;
            rect(out, x, y + h - hh, w, hh, color);
        }
        '\u{2594}' => {
            let hh = (h + 4) / 8;
            rect(out, x, y, w, hh, color); // ▔ upper one eighth
        }
        '\u{2589}'..='\u{258B}' | '\u{258D}'..='\u{258F}' => {
            // ▉▊▋ (7,6,5 eighths) and ▍▎▏ (3,2,1 eighths), left-anchored
            let n = match c {
                '\u{2589}' => 7,
                '\u{258A}' => 6,
                '\u{258B}' => 5,
                '\u{258D}' => 3,
                '\u{258E}' => 2,
                _ => 1,
            };
            let ww = (w * n + 4) / 8;
            rect(out, x, y, ww, h, color);
        }
        '\u{2595}' => {
            let ww = (w + 4) / 8;
            rect(out, x + w - ww, y, ww, h, color); // ▕ right one eighth
        }
        '\u{2596}'..='\u{259F}' => {
            // quadrants; lw/rw and uh/lh are complementary so adjacent
            // quadrant cells tile seamlessly
            let lw = (w + 1) / 2;
            let rw = w - lw;
            let uh = (h + 1) / 2;
            let lh = h - uh;
            let ul = |out: &mut Vec<RenderItem>| rect(out, x, y, lw, uh, color);
            let ur = |out: &mut Vec<RenderItem>| rect(out, x + lw, y, rw, uh, color);
            let ll = |out: &mut Vec<RenderItem>| rect(out, x, y + uh, lw, lh, color);
            let lr = |out: &mut Vec<RenderItem>| rect(out, x + lw, y + uh, rw, lh, color);
            match c {
                '\u{2596}' => ll(out),                   // ▖
                '\u{2597}' => lr(out),                   // ▗
                '\u{2598}' => ul(out),                   // ▘
                '\u{2599}' => ur(out),                   // ▝
                '\u{259A}' => { ul(out); lr(out); }      // ▚
                '\u{259B}' => { ur(out); ll(out); }      // ▞
                '\u{259C}' => { ul(out); ll(out); lr(out); } // ▙
                '\u{259D}' => { ul(out); ur(out); ll(out); } // ▛
                '\u{259E}' => { ul(out); ur(out); lr(out); } // ▜
                _ => { ur(out); ll(out); lr(out); }      // ▟
            }
        }
        '\u{2591}' => shade(&ctx, 0, color, out), // ░
        '\u{2592}' => shade(&ctx, 1, color, out), // ▒
        '\u{2593}' => shade(&ctx, 2, color, out), // ▓
        _ => return false,
    }
    true
}
