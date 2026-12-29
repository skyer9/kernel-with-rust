//! 시스템 콜: 프로그램이 `svc` 명령으로 커널에 부탁하는 일. 약속은 v0.6/abi.rs에 있다.
//!
//! 프로그램이 넘긴 값은 믿을 수 없다. 특히 주소는 그 프로그램이 읽을 수 있는 곳인지 확인해야
//! 한다. 확인하지 않으면 프로그램이 커널을 시켜 커널 메모리를 출력할 수 있다.

#[path = "../../abi.rs"]
mod abi;

use crate::arch::address_space::user_can_read;
use crate::arch::exceptions::ExceptionContext;
use crate::arch::mmu::PAGE_SIZE;
use crate::arch::timer;
use crate::process::Outcome;
use crate::task;
use abi::Syscall;
use core::time::Duration;

/// 예외 처리기에서 불린다. 인터럽트가 꺼져 있으므로 오래 걸리는 일은 하지 않는다.
pub fn handle(context: &mut ExceptionContext) {
    let (number, [first, second]) = context.syscall();
    let calls = [
        Syscall::Exit,
        Syscall::Write,
        Syscall::Sleep,
        Syscall::Yield,
        Syscall::TaskId,
        Syscall::Uptime,
    ];
    let Some(call) = calls.into_iter().find(|call| *call as u64 == number) else {
        context.set_result(abi::ERROR_UNKNOWN_CALL);
        return;
    };
    // 태스크가 바뀌면 context는 다른 태스크의 것이 된다. 그러므로 결과를 먼저 적는다.
    match call {
        Syscall::Exit => task::finish_current(context, Outcome::Exited(first as i32)),
        Syscall::Write => context.set_result(write(first as usize, second as usize)),
        Syscall::Sleep => {
            context.set_result(0);
            task::sleep_current(context, Duration::from_nanos(first));
        }
        Syscall::Yield => {
            context.set_result(0);
            task::yield_current(context);
        }
        Syscall::TaskId => context.set_result(i64::from(task::current_id())),
        Syscall::Uptime => context.set_result(timer::uptime().as_nanos() as i64),
    }
}

fn write(address: usize, len: usize) -> i64 {
    let len = len.min(abi::MAX_WRITE);
    let Some(bytes) = user_bytes(address, len) else {
        return abi::ERROR_BAD_ADDRESS;
    };
    let text = match core::str::from_utf8(bytes) {
        Ok(text) => text,
        // 최대 길이에서 잘려 마지막 글자가 불완전할 수 있다. 온전한 부분만 출력한다.
        Err(e) if e.valid_up_to() > 0 => {
            core::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or("")
        }
        Err(_) => return abi::ERROR_NOT_TEXT,
    };
    print!("{text}");
    text.len() as i64
}

/// 프로그램의 메모리를 읽는다. 프로그램이 읽을 수 없는 곳이 섞여 있으면 `None`.
fn user_bytes<'a>(address: usize, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    let last = address.checked_add(len - 1)?;
    // 권한은 페이지마다 다르므로, 걸쳐 있는 페이지를 모두 확인한다.
    let readable =
        (address / PAGE_SIZE..=last / PAGE_SIZE).all(|page| user_can_read(page * PAGE_SIZE));
    // SAFETY: 읽을 수 있는 것을 확인했다. 처리가 끝날 때까지 이 프로그램은 실행되지 않으므로
    // 내용도 바뀌지 않는다.
    readable.then(|| unsafe { core::slice::from_raw_parts(address as *const u8, len) })
}
