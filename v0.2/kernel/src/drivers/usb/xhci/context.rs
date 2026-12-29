//! 장치 컨텍스트: 장치와 엔드포인트의 상태를 담는 구조체.
//!
//! 커널이 "입력 컨텍스트"에 원하는 값을 적어 명령을 보내면, 컨트롤러가 확인한 뒤 자신이
//! 관리하는 "장치 컨텍스트"에 반영한다.
//!
//! ```text
//! 입력 컨텍스트:   [바꿀 항목 표시 | 슬롯 | 엔드포인트 0 | 엔드포인트 1 OUT | 1 IN | ...]
//! 장치 컨텍스트:                   [슬롯 | 엔드포인트 0 | 엔드포인트 1 OUT | 1 IN | ...]
//! ```

use super::memory::{self, Region};
use crate::drivers::usb::{Link, Speed};

/// 엔드포인트 0의 번호. 나머지는 `엔드포인트 × 2 + 방향(IN = 1)`이다.
pub const CONTROL_ENDPOINT: u8 = 1;

const SLOT_INDEX: usize = 0;
const SLOT_HUB: u32 = 1 << 26;
const SLOT_LAST_ENTRY_SHIFT: u32 = 27;
const SLOT_LAST_ENTRY_MASK: u32 = 0x1f << SLOT_LAST_ENTRY_SHIFT;

const ENDPOINT_TYPE_CONTROL: u32 = 4;
const ENDPOINT_TYPE_INTERRUPT_IN: u32 = 7;
/// 통신 오류가 나면 하드웨어가 이 횟수까지 시도한다.
const MAX_ATTEMPTS: u32 = 3;
const SETUP_BYTES: u32 = 8;

pub fn interrupt_in_endpoint(number: u8) -> u8 {
    number * 2 + 1
}

#[derive(PartialEq)]
pub enum EndpointState {
    Running,
    /// 오류나 STALL로 멈췄다.
    Halted,
    Other,
}

/// 컨트롤러가 기록한 엔드포인트의 현재 상태.
pub fn endpoint_state(slot: u8, endpoint: u8, entry_words: usize) -> EndpointState {
    let context = memory::device_context(slot).part(usize::from(endpoint), entry_words);
    match context.read(0) & 0b111 {
        1 => EndpointState::Running,
        2 => EndpointState::Halted,
        _ => EndpointState::Other,
    }
}

/// 명령에 넘길 입력 컨텍스트를 만드는 도구.
pub struct InputContext {
    memory: Region,
    /// 항목 하나의 크기. 컨트롤러에 따라 32바이트 또는 64바이트이다.
    entry_words: usize,
}

impl InputContext {
    pub fn new(entry_words: usize) -> Self {
        let memory = memory::input_context();
        memory.clear();
        Self {
            memory,
            entry_words,
        }
    }

    pub fn address(&self) -> u64 {
        self.memory.address()
    }

    /// 새 장치의 위치와 속도를 적는다.
    pub fn set_new_slot(&mut self, link: &Link) {
        let speed = match link.speed {
            Speed::Full => 1,
            Speed::Low => 2,
            Speed::High => 3,
        };
        let slot = self.include(SLOT_INDEX as u8);
        slot.write(
            0,
            link.route | (speed << 20) | (u32::from(CONTROL_ENDPOINT) << SLOT_LAST_ENTRY_SHIFT),
        );
        slot.write(1, u32::from(link.root_port) << 16);
        if let Some(split) = link.split {
            // 분할 전송은 하드웨어가 처리한다. 맡길 허브만 알려 주면 된다.
            slot.write(
                2,
                u32::from(split.hub_address) | (u32::from(split.port) << 8),
            );
        }
    }

    /// 이 장치가 허브라고 표시한다.
    pub fn set_hub(&mut self, slot: u8, port_count: u8, think_time: u8) {
        let entry = self.copy_slot(slot);
        entry.write(0, entry.read(0) | SLOT_HUB);
        entry.write(
            1,
            entry.read(1) & 0x00ff_ffff | (u32::from(port_count) << 24),
        );
        entry.write(
            2,
            entry.read(2) & !(0b11 << 16) | (u32::from(think_time) << 16),
        );
    }

    pub fn set_control_endpoint(&mut self, max_packet_size: u16, ring: u64) {
        let entry = self.include(CONTROL_ENDPOINT);
        write_endpoint(entry, ENDPOINT_TYPE_CONTROL, max_packet_size, ring);
        entry.write(4, SETUP_BYTES); // 평균 전송 크기
    }

    /// `interval`은 확인 주기이며 125us × 2^interval을 뜻한다.
    pub fn add_interrupt_endpoint(
        &mut self,
        slot: u8,
        endpoint: u8,
        max_packet_size: u16,
        interval: u32,
        ring: u64,
    ) {
        let entry = self.copy_slot(slot);
        let last = u32::from(endpoint) << SLOT_LAST_ENTRY_SHIFT;
        entry.write(0, entry.read(0) & !SLOT_LAST_ENTRY_MASK | last);

        let entry = self.include(endpoint);
        write_endpoint(entry, ENDPOINT_TYPE_INTERRUPT_IN, max_packet_size, ring);
        entry.write(0, interval << 16);
        // 평균 전송 크기와 주기마다 전송할 최대 크기
        let size = u32::from(max_packet_size);
        entry.write(4, size | (size << 16));
    }

    /// 현재 슬롯 정보를 가져온다. 바꾸지 않을 값도 함께 넘겨야 하기 때문이다.
    fn copy_slot(&mut self, slot: u8) -> Region {
        let current = memory::device_context(slot);
        let entry = self.include(SLOT_INDEX as u8);
        for word in 0..3 {
            entry.write(word, current.read(word));
        }
        entry
    }

    /// `index`번 항목을 이번 명령에 포함하고 그 자리를 돌려준다.
    fn include(&mut self, index: u8) -> Region {
        let control = self.memory.part(0, self.entry_words);
        control.write(1, control.read(1) | (1 << index));
        self.memory.part(usize::from(index) + 1, self.entry_words)
    }
}

fn write_endpoint(entry: Region, kind: u32, max_packet_size: u16, ring: u64) {
    entry.write(
        1,
        (MAX_ATTEMPTS << 1) | (kind << 3) | (u32::from(max_packet_size) << 16),
    );
    entry.write_u64(2, ring);
}
