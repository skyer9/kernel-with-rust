//! 파일 시스템.

pub mod fat32;

pub const SECTOR_SIZE: usize = 512;
pub type Sector = [u8; SECTOR_SIZE];

/// 512바이트 단위(섹터)로 읽고 쓰는 저장 장치.
pub trait BlockDevice {
    type Error;

    fn read(&mut self, sector: u32, buffer: &mut Sector) -> Result<(), Self::Error>;
    fn write(&mut self, sector: u32, data: &Sector) -> Result<(), Self::Error>;
}
