//! BCM2711 GPIO.

use super::mmio;
use crate::bsp::memory_map::GPIO_BASE;

const GPFSEL1: usize = GPIO_BASE + 0x04;
/// 핀 0~15의 풀업/풀다운. 핀마다 2비트씩 쓴다. (Pi 3까지의 GPPUD 방식과 다르다.)
const GPIO_PUP_PDN_CNTRL0: usize = GPIO_BASE + 0xe4;

const FSEL_ALT0: u32 = 0b100;
const PULL_UP: u32 = 0b01;

/// GPIO14(TXD0)/GPIO15(RXD0)을 PL011 UART에 연결하고 풀업을 켠다.
/// 케이블이 없을 때 RX 핀이 흔들려 가짜 입력이 들어오는 것을 막기 위해서이다.
pub fn map_pl011_uart() {
    // SAFETY: GPIO 레지스터는 유효한 MMIO 주소이고, 핀 14/15 설정만 바꾼다.
    unsafe {
        let mut sel = mmio::read(GPFSEL1);
        sel &= !((0b111 << 12) | (0b111 << 15));
        sel |= (FSEL_ALT0 << 12) | (FSEL_ALT0 << 15);
        mmio::write(GPFSEL1, sel);

        let mut pull = mmio::read(GPIO_PUP_PDN_CNTRL0);
        pull &= !((0b11 << 28) | (0b11 << 30));
        pull |= (PULL_UP << 28) | (PULL_UP << 30);
        mmio::write(GPIO_PUP_PDN_CNTRL0, pull);
    }
}
