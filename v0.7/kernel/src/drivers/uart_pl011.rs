//! PL011 UART (UART0). 115200 baud, 8N1.
//!
//! 레지스터에 상태가 있으므로 구조체 자체는 비어 있다(zero-sized).

use super::{gpio, mmio};
use crate::bsp::memory_map::UART0_BASE;
use crate::sync::Lock;
use alloc::collections::VecDeque;
use core::fmt;

const DR: usize = UART0_BASE;
const FR: usize = UART0_BASE + 0x18;
const IBRD: usize = UART0_BASE + 0x24;
const FBRD: usize = UART0_BASE + 0x28;
const LCRH: usize = UART0_BASE + 0x2c;
const CR: usize = UART0_BASE + 0x30;
const IMSC: usize = UART0_BASE + 0x38;
const ICR: usize = UART0_BASE + 0x44;

const FR_BUSY: u32 = 1 << 3;
const FR_RXFE: u32 = 1 << 4;
const FR_TXFF: u32 = 1 << 5;

/// 받은 바이트의 오류 표시 (프레이밍, 패리티, 브레이크, 오버런)
const DR_ERRORS: u32 = 0b1111 << 8;

/// 수신 FIFO가 절반 찼을 때(RX), 또는 몇 글자가 온 뒤 잠잠할 때(RT) 오는 인터럽트
const INTERRUPT_RECEIVE: u32 = (1 << 4) | (1 << 6);

const LCRH_FEN: u32 = 1 << 4;
const LCRH_WLEN_8: u32 = 0b11 << 5;

const CR_UARTEN: u32 = 1 << 0;
const CR_TXE: u32 = 1 << 8;
const CR_RXE: u32 = 1 << 9;

// UART 클럭 48MHz (config.txt의 init_uart_clock)
// 48_000_000 / (16 * 115200) = 26.0417 → 정수부 26, 소수부 round(0.0417 * 64) = 3
const BAUD_IBRD: u32 = 26;
const BAUD_FBRD: u32 = 3;

/// 이보다 많이 밀리면 새로 온 글자를 버린다.
const RECEIVE_BUFFER_SIZE: usize = 1024;

/// 받았지만 아직 읽지 않은 글자. 하드웨어의 FIFO는 16바이트뿐이라, 셸이 다른 일을 하는
/// 동안 넘치지 않도록 인터럽트가 올 때마다 여기로 옮긴다.
static RECEIVED: Lock<VecDeque<u8>> = Lock::new(VecDeque::new());

pub struct Pl011;

impl Pl011 {
    pub fn init() {
        gpio::map_pl011_uart();
        // SAFETY: PL011 레지스터는 유효한 MMIO 주소이다.
        unsafe {
            mmio::write(CR, 0); // 설정 중에는 끈다
            mmio::write(ICR, 0x7ff); // 모든 인터럽트 클리어
            mmio::write(IBRD, BAUD_IBRD);
            mmio::write(FBRD, BAUD_FBRD);
            mmio::write(LCRH, LCRH_WLEN_8 | LCRH_FEN);
            mmio::write(CR, CR_UARTEN | CR_TXE | CR_RXE);
        }
    }

    pub fn write_byte(byte: u8) {
        // SAFETY: PL011 레지스터는 유효한 MMIO 주소이다.
        unsafe {
            while mmio::read(FR) & FR_TXFF != 0 {
                core::hint::spin_loop();
            }
            mmio::write(DR, u32::from(byte));
        }
    }

    /// 받은 바이트가 있으면 꺼낸다. 기다리지 않는다.
    pub fn read_byte() -> Option<u8> {
        RECEIVED.with(|buffer| {
            // 인터럽트가 오지 않는 환경에서도 동작하도록 여기서도 확인한다.
            Self::drain_fifo(buffer);
            buffer.pop_front()
        })
    }

    /// 힙을 준비한 뒤에 부른다.
    pub fn enable_receive_interrupt() {
        // 처리기가 할당하지 않도록 자리를 미리 만든다.
        RECEIVED.with(|buffer| buffer.reserve(RECEIVE_BUFFER_SIZE));
        // SAFETY: PL011 레지스터는 유효한 MMIO 주소이다.
        unsafe { mmio::write(IMSC, INTERRUPT_RECEIVE) };
    }

    pub fn handle_receive_interrupt() {
        // 신호를 먼저 지워야, 옮기는 사이에 온 글자의 신호를 잃지 않는다.
        // SAFETY: PL011 레지스터는 유효한 MMIO 주소이다.
        unsafe { mmio::write(ICR, INTERRUPT_RECEIVE) };
        RECEIVED.with(Self::drain_fifo);
    }

    fn drain_fifo(buffer: &mut VecDeque<u8>) {
        // SAFETY: PL011 레지스터는 유효한 MMIO 주소이다.
        unsafe {
            while mmio::read(FR) & FR_RXFE == 0 {
                let data = mmio::read(DR);
                // 통신 오류가 표시된 바이트는 버린다.
                if data & DR_ERRORS == 0 && buffer.len() < RECEIVE_BUFFER_SIZE {
                    buffer.push_back(data as u8);
                }
            }
        }
    }

    /// 송신 FIFO가 모두 나갈 때까지 기다린다. (종료 직전에 필요)
    pub fn flush() {
        // SAFETY: PL011 레지스터는 유효한 MMIO 주소이다.
        unsafe {
            while mmio::read(FR) & FR_BUSY != 0 {
                core::hint::spin_loop();
            }
        }
    }
}

impl fmt::Write for Pl011 {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                Self::write_byte(b'\r');
            }
            Self::write_byte(b);
        }
        Ok(())
    }
}
