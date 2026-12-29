//! 프로그램에 금지된 일을 한다. 커널은 이 프로그램만 끝내고 계속 동작해야 한다.

#![no_std]
#![no_main]

use core::arch::asm;
use user::println;

user::entry!(main);

/// 커널 이미지의 주소. 페이지 테이블에 있지만 EL1만 접근할 수 있다.
const KERNEL_ADDRESS: usize = 0x80000;

fn main(argument: &str) {
    // SAFETY: 안전하지 않은 일을 일부러 한다. 커널이 막아야 한다.
    unsafe {
        match argument {
            "read" => println!("{:#x}", (KERNEL_ADDRESS as *const u32).read_volatile()),
            "write" => (KERNEL_ADDRESS as *mut u32).write_volatile(0),
            "code" => (main as *const () as *mut u32).write_volatile(0),
            "jump" => asm!("br {}", in(reg) KERNEL_ADDRESS),
            "interrupts" => asm!("msr DAIFSet, #0b0010"),
            "stack" => println!("{}", recurse(0)),
            "pointer" => println!("result: {:?}", user::write_raw(KERNEL_ADDRESS, 16)),
            "buffer" => println!("result: {:?}", user::read_raw(KERNEL_ADDRESS, 16)),
            "file" => println!("result: {:?}", user::remove("kernel8.img")),
            "panic" => panic!("on purpose"),
            _ => {
                println!("usage: run crash <what>");
                println!("  read, write     kernel memory");
                println!("  code            overwrite its own code");
                println!("  jump            run kernel code");
                println!("  interrupts      turn off interrupts");
                println!("  stack           overflow the stack");
                println!("  pointer         pass a kernel address to a system call");
                println!("  buffer          ask the kernel to write input to kernel memory");
                println!("  file            remove the kernel from the SD card");
                println!("  panic           Rust panic");
                user::exit(1);
            }
        }
    }
    println!("still running");
}

#[inline(never)]
fn recurse(n: u64) -> u64 {
    let data = core::hint::black_box([n; 32]);
    if n == u64::MAX {
        0
    } else {
        recurse(n + 1) + data[0]
    }
}
