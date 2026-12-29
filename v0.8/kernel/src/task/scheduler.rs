//! 스케줄러: 다음에 실행할 태스크를 고르고 레지스터를 바꾼다.
//!
//! 준비된 태스크를 한 줄로 세워 앞에서부터 실행하고, 시간을 다 쓰면 맨 뒤로 보낸다
//! (라운드 로빈). 줄은 하나이고 네 코어가 함께 쓴다.

use super::{AddError, Name};
use crate::arch::exceptions::ExceptionContext;
use crate::arch::{address_space, cpu, timer};
use crate::bsp::memory_map::{CORES, TASK_STACK_COUNT, task_stack_end};
use crate::process::{Outcome, Process, Shared};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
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
    Finished(Outcome),
}

pub enum State {
    Running { core: usize },
    Ready,
    Sleeping,
}

/// 태스크 목록에 보여 줄 정보.
pub struct Info {
    pub id: u32,
    pub name: Name,
    pub is_user: bool,
    pub state: State,
    pub cpu_time: Duration,
}

struct Task {
    id: u32,
    name: Name,
    /// 실행 중이 아닐 때의 레지스터
    context: ExceptionContext,
    /// 몇 번째 칸을 쓰는지. 커널 태스크의 스택과 프로그램의 ASID가 칸마다 하나씩 있다.
    slot: usize,
    /// 프로그램이면 그 주소 공간. 커널 태스크이면 없다.
    process: Option<Process>,
    /// 이 프로그램을 실행한 프로그램. 그것이 끝나면 함께 끝난다.
    parent: Option<u32>,
    /// 끝내라는 요청을 받았다. 다음에 스케줄러를 거칠 때 끝난다.
    killed: bool,
    /// 지금까지 실행한 시간. 실행 중이면 이번 차례는 빠져 있다.
    cpu_time: Duration,
}

impl Task {
    /// 이 코어의 주소 공간을 이 태스크의 것으로 바꾼다.
    fn activate(&self) {
        match &self.process {
            Some(process) => process.space.activate(asid(self.slot)),
            None => address_space::activate_kernel_only(),
        }
    }
}

/// 0은 커널이 쓴다.
fn asid(slot: usize) -> u8 {
    const { assert!(MAX_TASKS < 256) };
    slot as u8 + 1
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
    free_slots: Vec<usize>,
    last_id: u32,
}

impl Scheduler {
    pub const fn new() -> Self {
        Self {
            cores: [const { Core::new() }; CORES],
            ready: VecDeque::new(),
            sleeping: Vec::new(),
            free_slots: Vec::new(),
            last_id: 0,
        }
    }

    /// 자리를 미리 만들어, 인터럽트 처리 중에 할당할 일이 없게 한다.
    pub fn init(&mut self) {
        self.ready.reserve(MAX_TASKS);
        self.sleeping.reserve(MAX_TASKS);
        self.free_slots.extend((0..MAX_TASKS).rev());
    }

    /// `context`는 태스크가 쓸 스택의 끝을 받아 처음 실행할 상태를 만든다.
    pub fn add(
        &mut self,
        name: Name,
        process: Option<Process>,
        parent: Option<u32>,
        context: impl FnOnce(usize) -> ExceptionContext,
    ) -> Result<u32, AddError> {
        if let Some(parent) = parent
            && !self
                .tasks_mut()
                .any(|task| task.id == parent && !task.killed)
        {
            return Err(AddError::ParentEnded);
        }
        let slot = self.free_slots.pop().ok_or(AddError::TooManyTasks)?;
        self.last_id += 1;
        self.ready.push_back(Box::new(Task {
            id: self.last_id,
            name,
            context: context(task_stack_end(slot)),
            slot,
            process,
            parent,
            killed: false,
            cpu_time: Duration::ZERO,
        }));
        Ok(self.last_id)
    }

    /// 끝난 태스크가 쓰던 것을 돌려받는다. 모든 코어가 이 태스크를 떠난 뒤에 불러야 한다.
    fn release(&mut self, task: Task, outcome: Outcome) {
        if let Some(process) = task.process {
            address_space::forget(asid(task.slot));
            process.finish(outcome);
        }
        self.free_slots.push(task.slot);
        self.kill_children(task.id);
    }

    /// 실행 중이 아닌 태스크까지 모두.
    fn tasks_mut(&mut self) -> impl Iterator<Item = &mut Task> {
        let running = self.cores.iter_mut().filter_map(|c| c.current.as_mut());
        let sleeping = self.sleeping.iter_mut().map(|s| &mut s.task);
        running
            .chain(self.ready.iter_mut())
            .chain(sleeping)
            .map(|task| &mut **task)
    }

    /// `parent`가 실행한 프로그램들에 끝내라고 표시한다. 그것들이 끝날 때 같은 일이 되풀이되어
    /// 그 아래의 프로그램들도 끝난다.
    fn kill_children(&mut self, parent: u32) {
        for sleeper in &mut self.sleeping {
            if sleeper.task.parent == Some(parent) {
                sleeper.wake_at = Duration::ZERO;
            }
        }
        for task in self.tasks_mut() {
            if task.parent == Some(parent) {
                task.killed = true;
            }
        }
    }

    pub fn kill(&mut self, id: u32) -> bool {
        let is_target = |task: &Task| task.id == id && task.process.is_some();
        if let Some(i) = self.ready.iter().position(|task| is_target(task)) {
            if let Some(task) = self.ready.remove(i) {
                self.release(*task, Outcome::Killed);
            }
            return true;
        }
        if let Some(i) = self.sleeping.iter().position(|s| is_target(&s.task)) {
            let sleeper = self.sleeping.swap_remove(i);
            self.release(*sleeper.task, Outcome::Killed);
            return true;
        }
        // 다른 코어에서 실행 중이면 그 코어가 다음 틱에 끝낸다.
        let running = self.cores.iter_mut().filter_map(|c| c.current.as_mut());
        for task in running {
            if is_target(task) {
                task.killed = true;
                return true;
            }
        }
        false
    }

    /// 시간이 된 태스크를 깨우고, 이 코어의 태스크를 바꿀 때가 되었으면 바꾼다.
    pub fn tick(&mut self, context: &mut ExceptionContext) {
        let now = timer::uptime();
        self.wake(now);
        let core = &self.cores[cpu::core_id()];
        if core.current.as_ref().is_some_and(|task| task.killed) {
            // 어떻게 할지는 switch()가 정한다.
            self.switch(context, Fate::Ready);
            return;
        }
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
        let mut finished = None;
        match core.current.take() {
            Some(mut task) => {
                task.context = *context;
                task.cpu_time += now - core.started_at;
                let fate = match fate {
                    Fate::Finished(_) => fate,
                    _ if task.killed => Fate::Finished(Outcome::Killed),
                    _ => fate,
                };
                match fate {
                    Fate::Ready => self.ready.push_back(task),
                    Fate::Sleeping(wake_at) => self.sleeping.push(Sleeper { wake_at, task }),
                    Fate::Finished(outcome) => finished = Some((task, outcome)),
                }
            }
            None => core.idle_context = *context,
        }
        core.current = self.ready.pop_front();
        core.started_at = now;
        *context = match &core.current {
            Some(task) => {
                task.activate();
                task.context
            }
            None => {
                address_space::activate_kernel_only();
                core.idle_context
            }
        };
        // 이제 이 코어는 끝난 태스크의 주소 공간을 쓰지 않는다. 스택도 예외 전용 스택을
        // 쓰고 있으므로 바로 돌려받아도 된다.
        if let Some((task, outcome)) = finished {
            self.release(*task, outcome);
        }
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

    pub fn current_shared(&self) -> Option<Arc<Shared>> {
        let task = self.cores[cpu::core_id()].current.as_ref()?;
        Some(task.process.as_ref()?.shared.clone())
    }

    pub fn current_name(&self) -> Name {
        match &self.cores[cpu::core_id()].current {
            Some(task) => task.name,
            None => Name::new("none"),
        }
    }

    pub fn current_id(&self) -> u32 {
        match &self.cores[cpu::core_id()].current {
            Some(task) => task.id,
            None => 0,
        }
    }

    pub fn list(&self, tasks: &mut Vec<Info>) {
        let now = timer::uptime();
        let info = |task: &Task, state, running_for| Info {
            id: task.id,
            name: task.name,
            is_user: task.process.is_some(),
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
