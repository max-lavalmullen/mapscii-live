use std::fmt::Write as _;
use unicode_width::UnicodeWidthChar;

const BRAILLE_MAP: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
const TERM_RESET: &str = "\x1B[39;49m";

const ASCII_MASKS: [(char, u8); 6] = [
    ('▀', 1 + 2 + 16 + 32),
    ('▄', 4 + 8 + 64 + 128),
    ('■', 2 + 4 + 32 + 64),
    ('▌', 1 + 2 + 4 + 8),
    ('▐', 16 + 32 + 64 + 128),
    ('█', 255),
];

/// Subpixel 2x4 Braille and ASCII block buffer matching classic MapSCII.
pub struct BrailleBuffer {
    pub width: usize,
    pub height: usize,
    cols: usize,
    rows: usize,
    pixel_buffer: Vec<u8>,
    char_buffer: Vec<Option<char>>,
    fg_buffer: Vec<u8>,
    bg_buffer: Vec<u8>,
    global_bg: u8,
    ascii_table: [char; 256],
}

impl BrailleBuffer {
    pub fn new(width: usize, height: usize) -> Self {
        let cols = (width >> 1).max(1);
        let rows = (height >> 2).max(1);
        let size = cols * rows;

        let mut ascii_table = [' '; 256];
        for i in 1usize..=255 {
            let b = ((i & 7) + ((i & 56) << 1) + ((i & 64) >> 3) + (i & 128)) as u8;
            let mut best_char = ' ';
            let mut best_cov = 0u32;
            for &(ch, mask) in &ASCII_MASKS {
                let cov = (mask & b).count_ones();
                if cov > best_cov {
                    best_cov = cov;
                    best_char = ch;
                }
            }
            ascii_table[i] = best_char;
        }

        Self {
            width: cols * 2,
            height: rows * 4,
            cols,
            rows,
            pixel_buffer: vec![0; size],
            char_buffer: vec![None; size],
            fg_buffer: vec![0; size],
            bg_buffer: vec![0; size],
            global_bg: 0,
            ascii_table,
        }
    }

    pub fn clear(&mut self) {
        self.pixel_buffer.fill(0);
        self.char_buffer.fill(None);
        self.fg_buffer.fill(0);
        self.bg_buffer.fill(0);
    }

    pub fn set_global_background(&mut self, bg: u8) {
        self.global_bg = bg;
    }

    #[inline]
    fn project(&self, x: usize, y: usize) -> usize {
        (x >> 1) + self.cols * (y >> 2)
    }

    #[inline]
    pub fn set_pixel(&mut self, x: i32, y: i32, color: u8) {
        if x < 0 || y < 0 {
            return;
        }
        let ux = x as usize;
        let uy = y as usize;
        if ux >= self.width || uy >= self.height {
            return;
        }
        let idx = self.project(ux, uy);
        let mask = BRAILLE_MAP[uy & 3][ux & 1];
        self.pixel_buffer[idx] |= mask;
        self.fg_buffer[idx] = color;
    }

    pub fn set_char(&mut self, ch: char, x: i32, y: i32, color: u8, bg_color: Option<u8>) {
        if x < 0 || y < 0 {
            return;
        }
        let ux = x as usize;
        let uy = y as usize;
        if ux >= self.width || uy >= self.height {
            return;
        }
        let idx = self.project(ux, uy);
        self.char_buffer[idx] = Some(ch);
        self.fg_buffer[idx] = color;
        if let Some(bg) = bg_color {
            self.bg_buffer[idx] = bg;
        }
    }

    pub fn write_text(
        &mut self,
        text: &str,
        x: i32,
        y: i32,
        color: u8,
        center: bool,
        bg_color: Option<u8>,
    ) {
        let chars: Vec<char> = text.chars().collect();
        let mut start_x = x;
        if center {
            start_x -= (chars.len() as i32) / 2 + 1;
        }
        for (i, ch) in chars.into_iter().enumerate() {
            self.set_char(ch, start_x + (i as i32) * 2, y, color, bg_color);
        }
    }

    pub fn frame(&self, use_braille: bool, delimiter: &str) -> String {
        let mut out = String::with_capacity(self.cols * self.rows * 6);
        let mut cur_fg: Option<u8> = None;
        let mut cur_bg: Option<u8> = None;

        for y in 0..self.rows {
            if y > 0 {
                out.push_str(delimiter);
            }
            let mut skip: usize = 0;
            let row_offset = y * self.cols;

            for x in 0..self.cols {
                let idx = row_offset + x;
                let fg = self.fg_buffer[idx];
                let bg = if self.bg_buffer[idx] != 0 {
                    self.bg_buffer[idx]
                } else {
                    self.global_bg
                };

                if cur_fg != Some(fg) || cur_bg != Some(bg) {
                    cur_fg = Some(fg);
                    cur_bg = Some(bg);
                    match (fg, bg) {
                        (0, 0) => out.push_str(TERM_RESET),
                        (f, 0) => {
                            let _ = write!(out, "\x1B[49;38;5;{}m", f);
                        }
                        (0, b) => {
                            let _ = write!(out, "\x1B[39;48;5;{}m", b);
                        }
                        (f, b) => {
                            let _ = write!(out, "\x1B[38;5;{};48;5;{}m", f, b);
                        }
                    }
                }

                if let Some(ch) = self.char_buffer[idx] {
                    let w = ch.width().unwrap_or(1).max(1);
                    skip += w - 1;
                    if skip + x < self.cols {
                        out.push(ch);
                    }
                } else if skip == 0 {
                    let bits = self.pixel_buffer[idx];
                    if use_braille {
                        if let Some(c) = char::from_u32(0x2800 + bits as u32) {
                            out.push(c);
                        }
                    } else {
                        out.push(self.ascii_table[bits as usize]);
                    }
                } else {
                    skip -= 1;
                }
            }
        }

        out.push_str(TERM_RESET);
        out.push_str(delimiter);
        out
    }
}
