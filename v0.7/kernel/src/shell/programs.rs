//! SD 카드의 프로그램을 실행하고 끝내는 명령들.

use super::input::POLL_INTERVAL;
use super::{Shell, files};
use crate::process::{self, Handle, Outcome};
use crate::task;
use alloc::format;

/// 프로그램이 들어 있는 폴더.
const DIRECTORY: &str = "programs";
/// 프로그램의 주소 공간(2MB)보다 조금 넉넉한 크기
const MAX_FILE_SIZE: usize = 4 << 20;

/// `run <이름> [인자] [&]`. 끝에 `&`를 붙이면 끝나기를 기다리지 않는다.
pub fn run(shell: &mut Shell, line: &str) {
    let (line, background) = match line.strip_suffix('&') {
        Some(rest) => (rest.trim_end(), true),
        None => (line, false),
    };
    let (name, argument) = line.split_once(' ').unwrap_or((line, ""));
    if name.is_empty() {
        println!("usage: run <program> [argument] [&]");
        files::ls(shell, DIRECTORY);
        return;
    }
    let Some(volume) = files::volume(shell) else {
        return;
    };
    let file = match volume.read(&format!("{DIRECTORY}/{name}"), MAX_FILE_SIZE) {
        Ok(file) => file,
        Err(e) => {
            println!("cannot read {name}: {e}");
            return;
        }
    };
    let process = match process::start(name, &file, argument.trim(), !background) {
        Ok(process) => process,
        Err(e) => {
            println!("cannot run {name}: {e}");
            return;
        }
    };
    // 필요한 내용은 프로그램의 메모리로 복사했다.
    drop(file);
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
