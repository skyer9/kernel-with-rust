//! 명령 셸: 한 줄을 읽고, 같은 이름의 명령을 찾아 실행한다.

mod line_editor;

use crate::arch::timer;
use crate::bsp::power;
use crate::drivers::uart_pl011::Pl011;
use line_editor::LineEditor;

const PROMPT: &str = "> ";

struct Command {
    name: &'static str,
    description: &'static str,
    run: fn(),
}

static COMMANDS: [Command; 4] = [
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

pub fn run() -> ! {
    println!("type `help` for a list of commands");
    let mut editor = LineEditor::new();
    loop {
        print!("{PROMPT}");
        execute(editor.read_line().trim());
    }
}

fn execute(line: &str) {
    if line.is_empty() {
        return;
    }
    match COMMANDS.iter().find(|c| c.name == line) {
        Some(command) => (command.run)(),
        None => println!("unknown command: {line} (try `help`)"),
    }
}

fn help() {
    for command in &COMMANDS {
        println!("  {:<10}{}", command.name, command.description);
    }
}

fn uptime() {
    let up = timer::uptime();
    println!("{}.{:03}s", up.as_secs(), up.subsec_millis());
}

fn reboot() {
    println!("rebooting...");
    Pl011::flush();
    power::reboot()
}

fn shutdown() {
    println!("bye!");
    Pl011::flush();
    power::power_off()
}
