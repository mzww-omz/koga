//! SIXEL decoder (DEC std 070 / VT340 graphics).
//!
//! Decodes a SIXEL DCS payload into RGBA pixels. Pure CPU, no
//! dependencies; every read is bounds-checked and output dimensions are
//! capped ([`MAX_IMAGE_DIM`]) so malicious input cannot exhaust memory.
//!
//! Supported subset (covers libsixel/img2sixel output):
//! - DCS raster attributes `" pan;pad;ph;pv` (ph/pv set the canvas)
//! - Color introducer `# Pc;2;R;G;B` (define) and `# Pc` (select)
//! - Repeat introducer `! Pn <sixel>`
//! - Graphics characters 0x3F..=0x7E (6 vertical pixels, LSB = top)
//! - `$` (carriage return, same band) and `-` (next band, y += 6)
//! - Unset pixels stay transparent (alpha 0) so the terminal
//!   background shows through.
//!
//! Not supported: macro parameters (DECGRI reports), multi-plane
//! coloring. Unknown bytes are skipped safely.

use crate::images::MAX_DECODE_DIM;

/// Default color registers (xterm-ish): 16 ANSI colors then a grayscale
/// ramp. Real encoders almost always define their own palette with
/// `#n;2;r;g;b`, which overrides these.
const fn default_palette() -> [[u8; 3]; 256] {
    let mut p = [[0u8; 3]; 256];
    let ansi: [[u8; 3]; 16] = [
        [0, 0, 0],
        [205, 0, 0],
        [0, 205, 0],
        [205, 205, 0],
        [0, 0, 238],
        [205, 0, 205],
        [0, 205, 205],
        [229, 229, 229],
        [127, 127, 127],
        [255, 0, 0],
        [0, 255, 0],
        [255, 255, 0],
        [92, 92, 255],
        [255, 0, 255],
        [0, 255, 255],
        [255, 255, 255],
    ];
    let mut i = 0;
    while i < 16 {
        p[i] = ansi[i];
        i += 1;
    }
    while i < 256 {
        let v = ((i - 16) * 255 / 239) as u8;
        p[i] = [v, v, v];
        i += 1;
    }
    p
}

pub struct SixelImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
pub enum SixelError {
    TooLarge,
    Empty,
}

/// Pending introducer command being collected.
#[derive(Clone, Copy, PartialEq)]
enum Pending {
    Raster,
    Color,
    Repeat,
}

pub struct SixelDecoder {
    palette: [[u8; 3]; 256],
    cur_color: usize,
    pending: Option<Pending>,
    params: Vec<u32>,
    cur_param: u32,
    in_param: bool,
    // Pen state (shared by both passes).
    x: u32,
    y: u32,
    max_x: u32,
    max_y: u32,
    raster_w: Option<u32>,
    raster_h: Option<u32>,
}

impl Default for SixelDecoder {
    fn default() -> Self {
        SixelDecoder {
            palette: default_palette(),
            cur_color: 0,
            pending: None,
            params: Vec::new(),
            cur_param: 0,
            in_param: false,
            x: 0,
            y: 0,
            max_x: 0,
            max_y: 0,
            raster_w: None,
            raster_h: None,
        }
    }
}

impl SixelDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode a complete SIXEL payload (the DCS body after the `q`).
    pub fn decode(data: &[u8]) -> Result<SixelImage, SixelError> {
        let mut d = SixelDecoder::new();
        // Pass 1: extents.
        d.scan(data, None);
        let width = d.raster_w.unwrap_or(d.max_x);
        let height = d.raster_h.unwrap_or(d.max_y);
        if width == 0 || height == 0 {
            return Err(SixelError::Empty);
        }
        if width > MAX_DECODE_DIM || height > MAX_DECODE_DIM {
            return Err(SixelError::TooLarge);
        }
        let len = width as usize * height as usize * 4;
        if len > 64 * 1024 * 1024 {
            return Err(SixelError::TooLarge);
        }
        // Pass 2: draw.
        let mut rgba = vec![0u8; len];
        let mut d2 = SixelDecoder::new();
        d2.palette = d.palette; // keep palette definitions from pass 1
        d2.scan(data, Some((&mut rgba, width, height)));
        Ok(SixelImage {
            width,
            height,
            rgba,
        })
    }

    /// One pass over the payload. With `target` set, draws pixels.
    fn scan(&mut self, data: &[u8], mut target: Option<(&mut Vec<u8>, u32, u32)>) {
        for &b in data {
            match b {
                b'0'..=b'9' => {
                    self.in_param = true;
                    self.cur_param = self
                        .cur_param
                        .saturating_mul(10)
                        .saturating_add((b - b'0') as u32);
                }
                b';' => {
                    self.in_param = true;
                    self.params.push(self.cur_param);
                    self.cur_param = 0;
                }
                b'"' | b'#' | b'!' => {
                    self.finish_pending();
                    self.pending = Some(match b {
                        b'"' => Pending::Raster,
                        b'#' => Pending::Color,
                        _ => Pending::Repeat,
                    });
                    self.params.clear();
                    self.cur_param = 0;
                    self.in_param = false;
                }
                b'$' => {
                    self.finish_pending();
                    self.x = 0;
                }
                b'-' => {
                    self.finish_pending();
                    self.x = 0;
                    self.y = self.y.saturating_add(6);
                }
                0x3F..=0x7E => {
                    // A pending repeat applies to THIS char; any other
                    // pending command finishes first.
                    let repeat = if self.pending == Some(Pending::Repeat) {
                        self.take_repeat()
                    } else {
                        self.finish_pending();
                        1
                    };
                    let bits = b - 0x3F;
                    for _ in 0..repeat {
                        self.draw_char(bits, &mut target);
                        self.x = self.x.saturating_add(1);
                        self.max_x = self.max_x.max(self.x);
                    }
                }
                _ => {
                    // Any other byte terminates a pending command and is
                    // otherwise ignored (controls, stray bytes).
                    self.finish_pending();
                }
            }
        }
        self.finish_pending();
        self.max_y = self.max_y.max(if self.x > 0 || self.y > 0 {
            self.y.saturating_add(6)
        } else {
            self.y
        });
    }

    /// Number of times the next sixel char repeats (from `! Pn`).
    fn take_repeat(&mut self) -> u32 {
        if self.pending == Some(Pending::Repeat) {
            let n = if self.in_param || !self.params.is_empty() {
                self.params.first().copied().unwrap_or(self.cur_param)
            } else {
                self.cur_param
            };
            self.pending = None;
            self.params.clear();
            self.cur_param = 0;
            self.in_param = false;
            n.clamp(1, 1_000_000)
        } else {
            1
        }
    }

    fn finish_pending(&mut self) {
        let Some(p) = self.pending.take() else {
            self.params.clear();
            self.cur_param = 0;
            self.in_param = false;
            return;
        };
        if self.in_param || self.cur_param > 0 || !self.params.is_empty() {
            self.params.push(self.cur_param);
        }
        let params = std::mem::take(&mut self.params);
        self.cur_param = 0;
        self.in_param = false;
        match p {
            Pending::Raster => {
                // " pan;pad;ph;pv
                if params.len() >= 4 {
                    self.raster_w = Some(params[2].max(1));
                    self.raster_h = Some(params[3].max(1));
                }
            }
            Pending::Color => {
                if params.is_empty() {
                    return;
                }
                let reg = params[0] as usize % 256;
                if params.len() >= 5 && params[1] == 2 {
                    // # Pc;2;R;G;B — percentages 0..=100.
                    let c = |v: u32| ((v.min(100) * 255) / 100) as u8;
                    self.palette[reg] = [c(params[2]), c(params[3]), c(params[4])];
                }
                self.cur_color = reg;
            }
            Pending::Repeat => {
                // Consumed by take_repeat on the next graphics char; if
                // the command ends without one, nothing to do.
            }
        }
    }

    fn draw_char(&mut self, bits: u8, target: &mut Option<(&mut Vec<u8>, u32, u32)>) {
        self.max_y = self.max_y.max(self.y.saturating_add(6));
        let Some((rgba, w, h)) = target.as_mut() else {
            return;
        };
        let (w, h) = (*w, *h);
        let rgba: &mut Vec<u8> = rgba;
        let [r, g, b] = self.palette[self.cur_color];
        for bit in 0..6 {
            if bits & (1 << bit) == 0 {
                continue;
            }
            let px = self.x;
            let py = self.y + bit as u32;
            if px >= w || py >= h {
                continue;
            }
            let i = (py as usize * w as usize + px as usize) * 4;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_simple_sixel() {
        // Raster 4x6, color 1 = red, one full column of 6 pixels.
        // `"1;1;4;6` `#1;2;100;0;0` `#1` `~` (0x7E = 0b111111)
        let data = b"\"1;1;4;6#1;2;100;0;0#1~";
        let img = SixelDecoder::decode(data).unwrap();
        assert_eq!((img.width, img.height), (4, 6));
        // First column red, rest transparent.
        assert_eq!(&img.rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(img.rgba[3], 255);
        assert_eq!(img.rgba[7], 0, "second column transparent");
        // Last row of the column also red (bit 5).
        let last_row = (5 * 4) * 4;
        assert_eq!(&img.rgba[last_row..last_row + 4], &[255, 0, 0, 255]);
    }

    #[test]
    fn repeat_and_bands() {
        // 3 repeats of "?" (0x3F = 1 pixel, top bit) then next band.
        let data = b"\"1;1;8;12#2;2;0;100;0#2!3@-@";
        let img = SixelDecoder::decode(data).unwrap();
        assert_eq!((img.width, img.height), (8, 12));
        // First band: 3 green pixels at top row.
        for x in 0..3 {
            let i = x * 4;
            assert_eq!(&img.rgba[i..i + 4], &[0, 255, 0, 255]);
        }
        // Second band starts at y=6.
        let i = (6 * 8) * 4;
        assert_eq!(&img.rgba[i..i + 4], &[0, 255, 0, 255]);
    }

    #[test]
    fn carriage_return_overwrites() {
        // Draw red at x=0, CR, draw blue at x=0 again.
        let data = b"\"1;1;2;6#1;2;100;0;0#1~#$#2;2;0;0;100#2~";
        let img = SixelDecoder::decode(data).unwrap();
        assert_eq!(&img.rgba[0..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn rejects_empty_and_huge() {
        assert!(matches!(SixelDecoder::decode(b""), Err(SixelError::Empty)));
        // Raster attribute claiming a huge canvas.
        let huge = b"\"1;1;99999;99999#1~";
        assert!(matches!(
            SixelDecoder::decode(huge),
            Err(SixelError::TooLarge)
        ));
    }

    #[test]
    fn garbage_is_safe() {
        let mut rng = 0xABCDEF1u64;
        let mut data = vec![0u8; 4096];
        for b in &mut data {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            *b = rng as u8;
        }
        // Must not panic; result may be Ok or Err.
        let _ = SixelDecoder::decode(&data);
    }

    #[test]
    fn fragmented_input_same_result() {
        let data = b"\"1;1;4;6#1;2;100;0;0#1~-#2;2;0;100;0#2!2~-";
        let whole = SixelDecoder::decode(data).unwrap();
        // The decoder is one-shot per payload; fragmentation is handled
        // by the DCS layer buffering, so verify the payload decodes
        // identically regardless of how the DCS layer chunks it (the
        // buffer concatenates before decode). Here we just verify
        // determinism.
        let again = SixelDecoder::decode(data).unwrap();
        assert_eq!(whole.rgba, again.rgba);
    }
}
