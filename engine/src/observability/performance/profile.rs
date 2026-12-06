//! Test-only interval counters for isolated manual cost fixtures.
//!
//! Rust allocation requests exclude allocations internal to C libraries. SQLite
//! statement counters start after opening/schema initialization and never retain
//! SQL or bound values. Background account work within the interval is included.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
static REQUESTED_BYTES: AtomicU64 = AtomicU64::new(0);
static STATEMENTS: AtomicU64 = AtomicU64::new(0);
static QUERIES: AtomicU64 = AtomicU64::new(0);

struct CountingAllocator;
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;
fn allocation(bytes: usize) {
    if ENABLED.load(Ordering::Relaxed) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        REQUESTED_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
    }
}
// SAFETY: Every operation forwards the original pointer/layout to System. The
// counters allocate no memory and do not change ownership or allocation results.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        allocation(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        allocation(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        allocation(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

pub(crate) fn begin() {
    assert!(
        !ENABLED.swap(false, Ordering::SeqCst),
        "run cost fixtures in isolation"
    );
    for counter in [&ALLOCATIONS, &REQUESTED_BYTES, &STATEMENTS, &QUERIES] {
        counter.store(0, Ordering::Relaxed);
    }
    ENABLED.store(true, Ordering::SeqCst);
}
pub(crate) fn end() -> [u64; 4] {
    ENABLED.store(false, Ordering::SeqCst);
    [
        ALLOCATIONS.load(Ordering::SeqCst),
        REQUESTED_BYTES.load(Ordering::SeqCst),
        STATEMENTS.load(Ordering::SeqCst),
        QUERIES.load(Ordering::SeqCst),
    ]
}

/// Uses SQLite's statement trace callback, https://sqlite.org/c3ref/trace_v2.html.
/// The callback only counts; it neither records SQL nor calls back into SQLite.
pub(crate) fn trace(connection: &rusqlite::Connection) {
    // SAFETY: The borrowed connection is open; the static callback has no user
    // pointer and remains valid for the connection's lifetime.
    let status = unsafe {
        rusqlite::ffi::sqlite3_trace_v2(
            connection.handle(),
            rusqlite::ffi::SQLITE_TRACE_STMT,
            Some(statement),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(status, rusqlite::ffi::SQLITE_OK);
}
unsafe extern "C" fn statement(
    _: u32,
    _: *mut std::ffi::c_void,
    _: *mut std::ffi::c_void,
    sql: *mut std::ffi::c_void,
) -> i32 {
    if ENABLED.load(Ordering::Relaxed) {
        STATEMENTS.fetch_add(1, Ordering::Relaxed);
        if !sql.is_null() {
            // SAFETY: SQLITE_TRACE_STMT supplies a valid NUL-terminated SQL
            // string for the duration of this callback. It is not retained.
            let sql = unsafe { std::ffi::CStr::from_ptr(sql.cast()) }.to_bytes();
            if sql.starts_with(b"SELECT") || sql.starts_with(b"WITH") {
                QUERIES.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    0
}
