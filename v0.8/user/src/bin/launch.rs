//! 다른 프로그램을 실행하는 프로그램. 커널의 셸이 하는 일을 사용자 모드에서 한다.

#![no_std]
#![no_main]

use user::{print, println};

user::entry!(main);

fn main(_: &str) {
    println!("type a program name (q to quit)");
    let mut buffer = [0; 64];
    loop {
        print!("launch> ");
        let line = match user::read_line(&mut buffer) {
            Some(line) => line.trim(),
            None => return,
        };
        match line {
            "" => {}
            "q" => return,
            _ => match user::run(line).and_then(|child| child.wait()) {
                Ok(0) => {}
                Ok(code) => println!("exit code {code}"),
                Err(e) => println!("error: {e:?}"),
            },
        }
    }
}
