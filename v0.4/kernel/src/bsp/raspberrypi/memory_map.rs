//! BCM2711 (Raspberry Pi 4) 주변장치 물리 주소.
//! 데이터시트의 버스 주소 0x7Exx_xxxx는 ARM 물리 주소 0xFExx_xxxx에 해당한다.

use crate::arch::mmu::{Kind, Region};

pub const PERIPHERAL_BASE: usize = 0xFE00_0000;

pub const PM_BASE: usize = PERIPHERAL_BASE + 0x0010_0000; // 전원 관리 / 워치독
pub const MAILBOX_BASE: usize = PERIPHERAL_BASE + 0x0000_B880; // VideoCore 메일박스
pub const GPIO_BASE: usize = PERIPHERAL_BASE + 0x0020_0000;
pub const UART0_BASE: usize = PERIPHERAL_BASE + 0x0020_1000; // PL011
pub const USB_BASE: usize = PERIPHERAL_BASE + 0x0098_0000; // DWC2

/// GIC-400 인터럽트 컨트롤러. 코어 옆에 있어 다른 주변장치와 주소가 떨어져 있다.
pub const GICD_BASE: usize = 0xFF84_1000;
pub const GICC_BASE: usize = 0xFF84_2000;

pub const PCIE_BASE: usize = 0xFD50_0000; // PCIe 컨트롤러 레지스터
/// PCIe 장치의 레지스터가 보이는 영역. 4GB보다 위에 있다.
pub const PCIE_WINDOW_BASE: usize = 0x6_0000_0000;

/// GPU와 DMA 장치가 보는 RAM의 버스 주소. 0xC000_0000 영역은 GPU L2 캐시를 거치지 않는다.
const BUS_ADDRESS_UNCACHED: u32 = 0xC000_0000;

/// 힙. 앞의 2MB는 커널 이미지와 스택이 쓴다.
pub const HEAP_START: usize = 0x20_0000;
pub const HEAP_SIZE: usize = 64 * MIB;

const MIB: usize = 1 << 20;
const GIB: usize = 1 << 30;

// link.ld가 정한 주소. 값이 아니라 주소만 쓴다.
unsafe extern "C" {
    static __exception_stack_start: u8;
    static __exception_stack_end: u8;
    static __stack_start: u8;
    static __stack_end: u8;
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_end: u8;
    static __dma_start: u8;
    static __dma_end: u8;
    static __bss_end: u8;
}

macro_rules! address_of {
    ($symbol:ident) => {
        (&raw const $symbol).addr()
    };
}

/// 커널이 쓰는 메모리 전체. 여기에 없는 주소에 접근하면 예외가 난다.
/// 가상 주소는 물리 주소와 같게 둔다.
pub fn regions() -> [Region; 11] {
    use Kind::{Code, Data, Device, ReadOnly, Uncached};
    let region = |name, kind, start, end| Region {
        name,
        kind,
        start,
        end,
    };
    let (text, rodata) = (address_of!(__text_start), address_of!(__text_end));
    let (data, dma) = (address_of!(__rodata_end), address_of!(__dma_start));
    let (bss, bss_end) = (address_of!(__dma_end), address_of!(__bss_end));
    let heap_end = HEAP_START + HEAP_SIZE;
    [
        region(
            "exception stack",
            Data,
            address_of!(__exception_stack_start),
            address_of!(__exception_stack_end),
        ),
        region(
            "stack",
            Data,
            address_of!(__stack_start),
            address_of!(__stack_end),
        ),
        region("code", Code, text, rodata),
        region("constants", ReadOnly, rodata, data),
        region("data", Data, data, dma),
        region("DMA buffers", Uncached, dma, bss),
        region("bss", Data, bss, bss_end),
        region("heap", Data, HEAP_START, heap_end),
        // 프레임버퍼가 이 안에 있다. GPU가 읽어 가므로 캐시하지 않는다.
        region("GPU memory", Uncached, heap_end, GIB),
        region("peripherals", Device, 3 * GIB, 4 * GIB),
        region(
            "PCIe devices",
            Device,
            PCIE_WINDOW_BASE,
            PCIE_WINDOW_BASE + GIB,
        ),
    ]
}

/// 부팅 때 MMU를 켜기 전에 쓴 메모리의 범위.
pub fn boot_memory() -> core::ops::Range<usize> {
    address_of!(__exception_stack_start)..address_of!(__bss_end)
}

/// 스택과 그 아래 영역 사이의 빈 곳인지. 스택이 넘치면 여기에 접근하게 된다.
pub fn is_below_stack(address: usize) -> bool {
    (address_of!(__exception_stack_end)..address_of!(__stack_start)).contains(&address)
}

/// 장치에 넘겨도 되는 메모리인지 확인하고 물리 주소를 돌려준다.
///
/// 캐시되는 메모리를 넘기면 장치가 옛 값을 읽는다. 이 오류는 실기기에서만, 그것도 가끔
/// 나타나므로 여기서 미리 막는다. 버퍼에 `#[unsafe(link_section = ".bss.dma")]`를 붙이면 된다.
pub fn dma_address(address: usize) -> usize {
    let dma = address_of!(__dma_start)..address_of!(__dma_end);
    assert!(dma.contains(&address), "{address:#x} is not DMA memory");
    address
}

/// DMA 메모리의 주소를 DWC2와 GPU에 넘길 버스 주소로 바꾼다.
pub fn bus_address(address: usize) -> u32 {
    dma_address(address) as u32 | BUS_ADDRESS_UNCACHED
}

/// 장치가 돌려준 버스 주소를 ARM 물리 주소로 바꾼다.
pub fn physical_address(bus: u32) -> u32 {
    bus & !BUS_ADDRESS_UNCACHED
}
