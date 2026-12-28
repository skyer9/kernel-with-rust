//! USB 키보드 (HID 부트 프로토콜).
//!
//! HID 장치의 데이터 형식은 원래 장치마다 다르지만, 키보드에는 BIOS처럼 단순한 프로그램을 위한
//! 고정된 8바이트 형식(부트 프로토콜)이 있다. 이 형식만 쓴다.

mod keymap;

use super::device::{Error, UsbDevice};
use super::dwc2::Dwc2;
use super::protocol::{KeyboardInterface, SetupPacket};
use super::{InterruptPipe, Speed, TransferError};
use crate::arch::timer;
use core::time::Duration;
use keymap::{KeyDecoder, REPORT_SIZE};

/// 장치가 더 느린 간격을 요구해도 이보다 자주 확인한다.
const MAX_POLL_INTERVAL: Duration = Duration::from_millis(10);
/// 통신 오류가 이만큼 이어지면 알린다. 가끔 생기는 오류는 다음 확인 때 저절로 복구된다.
const MAX_ERRORS: u32 = 3;
const QUEUE_SIZE: usize = 8;

pub struct Keyboard {
    usb: Dwc2,
    pipe: InterruptPipe,
    poll_interval: Duration,
    next_poll: Duration,
    errors: u32,
    decoder: KeyDecoder,
    queue: Queue,
}

impl Keyboard {
    /// `device`의 키보드 인터페이스를 부트 프로토콜로 바꾸고 입력 받을 준비를 한다.
    pub fn new(
        mut usb: Dwc2,
        device: &UsbDevice,
        interface: &KeyboardInterface,
    ) -> Result<Self, Error> {
        usb.control_no_data(
            &device.pipe,
            &SetupPacket::set_boot_protocol(interface.number),
        )
        .map_err(|e| Error::Transfer("set boot protocol", e))?;
        // 키 상태가 바뀔 때만 보고하게 한다. 지원하지 않는 키보드도 있으며,
        // 같은 리포트가 반복되어도 해석 결과는 같으므로 거부해도 괜찮다.
        match usb.control_no_data(&device.pipe, &SetupPacket::set_idle(interface.number)) {
            Ok(()) | Err(TransferError::Stall) => {}
            Err(e) => return Err(Error::Transfer("set idle", e)),
        }

        let link = device.pipe.link;
        Ok(Self {
            usb,
            pipe: InterruptPipe::new(
                device.pipe.address,
                link,
                interface.endpoint,
                interface.max_packet_size,
            ),
            poll_interval: poll_interval(link.speed, interface.interval).min(MAX_POLL_INTERVAL),
            next_poll: Duration::ZERO,
            errors: 0,
            decoder: KeyDecoder::new(),
            queue: Queue::new(),
        })
    }

    /// 입력된 문자가 있으면 하나 꺼낸다. 자주 호출해야 한다.
    pub fn poll(&mut self) -> Result<Option<u8>, TransferError> {
        if let Some(byte) = self.queue.pop() {
            return Ok(Some(byte));
        }
        let now = timer::uptime();
        if now >= self.next_poll {
            self.next_poll = now + self.poll_interval;
            self.read_report(now)?;
        }
        Ok(self.queue.pop().or_else(|| self.decoder.poll_repeat(now)))
    }

    fn read_report(&mut self, now: Duration) -> Result<(), TransferError> {
        let mut report = [0; REPORT_SIZE];
        match self.usb.poll_interrupt(&mut self.pipe, &mut report) {
            Ok(received) => {
                self.errors = 0;
                if received == Some(REPORT_SIZE) {
                    let queue = &mut self.queue;
                    self.decoder
                        .handle_report(&report, now, |byte| queue.push(byte));
                }
                Ok(())
            }
            Err(e) => {
                self.errors += 1;
                if self.errors < MAX_ERRORS {
                    return Ok(());
                }
                self.errors = 0;
                Err(e)
            }
        }
    }
}

/// 엔드포인트 디스크립터의 bInterval을 시간으로 바꾼다.
fn poll_interval(speed: Speed, interval: u8) -> Duration {
    match speed {
        // 125us 단위의 2의 거듭제곱
        Speed::High => Duration::from_micros(125 << (interval.clamp(1, 16) - 1)),
        Speed::Low | Speed::Full => Duration::from_millis(u64::from(interval.max(1))),
    }
}

/// 리포트 하나에서 여러 키가 나올 때 차례로 꺼내기 위한 버퍼.
/// 비었을 때만 다음 리포트를 읽으므로(키 최대 6개) 넘치지 않는다.
struct Queue {
    bytes: [u8; QUEUE_SIZE],
    start: usize,
    end: usize,
}

impl Queue {
    const fn new() -> Self {
        Self {
            bytes: [0; QUEUE_SIZE],
            start: 0,
            end: 0,
        }
    }

    fn push(&mut self, byte: u8) {
        if let Some(slot) = self.bytes.get_mut(self.end) {
            *slot = byte;
            self.end += 1;
        }
    }

    fn pop(&mut self) -> Option<u8> {
        if self.start == self.end {
            self.start = 0;
            self.end = 0;
            return None;
        }
        let byte = self.bytes[self.start];
        self.start += 1;
        Some(byte)
    }
}
