//! 호스트 컨트롤러의 공통 인터페이스.
//!
//! 장치 열거, 허브, 키보드 코드는 어느 컨트롤러인지 모른 채 `Host`만 사용한다.

use super::device::Error;
use super::dwc2::Dwc2;
use super::protocol::{HubDescriptor, KeyboardInterface, SetupPacket};
use super::xhci::Xhci;
use super::{ControlPipe, InterruptPipe, Link, Speed, TransferError};
use core::ops::RangeInclusive;

#[expect(
    clippy::large_enum_variant,
    reason = "힙이 없어 간접 참조로 줄일 수 없고, 한 번에 하나만 존재한다"
)]
pub enum Host {
    /// USB-C 단자
    Dwc2(Dwc2),
    /// USB-A 단자
    Xhci(Xhci),
}

impl Host {
    /// 루트 포트에 전원을 넣고 그 번호의 범위를 돌려준다.
    pub fn power_root_ports(&mut self) -> RangeInclusive<u8> {
        match self {
            Self::Dwc2(_) => 1..=1, // 포트가 하나뿐이라 연결할 때 함께 처리한다
            Self::Xhci(usb) => {
                usb.power_root_ports();
                1..=usb.port_count()
            }
        }
    }

    /// 루트 포트에 장치가 있으면 리셋한 뒤 속도를 돌려준다. 없으면 `None`.
    pub fn connect_root_port(&mut self, port: u8) -> Result<Option<Speed>, Error> {
        match self {
            Self::Dwc2(usb) => usb.connect_root_port(),
            Self::Xhci(usb) => usb.connect_root_port(port),
        }
    }

    /// 방금 리셋된 장치와 통신할 수 있게 한다.
    pub fn open_device(&mut self, link: Link) -> Result<ControlPipe, TransferError> {
        match self {
            Self::Dwc2(usb) => Ok(usb.open_device(link)),
            Self::Xhci(usb) => usb.open_device(link),
        }
    }

    /// 엔드포인트 0의 패킷 크기를 적용하고, 장치가 고유한 주소를 갖게 한다.
    /// xHCI에서는 `open_device`가 이미 주소를 정했으므로 `address`를 쓰지 않는다.
    pub fn assign_address(
        &mut self,
        pipe: &mut ControlPipe,
        max_packet_size: u16,
        address: u8,
    ) -> Result<(), TransferError> {
        match self {
            Self::Dwc2(usb) => usb.assign_address(pipe, max_packet_size, address),
            Self::Xhci(usb) => usb.set_max_packet_size(pipe, max_packet_size),
        }
    }

    /// 열거에 실패한 장치의 자원을 돌려준다.
    pub fn close_device(&mut self, pipe: &ControlPipe) {
        match self {
            Self::Dwc2(_) => {}
            Self::Xhci(usb) => usb.close_device(pipe),
        }
    }

    /// 장치가 허브라고 컨트롤러에 알린다.
    pub fn configure_hub(
        &mut self,
        pipe: &ControlPipe,
        hub: &HubDescriptor,
    ) -> Result<(), TransferError> {
        match self {
            Self::Dwc2(_) => Ok(()),
            Self::Xhci(usb) => usb.configure_hub(pipe, hub),
        }
    }

    /// 키보드의 입력 엔드포인트를 연다.
    pub fn open_interrupt(
        &mut self,
        pipe: &ControlPipe,
        interface: &KeyboardInterface,
    ) -> Result<InterruptPipe, TransferError> {
        match self {
            Self::Dwc2(_) => Ok(InterruptPipe::new(
                pipe.address,
                pipe.link,
                interface.endpoint,
                interface.max_packet_size,
            )),
            Self::Xhci(usb) => usb.open_interrupt(pipe, interface),
        }
    }

    /// 새 데이터가 있으면 `buffer`에 받고 그 길이를 돌려준다. 없으면 `None`.
    pub fn poll_interrupt(
        &mut self,
        pipe: &mut InterruptPipe,
        buffer: &mut [u8],
    ) -> Result<Option<usize>, TransferError> {
        match self {
            Self::Dwc2(usb) => usb.poll_interrupt(pipe, buffer),
            Self::Xhci(usb) => usb.poll_interrupt(pipe, buffer),
        }
    }

    /// 장치에서 데이터를 읽는 컨트롤 전송. 받은 바이트 수를 돌려준다.
    pub fn control_in(
        &mut self,
        pipe: &ControlPipe,
        request: &SetupPacket,
        buffer: &mut [u8],
    ) -> Result<usize, TransferError> {
        match self {
            Self::Dwc2(usb) => usb.control_in(pipe, request, buffer),
            Self::Xhci(usb) => usb.control_in(pipe, request, buffer),
        }
    }

    /// 데이터 없이 요청만 보내는 컨트롤 전송.
    pub fn control_no_data(
        &mut self,
        pipe: &ControlPipe,
        request: &SetupPacket,
    ) -> Result<(), TransferError> {
        match self {
            Self::Dwc2(usb) => usb.control_no_data(pipe, request),
            Self::Xhci(usb) => usb.control_no_data(pipe, request),
        }
    }
}
