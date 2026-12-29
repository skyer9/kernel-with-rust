//! 인터럽트 처리와, 1ms마다 오는 타이머 인터럽트(틱).
//!
//! 처리기는 아무 때나 끼어들어 실행된다. 그래서 다른 코드와 함께 쓰는 값은 원자적 변수로만
//! 다루고, `println!`은 쓰지 않는다. 셸이 출력하던 줄 중간에 섞이기 때문이다.

use crate::arch::{cpu, timer};
use crate::drivers::gic;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::time::Duration;

/// EL1 물리 타이머의 인터럽트 번호 (코어마다 따로 있는 인터럽트 14번 = 16 + 14).
const TIMER_INTERRUPT: u32 = 30;
pub const TICKS_PER_SECOND: u64 = 1000;
/// 이 시간 안에 틱이 오지 않으면 인터럽트가 동작하지 않는 것으로 본다.
const START_TIMEOUT: Duration = Duration::from_millis(50);

/// 부팅 후의 틱 수. 처리기만 값을 바꾸므로 읽기와 쓰기를 나눠서 해도 안전하다.
/// (MMU가 꺼져 있으면 fetch_add에 필요한 ldxr/stxr을 믿을 수 없다.)
static TICKS: AtomicU64 = AtomicU64::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// 타이머 인터럽트를 켜고, 실제로 오는지 확인한다. 오지 않으면 모두 끄고 `false`.
pub fn init() -> bool {
    gic::init();
    gic::enable(TIMER_INTERRUPT);
    timer::start_alarm(tick_interval());
    cpu::enable_interrupts();

    let running = timer::wait_until(START_TIMEOUT, || ticks() >= 2);
    if !running {
        cpu::disable_interrupts();
        timer::stop_alarm();
    }
    RUNNING.store(running, Ordering::Relaxed);
    running
}

pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

/// 할 일이 없을 때 부른다. 다음 인터럽트까지(최대 1ms) CPU를 재운다.
pub fn idle() {
    if RUNNING.load(Ordering::Relaxed) {
        cpu::wait_for_interrupt();
    } else {
        // 깨워 줄 인터럽트가 없으므로 자면 안 된다.
        core::hint::spin_loop();
    }
}

/// 예외 벡터에서 불린다. 이 함수가 끝날 때까지 다른 인터럽트는 기다린다.
pub fn handle() {
    let Some(interrupt) = gic::acknowledge() else {
        return;
    };
    match interrupt.id() {
        TIMER_INTERRUPT => {
            timer::advance_alarm(tick_interval());
            TICKS.store(ticks() + 1, Ordering::Relaxed);
        }
        id => panic!("unexpected interrupt {id}"),
    }
    gic::finish(interrupt);
}

fn tick_interval() -> u64 {
    timer::frequency() / TICKS_PER_SECOND
}
