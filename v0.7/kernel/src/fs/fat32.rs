//! FAT32 파일 시스템 (읽기 전용).
//!
//! ```text
//! [파티션 표] ... [부트 섹터 | 예약 | FAT | FAT 사본 | 데이터(클러스터 2, 3, 4, ...)]
//! ```
//!
//! 파일의 내용은 클러스터 단위로 흩어져 있다. FAT는 "이 클러스터의 다음은 몇 번인가"를 적은
//! 표이다. 폴더도 파일과 같고, 내용이 32바이트짜리 항목의 목록일 뿐이다.
//!
//! 카드의 내용은 망가져 있을 수 있으므로, 번호와 크기를 쓰기 전에 모두 확인한다.

use super::{BlockDevice, SECTOR_SIZE, Sector};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

const PARTITION_TABLE: usize = 446;
const PARTITION_ENTRY_SIZE: usize = 16;
/// FAT32 파티션의 종류 번호 (CHS 방식, LBA 방식)
const PARTITION_FAT32: [u8; 2] = [0x0b, 0x0c];

/// FAT 항목은 32비트이지만 위의 4비트는 쓰지 않는다.
const CLUSTER_MASK: u32 = 0x0fff_ffff;
const CLUSTER_END: u32 = 0x0fff_fff8;
const FIRST_CLUSTER: u32 = 2;

const ENTRY_SIZE: usize = 32;
/// 폴더 하나에 들어갈 수 있는 항목의 수 (FAT 규격)
const MAX_ENTRIES: usize = 65536;
const ENTRY_END: u8 = 0x00;
const ENTRY_DELETED: u8 = 0xe5;
const ATTRIBUTE_VOLUME_LABEL: u8 = 1 << 3;
const ATTRIBUTE_DIRECTORY: u8 = 1 << 4;
const ATTRIBUTE_LONG_NAME: u8 = 0x0f;

#[derive(Debug)]
pub enum Error<E> {
    Device(E),
    /// FAT32 파티션이 없다.
    NotFat32,
    /// 번호나 크기가 맞지 않는다.
    Corrupted,
    NotFound,
    NotAFile,
    NotADirectory,
    TooLarge,
}

impl<E> From<E> for Error<E> {
    fn from(e: E) -> Self {
        Self::Device(e)
    }
}

impl<E: fmt::Display> fmt::Display for Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Device(e) => return e.fmt(f),
            Self::NotFat32 => "no FAT32 partition",
            Self::Corrupted => "the file system is corrupted",
            Self::NotFound => "not found",
            Self::NotAFile => "not a file",
            Self::NotADirectory => "not a directory",
            Self::TooLarge => "the file is too large",
        })
    }
}

/// 파일 또는 폴더.
pub struct Entry {
    pub name: String,
    pub is_directory: bool,
    pub size: u32,
    /// 내용이 시작되는 클러스터. 빈 파일이면 0이다.
    cluster: u32,
}

pub struct Volume<D> {
    device: D,
    fat_start: u32,
    data_start: u32,
    sectors_per_cluster: u32,
    cluster_count: u32,
    root_cluster: u32,
    /// 마지막으로 읽은 FAT 섹터. 이어진 클러스터는 대개 같은 섹터에 있다.
    fat_sector: Option<u32>,
    fat: Sector,
}

impl<D: BlockDevice> Volume<D> {
    /// 카드에서 첫 번째 FAT32 파티션을 찾는다.
    pub fn open(mut device: D) -> Result<Self, Error<D::Error>> {
        let mut sector = [0; SECTOR_SIZE];
        device.read(0, &mut sector)?;
        let mut start = 0;
        // 파티션 표 없이 카드 전체를 FAT32로 쓰는 경우도 있다.
        if !is_fat32(&sector) {
            start = find_partition(&sector).ok_or(Error::NotFat32)?;
            device.read(start, &mut sector)?;
            if !is_fat32(&sector) {
                return Err(Error::NotFat32);
            }
        }

        let sectors_per_cluster = u32::from(sector[13]);
        let reserved = u32::from(read_u16(&sector, 14));
        let fat_count = u32::from(sector[16]);
        let total = read_u32(&sector, 32);
        let fat_size = read_u32(&sector, 36);
        let layout = || {
            let fat_start = start.checked_add(reserved)?;
            let before_data = fat_count.checked_mul(fat_size)?.checked_add(reserved)?;
            let cluster_count = total.checked_sub(before_data)? / sectors_per_cluster;
            // 이 계산이 되면 뒤에서 섹터 번호를 계산할 때도 넘치지 않는다.
            start.checked_add(total)?;
            // FAT 섹터 하나에 항목이 128개 들어간다.
            let fat_capacity = u64::from(fat_size) * 128;
            let fits = u64::from(cluster_count) + u64::from(FIRST_CLUSTER) <= fat_capacity;
            fits.then_some((fat_start, start + before_data, cluster_count))
        };
        if !sectors_per_cluster.is_power_of_two() {
            return Err(Error::Corrupted);
        }
        let (fat_start, data_start, cluster_count) = layout().ok_or(Error::Corrupted)?;
        Ok(Self {
            device,
            fat_start,
            data_start,
            sectors_per_cluster,
            cluster_count,
            root_cluster: read_u32(&sector, 44),
            fat_sector: None,
            fat: [0; SECTOR_SIZE],
        })
    }

    pub fn size_in_bytes(&self) -> u64 {
        u64::from(self.cluster_count) * u64::from(self.sectors_per_cluster) * SECTOR_SIZE as u64
    }

    /// 폴더의 내용. `path`는 `/`로 구분하고, 비어 있으면 최상위 폴더이다.
    pub fn list(&mut self, path: &str) -> Result<Vec<Entry>, Error<D::Error>> {
        let directory = self.find(path)?;
        if !directory.is_directory {
            return Err(Error::NotADirectory);
        }
        self.read_directory(directory.cluster)
    }

    /// 파일의 내용을 모두 읽는다. `limit`바이트보다 크면 읽지 않는다.
    pub fn read(&mut self, path: &str, limit: usize) -> Result<Vec<u8>, Error<D::Error>> {
        let file = self.find(path)?;
        if file.is_directory {
            return Err(Error::NotAFile);
        }
        let size = file.size as usize;
        if size > limit {
            return Err(Error::TooLarge);
        }
        let mut content = Vec::with_capacity(size);
        if size > 0 {
            self.for_each_sector(file.cluster, |sector| {
                let rest = size - content.len();
                content.extend_from_slice(&sector[..rest.min(SECTOR_SIZE)]);
                content.len() < size
            })?;
        }
        if content.len() == size {
            Ok(content)
        } else {
            // 적혀 있는 크기보다 내용이 짧다.
            Err(Error::Corrupted)
        }
    }

    fn find(&mut self, path: &str) -> Result<Entry, Error<D::Error>> {
        let mut current = Entry {
            name: String::new(),
            is_directory: true,
            size: 0,
            cluster: self.root_cluster,
        };
        for name in path.split('/').filter(|name| !name.is_empty()) {
            if !current.is_directory {
                return Err(Error::NotADirectory);
            }
            current = self
                .read_directory(current.cluster)?
                .into_iter()
                // FAT는 대문자와 소문자를 구분하지 않는다.
                .find(|entry| entry.name.eq_ignore_ascii_case(name))
                .ok_or(Error::NotFound)?;
        }
        Ok(current)
    }

    fn read_directory(&mut self, cluster: u32) -> Result<Vec<Entry>, Error<D::Error>> {
        let mut entries = Vec::new();
        let mut long_name = LongName::new();
        let mut count = 0;
        self.for_each_sector(cluster, |sector| {
            for raw in sector.as_chunks::<ENTRY_SIZE>().0 {
                if raw[0] == ENTRY_END {
                    return false;
                }
                if raw[0] == ENTRY_DELETED {
                    long_name.clear();
                } else if raw[11] == ATTRIBUTE_LONG_NAME {
                    long_name.add(raw);
                } else if raw[11] & ATTRIBUTE_VOLUME_LABEL != 0 {
                    long_name.clear();
                } else {
                    let name = long_name.take(raw).unwrap_or_else(|| short_name(raw));
                    entries.push(Entry {
                        name,
                        is_directory: raw[11] & ATTRIBUTE_DIRECTORY != 0,
                        size: read_u32(raw, 28),
                        cluster: u32::from(read_u16(raw, 20)) << 16 | u32::from(read_u16(raw, 26)),
                    });
                }
            }
            count += SECTOR_SIZE / ENTRY_SIZE;
            count < MAX_ENTRIES
        })?;
        // 자기 자신과 상위 폴더를 가리키는 항목은 쓰지 않는다.
        entries.retain(|entry| entry.name != "." && entry.name != "..");
        Ok(entries)
    }

    /// `cluster`부터 이어진 섹터를 차례로 읽는다. `f`가 `false`를 돌려주면 멈춘다.
    fn for_each_sector(
        &mut self,
        mut cluster: u32,
        mut f: impl FnMut(&Sector) -> bool,
    ) -> Result<(), Error<D::Error>> {
        let mut buffer = [0; SECTOR_SIZE];
        // 전체 클러스터 수보다 길면 같은 곳을 돌고 있는 것이다.
        for _ in 0..self.cluster_count {
            let index = self.cluster_index(cluster)?;
            let first = self.data_start + index * self.sectors_per_cluster;
            for sector in first..first + self.sectors_per_cluster {
                self.device.read(sector, &mut buffer)?;
                if !f(&buffer) {
                    return Ok(());
                }
            }
            match self.next_cluster(cluster)? {
                Some(next) => cluster = next,
                None => return Ok(()),
            }
        }
        Err(Error::Corrupted)
    }

    /// FAT에서 다음 클러스터의 번호를 읽는다. 마지막이면 `None`.
    fn next_cluster(&mut self, cluster: u32) -> Result<Option<u32>, Error<D::Error>> {
        const ENTRIES_PER_SECTOR: u32 = (SECTOR_SIZE / size_of::<u32>()) as u32;
        let sector = self.fat_start + cluster / ENTRIES_PER_SECTOR;
        if self.fat_sector != Some(sector) {
            // 읽다가 실패하면 내용이 섞여 있을 수 있다.
            self.fat_sector = None;
            self.device.read(sector, &mut self.fat)?;
            self.fat_sector = Some(sector);
        }
        let offset = (cluster % ENTRIES_PER_SECTOR) as usize * size_of::<u32>();
        let next = read_u32(&self.fat, offset) & CLUSTER_MASK;
        Ok((next < CLUSTER_END).then_some(next))
    }

    /// 데이터 영역에서 몇 번째 클러스터인지. 번호는 2부터 시작한다.
    fn cluster_index(&self, cluster: u32) -> Result<u32, Error<D::Error>> {
        cluster
            .checked_sub(FIRST_CLUSTER)
            .filter(|index| *index < self.cluster_count)
            .ok_or(Error::Corrupted)
    }
}

fn is_fat32(sector: &Sector) -> bool {
    has_signature(sector)
        && &sector[82..87] == b"FAT32"
        && usize::from(read_u16(sector, 11)) == SECTOR_SIZE
}

fn has_signature(sector: &Sector) -> bool {
    sector[510..] == [0x55, 0xaa]
}

/// 파티션 표에서 FAT32 파티션의 첫 섹터를 찾는다.
fn find_partition(sector: &Sector) -> Option<u32> {
    if !has_signature(sector) {
        return None;
    }
    sector[PARTITION_TABLE..510]
        .as_chunks::<PARTITION_ENTRY_SIZE>()
        .0
        .iter()
        .find(|entry| PARTITION_FAT32.contains(&entry[4]))
        .map(|entry| read_u32(entry, 8))
}

/// 11바이트로 된 짧은 이름("KERNEL8 IMG")을 보통의 모양("kernel8.img")으로 바꾼다.
fn short_name(raw: &[u8; ENTRY_SIZE]) -> String {
    /// 이름이나 확장자가 소문자라는 표시. Windows가 쓴다.
    const LOWERCASE: [u8; 2] = [1 << 3, 1 << 4];
    let mut name = String::new();
    for (part, lowercase) in [&raw[..8], &raw[8..11]].into_iter().zip(LOWERCASE) {
        let part = part.trim_ascii_end();
        if lowercase == LOWERCASE[1] && !part.is_empty() {
            name.push('.');
        }
        for &byte in part {
            name.push(match byte {
                b' '..=b'~' if raw[12] & lowercase != 0 => byte.to_ascii_lowercase().into(),
                b' '..=b'~' => byte.into(),
                _ => '?',
            });
        }
    }
    name
}

/// 긴 이름. 13글자씩 나뉘어, 짧은 이름의 항목 앞에 거꾸로 들어 있다.
struct LongName {
    characters: [u16; Self::PARTS * Self::PART_LEN],
    /// 다음에 와야 하는 조각의 번호. 0이면 다 모였다.
    next: usize,
    len: usize,
    checksum: u8,
}

impl LongName {
    const PARTS: usize = 20;
    const PART_LEN: usize = 13;
    const LAST_PART: u8 = 1 << 6;

    fn new() -> Self {
        Self {
            characters: [0; _],
            next: 0,
            len: 0,
            checksum: 0,
        }
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn add(&mut self, raw: &[u8; ENTRY_SIZE]) {
        let part = usize::from(raw[0] & !Self::LAST_PART);
        if raw[0] & Self::LAST_PART != 0 {
            self.next = part;
            self.len = part * Self::PART_LEN;
            self.checksum = raw[13];
        }
        if part == 0 || part > Self::PARTS || part != self.next || raw[13] != self.checksum {
            self.clear();
            return;
        }
        let positions = (1..11)
            .step_by(2)
            .chain((14..26).step_by(2))
            .chain([28, 30]);
        let start = (part - 1) * Self::PART_LEN;
        for (slot, position) in self.characters[start..].iter_mut().zip(positions) {
            *slot = read_u16(raw, position);
        }
        self.next = part - 1;
    }

    /// 모은 이름이 `short`의 것이면 돌려준다.
    fn take(&mut self, short: &[u8; ENTRY_SIZE]) -> Option<String> {
        let len = core::mem::take(&mut self.len);
        let sum = short[..11]
            .iter()
            .fold(0u8, |sum, byte| sum.rotate_right(1).wrapping_add(*byte));
        if len == 0 || self.next != 0 || sum != self.checksum {
            return None;
        }
        let characters = self.characters[..len].split(|c| *c == 0).next()?;
        Some(String::from_utf16_lossy(characters))
    }
}

fn read_u16(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([data[offset], data[offset + 1]])
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from(read_u16(data, offset)) | u32::from(read_u16(data, offset + 2)) << 16
}
