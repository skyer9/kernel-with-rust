//! 멀티코어와 스케줄러를 눈으로 확인하는 명령들.

use crate::arch::timer;
use crate::task;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use core::time::Duration;

const PRIME_LIMIT: u64 = 400_000;
/// 태스크가 한 번에 가져가는 숫자의 개수
const CHUNK: u64 = 1_000;
const WORK_DURATION: Duration = Duration::from_secs(20);

/// 같은 계산을 태스크 1, 2, 4개로 나눠 하고 걸린 시간을 비교한다.
pub fn primes() {
    println!("counting primes below {PRIME_LIMIT}");
    for workers in [1, 2, 4] {
        let start = timer::uptime();
        let Some(count) = count_primes(workers) else {
            println!("too many tasks");
            return;
        };
        let elapsed = timer::uptime() - start;
        println!(
            "  {workers} task(s): {count} primes in {}.{:03}s",
            elapsed.as_secs(),
            elapsed.subsec_millis()
        );
    }
}

/// 태스크들이 함께 쓰는 값.
struct Job {
    /// 아직 아무도 가져가지 않은 첫 숫자
    next: AtomicU64,
    count: AtomicU64,
    running: AtomicUsize,
}

fn count_primes(workers: usize) -> Option<u64> {
    let job = Arc::new(Job {
        next: AtomicU64::new(0),
        count: AtomicU64::new(0),
        running: AtomicUsize::new(workers),
    });
    let mut spawned = 0;
    for _ in 0..workers {
        let job = job.clone();
        if task::spawn("primes", move || job.run()).is_ok() {
            spawned += 1;
        }
    }
    // 만들지 못한 태스크는 기다리지 않는다.
    job.running.fetch_sub(workers - spawned, Ordering::Relaxed);
    while job.running.load(Ordering::Acquire) > 0 {
        task::sleep(Duration::from_millis(1));
    }
    (spawned == workers).then(|| job.count.load(Ordering::Relaxed))
}

impl Job {
    fn run(&self) {
        loop {
            // 두 태스크가 같은 구간을 가져가지 않도록 읽기와 더하기를 한 번에 한다.
            let start = self.next.fetch_add(CHUNK, Ordering::Relaxed);
            if start >= PRIME_LIMIT {
                break;
            }
            let end = (start + CHUNK).min(PRIME_LIMIT);
            let count = (start..end).filter(|&n| is_prime(n)).count();
            self.count.fetch_add(count as u64, Ordering::Relaxed);
        }
        self.running.fetch_sub(1, Ordering::Release);
    }
}

fn is_prime(n: u64) -> bool {
    n >= 2
        && (2..)
            .take_while(|d| d * d <= n)
            .all(|d| !n.is_multiple_of(d))
}

/// 한동안 코어를 쉬지 않고 쓰는 태스크를 하나 만든다.
pub fn work() {
    let end = timer::uptime() + WORK_DURATION;
    let busy = move || {
        while timer::uptime() < end {
            core::hint::spin_loop();
        }
    };
    match task::spawn("worker", busy) {
        Ok(()) => println!(
            "started a worker for {}s (see `tasks`)",
            WORK_DURATION.as_secs()
        ),
        Err(task::TooManyTasks) => println!("too many tasks"),
    }
}
