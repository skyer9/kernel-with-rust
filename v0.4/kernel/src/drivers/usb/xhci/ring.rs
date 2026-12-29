//! 링: 커널과 컨트롤러가 일을 주고받는 순환 목록.
//!
//! 링의 항목(TRB)은 16바이트이다. 넣는 쪽과 꺼내는 쪽은 서로의 위치를 묻는 대신 항목마다
//! 있는 사이클 비트를 본다. 넣는 쪽은 링을 한 바퀴 돌 때마다 이 비트의 값을 뒤집으므로,
//! 값이 기대와 같으면 새 항목이고 다르면 지난 바퀴의 항목이다.

use super::memory::Region;
use crate::arch::cpu;

pub const RING_TRBS: usize = 64;
const TRB_WORDS: usize = 4;
const TRB_BYTES: u64 = 16;

const CYCLE: u32 = 1 << 0;
/// 링크 항목: 이 항목을 지나면 사이클 비트의 값을 뒤집는다.
const LINK_TOGGLE_CYCLE: u32 = 1 << 1;
const TYPE_SHIFT: u32 = 10;
const TYPE_MASK: u32 = 0x3f;

/// 항목의 종류.
pub mod trb {
    pub const NORMAL: u32 = 1;
    pub const SETUP: u32 = 2;
    pub const DATA: u32 = 3;
    pub const STATUS: u32 = 4;
    pub const LINK: u32 = 6;
    pub const ENABLE_SLOT: u32 = 9;
    pub const DISABLE_SLOT: u32 = 10;
    pub const ADDRESS_DEVICE: u32 = 11;
    pub const CONFIGURE_ENDPOINT: u32 = 12;
    pub const EVALUATE_CONTEXT: u32 = 13;
    pub const RESET_ENDPOINT: u32 = 14;
    pub const STOP_ENDPOINT: u32 = 15;
    pub const SET_DEQUEUE: u32 = 16;
    pub const TRANSFER_EVENT: u32 = 32;
    pub const COMMAND_EVENT: u32 = 33;
}

/// 링에 넣을 항목. 의미는 종류마다 다르다.
pub struct Trb {
    pub kind: u32,
    pub parameter: u64,
    pub status: u32,
    /// 종류와 사이클 비트를 뺀 나머지 제어 비트
    pub flags: u32,
}

/// 커널이 넣고 컨트롤러가 꺼내는 링 (명령, 전송).
/// 마지막 항목은 맨 앞으로 돌아가는 링크로 쓴다.
#[derive(Clone, Copy)]
pub struct ProducerRing {
    memory: Region,
    index: usize,
    cycle: bool,
}

impl ProducerRing {
    /// 빈 링으로 만든다.
    pub fn new(memory: Region) -> Self {
        memory.clear();
        Self {
            memory,
            index: 0,
            cycle: true,
        }
    }

    /// 항목을 넣고 그 주소를 돌려준다. 완료 이벤트가 이 주소로 항목을 가리킨다.
    /// 한 번에 전송 하나만 하므로 아직 처리되지 않은 항목을 덮어쓸 일은 없다.
    pub fn push(&mut self, trb: &Trb) -> u64 {
        let address = self.next_address();
        self.write(trb);
        self.index += 1;
        if self.index == RING_TRBS - 1 {
            self.write(&Trb {
                kind: trb::LINK,
                parameter: self.memory.address(),
                status: 0,
                flags: LINK_TOGGLE_CYCLE,
            });
            self.index = 0;
            self.cycle = !self.cycle;
        }
        address
    }

    /// 다음 항목을 넣을 자리를 컨트롤러에 알리는 값 (최하위 비트는 사이클 비트).
    /// 링크 항목을 가리키는 일은 없다. VL805는 링크에서 시작하지 못한다.
    pub fn dequeue_pointer(&self) -> u64 {
        self.next_address() | u64::from(self.cycle)
    }

    fn next_address(&self) -> u64 {
        self.memory.address() + self.index as u64 * TRB_BYTES
    }

    fn write(&self, trb: &Trb) {
        let memory = self.memory.part(self.index, TRB_WORDS);
        memory.write_u64(0, trb.parameter);
        memory.write(2, trb.status);
        // 사이클 비트가 바뀌는 순간 컨트롤러가 읽을 수 있으므로 마지막에 쓴다.
        cpu::data_sync_barrier();
        memory.write(
            3,
            trb.flags | (trb.kind << TYPE_SHIFT) | if self.cycle { CYCLE } else { 0 },
        );
    }
}

/// 컨트롤러가 알려 준 일: 명령이나 전송이 끝났다, 포트 상태가 바뀌었다 등.
#[derive(Clone, Copy)]
pub struct Event {
    /// 끝난 항목의 주소
    pub trb: u64,
    status: u32,
    control: u32,
}

impl Event {
    pub fn kind(&self) -> u32 {
        (self.control >> TYPE_SHIFT) & TYPE_MASK
    }

    pub fn completion_code(&self) -> u32 {
        self.status >> 24
    }

    /// 전송 이벤트: 요청한 크기 중 전송하지 못한 바이트 수
    pub fn bytes_left(&self) -> usize {
        (self.status & 0xff_ffff) as usize
    }

    pub fn slot(&self) -> u8 {
        (self.control >> 24) as u8
    }
}

/// 컨트롤러가 넣고 커널이 꺼내는 링. 링크 항목 없이 끝에서 처음으로 돌아간다.
pub struct EventRing {
    memory: Region,
    index: usize,
    cycle: bool,
}

impl EventRing {
    pub fn new(memory: Region) -> Self {
        memory.clear();
        Self {
            memory,
            index: 0,
            cycle: true,
        }
    }

    pub fn pop(&mut self) -> Option<Event> {
        let memory = self.memory.part(self.index, TRB_WORDS);
        let control = memory.read(3);
        if (control & CYCLE != 0) != self.cycle {
            return None;
        }
        // 사이클 비트를 확인한 뒤에 나머지를 읽어야 한다.
        cpu::data_sync_barrier();
        let event = Event {
            trb: u64::from(memory.read(0)) | (u64::from(memory.read(1)) << 32),
            status: memory.read(2),
            control,
        };
        // 다 읽기 전에 "이 자리를 다시 써도 된다"(ERDP)고 알리면 안 된다.
        cpu::data_sync_barrier();
        self.index += 1;
        if self.index == RING_TRBS {
            self.index = 0;
            self.cycle = !self.cycle;
        }
        Some(event)
    }

    /// 다음에 읽을 자리. 컨트롤러는 이 앞까지의 자리를 다시 쓸 수 있다.
    pub fn next_address(&self) -> u64 {
        self.memory.address() + self.index as u64 * TRB_BYTES
    }
}
