use crate::bsp::memory_map::{EXCEPTION_STACK_SLOT, IDLE_STACK_SLOT};
use core::arch::global_asm;

global_asm!(
    ".equ EXCEPTION_STACK_SLOT, {exception_stack_slot}",
    ".equ IDLE_STACK_SLOT, {idle_stack_slot}",
    include_str!("boot.s"),
    exception_stack_slot = const EXCEPTION_STACK_SLOT,
    idle_stack_slot = const IDLE_STACK_SLOT,
);

unsafe extern "C" {
    /// 나머지 코어의 진입점 (boot.s).
    fn _start_secondary();
}

/// boot.s가 스택과 BSS를 준비한 뒤 점프해 오는 첫 Rust 함수.
///
/// # Safety
/// boot.s에서 코어 0이 한 번만 호출해야 한다.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _start_rust() -> ! {
    crate::kernel_main()
}

/// 나머지 코어의 첫 Rust 함수. MMU와 캐시는 boot.s가 켰다.
///
/// # Safety
/// boot.s에서 코어마다 한 번만 호출해야 한다.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _start_secondary_rust() -> ! {
    crate::smp::secondary_main()
}

pub fn secondary_entry() -> usize {
    _start_secondary as *const () as usize
}
