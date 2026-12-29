//! FAT32 파일 시스템.
//!
//! ```text
//! [파티션 표] ... [부트 섹터 | 예약 | FAT | FAT 사본 | 데이터(클러스터 2, 3, 4, ...)]
//! ```
//!
//! 파일의 내용은 클러스터 단위로 흩어져 있다. FAT는 "이 클러스터의 다음은 몇 번인가"를 적은
//! 표이다. 폴더도 파일과 같고, 내용이 32바이트짜리 항목의 목록일 뿐이다.
//!
//! 파일을 쓸 때는 새 내용을 빈 곳에 다 쓴 뒤에 폴더의 항목을 바꾸고, 마지막에 옛 내용을 지운다.
//! 도중에 전원이 꺼져도 옛 파일이 남고, 주인 없는 클러스터가 조금 생길 뿐이다.
//!
//! 카드의 내용은 망가져 있을 수 있으므로, 번호와 크기를 쓰기 전에 모두 확인한다.

use super::{BlockDevice, SECTOR_SIZE, Sector};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::ops::RangeInclusive;

const PARTITION_TABLE: usize = 446;
const PARTITION_ENTRY_SIZE: usize = 16;
/// FAT32 파티션의 종류 번호 (CHS 방식, LBA 방식)
const PARTITION_FAT32: [u8; 2] = [0x0b, 0x0c];

/// FAT 항목은 32비트이지만 위의 4비트는 쓰지 않는다.
const CLUSTER_MASK: u32 = 0x0fff_ffff;
const CLUSTER_END: u32 = 0x0fff_fff8;
const FIRST_CLUSTER: u32 = 2;
const FAT_ENTRIES_PER_SECTOR: u32 = (SECTOR_SIZE / size_of::<u32>()) as u32;
/// 부트 섹터의 표시: FAT 사본을 함께 고치지 않는다.
const FLAG_NO_MIRRORING: u16 = 1 << 7;

const ENTRY_SIZE: usize = 32;
const ENTRIES_PER_SECTOR: usize = SECTOR_SIZE / ENTRY_SIZE;
/// 폴더 하나에 들어갈 수 있는 항목의 수 (FAT 규격)
const MAX_ENTRIES: usize = 65536;
const ENTRY_END: u8 = 0x00;
const ENTRY_DELETED: u8 = 0xe5;
const ATTRIBUTE_READ_ONLY: u8 = 1 << 0;
const ATTRIBUTE_VOLUME_LABEL: u8 = 1 << 3;
const ATTRIBUTE_DIRECTORY: u8 = 1 << 4;
const ATTRIBUTE_ARCHIVE: u8 = 1 << 5;
const ATTRIBUTE_LONG_NAME: u8 = 0x0f;
/// 이름이나 확장자가 소문자라는 표시. Windows가 쓴다.
const LOWERCASE_BASE: u8 = 1 << 3;
const LOWERCASE_EXTENSION: u8 = 1 << 4;
/// 1980년 1월 1일. 커널은 날짜를 모른다.
const UNKNOWN_DATE: u16 = 1 << 5 | 1;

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
    /// 읽기 전용 파일이거나, 쓸 수 없는 볼륨이다.
    ReadOnly,
    /// 새 파일의 이름으로 쓸 수 없다.
    BadName,
    Full,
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
            Self::ReadOnly => "read-only",
            Self::BadName => "bad name (use up to 8 letters, a dot, and up to 3 letters)",
            Self::Full => "no space left",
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
    is_read_only: bool,
    /// 폴더에서 몇 번째 칸들을 차지하는지. 긴 이름이 있으면 여러 칸이다.
    slots: RangeInclusive<u32>,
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
    /// `fat`을 고쳤지만 아직 카드에 쓰지 않았다.
    fat_changed: bool,
    fat_size: u32,
    fat_count: u32,
    /// 빈 클러스터를 찾기 시작할 곳
    next_free: u32,
    /// 빈 클러스터의 수를 적어 둔 섹터. 처음 고칠 때 "모름"으로 바꾼다.
    info_sector: Option<u32>,
    is_writable: bool,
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
            fat_changed: false,
            fat_size,
            fat_count,
            next_free: FIRST_CLUSTER,
            info_sector: Some(u32::from(read_u16(&sector, 48)))
                .filter(|info| (1..reserved).contains(info))
                .map(|info| start + info),
            is_writable: read_u16(&sector, 40) & FLAG_NO_MIRRORING == 0,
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

    /// 파일을 새로 만들거나 내용을 모두 바꾼다.
    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<(), Error<D::Error>> {
        let (directory, name) = self.find_parent(path)?;
        let old = self.find_in(directory, name)?;
        // 카드를 고치기 전에 실패할 만한 것을 먼저 확인한다.
        let mut raw = match &old {
            Some(old) if old.is_directory => return Err(Error::NotAFile),
            Some(old) if old.is_read_only => return Err(Error::ReadOnly),
            Some(_) => [0; ENTRY_SIZE],
            None => new_entry(name).ok_or(Error::BadName)?,
        };
        let size = u32::try_from(data.len()).map_err(|_| Error::TooLarge)?;
        self.prepare_to_write()?;

        let clusters = self.allocate(data.len().div_ceil(self.cluster_size()))?;
        for (cluster, content) in clusters.iter().zip(data.chunks(self.cluster_size())) {
            let first = self.first_sector(*cluster)?;
            for (sector, part) in (first..).zip(content.chunks(SECTOR_SIZE)) {
                let mut buffer = [0; SECTOR_SIZE];
                buffer[..part.len()].copy_from_slice(part);
                self.device.write(sector, &buffer)?;
            }
        }

        let first_cluster = clusters.first().copied().unwrap_or(0);
        match old {
            Some(old) => {
                let slot = *old.slots.end();
                self.edit_slots(directory, slot..=slot, |raw| {
                    set_content(raw, first_cluster, size);
                })?;
                self.free_chain(old.cluster)
            }
            None => {
                set_content(&mut raw, first_cluster, size);
                self.add_entry(directory, &raw)
            }
        }
    }

    pub fn remove(&mut self, path: &str) -> Result<(), Error<D::Error>> {
        let (directory, name) = self.find_parent(path)?;
        let file = self.find_in(directory, name)?.ok_or(Error::NotFound)?;
        if file.is_directory {
            return Err(Error::NotAFile);
        }
        if file.is_read_only {
            return Err(Error::ReadOnly);
        }
        self.prepare_to_write()?;
        self.edit_slots(directory, file.slots, |raw| raw[0] = ENTRY_DELETED)?;
        self.free_chain(file.cluster)
    }

    fn find(&mut self, path: &str) -> Result<Entry, Error<D::Error>> {
        let mut current = Entry {
            name: String::new(),
            is_directory: true,
            size: 0,
            cluster: self.root_cluster,
            is_read_only: true,
            slots: 0..=0,
        };
        for name in path.split('/').filter(|name| !name.is_empty()) {
            if !current.is_directory {
                return Err(Error::NotADirectory);
            }
            current = self
                .find_in(current.cluster, name)?
                .ok_or(Error::NotFound)?;
        }
        Ok(current)
    }

    fn find_in(&mut self, directory: u32, name: &str) -> Result<Option<Entry>, Error<D::Error>> {
        let entries = self.read_directory(directory)?;
        // FAT는 대문자와 소문자를 구분하지 않는다.
        Ok(entries
            .into_iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name)))
    }

    /// 파일이 들어 있는(또는 들어갈) 폴더의 클러스터와 파일의 이름.
    fn find_parent<'a>(&mut self, path: &'a str) -> Result<(u32, &'a str), Error<D::Error>> {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let parent = self.find(parent)?;
        if !parent.is_directory {
            return Err(Error::NotADirectory);
        }
        Ok((parent.cluster, name))
    }

    fn read_directory(&mut self, cluster: u32) -> Result<Vec<Entry>, Error<D::Error>> {
        let mut entries = Vec::new();
        let mut long_name = LongName::new();
        let mut slot = 0;
        // 긴 이름이 시작된 칸
        let mut first_slot = 0;
        self.for_each_sector(cluster, |sector| {
            for raw in sector.as_chunks::<ENTRY_SIZE>().0 {
                if raw[0] == ENTRY_END {
                    return false;
                }
                if raw[0] == ENTRY_DELETED {
                    long_name.clear();
                } else if raw[11] == ATTRIBUTE_LONG_NAME {
                    if raw[0] & LongName::LAST_PART != 0 {
                        first_slot = slot;
                    }
                    long_name.add(raw);
                } else if raw[11] & ATTRIBUTE_VOLUME_LABEL != 0 {
                    long_name.clear();
                } else {
                    let (name, first_slot) = match long_name.take(raw) {
                        Some(name) => (name, first_slot),
                        None => (short_name(raw), slot),
                    };
                    entries.push(Entry {
                        name,
                        is_directory: raw[11] & ATTRIBUTE_DIRECTORY != 0,
                        size: read_u32(raw, 28),
                        cluster: u32::from(read_u16(raw, 20)) << 16 | u32::from(read_u16(raw, 26)),
                        is_read_only: raw[11] & ATTRIBUTE_READ_ONLY != 0,
                        slots: first_slot..=slot,
                    });
                }
                slot += 1;
            }
            slot < MAX_ENTRIES as u32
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
            let first = self.first_sector(cluster)?;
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

    /// 폴더가 차지하는 섹터의 번호.
    fn directory_sectors(&mut self, mut cluster: u32) -> Result<Vec<u32>, Error<D::Error>> {
        let mut sectors = Vec::new();
        loop {
            let first = self.first_sector(cluster)?;
            sectors.extend(first..first + self.sectors_per_cluster);
            match self.next_cluster(cluster)? {
                Some(next) if sectors.len() < MAX_ENTRIES / ENTRIES_PER_SECTOR => cluster = next,
                _ => return Ok(sectors),
            }
        }
    }

    /// 폴더에서 `slots`번째 칸들을 고친다. 도중에 멈춰도 긴 이름의 일부만 남지 않도록, 파일의
    /// 정보가 있는 마지막 칸부터 고친다.
    fn edit_slots(
        &mut self,
        directory: u32,
        slots: RangeInclusive<u32>,
        edit: impl Fn(&mut [u8; ENTRY_SIZE]),
    ) -> Result<(), Error<D::Error>> {
        let sectors = self.directory_sectors(directory)?;
        for slot in slots.rev() {
            let slot = slot as usize;
            let sector = *sectors
                .get(slot / ENTRIES_PER_SECTOR)
                .ok_or(Error::Corrupted)?;
            let mut buffer = [0; SECTOR_SIZE];
            self.device.read(sector, &mut buffer)?;
            edit(&mut buffer.as_chunks_mut::<ENTRY_SIZE>().0[slot % ENTRIES_PER_SECTOR]);
            self.device.write(sector, &buffer)?;
        }
        Ok(())
    }

    /// 폴더의 빈칸에 항목을 넣는다. 빈칸이 없으면 폴더를 늘린다.
    fn add_entry(
        &mut self,
        directory: u32,
        entry: &[u8; ENTRY_SIZE],
    ) -> Result<(), Error<D::Error>> {
        let sectors = self.directory_sectors(directory)?;
        let slot_count = (sectors.len() * ENTRIES_PER_SECTOR) as u32;
        let mut buffer = [0; SECTOR_SIZE];
        for (i, &sector) in sectors.iter().enumerate() {
            self.device.read(sector, &mut buffer)?;
            let entries = buffer.as_chunks::<ENTRY_SIZE>().0;
            let is_free = |raw: &[u8; ENTRY_SIZE]| [ENTRY_END, ENTRY_DELETED].contains(&raw[0]);
            let Some(position) = entries.iter().position(is_free) else {
                continue;
            };
            let slot = (i * ENTRIES_PER_SECTOR + position) as u32;
            // 목록의 끝을 썼으면 다음 칸이 새로운 끝이 된다. 그 뒤에는 쓰레기 값이 있을 수 있다.
            if entries[position][0] == ENTRY_END && slot + 1 < slot_count {
                self.edit_slots(directory, slot + 1..=slot + 1, |raw| raw[0] = ENTRY_END)?;
            }
            return self.edit_slots(directory, slot..=slot, |raw| *raw = *entry);
        }

        let last = sectors.last().ok_or(Error::Corrupted)?;
        let last_cluster = (last - self.data_start) / self.sectors_per_cluster + FIRST_CLUSTER;
        if slot_count as usize >= MAX_ENTRIES {
            return Err(Error::Full);
        }
        let new = *self.allocate(1)?.first().ok_or(Error::Full)?;
        let first = self.first_sector(new)?;
        buffer = [0; SECTOR_SIZE];
        for sector in first + 1..first + self.sectors_per_cluster {
            self.device.write(sector, &buffer)?;
        }
        buffer[..ENTRY_SIZE].copy_from_slice(entry);
        self.device.write(first, &buffer)?;
        // 내용을 다 쓴 뒤에 폴더에 연결한다.
        self.set_next(last_cluster, new)?;
        self.flush_fat()
    }

    /// 빈 클러스터를 `count`개 찾아 차례로 연결한다.
    fn allocate(&mut self, count: usize) -> Result<Vec<u32>, Error<D::Error>> {
        let mut clusters = Vec::new();
        let end = self.cluster_count + FIRST_CLUSTER;
        // 지난번에 찾던 곳부터 끝까지 본 뒤, 처음으로 돌아온다.
        for cluster in (self.next_free..end).chain(FIRST_CLUSTER..self.next_free) {
            if clusters.len() == count {
                break;
            }
            if self.fat_entry(cluster)? == 0 {
                clusters.push(cluster);
            }
        }
        if clusters.len() < count {
            return Err(Error::Full);
        }
        for (i, &cluster) in clusters.iter().enumerate() {
            let next = clusters.get(i + 1).copied().unwrap_or(CLUSTER_MASK);
            self.set_next(cluster, next)?;
        }
        self.flush_fat()?;
        if let Some(&last) = clusters.last() {
            self.next_free = last;
        }
        Ok(clusters)
    }

    /// `cluster`부터 이어진 클러스터를 모두 비운다. 0이면 빈 파일이므로 할 일이 없다.
    fn free_chain(&mut self, mut cluster: u32) -> Result<(), Error<D::Error>> {
        // 연결이 잘못되어 있으면 거기서 멈춘다. 이미 비운 곳을 다시 만나도 0이므로 멈춘다.
        while self.cluster_index(cluster).is_ok() && cluster != self.root_cluster {
            let next = self.next_cluster(cluster)?;
            self.set_next(cluster, 0)?;
            self.next_free = self.next_free.min(cluster);
            match next {
                Some(next) => cluster = next,
                None => break,
            }
        }
        self.flush_fat()
    }

    /// 볼륨을 처음 고칠 때, 적혀 있는 빈 클러스터의 수를 "모름"으로 바꾼다.
    /// 틀린 값을 남겨 두면 다른 운영체제가 남은 공간을 잘못 표시한다.
    fn prepare_to_write(&mut self) -> Result<(), Error<D::Error>> {
        if !self.is_writable {
            return Err(Error::ReadOnly);
        }
        if let Some(sector) = self.info_sector {
            let mut info = [0; SECTOR_SIZE];
            self.device.read(sector, &mut info)?;
            if &info[..4] == b"RRaA" && &info[484..488] == b"rrAa" {
                info[488..496].fill(0xff);
                self.device.write(sector, &info)?;
            }
            self.info_sector = None;
        }
        Ok(())
    }

    /// FAT에서 다음 클러스터의 번호를 읽는다. 마지막이면 `None`.
    fn next_cluster(&mut self, cluster: u32) -> Result<Option<u32>, Error<D::Error>> {
        let next = self.fat_entry(cluster)?;
        Ok((next < CLUSTER_END).then_some(next))
    }

    fn fat_entry(&mut self, cluster: u32) -> Result<u32, Error<D::Error>> {
        let offset = self.load_fat(cluster)?;
        Ok(read_u32(&self.fat, offset) & CLUSTER_MASK)
    }

    /// FAT의 항목을 바꾼다. 끝나면 `flush_fat()`을 불러야 카드에 모두 기록된다.
    fn set_next(&mut self, cluster: u32, next: u32) -> Result<(), Error<D::Error>> {
        let offset = self.load_fat(cluster)?;
        // 위의 4비트는 그대로 둔다.
        let value = read_u32(&self.fat, offset) & !CLUSTER_MASK | next;
        self.fat[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        self.fat_changed = true;
        Ok(())
    }

    /// `cluster`의 항목이 있는 FAT 섹터를 `fat`에 읽고, 그 안에서의 위치를 돌려준다.
    fn load_fat(&mut self, cluster: u32) -> Result<usize, Error<D::Error>> {
        let sector = self.fat_start + cluster / FAT_ENTRIES_PER_SECTOR;
        if self.fat_sector != Some(sector) {
            self.flush_fat()?;
            // 읽다가 실패하면 내용이 섞여 있을 수 있다.
            self.fat_sector = None;
            self.device.read(sector, &mut self.fat)?;
            self.fat_sector = Some(sector);
        }
        Ok((cluster % FAT_ENTRIES_PER_SECTOR) as usize * size_of::<u32>())
    }

    /// 고친 FAT 섹터를 모든 사본에 쓴다.
    fn flush_fat(&mut self) -> Result<(), Error<D::Error>> {
        let Some(sector) = self.fat_sector.filter(|_| self.fat_changed) else {
            return Ok(());
        };
        self.fat_changed = false;
        for copy in 0..self.fat_count {
            if let Err(e) = self.device.write(sector + copy * self.fat_size, &self.fat) {
                // 카드의 내용과 다를 수 있으므로 다음에 다시 읽는다.
                self.fat_sector = None;
                return Err(e.into());
            }
        }
        Ok(())
    }

    fn cluster_size(&self) -> usize {
        self.sectors_per_cluster as usize * SECTOR_SIZE
    }

    fn first_sector(&self, cluster: u32) -> Result<u32, Error<D::Error>> {
        Ok(self.data_start + self.cluster_index(cluster)? * self.sectors_per_cluster)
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
    let mut name = String::new();
    for (part, lowercase) in [
        (&raw[..8], LOWERCASE_BASE),
        (&raw[8..11], LOWERCASE_EXTENSION),
    ] {
        let part = part.trim_ascii_end();
        if lowercase == LOWERCASE_EXTENSION && !part.is_empty() {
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

/// 새 파일의 항목을 만든다. 긴 이름은 만들지 않으므로 이름은 8글자, 확장자는 3글자까지이다.
fn new_entry(name: &str) -> Option<[u8; ENTRY_SIZE]> {
    let (base, extension) = name.split_once('.').unwrap_or((name, ""));
    if base.is_empty() || base.len() > 8 || extension.len() > 3 {
        return None;
    }
    let mut raw = [0; ENTRY_SIZE];
    raw[..11].fill(b' ');
    for (part, start, lowercase) in [
        (base, 0, LOWERCASE_BASE),
        (extension, 8, LOWERCASE_EXTENSION),
    ] {
        if !part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return None;
        }
        for (slot, byte) in raw[start..].iter_mut().zip(part.bytes()) {
            *slot = byte.to_ascii_uppercase();
        }
        // 대문자와 소문자가 섞여 있으면 대문자로 저장한다.
        if !part.bytes().any(|b| b.is_ascii_uppercase()) {
            raw[12] |= lowercase;
        }
    }
    raw[11] = ATTRIBUTE_ARCHIVE;
    // 만든 날짜, 마지막으로 읽은 날짜, 고친 날짜
    for offset in [16, 18, 24] {
        raw[offset..offset + 2].copy_from_slice(&UNKNOWN_DATE.to_le_bytes());
    }
    Some(raw)
}

/// 항목에 내용의 위치와 크기를 적는다.
fn set_content(raw: &mut [u8; ENTRY_SIZE], cluster: u32, size: u32) {
    raw[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
    raw[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
    raw[28..32].copy_from_slice(&size.to_le_bytes());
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
