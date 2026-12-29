//! MMU: 메모리 영역마다 권한과 캐시 방식을 정한다.
//!
//! 가상 주소를 물리 주소로 바꾸는 표(페이지 테이블)를 만들어 CPU에 알려 준다. 여기서는
//! 두 주소를 같게 두고, 권한과 캐시 설정만 이용한다.
//!
//! ```text
//! 1단계 표 (항목 하나 = 1GB)
//!   [0]  → 2단계 표 (항목 하나 = 2MB)
//!            [0]    → 3단계 표 (항목 하나 = 4KB): 커널 이미지와 부팅용 스택
//!            [1]    → 3단계 표: 태스크의 스택
//!            [2..]  → 힙, GPU 메모리
//!   [3]  → 주변장치
//!   [24] → PCIe 장치
//! ```
//!
//! 이 표는 커널의 것이다. 프로그램마다 있는 표는 address_space.rs가 만든다.
//! 표에 없는 주소에 접근하면 예외가 난다.

use super::cpu;
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::mem::offset_of;
use core::ops::Range;

pub const PAGE_SIZE: usize = 1 << 12;
pub(super) const BLOCK_2M: usize = 1 << 21;
pub(super) const BLOCK_1G: usize = 1 << 30;
pub(super) const ENTRIES: usize = 512;
/// 4KB 단위로 나누는 2MB 블록의 수
const LEVEL3_TABLES: usize = 2;
/// Cortex-A72의 캐시 한 줄
pub(super) const CACHE_LINE: usize = 64;

/// 메모리의 용도. 권한과 캐시 방식이 정해진다.
#[derive(Clone, Copy)]
pub enum Kind {
    /// 실행만 하고 고칠 수 없다.
    Code,
    ReadOnly,
    Data,
    /// 같은 크기의 칸으로 나눈 스택들. 칸마다 첫 페이지를 비워 두어, 넘치면 예외가 나게 한다.
    Stacks {
        slot: usize,
    },
    /// 장치와 함께 쓰는 메모리. 장치는 CPU의 캐시를 보지 못한다.
    Uncached,
    /// 장치의 레지스터. 접근을 합치거나 순서를 바꾸거나 미리 읽으면 안 된다.
    Device,
}

pub struct Region {
    pub name: &'static str,
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

impl Region {
    /// 스택이 넘쳤을 때 닿도록 비워 둔 페이지인지.
    pub fn is_guard(&self, address: usize) -> bool {
        match self.kind {
            Kind::Stacks { slot } => {
                (self.start..self.end).contains(&address)
                    && (address - self.start) % slot < PAGE_SIZE
            }
            _ => false,
        }
    }
}

// 표 항목의 비트
pub(super) const VALID: u64 = 1 << 0;
/// 다음 단계 표를 가리키는 항목, 또는 3단계의 페이지. 0이면 1, 2단계의 큰 블록이다.
pub(super) const TABLE_OR_PAGE: u64 = 1 << 1;
pub(super) const ATTRIBUTE_SHIFT: u32 = 2;
pub(super) const READ_ONLY: u64 = 1 << 7;
pub(super) const INNER_SHAREABLE: u64 = 0b11 << 8;
/// 이 비트가 0이면 처음 접근할 때 예외가 난다. 쓰지 않는 기능이므로 미리 켠다.
pub(super) const ACCESSED: u64 = 1 << 10;
pub(super) const NO_EXECUTE_EL1: u64 = 1 << 53;
pub(super) const NO_EXECUTE_EL0: u64 = 1 << 54;

// MAIR_EL1에 등록하는 캐시 방식. 표 항목은 그 번호를 가리킨다.
const ATTRIBUTE_DEVICE: u64 = 0;
pub(super) const ATTRIBUTE_CACHED: u64 = 1;
const ATTRIBUTE_UNCACHED: u64 = 2;
const MAIR: u64 = (0x00 << (8 * ATTRIBUTE_DEVICE))
    | (0xff << (8 * ATTRIBUTE_CACHED))
    | (0x44 << (8 * ATTRIBUTE_UNCACHED));

/// 가상 주소 39비트(1단계 표 하나로 512GB), 4KB 페이지, 물리 주소 36비트(64GB).
/// 표 자체는 캐시해서 읽고, 위쪽 절반의 주소(TTBR1)는 쓰지 않는다.
const TCR: u64 = (64 - 39) | (0b01 << 8) | (0b01 << 10) | (0b11 << 12) | (1 << 23) | (0b001 << 32);

const SCTLR_MMU: u64 = 1 << 0;
const SCTLR_DATA_CACHE: u64 = 1 << 2;
const SCTLR_STACK_ALIGNMENT: u64 = 1 << 3;
const SCTLR_INSTRUCTION_CACHE: u64 = 1 << 12;

impl Kind {
    pub fn description(self) -> &'static str {
        match self {
            Self::Code => "read, execute",
            Self::ReadOnly => "read",
            Self::Data => "read, write",
            Self::Stacks { .. } => "read, write, with guard pages",
            Self::Uncached => "read, write, uncached",
            Self::Device => "device registers",
        }
    }

    fn bits(self) -> u64 {
        let (attribute, permissions) = match self {
            Self::Code => (ATTRIBUTE_CACHED, READ_ONLY),
            Self::ReadOnly => (ATTRIBUTE_CACHED, READ_ONLY | NO_EXECUTE_EL1),
            Self::Data | Self::Stacks { .. } => (ATTRIBUTE_CACHED, NO_EXECUTE_EL1),
            Self::Uncached => (ATTRIBUTE_UNCACHED, NO_EXECUTE_EL1),
            Self::Device => (ATTRIBUTE_DEVICE, NO_EXECUTE_EL1),
        };
        VALID
            | (attribute << ATTRIBUTE_SHIFT)
            | permissions
            | INNER_SHAREABLE
            | ACCESSED
            | NO_EXECUTE_EL0
    }
}

#[repr(C, align(4096))]
pub(super) struct Table(pub(super) [u64; ENTRIES]);

struct Tables {
    level1: Table,
    /// 처음 1GB
    level2: Table,
    /// 처음 2MB와 그다음 2MB
    level3: [Table; LEVEL3_TABLES],
}

struct GlobalTables(UnsafeCell<Tables>);

// SAFETY: build_tables()에서만 고친다. 그 뒤에는 CPU가 읽기만 한다.
unsafe impl Sync for GlobalTables {}

static TABLES: GlobalTables = GlobalTables(UnsafeCell::new(Tables {
    level1: Table([0; ENTRIES]),
    level2: Table([0; ENTRIES]),
    level3: [const { Table([0; ENTRIES]) }; LEVEL3_TABLES],
}));

/// `regions`로 표를 만든다. 코어 0이 MMU를 켜기 전에 한 번만 부른다. 표는 모든 코어가 함께 쓴다.
///
/// `written`은 지금까지 캐시 없이 쓴 메모리의 범위이다.
pub fn build_tables(regions: &[Region], written: Range<usize>) {
    // SAFETY: 부팅 중에 한 번만 불리므로 가변 참조는 하나뿐이다.
    let tables = unsafe { &mut *TABLES.0.get() };
    let level2 = (&raw const tables.level2).addr() as u64;
    tables.level1.0[0] = level2 | VALID | TABLE_OR_PAGE;
    for (entry, table) in tables.level2.0.iter_mut().zip(&tables.level3) {
        *entry = (&raw const *table).addr() as u64 | VALID | TABLE_OR_PAGE;
    }
    for region in regions {
        tables.map(region);
    }

    // 캐시에 옛 값이 남아 있으면, 켜는 순간 메모리의 새 값 대신 그 값이 보인다.
    // 다른 코어가 캐시를 쓰기 시작하면 할 수 없으므로 지금 한다.
    invalidate_data_cache(written);
}

impl Tables {
    /// 주소에 따라 4KB, 2MB, 1GB 중 정해진 단위로 채운다.
    fn map(&mut self, region: &Region) {
        let bits = region.kind.bits();
        let mut address = region.start;
        while address < region.end {
            let (entry, size, page) = if address < LEVEL3_TABLES * BLOCK_2M {
                (
                    &mut self.level3[address / BLOCK_2M].0[address % BLOCK_2M / PAGE_SIZE],
                    PAGE_SIZE,
                    TABLE_OR_PAGE,
                )
            } else if address < BLOCK_1G {
                (&mut self.level2.0[address / BLOCK_2M], BLOCK_2M, 0)
            } else {
                (&mut self.level1.0[address / BLOCK_1G], BLOCK_1G, 0)
            };
            assert!(
                address.is_multiple_of(size) && address + size <= region.end,
                "region `{}` is not aligned",
                region.name
            );
            assert!(*entry == 0, "region `{}` overlaps another", region.name);
            if !region.is_guard(address) {
                *entry = address as u64 | bits | page;
            }
            address += size;
        }
    }
}

/// 커널의 1단계 표. 부팅할 때 만든 뒤로는 바뀌지 않는다.
pub(super) fn kernel_level1() -> &'static Table {
    // SAFETY: build_tables()가 끝난 뒤에는 아무도 고치지 않는다.
    unsafe { &(*TABLES.0.get()).level1 }
}

fn invalidate_data_cache(range: Range<usize>) {
    for line in range.step_by(CACHE_LINE) {
        // SAFETY: 캐시가 꺼져 있었으므로 최신 값은 모두 메모리에 있고, 버려지는 것은 옛 값뿐이다.
        unsafe { asm!("dc ivac, {}", in(reg) line, options(nostack)) };
    }
    cpu::data_sync_barrier();
}

/// 이 코어의 MMU와 캐시를 켠다. 나머지 코어는 boot.s에서 직접 부른다.
pub fn enable() {
    // SAFETY: 표는 지금 실행 중인 코드와 스택을 같은 주소에 연결하므로, 켜진 뒤에도 그대로 이어진다.
    unsafe { enable_mmu() };
}

unsafe extern "C" {
    fn enable_mmu();
}

// 스택을 쓰지 않도록 어셈블리로 작성했다. 캐시를 끈 채 스택에 쓴 값은 메모리에만 있는데,
// 다른 코어가 캐시를 쓰는 중이면 공유하는 L2 캐시에 그 자리의 옛 값이 있을 수 있다.
global_asm!(
    ".section .text",
    ".global enable_mmu",
    "enable_mmu:",
    "ldr x0, ={mair}",
    "msr MAIR_EL1, x0",
    "ldr x0, ={tcr}",
    "msr TCR_EL1, x0",
    "ldr x0, ={tables} + {level1}",
    "msr TTBR0_EL1, x0",
    "isb",
    // 예전 표와 명령 캐시의 내용을 버린다.
    "tlbi vmalle1",
    "ic iallu",
    "dsb sy",
    "isb",
    "mrs x0, SCTLR_EL1",
    "ldr x1, ={flags}",
    "orr x0, x0, x1",
    "msr SCTLR_EL1, x0",
    // 다음 명령부터 MMU를 거친다.
    "isb",
    "ret",
    ".ltorg",
    mair = const MAIR,
    tcr = const TCR,
    tables = sym TABLES,
    level1 = const offset_of!(Tables, level1),
    flags = const SCTLR_MMU | SCTLR_DATA_CACHE | SCTLR_STACK_ALIGNMENT | SCTLR_INSTRUCTION_CACHE,
);
