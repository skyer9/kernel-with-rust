//! ARM Generic Timer. 시스템 카운터는 전원이 켜진 뒤 일정한 주파수로 증가한다.
//! (Pi 3 실기기: 19.2MHz, QEMU: 62.5MHz — 하드코딩하지 말고 CNTFRQ_EL0를 읽는다.)

use core::arch::asm;
use core::time::Duration;

const NANOS_PER_SEC: u64 = 1_000_000_000;

/// 카운터 주파수(Hz).
pub fn frequency() -> u64 {
    let f: u64;
    // SAFETY: 레지스터 읽기만 한다.
    unsafe { asm!("mrs {}, CNTFRQ_EL0", out(reg) f, options(nomem, nostack)) };
    assert!(f != 0, "CNTFRQ_EL0 is zero");
    f
}

/// 현재 카운터 값.
pub fn counter() -> u64 {
    let c: u64;
    // SAFETY: isb로 이전 명령이 끝난 뒤의 값을 읽는다. 부작용 없음.
    unsafe { asm!("isb", "mrs {}, CNTPCT_EL0", out(reg) c, options(nomem, nostack)) };
    c
}

/// 전원이 켜진 뒤 흐른 시간.
pub fn uptime() -> Duration {
    let f = frequency();
    let c = counter();
    Duration::from_secs(c / f) + Duration::from_nanos((c % f) * NANOS_PER_SEC / f)
}

/// `d` 동안 바쁜 대기.
pub fn spin_for(d: Duration) {
    let f = frequency();
    let ticks = d.as_secs() * f + u64::from(d.subsec_nanos()) * f / NANOS_PER_SEC;
    let start = counter();
    while counter().wrapping_sub(start) < ticks {
        core::hint::spin_loop();
    }
}

/// `condition`이 참이 될 때까지 최대 `timeout` 동안 기다린다. 시간이 다 되면 `false`.
pub fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = uptime() + timeout;
    while !condition() {
        if uptime() >= deadline {
            return false;
        }
        core::hint::spin_loop();
    }
    true
}
