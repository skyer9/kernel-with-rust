use core::arch::asm;

/// 현재 예외 레벨(0~3).
pub fn current_el() -> u64 {
    let el: u64;
    // SAFETY: CurrentEL 읽기는 부작용이 없다.
    unsafe { asm!("mrs {}, CurrentEL", out(reg) el, options(nomem, nostack)) };
    (el >> 2) & 0b11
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

/// 인터럽트(IRQ)를 받기 시작한다.
pub fn enable_interrupts() {
    // SAFETY: 예외 벡터를 등록한 뒤에 부른다. nomem을 쓰지 않아 메모리 접근과 순서를 지킨다.
    unsafe { asm!("msr DAIFClr, #0b0010", options(nostack)) };
}

/// 인터럽트를 막은 채로 `f`를 실행하고, 원래 상태로 되돌린다.
pub fn without_interrupts<R>(f: impl FnOnce() -> R) -> R {
    let saved: u64;
    // SAFETY: 현재 상태를 읽을 뿐이다.
    unsafe { asm!("mrs {}, DAIF", out(reg) saved, options(nomem, nostack)) };
    disable_interrupts();
    let result = f();
    // SAFETY: 위에서 읽은 값을 되돌린다.
    unsafe { asm!("msr DAIF, {}", in(reg) saved, options(nostack)) };
    result
}

/// 인터럽트(IRQ)를 막는다. 그동안 온 인터럽트는 다시 켤 때까지 기다린다.
pub fn disable_interrupts() {
    // SAFETY: 인터럽트를 막을 뿐이다.
    unsafe { asm!("msr DAIFSet, #0b0010", options(nostack)) };
}

/// 인터럽트가 올 때까지 코어를 쉬게 한다.
pub fn wait_for_interrupt() {
    // SAFETY: wfi는 코어를 쉬게 할 뿐이다. 깨어나면서 처리기가 메모리를 바꿀 수 있다.
    unsafe { asm!("wfi", options(nostack)) };
}
