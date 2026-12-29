//! SD 카드.
//!
//! 카드와는 "명령 → 응답"을 주고받고, 데이터는 따로 있는 선으로 512바이트씩 온다.
//! 전기 신호는 SDHCI라는 표준 컨트롤러가 처리한다.
//!
//! Pi 4의 카드는 EMMC2 컨트롤러에 연결되어 있다. QEMU는 이전 세대의 컨트롤러(EMMC)에
//! 연결하므로, EMMC2에 카드가 없으면 그쪽도 확인한다.

use super::{mailbox, mmio};
use crate::arch::timer;
use crate::bsp::memory_map::{EMMC_BASE, EMMC2_BASE};
use crate::fs::{BlockDevice, SECTOR_SIZE, Sector};
use core::{fmt, time::Duration};

// 레지스터의 위치. 컨트롤러가 32비트 접근만 지원하므로 규격의 작은 레지스터들을 묶어서 쓴다.
const BLOCK: usize = 0x04;
const ARGUMENT: usize = 0x08;
const COMMAND: usize = 0x0c;
const RESPONSE: usize = 0x10;
const DATA: usize = 0x20;
const STATUS: usize = 0x24;
const CONTROL0: usize = 0x28;
const CONTROL1: usize = 0x2c;
const EVENTS: usize = 0x30;
const EVENTS_ENABLE: usize = 0x34;
const EVENTS_SIGNAL: usize = 0x38;

const STATUS_COMMAND_BUSY: u32 = 1 << 0;
const STATUS_DATA_BUSY: u32 = 1 << 1;

const CONTROL0_4BIT: u32 = 1 << 1;
/// 카드 전원 켜기, 3.3V
const CONTROL0_POWER: u32 = 0x0f << 8;

const CONTROL1_INTERNAL_CLOCK: u32 = 1 << 0;
const CONTROL1_CLOCK_STABLE: u32 = 1 << 1;
const CONTROL1_CARD_CLOCK: u32 = 1 << 2;
const CONTROL1_DIVIDER_MASK: u32 = 0xffc0;
/// 데이터를 기다리는 시간. 가장 긴 값이다.
const CONTROL1_TIMEOUT: u32 = 0x0e << 16;
const CONTROL1_RESET_ALL: u32 = 1 << 24;
const CONTROL1_RESET_LINES: u32 = 0b11 << 25;

const EVENT_COMMAND_DONE: u32 = 1 << 0;
const EVENT_TRANSFER_DONE: u32 = 1 << 1;
const EVENT_WRITE_READY: u32 = 1 << 4;
const EVENT_READ_READY: u32 = 1 << 5;
const EVENT_ERROR: u32 = 1 << 15;

// 명령: 번호(비트 24~29), 응답의 길이, 응답을 검사하는 방법, 데이터가 있는지.
const RESPONSE_LONG: u32 = 0b01 << 16;
const RESPONSE_SHORT: u32 = 0b10 << 16;
const RESPONSE_BUSY: u32 = 0b11 << 16;
const CHECK_CRC: u32 = 1 << 19;
const CHECK_INDEX: u32 = 1 << 20;
const HAS_DATA: u32 = 1 << 21;
const DATA_FROM_CARD: u32 = 1 << 4;
const CHECKED: u32 = RESPONSE_SHORT | CHECK_CRC | CHECK_INDEX;

const GO_IDLE: u32 = 0;
const ALL_SEND_CID: u32 = 2 << 24 | RESPONSE_LONG | CHECK_CRC;
const SEND_RELATIVE_ADDRESS: u32 = 3 << 24 | CHECKED;
const SELECT_CARD: u32 = 7 << 24 | RESPONSE_BUSY | CHECK_CRC | CHECK_INDEX;
const SEND_INTERFACE_CONDITION: u32 = 8 << 24 | CHECKED;
const SET_BLOCK_LENGTH: u32 = 16 << 24 | CHECKED;
const READ_SINGLE_BLOCK: u32 = 17 << 24 | CHECKED | HAS_DATA | DATA_FROM_CARD;
const SEND_STATUS: u32 = 13 << 24 | CHECKED;
const WRITE_SINGLE_BLOCK: u32 = 24 << 24 | CHECKED | HAS_DATA;
/// 다음 명령은 SD 카드 전용 명령이라고 알린다.
const APPLICATION_COMMAND: u32 = 55 << 24 | CHECKED;
const APP_SET_BUS_WIDTH: u32 = 6 << 24 | CHECKED;
const APP_SEND_OPERATING_CONDITION: u32 = 41 << 24 | RESPONSE_SHORT;

/// 2.7~3.6V 사용, 카드가 그대로 돌려주는 확인용 값
const INTERFACE_CONDITION: u32 = 0x1aa;
const BUS_WIDTH_4BIT: u32 = 2;
/// 3.2~3.4V 사용, 2GB보다 큰 카드 지원
const OPERATING_CONDITION: u32 = 1 << 30 | 0b11 << 20;
const CARD_READY: u32 = 1 << 31;
/// 카드가 주소를 바이트가 아니라 섹터 단위로 받는다. (SDHC, SDXC)
const CARD_HIGH_CAPACITY: u32 = 1 << 30;
/// 카드 상태의 비트 9~12: 지금 하는 일. 4이면 다음 명령을 받을 수 있다.
const CARD_STATE_SHIFT: u32 = 9;
const CARD_STATE_TRANSFER: u32 = 4;
/// 카드 상태에서 오류를 뜻하는 비트
const CARD_ERRORS: u32 = 0xfff8_0000;

/// 카드를 처음 찾을 때 쓰는 속도와 그 뒤의 속도
const IDENTIFICATION_HZ: u32 = 400_000;
const TRANSFER_HZ: u32 = 25_000_000;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(1);
const READY_TIMEOUT: Duration = Duration::from_secs(1);
const POWER_DELAY: Duration = Duration::from_millis(5);
const CLOCK_DELAY: Duration = Duration::from_millis(2);
/// 카드가 받은 내용을 저장하는 데 걸리는 시간. SDXC는 최대 0.5초이다.
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);
const ATTEMPTS: usize = 3;

#[derive(Debug)]
pub enum Error {
    NoCard,
    /// 컨트롤러의 클럭을 알 수 없다.
    Clock,
    /// 컨트롤러가 응답하지 않는다.
    Timeout,
    /// 명령이 실패했다.
    Command {
        index: u32,
        events: u32,
    },
    /// 카드가 읽기나 쓰기를 거절했다. (카드 상태)
    Card(u32),
    /// 카드가 준비되지 않거나 지원하지 않는 종류이다.
    Unsupported,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NoCard => write!(f, "no card"),
            Self::Clock => write!(f, "unknown clock rate"),
            Self::Timeout => write!(f, "controller timeout"),
            Self::Command { index, events } => {
                write!(f, "command {index} failed (events {events:#010x})")
            }
            Self::Card(status) => write!(f, "card error (status {status:#010x})"),
            Self::Unsupported => write!(f, "unsupported card"),
        }
    }
}

pub struct SdCard {
    controller: Controller,
    high_capacity: bool,
    /// 준비할 때 카드에게 받은 주소. 상태를 물어볼 때 쓴다.
    address: u32,
}

impl SdCard {
    /// 카드를 찾아 읽을 준비를 한다. 메일박스를 쓰므로 부팅 중에만 부른다.
    pub fn new() -> Result<Self, Error> {
        // QEMU는 이 요청들을 처리하지 않는다. 실패해도 카드를 쓸 수 있을 때가 많으므로 계속한다.
        let _ = mailbox::power_on_sd();
        let _ = mailbox::use_3v3_for_sd();
        timer::spin_for(POWER_DELAY);

        match Self::start(EMMC2_BASE, mailbox::CLOCK_EMMC2) {
            Err(Error::NoCard) => Self::start(EMMC_BASE, mailbox::CLOCK_EMMC),
            result => result,
        }
    }

    fn start(base: usize, clock: u32) -> Result<Self, Error> {
        let controller = Controller { base };
        controller.power_on()?;
        let base_hz = mailbox::clock_rate(clock)
            .ok()
            .filter(|hz| *hz > 0)
            .ok_or(Error::Clock)?;
        controller.set_clock(base_hz, IDENTIFICATION_HZ)?;

        controller.send(GO_IDLE, 0)?;
        // Pi 4에서는 카드가 꽂혔는지 알려 주는 신호를 믿을 수 없다. 첫 응답이 없으면 카드가
        // 없는 것으로 본다. 이 명령을 모르는 아주 오래된 카드(2006년 이전)도 마찬가지이다.
        let echo = controller
            .send(SEND_INTERFACE_CONDITION, INTERFACE_CONDITION)
            .map_err(|_| Error::NoCard)?;
        if echo & 0xfff != INTERFACE_CONDITION {
            return Err(Error::Unsupported);
        }

        // 카드가 내부 준비를 마칠 때까지 되풀이해서 묻는다.
        let mut condition = Ok(0);
        timer::wait_until(READY_TIMEOUT, || {
            condition = controller.send_app(APP_SEND_OPERATING_CONDITION, OPERATING_CONDITION, 0);
            !matches!(condition, Ok(c) if c & CARD_READY == 0)
        });
        let condition = condition?;
        if condition & CARD_READY == 0 {
            return Err(Error::Unsupported);
        }

        // 카드에게 주소를 받고, 그 주소로 카드를 선택한다.
        controller.send(ALL_SEND_CID, 0)?;
        let address = controller.send(SEND_RELATIVE_ADDRESS, 0)? & 0xffff_0000;
        controller.send(SELECT_CARD, address)?;
        controller.send(SET_BLOCK_LENGTH, SECTOR_SIZE as u32)?;
        controller.send_app(APP_SET_BUS_WIDTH, BUS_WIDTH_4BIT, address)?;
        controller.use_4bit_bus();
        controller.set_clock(base_hz, TRANSFER_HZ)?;
        Ok(Self {
            controller,
            high_capacity: condition & CARD_HIGH_CAPACITY != 0,
            address,
        })
    }

    /// 읽기와 쓰기 명령에 넣을 위치.
    fn position(&self, sector: u32) -> Result<u32, Error> {
        if self.high_capacity {
            Ok(sector)
        } else {
            sector
                .checked_mul(SECTOR_SIZE as u32)
                .ok_or(Error::Unsupported)
        }
    }

    /// 잡음 때문에 한 번씩 실패할 수 있으므로 몇 번 다시 한다. 같은 내용을 다시 써도 괜찮다.
    fn retry(
        &self,
        mut transfer: impl FnMut(&Controller) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut result = Err(Error::Timeout);
        for _ in 0..ATTEMPTS {
            result = transfer(&self.controller);
            if result.is_ok() {
                break;
            }
            self.controller.reset_lines()?;
        }
        result
    }
}

impl BlockDevice for SdCard {
    type Error = Error;

    fn read(&mut self, sector: u32, buffer: &mut Sector) -> Result<(), Error> {
        let position = self.position(sector)?;
        self.retry(|controller| controller.read_block(position, buffer))
    }

    fn write(&mut self, sector: u32, data: &Sector) -> Result<(), Error> {
        let position = self.position(sector)?;
        self.retry(|controller| {
            controller.write_block(position, data)?;
            controller.wait_until_stored(self.address)
        })
    }
}

struct Controller {
    base: usize,
}

impl Controller {
    /// 컨트롤러를 리셋하고 카드의 전원을 켠다.
    fn power_on(&self) -> Result<(), Error> {
        self.write(CONTROL1, CONTROL1_RESET_ALL);
        self.wait(CONTROL1, |v| v & CONTROL1_RESET_ALL == 0)?;
        self.write(CONTROL0, CONTROL0_POWER);
        timer::spin_for(CLOCK_DELAY);
        // 상태는 EVENTS에 기록하되, 인터럽트로 알리지는 않는다.
        self.write(EVENTS_SIGNAL, 0);
        self.write(EVENTS_ENABLE, u32::MAX);
        Ok(())
    }

    fn set_clock(&self, base_hz: u32, target_hz: u32) -> Result<(), Error> {
        // 카드 클럭 = 기본 클럭 / (2 × divider). 목표보다 빨라지지 않게 올림한다.
        let divider = base_hz.div_ceil(2 * target_hz);
        if divider > 0x3ff {
            return Err(Error::Clock);
        }
        let mut control = self.read(CONTROL1) & !(CONTROL1_CARD_CLOCK | CONTROL1_DIVIDER_MASK);
        // 카드 클럭을 멈춘 뒤에 바꿔야 한다.
        self.write(CONTROL1, control);
        // divider의 하위 8비트는 비트 8~15에, 상위 2비트는 비트 6~7에 들어간다.
        control |= (divider & 0xff) << 8 | (divider >> 8) << 6;
        control &= !(0x0f << 16);
        control |= CONTROL1_TIMEOUT | CONTROL1_INTERNAL_CLOCK;
        self.write(CONTROL1, control);
        self.wait(CONTROL1, |v| v & CONTROL1_CLOCK_STABLE != 0)?;
        self.write(CONTROL1, control | CONTROL1_CARD_CLOCK);
        timer::spin_for(CLOCK_DELAY);
        Ok(())
    }

    fn use_4bit_bus(&self) {
        self.write(CONTROL0, self.read(CONTROL0) | CONTROL0_4BIT);
    }

    /// 명령을 보내고 응답의 첫 32비트를 돌려준다.
    fn send(&self, command: u32, argument: u32) -> Result<u32, Error> {
        let busy = command & RESPONSE_BUSY == RESPONSE_BUSY;
        let mut lines = STATUS_COMMAND_BUSY;
        if busy || command & HAS_DATA != 0 {
            lines |= STATUS_DATA_BUSY;
        }
        self.wait(STATUS, |v| v & lines == 0)?;
        self.write(EVENTS, u32::MAX); // 지난 기록을 지운다
        self.write(ARGUMENT, argument);
        self.write(COMMAND, command);
        self.wait_event(EVENT_COMMAND_DONE, command)?;
        let response = self.read(RESPONSE);
        if busy {
            self.wait_event(EVENT_TRANSFER_DONE, command)?;
        }
        Ok(response)
    }

    fn send_app(&self, command: u32, argument: u32, address: u32) -> Result<u32, Error> {
        self.send(APPLICATION_COMMAND, address)?;
        self.send(command, argument)
    }

    fn read_block(&self, address: u32, buffer: &mut Sector) -> Result<(), Error> {
        self.write(BLOCK, 1 << 16 | SECTOR_SIZE as u32);
        let status = self.send(READ_SINGLE_BLOCK, address)?;
        if status & CARD_ERRORS != 0 {
            return Err(Error::Card(status));
        }
        self.wait_event(EVENT_READ_READY, READ_SINGLE_BLOCK)?;
        for word in buffer.as_chunks_mut::<4>().0 {
            *word = self.read(DATA).to_le_bytes();
        }
        self.wait_event(EVENT_TRANSFER_DONE, READ_SINGLE_BLOCK)
    }

    fn write_block(&self, address: u32, data: &Sector) -> Result<(), Error> {
        self.write(BLOCK, 1 << 16 | SECTOR_SIZE as u32);
        let status = self.send(WRITE_SINGLE_BLOCK, address)?;
        if status & CARD_ERRORS != 0 {
            return Err(Error::Card(status));
        }
        self.wait_event(EVENT_WRITE_READY, WRITE_SINGLE_BLOCK)?;
        for word in data.as_chunks::<4>().0 {
            self.write(DATA, u32::from_le_bytes(*word));
        }
        self.wait_event(EVENT_TRANSFER_DONE, WRITE_SINGLE_BLOCK)
    }

    /// 카드가 받은 내용을 저장할 때까지 기다리고, 저장에 실패했는지 확인한다.
    fn wait_until_stored(&self, card: u32) -> Result<(), Error> {
        let mut status = Ok(0);
        let stored = timer::wait_until(WRITE_TIMEOUT, || {
            status = self.send(SEND_STATUS, card);
            match status {
                Ok(status) => {
                    status & CARD_ERRORS != 0
                        || (status >> CARD_STATE_SHIFT) & 0xf == CARD_STATE_TRANSFER
                }
                Err(_) => true,
            }
        });
        let status = status?;
        if status & CARD_ERRORS != 0 {
            Err(Error::Card(status))
        } else if stored {
            Ok(())
        } else {
            Err(Error::Timeout)
        }
    }

    /// 실패한 명령이나 전송을 중단하고, 다음 명령을 받을 수 있게 한다.
    fn reset_lines(&self) -> Result<(), Error> {
        self.write(CONTROL1, self.read(CONTROL1) | CONTROL1_RESET_LINES);
        self.wait(CONTROL1, |v| v & CONTROL1_RESET_LINES == 0)
    }

    /// `event`가 기록될 때까지 기다린 뒤 지운다.
    fn wait_event(&self, event: u32, command: u32) -> Result<(), Error> {
        let mut events = 0;
        let arrived = timer::wait_until(COMMAND_TIMEOUT, || {
            events = self.read(EVENTS);
            events & (event | EVENT_ERROR) != 0
        });
        if !arrived || events & EVENT_ERROR != 0 {
            return Err(Error::Command {
                index: command >> 24,
                events,
            });
        }
        self.write(EVENTS, event);
        Ok(())
    }

    fn wait(&self, register: usize, condition: impl Fn(u32) -> bool) -> Result<(), Error> {
        if timer::wait_until(COMMAND_TIMEOUT, || condition(self.read(register))) {
            Ok(())
        } else {
            Err(Error::Timeout)
        }
    }

    fn read(&self, register: usize) -> u32 {
        // SAFETY: SDHCI 레지스터는 유효한 MMIO 주소이다.
        unsafe { mmio::read(self.base + register) }
    }

    fn write(&self, register: usize, value: u32) {
        // SAFETY: 위와 같다. DMA를 쓰지 않으므로 메모리를 건드리지 않는다.
        unsafe { mmio::write(self.base + register, value) }
    }
}
