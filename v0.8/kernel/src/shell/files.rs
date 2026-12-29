//! SD 카드의 파일을 다루는 명령들.

use crate::storage;
use alloc::string::String;

const MAX_TEXT_SIZE: usize = 64 * 1024;

pub fn ls(path: &str) {
    let owned = String::from(path);
    match storage::call(move |storage| storage.list(&owned)) {
        Ok(entries) => {
            for entry in entries {
                if entry.is_directory {
                    println!("  {:>10}  {}/", "", entry.name);
                } else {
                    println!("  {:>10}  {}", entry.size, entry.name);
                }
            }
        }
        Err(e) => println!("cannot list files: {e}"),
    }
}

pub fn cat(path: &str) {
    if path.is_empty() {
        println!("usage: cat <file>");
        return;
    }
    let owned = String::from(path);
    match storage::call(move |storage| storage.read(&owned, MAX_TEXT_SIZE)) {
        Ok(content) => match core::str::from_utf8(&content) {
            // 한 번에 출력하면 그동안 인터럽트가 꺼져 있으므로 한 줄씩 출력한다.
            Ok(text) => text.lines().for_each(|line| println!("{line}")),
            Err(_) => println!("{path} is not a text file"),
        },
        Err(e) => println!("cannot read {path}: {e}"),
    }
}

/// `write <파일> <내용>`. 이미 있는 파일이면 내용을 모두 바꾼다.
pub fn write(line: &str) {
    let Some((path, text)) = line.split_once(' ') else {
        println!("usage: write <file> <text>");
        return;
    };
    let owned = String::from(path);
    let mut content = String::from(text.trim_start());
    content.push('\n');
    if let Err(e) = storage::call(move |storage| storage.write(&owned, content.as_bytes())) {
        println!("cannot write {path}: {e}");
    }
}

pub fn rm(path: &str) {
    if path.is_empty() {
        println!("usage: rm <file>");
        return;
    }
    let owned = String::from(path);
    if let Err(e) = storage::call(move |storage| storage.remove(&owned)) {
        println!("cannot remove {path}: {e}");
    }
}
