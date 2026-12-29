//! 스케줄러: 다음에 실행할 태스크를 고르고 레지스터를 바꾼다.
//!
//! 준비된 태스크를 한 줄로 세워 앞에서부터 실행하고, 시간을 다 쓰면 맨 뒤로 보낸다
//! (라운드 로빈). 줄은 하나이고 네 코어가 함께 쓴다.

use super::{Entry, TooManyTasks};
use crate::arch::exceptions::ExceptionContext;
use crate::arch::{cpu, timer};
use crate::bsp::memory_map::{CORES, TASK_STACK_COUNT, task_stack_end};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::time::Duration;

/// 태스크마다 스택이 하나씩 필요하다.
pub const MAX_TASKS: usize = TASK_STACK_COUNT;
/// 기다리는 태스크가 있을 때 한 번에 실행하는 시간.
const TIME_SLICE: Duration = Duration::from_millis(10);

/// 바꿔 넣는 태스크를 어떻게 할지.
pub enum Fate {
    /// 줄의 맨 뒤로 보낸다.
    Ready,
    /// 이 시각까지 쉰다.
    Sleeping(Duration),
    Finished,
}

pub enum State {
    Running { core: usize },
    Ready,
    Sleeping,
}

/// 태스크 목록에 보여 줄 정보.
pub struct Info {
    pub id: u32,
    pub name: &'static str,
    pub state: State,
    pub cpu_time: Duration,
}

struct Task {
    id: u32,
    name: &'static str,
    /// 실행 중이 아닐 때의 레지스터
    context: ExceptionContext,
    /// 몇 번째 스택을 쓰는지
    stack: usize,
    /// 지금까지 실행한 시간. 실행 중이면 이번 차례는 빠져 있다.
    cpu_time: Duration,
}

struct Sleeper {
    wake_at: Duration,
    task: Box<Task>,
}

struct Core {
    /// 실행 중인 태스크. 없으면 `idle_loop()`를 실행하고 있다.
    current: Option<Box<Task>>,
    idle_context: ExceptionContext,
    /// 지금의 차례가 시작된 시각
    started_at: Duration,
}

impl Core {
    const fn new() -> Self {
        Self {
            current: None,
            idle_context: ExceptionContext::empty(),
            started_at: Duration::ZERO,
        }
    }
}

pub struct Scheduler {
    cores: [Core; CORES],
    ready: VecDeque<Box<Task>>,
    sleeping: Vec<Sleeper>,
    free_stacks: Vec<usize>,
    last_id: u32,
}

impl Scheduler {
    pub const fn new() -> Self {
        Self {
            cores: [const { Core::new() }; CORES],
            ready: VecDeque::new(),
            sleeping: Vec::new(),
            free_stacks: Vec::new(),
            last_id: 0,
        }
    }

    /// 자리를 미리 만들어, 인터럽트 처리 중에 할당할 일이 없게 한다.
    pub fn init(&mut self) {
        self.ready.reserve(MAX_TASKS);
        self.sleeping.reserve(MAX_TASKS);
        self.free_stacks.extend((0..MAX_TASKS).rev());
    }

    pub fn add(
        &mut self,
        name: &'static str,
        entry: extern "C" fn(*mut Entry) -> !,
        argument: u64,
    ) -> Result<(), TooManyTasks> {
        let stack = self.free_stacks.pop().ok_or(TooManyTasks)?;
        self.last_id += 1;
        self.ready.push_back(Box::new(Task {
            id: self.last_id,
            name,
            context: ExceptionContext::new(entry as usize, argument, task_stack_end(stack)),
            stack,
            cpu_time: Duration::ZERO,
        }));
        Ok(())
    }

    /// 시간이 된 태스크를 깨우고, 이 코어의 태스크를 바꿀 때가 되었으면 바꾼다.
    pub fn tick(&mut self, context: &mut ExceptionContext) {
        let now = timer::uptime();
        self.wake(now);
        let core = &self.cores[cpu::core_id()];
        let turn_over = core.current.is_none() || now >= core.started_at + TIME_SLICE;
        if turn_over && !self.ready.is_empty() {
            self.switch(context, Fate::Ready);
        }
    }

    /// 실행 중이던 태스크의 레지스터를 저장하고, 다음 태스크의 값을 `context`에 넣는다.
    /// 예외 처리를 마치고 돌아가면 다음 태스크가 이어서 실행된다.
    pub fn switch(&mut self, context: &mut ExceptionContext, fate: Fate) {
        let now = timer::uptime();
        self.wake(now);
        let core = &mut self.cores[cpu::core_id()];
        match core.current.take() {
            Some(mut task) => {
                task.context = *context;
                task.cpu_time += now - core.started_at;
                match fate {
                    Fate::Ready => self.ready.push_back(task),
                    Fate::Sleeping(wake_at) => self.sleeping.push(Sleeper { wake_at, task }),
                    // 지금은 예외 전용 스택을 쓰고 있으므로 태스크의 스택을 바로 비워도 된다.
                    Fate::Finished => self.free_stacks.push(task.stack),
                }
            }
            None => core.idle_context = *context,
        }
        core.current = self.ready.pop_front();
        core.started_at = now;
        *context = match &core.current {
            Some(task) => task.context,
            None => core.idle_context,
        };
    }

    fn wake(&mut self, now: Duration) {
        let mut i = 0;
        while i < self.sleeping.len() {
            if self.sleeping[i].wake_at <= now {
                self.ready.push_back(self.sleeping.swap_remove(i).task);
            } else {
                i += 1;
            }
        }
    }

    pub fn current_name(&self) -> &'static str {
        match &self.cores[cpu::core_id()].current {
            Some(task) => task.name,
            None => "none",
        }
    }

    pub fn list(&self, tasks: &mut Vec<Info>) {
        let now = timer::uptime();
        let info = |task: &Task, state, running_for| Info {
            id: task.id,
            name: task.name,
            state,
            cpu_time: task.cpu_time + running_for,
        };
        for (i, core) in self.cores.iter().enumerate() {
            if let Some(task) = &core.current {
                let state = State::Running { core: i };
                tasks.push(info(task, state, now - core.started_at));
            }
        }
        for task in &self.ready {
            tasks.push(info(task, State::Ready, Duration::ZERO));
        }
        for sleeper in &self.sleeping {
            tasks.push(info(&sleeper.task, State::Sleeping, Duration::ZERO));
        }
    }
}
