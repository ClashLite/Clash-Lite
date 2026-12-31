use std::alloc::{GlobalAlloc, Layout};
use std::ffi::{c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

unsafe extern "C" {
    fn malloc_create_zone(start_size: usize, flags: u32) -> *mut c_void;
    fn malloc_destroy_zone(zone: *mut c_void);
    fn malloc_set_zone_name(zone: *mut c_void, name: *const c_char);
    fn malloc_zone_malloc(zone: *mut c_void, size: usize) -> *mut c_void;
    fn malloc_zone_calloc(zone: *mut c_void, num_items: usize, size: usize) -> *mut c_void;
    fn malloc_zone_memalign(zone: *mut c_void, alignment: usize, size: usize) -> *mut c_void;
    fn malloc_zone_realloc(zone: *mut c_void, ptr: *mut c_void, size: usize) -> *mut c_void;
    fn malloc_zone_free(zone: *mut c_void, ptr: *mut c_void);
}

/// Isolates Rust allocations in their own macOS `malloc_zone_t` so short-lived
/// Rust heap bursts do not share 16 KiB pages with long-lived AppKit/ObjC objects
/// and can be returned to the OS via `malloc_zone_pressure_relief(NULL, 0)`.
pub struct RustZoneAllocator;

static ZONE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

// macOS ARM64/x86_64 libmalloc guarantees at least 16-byte alignment for malloc/calloc/realloc.
const MIN_ALIGN: usize = 16;

#[inline]
fn zone() -> *mut c_void {
    let p = ZONE.load(Ordering::Acquire);
    if !p.is_null() {
        return p;
    }
    // SAFETY: `malloc_create_zone` allocates metadata outside this Rust global allocator
    // and returns a valid non-null zone pointer; on concurrent first-use races, the losing
    // thread destroys its redundant zone and adopts the winner's pointer.
    unsafe {
        let created = malloc_create_zone(0, 0);
        if created.is_null() {
            return ptr::null_mut();
        }
        malloc_set_zone_name(created, c"ClashLiteRustZone".as_ptr());
        match ZONE.compare_exchange(
            ptr::null_mut(),
            created,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => created,
            Err(existing) => {
                malloc_destroy_zone(created);
                existing
            }
        }
    }
}

// SAFETY: All allocation methods delegate to libmalloc's thread-safe zone primitives
// respecting `layout.align()` and `layout.size()`, and `dealloc` frees pointers
// allocated from the same zone.
unsafe impl GlobalAlloc for RustZoneAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let z = zone();
        if z.is_null() {
            return ptr::null_mut();
        }
        // SAFETY: `z` is a valid zone pointer initialized by `malloc_create_zone`;
        // for alignments > 16, `layout.align()` is a power of two >= 32 (multiple of sizeof(void*)).
        unsafe {
            if layout.align() <= MIN_ALIGN {
                malloc_zone_malloc(z, layout.size()).cast::<u8>()
            } else {
                malloc_zone_memalign(z, layout.align(), layout.size()).cast::<u8>()
            }
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let z = zone();
        if z.is_null() {
            return ptr::null_mut();
        }
        if layout.align() <= MIN_ALIGN {
            // SAFETY: `z` is a valid zone pointer and `malloc_zone_calloc` returns zeroed memory
            // aligned to at least 16 bytes.
            unsafe { malloc_zone_calloc(z, 1, layout.size()).cast::<u8>() }
        } else {
            // SAFETY: caller upholds `GlobalAlloc::alloc_zeroed` preconditions.
            unsafe {
                let p = self.alloc(layout);
                if !p.is_null() {
                    ptr::write_bytes(p, 0, layout.size());
                }
                p
            }
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let z = zone();
        if z.is_null() {
            return ptr::null_mut();
        }
        if layout.align() <= MIN_ALIGN {
            // SAFETY: `ptr` was allocated from `z` with alignment <= 16.
            unsafe { malloc_zone_realloc(z, ptr.cast::<c_void>(), new_size).cast::<u8>() }
        } else {
            // SAFETY: fallback allocates with required alignment, copies min(old, new) bytes,
            // and frees the previous block from the same zone.
            unsafe {
                let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) else {
                    return ptr::null_mut();
                };
                let new_ptr = self.alloc(new_layout);
                if !new_ptr.is_null() {
                    ptr::copy_nonoverlapping(ptr, new_ptr, layout.size().min(new_size));
                    self.dealloc(ptr, layout);
                }
                new_ptr
            }
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
        let z = zone();
        if !z.is_null() {
            // SAFETY: `ptr` was allocated from `z` by this allocator.
            unsafe { malloc_zone_free(z, ptr.cast::<c_void>()) };
        }
    }
}
