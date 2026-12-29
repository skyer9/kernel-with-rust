//! 여러 코어 쓰기: 깨우기, 준비되었는지 확인하기, 오류가 났을 때 모두 멈추기.

use crate::arch::{boot, cpu, exceptions, timer};
use crate::bsp::{memory_map, power};
use crate::{interrupts, task};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use core::time::Duration;

pub const CORES: usize = memory_map::CORES;

/// 0이 아니면 나머지 코어가 출발한다. 그 코어들은 캐시를 끈 채 boot.s에서 이 값을 읽으므로
/// 캐시하지 않는 메모리에 둔다.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".bss.dma")]
static SECONDARY_GATE: AtomicU32 = AtomicU32::new(0);

/// 태스크를 실행할 준비가 된 코어의 수
static ONLINE: AtomicUsize = AtomicUsize::new(1);
/// 치명적인 오류를 처리 중인 코어. 없으면 `CORES`.
static FAILED_CORE: AtomicUsize = AtomicUsize::new(CORES);

const START_TIMEOUT: Duration = Duration::from_millis(100);
/// 다른 코어는 다음 틱(1ms)에 멈춘다. 여유를 두고 기다린다.
const STOP_DELAY: Duration = Duration::from_millis(5);

/// 나머지 코어를 우리 코드로 데려온다. 펌웨어는 이 코어들을 재워 두고, 메모리의 정해진 자리에
/// 주소가 적히면 그곳으로 보낸다.
///
/// 이 코어들은 캐시를 끈 채 그 자리를 읽는다. 그러므로 코어 0도 MMU와 캐시를 켜기 전에
/// 불러야 한다. 깨어난 코어는 boot.s에서 `start()`를 기다린다.
pub fn release_secondary_cores() {
    for core in 1..CORES {
        let slot = memory_map::CORE_RELEASE_TABLE + core * size_of::<usize>();
        // SAFETY: 펌웨어가 이 용도로 비워 둔 메모리이다.
        unsafe { (slot as *mut usize).write_volatile(boot::secondary_entry()) };
    }
    cpu::data_sync_barrier();
    cpu::send_event();
}

/// 나머지 코어가 실행하는 코드. MMU와 캐시는 boot.s가 켰다.
pub fn secondary_main() -> ! {
    exceptions::init();
    cpu::restrict_user_mode();
    interrupts::init_secondary();
    ONLINE.fetch_add(1, Ordering::Relaxed);
    task::idle_loop()
}

/// 나머지 코어를 출발시키고, 동작하는 코어 수를 돌려준다.
pub fn start() -> usize {
    // 지금까지 쓴 내용이 모두 보이게 한 뒤에 문을 연다.
    cpu::data_sync_barrier();
    SECONDARY_GATE.store(1, Ordering::Relaxed);
    cpu::data_sync_barrier();
    cpu::send_event();
    timer::wait_until(START_TIMEOUT, || ONLINE.load(Ordering::Relaxed) == CORES);
    ONLINE.load(Ordering::Relaxed)
}

/// 치명적인 오류를 출력하기 전에 부른다. 다른 코어를 모두 멈춘다.
pub fn begin_fatal_error() {
    cpu::disable_interrupts();
    let core = cpu::core_id();
    match FAILED_CORE.compare_exchange(CORES, core, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => timer::spin_for(STOP_DELAY),
        // 오류를 출력하다가 또 오류가 났다. 반복하지 않도록 바로 멈춘다.
        Err(failed) if failed == core => power::halt_on_error(),
        // 다른 코어가 먼저 오류를 출력하고 있다.
        Err(_) => cpu::wait_forever(),
    }
}

pub fn has_failed() -> bool {
    FAILED_CORE.load(Ordering::Acquire) != CORES
}

/// 타이머 인터럽트마다 부른다. 다른 코어에서 오류가 났으면 여기서 멈춘다.
pub fn stop_if_failed() {
    if has_failed() {
        cpu::wait_forever();
    }
}
