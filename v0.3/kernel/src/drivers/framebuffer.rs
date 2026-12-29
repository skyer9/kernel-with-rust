//! 프레임버퍼: 화면의 각 픽셀이 메모리의 4바이트에 대응하는 영역.
//! GPU가 이 메모리를 계속 읽어 HDMI로 내보내므로, 값을 쓰면 화면이 바뀐다.

use super::{mailbox, mmio};

const BYTES_PER_PIXEL: usize = 4;

/// 픽셀 값 0x00RRGGBB.
#[derive(Clone, Copy)]
pub struct Color(pub u32);

pub struct Framebuffer {
    base: usize,
    /// 한 줄의 바이트 수. 정렬 때문에 `width * 4`보다 클 수 있다.
    pitch: usize,
    width: usize,
    height: usize,
}

impl Framebuffer {
    /// 펌웨어에 화면을 요청한다. 실제 크기는 요청과 다를 수 있다.
    pub fn new(width: u32, height: u32) -> Result<Self, mailbox::Error> {
        let info = mailbox::allocate_framebuffer(width, height)?;
        Ok(Self {
            base: info.base as usize,
            pitch: info.pitch as usize,
            width: info.width as usize,
            height: info.height as usize,
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn put_pixel(&mut self, x: usize, y: usize, color: Color) {
        assert!(x < self.width && y < self.height);
        // SAFETY: 위에서 범위를 확인했으므로 펌웨어가 할당한 영역 안이다.
        unsafe { mmio::write(self.base + y * self.pitch + x * BYTES_PER_PIXEL, color.0) };
    }

    pub fn clear(&mut self, color: Color) {
        for y in 0..self.height {
            for x in 0..self.width {
                self.put_pixel(x, y, color);
            }
        }
    }
}
