//! 메모장. `run note <내용>`은 한 줄을 추가하고, `run note`는 모두 보여 준다.

#![no_std]
#![no_main]

use user::{Error, File, print, println};

user::entry!(main);

const PATH: &str = "data/notes.txt";

fn main(text: &str) {
    if let Err(e) = run(text) {
        println!("error: {e:?}");
        user::exit(1);
    }
}

fn run(text: &str) -> Result<(), Error> {
    let mut buffer = [0; 8192];
    let old = match File::open(PATH) {
        Ok(mut file) => file.read_all(&mut buffer)?,
        // 처음 실행하면 파일이 없다.
        Err(Error::NotFound) => &[],
        Err(e) => return Err(e),
    };
    if text.is_empty() {
        print!(
            "{}",
            core::str::from_utf8(old).unwrap_or("not a text file\n")
        );
        return Ok(());
    }
    // 파일은 통째로 바꾸므로 옛 내용부터 다시 쓴다.
    let mut file = File::create(PATH)?;
    file.write_all(old)?;
    file.write_all(text.as_bytes())?;
    file.write_all(b"\n")?;
    file.close()
}
