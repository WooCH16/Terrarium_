//! 놓아주는 메모리를 0으로 덮는 할당기. 오퍼레이터 서버는 계속 떠 있으므로, 하달이 넘긴 토큰이 다 쓴 메모리에 남지 않게 한다.
//! 켜기 전에는 보통 할당기와 같다. 다른 명령은 곧 끝나므로 켜지 않는다.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{compiler_fence, AtomicBool, Ordering};

pub struct Wiping;
static ON: AtomicBool = AtomicBool::new(false);

pub fn turn_on() {
    ON.store(true, Ordering::SeqCst);
}

unsafe impl GlobalAlloc for Wiping {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        System.alloc_zeroed(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ON.load(Ordering::Relaxed) {
            wipe(ptr, layout.size());
        }
        System.dealloc(ptr, layout);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if !ON.load(Ordering::Relaxed) {
            return System.realloc(ptr, layout, size);
        }
        // 자리를 옮기며 늘리면 옛 자리에 값이 남는다: 새로 받아 옮기고 옛 자리를 덮는다
        let new = System.alloc(Layout::from_size_align_unchecked(size, layout.align()));
        if !new.is_null() {
            std::ptr::copy_nonoverlapping(ptr, new, layout.size().min(size));
            self.dealloc(ptr, layout);
        }
        new
    }
}

unsafe fn wipe(ptr: *mut u8, len: usize) {
    std::ptr::write_bytes(ptr, 0, len);
    // 곧 놓아줄 메모리에 쓰는 것이라 컴파일러가 없앨 수 있다: 남은 것이 쓰인다고 알린다
    std::hint::black_box(ptr);
    compiler_fence(Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freed_bytes_are_zero() {
        let mut v = vec![7u8; 64];
        unsafe { wipe(v.as_mut_ptr(), v.len()) };
        assert!(v.iter().all(|b| *b == 0));
    }
}
