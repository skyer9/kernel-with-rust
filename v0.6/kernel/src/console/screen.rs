//! 화면 텍스트 콘솔. 비트맵 폰트로 글자를 그리고, 줄바꿈과 스크롤을 처리한다.

use super::font;
use crate::drivers::framebuffer::{Color, Framebuffer};
use core::fmt;

/// 8x8 폰트를 세로로 2배 늘려 8x16으로 그린다.
const VERTICAL_SCALE: usize = 2;
const CHAR_WIDTH: usize = font::WIDTH;
const CHAR_HEIGHT: usize = font::HEIGHT * VERTICAL_SCALE;

const MAX_COLS: usize = 128;
const MAX_ROWS: usize = 48;

const FOREGROUND: Color = Color(0x00E0_E0E0);
const BACKGROUND: Color = Color(0x0000_0000);

pub struct Screen {
    fb: Framebuffer,
    cols: usize,
    rows: usize,
    col: usize,
    row: usize,
    /// 화면에 그려진 글자. 스크롤할 때 느린 프레임버퍼를 읽지 않으려고 따로 기억한다.
    cells: [[u8; MAX_COLS]; MAX_ROWS],
}

impl Screen {
    pub fn new(mut fb: Framebuffer) -> Self {
        fb.clear(BACKGROUND);
        Self {
            cols: (fb.width() / CHAR_WIDTH).min(MAX_COLS),
            rows: (fb.height() / CHAR_HEIGHT).min(MAX_ROWS),
            fb,
            col: 0,
            row: 0,
            cells: [[b' '; MAX_COLS]; MAX_ROWS],
        }
    }

    pub fn write_char(&mut self, c: char) {
        match c {
            '\n' => self.new_line(),
            '\r' => self.col = 0,
            '\x08' => self.col = self.col.saturating_sub(1),
            _ => {
                if self.col >= self.cols {
                    self.new_line();
                }
                // 폰트에는 ASCII만 있다.
                let byte = if c.is_ascii() { c as u8 } else { b'?' };
                self.set_cell(self.col, self.row, byte);
                self.col += 1;
            }
        }
    }

    fn new_line(&mut self) {
        self.col = 0;
        if self.row + 1 < self.rows {
            self.row += 1;
        } else {
            self.scroll();
        }
    }

    /// 모든 줄을 한 칸 위로 올리고 마지막 줄을 비운다.
    fn scroll(&mut self) {
        for row in 0..self.rows {
            for col in 0..self.cols {
                let below = if row + 1 < self.rows {
                    self.cells[row + 1][col]
                } else {
                    b' '
                };
                self.set_cell(col, row, below);
            }
        }
    }

    /// 글자가 바뀐 칸만 다시 그린다.
    fn set_cell(&mut self, col: usize, row: usize, byte: u8) {
        if self.cells[row][col] != byte {
            self.cells[row][col] = byte;
            self.draw_glyph(col, row, byte, FOREGROUND, BACKGROUND);
        }
    }

    /// 다음 글자가 놓일 자리를 색을 뒤집어 표시하거나, 원래대로 되돌린다.
    fn draw_cursor(&mut self, visible: bool) {
        // 줄 끝까지 썼으면 다음 글자가 올 때 줄이 바뀌므로 표시할 칸이 없다.
        if self.col < self.cols {
            let byte = self.cells[self.row][self.col];
            let (fg, bg) = if visible {
                (BACKGROUND, FOREGROUND)
            } else {
                (FOREGROUND, BACKGROUND)
            };
            self.draw_glyph(self.col, self.row, byte, fg, bg);
        }
    }

    fn draw_glyph(&mut self, col: usize, row: usize, byte: u8, fg: Color, bg: Color) {
        let glyph = font::glyph(byte);
        for y in 0..CHAR_HEIGHT {
            let bits = glyph[y / VERTICAL_SCALE];
            for x in 0..CHAR_WIDTH {
                // 최하위 비트가 가장 왼쪽 픽셀이다.
                let color = if bits & (1 << x) != 0 { fg } else { bg };
                self.fb
                    .put_pixel(col * CHAR_WIDTH + x, row * CHAR_HEIGHT + y, color);
            }
        }
    }
}

impl fmt::Write for Screen {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.draw_cursor(false);
        s.chars().for_each(|c| self.write_char(c));
        self.draw_cursor(true);
        Ok(())
    }
}
