//! 프로세스: 자기만의 주소 공간을 가지고 EL0에서 실행되는 태스크.

mod elf;
mod programs;

use crate::arch::address_space::{Access, AddressSpace, USER_END};
use crate::arch::exceptions::ExceptionContext;
use crate::arch::mmu::PAGE_SIZE;
use crate::sync::Lock;
use crate::task;
use alloc::sync::Arc;
use core::fmt;
use elf::Error as ElfError;
pub use programs::{PROGRAMS, Program};

const STACK_PAGES: usize = 16;
/// 스택은 프로그램의 주소 범위 끝에 둔다. 그 아래는 비어 있어, 넘치면 예외가 난다.
const STACK_START: usize = USER_END - STACK_PAGES * PAGE_SIZE;

/// 프로그램이 어떻게 끝났는지.
#[derive(Clone, Copy)]
pub enum Outcome {
    Exited(i32),
    /// 금지된 일을 해서 커널이 끝냈다.
    Faulted,
    /// 사용자가 끝냈다.
    Killed,
}

/// 스케줄러가 태스크와 함께 보관하는 것. 태스크가 끝나면 함께 해제된다.
pub struct Process {
    pub space: AddressSpace,
    outcome: Arc<Lock<Option<Outcome>>>,
}

impl Process {
    pub fn finish(self, outcome: Outcome) {
        // 메모리를 먼저 돌려준 뒤에 알린다.
        drop(self.space);
        self.outcome.with(|slot| *slot = Some(outcome));
    }
}

/// 실행한 쪽이 결과를 기다릴 때 쓴다.
pub struct Handle {
    pub id: u32,
    outcome: Arc<Lock<Option<Outcome>>>,
}

impl Handle {
    /// 끝났으면 결과를 돌려준다. 기다리지 않는다.
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome.with(|slot| *slot)
    }
}

pub enum Error {
    Elf(ElfError),
    ArgumentTooLong,
    TooManyTasks,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Elf(ElfError::NotExecutable) => "not an AArch64 executable",
            Self::Elf(ElfError::Truncated) => "the file is truncated",
            Self::Elf(ElfError::BadSegment) => "bad address or permission in the file",
            Self::ArgumentTooLong => "the argument is too long",
            Self::TooManyTasks => "too many tasks",
        })
    }
}

/// 프로그램을 메모리에 올리고 태스크로 만든다.
pub fn start(program: &Program, argument: &str) -> Result<Handle, Error> {
    let mut space = AddressSpace::new();
    let entry = elf::load(program.elf, &mut space).map_err(Error::Elf)?;

    for i in 0..STACK_PAGES - 1 {
        map_stack(&mut space, STACK_START + i * PAGE_SIZE, &[])?;
    }
    // 인자는 스택의 마지막 페이지에 두고, 스택은 그 바로 아래에서 시작한다.
    let argument_page = USER_END - PAGE_SIZE;
    if argument.len() > PAGE_SIZE {
        return Err(Error::ArgumentTooLong);
    }
    map_stack(&mut space, argument_page, argument.as_bytes())?;

    let arguments = [argument_page as u64, argument.len() as u64];
    let context = ExceptionContext::user(entry, arguments, argument_page);
    let outcome = Arc::new(Lock::new(None));
    let process = Process {
        space,
        outcome: outcome.clone(),
    };
    let id = task::add_process(program.name, context, process).map_err(|_| Error::TooManyTasks)?;
    Ok(Handle { id, outcome })
}

fn map_stack(space: &mut AddressSpace, address: usize, data: &[u8]) -> Result<(), Error> {
    space
        .map(address, Access::Write, data)
        // 프로그램이 스택 자리까지 차지할 만큼 큰 경우이다.
        .map_err(|_| Error::Elf(ElfError::BadSegment))
}

/// 프로그램이 금지된 일을 했을 때 예외 처리기에서 불린다. 그 프로그램만 끝낸다.
pub fn handle_fault(context: &mut ExceptionContext) {
    println!(
        "[PROGRAM STOPPED] {}: {}",
        task::current_name(),
        context.cause()
    );
    println!("  instruction    : {:#x}", context.instruction_address());
    if let Some(address) = context.fault_address() {
        println!("  memory address : {address:#x}");
        if (STACK_START - PAGE_SIZE..STACK_START).contains(&address) {
            println!("  note           : the stack has overflowed");
        }
    }
    task::finish_current(context, Outcome::Faulted);
}
