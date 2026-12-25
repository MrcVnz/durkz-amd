//! Morelarpvnz-AMD, development only (`BOGDY_HEAP_PROFILE=1`): which code holds the
//! layer's heap. One allocation in about [`EVERY`] bytes is kept with its
//! callers until it is freed; every 10 s the ones still held are written to
//! `%TEMP%\bogdy-heap-<pid>.tsv` (bytes each stands for, then the callers as
//! offsets in the executable). Off: one relaxed load an allocation.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering::*};

const EVERY: usize = 256 << 10;
const SLOTS: usize = 1 << 16;
const PROBES: usize = 128;
const CALLERS: usize = 24;
const FREE: usize = 0;
/// A slot being written or taken away.
const BUSY: usize = 1;

struct Slot {
    at: AtomicUsize,
    bytes: AtomicUsize,
    callers: [AtomicU32; CALLERS],
}

static ON: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
static LOST: AtomicUsize = AtomicUsize::new(0);
static HELD: [Slot; SLOTS] =
    [const { Slot { at: AtomicUsize::new(FREE), bytes: AtomicUsize::new(0), callers: [const { AtomicU32::new(0) }; CALLERS] } }; SLOTS];
/// How many kept allocations hash here (stays at 255 once there): most frees
/// look no further.
static MAYBE: [AtomicU8; 1 << 20] = [const { AtomicU8::new(0) }; 1 << 20];

thread_local! {
    static SINCE: Cell<usize> = const { Cell::new(0) };
}

#[cfg(windows)]
unsafe extern "system" {
    fn RtlCaptureStackBackTrace(skip: u32, count: u32, to: *mut *mut std::ffi::c_void, hash: *mut u32) -> u16;
    fn GetModuleHandleW(name: *const u16) -> *mut std::ffi::c_void;
}

fn hash(at: usize) -> usize {
    ((at >> 4) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) as usize >> 20
}

#[inline]
pub(crate) fn made(at: *mut u8, size: usize) {
    if ON.load(Relaxed) && !at.is_null() {
        let since = SINCE.try_with(|s| s.replace(s.get() + size) + size).unwrap_or(0);
        if since >= EVERY {
            let _ = SINCE.try_with(|s| s.set(0));
            keep(at as usize, since);
        }
    }
}

#[cold]
fn keep(at: usize, bytes: usize) {
    let h = hash(at);
    for i in 0..PROBES {
        let slot = &HELD[(h + i) % SLOTS];
        if slot.at.compare_exchange(FREE, BUSY, Acquire, Relaxed).is_err() {
            continue;
        }
        slot.bytes.store(bytes, Relaxed);
        let mut stack = [std::ptr::null_mut(); CALLERS];
        #[cfg(windows)]
        // SAFETY: writes at most `CALLERS` addresses of this thread's own stack.
        unsafe {
            RtlCaptureStackBackTrace(2, CALLERS as u32, stack.as_mut_ptr(), std::ptr::null_mut())
        };
        let base = BASE.load(Relaxed);
        for (to, ip) in slot.callers.iter().zip(stack) {
            to.store((ip as usize).checked_sub(base).and_then(|r| u32::try_from(r).ok()).unwrap_or(0), Relaxed);
        }
        let _ = MAYBE[h % MAYBE.len()].fetch_update(Relaxed, Relaxed, |n| Some(n.saturating_add(1)));
        slot.at.store(at, Release);
        return;
    }
    LOST.fetch_add(bytes, Relaxed);
}

/// Before the allocator has `at` back.
#[inline]
pub(crate) fn freed(at: *mut u8) {
    if ON.load(Relaxed) && MAYBE[hash(at as usize) % MAYBE.len()].load(Relaxed) != 0 {
        forget(at as usize);
    }
}

#[cold]
fn forget(at: usize) {
    let h = hash(at);
    for i in 0..PROBES {
        let slot = &HELD[(h + i) % SLOTS];
        if slot.at.compare_exchange(at, FREE, AcqRel, Relaxed).is_ok() {
            let _ = MAYBE[h % MAYBE.len()].fetch_update(Relaxed, Relaxed, |n| (n != 0 && n != 255).then(|| n - 1));
            return;
        }
    }
}

/// First thing in `main`, before the layer holds anything.
pub fn start() {
    if !std::env::var("BOGDY_HEAP_PROFILE").is_ok_and(|v| v.trim() == "1") {
        return;
    }
    #[cfg(windows)]
    // SAFETY: the executable's own module.
    BASE.store(unsafe { GetModuleHandleW(std::ptr::null()) } as usize, Relaxed);
    ON.store(true, Relaxed);
    let path = std::env::temp_dir().join(format!("bogdy-heap-{}.tsv", std::process::id()));
    let _ = std::thread::Builder::new().name("bogdy-heap-profile".into()).spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(10));
            let _ = std::fs::write(&path, text());
        }
    });
}

fn text() -> String {
    use std::fmt::Write;
    let mut out = format!("# not kept for want of a slot: {} bytes\n", LOST.load(Relaxed));
    for slot in &HELD {
        if slot.at.load(Acquire) <= BUSY {
            continue;
        }
        let _ = write!(out, "{}", slot.bytes.load(Relaxed));
        for c in &slot.callers {
            let _ = write!(out, "\t{:x}", c.load(Relaxed));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_is_held_and_forgets_what_is_freed() {
        ON.store(true, Relaxed);
        // Addresses no allocator gives out.
        let (a, b) = (0x7000_0000_0010usize as *mut u8, 0x7000_0000_0020usize as *mut u8);
        made(a, EVERY * 3);
        made(b, EVERY * 5);
        freed(a);
        ON.store(false, Relaxed);
        let held = |p: *mut u8| HELD.iter().find(|s| s.at.load(Relaxed) == p as usize).map(|s| s.bytes.load(Relaxed));
        assert_eq!(held(a), None);
        assert!(held(b).unwrap() >= EVERY * 5);
        assert!(text().lines().count() >= 2);
        forget(b as usize);
        assert_eq!(held(b), None);
    }
}
