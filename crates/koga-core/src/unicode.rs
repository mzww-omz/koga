//! Unicode width policy for terminal cells.
//!
//! The terminal cell width of a grapheme cluster is a *policy* decision,
//! not just a Unicode property. koga centralizes it here so parsing,
//! rendering, selection and search all agree.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

/// How East Asian Ambiguous characters are treated.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AmbiguousWidth {
    /// Ambiguous characters are narrow (1 cell) — the common default in
    /// Western locales.
    #[default]
    Narrow,
    /// Ambiguous characters are wide (2 cells) — typical for CJK locales.
    Wide,
}

/// Width policy, configurable at runtime (e.g. from the locale).
#[derive(Clone, Copy, Debug, Default)]
pub struct WidthPolicy {
    pub ambiguous: AmbiguousWidth,
}

impl WidthPolicy {
    /// Width of a single scalar under this policy.
    pub fn char_width(&self, c: char) -> usize {
        if c == '\0' {
            return 0;
        }
        match self.ambiguous {
            AmbiguousWidth::Narrow => UnicodeWidthChar::width(c).unwrap_or(0),
            AmbiguousWidth::Wide => UnicodeWidthChar::width_cjk(c).unwrap_or(0),
        }
    }

    /// Width of a grapheme cluster in cells.
    ///
    /// Rules:
    /// - Control characters: 0 (they never reach the grid as glyphs).
    /// - Clusters containing an emoji-presentation selector (VS16) or a
    ///   ZWJ sequence of emoji are wide.
    /// - Regional indicator pairs (flags) are wide.
    /// - Otherwise the max scalar width, minimum 1 for printable clusters.
    pub fn grapheme_width(&self, cluster: &str) -> usize {
        let mut chars = cluster.chars();
        let Some(first) = chars.next() else {
            return 0;
        };
        if first.is_control() {
            return 0;
        }

        let mut width = self.char_width(first);
        let mut has_vs16 = false;
        let mut has_zwj = false;
        let mut regional_indicators = 0usize;

        if is_regional_indicator(first) {
            regional_indicators = 1;
        }

        for c in chars {
            match c {
                '\u{FE0F}' => has_vs16 = true, // emoji presentation selector
                '\u{200D}' => has_zwj = true,  // zero width joiner
                _ => {
                    if is_regional_indicator(c) {
                        regional_indicators += 1;
                    }
                    width = width.max(self.char_width(c));
                }
            }
        }

        if has_vs16 || has_zwj {
            return 2;
        }
        if regional_indicators >= 2 {
            return 2;
        }
        // A cluster of only combining marks still occupies the base cell.
        width.max(if first.is_control() { 0 } else { 1 }.min(width.max(1)))
    }

    /// Segment a string into (grapheme, cell width) pairs.
    pub fn segment(&self, s: &str) -> Vec<(String, usize)> {
        UnicodeSegmentation::graphemes(s, true)
            .map(|g| {
                let w = self.grapheme_width(g);
                (g.to_string(), w)
            })
            .collect()
    }
}

pub fn is_regional_indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

/// Emoji skin-tone modifiers. They combine with a preceding emoji base
/// instead of occupying cells of their own.
pub fn is_emoji_modifier(c: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&c)
}

/// Scalars that can participate in emoji sequences (ZWJ joining,
/// modifier bases, VS16 bases). Deliberately broad; the terminal only
/// consults this when a joiner, modifier or selector is actually
/// present, so ordinary text never pays for it.
pub fn is_emoji_joinable(c: char) -> bool {
    let u = c as u32;
    matches!(
        u,
        0x1F000..=0x1FAFF      // emoji & pictographs, transport, flags, RI
        | 0x2600..=0x27BF      // misc symbols + dingbats
        | 0x2B00..=0x2BFF      // arrows/stars block
        | 0x2300..=0x23FF      // technical (⌚⌛⏰…)
        | 0x2190..=0x21FF      // arrows (↔↩…)
        | 0x00A9 | 0x00AE      // © ®
        | 0x203C | 0x2049      // ‼ ⁉
        | 0x2122 | 0x2139      // ™ ℹ
        | 0x3030 | 0x303D      // 〰 〽
        | 0x3297 | 0x3299 // ㊗ ㊙
    )
}

/// True for scalars that never advance the cursor and attach to the
/// previous cell (combining marks, variation selectors, ZWJ, etc.).
pub fn is_zero_width(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036F}'   // combining diacritical marks
        | '\u{1AB0}'..='\u{1AFF}' // combining diacritical marks extended
        | '\u{1DC0}'..='\u{1DFF}' // combining diacritical marks supplement
        | '\u{20D0}'..='\u{20FF}' // combining marks for symbols
        | '\u{FE20}'..='\u{FE2F}' // combining half marks
        | '\u{FE00}'..='\u{FE0F}' // variation selectors
        | '\u{E0100}'..='\u{E01EF}' // variation selectors supplement
        | '\u{200D}'              // ZWJ
        | '\u{200C}'              // ZWNJ
        | '\u{FEFF}'              // BOM / ZWNBSP
        | '\u{200B}'              // zero width space
    ) || UnicodeWidthChar::width(c) == Some(0) && !c.is_control()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_width() {
        let p = WidthPolicy::default();
        assert_eq!(p.char_width('a'), 1);
        assert_eq!(p.grapheme_width("a"), 1);
    }

    #[test]
    fn cjk_width() {
        let p = WidthPolicy::default();
        assert_eq!(p.char_width('世'), 2);
        assert_eq!(p.grapheme_width("世"), 2);
        assert_eq!(p.grapheme_width("あ"), 2);
        assert_eq!(p.grapheme_width("한"), 2);
    }

    #[test]
    fn ambiguous_policy() {
        let narrow = WidthPolicy::default();
        let wide = WidthPolicy {
            ambiguous: AmbiguousWidth::Wide,
        };
        // '·' (U+00B7) is East Asian Ambiguous.
        assert_eq!(narrow.char_width('·'), 1);
        assert_eq!(wide.char_width('·'), 2);
    }

    #[test]
    fn combining_marks_are_zero_width() {
        let p = WidthPolicy::default();
        // e + combining acute = one cell.
        assert_eq!(p.grapheme_width("e\u{0301}"), 1);
        assert!(is_zero_width('\u{0301}'));
    }

    #[test]
    fn emoji_sequences_are_wide() {
        let p = WidthPolicy::default();
        // ZWJ sequence: family emoji.
        assert_eq!(p.grapheme_width("👨\u{200D}👩\u{200D}👧\u{200D}👦"), 2);
        // VS16 forces emoji presentation.
        assert_eq!(p.grapheme_width("❤\u{FE0F}"), 2);
        // Regional indicator pair (flag).
        assert_eq!(p.grapheme_width("🇯\u{1F1F5}"), 2);
        // Skin tone modifier does not add width.
        assert_eq!(p.grapheme_width("👍\u{1F3FB}"), 2);
    }

    #[test]
    fn segmentation_matches_width() {
        let p = WidthPolicy::default();
        let segs = p.segment("a世b");
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].1, 1);
        assert_eq!(segs[1].1, 2);
        assert_eq!(segs[2].1, 1);
    }

    #[test]
    fn control_chars_have_zero_width() {
        let p = WidthPolicy::default();
        assert_eq!(p.grapheme_width("\u{7}"), 0);
        assert_eq!(p.grapheme_width("\n"), 0);
    }
}
