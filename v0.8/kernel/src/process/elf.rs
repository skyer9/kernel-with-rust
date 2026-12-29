//! ELF 실행 파일을 주소 공간에 올린다.
//!
//! ELF 파일의 앞에는 "파일의 이 부분을 이 주소에, 이 권한으로 올려라"라는 목록
//! (프로그램 헤더)이 있다. 커널은 그대로 따라 하면 된다. 파일의 내용은 믿지 않고 모두 검사한다.

use crate::arch::address_space::{Access, AddressSpace};
use crate::arch::mmu::PAGE_SIZE;

pub enum Error {
    /// AArch64 실행 파일이 아니다.
    NotExecutable,
    /// 파일이 중간에 끊겼다.
    Truncated,
    /// 주소나 권한이 허용되지 않는다.
    BadSegment,
}

const MAGIC: [u8; 4] = *b"\x7fELF";
const CLASS_64: u8 = 2;
const LITTLE_ENDIAN: u8 = 1;
const TYPE_EXECUTABLE: u16 = 2;
const MACHINE_AARCH64: u16 = 183;

const SEGMENT_LOAD: u32 = 1;
const FLAG_EXECUTE: u32 = 1 << 0;
const FLAG_WRITE: u32 = 1 << 1;

/// 모든 조각을 올리고, 실행을 시작할 주소를 돌려준다.
pub fn load(file: &[u8], space: &mut AddressSpace) -> Result<usize, Error> {
    if read::<4>(file, 0)? != MAGIC
        || read(file, 4)? != [CLASS_64, LITTLE_ENDIAN]
        || read_u16(file, 16)? != TYPE_EXECUTABLE
        || read_u16(file, 18)? != MACHINE_AARCH64
    {
        return Err(Error::NotExecutable);
    }
    let entry = read_usize(file, 24)?;
    let headers = read_usize(file, 32)?;
    let header_size = usize::from(read_u16(file, 54)?);
    let header_count = usize::from(read_u16(file, 56)?);
    for i in 0..header_count {
        let start = headers
            .checked_add(i * header_size)
            .ok_or(Error::Truncated)?;
        let header = file.get(start..).ok_or(Error::Truncated)?;
        if read_u32(header, 0)? == SEGMENT_LOAD {
            load_segment(file, header, space)?;
        }
    }
    Ok(entry)
}

fn load_segment(file: &[u8], header: &[u8], space: &mut AddressSpace) -> Result<(), Error> {
    let flags = read_u32(header, 4)?;
    let offset = read_usize(header, 8)?;
    let address = read_usize(header, 16)?;
    let file_size = read_usize(header, 32)?;
    // 파일보다 메모리가 크면 나머지는 0으로 채운다. (.bss)
    let memory_size = read_usize(header, 40)?;

    let access = match (flags & FLAG_WRITE != 0, flags & FLAG_EXECUTE != 0) {
        (false, true) => Access::Execute,
        (false, false) => Access::Read,
        (true, false) => Access::Write,
        // 쓸 수 있는 코드는 허용하지 않는다.
        (true, true) => return Err(Error::BadSegment),
    };
    let end = offset.checked_add(file_size).ok_or(Error::Truncated)?;
    let content = file.get(offset..end).ok_or(Error::Truncated)?;
    if file_size > memory_size {
        return Err(Error::BadSegment);
    }

    for start in (0..memory_size).step_by(PAGE_SIZE) {
        let rest = content.get(start..).unwrap_or(&[]);
        let data = &rest[..rest.len().min(PAGE_SIZE)];
        let page = address.checked_add(start).ok_or(Error::BadSegment)?;
        space
            .map(page, access, data)
            .map_err(|_| Error::BadSegment)?;
    }
    Ok(())
}

fn read<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N], Error> {
    data.get(offset..)
        .and_then(|rest| rest.first_chunk())
        .copied()
        .ok_or(Error::Truncated)
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, Error> {
    read(data, offset).map(u16::from_le_bytes)
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, Error> {
    read(data, offset).map(u32::from_le_bytes)
}

fn read_usize(data: &[u8], offset: usize) -> Result<usize, Error> {
    read(data, offset).map(usize::from_le_bytes)
}
