//! USB 2.0 규격 9장의 표준 요청과 디스크립터.
//!
//! 디스크립터는 장치가 자신을 설명하는 데이터이다. 모두 [길이, 종류, 내용...] 형식이고,
//! 여러 바이트 값은 리틀 엔디언이다.

use super::Speed;
use core::time::Duration;

// 요청 종류: 방향(비트 7), 규격(비트 5~6: 표준/클래스), 대상(비트 0~1: 장치/기타=포트)
const DEVICE_READ: u8 = 0x80;
const DEVICE_WRITE: u8 = 0x00;
const HUB_READ: u8 = 0xa0;
const PORT_READ: u8 = 0xa3;
const PORT_WRITE: u8 = 0x23;
const HID_WRITE: u8 = 0x21; // 대상: 인터페이스

const REQUEST_GET_STATUS: u8 = 0;
const REQUEST_CLEAR_FEATURE: u8 = 1;
const REQUEST_SET_FEATURE: u8 = 3;
const REQUEST_SET_ADDRESS: u8 = 5;
const REQUEST_GET_DESCRIPTOR: u8 = 6;
const REQUEST_SET_CONFIGURATION: u8 = 9;
const REQUEST_HID_SET_IDLE: u8 = 0x0a;
const REQUEST_HID_SET_PROTOCOL: u8 = 0x0b;

const DESCRIPTOR_DEVICE: u8 = 1;
const DESCRIPTOR_CONFIGURATION: u8 = 2;
const DESCRIPTOR_INTERFACE: u8 = 4;
const DESCRIPTOR_ENDPOINT: u8 = 5;
const DESCRIPTOR_HUB: u8 = 0x29;

const CLASS_HUB: u8 = 0x09;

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
        Self::get_descriptor(DEVICE_READ, DESCRIPTOR_DEVICE, length)
    }

    pub fn get_configuration_descriptor(length: u16) -> Self {
        Self::get_descriptor(DEVICE_READ, DESCRIPTOR_CONFIGURATION, length)
    }

    pub fn set_address(address: u8) -> Self {
        Self::without_data(DEVICE_WRITE, REQUEST_SET_ADDRESS, u16::from(address), 0)
    }

    pub fn set_configuration(value: u8) -> Self {
        Self::without_data(DEVICE_WRITE, REQUEST_SET_CONFIGURATION, u16::from(value), 0)
    }

    pub fn get_hub_descriptor() -> Self {
        Self::get_descriptor(HUB_READ, DESCRIPTOR_HUB, HubDescriptor::SIZE as u16)
    }

    pub fn get_port_status(port: u8) -> Self {
        Self {
            request_type: PORT_READ,
            request: REQUEST_GET_STATUS,
            value: 0,
            index: u16::from(port),
            length: PortStatus::SIZE as u16,
        }
    }

    pub fn set_port_feature(port: u8, feature: PortFeature) -> Self {
        Self::without_data(PORT_WRITE, REQUEST_SET_FEATURE, feature as u16, port)
    }

    pub fn clear_port_feature(port: u8, feature: PortFeature) -> Self {
        Self::without_data(PORT_WRITE, REQUEST_CLEAR_FEATURE, feature as u16, port)
    }

    /// 키보드를 고정된 8바이트 형식(부트 프로토콜)으로 바꾼다.
    pub fn set_boot_protocol(interface: u8) -> Self {
        Self::without_data(HID_WRITE, REQUEST_HID_SET_PROTOCOL, 0, interface)
    }

    /// 상태가 바뀔 때만 보고하게 한다 (반복 주기 0 = 무한대).
    pub fn set_idle(interface: u8) -> Self {
        Self::without_data(HID_WRITE, REQUEST_HID_SET_IDLE, 0, interface)
    }

    fn get_descriptor(request_type: u8, kind: u8, length: u16) -> Self {
        Self {
            request_type,
            request: REQUEST_GET_DESCRIPTOR,
            value: u16::from(kind) << 8, // 하위 바이트는 디스크립터 번호(항상 첫 번째)
            index: 0,
            length,
        }
    }

    fn without_data(request_type: u8, request: u8, value: u16, index: u8) -> Self {
        Self {
            request_type,
            request,
            value,
            index: u16::from(index),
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

    fn parse(descriptor: &[u8]) -> Option<Self> {
        // 같은 기능의 다른 설정(alternate setting)은 쓰지 않는다.
        (is_descriptor(descriptor, DESCRIPTOR_INTERFACE, Self::SIZE) && descriptor[3] == 0).then(
            || Self {
                class: descriptor[5],
                subclass: descriptor[6],
                protocol: descriptor[7],
            },
        )
    }

    pub fn is_hub(&self) -> bool {
        self.class == CLASS_HUB
    }

    /// 부트 프로토콜을 지원하는 키보드인지.
    fn is_keyboard(&self) -> bool {
        (self.class, self.subclass, self.protocol) == (0x03, 0x01, 0x01)
    }

    pub fn description(&self) -> &'static str {
        match (self.class, self.subclass, self.protocol) {
            (0x03, 0x01, 0x01) => "keyboard",
            (0x03, 0x01, 0x02) => "mouse",
            (0x03, _, _) => "HID",
            (0x08, _, _) => "storage",
            (CLASS_HUB, _, _) => "hub",
            _ => "other",
        }
    }
}

/// 구성 디스크립터 전체에서 인터페이스를 찾는다.
pub fn interfaces(configuration: &[u8]) -> impl Iterator<Item = Interface> {
    Descriptors {
        rest: configuration,
    }
    .filter_map(Interface::parse)
}

/// 키보드 인터페이스와, 키 입력을 읽을 엔드포인트.
pub struct KeyboardInterface {
    pub number: u8,
    pub endpoint: u8,
    pub max_packet_size: u16,
    /// 확인 주기. 단위는 장치 속도에 따라 다르다.
    pub interval: u8,
}

impl KeyboardInterface {
    const ENDPOINT_SIZE: usize = 7;

    /// 구성 디스크립터에서 첫 번째 키보드를 찾는다.
    pub fn find(configuration: &[u8]) -> Option<Self> {
        let mut keyboard = None;
        for d in (Descriptors {
            rest: configuration,
        }) {
            if d[1] == DESCRIPTOR_INTERFACE {
                // 이후의 엔드포인트는 이 인터페이스에 속한다.
                keyboard = Interface::parse(d)
                    .filter(Interface::is_keyboard)
                    .map(|_| d[2]);
            } else if is_descriptor(d, DESCRIPTOR_ENDPOINT, Self::ENDPOINT_SIZE)
                && let Some(number) = keyboard
            {
                let is_input = d[2] & 0x80 != 0;
                let is_interrupt = d[3] & 0b11 == 3;
                let max_packet_size = u16::from_le_bytes([d[4], d[5]]) & 0x7ff;
                if is_input && is_interrupt && max_packet_size > 0 {
                    return Some(Self {
                        number,
                        endpoint: d[2] & 0x0f,
                        max_packet_size,
                        interval: d[6],
                    });
                }
            }
        }
        None
    }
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

pub struct HubDescriptor {
    pub port_count: u8,
    /// 분할 전송 사이에 허브가 필요로 하는 시간 (0~3)
    pub think_time: u8,
    /// 포트 전원을 켠 뒤 안정될 때까지 걸리는 시간
    pub power_on_delay: Duration,
}

impl HubDescriptor {
    /// 필요한 값이 들어 있는 앞부분. 뒤에는 포트 수에 따라 길이가 달라지는 비트맵이 이어진다.
    pub const SIZE: usize = 7;

    pub fn parse(bytes: &[u8; Self::SIZE]) -> Option<Self> {
        is_descriptor(bytes, DESCRIPTOR_HUB, Self::SIZE).then(|| Self {
            port_count: bytes[2],
            think_time: (bytes[3] >> 5) & 0b11,
            power_on_delay: Duration::from_millis(u64::from(bytes[5]) * 2), // 2ms 단위
        })
    }
}

/// 허브 포트의 기능. SET_FEATURE로 켜고 CLEAR_FEATURE로 끈다.
#[derive(Clone, Copy)]
pub enum PortFeature {
    Enable = 1,
    Reset = 4,
    Power = 8,
    ConnectionChanged = 16,
    ResetChanged = 20,
}

/// 허브 포트의 상태. 하위 16비트는 현재 상태, 상위 16비트는 변화 표시이다.
#[derive(Clone, Copy)]
pub struct PortStatus(u32);

impl PortStatus {
    pub const SIZE: usize = 4;

    pub fn parse(bytes: [u8; Self::SIZE]) -> Self {
        Self(u32::from_le_bytes(bytes))
    }

    pub fn connected(self) -> bool {
        self.has(0)
    }

    pub fn enabled(self) -> bool {
        self.has(1)
    }

    /// 허브가 리셋 신호를 끝냈는지 (변화 표시).
    pub fn reset_finished(self) -> bool {
        self.has(20)
    }

    pub fn speed(self) -> Speed {
        if self.has(9) {
            Speed::Low
        } else if self.has(10) {
            Speed::High
        } else {
            Speed::Full
        }
    }

    fn has(self, bit: u32) -> bool {
        self.0 & (1 << bit) != 0
    }
}
