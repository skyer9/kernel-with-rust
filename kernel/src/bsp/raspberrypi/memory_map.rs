//! BCM2837 (Raspberry Pi 3) 주변장치 물리 주소.
//! 데이터시트의 버스 주소 0x7Exx_xxxx는 ARM 물리 주소 0x3Fxx_xxxx에 해당한다.

pub const PERIPHERAL_BASE: usize = 0x3F00_0000;

pub const PM_BASE: usize = PERIPHERAL_BASE + 0x0010_0000; // 전원 관리 / 워치독
pub const MAILBOX_BASE: usize = PERIPHERAL_BASE + 0x0000_B880; // VideoCore 메일박스
pub const GPIO_BASE: usize = PERIPHERAL_BASE + 0x0020_0000;
pub const UART0_BASE: usize = PERIPHERAL_BASE + 0x0020_1000; // PL011
pub const USB_BASE: usize = PERIPHERAL_BASE + 0x0098_0000; // DWC2

/// GPU와 DMA 장치가 보는 RAM의 버스 주소. 0xC000_0000 영역은 GPU L2 캐시를 거치지 않는다.
const BUS_ADDRESS_UNCACHED: u32 = 0xC000_0000;

/// ARM 물리 주소를 장치에 넘길 버스 주소로 바꾼다. RAM은 1GB 이하이므로 하위 30비트에 들어간다.
pub fn bus_address(physical: usize) -> u32 {
    physical as u32 | BUS_ADDRESS_UNCACHED
}

/// 장치가 돌려준 버스 주소를 ARM 물리 주소로 바꾼다.
pub fn physical_address(bus: u32) -> u32 {
    bus & !BUS_ADDRESS_UNCACHED
}
