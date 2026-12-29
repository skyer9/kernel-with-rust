//! 인터럽트 전송: 장치에 새 데이터가 있는지 주기적으로 묻는다.
//!
//! 이름과 달리 장치가 먼저 신호를 보내지 않는다. 호스트가 물으면 장치는 데이터를 주거나
//! "없음"(NAK)이라고 답한다. 컨트롤 전송과 달리 정해진 (마이크로)프레임에 실행된다.
//! 프레임은 1ms이고, 고속 버스는 이를 125us짜리 마이크로프레임 8개로 나눈다.

use super::channel::{DMA_BUFFER, DMA_BUFFER_SIZE, Direction, Halt, PID_DATA0, PID_DATA1};
use super::channel::{Run, Target};
use super::interrupts::{self, Poll};
use super::split::Phase;
use super::{Dwc2, HFNUM, read};
use crate::arch::{cpu, timer};
use crate::drivers::usb::{InterruptPipe, SplitRoute, TransferError};
use core::time::Duration;

const FRAME_NUMBER_MASK: u32 = 0x3fff;
const MICROFRAMES_PER_FRAME: u32 = 8;
/// 시작 분할 뒤 이 마이크로프레임들에서 결과를 묻는다. 허브가 결과를 보관하는 기간이다.
const COMPLETE_SPLIT_OFFSETS: core::ops::RangeInclusive<u32> = 2..=5;
/// 기다릴 프레임은 항상 2ms 안에 온다. 프레임 번호가 멈춘 경우에 대비한 제한이다.
const FRAME_TIMEOUT: Duration = Duration::from_millis(3);

impl Dwc2 {
    /// 새 데이터가 있으면 `buffer`에 받고 그 길이를 돌려준다. 없으면 `None`.
    pub fn poll_interrupt(
        &mut self,
        pipe: &mut InterruptPipe,
        buffer: &mut [u8],
    ) -> Result<Option<usize>, TransferError> {
        let size = usize::from(pipe.max_packet_size);
        if size > DMA_BUFFER_SIZE {
            return Err(TransferError::TooLong);
        }
        let result = match pipe.link.split {
            None => self.poll_direct(pipe, size),
            // 정해진 마이크로프레임(125us)을 놓치지 않도록 다른 태스크로 바뀌지 않게 한다.
            Some(route) => cpu::without_interrupts(|| self.poll_split(pipe, route, size)),
        };
        let received = match result {
            Ok(Some(halt)) => size.saturating_sub(halt.bytes_left()).min(buffer.len()),
            // 채널이 스스로 멈추지 않은 경우: 이번에는 데이터가 없는 것으로 본다.
            Ok(None) | Err(TransferError::Timeout) => return Ok(None),
            Err(e) => return Err(e),
        };
        DMA_BUFFER.copy_to(&mut buffer[..received]);
        pipe.data1 = !pipe.data1;
        Ok(Some(received))
    }

    fn poll_direct(
        &mut self,
        pipe: &InterruptPipe,
        size: usize,
    ) -> Result<Option<Halt>, TransferError> {
        let halt = self.run_channel(&Target::interrupt(pipe), &poll_run(pipe, size, None))?;
        match interrupts::classify_poll(halt.interrupts) {
            Poll::Data => Ok(Some(halt)),
            Poll::NoData | Poll::NotYet => Ok(None),
            Poll::Stall => Err(TransferError::Stall),
            Poll::Error => Err(TransferError::Bus(halt.interrupts)),
        }
    }

    /// 고속 허브를 통한 확인. 컨트롤 전송의 분할과 달리 실행할 마이크로프레임이 정해져 있다.
    fn poll_split(
        &mut self,
        pipe: &InterruptPipe,
        route: SplitRoute,
        size: usize,
    ) -> Result<Option<Halt>, TransferError> {
        let target = Target::interrupt(pipe);
        // 프레임의 첫 마이크로프레임에서 시작하면 결과까지 같은 프레임 안에서 끝난다.
        // 준비할 시간을 주기 위해 적어도 2 마이크로프레임 뒤로 잡는다.
        let start = (frame_number() + 2).next_multiple_of(MICROFRAMES_PER_FRAME);

        wait_for_frame_before(start);
        let run = poll_run(pipe, size, Some((route, Phase::Start)));
        let halt = self.run_channel(&target, &run)?;
        if interrupts::classify_poll(halt.interrupts) == Poll::Error {
            return Err(TransferError::Bus(halt.interrupts));
        }

        for offset in COMPLETE_SPLIT_OFFSETS {
            wait_for_frame_before(start + offset);
            let run = poll_run(pipe, size, Some((route, Phase::Complete)));
            let halt = self.run_channel(&target, &run)?;
            match interrupts::classify_poll(halt.interrupts) {
                Poll::Data => return Ok(Some(halt)),
                Poll::NoData => return Ok(None),
                Poll::NotYet => {}
                Poll::Stall => return Err(TransferError::Stall),
                Poll::Error => return Err(TransferError::Bus(halt.interrupts)),
            }
        }
        Ok(None)
    }
}

fn poll_run(pipe: &InterruptPipe, size: usize, split: Option<(SplitRoute, Phase)>) -> Run {
    Run {
        direction: Direction::In,
        pid: if pipe.data1 { PID_DATA1 } else { PID_DATA0 },
        offset: 0,
        size,
        packets: 1,
        split,
    }
}

/// 현재 프레임 번호. 고속 버스에서는 마이크로프레임 단위로 증가한다.
pub fn frame_number() -> u32 {
    read(HFNUM) & FRAME_NUMBER_MASK
}

/// `frame`의 바로 앞 프레임이 될 때까지 기다린다. 채널은 다음 프레임에 실행된다.
/// 이미 지났으면 기다리지 않는다.
fn wait_for_frame_before(frame: u32) {
    let elapsed = || frame_number().wrapping_sub(frame - 1) & FRAME_NUMBER_MASK;
    // 번호가 한 바퀴 도는 것을 고려해, 차이가 절반보다 작으면 지난 것으로 본다.
    timer::wait_until(FRAME_TIMEOUT, || elapsed() < FRAME_NUMBER_MASK / 2);
}
