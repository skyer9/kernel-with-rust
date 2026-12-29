//! 프로그램이 쓰는 라이브러리: 시작 코드, 시스템 콜, `println!`.
//!
//! 프로그램은 EL0에서 실행되므로 장치나 커널 메모리에 접근할 수 없다.
//! 필요한 일은 모두 시스템 콜로 커널에 부탁한다.

#![no_std]

#[path = "../../abi.rs"]
mod abi;

use abi::Syscall;
use core::arch::asm;
use core::fmt::{self, Write};
use core::time::Duration;

/// 프로그램의 시작 함수를 정한다. `fn main(argument: &str)` 형태여야 한다.
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        /// 커널이 스택을 준비하고, 입력한 인자의 주소와 길이를 x0, x1에 넣어 준다.
        #[unsafe(no_mangle)]
        extern "C" fn _start(argument: *const u8, len: usize) -> ! {
            // SAFETY: 커널이 넘긴 주소와 길이이고, 셸은 ASCII만 입력받는다.
            let argument = unsafe {
                core::str::from_utf8_unchecked(core::slice::from_raw_parts(argument, len))
            };
            $main(argument);
            $crate::exit(0)
        }
    };
}

/// 커널이 요청을 거절한 이유.
#[derive(Debug, PartialEq)]
pub enum Error {
    UnknownCall,
    BadAddress,
    NotText,
}

fn syscall(call: Syscall, arguments: [u64; 2]) -> Result<u64, Error> {
    let result: i64;
    // SAFETY: 커널은 x0만 바꾼다. 커널이 메모리를 읽으므로 nomem을 쓰지 않는다.
    unsafe {
        asm!(
            "svc #0",
            in("x8") call as u64,
            inlateout("x0") arguments[0] => result,
            in("x1") arguments[1],
            options(nostack)
        );
    }
    match result {
        abi::ERROR_UNKNOWN_CALL => Err(Error::UnknownCall),
        abi::ERROR_BAD_ADDRESS => Err(Error::BadAddress),
        abi::ERROR_NOT_TEXT => Err(Error::NotText),
        value => Ok(value as u64),
    }
}

pub fn exit(code: i32) -> ! {
    let _ = syscall(Syscall::Exit, [code as u64, 0]);
    unreachable!()
}

/// 문자열의 앞부분을 출력하고, 출력한 바이트 수를 돌려준다.
pub fn write(text: &str) -> Result<usize, Error> {
    write_raw(text.as_ptr().addr(), text.len())
}

/// 주소를 검사하지 않고 커널에 넘긴다. 검사는 커널이 한다.
pub fn write_raw(address: usize, len: usize) -> Result<usize, Error> {
    syscall(Syscall::Write, [address as u64, len as u64]).map(|written| written as usize)
}

pub fn sleep(duration: Duration) {
    let _ = syscall(Syscall::Sleep, [duration.as_nanos() as u64, 0]);
}

pub fn yield_now() {
    let _ = syscall(Syscall::Yield, [0; 2]);
}

pub fn task_id() -> u64 {
    syscall(Syscall::TaskId, [0; 2]).unwrap_or(0)
}

/// 부팅 후 흐른 시간.
pub fn uptime() -> Duration {
    Duration::from_nanos(syscall(Syscall::Uptime, [0; 2]).unwrap_or(0))
}

/// 출력할 내용을 모았다가 한 번에 보낸다. 조각마다 시스템 콜을 부르면 느리고,
/// 다른 태스크의 출력이 줄 중간에 끼어든다.
struct Output {
    buffer: [u8; abi::MAX_WRITE],
    len: usize,
}

impl Output {
    fn flush(&mut self) {
        let mut rest = core::str::from_utf8(&self.buffer[..self.len]).unwrap_or("");
        while !rest.is_empty() {
            match write(rest) {
                Ok(written) if written > 0 => rest = &rest[written..],
                _ => break,
            }
        }
        self.len = 0;
    }
}

impl Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        // 글자 하나가 두 번에 나뉘지 않도록 글자 단위로 넣는다.
        for c in text.chars() {
            if self.len + c.len_utf8() > self.buffer.len() {
                self.flush();
            }
            self.len += c.encode_utf8(&mut self.buffer[self.len..]).len();
        }
        Ok(())
    }
}

#[doc(hidden)]
pub fn _print(args: fmt::Arguments) {
    let mut output = Output {
        buffer: [0; abi::MAX_WRITE],
        len: 0,
    };
    let _ = output.write_fmt(args);
    output.flush();
}

#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => { $crate::_print(format_args!("{}\n", format_args!($($arg)*))) };
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("[PROGRAM PANIC] {info}");
    exit(101)
}
