//! GIC-400 인터럽트 컨트롤러.
//!
//! 여러 장치의 인터럽트를 모아 CPU에 전달한다. 두 부분으로 되어 있다.
//! - 분배기(GICD): 인터럽트마다 켜고 끄기, 우선순위
//! - CPU 인터페이스(GICC): 지금 온 인터럽트의 번호를 알려 주고, 처리가 끝났다는 보고를 받음
//!
//! 펌웨어가 모든 인터럽트를 "비보안 그룹"에 넣어 두므로 EL1에서 바로 쓸 수 있다.

use super::mmio;
use crate::bsp::memory_map::{GICC_BASE, GICD_BASE};

const GICD_CTLR: usize = GICD_BASE;
const GICD_TYPER: usize = GICD_BASE + 0x004;
const GICD_ISENABLER: usize = GICD_BASE + 0x100;
const GICD_ICENABLER: usize = GICD_BASE + 0x180;
const GICD_IPRIORITYR: usize = GICD_BASE + 0x400;

const GICC_CTLR: usize = GICC_BASE;
const GICC_PMR: usize = GICC_BASE + 0x004;
const GICC_IAR: usize = GICC_BASE + 0x00c;
const GICC_EOIR: usize = GICC_BASE + 0x010;

const ENABLE: u32 = 1;
/// 이 값보다 우선순위 숫자가 작은 인터럽트만 전달한다. 가장 큰 값이므로 모두 전달한다.
const PRIORITY_MASK_ALL: u32 = 0xff;
const PRIORITY: u32 = 0x80;
const INTERRUPT_ID_MASK: u32 = 0x3ff;
/// 이 번호부터는 실제 인터럽트가 아니라 "처리할 것이 없다"는 뜻이다.
const SPECIAL_ID_START: u32 = 1020;

/// 확인했지만 아직 처리가 끝나지 않은 인터럽트.
pub struct Acknowledged(u32);

impl Acknowledged {
    pub fn id(&self) -> u32 {
        self.0 & INTERRUPT_ID_MASK
    }
}

/// 모든 인터럽트를 끈 상태로 GIC를 켠다.
pub fn init() {
    // SAFETY: GIC 레지스터는 유효한 MMIO 주소이다.
    unsafe {
        mmio::write(GICD_CTLR, 0);
        // 펌웨어가 켜 둔 인터럽트가 있을 수 있다. 레지스터 하나가 32개를 맡는다.
        let registers = (mmio::read(GICD_TYPER) & 0x1f) as usize + 1;
        for i in 0..registers {
            mmio::write(GICD_ICENABLER + 4 * i, u32::MAX);
        }
        mmio::write(GICD_CTLR, ENABLE);
        mmio::write(GICC_PMR, PRIORITY_MASK_ALL);
        mmio::write(GICC_CTLR, ENABLE);
    }
}

/// `id`번 인터럽트를 켠다.
pub fn enable(id: u32) {
    let index = id as usize;
    let shift = 8 * (id % 4);
    // SAFETY: GIC 레지스터는 유효한 MMIO 주소이다.
    unsafe {
        let register = GICD_IPRIORITYR + index / 4 * 4;
        let others = mmio::read(register) & !(0xff << shift);
        mmio::write(register, others | PRIORITY << shift);
        // 1을 쓴 비트만 켜지고 0을 쓴 비트는 그대로이다.
        mmio::write(GICD_ISENABLER + index / 32 * 4, 1 << (id % 32));
    }
}

/// 지금 온 인터럽트를 확인한다. 없으면 `None`.
pub fn acknowledge() -> Option<Acknowledged> {
    // SAFETY: GIC 레지스터는 유효한 MMIO 주소이다. 읽으면 "처리 중"으로 바뀐다.
    let value = unsafe { mmio::read(GICC_IAR) };
    (value & INTERRUPT_ID_MASK < SPECIAL_ID_START).then_some(Acknowledged(value))
}

/// 처리가 끝났다고 알린다. 그래야 같은 인터럽트가 다시 올 수 있다.
pub fn finish(interrupt: Acknowledged) {
    // SAFETY: GIC 레지스터는 유효한 MMIO 주소이고, acknowledge()에서 받은 값을 돌려준다.
    unsafe { mmio::write(GICC_EOIR, interrupt.0) };
}
