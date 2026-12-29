//! kernel-with-rust
//!
//! 부팅 → UART, 예외 벡터 → MMU, 힙 → 화면, USB, SD 카드 초기화 → 인터럽트 → 나머지 코어 → 셸 태스크.
//!
//! 실행 흐름: 펌웨어 → `_start` (boot.s) → `_start_rust` (boot.rs) → `kernel_main` → `task::idle_loop`
//! 나머지 코어: `smp::release_secondary_cores` → `_start_secondary` (boot.s) → `smp::start`를 기다림
//! → `smp::secondary_main` → `task::idle_loop`

#![no_std]
#![no_main]

extern crate alloc;

#[macro_use]
mod console;
mod arch;
mod bsp;
mod drivers;
mod fs;
mod heap;
mod interrupts;
mod panic;
mod process;
mod shell;
mod smp;
mod storage;
mod sync;
mod syscall;
mod task;

use arch::{cpu, exceptions, mmu, timer};
use bsp::memory_map;
use drivers::sd::SdCard;
use drivers::usb::{bus::Bus, dwc2::Dwc2, host::Host, keyboard::Keyboard, xhci::Xhci};
use drivers::{mailbox, pcie, uart_pl011::Pl011};
use fs::fat32::{self, Volume};

fn kernel_main() -> ! {
    Pl011::init();
    // 예외 메시지를 출력하려면 UART가 필요하므로 바로 다음에 등록한다.
    exceptions::init();
    cpu::restrict_user_mode();
    // MMU를 켜다가 멈추면 이 줄이 마지막 출력이 된다. 화면은 아직 없다.
    println!("enabling MMU...");
    mmu::build_tables(&memory_map::regions(), memory_map::boot_memory());
    smp::release_secondary_cores();
    mmu::enable();
    heap::init();
    task::init();
    // 화면이 없어도 UART만으로 계속 진행한다.
    if let Err(e) = console::init_screen() {
        println!("screen unavailable: {e}");
    }

    println!();
    println!("kernel-with-rust v{}", env!("CARGO_PKG_VERSION"));
    println!("  exception level : EL{}", cpu::current_el());
    println!("  timer frequency : {} Hz", timer::frequency());
    println!("  heap            : {} MiB", heap::usage().total >> 20);
    print_board_info();
    let keyboard = init_usb();
    let volume = init_sd();
    init_interrupts();
    println!("  cores           : {} of {}", smp::start(), smp::CORES);
    println!();

    storage::start(volume);
    if task::spawn("shell", move || shell::run(keyboard)).is_err() {
        panic!("cannot start the shell");
    }
    // 코어 0도 이제부터 다른 코어와 똑같이 태스크를 실행한다.
    task::idle_loop()
}

/// 인터럽트가 오지 않아도 셸은 쓸 수 있으므로 계속 진행한다.
fn init_interrupts() {
    if interrupts::init() {
        println!("  timer interrupt : {} Hz", interrupts::TICKS_PER_SECOND);
    } else {
        println!("  timer interrupt : error: not received");
    }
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

/// SD 카드의 FAT32 파티션을 연다. 카드가 없어도 프로그램을 실행할 수 없을 뿐이므로 계속 진행한다.
fn init_sd() -> Option<Volume<SdCard>> {
    let volume = SdCard::new()
        .map_err(fat32::Error::Device)
        .and_then(Volume::open);
    match volume {
        Ok(volume) => {
            println!(
                "  SD card         : FAT32, {} MiB",
                volume.size_in_bytes() >> 20
            );
            Some(volume)
        }
        Err(e) => {
            println!("  SD card         : error: {e}");
            None
        }
    }
}

/// USB 키보드를 찾는다. USB-A 단자(xHCI)를 먼저 보고, 없으면 USB-C 단자(DWC2)를 본다.
/// 실패해도 UART 셸은 쓸 수 있으므로 계속 진행한다.
fn init_usb() -> Option<Keyboard> {
    find_keyboard(init_xhci()).or_else(|| find_keyboard(init_dwc2()))
}

/// 컨트롤러에 연결된 장치를 모두 찾은 뒤, 키보드가 있으면 돌려준다.
fn find_keyboard(host: Option<Host>) -> Option<Keyboard> {
    let mut bus = Bus::new(host?);
    bus.scan();
    bus.into_keyboard()
}

/// PCIe를 켜고, 거기에 연결된 xHCI 컨트롤러를 초기화한다.
fn init_xhci() -> Option<Host> {
    let device = match pcie::init() {
        Ok(Some(device)) => device,
        Ok(None) => {
            println!("  PCIe device     : none");
            return None;
        }
        Err(e) => {
            println!("  PCIe device     : error: {e}");
            return None;
        }
    };
    println!(
        "  PCIe device     : {:04x}:{:04x}, class {:06x}",
        device.vendor, device.product, device.class
    );
    match Xhci::new(&device)? {
        Ok(usb) => {
            let (major, minor) = usb.version();
            let ports = usb.port_count();
            println!("  USB controller  : xHCI {major:x}.{minor:02x}, {ports} ports");
            Some(Host::Xhci(usb))
        }
        Err(e) => {
            println!("  USB controller  : error: {e}");
            None
        }
    }
}

fn init_dwc2() -> Option<Host> {
    match Dwc2::new() {
        Ok(usb) => {
            let (major, minor, revision) = usb.version();
            println!("  USB controller  : DWC2 {major:x}.{minor:02x}{revision:x}");
            Some(Host::Dwc2(usb))
        }
        Err(e) => {
            println!("  USB controller  : error: {e}");
            None
        }
    }
}
