//! 태스크: 코어 수보다 많은 일을 번갈아 실행한다.
//!
//! 태스크마다 스택이 따로 있다. 실행 중이던 태스크의 레지스터를 저장하고 다른 태스크의
//! 값을 되돌리면, CPU는 그 태스크가 멈췄던 곳에서 이어 간다.
//!
//! 전환은 항상 예외 처리 중에 일어난다. 예외가 나면 레지스터가 모두 `ExceptionContext`에
//! 저장되므로, 그 내용만 다른 태스크의 것으로 바꾸면 된다.
//! - 타이머 인터럽트: 시간을 다 쓴 태스크를 강제로 바꾼다.
//! - `svc` 명령: 태스크가 스스로 쉬거나 끝낸다.

mod name;
mod scheduler;

use crate::arch::exceptions::{Call, ExceptionContext};
use crate::arch::{cpu, timer};
use crate::interrupts;
use crate::process::{Outcome, Process, Shared};
use crate::sync::Lock;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::time::Duration;
pub use name::Name;
use scheduler::{Fate, Scheduler};
pub use scheduler::{Info, MAX_TASKS, State};

type Entry = Box<dyn FnOnce() + Send>;

/// 코어들이 함께 쓴다. 어느 코어든 비면 여기서 다음 태스크를 가져간다.
static SCHEDULER: Lock<Scheduler> = Lock::new(Scheduler::new());

/// 태스크를 만들 수 없는 이유.
#[derive(Debug)]
pub enum AddError {
    /// 태스크 수가 한도에 이르렀다.
    TooManyTasks,
    /// 실행을 부탁한 프로그램이 그사이에 끝났다.
    ParentEnded,
}

/// 힙을 준비한 뒤에 한 번만 부른다.
pub fn init() {
    SCHEDULER.with(Scheduler::init);
}

/// `entry`를 실행하는 태스크를 만든다. 함수가 끝나면 태스크도 사라진다.
pub fn spawn(name: &str, entry: impl FnOnce() + Send + 'static) -> Result<(), AddError> {
    let entry: Entry = Box::new(entry);
    // Box<dyn ...>은 주소 두 개로 되어 있어서, 레지스터 하나로 넘기려고 한 번 더 감싼다.
    let argument = Box::into_raw(Box::new(entry));
    let context = |stack_end| {
        ExceptionContext::new(task_main as *const () as usize, argument as u64, stack_end)
    };
    let spawned = SCHEDULER.with(|s| s.add(Name::new(name), None, None, context));
    if spawned.is_err() {
        // SAFETY: 태스크가 만들어지지 않았으므로 이 주소는 여기에만 있다.
        drop(unsafe { Box::from_raw(argument) });
    }
    spawned.map(|_| ())
}

/// 프로그램을 실행하는 태스크를 만들고, 그 번호를 돌려준다.
pub fn add_process(
    name: &str,
    context: ExceptionContext,
    process: Process,
    parent: Option<u32>,
) -> Result<u32, AddError> {
    // 프로그램의 스택은 자기 주소 공간에 있으므로 커널의 스택은 쓰지 않는다.
    SCHEDULER.with(|s| s.add(Name::new(name), Some(process), parent, |_| context))
}

/// 프로그램을 끝낸다. 그런 프로그램이 없으면 `false`. 커널 태스크는 끝낼 수 없다.
/// 락을 잡고 있거나 장치를 쓰는 중일 수 있기 때문이다.
pub fn kill(id: u32) -> bool {
    SCHEDULER.with(|s| s.kill(id))
}

/// 모든 태스크가 처음 실행하는 함수.
extern "C" fn task_main(argument: *mut Entry) -> ! {
    // SAFETY: spawn()이 만든 주소이고, 태스크마다 한 번만 실행된다.
    let entry = unsafe { Box::from_raw(argument) };
    entry();
    cpu::supervisor_call(Call::Exit, 0);
    unreachable!("finished task resumed")
}

/// 다른 태스크에 차례를 넘긴다.
pub fn yield_now() {
    cpu::supervisor_call(Call::Yield, 0);
}

/// `duration` 동안 쉰다. 그동안 코어는 다른 태스크를 실행한다.
pub fn sleep(duration: Duration) {
    let wake_at = timer::uptime() + duration;
    cpu::supervisor_call(Call::Sleep, wake_at.as_nanos() as u64);
}

/// 실행할 태스크가 없을 때 코어가 하는 일.
pub fn idle_loop() -> ! {
    loop {
        yield_now();
        interrupts::idle();
    }
}

/// 태스크가 `svc`로 요청한 일을 처리한다. 예외 처리기에서 불린다.
pub fn handle_call(context: &mut ExceptionContext) {
    // 락을 잡은 채로 쉬면 그 락을 기다리는 코어가 모두 멈춘다.
    assert!(
        context.interrupts_enabled(),
        "task switch while interrupts are disabled"
    );
    let (call, argument) = context.call();
    let fate = match call {
        Some(Call::Yield) => Fate::Ready,
        Some(Call::Sleep) => Fate::Sleeping(Duration::from_nanos(argument)),
        Some(Call::Exit) => Fate::Finished(Outcome::Exited(0)),
        None => panic!("unknown supervisor call"),
    };
    SCHEDULER.with(|s| s.switch(context, fate));
}

// 아래의 세 함수는 시스템 콜과 프로그램의 오류를 처리할 때 예외 처리기에서 부른다.

pub fn yield_current(context: &mut ExceptionContext) {
    SCHEDULER.with(|s| s.switch(context, Fate::Ready));
}

pub fn sleep_current(context: &mut ExceptionContext, duration: Duration) {
    let wake_at = timer::uptime() + duration;
    SCHEDULER.with(|s| s.switch(context, Fate::Sleeping(wake_at)));
}

pub fn finish_current(context: &mut ExceptionContext, outcome: Outcome) {
    SCHEDULER.with(|s| s.switch(context, Fate::Finished(outcome)));
}

/// 타이머 인터럽트마다 불린다. 필요하면 태스크를 바꾼다.
pub fn tick(context: &mut ExceptionContext) {
    SCHEDULER.with(|s| s.tick(context));
}

pub fn list() -> Vec<Info> {
    // 락을 잡은 동안 힙 할당을 줄이려고 자리를 미리 만든다.
    let mut tasks = Vec::with_capacity(scheduler::MAX_TASKS);
    SCHEDULER.with(|s| s.list(&mut tasks));
    tasks.sort_unstable_by_key(|t| t.id);
    tasks
}

/// 이 코어가 실행 중인 태스크의 번호.
pub fn current_id() -> u32 {
    SCHEDULER.with(|s| s.current_id())
}

/// 이 코어가 실행 중인 프로그램이 셸과 함께 쓰는 정보. 커널 태스크이면 없다.
pub fn current_shared() -> Option<Arc<Shared>> {
    SCHEDULER.with(|s| s.current_shared())
}

/// 이 코어가 실행 중인 태스크의 이름. 오류 메시지에 쓰므로 오래 기다리지 않는다.
pub fn current_name() -> Name {
    SCHEDULER
        .try_with(Duration::from_millis(10), |s| s.current_name())
        .unwrap_or(Name::new("unknown"))
}
