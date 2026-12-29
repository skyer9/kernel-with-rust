//! 메모리 맵 I/O 레지스터 접근.
//! 컴파일러가 접근을 생략하거나 순서를 바꾸지 않도록 반드시 volatile로 읽고 쓴다.

use core::ptr::{read_volatile, write_volatile};

/// # Safety
/// `addr`는 유효하고 4바이트 정렬된 MMIO 레지스터 주소여야 한다.
#[inline(always)]
pub unsafe fn read(addr: usize) -> u32 {
    unsafe { read_volatile(addr as *const u32) }
}

/// # Safety
/// `addr`는 유효하고 4바이트 정렬된 MMIO 레지스터 주소여야 하며,
/// 그 값을 쓰는 것이 시스템을 망가뜨리지 않아야 한다.
#[inline(always)]
pub unsafe fn write(addr: usize, value: u32) {
    unsafe { write_volatile(addr as *mut u32, value) }
}
