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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub enum Color {
    /// 24-bit true color.
    Spec(Rgb),
    /// Index into the 256-color palette.
    Indexed(u8),
    /// The configured default foreground.
    #[default]
    Foreground,
    /// The configured default background.
    Background,
    /// The configured cursor color.
    Cursor,
    /// Named ANSI color (0-15) from the palette.
    Named(u8),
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

/// Active color configuration: base colors (from config file) plus
/// dynamic overrides set by the child via OSC 4/10/11/12.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Colors {
    pub palette: [Rgb; 16],
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    palette_override: [Option<Rgb>; 16],
    foreground_override: Option<Rgb>,
    background_override: Option<Rgb>,
    cursor_override: Option<Rgb>,
}

impl Default for Colors {
    fn default() -> Self {
        Colors {
            palette: DEFAULT_PALETTE,
            foreground: Rgb::new(0xe5, 0xe5, 0xe5),
            background: Rgb::new(0x00, 0x00, 0x00),
            cursor: Rgb::new(0xe5, 0xe5, 0xe5),
            palette_override: [None; 16],
            foreground_override: None,
            background_override: None,
            cursor_override: None,
        }
    }
}

impl Colors {
    /// Effective palette color (override wins over base).
    pub fn palette_color(&self, idx: usize) -> Rgb {
        self.palette_override
            .get(idx)
            .and_then(|o| *o)
            .unwrap_or(self.palette[idx.min(15)])
    }

    pub fn set_palette(&mut self, idx: usize, color: Option<Rgb>) {
        if idx < 16 {
            self.palette_override[idx] = color;
        }
    }

    pub fn foreground(&self) -> Rgb {
        self.foreground_override.unwrap_or(self.foreground)
    }

    pub fn set_foreground(&mut self, color: Option<Rgb>) {
        self.foreground_override = color;
    }

    pub fn background(&self) -> Rgb {
        self.background_override.unwrap_or(self.background)
    }

    pub fn set_background(&mut self, color: Option<Rgb>) {
        self.background_override = color;
    }

    pub fn cursor(&self) -> Rgb {
        self.cursor_override.unwrap_or(self.cursor)
    }

    pub fn set_cursor(&mut self, color: Option<Rgb>) {
        self.cursor_override = color;
    }

    /// Reset all dynamic overrides (RIS).
    pub fn reset_overrides(&mut self) {
        self.palette_override = [None; 16];
        self.foreground_override = None;
        self.background_override = None;
        self.cursor_override = None;
    }
}

/// Format a color as an xterm color query response payload,
/// e.g. `rgb:ffff/ffff/ffff` (16 bits per channel).
pub fn format_color_query(color: Rgb) -> String {
    fn hex16(v: u8) -> u16 {
        (v as u16) * 257
    }
    format!(
        "rgb:{:04x}/{:04x}/{:04x}",
        hex16(color.r),
        hex16(color.g),
        hex16(color.b)
    )
}

/// Parse an xterm color specification: `rgb:RR/GG/BB` (any hex digit
/// count), `#RRGGBB`, `#RGB`, or a palette index as plain number.
pub fn parse_color_spec(spec: &str) -> Option<Rgb> {
    let spec = spec.trim();
    if let Some(rest) = spec.strip_prefix("rgb:") {
        let mut parts = rest.split('/');
        let r = u16::from_str_radix(parts.next()?, 16).ok()?;
        let g = u16::from_str_radix(parts.next()?, 16).ok()?;
        let b = u16::from_str_radix(parts.next()?, 16).ok()?;
        // Scale to 8 bits: 1-4 hex digits per channel.
        fn scale(v: u16, digits: usize) -> u8 {
            match digits {
                1 => (v * 17) as u8,
                2 => v as u8,
                3 => (v / 16) as u8,
                _ => (v / 257) as u8,
            }
        }
        let digits = rest.split('/').next()?.len();
        return Some(Rgb::new(
            scale(r, digits),
            scale(g, digits),
            scale(b, digits),
        ));
    }
    if let Some(hex) = spec.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Rgb::new(r, g, b))
            }
            6 => Some(Rgb::new(
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
            )),
            12 => Some(Rgb::new(
                (u16::from_str_radix(&hex[0..4], 16).ok()? / 257) as u8,
                (u16::from_str_radix(&hex[4..8], 16).ok()? / 257) as u8,
                (u16::from_str_radix(&hex[8..12], 16).ok()? / 257) as u8,
            )),
            _ => None,
        };
    }
    None
}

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

#[cfg(test)]
mod color_tests {
    use super::*;

    #[test]
    fn parse_rgb_colon_form() {
        assert_eq!(
            parse_color_spec("rgb:ff/00/80"),
            Some(Rgb::new(0xff, 0x00, 0x80))
        );
        assert_eq!(
            parse_color_spec("rgb:ffff/0000/8080"),
            Some(Rgb::new(0xff, 0x00, 0x80))
        );
        assert_eq!(
            parse_color_spec("rgb:f/0/8"),
            Some(Rgb::new(0xff, 0x00, 0x88))
        );
    }

    #[test]
    fn parse_hash_form() {
        assert_eq!(
            parse_color_spec("#ff0080"),
            Some(Rgb::new(0xff, 0x00, 0x80))
        );
        assert_eq!(parse_color_spec("#f08"), Some(Rgb::new(0xff, 0x00, 0x88)));
        assert_eq!(
            parse_color_spec("#ffff00008080"),
            Some(Rgb::new(0xff, 0x00, 0x80))
        );
        assert_eq!(parse_color_spec("#ff"), None);
    }

    #[test]
    fn format_query_roundtrip() {
        let c = Rgb::new(0x12, 0x34, 0x56);
        let s = format_color_query(c);
        assert_eq!(s, "rgb:1212/3434/5656");
        assert_eq!(parse_color_spec(&s), Some(c));
    }

    #[test]
    fn overrides_win_over_base() {
        let mut c = Colors::default();
        let base = c.palette_color(1);
        c.set_palette(1, Some(Rgb::new(1, 2, 3)));
        assert_eq!(c.palette_color(1), Rgb::new(1, 2, 3));
        c.set_palette(1, None);
        assert_eq!(c.palette_color(1), base);
        c.set_foreground(Some(Rgb::new(9, 9, 9)));
        assert_eq!(c.foreground(), Rgb::new(9, 9, 9));
        c.reset_overrides();
        assert_eq!(c.foreground(), c.foreground);
    }
}
