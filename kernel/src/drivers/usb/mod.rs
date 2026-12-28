//! USB 호스트.
//!
//! 지금은 호스트 컨트롤러(DWC2) 초기화와 루트 포트의 장치 감지까지만 한다.

pub mod dwc2;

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
