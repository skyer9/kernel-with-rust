//! BCM2837 (Raspberry Pi 3) 주변장치 물리 주소.
//! 데이터시트의 버스 주소 0x7Exx_xxxx는 ARM 물리 주소 0x3Fxx_xxxx에 해당한다.

pub const PERIPHERAL_BASE: usize = 0x3F00_0000;

#[cfg(not(feature = "qemu"))] // QEMU 빌드는 semihosting으로 종료하므로 쓰지 않는다
pub const PM_BASE: usize = PERIPHERAL_BASE + 0x0010_0000; // 전원 관리 / 워치독
pub const MAILBOX_BASE: usize = PERIPHERAL_BASE + 0x0000_B880; // VideoCore 메일박스
pub const GPIO_BASE: usize = PERIPHERAL_BASE + 0x0020_0000;
pub const UART0_BASE: usize = PERIPHERAL_BASE + 0x0020_1000; // PL011
