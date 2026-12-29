//! 전역 변수를 1씩 늘린다. 두 개를 함께 실행하면 주소는 같지만 값은 섞이지 않는다.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;
use user::println;

user::entry!(main);

static COUNT: AtomicU32 = AtomicU32::new(0);

fn main(_: &str) {
    for _ in 0..5 {
        let count = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
        println!("task {}: count at {:p} = {count}", user::task_id(), &COUNT);
        user::sleep(Duration::from_millis(500));
    }
}
