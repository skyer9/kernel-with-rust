//! USB 호스트.
//!
//! - `dwc2`: 호스트 컨트롤러. 포트를 관리하고 전송을 실행한다.
//! - `protocol`: USB 규격의 요청과 디스크립터 형식.
//! - `device`: 연결된 장치의 열거.

pub mod device;
pub mod dwc2;
mod protocol;

use core::fmt;

/// 장치의 통신 속도.
#[derive(Clone, Copy)]
pub enum Speed {
    /// 1.5 Mbit/s
    Low,
    /// 12 Mbit/s
    Full,
    /// 480 Mbit/s
    High,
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

/// 장치의 엔드포인트 0으로 가는 통로. 모든 장치가 가지고 있으며 제어 요청에 쓴다.
pub struct ControlPipe {
    pub address: u8,
    pub speed: Speed,
    pub max_packet_size: u16,
}

pub enum TransferError {
    /// 장치가 요청을 거부했다. 지원하지 않는 요청일 때 정상적으로 나올 수 있다.
    Stall,
    /// 통신 오류 (컨트롤러의 상태 비트).
    Bus(u32),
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
            Self::Timeout => write!(f, "timeout"),
            Self::TooLong => write!(f, "transfer too long"),
        }
    }
}
