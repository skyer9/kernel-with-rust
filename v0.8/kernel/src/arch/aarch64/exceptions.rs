//! CPU 예외 처리.
//!
//! 예외는 CPU가 하던 일을 멈추고 정해진 코드로 점프하는 것이다. 네 가지로 나눠 처리한다.
//! - 인터럽트(IRQ): 장치의 알림. 처리한 뒤 하던 일로 돌아간다.
//! - `svc` 명령: 태스크의 요청. 프로그램(EL0)이 부르면 시스템 콜이다.
//! - 프로그램의 오류: 그 프로그램만 끝낸다.
//! - 나머지: 잘못된 메모리 접근 같은 커널의 오류. 상태를 출력하고 멈춘다.

use super::cpu;
use crate::bsp::{memory_map, power};
use crate::drivers::uart_pl011::Pl011;
use crate::{interrupts, process, smp, syscall, task};
use core::arch::{asm, global_asm};
use core::fmt;
use core::mem::{offset_of, size_of};

global_asm!(include_str!("exceptions.s"));

/// exceptions.s가 스택에 저장하는 값. 순서를 함께 바꿔야 한다.
/// 태스크를 바꿀 때는 이 값을 통째로 바꾼다.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct ExceptionContext {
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
    /// 중단된 코드의 스택 포인터
    sp: u64,
}

const _: () = assert!(size_of::<ExceptionContext>() == 288);
const _: () = assert!(offset_of!(ExceptionContext, elr) == 16 * 15 + 8);
const _: () = assert!(offset_of!(ExceptionContext, far) == 16 * 17);

/// 태스크의 CPU 상태: EL1에서 SP_EL0 사용, IRQ와 SError는 받고 디버그 예외와 FIQ는 막음.
const TASK_SPSR: u64 = 0x244;
/// 프로그램의 CPU 상태: 위와 같고 EL0에서 실행한다.
const USER_SPSR: u64 = 0x240;
const SPSR_IRQ_MASKED: u64 = 1 << 7;

/// 태스크가 `svc` 명령으로 요청하는 일. x0으로 넘긴다.
#[derive(Clone, Copy)]
pub enum Call {
    Yield = 0,
    /// x1: 깨어날 시각 (부팅 후 나노초)
    Sleep = 1,
    Exit = 2,
}

impl ExceptionContext {
    pub const fn empty() -> Self {
        Self {
            registers: [0; 31],
            elr: 0,
            spsr: 0,
            esr: 0,
            far: 0,
            sp: 0,
        }
    }

    /// `entry(argument)`를 처음부터 실행하는 상태.
    pub fn new(entry: usize, argument: u64, stack_end: usize) -> Self {
        let mut context = Self::empty();
        context.registers[0] = argument;
        context.elr = entry as u64;
        context.spsr = TASK_SPSR;
        context.sp = stack_end as u64;
        context
    }

    /// EL0에서 `entry(arguments)`를 처음부터 실행하는 상태.
    pub fn user(entry: usize, arguments: [u64; 2], stack_end: usize) -> Self {
        let mut context = Self::empty();
        context.registers[..2].copy_from_slice(&arguments);
        context.elr = entry as u64;
        context.spsr = USER_SPSR;
        context.sp = stack_end as u64;
        context
    }

    /// 프로그램이 부른 시스템 콜의 번호(x8)와 값(x0, x1).
    pub fn syscall(&self) -> (u64, [u64; 3]) {
        let [first, second, third, ..] = self.registers;
        (self.registers[8], [first, second, third])
    }

    /// 시스템 콜의 결과(x0).
    pub fn set_result(&mut self, result: i64) {
        self.registers[0] = result as u64;
    }

    /// 시스템 콜을 처리하지 않은 것으로 되돌린다. 프로그램이 다시 실행되면 `svc`부터
    /// 시작하므로 같은 요청이 또 온다.
    pub fn retry_syscall(&mut self) {
        const INSTRUCTION_SIZE: u64 = 4;
        self.elr -= INSTRUCTION_SIZE;
    }

    pub fn cause(&self) -> Cause {
        Cause(self.esr)
    }

    pub fn instruction_address(&self) -> usize {
        self.elr as usize
    }

    /// 접근하려던 메모리 주소. 메모리와 관계없는 예외이면 없다.
    pub fn fault_address(&self) -> Option<usize> {
        is_memory_fault(self.esr).then_some(self.far as usize)
    }

    /// 중단된 코드가 인터럽트를 받고 있었는지.
    pub fn interrupts_enabled(&self) -> bool {
        self.spsr & SPSR_IRQ_MASKED == 0
    }

    /// `svc`로 요청한 일과 그 값.
    pub fn call(&self) -> (Option<Call>, u64) {
        let call = [Call::Yield, Call::Sleep, Call::Exit]
            .into_iter()
            .find(|call| *call as u64 == self.registers[0]);
        (call, self.registers[1])
    }
}

// 벡터 표에서 "커널 실행 중(SP_EL0 사용)" 항목의 번호.
const VECTOR_SYNCHRONOUS: usize = 0;
const VECTOR_IRQ: usize = 1;
// "낮은 EL(프로그램) 실행 중, 64비트" 항목의 번호.
const VECTOR_USER_SYNCHRONOUS: usize = 8;
const VECTOR_USER_IRQ: usize = 9;

const CLASS_SVC: u64 = 0x15;

const VECTOR_KINDS: [&str; 4] = ["synchronous", "IRQ", "FIQ", "SError"];
const VECTOR_SOURCES: [&str; 4] = [
    "in the kernel",
    "in an exception handler",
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
extern "C" fn handle_exception(vector: usize, context: &mut ExceptionContext) {
    match vector {
        VECTOR_IRQ | VECTOR_USER_IRQ => interrupts::handle(context),
        VECTOR_SYNCHRONOUS if class(context.esr) == CLASS_SVC => task::handle_call(context),
        VECTOR_USER_SYNCHRONOUS if class(context.esr) == CLASS_SVC => syscall::handle(context),
        VECTOR_USER_SYNCHRONOUS => process::handle_fault(context),
        _ => fatal(vector, context),
    }
}

fn fatal(vector: usize, context: &ExceptionContext) -> ! {
    smp::begin_fatal_error();
    println!("\n[CPU EXCEPTION] {}", Cause(context.esr));
    println!(
        "  vector : {}, {}",
        VECTOR_KINDS[vector % 4],
        VECTOR_SOURCES[vector / 4 % 4]
    );
    println!(
        "  where  : core {}, task `{}`",
        cpu::core_id(),
        task::current_name()
    );
    println!("  ESR    : {:#018x}  cause", context.esr);
    if memory_map::is_stack_guard(context.far as usize) {
        println!("  note   : the stack has overflowed");
    }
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

/// 예외의 종류. ESR의 비트 26~31이다.
fn class(esr: u64) -> u64 {
    (esr >> 26) & 0x3f
}

fn is_memory_fault(esr: u64) -> bool {
    // instruction abort와 data abort. 각각 낮은 EL과 현재 EL에서 난 것이다.
    matches!(class(esr), 0x20 | 0x21 | 0x24 | 0x25)
}

/// ESR 레지스터의 값을 읽을 수 있는 말로 바꾼다. 자주 볼 만한 원인만 구분한다.
pub struct Cause(u64);

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let class = class(self.0);
        let name = match class {
            0x00 => "undefined instruction",
            0x01 => "WFI or WFE instruction",
            0x07 => "FP/SIMD instruction while disabled",
            0x0e => "illegal execution state",
            0x15 => "SVC instruction",
            0x18 => "system register access",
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
        if is_memory_fault(self.0) {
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

/// 일부러 예외를 일으킨다. 주소 0은 어떤 메모리에도 연결되어 있지 않다.
pub fn trigger() {
    // SAFETY: 예외가 나서 아무것도 바뀌지 않고, fatal()이 멈춘다.
    unsafe { asm!("str xzr, [{address}]", address = in(reg) 0usize, options(nostack)) };
}
