//! Morelarpvnz-AMD: the title's base frame rate held under the display's range
//! while FSR frame generation runs.
//!
//! With frame generation at 2x the title's own cap (120, or 240 "unlimited")
//! makes up to 240 pictures a second for a 165 Hz display: the pictures past
//! the refresh are dropped or tear, the time between shown pictures swings,
//! and on RX 9000 AMD's swap chain leaves the driver's own pacing (hardware
//! flip metering) for a CPU pacing thread, which it does only while twice the
//! base stays inside the refresh (FSR SDK 2.4.0, "Frame Generation
//! (Swapchain)", see `crate::fgpacing`). `crate::fgadapt` answers that by
//! turning generation off; this keeps it on and holds the base instead.
//!
//! The wait is at the start of the title's game tick (`crate::antilag`'s
//! hook), before the tick reads the pads, so a held frame waits with the
//! input not read yet, as a driver limiter does. It runs only while frame
//! generation generates and Anti-Lag 2 is not waiting there itself.
//!
//! `BOGDY_FG_BASE_CAP`: unset or `auto` (default) caps the base at
//! [`SHARE`] of the refresh shared among the real and generated pictures
//! (165 Hz at 2x: 80 fps); a number caps at that many fps (30 to 240);
//! `0`/`off` leaves the title's own cap alone, as before.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The switch.
pub(crate) const SWITCH: &str = "BOGDY_FG_BASE_CAP";
/// The share of the refresh the shown pictures may take: just inside the
/// variable refresh range, with room for the timer's error.
const SHARE: f64 = 0.97;
/// A frame later than its slot by this many intervals starts the slots
/// anew from itself: a hitch is not made up by frames in a burst.
const SLACK_INTERVALS: u32 = 1;
/// The last part of a wait is spun: a timer wakes up to ~0.5 ms late.
const SPIN: Duration = Duration::from_micros(400);

/// What the switch asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Asked {
    Off,
    Auto,
    Fps(f64),
}

pub(crate) fn parse(value: Option<&str>) -> Asked {
    let Some(v) = value.map(|v| v.trim().to_ascii_lowercase()) else { return Asked::Auto };
    match v.as_str() {
        "" | "auto" => Asked::Auto,
        "0" | "off" | "false" | "no" => Asked::Off,
        v => match v.parse::<f64>() {
            Ok(fps) if fps.is_finite() && fps > 0.0 => Asked::Fps(fps.clamp(30.0, 240.0)),
            _ => Asked::Auto,
        },
    }
}

fn asked() -> Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    *ASKED.get_or_init(|| parse(bogdy_core::switches::var(SWITCH).as_deref()))
}

/// The base cap in fps for `asked`, a display of `refresh_hz` (0: unknown)
/// and `generated` pictures made to each of the title's; none: no cap.
pub(crate) fn target_fps(asked: Asked, refresh_hz: f64, generated: u32) -> Option<f64> {
    if generated == 0 {
        return None;
    }
    match asked {
        Asked::Off => None,
        Asked::Fps(fps) => Some(fps),
        Asked::Auto if refresh_hz >= 48.0 => Some(refresh_hz * SHARE / f64::from(generated + 1)),
        Asked::Auto => None,
    }
}

/// The display's refresh in mHz, noted at the title's presents under frame
/// generation (`crate::dlssfg`; looked up again every 5 s).
static REFRESH_MHZ: AtomicU64 = AtomicU64::new(0);

/// At a present of the title's under frame generation: the refresh of the
/// swap chain's window `hwnd`, looked up every 5 s.
pub(crate) fn note_window(hwnd: isize) {
    if hwnd == 0 || asked() == Asked::Off {
        return;
    }
    static LOOKED: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    let last = LOOKED.load(Relaxed);
    if last != 0 && now < last + 5000 {
        return;
    }
    if LOOKED.compare_exchange(last, now.max(1), Relaxed, Relaxed).is_err() {
        return;
    }
    let hz = crate::fgadapt::monitor_refresh(hwnd);
    REFRESH_MHZ.store((hz * 1000.0) as u64, Relaxed);
}

/// Waits and their time since the start, for the closing line.
static WAITS: AtomicU64 = AtomicU64::new(0);
static WAITED_US: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The tick thread's next slot.
    static NEXT: Cell<Option<Instant>> = const { Cell::new(None) };
    static TIMER: Timer = Timer::new();
}

/// The slot after `slot` for a tick at `now`, every `interval`: the slot
/// itself if it is still ahead (the wait), else the next one; a tick late by
/// more than [`SLACK_INTERVALS`] starts anew from `now`.
pub(crate) fn next_slot(slot: Option<Instant>, now: Instant, interval: Duration) -> Instant {
    match slot {
        Some(s) if s + interval * SLACK_INTERVALS >= now => s,
        _ => now,
    }
}

/// At the start of the title's game tick (`crate::antilag::tick_begin`),
/// with Anti-Lag 2 not waiting: holds the tick to the base cap while frame
/// generation generates.
pub(crate) fn tick() {
    let refresh = REFRESH_MHZ.load(Relaxed) as f64 / 1000.0;
    let Some(fps) = target_fps(asked(), refresh, crate::dlssfg::generated_each()) else {
        NEXT.with(|n| n.set(None));
        return;
    };
    said_once(fps, refresh);
    let interval = Duration::from_secs_f64(1.0 / fps);
    let now = Instant::now();
    let slot = NEXT.with(Cell::get).map_or(now, |s| next_slot(Some(s), now, interval));
    if slot > now {
        let wait = slot - now;
        TIMER.with(|t| t.sleep_until(slot, wait));
        WAITS.fetch_add(1, Relaxed);
        WAITED_US.fetch_add(wait.as_micros() as u64, Relaxed);
    }
    // From the slot, not from now: a tick a little late keeps the cadence
    // (the next waits that much less); a late one past the slack started anew.
    NEXT.with(|n| n.set(Some(slot + interval)));
}

/// The base cap now, in whole fps (rounded down), while frame generation
/// generates: the frame limit Anti-Lag 2 is given in its place
/// (`crate::antilag::tick_begin`), so the driver's wait does the holding.
pub(crate) fn target_now() -> Option<u32> {
    let refresh = REFRESH_MHZ.load(Relaxed) as f64 / 1000.0;
    target_fps(asked(), refresh, crate::dlssfg::generated_each()).map(|fps| fps as u32)
}

fn said_once(fps: f64, refresh: f64) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let key = (fps * 10.0) as u64;
    if SAID.swap(key, Relaxed) != key {
        tracing::info!(
            base_fps = format_args!("{fps:.1}"),
            refresh_hz = format_args!("{refresh:.0}"),
            "frame generation: the title's base frame rate is held at {fps:.1} fps so the shown pictures stay inside \
             the display's range (driver pacing kept; {SWITCH}=0 leaves the title's own cap)"
        );
    }
}

/// The closing line's part: empty when the cap never held a frame.
pub(crate) fn run_end_text() -> String {
    let waits = WAITS.load(Relaxed);
    if waits == 0 {
        return String::new();
    }
    format!(
        "; base cap under frame generation ({SWITCH}): {waits} ticks held, {:.2} ms on average",
        WAITED_US.load(Relaxed) as f64 / waits as f64 / 1e3
    )
}

/// A high-resolution waitable timer of the tick thread's, or plain sleeps.
struct Timer(usize);

impl Timer {
    #[cfg(windows)]
    fn new() -> Timer {
        use windows_sys::Win32::System::Threading::{CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, TIMER_ALL_ACCESS};
        // SAFETY: an unnamed timer of this thread's (Windows 10 1803 and later), or null.
        let h = unsafe {
            CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS)
        };
        Timer(h as usize)
    }

    #[cfg(not(windows))]
    fn new() -> Timer {
        Timer(0)
    }

    /// Sleeps the most of `wait` on the timer, then spins to `until`.
    fn sleep_until(&self, until: Instant, wait: Duration) {
        if wait > SPIN {
            self.sleep(wait - SPIN);
        }
        while Instant::now() < until {
            std::hint::spin_loop();
        }
    }

    #[cfg(windows)]
    fn sleep(&self, wait: Duration) {
        use windows_sys::Win32::System::Threading::{SetWaitableTimer, WaitForSingleObject};
        if self.0 != 0 {
            let due = -((wait.as_nanos() / 100) as i64).max(1);
            // SAFETY: this thread's own timer; `due` is relative, in 100 ns units.
            unsafe {
                if SetWaitableTimer(self.0 as _, &due, 0, None, std::ptr::null(), 0) != 0 {
                    WaitForSingleObject(self.0 as _, 100);
                    return;
                }
            }
        }
        std::thread::sleep(wait);
    }

    #[cfg(not(windows))]
    fn sleep(&self, wait: Duration) {
        std::thread::sleep(wait);
    }
}

/// Sleeps about `wait` on a high-resolution timer of the calling thread's.
pub(crate) fn nap(wait: Duration) {
    thread_local!(static TIMER: Timer = Timer::new());
    TIMER.with(|timer| timer.sleep(wait));
}

impl Drop for Timer {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.0 != 0 {
            // SAFETY: the timer this thread made, closed once.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0 as _) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_defaults_to_the_display() {
        assert_eq!(parse(None), Asked::Auto);
        assert_eq!(parse(Some(" auto ")), Asked::Auto);
        assert_eq!(parse(Some("off")), Asked::Off);
        assert_eq!(parse(Some("0")), Asked::Off);
        assert_eq!(parse(Some("90")), Asked::Fps(90.0));
        assert_eq!(parse(Some("1000")), Asked::Fps(240.0));
        assert_eq!(parse(Some("x")), Asked::Auto);
    }

    #[test]
    fn the_base_is_the_refresh_shared_among_the_pictures() {
        // 165 Hz at 2x: 80 fps, 160 shown.
        let fps = target_fps(Asked::Auto, 165.0, 1).unwrap();
        assert!((fps - 80.025).abs() < 1e-9);
        // 3x at 165 Hz.
        assert!((target_fps(Asked::Auto, 165.0, 2).unwrap() - 53.35).abs() < 1e-9);
        assert_eq!(target_fps(Asked::Auto, 165.0, 0), None, "no generation: no cap");
        assert_eq!(target_fps(Asked::Auto, 0.0, 1), None, "unknown refresh: no cap");
        assert_eq!(target_fps(Asked::Off, 165.0, 1), None);
        assert_eq!(target_fps(Asked::Fps(70.0), 0.0, 1), Some(70.0));
    }

    #[test]
    fn a_late_tick_starts_the_slots_anew() {
        let t0 = Instant::now();
        let i = Duration::from_millis(12);
        // Ahead: wait for the slot.
        assert_eq!(next_slot(Some(t0 + i), t0, i), t0 + i);
        // Slightly late (within one interval): keep the cadence.
        assert_eq!(next_slot(Some(t0), t0 + Duration::from_millis(5), i), t0);
        // A hitch: start from now, no burst.
        let late = t0 + Duration::from_millis(40);
        assert_eq!(next_slot(Some(t0), late, i), late);
        assert_eq!(next_slot(None, late, i), late);
    }
}
