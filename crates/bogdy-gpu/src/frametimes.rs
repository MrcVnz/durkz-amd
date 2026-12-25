//! Morelarpvnz-AMD: the whole run's frame times, for one closing line beside the
//! 5 s lines: the title's frames (rendered) by percentile and their lows,
//! and the pictures presented (the title's own plus those frame generation
//! made), so a run with and without frame generation, or this fork and the
//! original, compare from the log alone.
//!
//! Cost: one relaxed add into a fixed histogram per title frame, on the
//! presenting thread ([`rendered`]); one relaxed add per picture presented.
//! Nothing is allocated and no lock is taken.
//!
//! Definitions (said in the line too): a percentile of the frame times is
//! the time that share of frames took at most; "1% low" is the frame rate of
//! the 99th percentile frame time (and 0.1% of the 99.9th): the rate the
//! slowest frames ran at, as PresentMon-based tools give it.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

/// Width of a bucket in microseconds.
const STEP_US: u32 = 50;
/// Buckets up to 250 ms; slower frames land in the last.
const BUCKETS: usize = 5_001;

static HIST: [AtomicU32; BUCKETS] = [const { AtomicU32::new(0) }; BUCKETS];
static FRAMES: AtomicU64 = AtomicU64::new(0);
static TOTAL_US: AtomicU64 = AtomicU64::new(0);
static OVER_50MS: AtomicU64 = AtomicU64::new(0);
static OVER_100MS: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
/// Swap chain presents of ours, and pictures AMD's swap chain generated
/// without a present of ours.
static PRESENTS: AtomicU64 = AtomicU64::new(0);
static GENERATED_INSIDE: AtomicU64 = AtomicU64::new(0);
/// Presents counted since the first rendered frame was.
static PRESENTS_AT_FIRST: AtomicU64 = AtomicU64::new(u64::MAX);

fn bucket(us: u32) -> usize {
    ((us / STEP_US) as usize).min(BUCKETS - 1)
}

/// One title frame took `us` microseconds, present to present.
pub(crate) fn rendered(us: u32) {
    if FRAMES.fetch_add(1, Relaxed) == 0 {
        let _ = PRESENTS_AT_FIRST.compare_exchange(u64::MAX, PRESENTS.load(Relaxed), Relaxed, Relaxed);
    }
    HIST[bucket(us)].fetch_add(1, Relaxed);
    TOTAL_US.fetch_add(u64::from(us), Relaxed);
    if us >= 50_000 {
        OVER_50MS.fetch_add(1, Relaxed);
        if us >= 100_000 {
            OVER_100MS.fetch_add(1, Relaxed);
        }
    }
    LONGEST_US.fetch_max(u64::from(us), Relaxed);
}

/// A swap chain Present of ours (the title's picture or a generated one).
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Relaxed);
}

/// A picture AMD's swap chain generated and presented itself.
pub(crate) fn generated_inside() {
    GENERATED_INSIDE.fetch_add(1, Relaxed);
}

/// The title's waits for AMD's swap chain's presents before its interface
/// planes and colour copy are written again (`crate::dlssfg`): count, total
/// and longest, in microseconds.
static PRESENT_WAITS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) fn waited_for_presents(us: u64) {
    PRESENT_WAITS[0].fetch_add(1, Relaxed);
    PRESENT_WAITS[1].fetch_add(us, Relaxed);
    PRESENT_WAITS[2].fetch_max(us, Relaxed);
}

fn present_waits_text() -> String {
    let [n, total, longest] = PRESENT_WAITS.each_ref().map(|a| a.load(Relaxed));
    if n == 0 {
        return String::new();
    }
    format!(
        "; waits for AMD's swap chain's presents before a frame: {:.2} ms on average, longest {:.1} ms",
        total as f64 / n as f64 / 1e3,
        longest as f64 / 1e3
    )
}

/// The upper edge in ms of the bucket where `share` of `hist` is reached.
fn percentile_ms(hist: &[u32], frames: u64, share: f64) -> f64 {
    let want = ((frames as f64) * share).ceil().max(1.0) as u64;
    let mut seen = 0u64;
    for (i, &n) in hist.iter().enumerate() {
        seen += u64::from(n);
        if seen >= want {
            return f64::from((i as u32 + 1) * STEP_US) / 1e3;
        }
    }
    f64::from(BUCKETS as u32 * STEP_US) / 1e3
}

/// The rate of a frame time in ms.
fn fps(ms: f64) -> f64 {
    if ms > 0.0 { 1e3 / ms } else { 0.0 }
}

/// The closing line's text: `None` before any frame was counted.
fn text(hist: &[u32], frames: u64, total_us: u64, counts: [u64; 3], presented: u64) -> Option<String> {
    if frames < 2 || total_us == 0 {
        return None;
    }
    let [over50, over100, longest_us] = counts;
    let seconds = total_us as f64 / 1e6;
    let p = |s| percentile_ms(hist, frames, s);
    let (p50, p95, p99, p999) = (p(0.5), p(0.95), p(0.99), p(0.999));
    Some(format!(
        "frame times of the run (Morelarpvnz-AMD): {frames} title frames over {seconds:.0} s, rendered {:.1} fps average; \
         frame time median {p50:.2} ms, 95th percentile {p95:.2}, 99th {p99:.2}, 99.9th {p999:.2}, longest {:.1}; \
         1% low {:.1} fps, 0.1% low {:.1} fps (the rate of the 99th / 99.9th percentile frame time); frames of 50 ms \
         or more {over50}, of 100 ms or more {over100}; presented {:.1} pictures/s with frame generation's \
         ({presented} pictures)",
        frames as f64 / seconds,
        longest_us as f64 / 1e3,
        fps(p99),
        fps(p999),
        presented as f64 / seconds,
    ))
}

/// Says the closing line once (`crate::exitreport::line`).
pub(crate) fn end_line() {
    let hist: Vec<u32> = HIST.iter().map(|b| b.load(Relaxed)).collect();
    let first = PRESENTS_AT_FIRST.load(Relaxed);
    let presents = PRESENTS.load(Relaxed).saturating_sub(if first == u64::MAX { 0 } else { first });
    let presented = presents + GENERATED_INSIDE.load(Relaxed);
    let counts = [OVER_50MS.load(Relaxed), OVER_100MS.load(Relaxed), LONGEST_US.load(Relaxed)];
    if let Some(line) = text(&hist, FRAMES.load(Relaxed), TOTAL_US.load(Relaxed), counts, presented) {
        tracing::info!("{line}{}{}", present_waits_text(), crate::fgcap::run_end_text());
    }
}

/// The lows of one window of frame times, sorted ascending (µs): the rates
/// of its 99th and 99.9th percentile frame times.
pub(crate) fn lows(sorted_us: &[u32]) -> (f64, f64) {
    if sorted_us.is_empty() {
        return (0.0, 0.0);
    }
    let at = |share: f64| f64::from(sorted_us[((sorted_us.len() - 1) as f64 * share).round() as usize]) / 1e3;
    (fps(at(0.99)), fps(at(0.999)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hist_of(times_us: &[u32]) -> Vec<u32> {
        let mut h = vec![0u32; BUCKETS];
        for &t in times_us {
            h[bucket(t)] += 1;
        }
        h
    }

    #[test]
    fn percentiles_and_lows_follow_the_slow_frames() {
        // 990 frames of 10 ms, 10 of 40 ms: the 99th percentile is still 10 ms,
        // the 99.9th is 40 ms.
        let mut times = vec![10_000u32; 990];
        times.extend([40_000u32; 10]);
        let h = hist_of(&times);
        assert!((percentile_ms(&h, 1000, 0.5) - 10.05).abs() < 1e-9);
        assert!((percentile_ms(&h, 1000, 0.99) - 10.05).abs() < 1e-9);
        assert!((percentile_ms(&h, 1000, 0.999) - 40.05).abs() < 1e-9);
        let total: u64 = times.iter().map(|&t| u64::from(t)).sum();
        let line = text(&h, 1000, total, [0, 0, 40_000], 2000).unwrap();
        assert!(line.contains("1000 title frames"), "{line}");
        assert!(line.contains("0.1% low 25.0 fps"), "{line}");
        assert!(line.contains("presented 194.2 pictures/s"), "{line}");
        assert_eq!(text(&h, 1, total, [0; 3], 0), None);
    }

    #[test]
    fn slow_frames_land_in_the_last_bucket() {
        assert_eq!(bucket(0), 0);
        assert_eq!(bucket(49), 0);
        assert_eq!(bucket(50), 1);
        assert_eq!(bucket(u32::MAX), BUCKETS - 1);
    }

    #[test]
    fn window_lows_are_the_rates_of_its_slowest_frames() {
        // 1000 frames: the 99.9th percentile is the 999th (index 998).
        let mut w = vec![8_000u32; 998];
        w.extend([50_000, 50_000]);
        w.sort_unstable();
        let (one, point_one) = lows(&w);
        assert!((one - 125.0).abs() < 1e-6);
        assert!((point_one - 20.0).abs() < 1e-6);
        assert_eq!(lows(&[]), (0.0, 0.0));
    }
}
