//! Cursor state.

use crate::cell::UnderlineStyle;
use crate::color::Color;
use crate::grid::Point;

/// Cursor shape (DECSCUSR / xterm).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CursorStyle {
    #[default]
    Block,
    Underline,
    Beam,
    BlinkingBlock,
    BlinkingUnderline,
    BlinkingBeam,
    Hidden,
}

impl CursorStyle {
    pub fn blinking(self) -> bool {
        matches!(
            self,
            CursorStyle::BlinkingBlock | CursorStyle::BlinkingUnderline | CursorStyle::BlinkingBeam
        )
    }

    pub fn shape(self) -> CursorStyle {
        match self {
            CursorStyle::BlinkingBlock => CursorStyle::Block,
            CursorStyle::BlinkingUnderline => CursorStyle::Underline,
            CursorStyle::BlinkingBeam => CursorStyle::Beam,
            other => other,
        }
    }
}

/// Pen attributes at the cursor; new characters inherit these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pen {
    pub fg: Color,
    pub bg: Color,
    pub underline_color: Color,
    pub flags: crate::cell::Flags,
}

impl Default for Pen {
    fn default() -> Self {
        Pen {
            fg: Color::Foreground,
            bg: Color::Background,
            underline_color: Color::Foreground,
            flags: crate::cell::Flags::empty(),
        }
    }
}

impl Pen {
    pub fn underline_style(&self) -> UnderlineStyle {
        self.flags.underline()
    }

    pub fn set_underline_style(&mut self, style: UnderlineStyle) {
        self.flags.set_underline(style);
        if style != UnderlineStyle::None {
            self.flags.insert(crate::cell::Flags::UNDERLINE_COLOR);
        }
    }
}

/// Full cursor state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub point: Point,
    pub pen: Pen,
    pub style: CursorStyle,
    pub visible: bool,
}

impl Default for Cursor {
    fn default() -> Self {
        Cursor {
            point: Point::default(),
            pen: Pen::default(),
            style: CursorStyle::default(),
            visible: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blinking_styles() {
        assert!(CursorStyle::BlinkingBeam.blinking());
        assert!(!CursorStyle::Beam.blinking());
        assert_eq!(CursorStyle::BlinkingBeam.shape(), CursorStyle::Beam);
    }
}
