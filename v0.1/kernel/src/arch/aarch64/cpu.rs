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
