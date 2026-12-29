//! 여러 곳에서 함께 쓰는 값을 지키는 락.

use crate::arch::{cpu, timer};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;

/// 한 번에 한 곳에서만 값을 쓰게 한다.
///
/// 잡고 있는 동안 인터럽트를 막는다. 그러지 않으면 끼어든 처리기가 같은 락을 기다릴 때,
/// 락을 놓아야 할 코드가 실행되지 못해 영원히 멈춘다.
pub struct Lock<T> {
    locked: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: 락을 잡은 곳에서만 값에 접근한다.
unsafe impl<T: Send> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        cpu::without_interrupts(|| {
            // 이전 값이 false일 때만 락을 잡은 것이다. MMU를 켠 뒤에만 믿을 수 있는 명령이다.
            while self.locked.swap(true, Ordering::Acquire) {
                core::hint::spin_loop();
            }
            self.run_and_unlock(f)
        })
    }

    /// `timeout` 안에 락을 잡지 못하면 포기한다. 락을 잡은 코드에서 오류가 났을 수도 있는
    /// 오류 메시지 출력에 쓴다.
    pub fn try_with<R>(&self, timeout: Duration, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        cpu::without_interrupts(|| {
            let locked = || !self.locked.swap(true, Ordering::Acquire);
            timer::wait_until(timeout, locked).then(|| self.run_and_unlock(f))
        })
    }

    /// 락을 잡은 상태에서만 부른다.
    fn run_and_unlock<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        // SAFETY: 락을 잡았으므로 가변 참조는 하나뿐이다.
        let result = f(unsafe { &mut *self.value.get() });
        self.locked.store(false, Ordering::Release);
        result
    }
}
