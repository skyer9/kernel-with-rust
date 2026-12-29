use core::fmt;

const MAX_LEN: usize = 15;

/// 태스크의 이름. 힙을 쓰지 않으므로 오류를 처리하는 중에도 안전하게 복사할 수 있다.
#[derive(Clone, Copy)]
pub struct Name {
    bytes: [u8; MAX_LEN],
    len: u8,
}

impl Name {
    /// 길면 앞부분만 쓰고, ASCII가 아닌 글자는 뺀다.
    pub fn new(name: &str) -> Self {
        let mut bytes = [0; MAX_LEN];
        let mut len = 0;
        for (slot, byte) in bytes
            .iter_mut()
            .zip(name.bytes().filter(u8::is_ascii_graphic))
        {
            *slot = byte;
            len += 1;
        }
        Self { bytes, len }
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.pad(core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or(""))
    }
}
