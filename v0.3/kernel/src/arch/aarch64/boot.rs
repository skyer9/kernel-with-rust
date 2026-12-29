use core::arch::global_asm;

global_asm!(include_str!("boot.s"));

/// boot.s가 스택과 BSS를 준비한 뒤 점프해 오는 첫 Rust 함수.
///
/// # Safety
/// boot.s에서 부트 코어로 한 번만 호출되어야 한다.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _start_rust() -> ! {
    crate::kernel_main()
}
