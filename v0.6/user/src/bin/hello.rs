//! 가장 간단한 프로그램.

#![no_std]
#![no_main]

use user::println;

user::entry!(main);

fn main(argument: &str) {
    let name = if argument.is_empty() {
        "world"
    } else {
        argument
    };
    println!("hello, {name}! I am task {}", user::task_id());
    println!("system uptime: {} ms", user::uptime().as_millis());
}
