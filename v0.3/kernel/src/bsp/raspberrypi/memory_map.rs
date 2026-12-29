//! BCM2711 (Raspberry Pi 4) 주변장치 물리 주소.
//! 데이터시트의 버스 주소 0x7Exx_xxxx는 ARM 물리 주소 0xFExx_xxxx에 해당한다.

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

/// ARM 물리 주소를 장치에 넘길 버스 주소로 바꾼다.
/// 이 장치들은 RAM의 처음 1GB만 볼 수 있다. 커널과 스택은 모두 그 안에 있다.
pub fn bus_address(physical: usize) -> u32 {
    assert!(physical < 1 << 30, "address not reachable by DMA");
    physical as u32 | BUS_ADDRESS_UNCACHED
}

/// 장치가 돌려준 버스 주소를 ARM 물리 주소로 바꾼다.
pub fn physical_address(bus: u32) -> u32 {
    bus & !BUS_ADDRESS_UNCACHED
}
