//! BCM2711의 PCIe 호스트 컨트롤러.
//!
//! Pi 4에서는 PCIe 선에 USB 컨트롤러(VL805) 하나만 연결되어 있다. 그래서 버스 전체를 탐색하지 않고
//! 버스 1의 장치 0 하나만 다룬다.
//!
//! ```text
//! ARM ── 루트 포트(버스 0) ── PCIe 선 ── 장치(버스 1)
//! ```
//!
//! 공개된 데이터시트에 이 컨트롤러의 설명이 없어서, 레지스터 값과 순서는
//! Linux의 `pcie-brcmstb.c`를 따랐다.

use super::{mailbox, mmio};
use crate::arch::{cpu, timer};
use crate::bsp::memory_map::{PCIE_BASE, PCIE_WINDOW_BASE};
use core::fmt;
use core::time::Duration;

// 루트 포트 자신의 설정 공간에 있는 Broadcom 전용 레지스터
const RC_ENDIAN_MODE: usize = PCIE_BASE + 0x0188;
const RC_CLASS_CODE: usize = PCIE_BASE + 0x043c;
// 컨트롤러 레지스터
const MISC_CTRL: usize = PCIE_BASE + 0x4008;
const OUT_WINDOW_PCI_LOW: usize = PCIE_BASE + 0x400c;
const OUT_WINDOW_PCI_HIGH: usize = PCIE_BASE + 0x4010;
const IN_WINDOW1_LOW: usize = PCIE_BASE + 0x402c;
const IN_WINDOW2_LOW: usize = PCIE_BASE + 0x4034;
const IN_WINDOW2_HIGH: usize = PCIE_BASE + 0x4038;
const IN_WINDOW3_LOW: usize = PCIE_BASE + 0x403c;
const STATUS: usize = PCIE_BASE + 0x4068;
const OUT_WINDOW_CPU_BASE_LIMIT: usize = PCIE_BASE + 0x4070;
const OUT_WINDOW_CPU_BASE_HIGH: usize = PCIE_BASE + 0x4080;
const OUT_WINDOW_CPU_LIMIT_HIGH: usize = PCIE_BASE + 0x4084;
const HARD_DEBUG: usize = PCIE_BASE + 0x4204;
const RESET_CTRL: usize = PCIE_BASE + 0x9210;
/// 장치의 설정 공간은 INDEX로 장치를 고른 뒤 DATA 영역으로 읽고 쓴다.
const DEVICE_CONFIG_DATA: usize = PCIE_BASE + 0x8000;
const DEVICE_CONFIG_INDEX: usize = PCIE_BASE + 0x9000;

const RC_ENDIAN_MODE_MASK: u32 = 0b11 << 2; // 0 = 리틀 엔디언
const RC_CLASS_CODE_MASK: u32 = 0xff_ffff;
const CLASS_PCI_BRIDGE: u32 = 0x06_0400;

const MISC_CTRL_RCB_64B: u32 = 1 << 7;
const MISC_CTRL_RCB_MPS: u32 = 1 << 10;
const MISC_CTRL_MEMORY_ACCESS: u32 = 1 << 12;
/// 없는 장치를 읽으면 예외 대신 0xFFFF_FFFF를 돌려준다.
const MISC_CTRL_READ_ERROR_AS_ONES: u32 = 1 << 13;
const MISC_CTRL_MAX_BURST_MASK: u32 = 0b11 << 20; // 0 = 128바이트
const MISC_CTRL_MEMORY_SIZE_SHIFT: u32 = 27;
const MISC_CTRL_MEMORY_SIZE_MASK: u32 = 0x1f << MISC_CTRL_MEMORY_SIZE_SHIFT;

const IN_WINDOW_SIZE_MASK: u32 = 0x1f; // 0 = 사용하지 않음
/// 크기 4GB(2^32)의 표현: 지수 - 15
const SIZE_4GB: u32 = 32 - 15;

const STATUS_PHY_LINK_UP: u32 = 1 << 4;
const STATUS_DATA_LINK_ACTIVE: u32 = 1 << 5;
const STATUS_ROOT_PORT_MODE: u32 = 1 << 7;

const HARD_DEBUG_SERDES_OFF: u32 = 1 << 27;

const RESET_DEVICE: u32 = 1 << 0; // PERST# 신호
const RESET_BRIDGE: u32 = 1 << 1;

// PCI 표준 설정 공간
const CONFIG_ID: usize = 0x00;
const CONFIG_COMMAND: usize = 0x04;
const CONFIG_CLASS: usize = 0x08;
const CONFIG_BAR0: usize = 0x10;
const CONFIG_BAR1: usize = 0x14;
/// 브리지 전용: 이 브리지 앞뒤의 버스 번호
const CONFIG_BUS_NUMBERS: usize = 0x18;
/// 브리지 전용: 장치 쪽으로 넘길 메모리 주소 범위
const CONFIG_MEMORY_RANGE: usize = 0x20;

const COMMAND_MEMORY: u32 = 1 << 1;
/// 장치가 스스로 메모리를 읽고 쓰는 것(DMA)을 허용한다.
const COMMAND_BUS_MASTER: u32 = 1 << 2;
const COMMAND_MASK: u32 = 0xffff; // 상위 16비트는 1을 쓰면 지워지는 상태 비트

const BAR_KIND_MASK: u32 = 0b111;
const BAR_KIND_MEMORY_32: u32 = 0b000;
const BAR_KIND_MEMORY_64: u32 = 0b100;
const BAR_ADDRESS_MASK: u32 = !0xf;

const NO_DEVICE: u32 = 0xffff_ffff;

/// 장치 쪽(PCI)에서 본 창의 시작 주소. ARM은 같은 곳을 `PCIE_WINDOW_BASE`로 본다.
/// QEMU가 이 대응을 고정해 두었으므로 실기기도 같은 값으로 설정한다.
const WINDOW_PCI_BASE: u32 = 0xC000_0000;
const WINDOW_SIZE: u32 = 64 * MIB;
const MIB: u32 = 1024 * 1024;

const DEVICE_BUS: u32 = 1;
const BUS_SHIFT: u32 = 20;

const RESET_DELAY: Duration = Duration::from_micros(200);
/// 리셋을 푼 뒤 장치에 접근하기 전에 기다리는 시간 (PCIe 규격)
const DEVICE_READY_DELAY: Duration = Duration::from_millis(100);
const LINK_TIMEOUT: Duration = Duration::from_millis(100);
const FIRMWARE_START_DELAY: Duration = Duration::from_millis(1);

/// VL805의 (제조사, 제품) 번호
const VL805: (u16, u16) = (0x1106, 0x3483);

pub enum Error {
    /// 컨트롤러가 호스트(루트 포트)로 설정되어 있지 않다.
    NotRootPort,
    /// 장치와 연결되지 않았다.
    LinkDown,
    /// 장치의 레지스터 영역을 배치할 수 없다 (BAR0 값).
    UnsupportedBar(u32),
    /// VL805 펌웨어를 올리지 못했다.
    Firmware(mailbox::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRootPort => write!(f, "not in root port mode"),
            Self::LinkDown => write!(f, "link down"),
            Self::UnsupportedBar(bar) => write!(f, "unsupported BAR {bar:#x}"),
            Self::Firmware(e) => write!(f, "USB firmware load failed: {e}"),
        }
    }
}

/// PCIe에 연결된 장치. 레지스터에 접근할 수 있게 준비된 상태이다.
pub struct Device {
    pub vendor: u16,
    pub product: u16,
    /// 장치 종류 (24비트: 분류, 하위 분류, 프로그래밍 인터페이스)
    pub class: u32,
    /// ARM에서 본 장치 레지스터의 시작 주소
    pub registers: usize,
}

/// 컨트롤러를 켜고 연결된 장치를 찾아 준비한다. 장치가 없으면 `None`.
pub fn init() -> Result<Option<Device>, Error> {
    reset_controller();
    if read(STATUS) & STATUS_ROOT_PORT_MODE == 0 {
        return Err(Error::NotRootPort);
    }
    configure_windows();
    start_link()?;
    configure_root_port();
    setup_device()
}

fn reset_controller() {
    modify(RESET_CTRL, 0, RESET_BRIDGE | RESET_DEVICE);
    timer::spin_for(RESET_DELAY);
    // 장치는 창 설정이 끝날 때까지 리셋 상태로 둔다.
    modify(RESET_CTRL, RESET_BRIDGE, 0);
    modify(HARD_DEBUG, HARD_DEBUG_SERDES_OFF, 0);
    timer::spin_for(RESET_DELAY);
}

/// ARM과 장치가 서로의 메모리를 볼 수 있는 창을 연다.
fn configure_windows() {
    modify(
        MISC_CTRL,
        MISC_CTRL_MAX_BURST_MASK | MISC_CTRL_MEMORY_SIZE_MASK,
        MISC_CTRL_MEMORY_ACCESS
            | MISC_CTRL_READ_ERROR_AS_ONES
            | MISC_CTRL_RCB_MPS
            | MISC_CTRL_RCB_64B
            | (SIZE_4GB << MISC_CTRL_MEMORY_SIZE_SHIFT),
    );

    // 장치 → RAM: PCI 주소 0부터 4GB를 물리 주소 0부터와 그대로 대응시킨다.
    write(IN_WINDOW2_LOW, SIZE_4GB);
    write(IN_WINDOW2_HIGH, 0);
    modify(IN_WINDOW1_LOW, IN_WINDOW_SIZE_MASK, 0);
    modify(IN_WINDOW3_LOW, IN_WINDOW_SIZE_MASK, 0);

    // ARM → 장치: PCIE_WINDOW_BASE부터 WINDOW_SIZE만큼.
    // 주소를 MiB 단위로 나타내고, 하위 12비트와 그 위를 다른 레지스터에 쓴다.
    let first = (PCIE_WINDOW_BASE / MIB as usize) as u32;
    let last = first + WINDOW_SIZE / MIB - 1;
    write(OUT_WINDOW_PCI_LOW, WINDOW_PCI_BASE);
    write(OUT_WINDOW_PCI_HIGH, 0);
    write(
        OUT_WINDOW_CPU_BASE_LIMIT,
        ((last & 0xfff) << 20) | ((first & 0xfff) << 4),
    );
    write(OUT_WINDOW_CPU_BASE_HIGH, first >> 12);
    write(OUT_WINDOW_CPU_LIMIT_HIGH, last >> 12);

    modify(RC_CLASS_CODE, RC_CLASS_CODE_MASK, CLASS_PCI_BRIDGE);
    modify(RC_ENDIAN_MODE, RC_ENDIAN_MODE_MASK, 0);
}

/// 장치의 리셋을 풀고 연결될 때까지 기다린다.
fn start_link() -> Result<(), Error> {
    modify(RESET_CTRL, RESET_DEVICE, 0);
    timer::spin_for(DEVICE_READY_DELAY);
    if timer::wait_until(LINK_TIMEOUT, link_up) {
        Ok(())
    } else {
        Err(Error::LinkDown)
    }
}

fn link_up() -> bool {
    let both = STATUS_PHY_LINK_UP | STATUS_DATA_LINK_ACTIVE;
    read(STATUS) & both == both
}

/// 루트 포트가 버스 1과 메모리 창을 장치 쪽으로 넘기게 한다.
fn configure_root_port() {
    // 앞쪽 버스 0, 뒤쪽 버스 1, 그 아래 마지막 버스 1
    write(
        PCIE_BASE + CONFIG_BUS_NUMBERS,
        (DEVICE_BUS << 16) | (DEVICE_BUS << 8),
    );
    // 시작과 끝 주소의 상위 12비트를 각각 하위/상위 16비트에 넣는다.
    let last = WINDOW_PCI_BASE + WINDOW_SIZE - 1;
    write(
        PCIE_BASE + CONFIG_MEMORY_RANGE,
        (last & 0xfff0_0000) | (WINDOW_PCI_BASE >> 16),
    );
    let command = read(PCIE_BASE + CONFIG_COMMAND) & COMMAND_MASK;
    write(
        PCIE_BASE + CONFIG_COMMAND,
        command | COMMAND_MEMORY | COMMAND_BUS_MASTER,
    );
}

/// 장치를 확인하고 레지스터 영역(BAR0)을 창의 맨 앞에 배치한다.
fn setup_device() -> Result<Option<Device>, Error> {
    let id = device_read(CONFIG_ID)?;
    if id == NO_DEVICE {
        return Ok(None);
    }
    let (vendor, product) = (id as u16, (id >> 16) as u16);
    let class = device_read(CONFIG_CLASS)? >> 8;

    let command = device_read(CONFIG_COMMAND)? & COMMAND_MASK;
    let disabled = command & !(COMMAND_MEMORY | COMMAND_BUS_MASTER);
    device_write(CONFIG_COMMAND, disabled)?;

    // 1로 채운 뒤 읽으면, 크기보다 작은 자리의 비트는 0으로 남는다.
    device_write(CONFIG_BAR0, u32::MAX)?;
    let bar = device_read(CONFIG_BAR0)?;
    let kind = bar & BAR_KIND_MASK;
    let size = (bar & BAR_ADDRESS_MASK).wrapping_neg();
    if !matches!(kind, BAR_KIND_MEMORY_32 | BAR_KIND_MEMORY_64) || size == 0 || size > WINDOW_SIZE {
        return Err(Error::UnsupportedBar(bar));
    }
    device_write(CONFIG_BAR0, WINDOW_PCI_BASE)?;
    if kind == BAR_KIND_MEMORY_64 {
        device_write(CONFIG_BAR1, 0)?;
    }
    device_write(
        CONFIG_COMMAND,
        disabled | COMMAND_MEMORY | COMMAND_BUS_MASTER,
    )?;
    cpu::data_sync_barrier();

    // VL805의 펌웨어는 리셋하면 사라질 수 있다. 다시 올리는 일은 GPU가 한다.
    if (vendor, product) == VL805 {
        mailbox::notify_xhci_reset(DEVICE_BUS << BUS_SHIFT).map_err(Error::Firmware)?;
        timer::spin_for(FIRMWARE_START_DELAY);
    }

    Ok(Some(Device {
        vendor,
        product,
        class,
        registers: PCIE_WINDOW_BASE,
    }))
}

fn device_read(offset: usize) -> Result<u32, Error> {
    select_device()?;
    Ok(read(DEVICE_CONFIG_DATA + offset))
}

fn device_write(offset: usize, value: u32) -> Result<(), Error> {
    select_device()?;
    write(DEVICE_CONFIG_DATA + offset, value);
    Ok(())
}

/// 연결이 끊긴 상태로 장치에 접근하면 CPU 예외가 나므로 매번 먼저 확인한다.
fn select_device() -> Result<(), Error> {
    if !link_up() {
        return Err(Error::LinkDown);
    }
    write(DEVICE_CONFIG_INDEX, DEVICE_BUS << BUS_SHIFT);
    Ok(())
}

fn read(register: usize) -> u32 {
    // SAFETY: 이 파일의 상수로 만든 PCIe 컨트롤러 레지스터 주소만 넘긴다.
    unsafe { mmio::read(register) }
}

fn write(register: usize, value: u32) {
    // SAFETY: read와 같다.
    unsafe { mmio::write(register, value) }
}

fn modify(register: usize, clear: u32, set: u32) {
    write(register, (read(register) & !clear) | set);
}
