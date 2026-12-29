//! VideoCore 메일박스 (프로퍼티 인터페이스).
//!
//! ARM이 GPU 펌웨어에 요청을 보내는 통로이다. 요청 버퍼를 메모리에 만들고 그 주소를
//! 메일박스에 쓰면, 펌웨어가 같은 버퍼에 응답을 덮어쓴 뒤 주소를 돌려준다.
//! 보드 정보 조회, 프레임버퍼 할당, USB와 SD 카드의 전원 제어가 모두 이 통로를 지난다.

use super::mmio;
use crate::arch::{cpu, timer};
use crate::bsp::memory_map::{MAILBOX_BASE, bus_address, physical_address};
use core::{cell::UnsafeCell, fmt, time::Duration};

// 메일박스 0은 GPU → ARM, 메일박스 1은 ARM → GPU 방향이다.
const MBOX0_READ: usize = MAILBOX_BASE;
const MBOX0_STATUS: usize = MAILBOX_BASE + 0x18;
const MBOX1_WRITE: usize = MAILBOX_BASE + 0x20;
const MBOX1_STATUS: usize = MAILBOX_BASE + 0x38;

const STATUS_FULL: u32 = 1 << 31;
const STATUS_EMPTY: u32 = 1 << 30;

/// 프로퍼티 요청(ARM → GPU) 채널. 주소의 하위 4비트 자리에 넣는다.
const CHANNEL_PROPERTY: u32 = 8;

const REQUEST: u32 = 0;
const RESPONSE_OK: u32 = 0x8000_0000;
const TAG_RESPONSE: u32 = 1 << 31;

const TIMEOUT: Duration = Duration::from_secs(1);

const TAG_BOARD_REVISION: u32 = 0x0001_0002;
const TAG_ARM_MEMORY: u32 = 0x0001_0005;
const TAG_SET_POWER_STATE: u32 = 0x0002_8001;
const TAG_GET_CLOCK_RATE: u32 = 0x0003_0002;
const TAG_SET_GPIO_STATE: u32 = 0x0003_8041;
const TAG_NOTIFY_XHCI_RESET: u32 = 0x0003_0058;
const TAG_ALLOCATE_BUFFER: u32 = 0x0004_0001;
const TAG_GET_PITCH: u32 = 0x0004_0008;
const TAG_SET_PHYSICAL_SIZE: u32 = 0x0004_8003;
const TAG_SET_VIRTUAL_SIZE: u32 = 0x0004_8004;
const TAG_SET_DEPTH: u32 = 0x0004_8005;
const TAG_SET_PIXEL_ORDER: u32 = 0x0004_8006;

pub const CLOCK_EMMC: u32 = 1;
pub const CLOCK_EMMC2: u32 = 12;

/// GPU가 관리하는 핀. 1이면 SD 카드의 신호가 1.8V, 0이면 3.3V이다.
const GPIO_SD_1V8: u32 = 128 + 4;

const POWER_DEVICE_SD: u32 = 0;
const POWER_DEVICE_USB: u32 = 3;
const POWER_ON: u32 = 1 << 0;
const POWER_WAIT: u32 = 1 << 1; // 요청: 전원이 안정될 때까지 기다린다
const POWER_NO_DEVICE: u32 = 1 << 1; // 응답: 그런 장치가 없다

const BITS_PER_PIXEL: u32 = 32;
/// 픽셀 값이 0x00RRGGBB가 되는 순서 (메모리에는 B, G, R 순으로 놓인다).
const PIXEL_ORDER_BGR: u32 = 0;
const FRAMEBUFFER_ALIGN: u32 = 4096;

const BUFFER_WORDS: usize = 36;
/// 전체 크기, 요청/응답 코드
const MESSAGE_HEADER_WORDS: usize = 2;
/// 태그 번호, 값 크기, 태그 코드
const TAG_HEADER_WORDS: usize = 3;

/// 주소의 하위 4비트가 채널 번호로 쓰이므로 16바이트로 정렬해야 한다.
#[repr(C, align(16))]
struct Buffer(UnsafeCell<[u32; BUFFER_WORDS]>);

// SAFETY: 부팅 중에 코어 0만 쓰므로 동시에 접근할 수 없다.
unsafe impl Sync for Buffer {}

/// 메시지를 GPU와 주고받는 자리. GPU는 CPU의 캐시를 보지 못하므로 캐시하지 않는 영역에 둔다.
#[unsafe(link_section = ".bss.dma")]
static BUFFER: Buffer = Buffer(UnsafeCell::new([0; BUFFER_WORDS]));

pub enum Error {
    /// 펌웨어가 제한 시간 안에 응답하지 않았다.
    Timeout,
    /// 펌웨어가 요청 전체를 거부했다 (응답 코드).
    Rejected(u32),
    /// 펌웨어가 이 태그를 처리하지 않았다.
    UnsupportedTag(u32),
    /// 펌웨어가 쓸 수 있는 프레임버퍼를 주지 않았다.
    NoFramebuffer,
    /// 펌웨어가 장치의 전원을 켜지 못했다 (응답 상태).
    PowerFailed(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => write!(f, "mailbox timeout"),
            Self::Rejected(code) => write!(f, "mailbox request rejected ({code:#x})"),
            Self::UnsupportedTag(tag) => write!(f, "unsupported mailbox tag {tag:#x}"),
            Self::NoFramebuffer => write!(f, "firmware returned no usable framebuffer"),
            Self::PowerFailed(state) => write!(f, "power state is {state:#x}"),
        }
    }
}

/// ARM이 쓸 수 있는 메모리 영역.
pub struct MemoryRegion {
    pub base: u32,
    pub size: u32,
}

/// 펌웨어가 할당한 프레임버퍼.
pub struct FramebufferInfo {
    /// ARM 물리 주소
    pub base: u32,
    pub width: u32,
    pub height: u32,
    /// 한 줄의 바이트 수
    pub pitch: u32,
}

pub fn board_revision() -> Result<u32, Error> {
    let [revision] = property(TAG_BOARD_REVISION, [0])?;
    Ok(revision)
}

pub fn arm_memory() -> Result<MemoryRegion, Error> {
    let [base, size] = property(TAG_ARM_MEMORY, [0, 0])?;
    Ok(MemoryRegion { base, size })
}

/// USB 컨트롤러의 전원을 켠다.
pub fn power_on_usb() -> Result<(), Error> {
    power_on(POWER_DEVICE_USB)
}

pub fn power_on_sd() -> Result<(), Error> {
    power_on(POWER_DEVICE_SD)
}

/// SD 카드의 신호를 3.3V로 되돌린다. 펌웨어가 빠른 모드(1.8V)로 바꿔 두었을 수 있다.
pub fn use_3v3_for_sd() -> Result<(), Error> {
    property(TAG_SET_GPIO_STATE, [GPIO_SD_1V8, 0]).map(|_| ())
}

/// 클럭의 현재 주파수(Hz).
pub fn clock_rate(clock: u32) -> Result<u32, Error> {
    let [_, rate] = property(TAG_GET_CLOCK_RATE, [clock, 0])?;
    Ok(rate)
}

fn power_on(device: u32) -> Result<(), Error> {
    let [_, state] = property(TAG_SET_POWER_STATE, [device, POWER_ON | POWER_WAIT])?;
    if state & POWER_ON != 0 && state & POWER_NO_DEVICE == 0 {
        Ok(())
    } else {
        Err(Error::PowerFailed(state))
    }
}

/// PCIe의 USB 컨트롤러가 리셋되었다고 알려, 필요하면 그 펌웨어를 다시 올리게 한다.
/// `address`는 PCI 장치 주소이다 (버스 << 20 | 장치 << 15 | 기능 << 12).
pub fn notify_xhci_reset(address: u32) -> Result<(), Error> {
    property(TAG_NOTIFY_XHCI_RESET, [address]).map(|_| ())
}

/// 32비트 색상의 프레임버퍼를 할당받는다.
/// 펌웨어가 설정과 할당을 함께 처리하도록 태그를 모두 한 메시지에 담는다.
pub fn allocate_framebuffer(width: u32, height: u32) -> Result<FramebufferInfo, Error> {
    let mut request = Message::new();
    let physical_size = request.push(TAG_SET_PHYSICAL_SIZE, [width, height]);
    request.push(TAG_SET_VIRTUAL_SIZE, [width, height]);
    let depth = request.push(TAG_SET_DEPTH, [BITS_PER_PIXEL]);
    request.push(TAG_SET_PIXEL_ORDER, [PIXEL_ORDER_BGR]);
    let buffer = request.push(TAG_ALLOCATE_BUFFER, [FRAMEBUFFER_ALIGN, 0]);
    let pitch = request.push(TAG_GET_PITCH, [0]);

    let response = request.send()?;
    let [width, height] = response.get(physical_size)?;
    let [depth] = response.get(depth)?;
    let [bus_base, size] = response.get(buffer)?;
    let [pitch] = response.get(pitch)?;

    // 이 값들로 메모리에 직접 쓰게 되므로 서로 맞는지 먼저 확인한다.
    let base = physical_address(bus_base);
    let row_bytes = u64::from(width) * u64::from(BITS_PER_PIXEL / 8);
    let needed = u64::from(pitch) * u64::from(height);
    if base == 0
        || needed == 0
        || depth != BITS_PER_PIXEL
        || u64::from(pitch) < row_bytes
        || u64::from(size) < needed
    {
        return Err(Error::NoFramebuffer);
    }
    Ok(FramebufferInfo {
        base,
        width,
        height,
        pitch,
    })
}

/// 태그 하나짜리 요청을 보내고 응답 값을 돌려받는다.
fn property<const N: usize>(tag: u32, values: [u32; N]) -> Result<[u32; N], Error> {
    let mut request = Message::new();
    let slot = request.push(tag, values);
    request.send()?.get(slot)
}

/// 메시지 안에서 태그 하나가 차지하는 위치. `N`은 값의 워드 수이다.
#[derive(Clone, Copy)]
struct Slot<const N: usize> {
    start: usize,
}

/// 프로퍼티 메시지. 요청을 보내면 펌웨어가 같은 자리에 응답을 덮어쓴다.
///
/// 구성: [전체 크기, 요청/응답 코드, 태그들..., 끝 태그(0)]
/// 태그 하나: [태그 번호, 값 크기, 태그 코드, 값...]
struct Message {
    words: [u32; BUFFER_WORDS],
    len: usize,
}

impl Message {
    fn new() -> Self {
        let mut words = [0; BUFFER_WORDS];
        words[0] = size_of_val(&words) as u32;
        words[1] = REQUEST;
        Self {
            words,
            len: MESSAGE_HEADER_WORDS,
        }
    }

    /// 태그를 추가한다. `N`은 요청과 응답 중 더 긴 쪽의 워드 수이다.
    fn push<const N: usize>(&mut self, tag: u32, values: [u32; N]) -> Slot<N> {
        let start = self.len;
        let end = start + TAG_HEADER_WORDS + N;
        assert!(end < BUFFER_WORDS, "mailbox message too long"); // 끝 태그 자리를 남긴다
        self.words[start] = tag;
        self.words[start + 1] = (N * size_of::<u32>()) as u32;
        self.words[start + 2] = REQUEST;
        self.words[start + TAG_HEADER_WORDS..end].copy_from_slice(&values);
        self.len = end;
        Slot { start }
    }

    fn send(self) -> Result<Response, Error> {
        let ptr = BUFFER.0.get();
        // SAFETY: 이 버퍼는 여기에서만 쓴다. GPU가 읽을 값이므로 volatile로 쓴다.
        unsafe { ptr.write_volatile(self.words) };
        exchange(bus_address(ptr as usize))?;
        // SAFETY: 위와 같다. GPU가 바꾼 값을 읽어야 하므로 volatile로 읽는다.
        let words = unsafe { ptr.read_volatile() };
        if words[1] != RESPONSE_OK {
            return Err(Error::Rejected(words[1]));
        }
        Ok(Response(words))
    }
}

struct Response([u32; BUFFER_WORDS]);

impl Response {
    fn get<const N: usize>(&self, slot: Slot<N>) -> Result<[u32; N], Error> {
        let tag = &self.0[slot.start..];
        if tag[2] & TAG_RESPONSE == 0 {
            return Err(Error::UnsupportedTag(tag[0]));
        }
        let mut values = [0; N];
        values.copy_from_slice(&tag[TAG_HEADER_WORDS..TAG_HEADER_WORDS + N]);
        Ok(values)
    }
}

/// 버퍼의 버스 주소를 GPU에 넘기고 같은 주소가 돌아올 때까지 기다린다.
fn exchange(buffer_address: u32) -> Result<(), Error> {
    let message = buffer_address | CHANNEL_PROPERTY;

    wait_while_set(MBOX1_STATUS, STATUS_FULL)?;
    // 버퍼 내용이 메모리에 모두 쓰인 뒤에 GPU를 깨워야 한다.
    cpu::data_sync_barrier();
    // SAFETY: 유효한 MMIO 주소이고, message는 정렬된 요청 버퍼를 가리킨다.
    unsafe { mmio::write(MBOX1_WRITE, message) };

    loop {
        wait_while_set(MBOX0_STATUS, STATUS_EMPTY)?;
        // SAFETY: 유효한 MMIO 주소이다.
        let reply = unsafe { mmio::read(MBOX0_READ) };
        // 다른 채널의 메시지는 버린다.
        if reply == message {
            cpu::data_sync_barrier();
            return Ok(());
        }
    }
}

/// `register`의 `flag` 비트가 꺼질 때까지 기다린다.
fn wait_while_set(register: usize, flag: u32) -> Result<(), Error> {
    // SAFETY: 이 파일의 상수만 넘기며, 모두 유효한 MMIO 주소이다.
    let cleared = || unsafe { mmio::read(register) } & flag == 0;
    if timer::wait_until(TIMEOUT, cleared) {
        Ok(())
    } else {
        Err(Error::Timeout)
    }
}
