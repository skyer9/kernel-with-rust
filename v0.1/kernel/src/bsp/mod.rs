//! 보드 지원 패키지(BSP): Raspberry Pi 4 모델 B 고유의 주소와 기능.

mod raspberrypi;

pub use raspberrypi::{memory_map, power};
