//! VideoCore 메일박스 (프로퍼티 인터페이스).
//!
//! ARM이 GPU 펌웨어에 요청을 보내는 통로이다. 요청 버퍼를 메모리에 만들고 그 주소를
//! 메일박스에 쓰면, 펌웨어가 같은 버퍼에 응답을 덮어쓴 뒤 주소를 돌려준다.
//! 보드 정보 조회, 프레임버퍼 할당, USB 전원 제어가 모두 이 통로를 지난다.

use super::mmio;
use crate::arch::{cpu, timer};
use crate::bsp::memory_map::MAILBOX_BASE;
use core::{fmt, time::Duration};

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

/// GPU가 보는 RAM의 버스 주소. 0xC000_0000 영역은 GPU L2 캐시를 거치지 않는다.
const BUS_ADDRESS_UNCACHED: u32 = 0xC000_0000;

const TIMEOUT: Duration = Duration::from_secs(1);

const TAG_BOARD_REVISION: u32 = 0x0001_0002;
const TAG_ARM_MEMORY: u32 = 0x0001_0005;

/// 버퍼 구성: [전체 크기, 요청/응답 코드, 태그, 값 크기, 태그 코드, 값..., 끝 태그(0)]
const HEADER_WORDS: usize = 5;
const BUFFER_WORDS: usize = 32;
const MAX_VALUES: usize = BUFFER_WORDS - HEADER_WORDS - 1;

/// 주소의 하위 4비트가 채널 번호로 쓰이므로 16바이트로 정렬해야 한다.
#[repr(C, align(16))]
struct Buffer([u32; BUFFER_WORDS]);

pub enum Error {
    /// 펌웨어가 제한 시간 안에 응답하지 않았다.
    Timeout,
    /// 펌웨어가 요청 전체를 거부했다 (응답 코드).
    Rejected(u32),
    /// 펌웨어가 이 태그를 처리하지 않았다.
    UnsupportedTag(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => write!(f, "mailbox timeout"),
            Self::Rejected(code) => write!(f, "mailbox request rejected ({code:#x})"),
            Self::UnsupportedTag(tag) => write!(f, "unsupported mailbox tag {tag:#x}"),
        }
    }
}

/// ARM이 쓸 수 있는 메모리 영역.
pub struct MemoryRegion {
    pub base: u32,
    pub size: u32,
}

pub fn board_revision() -> Result<u32, Error> {
    let [revision] = property(TAG_BOARD_REVISION, [0])?;
    Ok(revision)
}

pub fn arm_memory() -> Result<MemoryRegion, Error> {
    let [base, size] = property(TAG_ARM_MEMORY, [0, 0])?;
    Ok(MemoryRegion { base, size })
}

/// 태그 하나짜리 프로퍼티 요청을 보내고 응답 값을 돌려받는다.
/// `N`은 요청과 응답 중 더 긴 쪽의 워드 수이다.
fn property<const N: usize>(tag: u32, values: [u32; N]) -> Result<[u32; N], Error> {
    const { assert!(N <= MAX_VALUES) };

    let mut buffer = Buffer([0; BUFFER_WORDS]);
    buffer.0[0] = size_of::<Buffer>() as u32;
    buffer.0[1] = REQUEST;
    buffer.0[2] = tag;
    buffer.0[3] = (N * size_of::<u32>()) as u32;
    buffer.0[4] = REQUEST;
    buffer.0[HEADER_WORDS..HEADER_WORDS + N].copy_from_slice(&values);
    // 나머지는 0이므로 끝 태그가 이미 들어 있다.

    let ptr = &raw mut buffer.0;
    exchange(ptr as usize as u32)?;
    // SAFETY: 살아 있는 지역 버퍼이다. GPU가 바꾼 값을 읽어야 하므로 volatile로 읽는다.
    let response = unsafe { ptr.read_volatile() };

    if response[1] != RESPONSE_OK {
        return Err(Error::Rejected(response[1]));
    }
    if response[4] & TAG_RESPONSE == 0 {
        return Err(Error::UnsupportedTag(tag));
    }
    let mut result = [0; N];
    result.copy_from_slice(&response[HEADER_WORDS..HEADER_WORDS + N]);
    Ok(result)
}

/// 버퍼 주소를 GPU에 넘기고 같은 주소가 돌아올 때까지 기다린다.
fn exchange(buffer_address: u32) -> Result<(), Error> {
    let message = (buffer_address | BUS_ADDRESS_UNCACHED) | CHANNEL_PROPERTY;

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
    let deadline = timer::uptime() + TIMEOUT;
    // SAFETY: 이 파일의 상수만 넘기며, 모두 유효한 MMIO 주소이다.
    while unsafe { mmio::read(register) } & flag != 0 {
        if timer::uptime() >= deadline {
            return Err(Error::Timeout);
        }
        core::hint::spin_loop();
    }
    Ok(())
}
