//! 채널 상태 레지스터(HCINT)의 비트. 채널이 왜 멈췄는지 알려 준다.

pub const COMPLETE: u32 = 1 << 0;
pub const HALTED: u32 = 1 << 1;
const DMA_ERROR: u32 = 1 << 2;
pub const STALL: u32 = 1 << 3;
/// 장치(또는 허브)가 아직 준비되지 않았다.
pub const NAK: u32 = 1 << 4;
pub const ACK: u32 = 1 << 5;
// 비트 6은 NYET: 분할 전송의 결과가 아직 없다.
/// 응답이 없거나 깨졌다.
pub const TRANSACTION_ERROR: u32 = 1 << 7;
/// 장치가 약속보다 많이 보냈다.
const BABBLE: u32 = 1 << 8;
const FRAME_OVERRUN: u32 = 1 << 9;
pub const DATA_TOGGLE_ERROR: u32 = 1 << 10;

/// 다시 시도해도 소용없는 오류
pub const FATAL: u32 = DMA_ERROR | BABBLE | FRAME_OVERRUN;
pub const ALL: u32 = 0x3fff;

/// 인터럽트 전송을 한 번 실행한 결과.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Poll {
    Data,
    /// 새 데이터가 없다. 다음 주기에 다시 묻는다.
    NoData,
    /// 분할 전송의 결과가 아직 없다.
    NotYet,
    Stall,
    Error,
}

pub fn classify_poll(interrupts: u32) -> Poll {
    let has = |flags| interrupts & flags != 0;
    if has(COMPLETE) {
        Poll::Data
    } else if has(STALL) {
        Poll::Stall
    } else if has(TRANSACTION_ERROR | DMA_ERROR | BABBLE) {
        Poll::Error
    } else if has(NAK | FRAME_OVERRUN | DATA_TOGGLE_ERROR) {
        // FRAME_OVERRUN: 정해진 프레임을 놓쳤다.
        // DATA_TOGGLE_ERROR: 이미 받은 데이터가 다시 왔으므로 버린다.
        Poll::NoData
    } else {
        Poll::NotYet
    }
}
