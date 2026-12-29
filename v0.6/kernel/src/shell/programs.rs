//! 사용자 프로그램을 실행하고 끝내는 명령들.

use super::Shell;
use super::input::POLL_INTERVAL;
use crate::process::{self, Outcome, PROGRAMS};
use crate::task;

/// `run <이름> [인자] [&]`. 끝에 `&`를 붙이면 끝나기를 기다리지 않는다.
pub fn run(shell: &mut Shell, line: &str) {
    let (line, background) = match line.strip_suffix('&') {
        Some(rest) => (rest.trim_end(), true),
        None => (line, false),
    };
    let (name, argument) = line.split_once(' ').unwrap_or((line, ""));
    let Some(program) = PROGRAMS.iter().find(|p| p.name == name) else {
        println!("usage: run <program> [argument] [&]");
        for program in &PROGRAMS {
            println!("  {:<10}{}", program.name, program.description);
        }
        return;
    };
    let process = match process::start(program, argument.trim()) {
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

    let outcome = loop {
        if let Some(outcome) = process.outcome() {
            break outcome;
        }
        if shell.input.is_interrupted() {
            println!("^C");
            task::kill(process.id);
        }
        task::sleep(POLL_INTERVAL);
    };
    match outcome {
        Outcome::Exited(0) => {}
        Outcome::Exited(code) => println!("{name} exited with code {code}"),
        // 이유는 이미 출력했다.
        Outcome::Faulted => {}
        Outcome::Killed => println!("{name} was stopped"),
    }
}

pub fn kill(argument: &str) {
    match argument.parse() {
        Ok(id) if task::kill(id) => println!("stopped task {id}"),
        Ok(id) => println!("task {id} is not a running program"),
        Err(_) => println!("usage: kill <task id> (see `tasks`)"),
    }
}
