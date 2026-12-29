//! 명령과 USB 전송.
//!
//! 링에 항목을 넣고 도어벨 레지스터에 쓰면 컨트롤러가 일을 시작한다. 끝나면 이벤트 링에
//! 결과가 들어온다. 한 번에 하나씩만 맡기고, 결과를 기다린 뒤 다음으로 넘어간다.

use super::context::{self, CONTROL_ENDPOINT, EndpointState, InputContext};
use super::memory::{self, BUFFER_SIZE, MAX_SLOTS};
use super::ring::{Event, ProducerRing, Trb, trb};
use super::{ERDP, ERDP_HANDLER_BUSY, MFINDEX, Xhci, read, write, write_u64};
use crate::arch::{cpu, timer};
use crate::drivers::usb::protocol::{HubDescriptor, KeyboardInterface, SetupPacket};
use crate::drivers::usb::{ControlPipe, InterruptPipe, Link, Speed, TransferError};
use core::time::Duration;

const COMMAND_DOORBELL: u8 = 0;

/// 데이터가 요청보다 짧아도 이벤트를 만든다.
const FLAG_EVENT_ON_SHORT: u32 = 1 << 2;
const FLAG_EVENT_ON_COMPLETION: u32 = 1 << 5;
/// 데이터의 주소 대신 데이터 자체(8바이트)가 들어 있다.
const FLAG_IMMEDIATE_DATA: u32 = 1 << 6;
const FLAG_DIRECTION_IN: u32 = 1 << 16;
const SETUP_WITH_DATA_IN: u32 = 3 << 16;

const COMPLETION_SUCCESS: u32 = 1;
const COMPLETION_STALL: u32 = 6;
const COMPLETION_SHORT_PACKET: u32 = 13;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(1);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(1);
/// 장치가 새 주소를 적용할 시간 (USB 2.0 규격: 2ms 이상).
const SET_ADDRESS_RECOVERY: Duration = Duration::from_millis(10);
const MICROFRAME: Duration = Duration::from_micros(125);

/// 키 입력을 기다리는 엔드포인트. 하나만 지원한다.
pub struct InterruptEndpoint {
    ring: ProducerRing,
    /// 컨트롤러에 맡겨 둔 요청의 주소
    pending: Option<u64>,
}

impl Xhci {
    /// 방금 리셋된 장치에 슬롯과 주소를 배정한다.
    pub fn open_device(&mut self, link: Link) -> Result<ControlPipe, TransferError> {
        let slot = self.command(trb::ENABLE_SLOT, 0, 0)?.slot();
        if slot == 0 || usize::from(slot) > MAX_SLOTS {
            return Err(TransferError::Controller(0));
        }
        let pipe = ControlPipe {
            address: slot,
            link,
            max_packet_size: link.speed.initial_packet_size(),
        };
        match self.address_device(&pipe) {
            Ok(()) => Ok(pipe),
            Err(e) => {
                self.close_device(&pipe);
                Err(e)
            }
        }
    }

    fn address_device(&mut self, pipe: &ControlPipe) -> Result<(), TransferError> {
        let slot = pipe.address;
        let ring = ProducerRing::new(memory::control_ring(slot));
        self.control_rings[usize::from(slot)] = Some(ring);

        let device_context = memory::device_context(slot);
        device_context.clear();
        memory::context_addresses().write_u64(usize::from(slot) * 2, device_context.address());

        let mut input = InputContext::new(self.context_words);
        input.set_new_slot(&pipe.link);
        input.set_control_endpoint(pipe.max_packet_size, ring.dequeue_pointer());
        // 컨트롤러가 장치에 SET_ADDRESS 요청을 보낸다. 실제 주소도 컨트롤러가 정한다.
        self.command(trb::ADDRESS_DEVICE, input.address(), slot_field(slot))?;
        timer::spin_for(SET_ADDRESS_RECOVERY);
        Ok(())
    }

    /// 엔드포인트 0의 실제 패킷 크기를 알려 준다.
    pub fn set_max_packet_size(
        &mut self,
        pipe: &mut ControlPipe,
        size: u16,
    ) -> Result<(), TransferError> {
        if size == pipe.max_packet_size {
            return Ok(());
        }
        let ring = self.control_ring(pipe.address)?;
        let mut input = InputContext::new(self.context_words);
        input.set_control_endpoint(size, ring.dequeue_pointer());
        let slot = slot_field(pipe.address);
        self.command(trb::EVALUATE_CONTEXT, input.address(), slot)?;
        pipe.max_packet_size = size;
        Ok(())
    }

    /// 슬롯을 비워 다른 장치가 쓸 수 있게 한다.
    pub fn close_device(&mut self, pipe: &ControlPipe) {
        // 실패해도 슬롯 하나를 못 쓰게 될 뿐이다.
        let _ = self.command(trb::DISABLE_SLOT, 0, slot_field(pipe.address));
        memory::context_addresses().write_u64(usize::from(pipe.address) * 2, 0);
        self.control_rings[usize::from(pipe.address)] = None;
    }

    /// 허브라고 알려 준다. 컨트롤러가 이 허브에 분할 전송을 맡기려면 필요하다.
    pub fn configure_hub(
        &mut self,
        pipe: &ControlPipe,
        hub: &HubDescriptor,
    ) -> Result<(), TransferError> {
        let think_time = match pipe.link.speed {
            Speed::High => hub.think_time,
            Speed::Low | Speed::Full => 0,
        };
        let mut input = InputContext::new(self.context_words);
        input.set_hub(pipe.address, hub.port_count, think_time);
        let slot = slot_field(pipe.address);
        self.command(trb::CONFIGURE_ENDPOINT, input.address(), slot)?;
        Ok(())
    }

    /// 키보드의 입력 엔드포인트를 등록한다.
    pub fn open_interrupt(
        &mut self,
        pipe: &ControlPipe,
        interface: &KeyboardInterface,
    ) -> Result<InterruptPipe, TransferError> {
        if usize::from(interface.max_packet_size) > BUFFER_SIZE {
            return Err(TransferError::TooLong);
        }
        let ring = ProducerRing::new(memory::interrupt_ring());
        let mut input = InputContext::new(self.context_words);
        input.add_interrupt_endpoint(
            pipe.address,
            context::interrupt_in_endpoint(interface.endpoint),
            interface.max_packet_size,
            interval_exponent(pipe.link.speed, interface.interval),
            ring.dequeue_pointer(),
        );
        let slot = slot_field(pipe.address);
        self.command(trb::CONFIGURE_ENDPOINT, input.address(), slot)?;
        self.interrupt = Some(InterruptEndpoint {
            ring,
            pending: None,
        });
        Ok(InterruptPipe::new(
            pipe.address,
            pipe.link,
            interface.endpoint,
            interface.max_packet_size,
        ))
    }

    /// 새 데이터가 있으면 `buffer`에 받고 그 길이를 돌려준다. 없으면 `None`.
    /// 요청을 하나 맡겨 두면 컨트롤러가 주기마다 장치에 묻는다. 여기서는 끝났는지만 확인한다.
    pub fn poll_interrupt(
        &mut self,
        pipe: &InterruptPipe,
        buffer: &mut [u8],
    ) -> Result<Option<usize>, TransferError> {
        let endpoint = context::interrupt_in_endpoint(pipe.endpoint);
        let size = usize::from(pipe.max_packet_size);
        let Some(pending) = self.interrupt.as_ref().and_then(|i| i.pending) else {
            self.request_interrupt(pipe.address, endpoint, size);
            return Ok(None);
        };
        let Some(event) = self.wait_event(Duration::ZERO, |e| is_transfer(e, &[pending])) else {
            return Ok(None);
        };
        if let Err(e) = check_transfer(&event) {
            if let Some(interrupt) = &mut self.interrupt {
                interrupt.pending = None;
                let ring = interrupt.ring;
                self.recover_endpoint(pipe.address, endpoint, &ring)?;
            }
            return Err(e);
        }
        let received = size.saturating_sub(event.bytes_left()).min(buffer.len());
        memory::interrupt_buffer().copy_to(&mut buffer[..received]);
        self.request_interrupt(pipe.address, endpoint, size);
        Ok(Some(received))
    }

    fn request_interrupt(&mut self, slot: u8, endpoint: u8, size: usize) {
        let Some(interrupt) = &mut self.interrupt else {
            return;
        };
        interrupt.pending = Some(interrupt.ring.push(&Trb {
            kind: trb::NORMAL,
            parameter: memory::interrupt_buffer().address(),
            status: size as u32,
            flags: FLAG_EVENT_ON_COMPLETION | FLAG_EVENT_ON_SHORT,
        }));
        self.ring_doorbell(slot, endpoint);
    }

    /// 장치에서 데이터를 읽는 컨트롤 전송. 받은 바이트 수를 돌려준다.
    pub fn control_in(
        &mut self,
        pipe: &ControlPipe,
        request: &SetupPacket,
        buffer: &mut [u8],
    ) -> Result<usize, TransferError> {
        debug_assert_eq!(usize::from(request.length), buffer.len());
        if buffer.len() > BUFFER_SIZE {
            return Err(TransferError::TooLong);
        }
        let received = self.control(pipe, request, buffer.len())?;
        memory::control_buffer().copy_to(&mut buffer[..received]);
        Ok(received)
    }

    /// 데이터 없이 요청만 보내는 컨트롤 전송.
    pub fn control_no_data(
        &mut self,
        pipe: &ControlPipe,
        request: &SetupPacket,
    ) -> Result<(), TransferError> {
        self.control(pipe, request, 0).map(|_| ())
    }

    /// 요청(SETUP) → 데이터(있으면) → 상태 단계를 한꺼번에 맡긴다. 받은 바이트 수를 돌려준다.
    fn control(
        &mut self,
        pipe: &ControlPipe,
        request: &SetupPacket,
        len: usize,
    ) -> Result<usize, TransferError> {
        let mut ring = self.control_ring(pipe.address)?;
        let has_data = len > 0;
        let setup = ring.push(&Trb {
            kind: trb::SETUP,
            parameter: u64::from_le_bytes(request.to_bytes()),
            status: SetupPacket::SIZE as u32,
            flags: FLAG_IMMEDIATE_DATA | if has_data { SETUP_WITH_DATA_IN } else { 0 },
        });
        let data = has_data.then(|| {
            ring.push(&Trb {
                kind: trb::DATA,
                parameter: memory::control_buffer().address(),
                status: len as u32,
                flags: FLAG_DIRECTION_IN | FLAG_EVENT_ON_COMPLETION | FLAG_EVENT_ON_SHORT,
            })
        });
        // 상태 단계는 데이터와 반대 방향이다. 데이터가 없으면 장치 → 호스트이다.
        let status = ring.push(&Trb {
            kind: trb::STATUS,
            parameter: 0,
            status: 0,
            flags: FLAG_EVENT_ON_COMPLETION | if has_data { 0 } else { FLAG_DIRECTION_IN },
        });
        self.control_rings[usize::from(pipe.address)] = Some(ring);

        // 때를 맞춘 뒤 바로 시작해야 하므로 그 사이에 다른 태스크로 바뀌지 않게 한다.
        cpu::without_interrupts(|| {
            if pipe.link.speed == Speed::Full && pipe.link.split.is_some() {
                self.avoid_frame_end();
            }
            self.ring_doorbell(pipe.address, CONTROL_ENDPOINT);
        });

        let stages = [setup, data.unwrap_or(status), status];
        let mut received = 0;
        let result = loop {
            let Some(event) = self.wait_event(TRANSFER_TIMEOUT, |e| is_transfer(e, &stages)) else {
                break Err(TransferError::Timeout);
            };
            if let Err(e) = check_transfer(&event) {
                break Err(e);
            }
            if event.trb == status {
                break Ok(received);
            }
            if Some(event.trb) == data {
                received = len.saturating_sub(event.bytes_left());
            }
        };
        if result.is_err() {
            self.recover_endpoint(pipe.address, CONTROL_ENDPOINT, &ring)?;
        }
        result
    }

    /// VL805의 결함을 피한다: 허브 뒤의 full-speed 장치에 프레임이 끝날 무렵 전송을
    /// 시작하면 통신이 깨질 수 있다. 다음 프레임이 시작될 때까지 기다린다.
    /// (Linux `xhci_vl805_hub_tt_quirk`)
    fn avoid_frame_end(&self) {
        // MFINDEX는 다음에 시작할 마이크로프레임의 번호이다.
        let register = self.runtime + MFINDEX;
        timer::wait_until(MICROFRAME * 2, || read(register) & 0b111 != 0);
    }

    /// 실패한 전송을 치우고 엔드포인트를 다시 쓸 수 있게 한다.
    fn recover_endpoint(
        &mut self,
        slot: u8,
        endpoint: u8,
        ring: &ProducerRing,
    ) -> Result<(), TransferError> {
        let target = slot_field(slot) | (u32::from(endpoint) << 16);
        match context::endpoint_state(slot, endpoint, self.context_words) {
            EndpointState::Halted => {
                self.command(trb::RESET_ENDPOINT, 0, target)?;
            }
            EndpointState::Running => {
                // 그 사이에 스스로 멈췄다면 실패하지만, 다음 명령이 결과를 알려 준다.
                let _ = self.command(trb::STOP_ENDPOINT, 0, target);
            }
            EndpointState::Other => {}
        }
        // 남은 항목은 건너뛰고 다음에 넣을 자리부터 읽게 한다.
        self.command(trb::SET_DEQUEUE, ring.dequeue_pointer(), target)?;
        Ok(())
    }

    fn control_ring(&self, slot: u8) -> Result<ProducerRing, TransferError> {
        self.control_rings[usize::from(slot)].ok_or(TransferError::Controller(0))
    }

    /// 컨트롤러에 명령을 보내고 결과를 기다린다.
    fn command(&mut self, kind: u32, parameter: u64, flags: u32) -> Result<Event, TransferError> {
        let address = self.commands.push(&Trb {
            kind,
            parameter,
            status: 0,
            flags,
        });
        self.ring_doorbell(COMMAND_DOORBELL, 0);
        let event = self
            .wait_event(COMMAND_TIMEOUT, |e| {
                e.kind() == trb::COMMAND_EVENT && e.trb == address
            })
            .ok_or(TransferError::Timeout)?;
        match event.completion_code() {
            COMPLETION_SUCCESS => Ok(event),
            code => Err(TransferError::Controller(code)),
        }
    }

    /// 원하는 이벤트가 올 때까지 기다린다. 다른 이벤트(포트 상태 변화 등)는 버린다.
    fn wait_event(&mut self, timeout: Duration, wanted: impl Fn(&Event) -> bool) -> Option<Event> {
        let deadline = timer::uptime() + timeout;
        loop {
            while let Some(event) = self.events.pop() {
                let next = self.events.next_address() | ERDP_HANDLER_BUSY;
                write_u64(self.runtime + ERDP, next);
                if wanted(&event) {
                    return Some(event);
                }
            }
            if timer::uptime() >= deadline {
                return None;
            }
            core::hint::spin_loop();
        }
    }

    /// 링에 새 항목이 있다고 알린다. 슬롯 0은 명령 링이다.
    fn ring_doorbell(&self, slot: u8, endpoint: u8) {
        // 항목이 메모리에 모두 쓰인 뒤에 알려야 한다.
        cpu::data_sync_barrier();
        write(self.doorbells + usize::from(slot) * 4, u32::from(endpoint));
    }
}

fn slot_field(slot: u8) -> u32 {
    u32::from(slot) << 24
}

fn is_transfer(event: &Event, trbs: &[u64]) -> bool {
    event.kind() == trb::TRANSFER_EVENT && trbs.contains(&event.trb)
}

fn check_transfer(event: &Event) -> Result<(), TransferError> {
    match event.completion_code() {
        COMPLETION_SUCCESS | COMPLETION_SHORT_PACKET => Ok(()),
        COMPLETION_STALL => Err(TransferError::Stall),
        code => Err(TransferError::Controller(code)),
    }
}

/// 엔드포인트 디스크립터의 bInterval을 xHCI 형식(125us × 2^n)으로 바꾼다.
fn interval_exponent(speed: Speed, interval: u8) -> u32 {
    match speed {
        Speed::High => u32::from(interval.clamp(1, 16)) - 1,
        // 1ms 단위. 요청한 주기보다 길어지지 않게 내림한다.
        Speed::Low | Speed::Full => (u32::from(interval.max(1)) * 8).ilog2().min(10),
    }
}
