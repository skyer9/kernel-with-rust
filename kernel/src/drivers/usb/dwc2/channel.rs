//! 호스트 채널을 이용한 전송.
//!
//! 채널은 전송 하나를 맡는 하드웨어이다. 상대 장치, 크기, 메모리 주소를 레지스터에 적고
//! 활성화하면, 컨트롤러가 패킷을 주고받으며 메모리를 직접 읽고 쓴다(DMA).
//! 한 번에 전송 하나만 하므로 채널 0만 쓴다.

use super::{Dwc2, REGISTER_TIMEOUT, modify, read, write};
use crate::arch::{cpu, timer};
use crate::bsp::memory_map::{USB_BASE, bus_address};
use crate::drivers::usb::protocol::SetupPacket;
use crate::drivers::usb::{ControlPipe, Speed, TransferError};
use core::cell::UnsafeCell;
use core::time::Duration;

const CHANNEL: usize = USB_BASE + 0x500;
const HCCHAR: usize = CHANNEL;
const HCSPLT: usize = CHANNEL + 0x04;
const HCINT: usize = CHANNEL + 0x08;
const HCINTMSK: usize = CHANNEL + 0x0c;
const HCTSIZ: usize = CHANNEL + 0x10;
const HCDMA: usize = CHANNEL + 0x14;

const HCCHAR_DIRECTION_IN: u32 = 1 << 15;
const HCCHAR_LOW_SPEED: u32 = 1 << 17;
const HCCHAR_ONE_PACKET_PER_FRAME: u32 = 1 << 20;
const HCCHAR_ADDRESS_SHIFT: u32 = 22;
const HCCHAR_DISABLE: u32 = 1 << 30;
const HCCHAR_ENABLE: u32 = 1 << 31;

const HCTSIZ_SIZE_MASK: u32 = 0x7_ffff;
const HCTSIZ_PACKETS_SHIFT: u32 = 19;
const HCTSIZ_PACKETS_MASK: u32 = 0x3ff;
const HCTSIZ_PID_SHIFT: u32 = 29;
const HCTSIZ_PID_MASK: u32 = 0b11;

const HCINT_COMPLETE: u32 = 1 << 0;
const HCINT_HALTED: u32 = 1 << 1;
const HCINT_STALL: u32 = 1 << 3;
const HCINT_TRANSACTION_ERROR: u32 = 1 << 7;
const HCINT_DATA_TOGGLE_ERROR: u32 = 1 << 10;
/// 오류가 아니라 "나중에 다시"를 뜻하거나 정보만 알려 주는 표시: NAK, ACK, NYET
const HCINT_RETRY: u32 = (1 << 4) | (1 << 5) | (1 << 6);
const HCINT_ALL: u32 = 0x3fff;

// 패킷 종류(PID). 데이터 패킷은 DATA0과 DATA1을 번갈아 써서 중복이나 누락을 알아낸다.
const PID_DATA1: u32 = 2;
const PID_SETUP: u32 = 3;

/// 전송 단계 하나의 제한 시간. 장치가 준비되지 않아 재시도하는 시간도 포함한다.
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(1);
/// 통신 오류가 나면 이 횟수까지 시도한다.
const MAX_ATTEMPTS: u32 = 3;

const DMA_BUFFER_SIZE: usize = 1024;

/// 컨트롤러가 직접 읽고 쓰는 버퍼. DWC2는 4바이트 정렬을 요구한다.
///
/// 스택이 아닌 고정된 자리에 둔다. 채널이 제때 멈추지 않아 컨트롤러가 뒤늦게
/// 값을 쓰더라도 다른 데이터를 망가뜨리지 않는다.
#[repr(C, align(64))]
struct DmaBuffer(UnsafeCell<[u8; DMA_BUFFER_SIZE]>);

// SAFETY: 코어 하나만 쓰고 인터럽트가 없으므로 동시에 접근할 수 없다.
unsafe impl Sync for DmaBuffer {}

static DMA_BUFFER: DmaBuffer = DmaBuffer(UnsafeCell::new([0; DMA_BUFFER_SIZE]));

impl DmaBuffer {
    fn copy_from(&self, data: &[u8]) {
        assert!(data.len() <= DMA_BUFFER_SIZE);
        let base = self.0.get().cast::<u8>();
        for (i, byte) in data.iter().enumerate() {
            // SAFETY: 위에서 길이를 확인했다.
            unsafe { base.add(i).write_volatile(*byte) };
        }
    }

    fn copy_to(&self, data: &mut [u8]) {
        assert!(data.len() <= DMA_BUFFER_SIZE);
        let base = self.0.get().cast::<u8>();
        for (i, byte) in data.iter_mut().enumerate() {
            // SAFETY: 위에서 길이를 확인했다. 컨트롤러가 바꾼 값이므로 volatile로 읽는다.
            *byte = unsafe { base.add(i).read_volatile() };
        }
    }

    fn bus_address(&self) -> u32 {
        bus_address(self.0.get() as usize)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    /// 호스트 → 장치
    Out,
    /// 장치 → 호스트
    In,
}

/// 채널이 멈췄을 때의 상태.
struct Halt {
    interrupts: u32,
    transfer_size: u32,
}

impl Halt {
    fn has(&self, flags: u32) -> bool {
        self.interrupts & flags != 0
    }

    fn bytes_left(&self) -> usize {
        (self.transfer_size & HCTSIZ_SIZE_MASK) as usize
    }

    fn packets_left(&self) -> usize {
        ((self.transfer_size >> HCTSIZ_PACKETS_SHIFT) & HCTSIZ_PACKETS_MASK) as usize
    }

    fn next_pid(&self) -> u32 {
        (self.transfer_size >> HCTSIZ_PID_SHIFT) & HCTSIZ_PID_MASK
    }
}

impl Dwc2 {
    /// 장치에서 데이터를 읽는 컨트롤 전송. 받은 바이트 수를 돌려준다.
    pub fn control_in(
        &mut self,
        pipe: &ControlPipe,
        request: &SetupPacket,
        buffer: &mut [u8],
    ) -> Result<usize, TransferError> {
        debug_assert_eq!(usize::from(request.length), buffer.len());
        self.setup_stage(pipe, request)?;
        let received = self
            .transfer(pipe, Direction::In, PID_DATA1, buffer.len())?
            .min(buffer.len());
        DMA_BUFFER.copy_to(&mut buffer[..received]);
        // 상태 단계: 데이터와 반대 방향의 빈 패킷으로 잘 받았다고 알린다.
        self.transfer(pipe, Direction::Out, PID_DATA1, 0)?;
        Ok(received)
    }

    /// 데이터 없이 요청만 보내는 컨트롤 전송.
    pub fn control_no_data(
        &mut self,
        pipe: &ControlPipe,
        request: &SetupPacket,
    ) -> Result<(), TransferError> {
        self.setup_stage(pipe, request)?;
        // 상태 단계: 장치가 빈 패킷을 보내면 요청이 처리된 것이다.
        self.transfer(pipe, Direction::In, PID_DATA1, 0)?;
        Ok(())
    }

    fn setup_stage(
        &mut self,
        pipe: &ControlPipe,
        request: &SetupPacket,
    ) -> Result<(), TransferError> {
        DMA_BUFFER.copy_from(&request.to_bytes());
        self.transfer(pipe, Direction::Out, PID_SETUP, SetupPacket::SIZE)?;
        Ok(())
    }

    /// `DMA_BUFFER`의 앞 `len`바이트를 보내거나 그 자리에 받는다. 전송한 바이트 수를 돌려준다.
    fn transfer(
        &mut self,
        pipe: &ControlPipe,
        direction: Direction,
        mut pid: u32,
        len: usize,
    ) -> Result<usize, TransferError> {
        let packet_size = usize::from(pipe.max_packet_size);
        // 데이터가 없어도 빈 패킷 하나는 주고받는다.
        let packets = len.div_ceil(packet_size).max(1);
        // 수신할 때는 컨트롤러가 패킷 크기 단위로 쓰므로 올림한 만큼 자리가 필요하다.
        if packets * packet_size > DMA_BUFFER_SIZE {
            return Err(TransferError::TooLong);
        }

        let deadline = timer::uptime() + TRANSFER_TIMEOUT;
        let mut packets_done = 0;
        let mut attempts = 0;
        loop {
            // 중간에 멈췄다면 아직 보내지 않은 패킷부터 이어서 한다.
            let offset = packets_done * packet_size;
            let packets_now = packets - packets_done;
            let size = match direction {
                Direction::Out => len - offset,
                Direction::In => packets_now * packet_size,
            };

            let halt = self.run_channel(pipe, direction, pid, offset, size, packets_now)?;
            if halt.has(HCINT_COMPLETE) {
                return Ok(match direction {
                    Direction::Out => len,
                    Direction::In => offset + size.saturating_sub(halt.bytes_left()),
                });
            }
            if halt.has(HCINT_STALL) {
                return Err(TransferError::Stall);
            }
            if halt.has(HCINT_TRANSACTION_ERROR | HCINT_DATA_TOGGLE_ERROR) {
                attempts += 1;
                if attempts >= MAX_ATTEMPTS {
                    return Err(TransferError::Bus(halt.interrupts));
                }
            } else if halt.interrupts & !HCINT_HALTED & !HCINT_RETRY != 0 {
                return Err(TransferError::Bus(halt.interrupts));
            }

            let progress = packets_now.saturating_sub(halt.packets_left());
            if progress >= packets_now {
                // 모두 보냈다면서 완료 표시가 없다. 이어서 할 것이 없으므로 오류로 본다.
                return Err(TransferError::Bus(halt.interrupts));
            }
            if progress > 0 {
                packets_done += progress;
                pid = halt.next_pid();
            }
            if timer::uptime() >= deadline {
                return Err(TransferError::Timeout);
            }
        }
    }

    /// 채널을 한 번 실행하고 멈출 때까지 기다린다.
    fn run_channel(
        &mut self,
        pipe: &ControlPipe,
        direction: Direction,
        pid: u32,
        offset: usize,
        size: usize,
        packets: usize,
    ) -> Result<Halt, TransferError> {
        write(HCINTMSK, 0);
        write(HCINT, HCINT_ALL); // 1을 쓰면 지워진다
        write(HCSPLT, 0);
        write(
            HCTSIZ,
            (pid << HCTSIZ_PID_SHIFT) | ((packets as u32) << HCTSIZ_PACKETS_SHIFT) | size as u32,
        );
        write(HCDMA, DMA_BUFFER.bus_address() + offset as u32);

        // 엔드포인트 번호와 종류(컨트롤)는 모두 0이라 따로 적지 않는다.
        let mut character = u32::from(pipe.max_packet_size)
            | HCCHAR_ONE_PACKET_PER_FRAME
            | (u32::from(pipe.address) << HCCHAR_ADDRESS_SHIFT);
        if direction == Direction::In {
            character |= HCCHAR_DIRECTION_IN;
        }
        if matches!(pipe.speed, Speed::Low) {
            character |= HCCHAR_LOW_SPEED;
        }
        // 버퍼 내용이 메모리에 모두 쓰인 뒤에 시작해야 한다.
        cpu::data_sync_barrier();
        write(HCCHAR, character | HCCHAR_ENABLE);

        let halted = || read(HCINT) & HCINT_HALTED != 0;
        if !timer::wait_until(TRANSFER_TIMEOUT, halted) {
            // 장치가 계속 기다리라고 하면(NAK) 하드웨어가 끝없이 재시도한다. 강제로 멈춘다.
            modify(HCCHAR, 0, HCCHAR_ENABLE | HCCHAR_DISABLE);
            timer::wait_until(REGISTER_TIMEOUT, halted);
            return Err(TransferError::Timeout);
        }
        cpu::data_sync_barrier();
        Ok(Halt {
            interrupts: read(HCINT),
            transfer_size: read(HCTSIZ),
        })
    }
}
