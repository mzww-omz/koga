//! Color representation for terminal cells.
//!
//! Colors are resolved against the configured palette at render time; the
//! core only stores *which* color a cell uses.

/// 24-bit RGB color.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// A color reference as stored in a cell.
///
/// `Named` values are resolved through the active color palette, so themes
/// and OSC 4/10/11 reconfiguration apply without touching cell storage.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Color {
    /// 24-bit true color.
    Spec(Rgb),
    /// Index into the 256-color palette.
    Indexed(u8),
    /// The configured default foreground.
    Foreground,
    /// The configured default background.
    Background,
    /// The configured cursor color.
    Cursor,
    /// Named ANSI color (0-15) from the palette.
    Named(u8),
}

impl Default for Color {
    fn default() -> Self {
        Color::Foreground
    }
}

impl Color {
    /// Standard xterm 256-color palette entry for the 16 system colors.
    pub fn named(idx: u8) -> Color {
        Color::Named(idx & 0x0f)
    }
}

/// The default xterm color palette (16 entries), used when the
/// configuration does not override colors.
pub const DEFAULT_PALETTE: [Rgb; 16] = [
    Rgb::new(0x00, 0x00, 0x00), // black
    Rgb::new(0xcd, 0x00, 0x00), // red
    Rgb::new(0x00, 0xcd, 0x00), // green
    Rgb::new(0xcd, 0xcd, 0x00), // yellow
    Rgb::new(0x00, 0x00, 0xee), // blue
    Rgb::new(0xcd, 0x00, 0xcd), // magenta
    Rgb::new(0x00, 0xcd, 0xcd), // cyan
    Rgb::new(0xe5, 0xe5, 0xe5), // white
    Rgb::new(0x7f, 0x7f, 0x7f), // bright black
    Rgb::new(0xff, 0x00, 0x00), // bright red
    Rgb::new(0x00, 0xff, 0x00), // bright green
    Rgb::new(0xff, 0xff, 0x00), // bright yellow
    Rgb::new(0x5c, 0x5c, 0xff), // bright blue
    Rgb::new(0xff, 0x00, 0xff), // bright magenta
    Rgb::new(0x00, 0xff, 0xff), // bright cyan
    Rgb::new(0xff, 0xff, 0xff), // bright white
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_size_is_small() {
        // Color must stay compact: it is stored per cell.
        assert!(std::mem::size_of::<Color>() <= 8);
    }

    #[test]
    fn named_masks_to_4_bits() {
        assert_eq!(Color::named(0x12), Color::Named(2));
    }
}
