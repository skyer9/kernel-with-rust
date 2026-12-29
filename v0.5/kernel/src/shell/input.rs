//! 셸의 입력. 시리얼과 USB 키보드를 같은 방식으로 다룬다.

use crate::drivers::{uart_pl011::Pl011, usb::keyboard::Keyboard};
use crate::task;
use core::time::Duration;

/// 입력이 있는지 확인하는 간격.
pub const POLL_INTERVAL: Duration = Duration::from_millis(1);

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
}

impl Input {
    pub fn new(keyboard: Option<Keyboard>) -> Self {
        Self {
            serial: Pl011,
            keyboard: keyboard.map(|keyboard| ShellKeyboard {
                keyboard,
                error_reported: false,
            }),
        }
    }
}

impl InputDevice for Input {
    fn poll_byte(&mut self) -> Option<u8> {
        self.serial
            .poll_byte()
            .or_else(|| self.keyboard.as_mut()?.poll_byte())
    }
}
