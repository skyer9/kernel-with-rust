//! 허브 클래스 드라이버 (USB 2.0 규격 11장).
//!
//! 허브도 하나의 USB 장치이다. 컨트롤 전송으로 각 포트의 전원, 리셋, 상태를 다룬다.

use super::device::{Error, UsbDevice};
use super::host::Host;
use super::protocol::{HubDescriptor, PortFeature, PortStatus, SetupPacket};
use super::{ControlPipe, Link, Speed, SplitRoute};
use crate::arch::timer;
use core::time::Duration;

/// 전원을 켠 뒤 장치의 연결 신호가 안정될 때까지 기다리는 시간 (USB 2.0 규격: 100ms 이상).
const DEBOUNCE: Duration = Duration::from_millis(100);
const RESET_TIMEOUT: Duration = Duration::from_millis(500);
const RESET_POLL_INTERVAL: Duration = Duration::from_millis(10);
/// 리셋 뒤 장치가 준비할 시간 (USB 2.0 규격: 10ms 이상).
const RESET_RECOVERY: Duration = Duration::from_millis(20);

/// 경로에서 포트 번호는 4비트이다. 15보다 크면 15로 적는다 (xHCI 규격).
const MAX_ROUTE_PORT: u8 = 15;
/// 허브는 5단까지 이어 붙일 수 있다 (USB 2.0 규격).
const MAX_DEPTH: u32 = 5;

pub struct Hub {
    pipe: ControlPipe,
    port_count: u8,
}

impl Hub {
    /// 허브의 정보를 읽고 모든 포트의 전원을 켠다.
    pub fn new(usb: &mut Host, device: &UsbDevice) -> Result<Self, Error> {
        let pipe = device.pipe;
        if pipe.link.depth >= MAX_DEPTH {
            return Err(Error::TooManyHubs);
        }
        let mut bytes = [0; HubDescriptor::SIZE];
        let received = usb
            .control_in(&pipe, &SetupPacket::get_hub_descriptor(), &mut bytes)
            .map_err(|e| Error::Transfer("get hub descriptor", e))?;
        let descriptor = (received == bytes.len())
            .then(|| HubDescriptor::parse(&bytes))
            .flatten()
            .ok_or(Error::InvalidDescriptor("hub"))?;
        usb.configure_hub(&pipe, &descriptor)
            .map_err(|e| Error::Transfer("configure hub", e))?;

        let hub = Self {
            pipe,
            port_count: descriptor.port_count,
        };
        for port in hub.ports() {
            hub.set_feature(usb, port, PortFeature::Power)?;
        }
        timer::spin_for(descriptor.power_on_delay + DEBOUNCE);
        Ok(hub)
    }

    pub fn address(&self) -> u8 {
        self.pipe.address
    }

    /// 포트 번호는 1부터 시작한다.
    pub fn ports(&self) -> impl Iterator<Item = u8> + use<> {
        1..=self.port_count
    }

    /// 포트에 장치가 있으면 리셋해서 주소 0으로 응답하게 한다. 없으면 `None`.
    pub fn connect_port(&self, usb: &mut Host, port: u8) -> Result<Option<Link>, Error> {
        if !self.port_status(usb, port)?.connected() {
            return Ok(None);
        }
        self.set_feature(usb, port, PortFeature::Reset)?;
        let deadline = timer::uptime() + RESET_TIMEOUT;
        let status = loop {
            timer::spin_for(RESET_POLL_INTERVAL);
            let status = self.port_status(usb, port)?;
            if status.reset_finished() {
                break status;
            }
            if timer::uptime() >= deadline {
                return Err(Error::PortReset);
            }
        };
        // 변화 표시는 지워 주어야 다음 변화를 알 수 있다.
        self.clear_feature(usb, port, PortFeature::ResetChanged)?;
        self.clear_feature(usb, port, PortFeature::ConnectionChanged)?;
        if !status.enabled() {
            return Err(Error::PortReset);
        }
        timer::spin_for(RESET_RECOVERY);

        let speed = status.speed();
        let parent = &self.pipe.link;
        Ok(Some(Link {
            speed,
            root_port: parent.root_port,
            route: parent.route | (u32::from(port.min(MAX_ROUTE_PORT)) << (4 * parent.depth)),
            depth: parent.depth + 1,
            split: self.split_route(speed, port),
        }))
    }

    /// 포트를 꺼서, 열거에 실패한 장치가 주소 0에 남아 다음 장치를 방해하지 않게 한다.
    pub fn disable_port(&self, usb: &mut Host, port: u8) -> Result<(), Error> {
        self.clear_feature(usb, port, PortFeature::Enable)
    }

    /// 이 허브의 포트에 연결된 장치와 통신할 때 분할 전송을 맡길 허브.
    fn split_route(&self, speed: Speed, port: u8) -> Option<SplitRoute> {
        match (speed, self.pipe.link.speed) {
            (Speed::High, _) => None,
            (_, Speed::High) => Some(SplitRoute {
                hub_address: self.pipe.address,
                port,
            }),
            // 느린 허브는 분할 전송을 처리하지 못한다. 더 위쪽의 고속 허브가 있으면 거기에 맡긴다.
            _ => self.pipe.link.split,
        }
    }

    fn port_status(&self, usb: &mut Host, port: u8) -> Result<PortStatus, Error> {
        let mut bytes = [0; PortStatus::SIZE];
        let received = usb
            .control_in(&self.pipe, &SetupPacket::get_port_status(port), &mut bytes)
            .map_err(|e| Error::Transfer("get port status", e))?;
        if received != bytes.len() {
            return Err(Error::InvalidDescriptor("port status"));
        }
        Ok(PortStatus::parse(bytes))
    }

    fn set_feature(&self, usb: &mut Host, port: u8, feature: PortFeature) -> Result<(), Error> {
        usb.control_no_data(&self.pipe, &SetupPacket::set_port_feature(port, feature))
            .map_err(|e| Error::Transfer("set port feature", e))
    }

    fn clear_feature(&self, usb: &mut Host, port: u8, feature: PortFeature) -> Result<(), Error> {
        usb.control_no_data(&self.pipe, &SetupPacket::clear_port_feature(port, feature))
            .map_err(|e| Error::Transfer("clear port feature", e))
    }
}
