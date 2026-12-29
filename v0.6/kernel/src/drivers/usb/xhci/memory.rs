//! 컨트롤러와 함께 쓰는 메모리.
//!
//! xHCI는 레지스터보다 메모리를 통해 일한다. 명령, 전송 요청, 장치 정보를 모두 메모리에
//! 적어 두면 컨트롤러가 직접 읽어 간다(DMA). 그래서 캐시하지 않는 영역(.bss.dma)에 둔다.

use super::ring::RING_TRBS;
use crate::bsp::memory_map::dma_address;
use core::cell::UnsafeCell;

/// 장치 수의 상한. 장치마다 컨트롤러의 슬롯 하나를 쓴다. 슬롯 번호는 1부터 시작한다.
pub const MAX_SLOTS: usize = 16;
pub const MAX_SCRATCHPADS: usize = 64;
pub const BUFFER_SIZE: usize = 1024;

const PAGE_SIZE: usize = 4096;
const PAGE_WORDS: usize = PAGE_SIZE / 4;
const RING_WORDS: usize = RING_TRBS * 4;
/// 장치 컨텍스트 하나의 최대 크기: 항목 32개 × 64바이트
const DEVICE_CONTEXT_WORDS: usize = 32 * 64 / 4;

/// 페이지 경계에 맞춘 메모리. xHCI의 구조체는 대부분 페이지 경계를 넘으면 안 된다.
#[repr(C, align(4096))]
struct Shared<const WORDS: usize>(UnsafeCell<[u32; WORDS]>);

// SAFETY: 한 번에 한 태스크만 USB를 쓰고 인터럽트 처리기에서는 쓰지 않으므로 동시에 접근할 수 없다.
unsafe impl<const WORDS: usize> Sync for Shared<WORDS> {}

impl<const WORDS: usize> Shared<WORDS> {
    const fn new() -> Self {
        Self(UnsafeCell::new([0; WORDS]))
    }

    fn region(&'static self) -> Region {
        Region {
            base: dma_address(self.0.get() as usize),
            words: WORDS,
        }
    }
}

/// 장치 컨텍스트의 주소 목록. 0번은 작업 공간 목록의 주소이다.
#[unsafe(link_section = ".bss.dma")]
static CONTEXT_ADDRESSES: Shared<512> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static SCRATCHPAD_ADDRESSES: Shared<{ MAX_SCRATCHPADS * 2 }> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static SCRATCHPADS: Shared<{ MAX_SCRATCHPADS * PAGE_WORDS }> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static DEVICE_CONTEXTS: Shared<{ (MAX_SLOTS + 1) * DEVICE_CONTEXT_WORDS }> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static INPUT_CONTEXT: Shared<PAGE_WORDS> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static COMMAND_RING: Shared<RING_WORDS> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static EVENT_RING: Shared<RING_WORDS> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static EVENT_RING_TABLE: Shared<4> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static CONTROL_RINGS: Shared<{ (MAX_SLOTS + 1) * RING_WORDS }> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static INTERRUPT_RING: Shared<RING_WORDS> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static CONTROL_BUFFER: Shared<{ BUFFER_SIZE / 4 }> = Shared::new();
#[unsafe(link_section = ".bss.dma")]
static INTERRUPT_BUFFER: Shared<{ BUFFER_SIZE / 4 }> = Shared::new();

pub fn context_addresses() -> Region {
    CONTEXT_ADDRESSES.region()
}

pub fn scratchpad_addresses() -> Region {
    SCRATCHPAD_ADDRESSES.region()
}

pub fn scratchpad(index: usize) -> Region {
    SCRATCHPADS.region().part(index, PAGE_WORDS)
}

/// 컨트롤러가 관리하는 장치의 상태. 읽기만 한다.
pub fn device_context(slot: u8) -> Region {
    let slot = usize::from(slot);
    DEVICE_CONTEXTS.region().part(slot, DEVICE_CONTEXT_WORDS)
}

/// 장치 상태를 바꿔 달라고 명령할 때 넘기는 값.
pub fn input_context() -> Region {
    INPUT_CONTEXT.region()
}

pub fn command_ring() -> Region {
    COMMAND_RING.region()
}

pub fn event_ring() -> Region {
    EVENT_RING.region()
}

pub fn event_ring_table() -> Region {
    EVENT_RING_TABLE.region()
}

pub fn control_ring(slot: u8) -> Region {
    CONTROL_RINGS.region().part(usize::from(slot), RING_WORDS)
}

pub fn interrupt_ring() -> Region {
    INTERRUPT_RING.region()
}

pub fn control_buffer() -> Region {
    CONTROL_BUFFER.region()
}

pub fn interrupt_buffer() -> Region {
    INTERRUPT_BUFFER.region()
}

/// 위 메모리의 한 구역. 4바이트 단위로 읽고 쓴다.
#[derive(Clone, Copy)]
pub struct Region {
    base: usize,
    words: usize,
}

impl Region {
    /// 장치가 보는 주소. PCIe 장치는 RAM을 ARM과 같은 주소로 본다.
    pub fn address(self) -> u64 {
        self.base as u64
    }

    /// 같은 크기(`words`)로 나눈 구역 중 `index`번째.
    pub fn part(self, index: usize, words: usize) -> Self {
        assert!((index + 1) * words <= self.words);
        Self {
            base: self.base + index * words * 4,
            words,
        }
    }

    pub fn read(self, word: usize) -> u32 {
        // SAFETY: word_pointer가 범위를 확인한다. 컨트롤러가 바꾸는 값이므로 volatile로 읽는다.
        unsafe { self.word_pointer(word).read_volatile() }
    }

    pub fn write(self, word: usize, value: u32) {
        // SAFETY: read와 같다.
        unsafe { self.word_pointer(word).write_volatile(value) }
    }

    /// 64비트 값을 쓴다. `word`는 하위 32비트의 위치이다.
    pub fn write_u64(self, word: usize, value: u64) {
        self.write(word, value as u32);
        self.write(word + 1, (value >> 32) as u32);
    }

    pub fn clear(self) {
        for word in 0..self.words {
            self.write(word, 0);
        }
    }

    /// 앞부분을 바이트 단위로 꺼낸다.
    pub fn copy_to(self, data: &mut [u8]) {
        for (word, chunk) in data.chunks_mut(4).enumerate() {
            let bytes = self.read(word).to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
    }

    fn word_pointer(self, word: usize) -> *mut u32 {
        assert!(word < self.words);
        (self.base as *mut u32).wrapping_add(word)
    }
}
