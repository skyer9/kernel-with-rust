//! CPU 예외 처리.
//!
//! 예외는 CPU가 하던 일을 멈추고 정해진 코드로 점프하는 것이다. 두 가지로 나눠 처리한다.
//! - 인터럽트(IRQ): 장치의 알림. 처리한 뒤 하던 일로 돌아간다.
//! - 나머지: 잘못된 메모리 접근 같은 커널의 오류. 상태를 출력하고 멈춘다.

use super::cpu;
use crate::bsp::power;
use crate::drivers::uart_pl011::Pl011;
use crate::interrupts;
use core::arch::{asm, global_asm};
use core::fmt;
use core::mem::{offset_of, size_of};
use core::sync::atomic::{AtomicBool, Ordering};

global_asm!(include_str!("exceptions.s"));

/// exceptions.s가 스택에 저장하는 값. 순서를 함께 바꿔야 한다.
#[repr(C, align(16))]
struct ExceptionContext {
    /// x0~x30
    registers: [u64; 31],
    /// 예외가 생긴 명령의 주소. 처리가 끝나면 여기로 돌아간다.
    elr: u64,
    /// 예외가 생기기 전의 CPU 상태
    spsr: u64,
    /// 예외의 원인
    esr: u64,
    /// 접근하려던 메모리 주소
    far: u64,
}

const _: () = assert!(size_of::<ExceptionContext>() == 288);
const _: () = assert!(offset_of!(ExceptionContext, elr) == 16 * 15 + 8);
const _: () = assert!(offset_of!(ExceptionContext, far) == 16 * 17);

/// 벡터 표에서 "현재 예외 레벨(EL1), IRQ" 항목의 번호.
const VECTOR_IRQ: usize = 5;

const VECTOR_KINDS: [&str; 4] = ["synchronous", "IRQ", "FIQ", "SError"];
const VECTOR_SOURCES: [&str; 4] = [
    "current EL with SP_EL0",
    "current EL",
    "lower EL (64-bit)",
    "lower EL (32-bit)",
];

/// 벡터 표를 등록하고, 막혀 있던 SError(비동기 메모리 오류) 보고를 켠다.
pub fn init() {
    // SAFETY: 표는 0x800바이트로 정렬되어 있고, 모든 항목이 유효한 코드이다.
    unsafe {
        asm!(
            "adrp {table}, exception_vectors",
            "add {table}, {table}, :lo12:exception_vectors",
            "msr VBAR_EL1, {table}",
            "isb",
            "msr DAIFClr, #0b0100",
            table = out(reg) _,
            options(nostack)
        );
    }
}

/// 모든 예외가 거치는 Rust 함수. 돌아가면 중단된 코드가 이어서 실행된다.
#[unsafe(no_mangle)]
extern "C" fn handle_exception(vector: usize, context: &ExceptionContext) {
    match vector {
        VECTOR_IRQ => interrupts::handle(),
        _ => fatal(vector, context),
    }
}

fn fatal(vector: usize, context: &ExceptionContext) -> ! {
    static HANDLING: AtomicBool = AtomicBool::new(false);
    // 아래의 출력에서 또 예외가 나면 끝없이 반복되므로 바로 멈춘다.
    if HANDLING.load(Ordering::Relaxed) {
        power::halt_on_error();
    }
    HANDLING.store(true, Ordering::Relaxed);

    println!("\n[CPU EXCEPTION] {}", Cause(context.esr));
    println!(
        "  vector : {}, {}",
        VECTOR_KINDS[vector % 4],
        VECTOR_SOURCES[vector / 4 % 4]
    );
    println!("  ESR    : {:#018x}  cause", context.esr);
    println!("  ELR    : {:#018x}  instruction address", context.elr);
    println!("  FAR    : {:#018x}  memory address", context.far);
    println!("  SPSR   : {:#018x}  CPU state", context.spsr);
    for (i, value) in context.registers.iter().enumerate() {
        let end = if i % 3 == 2 || i == 30 { "\n" } else { "" };
        print!("  x{i:<2} {value:016x}{end}");
    }
    Pl011::flush();
    power::halt_on_error()
}

/// ESR 레지스터의 값을 읽을 수 있는 말로 바꾼다. 자주 볼 만한 원인만 구분한다.
struct Cause(u64);

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let class = (self.0 >> 26) & 0x3f;
        let name = match class {
            0x00 => "undefined instruction",
            0x07 => "FP/SIMD instruction while disabled",
            0x0e => "illegal execution state",
            0x15 => "SVC instruction",
            0x20 | 0x21 => "instruction abort",
            0x22 => "misaligned PC",
            0x24 | 0x25 => "data abort",
            0x26 => "misaligned SP",
            0x2f => "SError",
            0x3c => "BRK instruction",
            _ => return write!(f, "class {class:#04x}"),
        };
        f.write_str(name)?;
        // 메모리 접근 오류이면 하위 6비트에 자세한 이유가 있다.
        if matches!(class, 0x20 | 0x21 | 0x24 | 0x25) {
            let reason = match self.0 & 0x3f {
                0x00..=0x03 => "address size fault",
                0x04..=0x07 => "translation fault",
                0x09..=0x0b => "access flag fault",
                0x0d..=0x0f => "permission fault",
                0x10 => "external abort",
                0x21 => "alignment fault",
                _ => "other fault",
            };
            write!(f, " ({reason})")?;
        }
        Ok(())
    }
}

/// 일부러 예외를 일으킨다. MMU가 꺼져 있으면 정렬되지 않은 주소는 읽을 수 없다.
pub fn trigger() {
    let data = [0u64; 2];
    let misaligned = data.as_ptr() as usize + 1;
    // SAFETY: 배열 안의 주소를 읽기만 한다. 예외가 나면 fatal()이 멈춘다.
    unsafe {
        asm!("ldr {value}, [{address}]", value = out(reg) _, address = in(reg) misaligned,
            options(nostack, readonly));
    }
    cpu::data_sync_barrier();
}
