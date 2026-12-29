//! 한 줄 입력기. 키 입력을 모아 한 줄을 완성하고, 입력한 글자를 화면에 되돌려 보여 준다.

use super::input::InputDevice;

/// 프롬프트까지 합쳐도 80칸 터미널에서 줄이 넘어가지 않는 길이.
/// 덕분에 백스페이스가 윗줄로 넘어가는 경우를 처리하지 않아도 된다.
const MAX_LINE: usize = 72;

const CTRL_C: u8 = 0x03;
const BACKSPACE: u8 = 0x08;
const ESCAPE: u8 = 0x1b;
const DELETE: u8 = 0x7f; // 많은 터미널이 백스페이스 키를 이 값으로 보낸다

/// 방향키처럼 여러 바이트로 오는 키(ESC [ ... 문자)를 건너뛰기 위한 상태.
#[derive(Clone, Copy, PartialEq)]
enum EscapeState {
    None,
    Started,
    InSequence,
}

pub struct LineEditor {
    buffer: [u8; MAX_LINE],
    len: usize,
    escape: EscapeState,
    /// 직전 바이트가 '\r'이었는지. "\r\n"을 Enter 한 번으로 처리하는 데 쓴다.
    after_cr: bool,
}

impl LineEditor {
    pub fn new() -> Self {
        Self {
            buffer: [0; MAX_LINE],
            len: 0,
            escape: EscapeState::None,
            after_cr: false,
        }
    }

    /// Enter를 누를 때까지 기다렸다가 입력된 줄을 돌려준다.
    pub fn read_line(&mut self, input: &mut impl InputDevice) -> &str {
        self.len = 0;
        loop {
            let byte = input.read_byte();
            if self.handle(byte) {
                break;
            }
        }
        println!();
        // 버퍼에는 출력 가능한 ASCII만 들어가므로 변환은 실패하지 않는다.
        core::str::from_utf8(&self.buffer[..self.len]).unwrap_or("")
    }

    /// 바이트 하나를 처리한다. 줄이 완성되면 `true`.
    fn handle(&mut self, byte: u8) -> bool {
        let after_cr = core::mem::replace(&mut self.after_cr, byte == b'\r');
        if self.skip_escape(byte) {
            return false;
        }
        match byte {
            b'\n' if after_cr => {}
            b'\r' | b'\n' => return true,
            BACKSPACE | DELETE => {
                if self.len > 0 {
                    self.len -= 1;
                    // 커서를 왼쪽으로 옮기고, 공백으로 지운 뒤, 다시 왼쪽으로 옮긴다.
                    print!("\x08 \x08");
                }
            }
            CTRL_C => {
                // 입력하던 줄을 버린다.
                print!("^C");
                self.len = 0;
                return true;
            }
            b' '..=b'~' if self.len < MAX_LINE => {
                self.buffer[self.len] = byte;
                self.len += 1;
                print!("{}", char::from(byte));
            }
            _ => {} // 줄이 가득 찼거나, 제어 문자이거나, ASCII가 아니면 무시한다.
        }
        false
    }

    /// 이스케이프 시퀀스에 속한 바이트이면 `true`.
    fn skip_escape(&mut self, byte: u8) -> bool {
        let (next, skip) = match (self.escape, byte) {
            (_, ESCAPE) => (EscapeState::Started, true),
            (EscapeState::Started, b'[' | b'O') => (EscapeState::InSequence, true),
            // 숫자와 구분자가 이어지다가 문자 하나로 끝난다.
            (EscapeState::InSequence, b' '..=b'?') => (EscapeState::InSequence, true),
            (EscapeState::InSequence, b'@'..=b'~') => (EscapeState::None, true),
            // ESC만 눌렀거나 잘못된 시퀀스이면 이 바이트는 평소대로 처리한다.
            _ => (EscapeState::None, false),
        };
        self.escape = next;
        skip
    }
}
