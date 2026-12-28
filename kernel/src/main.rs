//! kernel-with-rust
//!
//! 부팅 → UART와 화면 초기화 → 보드 정보 출력 → 셸.
//!
//! 실행 흐름: 펌웨어 → `_start` (boot.s) → `_start_rust` (boot.rs) → `kernel_main` → `shell::run`

#![no_std]
#![no_main]

#[macro_use]
mod console;
mod arch;
mod bsp;
mod drivers;
mod panic;
mod shell;

use arch::{cpu, timer};
use drivers::usb::{Speed, device::UsbDevice, dwc2::Dwc2};
use drivers::{mailbox, uart_pl011::Pl011};

fn kernel_main() -> ! {
    Pl011::init();
    // 화면이 없어도 UART만으로 계속 진행한다.
    if let Err(e) = console::init_screen() {
        println!("screen unavailable: {e}");
    }

    println!();
    println!("kernel-with-rust v{}", env!("CARGO_PKG_VERSION"));
    println!("  exception level : EL{}", cpu::current_el());
    println!("  timer frequency : {} Hz", timer::frequency());
    print_board_info();
    init_usb();
    println!();

    shell::run()
}

/// 메일박스로 펌웨어에 물어본 보드 정보를 출력한다.
fn print_board_info() {
    match mailbox::board_revision() {
        Ok(revision) => println!("  board revision  : {revision:#x}"),
        Err(e) => println!("  board revision  : error: {e}"),
    }
    match mailbox::arm_memory() {
        Ok(memory) => println!(
            "  ARM memory      : {} MiB at {:#x}",
            memory.size / (1024 * 1024),
            memory.base
        ),
        Err(e) => println!("  ARM memory      : error: {e}"),
    }
}

/// USB 컨트롤러를 켜고 루트 포트에 연결된 장치를 알아낸다.
/// 실패해도 UART 셸은 쓸 수 있으므로 계속 진행한다.
fn init_usb() {
    let mut usb = match Dwc2::new() {
        Ok(usb) => usb,
        Err(e) => {
            println!("  USB controller  : error: {e}");
            return;
        }
    };
    let (major, minor, revision) = usb.version();
    println!("  USB controller  : DWC2 {major:x}.{minor:02x}{revision:x}");
    match usb.connect_root_port() {
        Ok(Some(speed)) => {
            println!("  USB root port   : {speed} device");
            print_usb_device(&mut usb, speed);
        }
        Ok(None) => println!("  USB root port   : no device"),
        Err(e) => println!("  USB root port   : error: {e}"),
    }
}

/// 루트 포트의 장치를 열거하고 제조사/제품 번호와 기능을 출력한다.
fn print_usb_device(usb: &mut Dwc2, speed: Speed) {
    const ADDRESS: u8 = 1;
    match UsbDevice::enumerate(usb, speed, ADDRESS) {
        Ok(device) => {
            let id = &device.descriptor;
            print!(
                "  USB device {ADDRESS}    : {:04x}:{:04x}",
                id.vendor_id, id.product_id
            );
            for interface in device.interfaces() {
                print!(" [{}]", interface.description());
            }
            println!();
        }
        Err(e) => println!("  USB device {ADDRESS}    : error: {e}"),
    }
}
