//! SD 카드의 파일을 보는 명령들.

use super::Shell;
use crate::drivers::sd::SdCard;
use crate::fs::fat32::Volume;

const MAX_TEXT_SIZE: usize = 64 * 1024;

pub fn ls(shell: &mut Shell, path: &str) {
    let Some(volume) = volume(shell) else {
        return;
    };
    match volume.list(path) {
        Ok(entries) => {
            for entry in entries {
                if entry.is_directory {
                    println!("  {:>10}  {}/", "", entry.name);
                } else {
                    println!("  {:>10}  {}", entry.size, entry.name);
                }
            }
        }
        Err(e) => println!("cannot list {path}: {e}"),
    }
}

pub fn cat(shell: &mut Shell, path: &str) {
    if path.is_empty() {
        println!("usage: cat <file>");
        return;
    }
    let Some(volume) = volume(shell) else {
        return;
    };
    match volume.read(path, MAX_TEXT_SIZE) {
        Ok(content) => match core::str::from_utf8(&content) {
            // 한 번에 출력하면 그동안 인터럽트가 꺼져 있으므로 한 줄씩 출력한다.
            Ok(text) => text.lines().for_each(|line| println!("{line}")),
            Err(_) => println!("{path} is not a text file"),
        },
        Err(e) => println!("cannot read {path}: {e}"),
    }
}

/// 카드를 쓸 수 없으면 알리고 `None`.
pub fn volume(shell: &mut Shell) -> Option<&mut Volume<SdCard>> {
    if shell.volume.is_none() {
        println!("the SD card is not available (see the boot messages)");
    }
    shell.volume.as_mut()
}
