//! 명령 셸: 한 줄을 읽고, 같은 이름의 명령을 찾아 실행한다.

mod demo;
mod files;
mod input;
mod line_editor;
mod programs;

use crate::arch::{exceptions, timer};
use crate::bsp::{memory_map, power};
use crate::drivers::{uart_pl011::Pl011, usb::keyboard::Keyboard};
use crate::{heap, interrupts, storage, task};
use alloc::{collections::VecDeque, string::String};
use input::{Input, POLL_INTERVAL};
use line_editor::LineEditor;

const PROMPT: &str = "> ";
const MAX_HISTORY: usize = 16;

/// 명령이 사용할 수 있는 장치들.
struct Shell {
    input: Input,
    /// 최근에 입력한 줄. 오래된 것부터 들어 있다.
    history: VecDeque<String>,
}

struct Command {
    name: &'static str,
    description: &'static str,
    /// 두 번째 인자는 명령 뒤에 입력한 나머지이다.
    run: fn(&mut Shell, &str),
}

static COMMANDS: [Command; 17] = [
    Command {
        name: "help",
        description: "show this list",
        run: help,
    },
    Command {
        name: "uptime",
        description: "show time since power on",
        run: uptime,
    },
    Command {
        name: "history",
        description: "show recent commands",
        run: history,
    },
    Command {
        name: "memory",
        description: "show the memory map and heap usage",
        run: memory,
    },
    Command {
        name: "ls",
        description: "list files on the SD card",
        run: |_, path| files::ls(path),
    },
    Command {
        name: "cat",
        description: "show a text file",
        run: |_, path| files::cat(path),
    },
    Command {
        name: "write",
        description: "write a line of text to a file",
        run: |_, line| files::write(line),
    },
    Command {
        name: "rm",
        description: "remove a file",
        run: |_, path| files::rm(path),
    },
    Command {
        name: "run",
        description: "run a program from the SD card",
        run: programs::run,
    },
    Command {
        name: "kill",
        description: "stop a program by its task id",
        run: |_, argument| programs::kill(argument),
    },
    Command {
        name: "tasks",
        description: "show running tasks",
        run: tasks,
    },
    Command {
        name: "work",
        description: "start a task that keeps a core busy",
        run: |_, _| demo::work(),
    },
    Command {
        name: "primes",
        description: "compare 1, 2 and 4 cores on the same job",
        run: |_, _| demo::primes(),
    },
    Command {
        name: "keytest",
        description: "show what you type on the USB keyboard",
        run: keytest,
    },
    Command {
        name: "crash",
        description: "cause a CPU exception on purpose",
        run: crash,
    },
    Command {
        name: "reboot",
        description: "restart the system",
        run: reboot,
    },
    Command {
        name: "shutdown",
        description: "power off the system",
        run: shutdown,
    },
];

pub fn run(keyboard: Option<Keyboard>) -> ! {
    let mut shell = Shell {
        input: Input::new(keyboard),
        history: VecDeque::new(),
    };
    println!("type `help` for a list of commands");
    let mut editor = LineEditor::new();
    loop {
        print!("{PROMPT}");
        let line = editor.read_line(&mut shell.input).trim();
        shell.execute(line);
    }
}

impl Shell {
    fn execute(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }
        self.remember(line);
        let (name, argument) = line.split_once(' ').unwrap_or((line, ""));
        match COMMANDS.iter().find(|c| c.name == name) {
            Some(command) => (command.run)(self, argument.trim()),
            None => println!("unknown command: {line} (try `help`)"),
        }
    }

    fn remember(&mut self, line: &str) {
        if self.history.len() == MAX_HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(String::from(line));
    }
}

fn help(_: &mut Shell, _: &str) {
    for command in &COMMANDS {
        println!("  {:<10}{}", command.name, command.description);
    }
}

fn uptime(_: &mut Shell, _: &str) {
    let up = timer::uptime();
    println!(
        "{}.{:03}s, {} timer interrupts",
        up.as_secs(),
        up.subsec_millis(),
        interrupts::ticks()
    );
}

fn history(shell: &mut Shell, _: &str) {
    for line in &shell.history {
        println!("  {line}");
    }
}

fn memory(_: &mut Shell, _: &str) {
    let regions = memory_map::regions();
    // 내용이 없는 영역(예: 초깃값이 있는 변수가 하나도 없을 때의 data)은 뺀다.
    for region in regions.iter().filter(|r| r.start < r.end) {
        println!(
            "  {:#011x} - {:#011x}  {:<18}{}",
            region.start,
            region.end - 1,
            region.name,
            region.kind.description()
        );
    }
    let heap = heap::usage();
    println!("heap: {} of {} bytes used", heap.used, heap.total);
}

fn tasks(_: &mut Shell, _: &str) {
    println!("  id  name     mode    cpu time  state");
    for task in task::list() {
        print!(
            "  {:<4}{:<9}{:<6}{:>6}.{:03}s  ",
            task.id,
            task.name,
            if task.is_user { "user" } else { "kernel" },
            task.cpu_time.as_secs(),
            task.cpu_time.subsec_millis()
        );
        match task.state {
            task::State::Running { core } => println!("running on core {core}"),
            task::State::Ready => println!("ready"),
            task::State::Sleeping => println!("sleeping"),
        }
    }
}

/// USB 키보드로 입력한 글자를 그대로 보여 준다. 통신 오류도 모두 출력하므로 점검에 쓴다.
/// 키보드가 동작하지 않아도 빠져나올 수 있도록 시리얼 입력으로도 끝낸다.
fn keytest(shell: &mut Shell, _: &str) {
    const ESCAPE: u8 = 0x1b;
    let Some(keyboard) = &mut shell.input.keyboard else {
        println!("no USB keyboard");
        return;
    };
    println!("type on the USB keyboard (Esc, or any serial input, to quit)");
    while Pl011::read_byte().is_none() {
        match keyboard.keyboard.poll() {
            Ok(Some(ESCAPE)) => break,
            Ok(Some(b'\r')) => println!(),
            Ok(Some(0x08)) => print!("\x08 \x08"),
            Ok(Some(byte @ b' '..=b'~')) => print!("{}", char::from(byte)),
            // 나머지 제어 문자는 ^C처럼 표시한다.
            Ok(Some(byte)) => print!("^{}", char::from(byte ^ 0x40)),
            Ok(None) => task::sleep(POLL_INTERVAL),
            Err(e) => println!("keyboard error: {e}"),
        }
    }
    println!();
}

fn crash(_: &mut Shell, _: &str) {
    exceptions::trigger();
    println!("no exception was raised");
}

fn reboot(_: &mut Shell, _: &str) {
    println!("rebooting...");
    // 카드에 쓰는 도중에 멈추지 않도록, 카드를 다루는 태스크에서 실행한다.
    storage::call(|_| {
        Pl011::flush();
        power::reboot()
    })
}

fn shutdown(_: &mut Shell, _: &str) {
    println!("bye!");
    storage::call(|_| {
        Pl011::flush();
        power::power_off()
    })
}
