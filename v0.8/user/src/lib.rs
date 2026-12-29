//! 프로그램이 쓰는 라이브러리: 시작 코드, 시스템 콜, `println!`.
//!
//! 프로그램은 EL0에서 실행되므로 장치나 커널 메모리에 접근할 수 없다.
//! 필요한 일은 모두 시스템 콜로 커널에 부탁한다.

#![no_std]

#[path = "../../abi.rs"]
mod abi;

pub use abi::Error;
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

fn syscall(call: Syscall, arguments: [u64; 3]) -> Result<u64, Error> {
    let result: i64;
    // SAFETY: 커널은 x0과, `Read`에 넘긴 버퍼만 바꾼다. 커널이 메모리를 읽고 쓰므로 nomem을 쓰지
    // 않는다.
    unsafe {
        asm!(
            "svc #0",
            in("x8") call as u64,
            inlateout("x0") arguments[0] => result,
            in("x1") arguments[1],
            in("x2") arguments[2],
            options(nostack)
        );
    }
    if result >= 0 {
        return Ok(result as u64);
    }
    let errors = [
        Error::BadAddress,
        Error::NotText,
        Error::BadNumber,
        Error::TooMany,
        Error::NotFound,
        Error::NotAllowed,
        Error::TooLarge,
        Error::BadName,
        Error::CardFull,
        Error::Card,
        Error::NotProgram,
        Error::OutOfMemory,
        Error::Stopped,
    ];
    let error = errors.into_iter().find(|error| *error as i64 == result);
    Err(error.unwrap_or(Error::UnknownCall))
}

pub fn exit(code: i32) -> ! {
    let _ = syscall(Syscall::Exit, [code as u64, 0, 0]);
    unreachable!()
}

/// 문자열의 앞부분을 출력하고, 출력한 바이트 수를 돌려준다.
pub fn write(text: &str) -> Result<usize, Error> {
    write_raw(text.as_ptr().addr(), text.len())
}

/// 주소를 검사하지 않고 커널에 넘긴다. 검사는 커널이 한다.
pub fn write_raw(address: usize, len: usize) -> Result<usize, Error> {
    syscall(Syscall::Write, [abi::OUTPUT, address as u64, len as u64])
        .map(|written| written as usize)
}

/// 입력된 글자를 기다렸다가 버퍼에 넣는다. 0이면 입력을 받을 수 없는 상태이다.
pub fn read(buffer: &mut [u8]) -> Result<usize, Error> {
    read_raw(buffer.as_mut_ptr().addr(), buffer.len())
}

/// 주소를 검사하지 않고 커널에 넘긴다. 검사는 커널이 한다.
///
/// 커널은 이 프로그램이 쓸 수 있는 메모리에만 쓴다. 그래도 다른 변수의 주소를 넘기면 그 변수가
/// 바뀌므로, `read()`를 쓰는 것이 좋다.
pub fn read_raw(address: usize, len: usize) -> Result<usize, Error> {
    syscall(Syscall::Read, [abi::INPUT, address as u64, len as u64]).map(|count| count as usize)
}

/// Enter를 누를 때까지 한 줄을 입력받는다. 입력을 받을 수 없으면 `None`.
pub fn read_line(buffer: &mut [u8]) -> Option<&str> {
    const BACKSPACE: u8 = 0x08;
    const DELETE: u8 = 0x7f;
    let mut len = 0;
    loop {
        let mut byte = [0];
        if read(&mut byte) != Ok(1) {
            return None;
        }
        match byte[0] {
            b'\n' => break,
            BACKSPACE | DELETE if len > 0 => {
                len -= 1;
                let _ = write("\x08 \x08");
            }
            byte @ b' '..=b'~' if len < buffer.len() => {
                buffer[len] = byte;
                len += 1;
                // 입력한 글자를 화면에 보여 준다.
                let _ = write(core::str::from_utf8(&[byte]).unwrap_or(""));
            }
            _ => {}
        }
    }
    let _ = write("\n");
    core::str::from_utf8(&buffer[..len]).ok()
}

/// 카드의 파일. 여는 동안에는 메모리에 있고, 한 번에 네 개까지, 256KB까지 열 수 있다.
pub struct File {
    number: u64,
}

impl File {
    /// 읽기로 연다.
    pub fn open(path: &str) -> Result<Self, Error> {
        Self::open_as(path, abi::OPEN_READ)
    }

    /// 새 파일을 만든다. 이미 있으면 내용을 모두 바꾼다. `data` 폴더에만 만들 수 있다.
    /// `close()`를 부를 때 카드에 저장된다.
    pub fn create(path: &str) -> Result<Self, Error> {
        Self::open_as(path, abi::OPEN_WRITE)
    }

    fn open_as(path: &str, mode: u64) -> Result<Self, Error> {
        let [address, len] = address_of(path);
        syscall(Syscall::Open, [address, len, mode]).map(|number| Self { number })
    }

    /// 이어서 읽고, 읽은 바이트 수를 돌려준다. 0이면 파일의 끝이다.
    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        let address = buffer.as_mut_ptr().addr() as u64;
        syscall(Syscall::Read, [self.number, address, buffer.len() as u64]).map(|n| n as usize)
    }

    /// 끝까지 읽는다. `buffer`에 다 들어가지 않으면 오류이다.
    pub fn read_all<'a>(&mut self, buffer: &'a mut [u8]) -> Result<&'a [u8], Error> {
        let mut len = 0;
        while len < buffer.len() {
            match self.read(&mut buffer[len..])? {
                0 => return Ok(&buffer[..len]),
                count => len += count,
            }
        }
        match self.read(&mut [0])? {
            0 => Ok(buffer),
            _ => Err(Error::TooLarge),
        }
    }

    pub fn write_all(&mut self, mut data: &[u8]) -> Result<(), Error> {
        while !data.is_empty() {
            let address = data.as_ptr().addr() as u64;
            let count = syscall(Syscall::Write, [self.number, address, data.len() as u64])?;
            data = &data[count as usize..];
        }
        Ok(())
    }

    /// 저장하고 닫는다. 부르지 않아도 변수가 사라질 때 닫히지만, 그때는 저장에 실패해도 알 수 없다.
    pub fn close(self) -> Result<(), Error> {
        let number = self.number;
        core::mem::forget(self);
        syscall(Syscall::Close, [number, 0, 0]).map(|_| ())
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = syscall(Syscall::Close, [self.number, 0, 0]);
    }
}

pub fn remove(path: &str) -> Result<(), Error> {
    let [address, len] = address_of(path);
    syscall(Syscall::Remove, [address, len, 0]).map(|_| ())
}

/// 실행한 프로그램. 이 프로그램이 먼저 끝나면 함께 끝난다.
pub struct Child {
    pub id: u64,
}

/// 카드의 프로그램을 실행한다. `line`은 셸의 `run` 뒤에 쓰는 것과 같다. (예: "hello Pi")
pub fn run(line: &str) -> Result<Child, Error> {
    let [address, len] = address_of(line);
    syscall(Syscall::Run, [address, len, 0]).map(|id| Child { id })
}

impl Child {
    /// 끝날 때까지 기다리고 종료 코드를 돌려준다.
    pub fn wait(self) -> Result<i32, Error> {
        syscall(Syscall::Wait, [self.id, 0, 0]).map(|code| code as i32)
    }
}

fn address_of(text: &str) -> [u64; 2] {
    [text.as_ptr().addr() as u64, text.len() as u64]
}

pub fn sleep(duration: Duration) {
    let _ = syscall(Syscall::Sleep, [duration.as_nanos() as u64, 0, 0]);
}

pub fn yield_now() {
    let _ = syscall(Syscall::Yield, [0; 3]);
}

pub fn task_id() -> u64 {
    syscall(Syscall::TaskId, [0; 3]).unwrap_or(0)
}

/// 부팅 후 흐른 시간.
pub fn uptime() -> Duration {
    Duration::from_nanos(syscall(Syscall::Uptime, [0; 3]).unwrap_or(0))
}

/// 출력할 내용을 모았다가 한 번에 보낸다. 조각마다 시스템 콜을 부르면 느리고,
/// 다른 태스크의 출력이 줄 중간에 끼어든다.
struct Output {
    buffer: [u8; abi::MAX_OUTPUT],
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
        buffer: [0; abi::MAX_OUTPUT],
        len: 0,
    };
    let _ = output.write_fmt(args);
    output.flush();
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => { $crate::_print(format_args!($($arg)*)) };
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
