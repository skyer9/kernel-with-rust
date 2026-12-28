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
use drivers::usb::{bus::Bus, dwc2::Dwc2, keyboard::Keyboard, xhci::Xhci};
use drivers::{mailbox, pcie, uart_pl011::Pl011};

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
    init_pcie();
    let keyboard = init_usb();
    println!();

    shell::run(keyboard)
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

/// PCIe를 켜고, 연결된 장치가 USB-A 포트를 담당하는 xHCI 컨트롤러인지 확인한다.
fn init_pcie() {
    let device = match pcie::init() {
        Ok(Some(device)) => device,
        Ok(None) => {
            println!("  PCIe device     : none");
            return;
        }
        Err(e) => {
            println!("  PCIe device     : error: {e}");
            return;
        }
    };
    println!(
        "  PCIe device     : {:04x}:{:04x}, class {:06x}",
        device.vendor, device.product, device.class
    );
    if let Some(xhci) = Xhci::new(&device) {
        let (major, minor) = xhci.version();
        println!(
            "  xHCI controller : version {major:x}.{minor:02x}, {} ports",
            xhci.port_count()
        );
    }
}

/// USB 컨트롤러를 켜고 연결된 장치를 모두 찾은 뒤, 키보드가 있으면 돌려준다.
/// 실패해도 UART 셸은 쓸 수 있으므로 계속 진행한다.
fn init_usb() -> Option<Keyboard> {
    let usb = match Dwc2::new() {
        Ok(usb) => usb,
        Err(e) => {
            println!("  USB controller  : error: {e}");
            return None;
        }
    };
    let (major, minor, revision) = usb.version();
    println!("  USB controller  : DWC2 {major:x}.{minor:02x}{revision:x}");
    let mut bus = Bus::new(usb);
    bus.scan();
    bus.into_keyboard()
}
