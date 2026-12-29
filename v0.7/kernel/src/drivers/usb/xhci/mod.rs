//! xHCI (USB 3) 호스트 컨트롤러. Pi 4의 USB-A 포트를 담당한다.
//!
//! DWC2에서는 커널이 패킷 단위까지 관리하지만, xHCI에는 할 일을 메모리에 적어 맡긴다.
//! 주소 배정, 재시도, 분할 전송, 전송 시점은 컨트롤러가 처리한다.
//!
//! USB 2 장치만 지원한다. SuperSpeed(USB 3) 장치는 알림만 출력한다.
//!
//! - `memory`: 컨트롤러와 함께 쓰는 메모리
//! - `ring`: 명령, 전송, 이벤트를 주고받는 순환 목록
//! - `context`: 장치와 엔드포인트의 상태
//! - `transfer`: 명령과 USB 전송

mod context;
mod memory;
mod ring;
mod transfer;

use super::Speed;
use super::device;
use crate::arch::{cpu, timer};
use crate::drivers::{mmio, pcie};
use core::fmt;
use core::time::Duration;
use memory::{MAX_SCRATCHPADS, MAX_SLOTS};
use ring::{EventRing, ProducerRing, RING_TRBS};

/// xHCI 컨트롤러의 PCI 장치 종류: 직렬 버스(0c), USB(03), xHCI(30)
const CLASS_XHCI: u32 = 0x0c_0330;

// 컨트롤러 정보 (레지스터 영역의 맨 앞)
/// 상위 16비트: 규격 버전(BCD), 하위 8비트: 이 정보 영역의 길이
const CAPLENGTH_VERSION: usize = 0x00;
const HCSPARAMS1: usize = 0x04;
const HCSPARAMS2: usize = 0x08;
const HCCPARAMS1: usize = 0x10;
const DOORBELL_OFFSET: usize = 0x14;
const RUNTIME_OFFSET: usize = 0x18;

// 동작 레지스터
const USBCMD: usize = 0x00;
const USBSTS: usize = 0x04;
const PAGESIZE: usize = 0x08;
const CRCR: usize = 0x18; // 명령 링의 주소
const DCBAAP: usize = 0x30; // 장치 컨텍스트 목록의 주소
const CONFIG: usize = 0x38;
const PORTSC: usize = 0x400;
const PORT_REGISTERS_SIZE: usize = 0x10;

// 실행 중 레지스터
const MFINDEX: usize = 0x00;
const ERSTSZ: usize = 0x28;
const ERSTBA: usize = 0x30;
const ERDP: usize = 0x38;

const USBCMD_RUN: u32 = 1 << 0;
const USBCMD_RESET: u32 = 1 << 1;
const USBSTS_HALTED: u32 = 1 << 0;
const USBSTS_NOT_READY: u32 = 1 << 11;
const PAGESIZE_4K: u32 = 1 << 0;
const HCCPARAMS1_64_BYTE_CONTEXT: u32 = 1 << 2;
const ERDP_HANDLER_BUSY: u64 = 1 << 3; // 1을 쓰면 지워진다

const PORTSC_CONNECTED: u32 = 1 << 0;
const PORTSC_ENABLED: u32 = 1 << 1; // 1을 쓰면 포트가 꺼진다
const PORTSC_RESET: u32 = 1 << 4;
const PORTSC_POWER: u32 = 1 << 9;
const PORTSC_SPEED_SHIFT: u32 = 10;
const PORTSC_SPEED_MASK: u32 = 0xf;
const PORTSC_RESET_CHANGED: u32 = 1 << 21;
/// 포트 상태가 바뀌었다는 표시들 (비트 17~23). 1을 쓰면 지워진다.
const PORTSC_CHANGES: u32 = 0x7f << 17;

/// 확장 정보 중 "지원하는 USB 버전과 해당 포트 범위"
const EXTENDED_PROTOCOL: u32 = 2;

const REGISTER_TIMEOUT: Duration = Duration::from_secs(1);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
/// 연결 신호가 안정될 때까지 기다리는 시간 (USB 2.0 규격: 100ms 이상).
const DEBOUNCE: Duration = Duration::from_millis(100);
/// 리셋 뒤 장치가 준비할 시간 (USB 2.0 규격: 10ms 이상).
const RESET_RECOVERY: Duration = Duration::from_millis(20);

pub enum Error {
    /// 컨트롤러가 제한 시간 안에 이 작업을 끝내지 못했다.
    Timeout(&'static str),
    /// 4KB 페이지를 지원하지 않는다.
    PageSize,
    /// 컨트롤러가 요구하는 작업 공간이 너무 크다 (페이지 수).
    Scratchpads(usize),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout(what) => write!(f, "xHCI {what} timeout"),
            Self::PageSize => write!(f, "4 KiB pages not supported"),
            Self::Scratchpads(count) => write!(f, "needs {count} scratchpad pages"),
        }
    }
}

pub struct Xhci {
    capability: usize,
    operational: usize,
    runtime: usize,
    doorbells: usize,
    /// 컨텍스트 항목 하나의 크기 (4바이트 단위)
    context_words: usize,
    commands: ProducerRing,
    events: EventRing,
    control_rings: [Option<ProducerRing>; MAX_SLOTS + 1],
    interrupt: Option<transfer::InterruptEndpoint>,
}

impl Xhci {
    /// xHCI가 아닌 장치이면 `None`.
    pub fn new(device: &pcie::Device) -> Option<Result<Self, Error>> {
        (device.class == CLASS_XHCI).then(|| Self::init(device.registers))
    }

    fn init(base: usize) -> Result<Self, Error> {
        let mut xhci = Self {
            capability: base,
            operational: base + (read(base + CAPLENGTH_VERSION) & 0xff) as usize,
            runtime: base + (read(base + RUNTIME_OFFSET) & !0x1f) as usize,
            doorbells: base + (read(base + DOORBELL_OFFSET) & !0b11) as usize,
            context_words: if read(base + HCCPARAMS1) & HCCPARAMS1_64_BYTE_CONTEXT != 0 {
                16
            } else {
                8
            },
            commands: ProducerRing::new(memory::command_ring()),
            events: EventRing::new(memory::event_ring()),
            control_rings: [None; MAX_SLOTS + 1],
            interrupt: None,
        };
        xhci.reset()?;
        xhci.setup_memory()?;
        xhci.start()?;
        Ok(xhci)
    }

    /// 규격 버전 (주 번호, 부 번호). BCD이므로 16진수로 출력해야 한다.
    pub fn version(&self) -> (u32, u32) {
        let version = read(self.capability + CAPLENGTH_VERSION) >> 16;
        (version >> 8, version & 0xff)
    }

    /// 루트 포트 수. 단자 하나가 USB 2와 USB 3 포트로 나뉘어 있을 수 있다.
    pub fn port_count(&self) -> u8 {
        (read(self.capability + HCSPARAMS1) >> 24) as u8
    }

    fn reset(&mut self) -> Result<(), Error> {
        let command = self.operational + USBCMD;
        let status = self.operational + USBSTS;
        wait_for("ready", || read(status) & USBSTS_NOT_READY == 0)?;
        write(command, read(command) & !USBCMD_RUN);
        wait_for("halt", || read(status) & USBSTS_HALTED != 0)?;
        write(command, USBCMD_RESET);
        wait_for("reset", || read(command) & USBCMD_RESET == 0)?;
        wait_for("ready", || read(status) & USBSTS_NOT_READY == 0)
    }

    /// 함께 쓸 메모리의 위치를 컨트롤러에 알린다.
    fn setup_memory(&mut self) -> Result<(), Error> {
        if read(self.operational + PAGESIZE) & PAGESIZE_4K == 0 {
            return Err(Error::PageSize);
        }
        let contexts = memory::context_addresses();
        contexts.clear();

        // 컨트롤러가 내부 작업에 쓸 메모리. 필요한 양은 컨트롤러가 정한다.
        let params = read(self.capability + HCSPARAMS2);
        let scratchpads = (((params >> 16) & 0x3e0) | (params >> 27)) as usize;
        if scratchpads > MAX_SCRATCHPADS {
            return Err(Error::Scratchpads(scratchpads));
        }
        if scratchpads > 0 {
            let list = memory::scratchpad_addresses();
            for i in 0..scratchpads {
                let page = memory::scratchpad(i);
                page.clear();
                list.write_u64(i * 2, page.address());
            }
            contexts.write_u64(0, list.address());
        }

        let max_slots = (read(self.capability + HCSPARAMS1) & 0xff).min(MAX_SLOTS as u32);
        write(self.operational + CONFIG, max_slots);
        write_u64(self.operational + DCBAAP, contexts.address());
        write_u64(self.operational + CRCR, self.commands.dequeue_pointer());

        // 이벤트 링은 여러 조각으로 나눌 수 있어서 [주소, 크기] 표로 알려 준다. 조각 하나만 쓴다.
        let table = memory::event_ring_table();
        table.write_u64(0, self.events.next_address());
        table.write(2, RING_TRBS as u32);
        table.write(3, 0);
        cpu::data_sync_barrier();
        write(self.runtime + ERSTSZ, 1);
        write_u64(self.runtime + ERDP, self.events.next_address());
        write_u64(self.runtime + ERSTBA, table.address());
        Ok(())
    }

    fn start(&mut self) -> Result<(), Error> {
        write(self.operational + USBCMD, USBCMD_RUN); // 인터럽트는 켜지 않는다
        let status = self.operational + USBSTS;
        wait_for("start", || read(status) & USBSTS_HALTED == 0)
    }

    /// 모든 루트 포트에 전원을 넣고, 장치가 연결될 때까지 잠시 기다린다.
    pub fn power_root_ports(&mut self) {
        for port in 1..=self.port_count() {
            self.modify_port(port, PORTSC_POWER);
        }
        let connected =
            || (1..=self.port_count()).any(|port| self.read_port(port) & PORTSC_CONNECTED != 0);
        if timer::wait_until(CONNECT_TIMEOUT, connected) {
            timer::spin_for(DEBOUNCE);
        }
    }

    /// 포트에 장치가 있으면 리셋한 뒤 속도를 돌려준다. 없으면 `None`.
    pub fn connect_root_port(&mut self, port: u8) -> Result<Option<Speed>, device::Error> {
        if self.read_port(port) & PORTSC_CONNECTED == 0 {
            return Ok(None);
        }
        if !self.is_usb2_port(port) {
            return Err(device::Error::SuperSpeed);
        }
        self.modify_port(port, PORTSC_CHANGES);
        self.modify_port(port, PORTSC_RESET);
        let finished = || self.read_port(port) & PORTSC_RESET_CHANGED != 0;
        let finished = timer::wait_until(CONNECT_TIMEOUT, finished);
        let status = self.read_port(port);
        self.modify_port(port, PORTSC_CHANGES);
        if !finished || status & PORTSC_ENABLED == 0 {
            return Err(device::Error::PortReset);
        }
        timer::spin_for(RESET_RECOVERY);
        match (status >> PORTSC_SPEED_SHIFT) & PORTSC_SPEED_MASK {
            1 => Ok(Some(Speed::Full)),
            2 => Ok(Some(Speed::Low)),
            3 => Ok(Some(Speed::High)),
            _ => Err(device::Error::PortReset),
        }
    }

    /// USB 2 신호를 쓰는 포트인지, 확장 정보 목록에서 찾는다.
    fn is_usb2_port(&self, port: u8) -> bool {
        let mut offset = (read(self.capability + HCCPARAMS1) >> 16) as usize * 4;
        while offset != 0 {
            let header = read(self.capability + offset);
            let major_version = header >> 24;
            if header & 0xff == EXTENDED_PROTOCOL && major_version == 2 {
                let ports = read(self.capability + offset + 8);
                let (first, count) = (ports & 0xff, (ports >> 8) & 0xff);
                if (first..first + count).contains(&u32::from(port)) {
                    return true;
                }
            }
            let next = ((header >> 8) & 0xff) as usize * 4;
            offset = if next == 0 { 0 } else { offset + next };
        }
        false
    }

    fn read_port(&self, port: u8) -> u32 {
        read(self.port_register(port))
    }

    /// `set` 비트를 켠다. 1을 쓰면 동작하는 나머지 비트에는 0을 써서 건드리지 않는다.
    fn modify_port(&self, port: u8, set: u32) {
        let keep = self.read_port(port) & !(PORTSC_ENABLED | PORTSC_RESET | PORTSC_CHANGES);
        write(self.port_register(port), keep | set);
    }

    fn port_register(&self, port: u8) -> usize {
        self.operational + PORTSC + (usize::from(port) - 1) * PORT_REGISTERS_SIZE
    }
}

fn wait_for(what: &'static str, condition: impl FnMut() -> bool) -> Result<(), Error> {
    if timer::wait_until(REGISTER_TIMEOUT, condition) {
        Ok(())
    } else {
        Err(Error::Timeout(what))
    }
}

fn read(register: usize) -> u32 {
    // SAFETY: PCIe 드라이버가 배치한 xHCI 레지스터 영역 안의 주소만 넘긴다.
    unsafe { mmio::read(register) }
}

fn write(register: usize, value: u32) {
    // SAFETY: read와 같다.
    unsafe { mmio::write(register, value) }
}

/// 64비트 레지스터는 하위 32비트부터 쓴다.
fn write_u64(register: usize, value: u64) {
    write(register, value as u32);
    write(register + 4, (value >> 32) as u32);
}
