use core::arch::asm;

/// 현재 예외 레벨(0~3).
pub fn current_el() -> u64 {
    let el: u64;
    // SAFETY: CurrentEL 읽기는 부작용이 없다.
    unsafe { asm!("mrs {}, CurrentEL", out(reg) el, options(nomem, nostack)) };
    (el >> 2) & 0b11
}

/// 대략 `n` 사이클 동안 바쁜 대기 (하드웨어 셋업 타이밍용).
pub fn spin_cycles(n: usize) {
    for _ in 0..n {
        // SAFETY: nop은 아무 일도 하지 않는다.
        unsafe { asm!("nop", options(nomem, nostack)) };
    }
}

/// 영원히 잠든다.
pub fn wait_forever() -> ! {
    loop {
        // SAFETY: wfe는 이벤트가 올 때까지 코어를 쉬게 할 뿐이다.
        unsafe { asm!("wfe", options(nomem, nostack)) };
    }
}
