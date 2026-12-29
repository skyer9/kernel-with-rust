//! 커널과 프로그램이 함께 쓰는 약속(ABI). 양쪽이 이 파일을 그대로 포함한다.
//!
//! 프로그램은 x8에 번호, x0~x2에 값을 넣고 `svc #0`을 실행한다. 결과는 x0으로 받는다.
//! 음수이면 오류이고, 값은 `Error`의 번호이다.
//!
//! 파일은 번호로 가리킨다. 0은 키보드 입력, 1은 화면 출력, 2부터는 `Open`으로 연 파일이다.

#[derive(Clone, Copy)]
pub enum Syscall {
    /// x0: 종료 코드. 돌아오지 않는다.
    Exit = 0,
    /// x0: 파일 번호, x1: 내용의 주소, x2: 길이. 결과는 쓴 바이트 수이고, 길이보다 짧을 수 있다.
    Write = 1,
    /// x0: 쉴 시간(나노초)
    Sleep = 2,
    Yield = 3,
    /// 결과: 이 태스크의 번호
    TaskId = 4,
    /// 결과: 부팅 후 흐른 시간(나노초)
    Uptime = 5,
    /// x0: 파일 번호, x1: 버퍼의 주소, x2: 크기. 결과는 읽은 바이트 수이다. 0이면 파일의 끝이거나
    /// 입력을 받을 수 없는 프로그램이다. (`&`를 붙여 실행)
    Read = 6,
    /// x0: 경로의 주소, x1: 길이, x2: `OPEN_READ` 또는 `OPEN_WRITE`. 결과는 파일 번호이다.
    Open = 7,
    /// x0: 파일 번호. 쓰기로 연 파일은 이때 카드에 저장된다.
    Close = 8,
    /// x0: 경로의 주소, x1: 길이
    Remove = 9,
    /// x0: "이름 인자"의 주소, x1: 길이. 결과는 새 프로그램의 태스크 번호이다.
    Run = 10,
    /// x0: `Run`의 결과. 끝날 때까지 기다린다. 결과는 종료 코드(부호 없는 32비트)이다.
    Wait = 11,
}

pub const INPUT: u64 = 0;
pub const OUTPUT: u64 = 1;

pub const OPEN_READ: u64 = 0;
/// 새 파일을 만든다. 이미 있으면 내용을 모두 바꾼다.
pub const OPEN_WRITE: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    UnknownCall = -1,
    /// 프로그램이 쓸 수 없는 주소를 넘겼다.
    BadAddress = -2,
    NotText = -3,
    /// 그런 번호의 파일이나 프로그램이 없다.
    BadNumber = -4,
    /// 파일이나 프로그램을 너무 많이 열었다.
    TooMany = -5,
    NotFound = -6,
    NotAllowed = -7,
    TooLarge = -8,
    BadName = -9,
    CardFull = -10,
    /// 카드가 없거나 읽고 쓰지 못했다.
    Card = -11,
    /// 실행할 수 없는 파일이다.
    NotProgram = -12,
    OutOfMemory = -13,
    /// 기다리던 프로그램이 스스로 끝나지 않았다.
    Stopped = -14,
}

/// `Write` 한 번에 출력하는 최대 바이트 수. 출력하는 동안 그 코어의 인터럽트가 꺼지므로 짧게 둔다.
pub const MAX_OUTPUT: usize = 128;
