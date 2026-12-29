//! 커널 이미지에 들어 있는 프로그램들. 소스는 v0.6/user/src/bin에 있고, build.rs가 빌드한다.

pub struct Program {
    pub name: &'static str,
    pub description: &'static str,
    /// 실행 파일의 내용
    pub elf: &'static [u8],
}

macro_rules! program {
    ($name:literal, $description:literal) => {
        Program {
            name: $name,
            description: $description,
            elf: include_bytes!(concat!(env!("PROGRAMS"), "/", $name)),
        }
    };
}

pub static PROGRAMS: [Program; 4] = [
    program!("hello", "print a greeting"),
    program!("counter", "count in a private global variable"),
    program!("spin", "loop forever (Ctrl+C to stop)"),
    program!("crash", "do something forbidden"),
];
