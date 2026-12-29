//! `print!` / `println!` 매크로. UART와 화면(준비된 경우) 양쪽으로 출력한다.

mod font;
mod screen;

use crate::drivers::{framebuffer::Framebuffer, mailbox, uart_pl011::Pl011};
use crate::smp;
use crate::sync::Lock;
use core::fmt::{self, Write};
use core::time::Duration;
use screen::Screen;

const SCREEN_WIDTH: u32 = 1024;
const SCREEN_HEIGHT: u32 = 768;

/// 오류 메시지를 출력할 때 다른 출력이 끝나기를 기다리는 시간.
const EMERGENCY_TIMEOUT: Duration = Duration::from_millis(100);

/// 화면 콘솔. 여러 태스크의 출력이 섞이지 않도록, 시리얼로 출력할 때도 이 락을 잡는다.
static SCREEN: Lock<Option<Screen>> = Lock::new(None);

/// 화면을 켠다. 성공하면 이후의 출력이 화면에도 나온다.
pub fn init_screen() -> Result<(), mailbox::Error> {
    let screen = Screen::new(Framebuffer::new(SCREEN_WIDTH, SCREEN_HEIGHT)?);
    SCREEN.with(|slot| *slot = Some(screen));
    Ok(())
}

#[doc(hidden)]
pub fn _print(args: fmt::Arguments) {
    if smp::has_failed() {
        // 출력하던 중에 오류가 났다면 락이 풀리지 않는다. 그때는 시리얼로만 출력한다.
        if SCREEN
            .try_with(EMERGENCY_TIMEOUT, |screen| write(screen, args))
            .is_none()
        {
            let _ = Pl011.write_fmt(args);
        }
    } else {
        SCREEN.with(|screen| write(screen, args));
    }
}

fn write(screen: &mut Option<Screen>, args: fmt::Arguments) {
    // 화면 쪽에 문제가 생겨도 기록이 남도록 UART에 먼저 쓴다.
    let _ = Pl011.write_fmt(args);
    if let Some(screen) = screen {
        let _ = screen.write_fmt(args);
    }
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
