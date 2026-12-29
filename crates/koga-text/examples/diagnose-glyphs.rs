//! Diagnostic tool: trace the font resolution path for problem
//! codepoints from the Phase VII defect report.
//!
//! Usage: cargo run -p koga-text --example diagnose-glyphs
//!
//! Prints the complete resolution path (primary → fallbacks → loaded
//! faces → fontconfig/CoreText → fontdb scan) for each codepoint,
//! showing which fonts were tried and which was selected.

use koga_text::FontSystem;

fn main() {
    let mut fs = FontSystem::new("monospace", &[], 16.0, 1.0);

    println!("Font system: primary={:?}", fs.primary_family());
    println!("Metrics: {:?}", fs.metrics());
    println!();

    let codepoints: &[(&str, char)] = &[
        ("Braille blank", '\u{2800}'),
        ("Braille dot 1", '\u{2801}'),
        ("Braille full", '\u{28FF}'),
        ("Powerline right triangle", '\u{E0B0}'),
        ("Powerline left triangle", '\u{E0B2}'),
        ("Powerline right chevron", '\u{E0B1}'),
        ("Box light horizontal", '\u{2500}'),
        ("Box heavy vertical", '\u{2503}'),
        ("Box double horizontal", '\u{2550}'),
        ("Box rounded TL", '\u{256D}'),
        ("Box diagonal", '\u{2571}'),
        ("Block full", '\u{2588}'),
        ("Block upper half", '\u{2580}'),
        ("Shade light", '\u{2591}'),
        ("CJK", '\u{4E2D}'),
        ("ASCII A", 'A'),
        ("Nerd Font FA folder", '\u{F07C}'),
        ("Nerd Font Octicon", '\u{F401}'),
        ("Emoji", '\u{1F600}'),
    ];

    for (name, c) in codepoints {
        println!("### {} (U+{:04X})", name, *c as u32);
        for line in fs.diagnose_char(*c, false, false) {
            println!("{}", line);
        }
        println!();
    }
}
