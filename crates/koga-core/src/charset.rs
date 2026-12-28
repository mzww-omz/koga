//! Character set handling: G0-G3 slots, GL/GR mapping, and the DEC Special
//! Graphics (line-drawing) character set.

/// A character set designation.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Charset {
    /// ASCII / ISO 8859-1 (default).
    #[default]
    Ascii,
    /// DEC Special Graphics (VT100 line drawing).
    DecSpecialGraphics,
    /// UK national character set ('#' becomes '£').
    Uk,
    /// DEC Supplemental (VT220 multilingual).
    DecSupplemental,
}

impl Charset {
    /// Map a GL byte (0x21..=0x7e) through this charset.
    pub fn map_gl(self, c: char) -> char {
        match self {
            Charset::Ascii => c,
            Charset::Uk => match c {
                '#' => '£',
                other => other,
            },
            Charset::DecSpecialGraphics => dec_special_graphics(c).unwrap_or(c),
            Charset::DecSupplemental => c,
        }
    }

    fn from_intermediate(b: u8) -> Option<Charset> {
        match b {
            b'0' => Some(Charset::DecSpecialGraphics),
            b'A' => Some(Charset::Uk),
            b'B' => Some(Charset::Ascii),
            b'%' => Some(Charset::DecSupplemental), // approximate; %5 handled by parser
            _ => None,
        }
    }

    /// Designate from an ESC ( X sequence final byte pair.
    pub fn from_designation(intermediate: u8, final_byte: u8) -> Option<Charset> {
        let _ = final_byte;
        Charset::from_intermediate(intermediate)
    }
}

/// DEC Special Graphics mapping for 0x60..=0x7e.
pub fn dec_special_graphics(c: char) -> Option<char> {
    Some(match c {
        '`' => '◆',
        'a' => '▒',
        'b' => '␉',
        'c' => '␌',
        'd' => '␍',
        'e' => '␊',
        'f' => '°',
        'g' => '±',
        'h' => '␤',
        'i' => '␋',
        'j' => '┘',
        'k' => '┐',
        'l' => '┌',
        'm' => '└',
        'n' => '┼',
        'o' => '⎺',
        'p' => '⎻',
        'q' => '─',
        'r' => '⎼',
        's' => '⎽',
        't' => '├',
        'u' => '┤',
        'v' => '┴',
        'w' => '┬',
        'x' => '│',
        'y' => '≤',
        'z' => '≥',
        '{' => 'π',
        '|' => '≠',
        '}' => '£',
        '~' => '·',
        _ => return None,
    })
}

/// The four G-slots plus which slots GL/GR currently invoke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charsets {
    pub g: [Charset; 4],
    /// 0-3: which G slot GL invokes.
    pub gl: usize,
    /// 0-3: which G slot GR invokes.
    pub gr: usize,
    /// Single shift (SO/SI are handled via gl switching; SS2/SS3 stored here).
    pub single_shift: Option<usize>,
}

impl Default for Charsets {
    fn default() -> Self {
        Charsets {
            g: [Charset::Ascii; 4],
            gl: 0,
            gr: 2,
            single_shift: None,
        }
    }
}

impl Charsets {
    /// Map an incoming GL character (0x20..=0x7f) to Unicode.
    pub fn map_gl(&self, c: char) -> char {
        if let Some(ss) = self.single_shift {
            return self.g[ss].map_gl(c);
        }
        self.g[self.gl].map_gl(c)
    }

    pub fn designate(&mut self, slot: usize, charset: Charset) {
        if slot < 4 {
            self.g[slot] = charset;
        }
    }

    /// Locking shift: SO (LS1) / SI (LS0).
    pub fn lock_shift(&mut self, slot: usize) {
        self.gl = slot.min(3);
        self.single_shift = None;
    }

    /// SS2 / SS3 single shift.
    pub fn single_shift(&mut self, slot: usize) {
        self.single_shift = Some(slot.min(3));
    }

    pub fn clear_single_shift(&mut self) {
        self.single_shift = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dec_special_graphics_maps_line_drawing() {
        assert_eq!(dec_special_graphics('q'), Some('─'));
        assert_eq!(dec_special_graphics('x'), Some('│'));
        assert_eq!(dec_special_graphics('l'), Some('┌'));
        assert_eq!(dec_special_graphics('A'), None);
    }

    #[test]
    fn gl_mapping_uses_active_slot() {
        let mut cs = Charsets::default();
        cs.designate(0, Charset::DecSpecialGraphics);
        assert_eq!(cs.map_gl('q'), '─');
        cs.designate(1, Charset::Uk);
        cs.lock_shift(1);
        assert_eq!(cs.map_gl('#'), '£');
        // SI returns to G0.
        cs.lock_shift(0);
        assert_eq!(cs.map_gl('q'), '─');
    }

    #[test]
    fn single_shift_applies_once() {
        let mut cs = Charsets::default();
        cs.designate(2, Charset::DecSpecialGraphics);
        cs.single_shift(2);
        assert_eq!(cs.map_gl('q'), '─');
        cs.clear_single_shift();
        assert_eq!(cs.map_gl('q'), 'q');
    }
}
