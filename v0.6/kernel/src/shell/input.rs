//! 셸의 입력. 시리얼과 USB 키보드를 같은 방식으로 다룬다.

use crate::drivers::{uart_pl011::Pl011, usb::keyboard::Keyboard};
use crate::task;
use alloc::collections::VecDeque;
use core::time::Duration;

/// 입력이 있는지 확인하는 간격.
pub const POLL_INTERVAL: Duration = Duration::from_millis(1);

pub const CTRL_C: u8 = 0x03;
const MAX_PENDING: usize = 1024;

/// 문자를 하나씩 입력하는 장치.
pub trait InputDevice {
    /// 입력된 문자가 있으면 꺼낸다. 기다리지 않는다.
    fn poll_byte(&mut self) -> Option<u8>;

    /// 입력이 들어올 때까지 기다린다.
    fn read_byte(&mut self) -> u8 {
        loop {
            if let Some(byte) = self.poll_byte() {
                return byte;
            }
            task::sleep(POLL_INTERVAL);
        }
    }
}

impl InputDevice for Pl011 {
    fn poll_byte(&mut self) -> Option<u8> {
        Pl011::read_byte()
    }
}

/// 셸에서 쓰는 USB 키보드.
pub struct ShellKeyboard {
    pub keyboard: Keyboard,
    /// 오류를 이미 알렸는지. 키보드가 뽑히면 오류가 계속되므로 한 번만 알린다.
    error_reported: bool,
}

impl InputDevice for ShellKeyboard {
    fn poll_byte(&mut self) -> Option<u8> {
        match self.keyboard.poll() {
            Ok(Some(byte)) => {
                self.error_reported = false;
                Some(byte)
            }
            Ok(None) => None,
            Err(e) => {
                if !self.error_reported {
                    self.error_reported = true;
                    println!("\nkeyboard error: {e}");
                }
                None
            }
        }
    }
}

/// 연결된 모든 입력 장치. 어느 쪽으로 입력해도 된다.
pub struct Input {
    serial: Pl011,
    pub keyboard: Option<ShellKeyboard>,
    /// 프로그램이 실행되는 동안 입력된 글자. 끝난 뒤에 셸이 읽는다.
    pending: VecDeque<u8>,
}

impl Input {
    pub fn new(keyboard: Option<Keyboard>) -> Self {
        Self {
            serial: Pl011,
            keyboard: keyboard.map(|keyboard| ShellKeyboard {
                keyboard,
                error_reported: false,
            }),
            pending: VecDeque::new(),
        }
    }

    /// 프로그램이 실행되는 동안 부른다. Ctrl+C가 입력되었으면 `true`.
    /// 다른 글자는 나중에 읽을 수 있게 보관한다.
    pub fn is_interrupted(&mut self) -> bool {
        while let Some(byte) = self.poll_devices() {
            if byte == CTRL_C {
                self.pending.clear();
                return true;
            }
            if self.pending.len() < MAX_PENDING {
                self.pending.push_back(byte);
            }
        }
        false
    }

    fn poll_devices(&mut self) -> Option<u8> {
        self.serial
            .poll_byte()
            .or_else(|| self.keyboard.as_mut()?.poll_byte())
    }
}

impl InputDevice for Input {
    fn poll_byte(&mut self) -> Option<u8> {
        self.pending.pop_front().or_else(|| self.poll_devices())
    }
}
