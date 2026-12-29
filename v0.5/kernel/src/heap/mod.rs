//! 힙: 실행 중에 필요한 만큼 메모리를 빌리고 돌려준다.
//!
//! 여기에 등록한 할당자를 `alloc` 크레이트의 `Vec`, `String`, `Box`가 사용한다.

mod free_list;

use crate::bsp::memory_map::{HEAP_SIZE, HEAP_START};
use crate::sync::Lock;
use core::alloc::{GlobalAlloc, Layout};
use free_list::FreeList;
pub use free_list::Usage;

struct Heap(Lock<FreeList>);

#[global_allocator]
static HEAP: Heap = Heap(Lock::new(FreeList::new()));

/// MMU를 켠 뒤에 한 번만 부른다.
pub fn init() {
    // SAFETY: 이 영역은 힙만 쓰고, MMU에 읽고 쓸 수 있게 등록되어 있다.
    HEAP.0
        .with(|list| unsafe { list.add_memory(HEAP_START, HEAP_SIZE) });
}

pub fn usage() -> Usage {
    HEAP.0.with(|list| list.usage())
}

// SAFETY: FreeList는 서로 겹치지 않는, 크기와 정렬이 맞는 영역을 돌려준다.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.0.with(|list| list.allocate(layout))
    }

    unsafe fn dealloc(&self, address: *mut u8, layout: Layout) {
        // SAFETY: alloc()에서 받은 주소와 layout이라는 것을 호출하는 쪽이 보장한다.
        self.0.with(|list| unsafe { list.free(address, layout) });
    }
}
