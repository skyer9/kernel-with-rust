//! xHCI (USB 3) 호스트 컨트롤러. Pi 4의 USB-A 포트를 담당한다.
//!
//! 지금은 컨트롤러의 기본 정보만 읽는다.

use crate::drivers::{mmio, pcie};

/// xHCI 컨트롤러의 PCI 장치 종류: 직렬 버스(0c), USB(03), xHCI(30)
const CLASS_XHCI: u32 = 0x0c_0330;

/// 상위 16비트: 규격 버전(BCD), 하위 8비트: 이 정보 영역의 길이
const CAPLENGTH_VERSION: usize = 0x00;
const HCSPARAMS1: usize = 0x04;

pub struct Xhci {
    registers: usize,
}

impl Xhci {
    /// xHCI가 아닌 장치이면 `None`.
    pub fn new(device: &pcie::Device) -> Option<Self> {
        (device.class == CLASS_XHCI).then_some(Self {
            registers: device.registers,
        })
    }

    /// 규격 버전 (주 번호, 부 번호). BCD이므로 16진수로 출력해야 한다.
    pub fn version(&self) -> (u32, u32) {
        let version = self.read(CAPLENGTH_VERSION) >> 16;
        (version >> 8, version & 0xff)
    }

    /// 루트 포트 수. 단자 하나가 USB 2와 USB 3 포트로 나뉘어 있을 수 있다.
    pub fn port_count(&self) -> u32 {
        self.read(HCSPARAMS1) >> 24
    }

    fn read(&self, offset: usize) -> u32 {
        // SAFETY: PCIe 드라이버가 배치한 xHCI 레지스터 영역 안의 주소이다.
        unsafe { mmio::read(self.registers + offset) }
    }
}
