//! 분할 전송(split transaction)의 진행 순서.
//!
//! 고속 허브에 연결된 느린(full/low-speed) 장치와는 직접 통신할 수 없다. 대신 허브에
//! "이 패킷을 전해 달라"고 맡기고(시작 분할), 나중에 "결과가 나왔나?"라고 묻는다(완료 분할).
//! 덕분에 느린 장치가 응답하는 동안에도 고속 버스를 다른 용도로 쓸 수 있다.
//!
//! 하드웨어에 접근하지 않는 순수한 판단 로직만 둔다.

use super::interrupts::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// 허브에 패킷을 맡긴다.
    Start,
    /// 허브에 결과를 묻는다.
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// 이 단계를 실행한다.
    Run(Phase),
    /// 통신 오류가 났다. 횟수 제한 안에서 이 단계를 다시 실행한다.
    RetryAfterError(Phase),
    /// 패킷 하나가 끝났다.
    Done,
    /// 장치가 요청을 거부했다.
    Stall,
    /// 다시 시도해도 소용없는 오류이다.
    Fail,
}

/// `phase`를 실행하고 채널이 멈췄을 때, 상태 비트를 보고 다음에 할 일을 정한다.
pub fn next_step(phase: Phase, interrupts: u32) -> Step {
    let has = |flags| interrupts & flags != 0;

    if phase == Phase::Complete && has(COMPLETE) {
        return Step::Done;
    }
    if has(STALL) {
        return Step::Stall;
    }
    if has(TRANSACTION_ERROR | DATA_TOGGLE_ERROR) {
        // 완료 분할에서 처음으로 돌아가면 이미 처리된 패킷이 다시 전달될 수 있다.
        return Step::RetryAfterError(phase);
    }
    if has(FATAL) {
        return Step::Fail;
    }
    match phase {
        // 허브가 패킷을 받았다.
        Phase::Start if has(ACK | COMPLETE) => Step::Run(Phase::Complete),
        // NAK: 허브가 바쁘다.
        Phase::Start => Step::Run(Phase::Start),
        // NAK: 장치가 아직 준비되지 않았다. 처음부터 다시 맡긴다.
        Phase::Complete if has(NAK) => Step::Run(Phase::Start),
        // NYET: 허브가 아직 결과를 받지 못했다.
        Phase::Complete => Step::Run(Phase::Complete),
    }
}
