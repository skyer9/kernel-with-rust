//! 장치 열거(enumeration): 새로 연결된 장치에 주소를 주고, 무엇인지 알아내고, 사용할 수 있게 한다.

use super::host::Host;
use super::protocol::{
    self, ConfigurationHeader, DeviceDescriptor, Interface, KeyboardInterface, SetupPacket,
};
use super::{ControlPipe, Link, TransferError};
use core::fmt;

/// 이보다 긴 구성 디스크립터는 앞부분만 읽는다.
const MAX_CONFIGURATION: usize = 256;

pub enum Error {
    /// 열거 중 이 단계의 전송이 실패했다.
    Transfer(&'static str, TransferError),
    /// 장치가 잘못된 디스크립터를 보냈다.
    InvalidDescriptor(&'static str),
    /// 포트가 리셋 뒤에 활성화되지 않았다.
    PortReset,
    /// USB 3 장치가 연결되었다.
    SuperSpeed,
    TooManyDevices,
    /// 허브를 너무 여러 단으로 연결했다.
    TooManyHubs,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transfer(step, e) => write!(f, "{step}: {e}"),
            Self::InvalidDescriptor(name) => write!(f, "invalid {name} descriptor"),
            Self::PortReset => write!(f, "port reset failed"),
            Self::SuperSpeed => write!(f, "SuperSpeed device not supported"),
            Self::TooManyDevices => write!(f, "too many devices"),
            Self::TooManyHubs => write!(f, "too many hubs in a row"),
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
    /// 방금 리셋된 장치에 주소를 배정하고 설정까지 마친다.
    /// `address`는 컨트롤러가 주소를 스스로 정하지 않을 때 쓸 값이다.
    pub fn enumerate(usb: &mut Host, link: Link, address: u8) -> Result<Self, Error> {
        let pipe = usb
            .open_device(link)
            .map_err(|e| Error::Transfer("open device", e))?;
        let result = Self::configure(usb, pipe, address);
        if result.is_err() {
            usb.close_device(&pipe);
        }
        result
    }

    fn configure(usb: &mut Host, mut pipe: ControlPipe, address: u8) -> Result<Self, Error> {
        let mut prefix = [0; DeviceDescriptor::PREFIX_SIZE];
        let request = SetupPacket::get_device_descriptor(prefix.len() as u16);
        read_exact(usb, &pipe, &request, &mut prefix, "device")?;
        let max_packet_size =
            DeviceDescriptor::max_packet_size(&prefix).ok_or(Error::InvalidDescriptor("device"))?;
        usb.assign_address(&mut pipe, max_packet_size, address)
            .map_err(|e| Error::Transfer("set address", e))?;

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
    usb: &mut Host,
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
