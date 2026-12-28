//! kernel-with-rust v0.1
//!
//! 부팅 → UART 초기화 → 10초 대기 → 종료.
//!
//! 실행 흐름: 펌웨어 → `_start` (boot.s) → `_start_rust` (boot.rs) → `kernel_main`

#![no_std]
#![no_main]

#[macro_use]
mod console;
mod arch;
mod bsp;
mod drivers;
mod panic;

use arch::{cpu, timer};
use bsp::power;
use core::time::Duration;
use drivers::{mailbox, uart_pl011::Pl011};

const SHUTDOWN_DELAY_SECS: u64 = 10;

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
    println!();

    for remaining in (1..=SHUTDOWN_DELAY_SECS).rev() {
        println!("shutting down in {remaining}s...");
        timer::spin_for(Duration::from_secs(1));
    }

    let up = timer::uptime();
    println!("uptime {}.{:03}s, bye!", up.as_secs(), up.subsec_millis());
    Pl011::flush();

    power::power_off()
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
