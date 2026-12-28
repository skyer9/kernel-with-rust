//! 콘솔 입출력. `print!` / `println!`은 UART와 화면(준비된 경우) 양쪽으로 출력하고,
//! 입력은 지금은 UART에서만 받는다.

mod font;
mod screen;

use crate::drivers::{framebuffer::Framebuffer, mailbox, uart_pl011::Pl011};
use core::cell::UnsafeCell;
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicBool, Ordering};
use screen::Screen;

const SCREEN_WIDTH: u32 = 1024;
const SCREEN_HEIGHT: u32 = 768;

/// 전역 화면 콘솔.
///
/// MMU가 꺼져 있으면 락에 필요한 원자적 읽기-쓰기 명령(ldxr/stxr)을 믿을 수 없다.
/// 지금은 코어 하나만 쓰고 인터럽트도 없으므로, 단순한 읽기/쓰기로 재진입만 막는다.
/// 재진입은 화면에 그리던 중 패닉이 나서 `println!`이 다시 불릴 때 생긴다.
struct GlobalScreen {
    in_use: AtomicBool,
    screen: UnsafeCell<Option<Screen>>,
}

// SAFETY: 코어 0만 실행되고 인터럽트를 쓰지 않으므로 동시에 접근할 수 없다.
unsafe impl Sync for GlobalScreen {}

static SCREEN: GlobalScreen = GlobalScreen {
    in_use: AtomicBool::new(false),
    screen: UnsafeCell::new(None),
};

impl GlobalScreen {
    /// 이미 사용 중이면 아무것도 하지 않는다.
    fn with(&self, f: impl FnOnce(&mut Option<Screen>)) {
        if self.in_use.load(Ordering::Relaxed) {
            return;
        }
        self.in_use.store(true, Ordering::Relaxed);
        // SAFETY: in_use로 재진입을 막았으므로 가변 참조는 하나뿐이다.
        f(unsafe { &mut *self.screen.get() });
        self.in_use.store(false, Ordering::Relaxed);
    }
}

/// 화면을 켠다. 성공하면 이후의 출력이 화면에도 나온다.
pub fn init_screen() -> Result<(), mailbox::Error> {
    let screen = Screen::new(Framebuffer::new(SCREEN_WIDTH, SCREEN_HEIGHT)?);
    SCREEN.with(|slot| *slot = Some(screen));
    Ok(())
}

/// 입력이 들어올 때까지 기다렸다가 한 바이트를 돌려준다.
pub fn read_byte() -> u8 {
    loop {
        if let Some(byte) = Pl011::read_byte() {
            return byte;
        }
        core::hint::spin_loop();
    }
}

#[doc(hidden)]
pub fn _print(args: fmt::Arguments) {
    // 화면 쪽에 문제가 생겨도 기록이 남도록 UART에 먼저 쓴다.
    let _ = Pl011.write_fmt(args);
    SCREEN.with(|slot| {
        if let Some(screen) = slot {
            let _ = screen.write_fmt(args);
        }
    });
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => ($crate::console::_print(format_args!($($arg)*)));
}

#[macro_export]
macro_rules! println {
    () => ($crate::print!("\n"));
    ($($arg:tt)*) => ($crate::console::_print(format_args!("{}\n", format_args!($($arg)*))));
}
