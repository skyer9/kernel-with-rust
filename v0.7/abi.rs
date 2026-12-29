//! 커널과 프로그램이 함께 쓰는 약속(ABI). 양쪽이 이 파일을 그대로 포함한다.
//!
//! 프로그램은 x8에 번호, x0과 x1에 값을 넣고 `svc #0`을 실행한다. 결과는 x0으로 받는다.
//! 음수이면 오류이다.

#[derive(Clone, Copy)]
pub enum Syscall {
    /// x0: 종료 코드. 돌아오지 않는다.
    Exit = 0,
    /// x0: 문자열의 주소, x1: 길이. 결과는 출력한 바이트 수이고, 길이보다 짧을 수 있다.
    Write = 1,
    /// x0: 쉴 시간(나노초)
    Sleep = 2,
    Yield = 3,
    /// 결과: 이 태스크의 번호
    TaskId = 4,
    /// 결과: 부팅 후 흐른 시간(나노초)
    Uptime = 5,
    /// x0: 버퍼의 주소, x1: 크기. 입력이 올 때까지 기다린다. 결과는 읽은 바이트 수이고,
    /// 0이면 입력을 받을 수 없는 프로그램이다. (`&`를 붙여 실행)
    Read = 6,
}

pub const ERROR_UNKNOWN_CALL: i64 = -1;
/// 프로그램이 쓸 수 없는 주소를 넘겼다.
pub const ERROR_BAD_ADDRESS: i64 = -2;
pub const ERROR_NOT_TEXT: i64 = -3;

/// `Write` 한 번에 출력하는 최대 바이트 수. 출력하는 동안 그 코어의 인터럽트가 꺼지므로 짧게 둔다.
pub const MAX_WRITE: usize = 128;
