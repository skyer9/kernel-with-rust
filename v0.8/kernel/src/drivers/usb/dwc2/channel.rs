//! 호스트 채널을 이용한 전송.
//!
//! 채널은 전송 하나를 맡는 하드웨어이다. 상대 장치, 크기, 메모리 주소를 레지스터에 적고
//! 활성화하면, 컨트롤러가 패킷을 주고받으며 메모리를 직접 읽고 쓴다(DMA).
//! 한 번에 전송 하나만 하므로 채널 0만 쓴다.

use super::poll::frame_number;
use super::split::{Phase, Step, next_step};
use super::{Dwc2, REGISTER_TIMEOUT, interrupts, modify, read, write};
use crate::arch::{cpu, timer};
use crate::bsp::memory_map::{USB_BASE, bus_address};
use crate::drivers::usb::protocol::SetupPacket;
use crate::drivers::usb::{ControlPipe, InterruptPipe, Link, Speed, SplitRoute, TransferError};
use core::cell::UnsafeCell;
use core::time::Duration;

const CHANNEL: usize = USB_BASE + 0x500;
const HCCHAR: usize = CHANNEL;
const HCSPLT: usize = CHANNEL + 0x04;
const HCINT: usize = CHANNEL + 0x08;
const HCINTMSK: usize = CHANNEL + 0x0c;
const HCTSIZ: usize = CHANNEL + 0x10;
const HCDMA: usize = CHANNEL + 0x14;

const HCCHAR_ENDPOINT_SHIFT: u32 = 11;
const HCCHAR_DIRECTION_IN: u32 = 1 << 15;
const HCCHAR_LOW_SPEED: u32 = 1 << 17;
const HCCHAR_TYPE_SHIFT: u32 = 18;
const HCCHAR_ONE_PACKET_PER_FRAME: u32 = 1 << 20;
const HCCHAR_ADDRESS_SHIFT: u32 = 22;
const HCCHAR_ODD_FRAME: u32 = 1 << 29;
const HCCHAR_DISABLE: u32 = 1 << 30;
const HCCHAR_ENABLE: u32 = 1 << 31;

const HCTSIZ_SIZE_MASK: u32 = 0x7_ffff;
const HCTSIZ_PACKETS_SHIFT: u32 = 19;
const HCTSIZ_PACKETS_MASK: u32 = 0x3ff;
const HCTSIZ_PID_SHIFT: u32 = 29;
const HCTSIZ_PID_MASK: u32 = 0b11;

const HCSPLT_HUB_SHIFT: u32 = 7;
/// 패킷 전체를 한 번에 맡긴다 (나누어 보내는 것은 등시성 전송에서만 필요하다).
const HCSPLT_WHOLE_PACKET: u32 = 0b11 << 14;
const HCSPLT_COMPLETE: u32 = 1 << 16;
const HCSPLT_ENABLE: u32 = 1 << 31;

// 패킷 종류(PID). 데이터 패킷은 DATA0과 DATA1을 번갈아 써서 중복이나 누락을 알아낸다.
pub const PID_DATA0: u32 = 0;
pub const PID_DATA1: u32 = 2;
const PID_SETUP: u32 = 3;

/// 전송 단계 하나의 제한 시간. 장치가 준비되지 않아 재시도하는 시간도 포함한다.
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(1);
/// 인터럽트 전송은 몇 프레임 안에 끝나야 한다.
const INTERRUPT_TIMEOUT: Duration = Duration::from_millis(5);
/// 통신 오류가 나면 이 횟수까지 시도한다.
const MAX_ATTEMPTS: u32 = 3;

pub const DMA_BUFFER_SIZE: usize = 1024;

/// 컨트롤러가 직접 읽고 쓰는 버퍼. DWC2는 4바이트 정렬을 요구한다.
///
/// 스택이 아닌 고정된 자리(캐시하지 않는 .bss.dma)에 둔다. 채널이 제때 멈추지 않아 컨트롤러가 뒤늦게
/// 값을 쓰더라도 다른 데이터를 망가뜨리지 않는다.
#[repr(C, align(64))]
pub struct DmaBuffer(UnsafeCell<[u8; DMA_BUFFER_SIZE]>);

// SAFETY: 한 번에 한 태스크만 USB를 쓰고 인터럽트 처리기에서는 쓰지 않으므로 동시에 접근할 수 없다.
unsafe impl Sync for DmaBuffer {}

#[unsafe(link_section = ".bss.dma")]
pub static DMA_BUFFER: DmaBuffer = DmaBuffer(UnsafeCell::new([0; DMA_BUFFER_SIZE]));

impl DmaBuffer {
    fn copy_from(&self, data: &[u8]) {
        assert!(data.len() <= DMA_BUFFER_SIZE);
        let base = self.0.get().cast::<u8>();
        for (i, byte) in data.iter().enumerate() {
            // SAFETY: 위에서 길이를 확인했다.
            unsafe { base.add(i).write_volatile(*byte) };
        }
    }

    pub fn copy_to(&self, data: &mut [u8]) {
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
pub enum Direction {
    /// 호스트 → 장치
    Out,
    /// 장치 → 호스트
    In,
}

/// 전송 종류. 값은 HCCHAR의 엔드포인트 종류이다.
#[derive(Clone, Copy, PartialEq)]
enum TransferType {
    Control = 0,
    Interrupt = 3,
}

/// 통신할 상대: 어느 장치의 어느 엔드포인트인가.
pub struct Target {
    address: u8,
    link: Link,
    endpoint: u8,
    transfer_type: TransferType,
    max_packet_size: u16,
}

impl Target {
    fn control(pipe: &ControlPipe) -> Self {
        Self {
            address: pipe.address,
            link: pipe.link,
            endpoint: 0,
            transfer_type: TransferType::Control,
            max_packet_size: pipe.max_packet_size,
        }
    }

    pub fn interrupt(pipe: &InterruptPipe) -> Self {
        Self {
            address: pipe.address,
            link: pipe.link,
            endpoint: pipe.endpoint,
            transfer_type: TransferType::Interrupt,
            max_packet_size: pipe.max_packet_size,
        }
    }
}

/// 채널을 한 번 실행할 때의 설정.
pub struct Run {
    pub direction: Direction,
    pub pid: u32,
    /// `DMA_BUFFER` 안의 시작 위치
    pub offset: usize,
    pub size: usize,
    pub packets: usize,
    pub split: Option<(SplitRoute, Phase)>,
}

/// 채널이 멈췄을 때의 상태.
pub struct Halt {
    pub interrupts: u32,
    transfer_size: u32,
}

impl Halt {
    fn has(&self, flags: u32) -> bool {
        self.interrupts & flags != 0
    }

    pub fn bytes_left(&self) -> usize {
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
        pid: u32,
        len: usize,
    ) -> Result<usize, TransferError> {
        let packet_size = usize::from(pipe.max_packet_size);
        // 데이터가 없어도 빈 패킷 하나는 주고받는다.
        let packets = len.div_ceil(packet_size).max(1);
        // 수신할 때는 컨트롤러가 패킷 크기 단위로 쓰므로 올림한 만큼 자리가 필요하다.
        if packets * packet_size > DMA_BUFFER_SIZE {
            return Err(TransferError::TooLong);
        }
        match pipe.link.split {
            None => self.transfer_direct(pipe, direction, pid, len, packets),
            Some(route) => self.transfer_split(pipe, route, direction, pid, len, packets),
        }
    }

    /// 여러 패킷을 하드웨어에 한꺼번에 맡긴다.
    fn transfer_direct(
        &mut self,
        pipe: &ControlPipe,
        direction: Direction,
        mut pid: u32,
        len: usize,
        packets: usize,
    ) -> Result<usize, TransferError> {
        let packet_size = usize::from(pipe.max_packet_size);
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

            let halt = self.run_channel(
                &Target::control(pipe),
                &Run {
                    direction,
                    pid,
                    offset,
                    size,
                    packets: packets_now,
                    split: None,
                },
            )?;
            if halt.has(interrupts::COMPLETE) {
                return Ok(match direction {
                    Direction::Out => len,
                    Direction::In => offset + size.saturating_sub(halt.bytes_left()),
                });
            }
            if halt.has(interrupts::STALL) {
                return Err(TransferError::Stall);
            }
            if halt.has(interrupts::FATAL) {
                return Err(TransferError::Bus(halt.interrupts));
            }
            if halt.has(interrupts::TRANSACTION_ERROR | interrupts::DATA_TOGGLE_ERROR) {
                attempts += 1;
                if attempts >= MAX_ATTEMPTS {
                    return Err(TransferError::Bus(halt.interrupts));
                }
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

    /// 고속 허브를 통해 느린 장치와 통신한다. 패킷을 하나씩 처리해야 한다.
    fn transfer_split(
        &mut self,
        pipe: &ControlPipe,
        route: SplitRoute,
        direction: Direction,
        mut pid: u32,
        len: usize,
        packets: usize,
    ) -> Result<usize, TransferError> {
        let packet_size = usize::from(pipe.max_packet_size);
        let mut transferred = 0;
        for index in 0..packets {
            let offset = index * packet_size;
            let size = match direction {
                Direction::Out => packet_size.min(len - offset),
                Direction::In => packet_size,
            };
            let packet = Run {
                direction,
                pid,
                offset,
                size,
                packets: 1,
                split: None,
            };
            let count = self.split_packet(pipe, route, packet)?;
            transferred += count;
            if count < packet_size {
                break; // 짧은 패킷은 데이터의 끝을 뜻한다
            }
            pid = if pid == PID_DATA1 {
                PID_DATA0
            } else {
                PID_DATA1
            };
        }
        Ok(transferred)
    }

    /// 패킷 하나를 허브에 맡기고 결과를 받는다. 전송한 바이트 수를 돌려준다.
    fn split_packet(
        &mut self,
        pipe: &ControlPipe,
        route: SplitRoute,
        packet: Run,
    ) -> Result<usize, TransferError> {
        let deadline = timer::uptime() + TRANSFER_TIMEOUT;
        let mut attempts = 0;
        let mut phase = Phase::Start;
        loop {
            // 보내는 데이터는 시작 분할에서 이미 허브로 넘어갔다.
            let size = match (packet.direction, phase) {
                (Direction::Out, Phase::Complete) => 0,
                _ => packet.size,
            };
            let halt = self.run_channel(
                &Target::control(pipe),
                &Run {
                    size,
                    split: Some((route, phase)),
                    ..packet
                },
            )?;
            phase = match next_step(phase, halt.interrupts) {
                Step::Run(next) => next,
                Step::RetryAfterError(next) => {
                    attempts += 1;
                    if attempts >= MAX_ATTEMPTS {
                        return Err(TransferError::Bus(halt.interrupts));
                    }
                    next
                }
                Step::Done => {
                    return Ok(match packet.direction {
                        Direction::Out => packet.size,
                        Direction::In => size.saturating_sub(halt.bytes_left()),
                    });
                }
                Step::Stall => return Err(TransferError::Stall),
                Step::Fail => return Err(TransferError::Bus(halt.interrupts)),
            };
            if timer::uptime() >= deadline {
                return Err(TransferError::Timeout);
            }
        }
    }

    /// 채널을 한 번 실행하고 멈출 때까지 기다린다.
    pub fn run_channel(&mut self, target: &Target, run: &Run) -> Result<Halt, TransferError> {
        write(HCINTMSK, 0);
        write(HCINT, interrupts::ALL); // 1을 쓰면 지워진다
        write(HCSPLT, split_register(run.split));
        write(
            HCTSIZ,
            (run.pid << HCTSIZ_PID_SHIFT)
                | ((run.packets as u32) << HCTSIZ_PACKETS_SHIFT)
                | run.size as u32,
        );
        write(HCDMA, DMA_BUFFER.bus_address() + run.offset as u32);

        let mut character = u32::from(target.max_packet_size)
            | (u32::from(target.endpoint) << HCCHAR_ENDPOINT_SHIFT)
            | ((target.transfer_type as u32) << HCCHAR_TYPE_SHIFT)
            | HCCHAR_ONE_PACKET_PER_FRAME
            | (u32::from(target.address) << HCCHAR_ADDRESS_SHIFT);
        if run.direction == Direction::In {
            character |= HCCHAR_DIRECTION_IN;
        }
        if target.link.speed == Speed::Low {
            character |= HCCHAR_LOW_SPEED;
        }
        let timeout = match target.transfer_type {
            TransferType::Control => TRANSFER_TIMEOUT,
            TransferType::Interrupt => {
                // 다음 프레임에 실행한다. 그 번호가 홀수인지 짝수인지 알려 주어야 한다.
                if frame_number().is_multiple_of(2) {
                    character |= HCCHAR_ODD_FRAME;
                }
                INTERRUPT_TIMEOUT
            }
        };
        // 버퍼 내용이 메모리에 모두 쓰인 뒤에 시작해야 한다.
        cpu::data_sync_barrier();
        write(HCCHAR, character | HCCHAR_ENABLE);

        let halted = || read(HCINT) & interrupts::HALTED != 0;
        if !timer::wait_until(timeout, halted) {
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

fn split_register(split: Option<(SplitRoute, Phase)>) -> u32 {
    let Some((route, phase)) = split else {
        return 0;
    };
    let value = HCSPLT_ENABLE
        | HCSPLT_WHOLE_PACKET
        | (u32::from(route.hub_address) << HCSPLT_HUB_SHIFT)
        | u32::from(route.port);
    match phase {
        Phase::Start => value,
        Phase::Complete => value | HCSPLT_COMPLETE,
    }
}
