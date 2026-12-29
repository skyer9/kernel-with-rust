//! SD 카드의 파일을 읽고 쓰는 태스크.
//!
//! 카드는 한 번에 한 가지 일만 할 수 있고, 일마다 몇 ms가 걸린다. 그래서 카드를 다루는 태스크를
//! 하나만 두고, 다른 곳에서는 할 일을 맡긴다. 시스템 콜 처리기는 인터럽트가 꺼져 있어 카드를
//! 기다릴 수 없으므로 이 방법이 꼭 필요하다.

use crate::drivers::sd::{self, SdCard};
use crate::fs::fat32::{self, Entry, Volume};
use crate::process::{self, Handle, Parent};
use crate::sync::Lock;
use crate::task;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::{fmt, time::Duration};

/// 프로그램이 들어 있는 폴더.
pub const PROGRAMS: &str = "programs";
/// 커널이 고치는 유일한 폴더. 카드에는 부팅에 필요한 파일도 있으므로 다른 곳은 고치지 않는다.
const WRITABLE: &str = "data";
/// 프로그램의 주소 공간과 같은 크기
const MAX_PROGRAM_SIZE: usize = 2 << 20;

const POLL_INTERVAL: Duration = Duration::from_millis(1);

type Job = Box<dyn FnOnce(&mut Storage) + Send>;

static JOBS: Lock<VecDeque<Job>> = Lock::new(VecDeque::new());

pub enum Error {
    /// 카드가 없거나 FAT32가 아니다.
    Unavailable,
    /// `data` 폴더 밖의 파일은 고칠 수 없다.
    Protected,
    File(fat32::Error<sd::Error>),
    Program(process::Error),
}

impl From<fat32::Error<sd::Error>> for Error {
    fn from(e: fat32::Error<sd::Error>) -> Self {
        Self::File(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Unavailable => {
                write!(f, "the SD card is not available (see the boot messages)")
            }
            Self::Protected => write!(f, "only files in {WRITABLE}/ can be changed"),
            Self::File(e) => e.fmt(f),
            Self::Program(e) => e.fmt(f),
        }
    }
}

pub struct Storage {
    volume: Option<Volume<SdCard>>,
}

impl Storage {
    pub fn list(&mut self, path: &str) -> Result<Vec<Entry>, Error> {
        Ok(self.volume()?.list(path)?)
    }

    pub fn read(&mut self, path: &str, limit: usize) -> Result<Vec<u8>, Error> {
        Ok(self.volume()?.read(path, limit)?)
    }

    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<(), Error> {
        check_writable(path)?;
        Ok(self.volume()?.write(path, data)?)
    }

    pub fn remove(&mut self, path: &str) -> Result<(), Error> {
        check_writable(path)?;
        Ok(self.volume()?.remove(path)?)
    }

    /// `line`은 "이름 인자" 형태이다.
    pub fn run(&mut self, line: &str, parent: Parent) -> Result<Handle, Error> {
        let (name, argument) = line.split_once(' ').unwrap_or((line, ""));
        let file = self.read(&format!("{PROGRAMS}/{name}"), MAX_PROGRAM_SIZE)?;
        // 필요한 내용은 프로그램의 메모리로 복사되므로 file은 여기서 해제된다.
        process::start(name, &file, argument.trim(), parent).map_err(Error::Program)
    }

    fn volume(&mut self) -> Result<&mut Volume<SdCard>, Error> {
        self.volume.as_mut().ok_or(Error::Unavailable)
    }
}

pub fn check_writable(path: &str) -> Result<(), Error> {
    let mut names = path.split('/').filter(|name| !name.is_empty());
    let is_inside = names
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(WRITABLE))
        && names.next().is_some();
    // 폴더를 거슬러 올라가는 ".."은 FAT32 코드가 찾지 못하는 이름으로 다룬다.
    if is_inside {
        Ok(())
    } else {
        Err(Error::Protected)
    }
}

/// 카드를 다루는 태스크를 시작한다. 한 번만 부른다.
pub fn start(volume: Option<Volume<SdCard>>) {
    let work = move || {
        let mut storage = Storage { volume };
        loop {
            match JOBS.with(VecDeque::pop_front) {
                Some(job) => job(&mut storage),
                None => task::sleep(POLL_INTERVAL),
            }
        }
    };
    if task::spawn("storage", work).is_err() {
        panic!("cannot start the storage task");
    }
}

/// 일을 맡기고 바로 돌아온다. 예외 처리기에서도 부를 수 있다.
pub fn submit(job: impl FnOnce(&mut Storage) + Send + 'static) {
    let job: Job = Box::new(job);
    JOBS.with(|jobs| jobs.push_back(job));
}

/// 일을 맡기고 결과를 기다린다. 커널 태스크에서만 부른다.
pub fn call<R: Send + 'static>(job: impl FnOnce(&mut Storage) -> R + Send + 'static) -> R {
    let result = Arc::new(Lock::new(None));
    let slot = result.clone();
    submit(move |storage| {
        let value = job(storage);
        slot.with(|slot| *slot = Some(value));
    });
    loop {
        if let Some(value) = result.with(Option::take) {
            return value;
        }
        task::sleep(POLL_INTERVAL);
    }
}
