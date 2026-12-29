//! 프로세스: 자기만의 주소 공간을 가지고 EL0에서 실행되는 태스크.

mod elf;

use crate::arch::address_space::{Access, AddressSpace, USER_END};
use crate::arch::exceptions::ExceptionContext;
use crate::arch::mmu::PAGE_SIZE;
use crate::sync::Lock;
use crate::task;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::fmt;
use elf::Error as ElfError;

const STACK_PAGES: usize = 16;
/// 스택은 프로그램의 주소 범위 끝에 둔다. 그 아래는 비어 있어, 넘치면 예외가 난다.
const STACK_START: usize = USER_END - STACK_PAGES * PAGE_SIZE;

const MAX_INPUT: usize = 1024;

/// 프로그램이 어떻게 끝났는지.
#[derive(Clone, Copy)]
pub enum Outcome {
    Exited(i32),
    /// 금지된 일을 해서 커널이 끝냈다.
    Faulted,
    /// 사용자가 끝냈다.
    Killed,
}

/// 프로그램과 그것을 실행한 셸이 함께 쓰는 정보.
pub struct Shared {
    outcome: Lock<Option<Outcome>>,
    /// 프로그램이 아직 읽지 않은 입력. 입력을 받지 않는 프로그램이면 없다.
    input: Option<Lock<VecDeque<u8>>>,
}

impl Shared {
    /// 입력을 `buffer`에 넣고 그 수를 돌려준다. 아직 입력이 없으면 `None`.
    pub fn read_input(&self, buffer: &mut [u8]) -> Option<usize> {
        let Some(input) = &self.input else {
            return Some(0);
        };
        input.with(|input| {
            let count = input.len().min(buffer.len());
            for (slot, byte) in buffer.iter_mut().zip(input.drain(..count)) {
                *slot = byte;
            }
            (count > 0).then_some(count)
        })
    }
}

/// 스케줄러가 태스크와 함께 보관하는 것. 태스크가 끝나면 함께 해제된다.
pub struct Process {
    pub space: AddressSpace,
    pub shared: Arc<Shared>,
}

impl Process {
    pub fn finish(self, outcome: Outcome) {
        // 메모리를 먼저 돌려준 뒤에 알린다.
        drop(self.space);
        self.shared.outcome.with(|slot| *slot = Some(outcome));
    }
}

/// 실행한 쪽이 결과를 기다리고 입력을 전달할 때 쓴다.
pub struct Handle {
    pub id: u32,
    shared: Arc<Shared>,
}

impl Handle {
    /// 끝났으면 결과를 돌려준다. 기다리지 않는다.
    pub fn outcome(&self) -> Option<Outcome> {
        self.shared.outcome.with(|slot| *slot)
    }

    /// 프로그램에 입력을 전달한다. 너무 많이 밀려 있으면 버린다.
    pub fn send_input(&self, byte: u8) {
        if let Some(input) = &self.shared.input {
            input.with(|input| {
                if input.len() < MAX_INPUT {
                    input.push_back(byte);
                }
            });
        }
    }

    /// 프로그램이 읽지 않고 남긴 입력.
    pub fn take_input(&self) -> VecDeque<u8> {
        match &self.shared.input {
            Some(input) => input.with(core::mem::take),
            None => VecDeque::new(),
        }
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

/// 실행 파일의 내용(`elf`)을 메모리에 올리고 태스크로 만든다.
/// `interactive`이면 프로그램이 입력을 받을 수 있다.
pub fn start(name: &str, elf: &[u8], argument: &str, interactive: bool) -> Result<Handle, Error> {
    let mut space = AddressSpace::new();
    let entry = elf::load(elf, &mut space).map_err(Error::Elf)?;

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
    let shared = Arc::new(Shared {
        outcome: Lock::new(None),
        input: interactive.then(|| Lock::new(VecDeque::new())),
    });
    let process = Process {
        space,
        shared: shared.clone(),
    };
    let id = task::add_process(name, context, process).map_err(|_| Error::TooManyTasks)?;
    Ok(Handle { id, shared })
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
