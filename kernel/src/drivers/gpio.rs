//! BCM2837 GPIO.

use super::mmio;
use crate::arch::cpu;
use crate::bsp::memory_map::GPIO_BASE;

const GPFSEL1: usize = GPIO_BASE + 0x04;
const GPPUD: usize = GPIO_BASE + 0x94;
const GPPUDCLK0: usize = GPIO_BASE + 0x98;

const FSEL_ALT0: u32 = 0b100;
const PULL_UP: u32 = 0b10;

/// GPIO14(TXD0)/GPIO15(RXD0)을 PL011 UART에 연결하고 풀업을 켠다.
/// 케이블이 없을 때 RX 핀이 흔들려 가짜 입력이 들어오는 것을 막기 위해서이다.
pub fn map_pl011_uart() {
    // SAFETY: GPIO 레지스터는 유효한 MMIO 주소이고, 핀 14/15 설정만 바꾼다.
    unsafe {
        let mut sel = mmio::read(GPFSEL1);
        sel &= !((0b111 << 12) | (0b111 << 15));
        sel |= (FSEL_ALT0 << 12) | (FSEL_ALT0 << 15);
        mmio::write(GPFSEL1, sel);

        // BCM2837 데이터시트의 풀업/풀다운 설정 절차
        mmio::write(GPPUD, PULL_UP);
        cpu::spin_cycles(150);
        mmio::write(GPPUDCLK0, (1 << 14) | (1 << 15));
        cpu::spin_cycles(150);
        mmio::write(GPPUD, 0);
        mmio::write(GPPUDCLK0, 0);
    }
}
