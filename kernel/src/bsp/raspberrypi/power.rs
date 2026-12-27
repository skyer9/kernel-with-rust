//! 시스템 종료.
//!
//! 라즈베리파이에는 소프트웨어로 전원을 끊는 회로가 없다. 그래서 실기기에서는
//! Linux와 같은 방법을 쓴다: 워치독 리셋 레지스터에 "partition 63"을 기록한 뒤
//! 리셋하면, 펌웨어가 재부팅하지 않고 저전력 halt 상태로 멈춘다.
//!
//! QEMU에서는 semihosting `SYS_EXIT`를 호출해 QEMU 프로세스를 종료한다.

#[cfg(feature = "qemu")]
mod imp {
    use crate::arch::cpu;
    use core::arch::asm;

    fn semihosting_exit(code: u64) -> ! {
        const SYS_EXIT: u64 = 0x18;
        const ADP_STOPPED_APPLICATION_EXIT: u64 = 0x2_0026;
        let block = [ADP_STOPPED_APPLICATION_EXIT, code];
        // SAFETY: QEMU가 -semihosting 옵션으로 실행되었다면 여기서 프로세스가 끝난다.
        unsafe {
            asm!("hlt #0xf000", in("x0") SYS_EXIT, in("x1") block.as_ptr(), options(nostack));
        }
        // -semihosting 없이 실행된 경우
        cpu::wait_forever()
    }

    pub fn power_off() -> ! {
        semihosting_exit(0)
    }

    pub fn halt_on_error() -> ! {
        semihosting_exit(1)
    }
}

#[cfg(not(feature = "qemu"))]
mod imp {
    use super::super::memory_map::PM_BASE;
    use crate::arch::cpu;
    use crate::drivers::mmio;

    const PM_RSTC: usize = PM_BASE + 0x1c;
    const PM_RSTS: usize = PM_BASE + 0x20;
    const PM_WDOG: usize = PM_BASE + 0x24;

    const PM_PASSWORD: u32 = 0x5a00_0000;
    const PM_RSTC_WRCFG_CLR: u32 = 0xffff_ffcf;
    const PM_RSTC_WRCFG_FULL_RESET: u32 = 0x0000_0020;
    /// 펌웨어가 "부팅하지 말고 멈춰라"로 해석하는 partition 63 비트
    const PM_RSTS_RASPBERRYPI_HALT: u32 = 0x0000_0555;

    pub fn power_off() -> ! {
        // SAFETY: PM 레지스터는 BCM2837의 유효한 MMIO 주소이다.
        unsafe {
            let rsts = (mmio::read(PM_RSTS) & 0x00ff_ffff) | PM_PASSWORD | PM_RSTS_RASPBERRYPI_HALT;
            mmio::write(PM_RSTS, rsts);

            // 워치독을 짧게 걸고 전체 리셋을 요청한다.
            mmio::write(PM_WDOG, PM_PASSWORD | 10);
            let rstc =
                (mmio::read(PM_RSTC) & PM_RSTC_WRCFG_CLR) | PM_PASSWORD | PM_RSTC_WRCFG_FULL_RESET;
            mmio::write(PM_RSTC, rstc);
        }
        cpu::wait_forever()
    }

    pub fn halt_on_error() -> ! {
        cpu::wait_forever()
    }
}

pub use imp::{halt_on_error, power_off};
