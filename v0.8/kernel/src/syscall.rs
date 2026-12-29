//! 시스템 콜: 프로그램이 `svc` 명령으로 커널에 부탁하는 일. 약속은 v0.8/abi.rs에 있다.
//!
//! 프로그램이 넘긴 값은 믿을 수 없다. 특히 주소는 그 프로그램이 쓸 수 있는 곳인지 확인해야
//! 한다. 확인하지 않으면 프로그램이 커널을 시켜 커널 메모리를 출력할 수 있다.

#[path = "../../abi.rs"]
mod abi;

use crate::arch::address_space::{user_can_read, user_can_write};
use crate::arch::exceptions::ExceptionContext;
use crate::arch::mmu::PAGE_SIZE;
use crate::arch::timer;
use crate::fs::fat32;
use crate::process::{self, Done, File, MAX_FILE_SIZE, Outcome, Parent, Shared};
use crate::{storage, task};
use abi::{Error, Syscall};
use alloc::string::String;
use alloc::sync::Arc;
use core::task::Poll;
use core::time::Duration;

/// 표의 첫 칸이 쓰는 파일 번호. 그 앞은 입력과 출력이다.
const FIRST_FILE: u64 = 2;
/// `Read`나 `Write` 한 번에 옮기는 최대 바이트 수.
const MAX_TRANSFER: usize = 4096;
const MAX_PATH: usize = 256;
/// 기다리는 프로그램이 다시 확인하는 간격.
const POLL_INTERVAL: Duration = Duration::from_millis(1);

type Result<T> = core::result::Result<T, Error>;

/// 예외 처리기에서 불린다. 인터럽트가 꺼져 있으므로 오래 걸리는 일은 하지 않는다.
pub fn handle(context: &mut ExceptionContext) {
    let (number, [first, second, third]) = context.syscall();
    let calls = [
        Syscall::Exit,
        Syscall::Write,
        Syscall::Sleep,
        Syscall::Yield,
        Syscall::TaskId,
        Syscall::Uptime,
        Syscall::Read,
        Syscall::Open,
        Syscall::Close,
        Syscall::Remove,
        Syscall::Run,
        Syscall::Wait,
    ];
    let Some(call) = calls.into_iter().find(|call| *call as u64 == number) else {
        context.set_result(Error::UnknownCall as i64);
        return;
    };
    let Some(shared) = task::current_shared() else {
        return;
    };
    // 태스크가 바뀌면 context는 다른 태스크의 것이 된다. 그러므로 결과를 먼저 적는다.
    let result = match call {
        Syscall::Exit => {
            // finish_current()는 다른 태스크로 넘어가므로 여기서 놓는다.
            drop(shared);
            task::finish_current(context, Outcome::Exited(first as i32));
            return;
        }
        Syscall::Sleep => {
            context.set_result(0);
            task::sleep_current(context, Duration::from_nanos(first));
            return;
        }
        Syscall::Yield => {
            context.set_result(0);
            task::yield_current(context);
            return;
        }
        Syscall::TaskId => Poll::Ready(Ok(u64::from(task::current_id()))),
        Syscall::Uptime => Poll::Ready(Ok(timer::uptime().as_nanos() as u64)),
        Syscall::Write => Poll::Ready(write(&shared, first, second as usize, third as usize)),
        Syscall::Read => read(&shared, first, second as usize, third as usize),
        Syscall::Open => with_card(&shared, || {
            open(&shared, first as usize, second as usize, third)
        }),
        Syscall::Close => with_card(&shared, || close(&shared, first)),
        Syscall::Remove => with_card(&shared, || remove(&shared, first as usize, second as usize)),
        Syscall::Run => with_card(&shared, || run(&shared, first as usize, second as usize)),
        Syscall::Wait => wait(&shared, first),
    };
    match result {
        Poll::Ready(Ok(value)) => context.set_result(value as i64),
        Poll::Ready(Err(error)) => context.set_result(error as i64),
        // 처리기 안에서는 기다릴 수 없다. 잠깐 쉬었다가 프로그램이 다시 부르게 한다.
        Poll::Pending => {
            context.retry_syscall();
            task::sleep_current(context, POLL_INTERVAL);
        }
    }
}

/// 카드가 필요한 시스템 콜. 처음 불렸을 때만 `start`로 일을 맡기고, 다시 불렸을 때는 결과를
/// 확인한다. `start`가 값을 돌려주면 카드가 필요 없었던 것이다.
fn with_card(
    shared: &Arc<Shared>,
    start: impl FnOnce() -> Result<Option<u64>>,
) -> Poll<Result<u64>> {
    if !shared.is_waiting() {
        return match start() {
            Ok(Some(value)) => Poll::Ready(Ok(value)),
            Ok(None) => Poll::Pending,
            Err(e) => Poll::Ready(Err(e)),
        };
    }
    let Some(result) = shared.take_result() else {
        return Poll::Pending;
    };
    Poll::Ready(match result {
        Ok(Done::Opened(file)) => add_file(shared, file),
        Ok(Done::Changed) => Ok(0),
        Ok(Done::Started(child)) => {
            let id = child.id;
            shared.add_child(child);
            Ok(u64::from(id))
        }
        Err(e) => Err(error_code(&e)),
    })
}

fn open(shared: &Arc<Shared>, address: usize, len: usize, mode: u64) -> Result<Option<u64>> {
    let path = user_string(address, len)?;
    if !shared.has_free_file() {
        return Err(Error::TooMany);
    }
    match mode {
        abi::OPEN_READ => {
            shared.submit(move |storage| {
                let content = storage.read(&path, MAX_FILE_SIZE)?;
                Ok(Done::Opened(File::Reading {
                    content,
                    position: 0,
                }))
            });
            Ok(None)
        }
        abi::OPEN_WRITE => {
            storage::check_writable(&path).map_err(|e| error_code(&e))?;
            let content = alloc::vec::Vec::new();
            add_file(shared, File::Writing { path, content }).map(Some)
        }
        _ => Err(Error::NotAllowed),
    }
}

fn add_file(shared: &Shared, file: File) -> Result<u64> {
    let index = shared.add_file(file).ok_or(Error::TooMany)?;
    Ok(index as u64 + FIRST_FILE)
}

fn close(shared: &Arc<Shared>, number: u64) -> Result<Option<u64>> {
    match shared.take_file(file_index(number)?) {
        Some(File::Writing { path, content }) => {
            shared.submit(move |storage| {
                storage.write(&path, &content)?;
                Ok(Done::Changed)
            });
            Ok(None)
        }
        Some(File::Reading { .. }) => Ok(Some(0)),
        None => Err(Error::BadNumber),
    }
}

fn remove(shared: &Arc<Shared>, address: usize, len: usize) -> Result<Option<u64>> {
    let path = user_string(address, len)?;
    shared.submit(move |storage| {
        storage.remove(&path)?;
        Ok(Done::Changed)
    });
    Ok(None)
}

fn run(shared: &Arc<Shared>, address: usize, len: usize) -> Result<Option<u64>> {
    let line = user_string(address, len)?;
    if !shared.can_add_child() {
        return Err(Error::TooMany);
    }
    let parent = Parent::Program {
        id: task::current_id(),
        input: shared.input(),
    };
    shared.submit(move |storage| Ok(Done::Started(storage.run(&line, parent)?)));
    Ok(None)
}

fn wait(shared: &Shared, id: u64) -> Poll<Result<u64>> {
    match shared.child_outcome(id) {
        None => Poll::Ready(Err(Error::BadNumber)),
        Some(None) => Poll::Pending,
        Some(Some(Outcome::Exited(code))) => Poll::Ready(Ok(u64::from(code as u32))),
        Some(Some(Outcome::Faulted | Outcome::Killed)) => Poll::Ready(Err(Error::Stopped)),
    }
}

fn write(shared: &Shared, number: u64, address: usize, len: usize) -> Result<u64> {
    if number == abi::OUTPUT {
        return print(address, len);
    }
    let index = file_index(number)?;
    let data = user_bytes(address, len.min(MAX_TRANSFER))?;
    let written = shared.with_file(index, |file| match file {
        File::Writing { content, .. } if content.len() + data.len() > MAX_FILE_SIZE => {
            Err(Error::TooLarge)
        }
        File::Writing { content, .. } => {
            content.extend_from_slice(data);
            Ok(data.len() as u64)
        }
        File::Reading { .. } => Err(Error::NotAllowed),
    });
    written.unwrap_or(Err(Error::BadNumber))
}

fn print(address: usize, len: usize) -> Result<u64> {
    let bytes = user_bytes(address, len.min(abi::MAX_OUTPUT))?;
    let text = match core::str::from_utf8(bytes) {
        Ok(text) => text,
        // 최대 길이에서 잘려 마지막 글자가 불완전할 수 있다. 온전한 부분만 출력한다.
        Err(e) if e.valid_up_to() > 0 => {
            core::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or("")
        }
        Err(_) => return Err(Error::NotText),
    };
    print!("{text}");
    Ok(text.len() as u64)
}

/// 키보드 입력이 아직 없으면 `Pending`.
fn read(shared: &Shared, number: u64, address: usize, len: usize) -> Poll<Result<u64>> {
    let buffer = match user_buffer(address, len.min(MAX_TRANSFER)) {
        Ok([]) => return Poll::Ready(Ok(0)),
        Ok(buffer) => buffer,
        Err(e) => return Poll::Ready(Err(e)),
    };
    if number == abi::INPUT {
        return match shared.read_input(buffer) {
            Some(count) => Poll::Ready(Ok(count as u64)),
            None => Poll::Pending,
        };
    }
    let result = file_index(number).and_then(|index| {
        let count = shared.with_file(index, |file| match file {
            File::Reading { content, position } => {
                let rest = &content[*position..];
                let count = rest.len().min(buffer.len());
                buffer[..count].copy_from_slice(&rest[..count]);
                *position += count;
                Ok(count as u64)
            }
            File::Writing { .. } => Err(Error::NotAllowed),
        });
        count.unwrap_or(Err(Error::BadNumber))
    });
    Poll::Ready(result)
}

fn file_index(number: u64) -> Result<usize> {
    let index = number.checked_sub(FIRST_FILE).ok_or(Error::BadNumber)?;
    usize::try_from(index).map_err(|_| Error::BadNumber)
}

fn error_code(error: &storage::Error) -> Error {
    use fat32::Error as Fat;
    match error {
        storage::Error::Unavailable => Error::Card,
        storage::Error::Protected => Error::NotAllowed,
        storage::Error::File(e) => match e {
            Fat::Device(_) | Fat::NotFat32 | Fat::Corrupted => Error::Card,
            Fat::NotFound => Error::NotFound,
            Fat::NotAFile | Fat::NotADirectory | Fat::ReadOnly => Error::NotAllowed,
            Fat::TooLarge => Error::TooLarge,
            Fat::BadName => Error::BadName,
            Fat::Full => Error::CardFull,
        },
        storage::Error::Program(e) => match e {
            process::Error::Elf(_) => Error::NotProgram,
            process::Error::ArgumentTooLong => Error::TooLarge,
            process::Error::CannotAdd(_) => Error::TooMany,
            process::Error::OutOfMemory => Error::OutOfMemory,
        },
    }
}

/// 프로그램의 메모리에 있는 짧은 문자열을 커널로 복사한다.
fn user_string(address: usize, len: usize) -> Result<String> {
    if len > MAX_PATH {
        return Err(Error::TooLarge);
    }
    let text = core::str::from_utf8(user_bytes(address, len)?).map_err(|_| Error::NotText)?;
    Ok(String::from(text))
}

/// 프로그램의 메모리를 읽는다. 프로그램이 읽을 수 없는 곳이 섞여 있으면 오류이다.
fn user_bytes<'a>(address: usize, len: usize) -> Result<&'a [u8]> {
    if len == 0 {
        return Ok(&[]);
    }
    check_pages(address, len, user_can_read)?;
    // SAFETY: 읽을 수 있는 것을 확인했다. 처리가 끝날 때까지 이 프로그램은 실행되지 않으므로
    // 내용도 바뀌지 않는다.
    Ok(unsafe { core::slice::from_raw_parts(address as *const u8, len) })
}

fn user_buffer<'a>(address: usize, len: usize) -> Result<&'a mut [u8]> {
    if len == 0 {
        return Ok(&mut []);
    }
    check_pages(address, len, user_can_write)?;
    // SAFETY: 이 프로그램이 쓸 수 있는 메모리이고, 처리가 끝날 때까지 프로그램은 실행되지 않는다.
    Ok(unsafe { core::slice::from_raw_parts_mut(address as *mut u8, len) })
}

/// 권한은 페이지마다 다르므로, `address`부터 `len`바이트가 걸쳐 있는 페이지를 모두 확인한다.
fn check_pages(address: usize, len: usize, is_allowed: fn(usize) -> bool) -> Result<()> {
    let last = address.checked_add(len - 1).ok_or(Error::BadAddress)?;
    let mut pages = address / PAGE_SIZE..=last / PAGE_SIZE;
    if pages.all(|page| is_allowed(page * PAGE_SIZE)) {
        Ok(())
    } else {
        Err(Error::BadAddress)
    }
}
