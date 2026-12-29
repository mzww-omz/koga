//! Benchmark: procedural glyph rendering cost vs font rasterization.
//!
//! Measures the per-cell cost of procedural rendering (Braille, box
//! drawing, block elements, Powerline) compared to font glyph
//! rasterization + atlas lookup. Run with:
//!   cargo bench -p koga-render -- procedural_glyph_cost
//!
//! Or as a test with timing output:
//!   cargo test -p koga-render --release procedural_bench -- --nocapture

use koga_render::Rgba;
use std::time::Instant;

/// Time procedural_cell for a given char over N iterations.
fn bench_procedural(c: char, w: i32, h: i32, iterations: usize) -> f64 {
    let color = Rgba::new(1.0, 1.0, 1.0, 1.0);
    let mut items = Vec::with_capacity(64);
    // Warmup
    for _ in 0..100 {
        items.clear();
        koga_render::boxes::procedural_cell(c, 0, 0, w, h, color, &mut items);
    }
    let start = Instant::now();
    for _ in 0..iterations {
        items.clear();
        koga_render::boxes::procedural_cell(c, 0, 0, w, h, color, &mut items);
    }
    let elapsed = start.elapsed();
    elapsed.as_secs_f64() / iterations as f64 * 1e9 // nanoseconds per call
}

#[test]
fn procedural_bench() {
    let iterations = 100_000;
    let (w, h) = (10, 19);

    println!(
        "\n=== Procedural glyph rendering cost ({} iterations, {}x{} cell) ===",
        iterations, w, h
    );
    println!("{:<30} {:>12} {:>10}", "Character", "ns/call", "rects");

    let cases: &[(&str, char)] = &[
        ("Braille blank U+2800", '\u{2800}'),
        ("Braille full U+28FF", '\u{28FF}'),
        ("Box h-line U+2500", '\u{2500}'),
        ("Box cross U+253C", '\u{253C}'),
        ("Box double h U+2550", '\u{2550}'),
        ("Box rounded TL U+256D", '\u{256D}'),
        ("Box diagonal U+2571", '\u{2571}'),
        ("Box dashed U+2504", '\u{2504}'),
        ("Block full U+2588", '\u{2588}'),
        ("Block upper U+2580", '\u{2580}'),
        ("Shade light U+2591", '\u{2591}'),
        ("Shade medium U+2592", '\u{2592}'),
        ("Powerline E0B0", '\u{E0B0}'),
        ("Powerline E0B1", '\u{E0B1}'),
    ];

    for (name, c) in cases {
        let ns = bench_procedural(*c, w, h, iterations);
        // Count rects produced.
        let mut items = Vec::new();
        koga_render::boxes::procedural_cell(
            *c,
            0,
            0,
            w,
            h,
            Rgba::new(1.0, 1.0, 1.0, 1.0),
            &mut items,
        );
        println!("{:<30} {:>10.1} {:>10}", name, ns, items.len());
    }

    // Also measure at DPR 2 (20x38).
    println!("\n=== DPR 2 (20x38 cell) ===");
    println!("{:<30} {:>12} {:>10}", "Character", "ns/call", "rects");
    for (name, c) in cases {
        let ns = bench_procedural(*c, 20, 38, iterations);
        let mut items = Vec::new();
        koga_render::boxes::procedural_cell(
            *c,
            0,
            0,
            20,
            38,
            Rgba::new(1.0, 1.0, 1.0, 1.0),
            &mut items,
        );
        println!("{:<30} {:>10.1} {:>10}", name, ns, items.len());
    }
}
