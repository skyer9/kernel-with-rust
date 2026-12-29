//! 빈 영역 목록으로 메모리를 관리하는 할당자.
//!
//! 빈 영역의 맨 앞에 "크기"와 "다음 빈 영역의 주소"를 적어 목록으로 잇는다.
//! 빈 메모리 자체에 적으므로 따로 공간이 들지 않는다.
//!
//! ```text
//! 목록 ─→ [빈 영역 | 48바이트] ─→ [빈 영역 | 1024바이트] ─→ 끝
//! ```
//!
//! - 할당: 앞에서부터 찾아 처음으로 충분히 큰 영역을 잘라 준다.
//! - 해제: 주소 순서에 맞게 끼워 넣고, 앞뒤가 맞닿아 있으면 하나로 합친다.

use core::alloc::Layout;
use core::ptr::null_mut;

/// 할당의 최소 단위이자 정렬. 빈 영역마다 `FreeBlock`이 들어갈 수 있어야 한다.
const UNIT: usize = size_of::<FreeBlock>();

/// 빈 영역의 맨 앞에 적는 정보.
#[repr(C, align(16))]
struct FreeBlock {
    size: usize,
    next: *mut FreeBlock,
}

pub struct Usage {
    pub used: usize,
    pub total: usize,
}

/// 주소 순서로 이어진 빈 영역의 목록.
pub struct FreeList {
    first: *mut FreeBlock,
    usage: Usage,
}

// SAFETY: 목록의 포인터는 이 목록만 관리하는 메모리를 가리킨다.
unsafe impl Send for FreeList {}

impl FreeList {
    pub const fn new() -> Self {
        Self {
            first: null_mut(),
            usage: Usage { used: 0, total: 0 },
        }
    }

    /// 관리할 메모리를 추가한다.
    ///
    /// # Safety
    /// `start`부터 `size`바이트는 다른 곳에서 쓰지 않는 메모리여야 하고, 16의 배수여야 한다.
    pub unsafe fn add_memory(&mut self, start: usize, size: usize) {
        assert!(start.is_multiple_of(UNIT) && size.is_multiple_of(UNIT) && size > 0);
        self.usage.total += size;
        // SAFETY: 호출하는 쪽이 보장한다.
        unsafe { self.insert(start, size) };
    }

    pub fn usage(&self) -> Usage {
        Usage { ..self.usage }
    }

    /// 자리가 없으면 null을 돌려준다.
    pub fn allocate(&mut self, layout: Layout) -> *mut u8 {
        let Some(size) = block_size(layout) else {
            return null_mut();
        };
        let align = layout.align().max(UNIT);

        // `link`는 현재 영역을 가리키는 포인터의 위치이다. 목록에서 빼거나 바꿀 때 고친다.
        let mut link = &raw mut self.first;
        // SAFETY: 목록에는 insert()가 만든 유효한 영역만 들어 있다.
        unsafe {
            while !(*link).is_null() {
                let block = *link;
                let start = block as usize;
                let end = start + (*block).size;
                let next = (*block).next;

                let allocated = start.next_multiple_of(align);
                if allocated.checked_add(size).is_some_and(|e| e <= end) {
                    // 뒤에 남은 부분과 (정렬 때문에 건너뛴) 앞부분은 빈 영역으로 남긴다.
                    let mut rest = next;
                    if allocated + size < end {
                        rest = write_block(allocated + size, end - allocated - size, next);
                    }
                    if start < allocated {
                        rest = write_block(start, allocated - start, rest);
                    }
                    *link = rest;
                    self.usage.used += size;
                    return allocated as *mut u8;
                }
                link = &raw mut (*block).next;
            }
        }
        null_mut()
    }

    /// # Safety
    /// 같은 `layout`으로 `allocate()`에서 받은 주소이고, 아직 해제하지 않았어야 한다.
    pub unsafe fn free(&mut self, address: *mut u8, layout: Layout) {
        let Some(size) = block_size(layout) else {
            return;
        };
        self.usage.used -= size;
        // SAFETY: 호출하는 쪽이 보장한다.
        unsafe { self.insert(address as usize, size) };
    }

    /// 빈 영역을 주소 순서에 맞게 넣고, 맞닿은 이웃과 합친다.
    ///
    /// # Safety
    /// 다른 곳에서 쓰지 않는 메모리여야 한다.
    unsafe fn insert(&mut self, start: usize, size: usize) {
        // SAFETY: 목록에는 유효한 영역만 있고, 새 영역은 호출하는 쪽이 보장한다.
        unsafe {
            let mut previous: *mut FreeBlock = null_mut();
            let mut next = self.first;
            while !next.is_null() && (next as usize) < start {
                previous = next;
                next = (*next).next;
            }
            // 두 번 해제하거나 겹친 영역을 넣으면 목록이 망가지므로 바로 알린다.
            assert!(
                next.is_null() || start + size <= next as usize,
                "heap corrupted"
            );

            let block = if !next.is_null() && start + size == next as usize {
                write_block(start, size + (*next).size, (*next).next)
            } else {
                write_block(start, size, next)
            };
            if previous.is_null() {
                self.first = block;
                return;
            }
            let previous_end = previous as usize + (*previous).size;
            assert!(previous_end <= start, "heap corrupted");
            if previous_end == start {
                (*previous).size += (*block).size;
                (*previous).next = (*block).next;
            } else {
                (*previous).next = block;
            }
        }
    }
}

/// 실제로 떼어 줄 크기. 돌려받을 때 `FreeBlock`을 적을 수 있도록 16의 배수로 올린다.
fn block_size(layout: Layout) -> Option<usize> {
    layout.size().max(1).checked_next_multiple_of(UNIT)
}

/// # Safety
/// `start`부터 `size`바이트는 다른 곳에서 쓰지 않는 메모리여야 한다.
unsafe fn write_block(start: usize, size: usize, next: *mut FreeBlock) -> *mut FreeBlock {
    let block = start as *mut FreeBlock;
    // SAFETY: 호출하는 쪽이 보장한다. 모든 영역은 16의 배수에서 시작한다.
    unsafe { block.write(FreeBlock { size, next }) };
    block
}
