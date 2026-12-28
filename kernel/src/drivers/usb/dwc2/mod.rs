//! DWC2 (Synopsys DesignWare USB 2.0 OTG) 호스트 컨트롤러.
//!
//! OTG 컨트롤러라서 호스트와 장치 역할을 모두 할 수 있다. 여기서는 호스트로만 쓴다.
//! 포트는 하나(루트 포트)이다. Pi 4 실기기에서는 이 포트가 전원용 USB-C 단자에 연결되어 있고,
//! USB-A 단자는 PCIe에 연결된 다른 컨트롤러(xHCI)가 담당한다.

mod channel;
mod interrupts;
mod poll;
mod split;

use super::protocol::SetupPacket;
use super::{ControlPipe, Link, Speed, TransferError, device};
use crate::arch::timer;
use crate::bsp::memory_map::USB_BASE;
use crate::drivers::{mailbox, mmio};
use core::fmt;
use core::time::Duration;

// 코어 공통 레지스터
const GAHBCFG: usize = USB_BASE + 0x008;
const GUSBCFG: usize = USB_BASE + 0x00c;
const GRSTCTL: usize = USB_BASE + 0x010;
const GINTSTS: usize = USB_BASE + 0x014;
const GINTMSK: usize = USB_BASE + 0x018;
const GRXFSIZ: usize = USB_BASE + 0x024;
const GNPTXFSIZ: usize = USB_BASE + 0x028;
const GSNPSID: usize = USB_BASE + 0x040;
const HPTXFSIZ: usize = USB_BASE + 0x100;
// 호스트 모드 레지스터
const HCFG: usize = USB_BASE + 0x400;
const HFNUM: usize = USB_BASE + 0x408;
const HPRT: usize = USB_BASE + 0x440;
// 전원/클럭 제어
const PCGCTL: usize = USB_BASE + 0xe00;

/// GSNPSID의 상위 비트. "OT" + 메이저 버전 2.
const CORE_ID_MASK: u32 = 0xffff_f000;
const CORE_ID_OTG2: u32 = 0x4f54_2000;

/// 라즈베리파이 전용: DMA로 쓴 데이터가 메모리에 도착할 때까지 기다린다.
const GAHBCFG_WAIT_FOR_WRITES: u32 = 1 << 4;
const GAHBCFG_DMA_ENABLE: u32 = 1 << 5;

const GUSBCFG_PHY_16BIT: u32 = 1 << 3;
const GUSBCFG_PHY_ULPI: u32 = 1 << 4;
const GUSBCFG_SRP_CAPABLE: u32 = 1 << 8;
const GUSBCFG_HNP_CAPABLE: u32 = 1 << 9;
const GUSBCFG_FORCE_HOST: u32 = 1 << 29;
const GUSBCFG_FORCE_DEVICE: u32 = 1 << 30;

const GRSTCTL_CORE_SOFT_RESET: u32 = 1 << 0;
const GRSTCTL_RX_FIFO_FLUSH: u32 = 1 << 4;
const GRSTCTL_TX_FIFO_FLUSH: u32 = 1 << 5;
const GRSTCTL_TX_FIFO_ALL: u32 = 0x10 << 6;
const GRSTCTL_AHB_IDLE: u32 = 1 << 31;

const GINTSTS_HOST_MODE: u32 = 1 << 0;

const HCFG_CLOCK_SELECT_MASK: u32 = 0b11;
const HCFG_FULL_LOW_SPEED_ONLY: u32 = 1 << 2;

const HPRT_CONNECTED: u32 = 1 << 0;
const HPRT_CONNECT_DETECTED: u32 = 1 << 1;
const HPRT_ENABLED: u32 = 1 << 2;
const HPRT_ENABLE_CHANGED: u32 = 1 << 3;
const HPRT_OVERCURRENT_CHANGED: u32 = 1 << 5;
const HPRT_RESET: u32 = 1 << 8;
const HPRT_POWER: u32 = 1 << 12;
const HPRT_SPEED_SHIFT: u32 = 17;
const HPRT_SPEED_MASK: u32 = 0b11;
/// 1을 쓰면 지워지는 비트. 읽은 값을 그대로 다시 쓰면 안 된다.
/// 특히 ENABLED에 1을 쓰면 포트가 꺼진다.
const HPRT_WRITE_1_TO_CLEAR: u32 =
    HPRT_CONNECT_DETECTED | HPRT_ENABLED | HPRT_ENABLE_CHANGED | HPRT_OVERCURRENT_CHANGED;

// 컨트롤러 내부 FIFO 메모리(4080워드)를 용도별로 나눈다. 단위는 4바이트 워드.
const RX_FIFO_WORDS: u32 = 1024;
const NON_PERIODIC_TX_FIFO_WORDS: u32 = 1024;
const PERIODIC_TX_FIFO_WORDS: u32 = 1024;

const REGISTER_TIMEOUT: Duration = Duration::from_millis(100);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
/// 연결 신호가 안정될 때까지 기다리는 시간 (USB 2.0 규격: 100ms 이상).
const DEBOUNCE: Duration = Duration::from_millis(100);
/// 루트 포트 리셋 신호를 유지하는 시간 (USB 2.0 규격: 50ms 이상).
const PORT_RESET: Duration = Duration::from_millis(60);
/// 리셋 뒤 장치가 준비할 시간 (USB 2.0 규격: 10ms 이상).
const RESET_RECOVERY: Duration = Duration::from_millis(20);

/// 장치가 새 주소를 적용할 시간 (USB 2.0 규격: 2ms 이상).
const SET_ADDRESS_RECOVERY: Duration = Duration::from_millis(10);

/// 리셋 직후의 장치는 이 주소로 응답한다. 그래서 장치는 한 번에 하나씩만 열거해야 한다.
const DEFAULT_ADDRESS: u8 = 0;

pub enum Error {
    Power(mailbox::Error),
    /// 예상한 컨트롤러가 아니다 (GSNPSID 값).
    UnknownCore(u32),
    /// 컨트롤러가 제한 시간 안에 이 작업을 끝내지 못했다.
    Timeout(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Power(e) => write!(f, "cannot power on USB: {e}"),
            Self::UnknownCore(id) => write!(f, "unknown USB core {id:#x}"),
            Self::Timeout(what) => write!(f, "USB {what} timeout"),
        }
    }
}

pub struct Dwc2 {
    core_id: u32,
}

impl Dwc2 {
    /// 전원을 켜고 컨트롤러를 호스트 모드로 초기화한다.
    pub fn new() -> Result<Self, Error> {
        mailbox::power_on_usb().map_err(Error::Power)?;

        let core_id = read(GSNPSID);
        if core_id & CORE_ID_MASK != CORE_ID_OTG2 {
            return Err(Error::UnknownCore(core_id));
        }

        // 인터럽트 대신 폴링을 쓴다.
        write(GAHBCFG, 0);
        write(GINTMSK, 0);

        // 내장 PHY(UTMI+, 8비트)를 고른다. PHY 설정은 리셋해야 적용된다.
        modify(GUSBCFG, GUSBCFG_PHY_ULPI | GUSBCFG_PHY_16BIT, 0);
        reset_core()?;
        enter_host_mode()?;

        write(PCGCTL, 0); // 클럭 정지 해제
        // PHY 클럭을 그대로 쓰고, 고속(high-speed) 장치도 허용한다.
        modify(HCFG, HCFG_CLOCK_SELECT_MASK | HCFG_FULL_LOW_SPEED_ONLY, 0);
        setup_fifos()?;
        write(GAHBCFG, GAHBCFG_DMA_ENABLE | GAHBCFG_WAIT_FOR_WRITES);

        Ok(Self { core_id })
    }

    /// 코어 버전 (메이저, 마이너, 리비전). 각 값은 16진수로 읽는다. 예: 2.80a
    pub fn version(&self) -> (u32, u32, u32) {
        let id = self.core_id;
        ((id >> 12) & 0xf, (id >> 4) & 0xff, id & 0xf)
    }

    /// 루트 포트에 전원을 넣고, 장치가 있으면 리셋한 뒤 속도를 돌려준다.
    /// 장치가 없으면 `None`.
    pub fn connect_root_port(&mut self) -> Result<Option<Speed>, device::Error> {
        modify_port(0, HPRT_POWER);
        if !timer::wait_until(CONNECT_TIMEOUT, port_connected) {
            return Ok(None);
        }
        timer::spin_for(DEBOUNCE);
        if !port_connected() {
            return Ok(None);
        }

        modify_port(0, HPRT_RESET);
        timer::spin_for(PORT_RESET);
        modify_port(HPRT_RESET, 0);

        // 리셋이 끝나면 컨트롤러가 속도를 알아내고 포트를 활성화한다.
        if !timer::wait_until(REGISTER_TIMEOUT, || read(HPRT) & HPRT_ENABLED != 0) {
            return Err(device::Error::PortReset);
        }
        timer::spin_for(RESET_RECOVERY);

        match (read(HPRT) >> HPRT_SPEED_SHIFT) & HPRT_SPEED_MASK {
            0 => Ok(Some(Speed::High)),
            1 => Ok(Some(Speed::Full)),
            2 => Ok(Some(Speed::Low)),
            _ => Err(device::Error::PortReset),
        }
    }
}

/// 장치의 주소를 정하는 일. xHCI와 달리 커널이 직접 한다.
impl Dwc2 {
    pub fn open_device(&self, link: Link) -> ControlPipe {
        ControlPipe {
            address: DEFAULT_ADDRESS,
            link,
            max_packet_size: link.speed.initial_packet_size(),
        }
    }

    pub fn assign_address(
        &mut self,
        pipe: &mut ControlPipe,
        max_packet_size: u16,
        address: u8,
    ) -> Result<(), TransferError> {
        pipe.max_packet_size = max_packet_size;
        self.control_no_data(pipe, &SetupPacket::set_address(address))?;
        timer::spin_for(SET_ADDRESS_RECOVERY);
        pipe.address = address;
        Ok(())
    }
}

fn reset_core() -> Result<(), Error> {
    wait_for("AHB idle", || read(GRSTCTL) & GRSTCTL_AHB_IDLE != 0)?;
    write(GRSTCTL, GRSTCTL_CORE_SOFT_RESET);
    // 리셋이 끝나면 하드웨어가 비트를 지운다.
    wait_for("core reset", || {
        read(GRSTCTL) & GRSTCTL_CORE_SOFT_RESET == 0
    })?;
    wait_for("AHB idle", || read(GRSTCTL) & GRSTCTL_AHB_IDLE != 0)
}

fn enter_host_mode() -> Result<(), Error> {
    // SRP/HNP는 두 OTG 장치가 역할을 협상하는 기능이라 쓰지 않는다.
    modify(
        GUSBCFG,
        GUSBCFG_FORCE_DEVICE | GUSBCFG_SRP_CAPABLE | GUSBCFG_HNP_CAPABLE,
        GUSBCFG_FORCE_HOST,
    );
    wait_for("host mode", || read(GINTSTS) & GINTSTS_HOST_MODE != 0)
}

/// FIFO 메모리를 [수신 | 비주기 송신 | 주기 송신] 순서로 나누고 비운다.
fn setup_fifos() -> Result<(), Error> {
    // 송신 FIFO 레지스터: 상위 16비트는 크기, 하위 16비트는 시작 위치
    let non_periodic_start = RX_FIFO_WORDS;
    let periodic_start = non_periodic_start + NON_PERIODIC_TX_FIFO_WORDS;
    write(GRXFSIZ, RX_FIFO_WORDS);
    write(
        GNPTXFSIZ,
        (NON_PERIODIC_TX_FIFO_WORDS << 16) | non_periodic_start,
    );
    write(HPTXFSIZ, (PERIODIC_TX_FIFO_WORDS << 16) | periodic_start);

    write(GRSTCTL, GRSTCTL_TX_FIFO_ALL | GRSTCTL_TX_FIFO_FLUSH);
    wait_for("TX FIFO flush", || {
        read(GRSTCTL) & GRSTCTL_TX_FIFO_FLUSH == 0
    })?;
    write(GRSTCTL, GRSTCTL_RX_FIFO_FLUSH);
    wait_for("RX FIFO flush", || {
        read(GRSTCTL) & GRSTCTL_RX_FIFO_FLUSH == 0
    })
}

fn port_connected() -> bool {
    read(HPRT) & HPRT_CONNECTED != 0
}

fn wait_for(what: &'static str, condition: impl FnMut() -> bool) -> Result<(), Error> {
    if timer::wait_until(REGISTER_TIMEOUT, condition) {
        Ok(())
    } else {
        Err(Error::Timeout(what))
    }
}

/// `clear` 비트를 끄고 `set` 비트를 켠다. 나머지는 유지한다.
fn modify(register: usize, clear: u32, set: u32) {
    write(register, (read(register) & !clear) | set);
}

/// HPRT용 `modify`. 1을 쓰면 지워지는 비트에는 0을 써서 건드리지 않는다.
fn modify_port(clear: u32, set: u32) {
    modify(HPRT, HPRT_WRITE_1_TO_CLEAR | clear, set);
}

fn read(register: usize) -> u32 {
    // SAFETY: 이 파일의 레지스터 상수만 넘기며, 모두 유효한 MMIO 주소이다.
    unsafe { mmio::read(register) }
}

fn write(register: usize, value: u32) {
    // SAFETY: 이 파일의 레지스터 상수만 넘기며, 모두 유효한 MMIO 주소이다.
    unsafe { mmio::write(register, value) }
}
