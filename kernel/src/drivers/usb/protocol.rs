//! USB 2.0 규격 9장의 표준 요청과 디스크립터.
//!
//! 디스크립터는 장치가 자신을 설명하는 데이터이다. 모두 [길이, 종류, 내용...] 형식이고,
//! 여러 바이트 값은 리틀 엔디언이다.

const REQUEST_TYPE_DEVICE_TO_HOST: u8 = 0x80;
const REQUEST_TYPE_HOST_TO_DEVICE: u8 = 0x00;

const REQUEST_SET_ADDRESS: u8 = 5;
const REQUEST_GET_DESCRIPTOR: u8 = 6;
const REQUEST_SET_CONFIGURATION: u8 = 9;

const DESCRIPTOR_DEVICE: u8 = 1;
const DESCRIPTOR_CONFIGURATION: u8 = 2;
const DESCRIPTOR_INTERFACE: u8 = 4;

/// 컨트롤 전송의 첫 단계에서 보내는 8바이트 요청.
pub struct SetupPacket {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    /// 이어지는 데이터 단계의 최대 바이트 수
    pub length: u16,
}

impl SetupPacket {
    pub const SIZE: usize = 8;

    pub fn get_device_descriptor(length: u16) -> Self {
        Self::get_descriptor(DESCRIPTOR_DEVICE, length)
    }

    pub fn get_configuration_descriptor(length: u16) -> Self {
        Self::get_descriptor(DESCRIPTOR_CONFIGURATION, length)
    }

    pub fn set_address(address: u8) -> Self {
        Self::without_data(REQUEST_SET_ADDRESS, u16::from(address))
    }

    pub fn set_configuration(value: u8) -> Self {
        Self::without_data(REQUEST_SET_CONFIGURATION, u16::from(value))
    }

    fn get_descriptor(kind: u8, length: u16) -> Self {
        Self {
            request_type: REQUEST_TYPE_DEVICE_TO_HOST,
            request: REQUEST_GET_DESCRIPTOR,
            value: u16::from(kind) << 8, // 하위 바이트는 디스크립터 번호(항상 첫 번째)
            index: 0,
            length,
        }
    }

    fn without_data(request: u8, value: u16) -> Self {
        Self {
            request_type: REQUEST_TYPE_HOST_TO_DEVICE,
            request,
            value,
            index: 0,
            length: 0,
        }
    }

    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let [value_low, value_high] = self.value.to_le_bytes();
        let [index_low, index_high] = self.index.to_le_bytes();
        let [length_low, length_high] = self.length.to_le_bytes();
        [
            self.request_type,
            self.request,
            value_low,
            value_high,
            index_low,
            index_high,
            length_low,
            length_high,
        ]
    }
}

/// 장치 디스크립터에서 필요한 값만 뽑은 것.
pub struct DeviceDescriptor {
    pub vendor_id: u16,
    pub product_id: u16,
}

impl DeviceDescriptor {
    pub const SIZE: usize = 18;
    /// 앞 8바이트만 읽어도 엔드포인트 0의 최대 패킷 크기를 알 수 있다.
    pub const PREFIX_SIZE: usize = 8;

    pub fn parse(bytes: &[u8; Self::SIZE]) -> Option<Self> {
        is_descriptor(bytes, DESCRIPTOR_DEVICE, Self::SIZE).then(|| Self {
            vendor_id: u16::from_le_bytes([bytes[8], bytes[9]]),
            product_id: u16::from_le_bytes([bytes[10], bytes[11]]),
        })
    }

    pub fn max_packet_size(prefix: &[u8; Self::PREFIX_SIZE]) -> Option<u16> {
        let size = prefix[7];
        (is_descriptor(prefix, DESCRIPTOR_DEVICE, Self::SIZE) && matches!(size, 8 | 16 | 32 | 64))
            .then_some(u16::from(size))
    }
}

/// 구성 디스크립터의 앞부분. 뒤에 인터페이스와 엔드포인트 디스크립터가 이어진다.
pub struct ConfigurationHeader {
    /// 이어지는 디스크립터까지 모두 합친 길이
    pub total_length: u16,
    /// SET_CONFIGURATION에 쓸 값
    pub value: u8,
}

impl ConfigurationHeader {
    pub const SIZE: usize = 9;

    pub fn parse(bytes: &[u8; Self::SIZE]) -> Option<Self> {
        is_descriptor(bytes, DESCRIPTOR_CONFIGURATION, Self::SIZE).then(|| Self {
            total_length: u16::from_le_bytes([bytes[2], bytes[3]]),
            value: bytes[5],
        })
    }
}

/// 장치가 제공하는 기능 하나 (예: 키보드). 장치 하나에 여러 개가 있을 수 있다.
pub struct Interface {
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
}

impl Interface {
    const SIZE: usize = 9;

    pub fn description(&self) -> &'static str {
        match (self.class, self.subclass, self.protocol) {
            (0x03, 0x01, 0x01) => "keyboard",
            (0x03, 0x01, 0x02) => "mouse",
            (0x03, _, _) => "HID",
            (0x08, _, _) => "storage",
            (0x09, _, _) => "hub",
            _ => "other",
        }
    }
}

/// 구성 디스크립터 전체에서 인터페이스를 찾는다.
/// 같은 기능의 다른 설정(alternate setting)은 건너뛴다.
pub fn interfaces(configuration: &[u8]) -> impl Iterator<Item = Interface> {
    Descriptors {
        rest: configuration,
    }
    .filter(|d| is_descriptor(d, DESCRIPTOR_INTERFACE, Interface::SIZE) && d[3] == 0)
    .map(|d| Interface {
        class: d[5],
        subclass: d[6],
        protocol: d[7],
    })
}

/// 이어 붙은 디스크립터를 하나씩 잘라 낸다. 길이가 잘못되었으면 거기서 멈춘다.
struct Descriptors<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Descriptors<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let length = usize::from(*self.rest.first()?);
        if length < 2 {
            return None; // 0이면 같은 자리를 영원히 맴돌게 된다
        }
        let (descriptor, rest) = self.rest.split_at_checked(length)?;
        self.rest = rest;
        Some(descriptor)
    }
}

/// 디스크립터의 종류가 맞고, 표시된 길이가 `min_length` 이상인지 확인한다.
fn is_descriptor(bytes: &[u8], kind: u8, min_length: usize) -> bool {
    bytes.len() >= 2 && usize::from(bytes[0]) >= min_length && bytes[1] == kind
}
