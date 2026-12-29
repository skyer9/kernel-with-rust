//! 키보드 리포트 해석: 눌린 키 목록을 문자로 바꾼다 (US 자판).
//!
//! 하드웨어에 접근하지 않고, 시간도 인자로 받는다.

use core::time::Duration;

/// 부트 프로토콜 리포트의 크기: [보조키 비트, 예약, 눌린 키 6개]
pub const REPORT_SIZE: usize = 8;
const MAX_KEYS: usize = 6;

const MODIFIER_CTRL: u8 = 0b0001_0001; // 왼쪽, 오른쪽
const MODIFIER_SHIFT: u8 = 0b0010_0010;

/// 너무 많은 키가 눌려 키보드가 구분하지 못하면 모든 칸이 이 값이 된다.
const KEY_ROLLOVER_ERROR: u8 = 0x01;
const KEY_CAPS_LOCK: u8 = 0x39;

const REPEAT_DELAY: Duration = Duration::from_millis(500);
const REPEAT_INTERVAL: Duration = Duration::from_millis(40);

/// 누르고 있어서 반복 입력되는 키.
struct Repeat {
    key: u8,
    byte: u8,
    next: Duration,
}

pub struct KeyDecoder {
    /// 직전 리포트에서 눌려 있던 키. 새로 눌린 키를 찾는 데 쓴다.
    pressed: [u8; MAX_KEYS],
    caps_lock: bool,
    repeat: Option<Repeat>,
}

impl KeyDecoder {
    pub const fn new() -> Self {
        Self {
            pressed: [0; MAX_KEYS],
            caps_lock: false,
            repeat: None,
        }
    }

    /// 리포트를 처리하고, 새로 눌린 키의 문자를 `output`에 차례로 넘긴다.
    pub fn handle_report(
        &mut self,
        report: &[u8; REPORT_SIZE],
        now: Duration,
        mut output: impl FnMut(u8),
    ) {
        let [modifiers, _reserved, keys @ ..] = *report;
        if keys.contains(&KEY_ROLLOVER_ERROR) {
            return;
        }
        if self.repeat.as_ref().is_some_and(|r| !keys.contains(&r.key)) {
            self.repeat = None;
        }
        for key in keys {
            if key == 0 || self.pressed.contains(&key) {
                continue;
            }
            if key == KEY_CAPS_LOCK {
                self.caps_lock = !self.caps_lock;
            } else if let Some(byte) = self.to_byte(key, modifiers) {
                output(byte);
                // 마지막에 누른 키만 반복한다.
                self.repeat = Some(Repeat {
                    key,
                    byte,
                    next: now + REPEAT_DELAY,
                });
            }
        }
        self.pressed = keys;
    }

    /// 누르고 있는 키가 반복될 시간이 되었으면 그 문자를 돌려준다.
    pub fn poll_repeat(&mut self, now: Duration) -> Option<u8> {
        let repeat = self.repeat.as_mut()?;
        if now < repeat.next {
            return None;
        }
        repeat.next = now + REPEAT_INTERVAL;
        Some(repeat.byte)
    }

    fn to_byte(&self, key: u8, modifiers: u8) -> Option<u8> {
        let shift = modifiers & MODIFIER_SHIFT != 0;
        if let 0x04..=0x1d = key {
            let lower = b'a' + (key - 0x04);
            return Some(if modifiers & MODIFIER_CTRL != 0 {
                lower & 0x1f // Ctrl+A = 1, Ctrl+B = 2, ...
            } else if shift != self.caps_lock {
                lower.to_ascii_uppercase()
            } else {
                lower
            });
        }
        let (normal, shifted) = match key {
            0x1e => (b'1', b'!'),
            0x1f => (b'2', b'@'),
            0x20 => (b'3', b'#'),
            0x21 => (b'4', b'$'),
            0x22 => (b'5', b'%'),
            0x23 => (b'6', b'^'),
            0x24 => (b'7', b'&'),
            0x25 => (b'8', b'*'),
            0x26 => (b'9', b'('),
            0x27 => (b'0', b')'),
            0x28 => (b'\r', b'\r'),
            0x29 => (0x1b, 0x1b), // Esc
            0x2a => (0x08, 0x08), // 백스페이스
            0x2b => (b'\t', b'\t'),
            0x2c => (b' ', b' '),
            0x2d => (b'-', b'_'),
            0x2e => (b'=', b'+'),
            0x2f => (b'[', b'{'),
            0x30 => (b']', b'}'),
            0x31 | 0x32 => (b'\\', b'|'),
            0x33 => (b';', b':'),
            0x34 => (b'\'', b'"'),
            0x35 => (b'`', b'~'),
            0x36 => (b',', b'<'),
            0x37 => (b'.', b'>'),
            0x38 => (b'/', b'?'),
            // 숫자 패드. Num Lock은 항상 켜진 것으로 본다.
            0x54 => (b'/', b'/'),
            0x55 => (b'*', b'*'),
            0x56 => (b'-', b'-'),
            0x57 => (b'+', b'+'),
            0x58 => (b'\r', b'\r'),
            0x59..=0x61 => {
                let digit = b'1' + (key - 0x59);
                (digit, digit)
            }
            0x62 => (b'0', b'0'),
            0x63 => (b'.', b'.'),
            _ => return None,
        };
        Some(if shift { shifted } else { normal })
    }
}
