//! SD 카드의 프로그램을 실행하고 끝내는 명령들.

use super::input::POLL_INTERVAL;
use super::{Shell, files};
use crate::process::{Handle, Outcome, Parent};
use crate::{storage, task};
use alloc::string::String;

/// `run <이름> [인자] [&]`. 끝에 `&`를 붙이면 끝나기를 기다리지 않는다.
pub fn run(shell: &mut Shell, line: &str) {
    let (line, background) = match line.strip_suffix('&') {
        Some(rest) => (rest.trim_end(), true),
        None => (line, false),
    };
    let name = line.split(' ').next().unwrap_or("");
    if name.is_empty() {
        println!("usage: run <program> [argument] [&]");
        files::ls(storage::PROGRAMS);
        return;
    }
    let owned = String::from(line);
    let parent = Parent::Shell {
        interactive: !background,
    };
    let process = match storage::call(move |storage| storage.run(&owned, parent)) {
        Ok(process) => process,
        Err(e) => {
            println!("cannot run {name}: {e}");
            return;
        }
    };
    if background {
        println!("started task {}", process.id);
        return;
    }
    match wait(shell, &process) {
        Outcome::Exited(0) => {}
        Outcome::Exited(code) => println!("{name} exited with code {code}"),
        // 이유는 이미 출력했다.
        Outcome::Faulted => {}
        Outcome::Killed => println!("{name} was stopped"),
    }
}

/// 프로그램이 끝날 때까지 키보드 입력을 전달한다. Ctrl+C이면 프로그램을 끝낸다.
fn wait(shell: &mut Shell, process: &Handle) -> Outcome {
    loop {
        if let Some(outcome) = process.outcome() {
            // 프로그램이 읽지 않은 입력은 셸이 읽는다.
            shell.input.put_back(process.take_input());
            return outcome;
        }
        if shell.input.forward(process) {
            println!("^C");
            task::kill(process.id);
        }
        task::sleep(POLL_INTERVAL);
    }
}

pub fn kill(argument: &str) {
    match argument.parse() {
        Ok(id) if task::kill(id) => println!("stopped task {id}"),
        Ok(id) => println!("task {id} is not a running program"),
        Err(_) => println!("usage: kill <task id> (see `tasks`)"),
    }
}
