//! 숫자 맞히기 게임. 키보드 입력을 받는다.

#![no_std]
#![no_main]

use user::println;

user::entry!(main);

fn main(_: &str) {
    // 실행한 시각을 난수 대신 쓴다.
    let secret = user::uptime().as_micros() as u32 % 100 + 1;
    println!("guess a number from 1 to 100 (q to quit)");
    let mut buffer = [0; 16];
    for tries in 1.. {
        let Some(line) = user::read_line(&mut buffer) else {
            println!("no input: run me without `&`");
            return;
        };
        match line.trim().parse::<u32>() {
            Ok(n) if n < secret => println!("higher"),
            Ok(n) if n > secret => println!("lower"),
            Ok(_) => {
                println!("correct! {tries} tries");
                return;
            }
            Err(_) if line.trim() == "q" => {
                println!("it was {secret}");
                return;
            }
            Err(_) => println!("not a number"),
        }
    }
}
