//! `print!` / `println!` 매크로. 지금은 UART로만 출력한다.
//! (v0.2에서 프레임버퍼 콘솔이 추가된다.)

use crate::drivers::uart_pl011::Pl011;
use core::fmt::{self, Write};

#[doc(hidden)]
pub fn _print(args: fmt::Arguments) {
    let _ = Pl011.write_fmt(args);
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
