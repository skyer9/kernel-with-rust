//! 인터럽트 처리와, 1ms마다 오는 타이머 인터럽트(틱).
//!
//! 처리기는 아무 때나 끼어들어 실행된다. 그래서 다른 코드와 함께 쓰는 값은 원자적 변수
//! 또는 락으로만 다루고, 오래 걸리는 `println!`은 쓰지 않는다.

use crate::arch::exceptions::ExceptionContext;
use crate::arch::{cpu, timer};
use crate::drivers::{gic, uart_pl011::Pl011};
use crate::{smp, task};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::time::Duration;

/// EL1 물리 타이머의 인터럽트 번호 (코어마다 따로 있는 인터럽트 14번 = 16 + 14).
const TIMER_INTERRUPT: u32 = 30;
/// 시리얼 수신 (모든 코어가 함께 쓰는 인터럽트 121번 = 32 + 121).
const UART_INTERRUPT: u32 = 153;
pub const TICKS_PER_SECOND: u64 = 1000;
/// 이 시간 안에 틱이 오지 않으면 인터럽트가 동작하지 않는 것으로 본다.
const START_TIMEOUT: Duration = Duration::from_millis(50);

/// 코어 0이 받은 틱 수.
static TICKS: AtomicU64 = AtomicU64::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// 코어 0에서 인터럽트를 켜고, 틱이 실제로 오는지 확인한다. 오지 않으면 타이머를 끄고 `false`.
/// 그때도 태스크가 스스로 쉴 때마다 전환되므로 커널은 동작한다.
pub fn init() -> bool {
    gic::init();
    gic::enable(UART_INTERRUPT);
    Pl011::enable_receive_interrupt();
    start_ticks();

    let running = timer::wait_until(START_TIMEOUT, || ticks() >= 2);
    if !running {
        timer::stop_alarm();
    }
    RUNNING.store(running, Ordering::Relaxed);
    running
}

/// 나머지 코어에서 인터럽트를 켠다. 코어 0의 `init()`이 끝난 뒤에 부른다.
pub fn init_secondary() {
    if RUNNING.load(Ordering::Relaxed) {
        gic::init_core();
        start_ticks();
    } else {
        cpu::enable_interrupts();
    }
}

/// 타이머는 코어마다 따로 있으므로 코어마다 켠다.
fn start_ticks() {
    gic::enable(TIMER_INTERRUPT);
    timer::start_alarm(tick_interval());
    cpu::enable_interrupts();
}

pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

/// 실행할 태스크가 없을 때 부른다. 다음 인터럽트까지(최대 1ms) CPU를 재운다.
pub fn idle() {
    if RUNNING.load(Ordering::Relaxed) {
        cpu::wait_for_interrupt();
    } else {
        // 깨워 줄 인터럽트가 없으므로 자면 안 된다.
        core::hint::spin_loop();
    }
}

/// 예외 벡터에서 불린다. 이 함수가 끝날 때까지 다른 인터럽트는 기다린다.
/// 틱이면 `context`가 다른 태스크의 것으로 바뀔 수 있다.
pub fn handle(context: &mut ExceptionContext) {
    let Some(interrupt) = gic::acknowledge() else {
        return;
    };
    let id = interrupt.id();
    match id {
        TIMER_INTERRUPT => {
            timer::advance_alarm(tick_interval());
            if cpu::core_id() == 0 {
                TICKS.fetch_add(1, Ordering::Relaxed);
            }
        }
        UART_INTERRUPT => Pl011::handle_receive_interrupt(),
        _ => panic!("unexpected interrupt {id}"),
    }
    gic::finish(interrupt);
    if id == TIMER_INTERRUPT {
        smp::stop_if_failed();
        task::tick(context);
    }
}

fn tick_interval() -> u64 {
    timer::frequency() / TICKS_PER_SECOND
}
