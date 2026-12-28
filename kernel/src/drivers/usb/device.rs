//! 장치 열거(enumeration): 새로 연결된 장치에 주소를 주고, 무엇인지 알아내고, 사용할 수 있게 한다.

use super::dwc2::Dwc2;
use super::protocol::{
    self, ConfigurationHeader, DeviceDescriptor, Interface, KeyboardInterface, SetupPacket,
};
use super::{ControlPipe, Link, Speed, TransferError};
use crate::arch::timer;
use core::fmt;
use core::time::Duration;

/// 리셋 직후의 장치는 이 주소로 응답한다. 그래서 장치는 한 번에 하나씩만 열거해야 한다.
const DEFAULT_ADDRESS: u8 = 0;
/// 이보다 긴 구성 디스크립터는 앞부분만 읽는다.
const MAX_CONFIGURATION: usize = 256;
/// 장치가 새 주소를 적용할 시간 (USB 2.0 규격: 2ms 이상).
const SET_ADDRESS_RECOVERY: Duration = Duration::from_millis(10);

pub enum Error {
    /// 열거 중 이 단계의 전송이 실패했다.
    Transfer(&'static str, TransferError),
    /// 장치가 잘못된 디스크립터를 보냈다.
    InvalidDescriptor(&'static str),
    /// 허브의 포트가 리셋 뒤에 활성화되지 않았다.
    PortReset,
    TooManyDevices,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transfer(step, e) => write!(f, "{step}: {e}"),
            Self::InvalidDescriptor(name) => write!(f, "invalid {name} descriptor"),
            Self::PortReset => write!(f, "port reset failed"),
            Self::TooManyDevices => write!(f, "too many devices"),
        }
    }
}

pub struct UsbDevice {
    pub pipe: ControlPipe,
    pub descriptor: DeviceDescriptor,
    configuration: [u8; MAX_CONFIGURATION],
    configuration_len: usize,
}

impl UsbDevice {
    /// 방금 리셋된 장치에 `address`를 배정하고 설정까지 마친다.
    pub fn enumerate(usb: &mut Dwc2, link: Link, address: u8) -> Result<Self, Error> {
        let mut pipe = ControlPipe {
            address: DEFAULT_ADDRESS,
            link,
            // 실제 크기를 아직 모른다. 8바이트만 요청하면 어떤 장치든 패킷 하나로 답한다.
            max_packet_size: match link.speed {
                Speed::Low => 8,
                Speed::Full | Speed::High => 64,
            },
        };

        let mut prefix = [0; DeviceDescriptor::PREFIX_SIZE];
        let request = SetupPacket::get_device_descriptor(prefix.len() as u16);
        read_exact(usb, &pipe, &request, &mut prefix, "device")?;
        pipe.max_packet_size =
            DeviceDescriptor::max_packet_size(&prefix).ok_or(Error::InvalidDescriptor("device"))?;

        usb.control_no_data(&pipe, &SetupPacket::set_address(address))
            .map_err(|e| Error::Transfer("set address", e))?;
        timer::spin_for(SET_ADDRESS_RECOVERY);
        pipe.address = address;

        let mut bytes = [0; DeviceDescriptor::SIZE];
        let request = SetupPacket::get_device_descriptor(bytes.len() as u16);
        read_exact(usb, &pipe, &request, &mut bytes, "device")?;
        let descriptor =
            DeviceDescriptor::parse(&bytes).ok_or(Error::InvalidDescriptor("device"))?;

        // 전체 길이를 먼저 알아낸 다음 그만큼 다시 읽는다.
        let mut bytes = [0; ConfigurationHeader::SIZE];
        let request = SetupPacket::get_configuration_descriptor(bytes.len() as u16);
        read_exact(usb, &pipe, &request, &mut bytes, "configuration")?;
        let header =
            ConfigurationHeader::parse(&bytes).ok_or(Error::InvalidDescriptor("configuration"))?;

        let mut configuration = [0; MAX_CONFIGURATION];
        let configuration_len = usize::from(header.total_length).min(MAX_CONFIGURATION);
        let request = SetupPacket::get_configuration_descriptor(configuration_len as u16);
        read_exact(
            usb,
            &pipe,
            &request,
            &mut configuration[..configuration_len],
            "configuration",
        )?;

        usb.control_no_data(&pipe, &SetupPacket::set_configuration(header.value))
            .map_err(|e| Error::Transfer("set configuration", e))?;

        Ok(Self {
            pipe,
            descriptor,
            configuration,
            configuration_len,
        })
    }

    pub fn is_hub(&self) -> bool {
        self.interfaces().any(|i| i.is_hub())
    }

    pub fn interfaces(&self) -> impl Iterator<Item = Interface> {
        protocol::interfaces(self.configuration())
    }

    pub fn keyboard_interface(&self) -> Option<KeyboardInterface> {
        KeyboardInterface::find(self.configuration())
    }

    fn configuration(&self) -> &[u8] {
        &self.configuration[..self.configuration_len]
    }
}

/// 디스크립터를 읽어 `buffer`를 가득 채운다. 장치가 덜 보내면 오류이다.
fn read_exact(
    usb: &mut Dwc2,
    pipe: &ControlPipe,
    request: &SetupPacket,
    buffer: &mut [u8],
    name: &'static str,
) -> Result<(), Error> {
    let received = usb
        .control_in(pipe, request, buffer)
        .map_err(|e| Error::Transfer("get descriptor", e))?;
    if received == buffer.len() {
        Ok(())
    } else {
        Err(Error::InvalidDescriptor(name))
    }
}
