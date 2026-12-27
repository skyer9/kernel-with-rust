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

/// 앞선 메모리 접근이 모두 끝날 때까지 기다린다.
/// GPU처럼 메모리를 함께 쓰는 장치와 순서를 맞출 때 필요하다.
pub fn data_sync_barrier() {
    // SAFETY: 배리어는 순서만 강제한다. nomem을 쓰지 않아 컴파일러의 재배치도 막는다.
    unsafe { asm!("dsb sy", options(nostack)) };
}
