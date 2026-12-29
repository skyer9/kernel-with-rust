//! 시스템 콜 없이 영원히 돈다. 그래도 타이머 인터럽트 덕분에 다른 태스크가 실행된다.

#![no_std]
#![no_main]

user::entry!(main);

fn main(_: &str) {
    loop {
        core::hint::spin_loop();
    }
}
