//! USB 호스트.
//!
//! - `dwc2`, `xhci`: 호스트 컨트롤러. 포트를 관리하고 전송을 실행한다.
//! - `host`: 두 컨트롤러의 공통 인터페이스.
//! - `protocol`: USB 규격의 요청과 디스크립터 형식.
//! - `device`: 장치 하나의 열거.
//! - `hub`: 허브의 포트 제어.
//! - `keyboard`: 키보드 입력.
//! - `bus`: 허브를 따라가며 모든 장치 찾기.

pub mod bus;
mod device;
pub mod dwc2;
pub mod host;
mod hub;
pub mod keyboard;
mod protocol;
pub mod xhci;

use core::fmt;

/// 장치의 통신 속도.
#[derive(Clone, Copy, PartialEq)]
pub enum Speed {
    /// 1.5 Mbit/s
    Low,
    /// 12 Mbit/s
    Full,
    /// 480 Mbit/s
    High,
}

impl Speed {
    /// 엔드포인트 0의 실제 패킷 크기를 알기 전에 쓸 값.
    /// 8바이트만 요청하면 어떤 장치든 패킷 하나로 답하므로, 실제와 달라도 된다.
    fn initial_packet_size(self) -> u16 {
        match self {
            Self::Low => 8,
            Self::Full | Self::High => 64,
        }
    }
}

impl fmt::Display for Speed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Low => "low-speed",
            Self::Full => "full-speed",
            Self::High => "high-speed",
        })
    }
}

/// 장치까지의 연결 방식.
#[derive(Clone, Copy)]
pub struct Link {
    pub speed: Speed,
    /// 어느 루트 포트에 연결되어 있는지
    pub root_port: u8,
    /// 루트 포트부터 거쳐 온 허브의 포트 번호. 허브마다 4비트이고, 가장 위쪽 허브가 하위 비트이다.
    pub route: u32,
    /// 거쳐 온 허브의 수
    pub depth: u32,
    /// 고속 허브 뒤의 느린 장치이면, 분할 전송을 맡길 허브
    pub split: Option<SplitRoute>,
}

/// 분할 전송을 맡길 고속 허브와, 느린 장치 쪽으로 이어지는 그 허브의 포트.
#[derive(Clone, Copy)]
pub struct SplitRoute {
    pub hub_address: u8,
    pub port: u8,
}

/// 장치의 엔드포인트 0으로 가는 통로. 모든 장치가 가지고 있으며 제어 요청에 쓴다.
#[derive(Clone, Copy)]
pub struct ControlPipe {
    pub address: u8,
    pub link: Link,
    pub max_packet_size: u16,
}

/// 새 데이터가 있는지 주기적으로 확인하는 통로 (장치 → 호스트).
pub struct InterruptPipe {
    address: u8,
    link: Link,
    endpoint: u8,
    max_packet_size: u16,
    /// 다음 데이터 패킷이 DATA1인지. DATA0과 DATA1이 번갈아 온다.
    data1: bool,
}

impl InterruptPipe {
    pub fn new(address: u8, link: Link, endpoint: u8, max_packet_size: u16) -> Self {
        Self {
            address,
            link,
            endpoint,
            max_packet_size,
            data1: false, // 장치를 설정한 직후에는 DATA0부터 시작한다
        }
    }
}

pub enum TransferError {
    /// 장치가 요청을 거부했다. 지원하지 않는 요청일 때 정상적으로 나올 수 있다.
    Stall,
    /// 통신 오류 (컨트롤러의 상태 비트).
    Bus(u32),
    /// xHCI가 명령이나 전송에 실패했다 (완료 코드. 0이면 슬롯이 없음).
    Controller(u32),
    /// 장치가 제한 시간 안에 응답하지 않았다.
    Timeout,
    /// 한 번에 전송할 수 있는 크기를 넘었다.
    TooLong,
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stall => write!(f, "stall"),
            Self::Bus(status) => write!(f, "bus error ({status:#x})"),
            Self::Controller(code) => write!(f, "controller error (code {code})"),
            Self::Timeout => write!(f, "timeout"),
            Self::TooLong => write!(f, "transfer too long"),
        }
    }
}
