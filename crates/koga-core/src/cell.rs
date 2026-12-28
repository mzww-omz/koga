//! Terminal cell: one position in the grid.
//!
//! A cell stores a single `char` (the first scalar of the grapheme cluster
//! occupying the cell) plus colors and attribute flags. Zero-width
//! continuation scalars of a cluster live in the row's `extras`, so the cell
//! itself stays `Copy` and compact.

use crate::color::Color;

/// Underline style as transmitted by SGR 4:x.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum UnderlineStyle {
    #[default]
    None = 0,
    Single = 1,
    Double = 2,
    Curly = 3,
    Dotted = 4,
    Dashed = 5,
}

impl UnderlineStyle {
    fn from_bits(bits: u16) -> UnderlineStyle {
        match bits & 0b111 {
            1 => UnderlineStyle::Single,
            2 => UnderlineStyle::Double,
            3 => UnderlineStyle::Curly,
            4 => UnderlineStyle::Dotted,
            5 => UnderlineStyle::Dashed,
            _ => UnderlineStyle::None,
        }
    }

    fn bits(self) -> u16 {
        (self as u16) & 0b111
    }
}

/// Attribute flags stored per cell (bitfield in a `u16`).
///
/// Layout (low to high):
/// ```text
/// bit 0      BOLD
/// bit 1      DIM
/// bit 2      ITALIC
/// bit 3      BLINK
/// bit 4      INVERSE
/// bit 5      HIDDEN
/// bit 6      STRIKETHROUGH
/// bit 7      WIDE_SPACER (second cell of a wide char)
/// bit 8      WIDE_CHAR   (first cell of a wide char)
/// bit 9      PROTECTED   (DECSCA)
/// bit 10     UNDERLINE_COLOR set
/// bits 13-15 underline style (0-5)
/// bits 11-12 unused
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Flags(u16);

impl Flags {
    pub const BOLD: u16 = 1 << 0;
    pub const DIM: u16 = 1 << 1;
    pub const ITALIC: u16 = 1 << 2;
    pub const BLINK: u16 = 1 << 3;
    pub const INVERSE: u16 = 1 << 4;
    pub const HIDDEN: u16 = 1 << 5;
    pub const STRIKETHROUGH: u16 = 1 << 6;
    pub const WIDE_SPACER: u16 = 1 << 7;
    pub const WIDE_CHAR: u16 = 1 << 8;
    pub const PROTECTED: u16 = 1 << 9;
    pub const UNDERLINE_COLOR: u16 = 1 << 10;
    const UL_STYLE_SHIFT: u16 = 13;

    pub const fn empty() -> Flags {
        Flags(0)
    }

    pub fn contains(self, flag: u16) -> bool {
        self.0 & flag != 0
    }

    pub fn insert(&mut self, flag: u16) {
        self.0 |= flag;
    }

    pub fn remove(&mut self, flag: u16) {
        self.0 &= !flag;
    }

    pub fn set(&mut self, flag: u16, value: bool) {
        if value {
            self.insert(flag);
        } else {
            self.remove(flag);
        }
    }

    pub fn underline(self) -> UnderlineStyle {
        UnderlineStyle::from_bits(self.0 >> Self::UL_STYLE_SHIFT)
    }

    pub fn set_underline(&mut self, style: UnderlineStyle) {
        self.0 &= !(0b111 << Self::UL_STYLE_SHIFT);
        self.0 |= style.bits() << Self::UL_STYLE_SHIFT;
    }

    /// Flags that must be cleared when a cell is overwritten by a new glyph.
    pub const fn glyph_invariant() -> u16 {
        Flags::WIDE_SPACER | Flags::WIDE_CHAR
    }
}

/// One cell in the terminal grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// First scalar of the grapheme cluster in this cell. `' '` for blanks.
    pub c: char,
    pub fg: Color,
    pub bg: Color,
    /// Underline color; meaningful only when `flags` contains UNDERLINE_COLOR.
    pub underline_color: Color,
    pub flags: Flags,
}

impl Default for Cell {
    fn default() -> Self {
        Self::new(' ', Color::Foreground, Color::Background)
    }
}

impl Cell {
    pub const fn new(c: char, fg: Color, bg: Color) -> Cell {
        Cell {
            c,
            fg,
            bg,
            underline_color: Color::Foreground,
            flags: Flags::empty(),
        }
    }

    /// A blank cell with the given background (used for erase operations).
    pub fn blank_with_bg(bg: Color) -> Cell {
        Cell::new(' ', Color::Foreground, bg)
    }

    pub fn is_empty(&self) -> bool {
        self.c == ' ' && self.flags.0 == 0 && self.fg == Color::Foreground
    }

    pub fn is_wide_char(&self) -> bool {
        self.flags.contains(Flags::WIDE_CHAR)
    }

    pub fn is_wide_spacer(&self) -> bool {
        self.flags.contains(Flags::WIDE_SPACER)
    }

    /// Reset all attributes but keep char/colors (used by some erase ops).
    pub fn reset_attrs(&mut self) {
        self.flags = Flags::empty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_is_copy_and_compact() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<Cell>();
        // Measured constraint: cells are stored per grid position; keep them
        // small. 20 bytes on x86_64 (char + 3*Color + Flags + padding).
        assert!(std::mem::size_of::<Cell>() <= 24);
    }

    #[test]
    fn underline_style_roundtrip() {
        let mut f = Flags::empty();
        for style in [
            UnderlineStyle::None,
            UnderlineStyle::Single,
            UnderlineStyle::Double,
            UnderlineStyle::Curly,
            UnderlineStyle::Dotted,
            UnderlineStyle::Dashed,
        ] {
            f.set_underline(style);
            assert_eq!(f.underline(), style);
        }
    }

    #[test]
    fn underline_style_does_not_clobber_other_flags() {
        let mut f = Flags::empty();
        f.insert(Flags::BOLD | Flags::WIDE_CHAR);
        f.set_underline(UnderlineStyle::Curly);
        assert!(f.contains(Flags::BOLD));
        assert!(f.contains(Flags::WIDE_CHAR));
        assert_eq!(f.underline(), UnderlineStyle::Curly);
        f.set_underline(UnderlineStyle::None);
        assert!(f.contains(Flags::BOLD));
    }

    #[test]
    fn flag_set_remove() {
        let mut f = Flags::empty();
        f.set(Flags::INVERSE, true);
        assert!(f.contains(Flags::INVERSE));
        f.set(Flags::INVERSE, false);
        assert!(!f.contains(Flags::INVERSE));
    }
}
