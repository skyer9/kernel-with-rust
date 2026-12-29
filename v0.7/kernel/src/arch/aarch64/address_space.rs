//! 프로그램마다 하나씩 있는 주소 공간.
//!
//! 1단계 표를 프로그램마다 따로 만든다. 커널 부분은 모두 같고, 프로그램 부분만 다르다.
//!
//! ```text
//! 1단계 표 (항목 하나 = 1GB)
//!   [0], [3], [24] → 커널. 모든 프로그램이 같은 표를 가리킨다. EL0은 접근할 수 없다.
//!   [256]          → 2단계 표 → 3단계 표: 이 프로그램의 2MB
//! ```
//!
//! 태스크를 바꿀 때 1단계 표의 주소(TTBR0_EL1)만 바꾸면 프로그램의 메모리가 통째로 바뀐다.

use super::cpu;
use super::mmu::{
    ACCESSED, ATTRIBUTE_CACHED, ATTRIBUTE_SHIFT, BLOCK_1G, BLOCK_2M, CACHE_LINE, ENTRIES,
    INNER_SHAREABLE, NO_EXECUTE_EL0, NO_EXECUTE_EL1, PAGE_SIZE, READ_ONLY, TABLE_OR_PAGE, Table,
    VALID, kernel_level1,
};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::arch::asm;

/// 프로그램이 쓰는 주소의 범위. user/link.ld와 같아야 한다.
pub const USER_START: usize = 256 * BLOCK_1G;
pub const USER_END: usize = USER_START + BLOCK_2M;

/// EL0도 접근할 수 있다. 이 비트가 없으면 EL1만 접근할 수 있다.
const USER_ACCESS: u64 = 1 << 6;
/// TLB에 저장할 때 주소 공간의 번호(ASID)를 함께 적는다. 없으면 모든 주소 공간에서 쓰인다.
const NOT_GLOBAL: u64 = 1 << 11;
const ASID_SHIFT: u32 = 48;

/// 프로그램에 허용하는 접근.
#[derive(Clone, Copy, PartialEq)]
pub enum Access {
    Execute,
    Read,
    Write,
}

impl Access {
    fn bits(self) -> u64 {
        let permissions = match self {
            Self::Execute => READ_ONLY,
            Self::Read => READ_ONLY | NO_EXECUTE_EL0,
            Self::Write => NO_EXECUTE_EL0,
        };
        VALID
            | TABLE_OR_PAGE
            | (ATTRIBUTE_CACHED << ATTRIBUTE_SHIFT)
            | USER_ACCESS
            | permissions
            | INNER_SHAREABLE
            | ACCESSED
            | NOT_GLOBAL
            // 커널이 프로그램의 코드를 커널의 권한으로 실행하는 일이 없게 한다.
            | NO_EXECUTE_EL1
    }
}

#[repr(C, align(4096))]
struct Page([u8; PAGE_SIZE]);

pub struct AddressSpace {
    level1: Box<Table>,
    // 표에 주소로만 연결되어 있다. 여기에 두어야 함께 해제된다.
    _level2: Box<Table>,
    level3: Box<Table>,
    pages: Vec<Box<Page>>,
}

/// 이미 쓰고 있거나 프로그램의 범위를 벗어난 주소이다.
#[derive(Debug)]
pub struct BadMapping;

impl AddressSpace {
    pub fn new() -> Self {
        let mut level1 = Box::new(Table([0; ENTRIES]));
        let mut level2 = Box::new(Table([0; ENTRIES]));
        let level3 = Box::new(Table([0; ENTRIES]));
        level1.0.copy_from_slice(&kernel_level1().0);
        level1.0[USER_START / BLOCK_1G] = table_entry(&level2);
        level2.0[0] = table_entry(&level3);
        Self {
            level1,
            _level2: level2,
            level3,
            pages: Vec::new(),
        }
    }

    /// `address`에 새 페이지를 연결하고 앞부분에 `data`를 넣는다. 나머지는 0이다.
    pub fn map(&mut self, address: usize, access: Access, data: &[u8]) -> Result<(), BadMapping> {
        if !(USER_START..USER_END).contains(&address) || !address.is_multiple_of(PAGE_SIZE) {
            return Err(BadMapping);
        }
        let entry = &mut self.level3.0[(address - USER_START) / PAGE_SIZE];
        if *entry != 0 {
            return Err(BadMapping);
        }
        let mut page = Box::new(Page([0; PAGE_SIZE]));
        page.0[..data.len()].copy_from_slice(data);
        if access == Access::Execute {
            sync_instruction_cache(&page.0);
        }
        *entry = (&raw const *page).expose_provenance() as u64 | access.bits();
        self.pages.push(page);
        Ok(())
    }

    /// 이 코어가 이 주소 공간을 쓰게 한다. `asid`는 다른 주소 공간과 겹치지 않는 번호이다.
    pub fn activate(&self, asid: u8) {
        // 표에 쓴 내용이 CPU의 표 읽기에도 보이게 한 뒤에 바꾼다.
        cpu::data_sync_barrier();
        set_level1(&self.level1, asid);
    }
}

fn table_entry(table: &Table) -> u64 {
    (&raw const *table).expose_provenance() as u64 | VALID | TABLE_OR_PAGE
}

/// 프로그램이 없는 상태로 되돌린다.
pub fn activate_kernel_only() {
    set_level1(kernel_level1(), 0);
}

fn set_level1(level1: &Table, asid: u8) {
    let value = (&raw const *level1).expose_provenance() as u64 | u64::from(asid) << ASID_SHIFT;
    // SAFETY: 커널 부분은 모든 표가 같으므로 실행 중인 커널에는 영향이 없다.
    unsafe { asm!("msr TTBR0_EL1, {}", "isb", in(reg) value, options(nostack)) };
}

/// 모든 코어의 TLB에서 `asid`의 변환 결과를 버린다. 주소 공간을 해제하거나 번호를 다시
/// 쓰기 전에, 그리고 모든 코어가 그 주소 공간을 떠난 뒤에 불러야 한다.
pub fn forget(asid: u8) {
    let value = u64::from(asid) << ASID_SHIFT;
    // SAFETY: TLB는 표에서 다시 채워지므로 버려도 된다.
    unsafe {
        asm!("dsb ish", "tlbi aside1is, {}", "dsb ish", "isb", in(reg) value, options(nostack))
    };
}

/// 지금 활성화된 프로그램이 `address`를 읽을 수 있는지 CPU에 물어본다.
/// EL0의 권한으로 주소를 변환해 볼 뿐, 메모리에 접근하지는 않는다.
pub fn user_can_read(address: usize) -> bool {
    // SAFETY: 변환 결과를 기록하는 레지스터만 바뀐다.
    unsafe { asm!("at s1e0r, {}", in(reg) address, options(nostack)) };
    translation_succeeded()
}

pub fn user_can_write(address: usize) -> bool {
    // SAFETY: 위와 같다.
    unsafe { asm!("at s1e0w, {}", in(reg) address, options(nostack)) };
    translation_succeeded()
}

/// 직전에 실행한 `at` 명령의 결과.
fn translation_succeeded() -> bool {
    let result: u64;
    // SAFETY: 레지스터 읽기만 한다.
    unsafe { asm!("isb", "mrs {}, PAR_EL1", out(reg) result, options(nostack)) };
    // 비트 0이 1이면 변환에 실패한 것이다.
    result & 1 == 0
}

/// 방금 쓴 코드를 명령 캐시에서도 볼 수 있게 한다. 데이터 캐시와 명령 캐시는 따로 있어서,
/// 그냥 실행하면 메모리에 있던 옛 내용이 실행될 수 있다.
fn sync_instruction_cache(code: &[u8]) {
    let lines = || code.as_ptr_range().start.addr()..code.as_ptr_range().end.addr();
    for line in lines().step_by(CACHE_LINE) {
        // SAFETY: 캐시의 내용을 메모리로 내보낼 뿐이다.
        unsafe { asm!("dc cvau, {}", in(reg) line, options(nostack)) };
    }
    cpu::data_sync_barrier();
    for line in lines().step_by(CACHE_LINE) {
        // SAFETY: 명령 캐시는 메모리에서 다시 채워진다.
        unsafe { asm!("ic ivau, {}", in(reg) line, options(nostack)) };
    }
    cpu::data_sync_barrier();
}
