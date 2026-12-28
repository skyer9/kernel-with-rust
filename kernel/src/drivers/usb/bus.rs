//! USB 버스 전체의 장치 찾기.
//!
//! 루트 포트의 장치부터 시작해, 허브를 만나면 그 포트에 연결된 장치도 차례로 찾는다.

use super::Link;
use super::device::{Error, UsbDevice};
use super::dwc2::Dwc2;
use super::hub::Hub;
use super::keyboard::Keyboard;

const MAX_DEVICES: usize = 16;
/// 리셋부터 열거까지 시도하는 횟수. 첫 리셋 뒤에 응답하지 않는 장치가 있다.
const MAX_ATTEMPTS: u32 = 2;

/// 허브의 어느 포트에 연결되어 있는지.
#[derive(Clone, Copy)]
struct Location {
    hub_address: u8,
    port: u8,
}

pub struct Bus {
    usb: Dwc2,
    /// 찾은 순서대로 들어 있다. 주소는 `순번 + 1`이다.
    devices: [Option<UsbDevice>; MAX_DEVICES],
    count: usize,
}

impl Bus {
    pub fn new(usb: Dwc2) -> Self {
        Self {
            usb,
            devices: [const { None }; MAX_DEVICES],
            count: 0,
        }
    }

    /// 연결된 모든 장치를 열거하고, 찾는 대로 출력한다.
    pub fn scan(&mut self) {
        let link = match self.usb.connect_root_port() {
            Ok(Some(speed)) => Link { speed, split: None },
            Ok(None) => {
                println!("  USB devices     : none");
                return;
            }
            Err(e) => {
                println!("  USB root port   : error: {e}");
                return;
            }
        };
        if let Err(e) = self.add_device(link, None) {
            println!("  USB root port   : error: {e}");
            return;
        }

        // 허브를 처리하는 동안 목록 뒤에 장치가 추가되므로, 재귀 없이도 모든 허브를 거친다.
        let mut index = 0;
        while index < self.count {
            if self.devices[index].as_ref().is_some_and(UsbDevice::is_hub) {
                self.scan_hub(index);
            }
            index += 1;
        }
    }

    /// 처음 찾은 키보드를 사용할 수 있게 준비한다. 컨트롤러는 키보드가 넘겨받는다.
    pub fn into_keyboard(self) -> Option<Keyboard> {
        let (device, interface) = self
            .devices
            .iter()
            .flatten()
            .find_map(|d| Some((d, d.keyboard_interface()?)))?;
        let address = device.pipe.address;
        match Keyboard::new(self.usb, device, &interface) {
            Ok(keyboard) => {
                println!("  USB keyboard    : ready (device {address})");
                Some(keyboard)
            }
            Err(e) => {
                println!("  USB keyboard    : error: {e}");
                None
            }
        }
    }

    fn scan_hub(&mut self, index: usize) {
        let Some(device) = &self.devices[index] else {
            return;
        };
        let hub_address = device.pipe.address;
        let hub = match Hub::new(&mut self.usb, device) {
            Ok(hub) => hub,
            Err(e) => {
                println!("  USB hub {hub_address:<8}: error: {e}");
                return;
            }
        };
        for port in hub.ports() {
            let location = Location { hub_address, port };
            if let Err(e) = self.scan_port(&hub, location) {
                println!("  USB hub {hub_address} port {port} : error: {e}");
                // 이 포트만 포기하고 나머지 포트는 계속 찾는다.
                let _ = hub.disable_port(&mut self.usb, port);
            }
        }
    }

    fn scan_port(&mut self, hub: &Hub, location: Location) -> Result<(), Error> {
        let mut attempt = 1;
        loop {
            let result = match hub.connect_port(&mut self.usb, location.port) {
                Ok(Some(link)) => self.add_device(link, Some(location)),
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            };
            if result.is_ok() || attempt >= MAX_ATTEMPTS {
                return result;
            }
            attempt += 1;
        }
    }

    /// 방금 리셋된 장치를 열거해 목록에 넣는다.
    fn add_device(&mut self, link: Link, location: Option<Location>) -> Result<(), Error> {
        let slot = self
            .devices
            .get_mut(self.count)
            .ok_or(Error::TooManyDevices)?;
        let address = self.count as u8 + 1; // 0은 새 장치용으로 비워 둔다
        let device = UsbDevice::enumerate(&mut self.usb, link, address)?;

        let id = &device.descriptor;
        print!(
            "  USB device {address:<5}: {:04x}:{:04x}",
            id.vendor_id, id.product_id
        );
        for interface in device.interfaces() {
            print!(" [{}]", interface.description());
        }
        print!(", {}", link.speed);
        if let Some(Location { hub_address, port }) = location {
            print!(", hub {hub_address} port {port}");
        }
        println!();

        *slot = Some(device);
        self.count += 1;
        Ok(())
    }
}
