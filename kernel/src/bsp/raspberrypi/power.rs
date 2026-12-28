//! 시스템 종료와 재부팅.
//!
//! 라즈베리파이에는 소프트웨어로 전원을 끊는 회로가 없다. 그래서 실기기에서는
//! Linux와 같은 방법을 쓴다: 리셋 상태 레지스터에 "partition 63"을 기록한 뒤
//! 워치독으로 리셋하면, 펌웨어가 재부팅하지 않고 저전력 halt 상태로 멈춘다.
//! 그 표시 없이 리셋하면 보통의 재부팅이 된다.
//!
//! QEMU에서는 semihosting `SYS_EXIT`를 호출해 QEMU 프로세스를 종료한다.
//! 재부팅은 QEMU도 워치독을 에뮬레이션하므로 실기기와 같은 코드를 쓴다.

use super::memory_map::PM_BASE;
use crate::arch::cpu;
use crate::drivers::mmio;

const PM_RSTC: usize = PM_BASE + 0x1c;
const PM_RSTS: usize = PM_BASE + 0x20;
const PM_WDOG: usize = PM_BASE + 0x24;

const PM_PASSWORD: u32 = 0x5a00_0000;
const PM_VALUE_MASK: u32 = 0x00ff_ffff;
const PM_RSTC_WRCFG_CLR: u32 = 0xffff_ffcf;
const PM_RSTC_WRCFG_FULL_RESET: u32 = 0x0000_0020;
/// 부팅할 파티션 번호가 들어가는 비트. 모두 1이면(63) 펌웨어가
/// "부팅하지 말고 멈춰라"로, 0이면 기본 파티션으로 해석한다.
const PM_RSTS_PARTITION_MASK: u32 = 0x0000_0555;
#[cfg(not(feature = "qemu"))]
const PARTITION_HALT: u32 = PM_RSTS_PARTITION_MASK;
const PARTITION_DEFAULT: u32 = 0;

pub fn reboot() -> ! {
    watchdog_reset(PARTITION_DEFAULT)
}

/// 다음 부팅 때 쓸 파티션을 기록하고, 워치독으로 보드 전체를 리셋한다.
fn watchdog_reset(partition: u32) -> ! {
    // SAFETY: PM 레지스터는 BCM2711의 유효한 MMIO 주소이다.
    unsafe {
        let rsts = mmio::read(PM_RSTS) & PM_VALUE_MASK & !PM_RSTS_PARTITION_MASK;
        mmio::write(PM_RSTS, PM_PASSWORD | rsts | partition);

        // 워치독을 짧게 걸고 전체 리셋을 요청한다.
        mmio::write(PM_WDOG, PM_PASSWORD | 10);
        let rstc = mmio::read(PM_RSTC) & PM_VALUE_MASK & PM_RSTC_WRCFG_CLR;
        mmio::write(PM_RSTC, PM_PASSWORD | rstc | PM_RSTC_WRCFG_FULL_RESET);
    }
    cpu::wait_forever()
}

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
    use super::{PARTITION_HALT, watchdog_reset};
    use crate::arch::cpu;

    pub fn power_off() -> ! {
        watchdog_reset(PARTITION_HALT)
    }

    pub fn halt_on_error() -> ! {
        cpu::wait_forever()
    }
}

pub use imp::{halt_on_error, power_off};
