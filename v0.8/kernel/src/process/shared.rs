//! 프로그램이 커널에 맡겨 둔 것: 열어 둔 파일, 실행한 프로그램, 기다리는 일.

use super::{Handle, Outcome};
use crate::storage::{self, Storage};
use crate::sync::Lock;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::mem;

const MAX_INPUT: usize = 1024;
pub const MAX_FILES: usize = 4;
/// 파일은 열려 있는 동안 메모리에 있으므로 크기를 제한한다.
pub const MAX_FILE_SIZE: usize = 256 * 1024;
const MAX_CHILDREN: usize = 8;

/// 아직 읽지 않은 키보드 입력. 프로그램이 실행한 프로그램도 같은 것을 쓴다.
pub type InputQueue = Arc<Lock<VecDeque<u8>>>;

/// 열어 둔 파일. 읽을 때는 열면서 모두 읽어 두고, 쓸 때는 닫으면서 모두 저장한다.
pub enum File {
    Reading { content: Vec<u8>, position: usize },
    Writing { path: String, content: Vec<u8> },
}

/// 카드가 필요한 시스템 콜의 결과.
pub enum Done {
    Opened(File),
    Changed,
    Started(Handle),
}

/// 카드가 필요한 시스템 콜이 어디까지 진행되었는지.
enum Request {
    None,
    Waiting,
    Finished(Result<Done, storage::Error>),
    /// 프로그램이 끝나서 결과를 받을 곳이 없다.
    Abandoned,
}

/// 프로그램을 실행한 쪽도 `Handle`을 통해 함께 쓴다.
pub struct Shared {
    pub(super) outcome: Lock<Option<Outcome>>,
    /// 입력을 받지 않는 프로그램이면 없다.
    pub(super) input: Option<InputQueue>,
    files: Lock<[Option<File>; MAX_FILES]>,
    children: Lock<Vec<Handle>>,
    request: Lock<Request>,
}

impl Shared {
    pub fn new(input: Option<InputQueue>) -> Self {
        Self {
            outcome: Lock::new(None),
            input,
            files: Lock::new([const { None }; MAX_FILES]),
            children: Lock::new(Vec::new()),
            request: Lock::new(Request::None),
        }
    }

    pub fn input(&self) -> Option<InputQueue> {
        self.input.clone()
    }

    /// 입력을 `buffer`에 넣고 그 수를 돌려준다. 아직 입력이 없으면 `None`.
    pub fn read_input(&self, buffer: &mut [u8]) -> Option<usize> {
        let Some(input) = &self.input else {
            return Some(0);
        };
        input.with(|input| {
            let count = input.len().min(buffer.len());
            for (slot, byte) in buffer.iter_mut().zip(input.drain(..count)) {
                *slot = byte;
            }
            (count > 0).then_some(count)
        })
    }

    /// 너무 많이 밀려 있으면 버린다.
    pub(super) fn send_input(&self, byte: u8) {
        if let Some(input) = &self.input {
            input.with(|input| {
                if input.len() < MAX_INPUT {
                    input.push_back(byte);
                }
            });
        }
    }

    pub fn has_free_file(&self) -> bool {
        self.files.with(|files| files.iter().any(Option::is_none))
    }

    /// 열린 파일을 표에 넣고 몇 번째 칸인지 돌려준다.
    pub fn add_file(&self, file: File) -> Option<usize> {
        self.files.with(|files| {
            let index = files.iter().position(Option::is_none)?;
            files[index] = Some(file);
            Some(index)
        })
    }

    pub fn take_file(&self, index: usize) -> Option<File> {
        self.files.with(|files| files.get_mut(index)?.take())
    }

    /// `index`번째 칸의 파일로 `f`를 실행한다. 없으면 `None`.
    pub fn with_file<R>(&self, index: usize, f: impl FnOnce(&mut File) -> R) -> Option<R> {
        self.files
            .with(|files| files.get_mut(index)?.as_mut().map(f))
    }

    pub fn can_add_child(&self) -> bool {
        self.children.with(|children| children.len() < MAX_CHILDREN)
    }

    pub fn add_child(&self, child: Handle) {
        self.children.with(|children| children.push(child));
    }

    /// 실행한 프로그램이 끝났으면 목록에서 빼고 결과를 돌려준다.
    /// 바깥의 `None`은 그런 프로그램이 없다는 뜻이고, 안쪽의 `None`은 아직 끝나지 않았다는 뜻이다.
    pub fn child_outcome(&self, id: u64) -> Option<Option<Outcome>> {
        self.children.with(|children| {
            let index = children
                .iter()
                .position(|child| u64::from(child.id) == id)?;
            let outcome = children[index].outcome();
            if outcome.is_some() {
                children.swap_remove(index);
            }
            Some(outcome)
        })
    }

    pub fn is_waiting(&self) -> bool {
        self.request
            .with(|request| !matches!(request, Request::None))
    }

    /// 맡긴 일이 끝났으면 결과를 꺼낸다.
    pub fn take_result(&self) -> Option<Result<Done, storage::Error>> {
        self.request.with(|request| match request {
            Request::Finished(_) => match mem::replace(request, Request::None) {
                Request::Finished(result) => Some(result),
                _ => None,
            },
            _ => None,
        })
    }

    /// 카드를 쓰는 일을 맡긴다. 결과는 나중에 `take_result()`로 꺼낸다.
    pub fn submit(
        self: &Arc<Self>,
        job: impl FnOnce(&mut Storage) -> Result<Done, storage::Error> + Send + 'static,
    ) {
        self.request.with(|request| *request = Request::Waiting);
        let shared = self.clone();
        storage::submit(move |storage| {
            let result = job(storage);
            shared.request.with(|request| {
                if matches!(request, Request::Waiting) {
                    *request = Request::Finished(result);
                }
            });
        });
    }

    /// 프로그램이 끝났을 때 부른다. 실행한 쪽이 아직 `Handle`을 가지고 있어도 메모리는 돌려준다.
    pub(super) fn close(&self, outcome: Outcome) {
        self.files.with(|files| files.fill_with(|| None));
        self.children.with(mem::take);
        self.request.with(|request| *request = Request::Abandoned);
        self.outcome.with(|slot| *slot = Some(outcome));
    }
}
