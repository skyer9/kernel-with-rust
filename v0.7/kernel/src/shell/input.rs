//! 셸의 입력. 시리얼과 USB 키보드를 같은 방식으로 다룬다.

use crate::drivers::{uart_pl011::Pl011, usb::keyboard::Keyboard};
use crate::process::Handle;
use crate::task;
use alloc::collections::VecDeque;
use core::time::Duration;

/// 입력이 있는지 확인하는 간격.
pub const POLL_INTERVAL: Duration = Duration::from_millis(1);

pub const CTRL_C: u8 = 0x03;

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
    /// 프로그램이 읽지 않고 끝나서 셸이 읽을 글자.
    pending: VecDeque<u8>,
    /// 직전 바이트가 '\r'이었는지.
    after_cr: bool,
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
            after_cr: false,
        }
    }

    /// 입력을 프로그램에 전달한다. Ctrl+C가 입력되었으면 `true`.
    pub fn forward(&mut self, process: &Handle) -> bool {
        // 셸이 아직 읽지 않은 입력부터 전달한다.
        while let Some(byte) = self.poll_byte() {
            if byte == CTRL_C {
                // 그 전에 입력한 것은 버린다. 셸이 명령으로 실행하면 안 된다.
                process.take_input();
                return true;
            }
            process.send_input(byte);
        }
        false
    }

    /// 프로그램이 읽지 않은 입력을 되돌려 받는다.
    pub fn put_back(&mut self, bytes: VecDeque<u8>) {
        self.pending.extend(bytes);
    }

    /// 줄 끝은 장치마다 다르다('\r', '\n', "\r\n"). 여기서 모두 '\n' 하나로 바꾼다.
    fn poll_devices(&mut self) -> Option<u8> {
        let byte = self
            .serial
            .poll_byte()
            .or_else(|| self.keyboard.as_mut()?.poll_byte())?;
        let after_cr = core::mem::replace(&mut self.after_cr, byte == b'\r');
        match byte {
            b'\n' if after_cr => None,
            b'\r' => Some(b'\n'),
            _ => Some(byte),
        }
    }
}

impl InputDevice for Input {
    fn poll_byte(&mut self) -> Option<u8> {
        self.pending.pop_front().or_else(|| self.poll_devices())
    }
}
