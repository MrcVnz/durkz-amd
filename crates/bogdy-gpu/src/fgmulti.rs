//! V3.0 C ("a tope"): FSR frame generation past 2x, experimental, off by
//! default (`bogdy_core::fgmulti` reads the switches; nothing here runs while
//! both are off: [`begin`] gives `None` and [`crate::dlssfg`] goes the way it
//! always went).
//!
//! Two ways, never both (the own one wins where both are asked for):
//!
//! - **FSR's own count** (`BOGDY_FSR_FG_GENERATED=2|3`): the generation is
//!   dispatched with `numGeneratedFrames` 2 or 3 and as many outputs
//!   (`ffx_framegeneration.h`, `outputs[4]`). AMD documents one frame, so
//!   whether its runtime honours more is found out in the run ([`Native`]):
//!   a call it refuses is made again with one output at once and the count
//!   drops to one for the run; a call it accepts is checked on the card for a
//!   while (the extra outputs are filled with the title's picture first, and a
//!   small pass counts, on a 64x36 grid, where they differ from it and from the
//!   first output). Only frames with movement in them decide. Until it is
//!   decided only the first output is shown (2x).
//! - **The engine's own 3x/4x** (`BOGDY_FG_OWN_MULTI=1`): FSR generates the
//!   frame in the middle as always, and the frames at 1/3 and 2/3 (3x) or 1/4
//!   and 3/4 (4x) are warped by a compute pass of ours from FSR's middle frame
//!   (towards the older frame) and from the title's own picture (towards the
//!   newer one) with the title's motion vectors (the ones FSR is given, as it
//!   reads them: from the newer frame to the older). The interface: where the
//!   title presents it as a plane of its own, the planes are drawn over every
//!   picture shown anyway; where not, the colour without the interface
//!   (`crate::hudless`, `BOGDY_FSR_HUDLESS=1`) is warped and the interface is
//!   kept where the title's picture has it. With neither, or under the base
//!   rate (`BOGDY_FG_OWN_MULTI_MIN_FPS`, 40; back on 10 % above going off), only
//!   FSR's middle frame is shown (2x). Depth is not used (no disocclusion
//!   handling: the warp takes the older side's sample where a place is hidden).
//!   The engine's `MVFG` of other forks (GPL-3.0, `references\larp`) was read for
//!   the vectors' convention; none of its code is used.
//!
//! Measured and logged every 5 s while either is on: pictures of ours made and
//! shown, shown more than 2 ms after their time, let go before shown, frames
//! held at 2x by the base rate or for no interface path, and the card's time of
//! FSR's dispatch and of our passes (timestamps).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::host::transition;

/// The switches, read once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Config {
    pub fsr_generated: u32,
    pub own: bool,
    pub min_fps: f32,
}

impl Config {
    fn from_text(fsr: Option<&str>, own: Option<&str>, min_fps: Option<&str>) -> Config {
        use bogdy_core::fgmulti as m;
        Config {
            fsr_generated: m::parse_fsr_generated(fsr),
            own: m::parse_own_multi(own),
            min_fps: m::parse_min_fps(min_fps),
        }
    }

    /// Either way is asked for.
    fn active(&self) -> bool {
        self.own || self.fsr_generated > 1
    }

    /// The most frames generated per frame of the title FSR is offered with.
    fn offer(&self) -> u32 {
        bogdy_core::fgmulti::most_generated(self.fsr_generated, self.own)
    }
}

/// The switches as they stand now: [`base_config`], with the own way on while
/// the "Bogdy" generator (V3.1 C, experimental) is chosen and runs
/// ([`crate::dlssfg::bogdy_runs`]). Without Bogdy it is [`base_config`], as in V3.0.
fn config() -> Config {
    let mut c = base_config();
    if !c.own && crate::dlssfg::bogdy_runs() {
        c.own = true;
    }
    c
}

/// Whether the own way runs for the "Bogdy" generator (not the V3.0 C switch).
fn bogdy() -> bool {
    !base_config().own && crate::dlssfg::bogdy_runs()
}

/// The multiplier the last frame showed (0: none of ours yet).
static SHOWN_NOW: AtomicU32 = AtomicU32::new(0);

/// For the overlay and the menu: what the last frame showed, e.g. `4x Experimental`
/// or `2x FSR (Experimental, base under 30 fps)`.
pub(crate) fn shown_label() -> String {
    label_for(SHOWN_NOW.load(Relaxed), bogdy(), config().min_fps)
}

fn label_for(shown: u32, bogdy: bool, min_fps: f32) -> String {
    match shown {
        0 | 1 | 2 if bogdy => format!("2x FSR (Experimental, base under {min_fps:.0} fps)"),
        0 | 1 | 2 => "2x FSR".to_owned(),
        n if bogdy => format!("{n}x Experimental"),
        n => format!("{n}x FSR"),
    }
}

fn base_config() -> Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    *CONFIG.get_or_init(|| {
        use bogdy_core::fgmulti as m;
        let var = |name| bogdy_core::switches::var(name);
        let c = Config::from_text(
            var(m::FSR_GENERATED_VAR).as_deref(),
            var(m::OWN_MULTI_VAR).as_deref(),
            var(m::OWN_MIN_FPS_VAR).as_deref(),
        );
        if c.active() {
            tracing::warn!(
                fsr_generated = c.fsr_generated,
                own = c.own,
                min_fps = c.min_fps,
                "frame generation past 2x (V3.0 C, experimental; BOGDY_FSR_FG_GENERATED, BOGDY_FG_OWN_MULTI, \
                 BOGDY_FG_OWN_MULTI_MIN_FPS): up to {}x offered. {}",
                c.offer() + 1,
                m::warning(false)
            );
        } else {
            tracing::info!("frame generation past 2x: off (BOGDY_FSR_FG_GENERATED=1, BOGDY_FG_OWN_MULTI off)");
        }
        c
    })
}

/// The most frames FSR is offered with per frame of the title (1 by default).
pub(crate) fn fsr_offer() -> u32 {
    config().offer()
}

/// The most taken now of `offer`: 1 once FSR's runtime was found not to
/// honour more than one output (and the own way is not on).
pub(crate) fn live_most(offer: u32) -> u32 {
    let c = config();
    if bogdy() {
        // V3.1 C: FSR's offer may have been taken before the choice was read.
        return offer.max(c.offer());
    }
    if !c.active() || c.own {
        return offer;
    }
    if state().native == Native::Refused {
        offer.min(1)
    } else {
        offer
    }
}

/// Makes our passes on a thread of its own, once: their making takes over a second, which the title would stand still
/// for at its first frame in the world.
pub(crate) fn prepare() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if config().own || bogdy() {
        ONCE.call_once(|| {
            let _ = std::thread::Builder::new().name("bogdy-fg-passes".into()).spawn(|| Gpu::get().is_some());
        });
    }
}

/// The settings menu's note while more than one frame is asked for.
pub(crate) fn status_note(asked: u32) -> String {
    let c = config();
    if asked < 2 || !c.active() {
        return String::new();
    }
    let how = if bogdy() {
        format!(
            "Experimental 3x/4x (FSR + warp) from a {:.0} fps base, 2x under it; showing {}",
            c.min_fps,
            shown_label()
        )
    } else if c.own {
        format!("own 3x/4x (FSR + warp), from {:.0} fps base", c.min_fps)
    } else {
        match state().native {
            Native::Testing { .. } => {
                "FSR asked for more frames: being checked (2x meanwhile)".to_owned()
            }
            Native::Honoured => "FSR gives more frames".to_owned(),
            Native::Refused => "FSR does not give more frames: 2x".to_owned(),
        }
    };
    format!(" Past 2x: {how}. {}", bogdy_core::fgmulti::warning(false))
}

// ---------------------------------------------------------------- the check of FSR's count

/// Probe frames with movement in them that decide, and how many of them must
/// show the extra output written.
const PROBE_DECIDE: u32 = 8;
const PROBE_HONOURED: u32 = 6;
/// Probe readings after which, still undecided (a still picture all along), the
/// count is taken as not honoured.
const PROBE_MOST: u32 = 600;
/// The probe's grid and the samples that must differ for "differs" (1 %).
const GRID: [u32; 2] = [64, 36];
const DIFFERS: u32 = GRID[0] * GRID[1] / 100;

/// Whether FSR's runtime honours more than one generated frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Native {
    /// Probe readings so far, of them with movement, and of those with the
    /// extra output written and unlike the first.
    Testing {
        readings: u32,
        moving: u32,
        written: u32,
    },
    Honoured,
    Refused,
}

impl Native {
    const START: Native = Native::Testing {
        readings: 0,
        moving: 0,
        written: 0,
    };

    /// One probe reading: samples where the first output differs from the
    /// title's picture (`first`), where the second differs from the title's
    /// picture it was filled with (`second`) and from the first (`apart`).
    fn observe(self, first: u32, second: u32, apart: u32) -> Native {
        let Native::Testing {
            mut readings,
            mut moving,
            mut written,
        } = self
        else {
            return self;
        };
        readings += 1;
        if first > DIFFERS {
            moving += 1;
            if second > DIFFERS && apart > DIFFERS {
                written += 1;
            }
        }
        if moving >= PROBE_DECIDE {
            if written >= PROBE_HONOURED {
                Native::Honoured
            } else {
                Native::Refused
            }
        } else if readings >= PROBE_MOST {
            Native::Refused
        } else {
            Native::Testing {
                readings,
                moving,
                written,
            }
        }
    }
}

/// FSR's runtime refused a dispatch with more than one output (`why`): one for
/// the rest of the run. Called by [`crate::fsrfg`], which dispatches again
/// with one at once.
pub(crate) fn native_refused(why: &str) {
    let mut s = state();
    if s.native != Native::Refused {
        s.native = Native::Refused;
        tracing::warn!(
            "frame generation past 2x: FSR's runtime refused more than one generated frame ({why}); one for the rest of the run (2x)"
        );
    }
}

// ---------------------------------------------------------------- the plan of a frame

/// Where a warp reads from: one of our generated pictures, or the title's own
/// picture (its colour without the interface where there is one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Source {
    Slot(usize),
    Title,
}

/// One picture warped by us into generated slot `to`, from `from` at time `s`
/// to time `t` (0 the older frame of the title, 1 the newer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Extra {
    pub to: usize,
    pub from: Source,
    pub s: f32,
    pub t: f32,
    /// Morelarpvnz-AMD: the slot that still has FSR's middle picture. With the title's older
    /// picture and the depths the picture is made between the title's two (`between` in
    /// [`SOURCE`]), this one a help; else warped from `from` alone.
    pub middle: Option<usize>,
}

/// What a frame of the title generates and shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plan {
    /// The generated slot FSR writes its (first) frame into.
    pub fsr_slot: usize,
    /// More FSR outputs, in the slots after `fsr_slot`.
    pub native: usize,
    /// The extra outputs are filled with the title's picture first and checked.
    pub probe: bool,
    /// Our warps, in order.
    pub extras: Vec<Extra>,
    /// The generated pictures shown, in time order: (time as numerator,
    /// denominator, slot).
    pub shown: Vec<(u32, u32, usize)>,
}

impl Plan {
    /// As always: FSR's one frame, in the middle.
    pub(crate) fn standard() -> Plan {
        Plan {
            fsr_slot: 0,
            native: 0,
            probe: false,
            extras: Vec::new(),
            shown: vec![(1, 2, 0)],
        }
    }

    fn middle_only(each: u32) -> Plan {
        let slot = usize::from(each >= 2);
        Plan {
            fsr_slot: slot,
            shown: vec![(1, 2, slot)],
            ..Plan::standard()
        }
    }
}

/// How a frame goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Standard,
    Native(Native),
    /// `ready`: over the base rate, with a path for the interface and our pass made.
    Own {
        ready: bool,
    },
}

/// The plan of a frame with `each` generated slots (1 to 3).
pub(crate) fn plan_for(each: u32, mode: Mode) -> Plan {
    let each = each.clamp(1, 3);
    match mode {
        Mode::Native(native) if each >= 2 && native != Native::Refused => {
            let probe = native != Native::Honoured;
            let shown = if probe {
                vec![(1, 2, 0)]
            } else {
                (0..each).map(|k| (k + 1, each + 1, k as usize)).collect()
            };
            Plan {
                fsr_slot: 0,
                native: (each - 1) as usize,
                probe,
                extras: Vec::new(),
                shown,
            }
        }
        Mode::Own { ready: true } if each == 2 => Plan {
            fsr_slot: 1,
            native: 0,
            probe: false,
            // The 1/3 frame from FSR's middle one first, then the slot it was in
            // takes the 2/3 frame from the title's picture.
            extras: vec![
                Extra {
                    to: 0,
                    from: Source::Slot(1),
                    s: 0.5,
                    t: 1.0 / 3.0,
                    middle: Some(1),
                },
                Extra {
                    to: 1,
                    from: Source::Title,
                    s: 1.0,
                    t: 2.0 / 3.0,
                    // (FSR's picture is in the slot written.)
                    middle: None,
                },
            ],
            shown: vec![(1, 3, 0), (2, 3, 1)],
        },
        Mode::Own { ready: true } if each == 3 => Plan {
            fsr_slot: 1,
            native: 0,
            probe: false,
            extras: vec![
                Extra {
                    to: 0,
                    from: Source::Slot(1),
                    s: 0.5,
                    t: 0.25,
                    middle: Some(1),
                },
                Extra {
                    to: 2,
                    from: Source::Title,
                    s: 1.0,
                    t: 0.75,
                    middle: Some(1),
                },
            ],
            shown: vec![(1, 4, 0), (2, 4, 1), (3, 4, 2)],
        },
        Mode::Own { .. } => Plan::middle_only(each),
        _ => Plan::standard(),
    }
}

/// When the generated pictures `shown` (time order) and the title's own are
/// shown, for frames of the title `interval` apart: the first's time from the
/// older frame (the step an even start waits), each one's offset from the
/// first, and the title's own picture's offset from the first.
pub(crate) fn timeline(
    interval: Duration,
    shown: &[(u32, u32, usize)],
) -> (Duration, Vec<(Duration, usize)>, Duration) {
    let nanos = interval.as_nanos();
    let at = |n: u32, d: u32| nanos * u128::from(n) / u128::from(d.max(1));
    let dur = |n: u128| Duration::from_nanos(u64::try_from(n).unwrap_or(u64::MAX));
    let Some(&(n0, d0, _)) = shown.first() else {
        return (Duration::ZERO, Vec::new(), interval);
    };
    let first = at(n0, d0);
    let offsets = shown
        .iter()
        .map(|&(n, d, slot)| (dur(at(n, d).saturating_sub(first)), slot))
        .collect();
    (dur(first), offsets, dur(nanos.saturating_sub(first)))
}

/// The own way's base-rate gate, with a 10 % band so it does not flicker.
fn gate(on: bool, base_fps: f64, min_fps: f32) -> bool {
    let min = f64::from(min_fps);
    if on {
        base_fps >= min * 0.9
    } else {
        base_fps >= min
    }
}

// ---------------------------------------------------------------- state and measures

const SLOTS: usize = 8;
const STAMPS: u32 = 4;
/// Bytes of a slot's read-back: four timestamps and four counts.
const SLOT_BYTES: u64 = 8 * STAMPS as u64 + 16;

#[derive(Clone, Copy)]
struct Pending {
    value: u64,
    probe: bool,
    own: bool,
}

#[derive(Default)]
struct Stats {
    frames: u64,
    made: u64,
    shown: u64,
    late: u64,
    dropped: u64,
    /// Frames whose pictures had too much guessed in them and were left at 2x by the card.
    held_guessed: u64,
    held_fps: u64,
    held_hud: u64,
    fsr_us: Vec<u32>,
    own_us: Vec<u32>,
    /// How late our pictures were shown, and how long showing one took (microseconds).
    late_us: Vec<u32>,
    present_us: Vec<u32>,
}

struct State {
    native: Native,
    own_on: bool,
    slots: [Option<Pending>; SLOTS],
    next: usize,
    stats: Stats,
    since: Option<Instant>,
    decided_said: bool,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: Mutex<State> = Mutex::new(State {
        native: Native::START,
        own_on: false,
        slots: [None; SLOTS],
        next: 0,
        stats: Stats {
            frames: 0,
            made: 0,
            shown: 0,
            late: 0,
            dropped: 0,
            held_guessed: 0,
            held_fps: 0,
            held_hud: 0,
            fsr_us: Vec::new(),
            own_us: Vec::new(),
            late_us: Vec::new(),
            present_us: Vec::new(),
        },
        since: None,
        decided_said: false,
    });
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// A picture of slot `slot` waiting to be shown was let go (the title's next
/// frame came first).
pub(crate) fn note_dropped(slot: usize) {
    let _ = slot;
    if config().active() {
        state().stats.dropped += 1;
    }
}

/// A waiting picture (`slot`: generated, `None`: the title's) was shown `late`
/// after its time.
pub(crate) fn note_shown(slot: Option<usize>, late: Duration) {
    if slot.is_none() || !config().active() {
        return;
    }
    let mut s = state();
    s.stats.shown += 1;
    s.stats.late_us.push(u32::try_from(late.as_micros()).unwrap_or(u32::MAX));
    if late > Duration::from_millis(2) {
        s.stats.late += 1;
    }
}

/// How long showing one of our pictures took (the present call).
pub(crate) fn note_present(slot: Option<usize>, took: Duration) {
    if slot.is_none() || !config().active() {
        return;
    }
    state().stats.present_us.push(u32::try_from(took.as_micros()).unwrap_or(u32::MAX));
}

/// The 5 s line, from `s` (its counts are reset).
fn report(s: &mut State, now: Instant) {
    let since = *s.since.get_or_insert(now);
    if now.saturating_duration_since(since) < Duration::from_secs(5) {
        return;
    }
    s.since = Some(now);
    let st = std::mem::take(&mut s.stats);
    if st.frames == 0 {
        return;
    }
    let median = |mut v: Vec<u32>| {
        if v.is_empty() {
            return 0.0;
        }
        let at = v.len() / 2;
        f64::from(*v.select_nth_unstable(at).1) / 1e3
    };
    tracing::info!(
        frames = st.frames,
        made = st.made,
        shown = st.shown,
        late = st.late,
        dropped = st.dropped,
        held_for_guesses = st.held_guessed,
        held_for_base_rate = st.held_fps,
        held_for_no_interface_path = st.held_hud,
        fsr_gpu_ms = median(st.fsr_us),
        own_gpu_ms = median(st.own_us),
        late_ms = median(st.late_us),
        present_ms = median(st.present_us),
        native = ?s.native,
        ring_waits = RING_WAITS.load(Relaxed),
        "frame generation past 2x, last 5 s: pictures of ours made / shown / late (>2 ms) / let go; frames held at 2x; \
         card time (median) of FSR's dispatch and of our passes; median lateness of ours and of a present call; waits for a set of views still on the card (since the start)"
    );
}

/// Audit B/C 10: waits for a set of views whose frame was still on the card
/// ([`Gpu::views`]), since the start.
static RING_WAITS: AtomicU64 = AtomicU64::new(0);

/// Reads the finished slots' timestamps and counts.
fn collect(s: &mut State, gpu: &Gpu, completed: u64) {
    for i in 0..SLOTS {
        let Some(p) = s.slots[i] else { continue };
        if p.value > completed {
            continue;
        }
        s.slots[i] = None;
        // SAFETY: a mapped read-back buffer the card wrote before `completed`.
        let read = |offset: u64| unsafe {
            gpu.mapped
                .add((i as u64 * SLOT_BYTES + offset) as usize)
                .cast::<u64>()
                .read_volatile()
        };
        let ticks = |a: u64, b: u64| {
            let (ta, tb) = (read(a * 8), read(b * 8));
            let us = tb.saturating_sub(ta).saturating_mul(1_000_000) / gpu.frequency.max(1);
            u32::try_from(us).unwrap_or(u32::MAX)
        };
        s.stats.fsr_us.push(ticks(0, 1));
        if p.own {
            s.stats.own_us.push(ticks(2, 3));
            if !p.probe && read(8 * u64::from(STAMPS)) & 1 == 1 {
                s.stats.held_guessed += 1;
            }
        }
        if p.probe {
            let counts = read(8 * u64::from(STAMPS));
            let counts2 = read(8 * u64::from(STAMPS) + 8);
            let first = (counts & 0xffff_ffff) as u32;
            let (second, apart) = ((counts2 & 0xffff_ffff) as u32, (counts2 >> 32) as u32);
            let was = s.native;
            s.native = s.native.observe(first, second, apart);
            if was != s.native && !matches!(s.native, Native::Testing { .. }) && !s.decided_said {
                s.decided_said = true;
                if s.native == Native::Honoured {
                    tracing::warn!(
                        first,
                        second,
                        apart,
                        "frame generation past 2x: FSR's runtime writes the extra generated frames; they are shown"
                    );
                } else {
                    tracing::warn!(
                        first,
                        second,
                        apart,
                        ?was,
                        "frame generation past 2x: FSR's runtime does not write the extra generated frames (or no \
                         movement was seen to tell); one for the rest of the run (2x)"
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------- a frame

/// A frame's part of ours, from [`begin`] to [`finish`].
pub(crate) struct Frame {
    pub plan: Plan,
    slot: Option<usize>,
    value: u64,
    gpu: Option<&'static Gpu>,
    /// The fence `value` is signalled on: a set of views is reused only once
    /// the frame that last used it has run ([`Gpu::views`], audit B/C 10).
    fence: Option<ID3D12Fence>,
}

/// What our passes read.
pub(crate) struct Inputs<'a> {
    /// The title's picture (ours, kept), read by shaders outside the pixel stage.
    pub kept: &'a ID3D12Resource,
    /// The title's picture before it, at `rest`; none after a cut or a new size.
    pub earlier: Option<&'a ID3D12Resource>,
    /// Our generated pictures, at `rest`.
    pub generated: &'a [ID3D12Resource],
    pub rest: D3D12_RESOURCE_STATES,
    /// The colour without the interface, read by shaders outside the pixel stage.
    pub hudless: Option<&'a ID3D12Resource>,
    /// Our copy of the motion vectors (read outside the pixel stage), the part
    /// used, and their scale to pixels of that part.
    pub vectors: &'a ID3D12Resource,
    pub vectors_size: [u32; 2],
    pub vectors_scale: [f32; 2],
    /// Our copy of the depth (read outside the pixel stage), the part used, and
    /// whether nearer is larger.
    pub depth: Option<(&'a ID3D12Resource, [u32; 2], bool)>,
    /// The same of the frame before, and the two frames' jitter in render pixels (this one's first).
    pub depth_before: Option<&'a ID3D12Resource>,
    pub jitter: [[f32; 2]; 2],
    /// [`SOURCE`]'s `back` ([`crate::dlssfg::View::back_to`]); None: the camera is not known.
    pub back: Option<[[f32; 4]; 3]>,
    /// The same the other way: from the frame before to this one.
    pub forth: Option<[[f32; 4]; 3]>,
}

/// The start of a frame given to FSR with `each` generated slots, at a base
/// rate of `base_fps`; `interface`: the interface is a plane apart or there is
/// a colour without it; `vectors`: the motion vectors' format; `completed`: our
/// fence's value now; `value`: the value the frame's list will signal on
/// `fence`. None while both ways are off (the default): the frame goes as always.
pub(crate) fn begin(
    each: u32,
    base_fps: f64,
    interface: bool,
    vectors: DXGI_FORMAT,
    completed: u64,
    value: u64,
    fence: Option<&ID3D12Fence>,
) -> Option<Frame> {
    let c = config();
    if !c.active() {
        return None;
    }
    let gpu = Gpu::get();
    let mut s = state();
    if let Some(gpu) = gpu {
        collect(&mut s, gpu, completed);
    }
    report(&mut s, Instant::now());
    s.stats.frames += 1;
    let mode = if c.own {
        let was = s.own_on;
        let by_bogdy = bogdy();
        s.own_on = if by_bogdy {
            bogdy_core::fgmulti::bogdy_full(was, base_fps, c.min_fps)
        } else {
            gate(was, base_fps, c.min_fps)
        };
        if by_bogdy && was != s.own_on && each >= 2 {
            // V3.1 C: one clear line at each change, so a run's log shows it.
            if s.own_on {
                tracing::warn!(
                    base_fps = format_args!("{base_fps:.1}"),
                    "frame generation, Experimental: base rate {base_fps:.1} fps, back over {:.0}: {}x",
                    c.min_fps * 1.1,
                    each + 1
                );
            } else {
                tracing::warn!(
                    base_fps = format_args!("{base_fps:.1}"),
                    "frame generation, Experimental: base rate {base_fps:.1} fps, under {:.0}: 2x (FSR's frame) until it is back over {:.0}",
                    c.min_fps,
                    c.min_fps * 1.1
                );
            }
        }
        let vectors_ok = typed(vectors).is_some();
        if each >= 2 && !s.own_on {
            s.stats.held_fps += 1;
        } else if each >= 2 && !interface {
            s.stats.held_hud += 1;
        }
        if each >= 2 && !vectors_ok {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    format = vectors.0,
                    "frame generation past 2x: the motion vectors' format is not read by our warp; 2x"
                );
            }
        }
        Mode::Own {
            ready: s.own_on && interface && vectors_ok && gpu.is_some(),
        }
    } else {
        if gpu.is_none() && s.native != Native::Refused {
            s.native = Native::Refused;
            tracing::warn!(
                "frame generation past 2x: our check pass could not be made, FSR's extra frames cannot be checked; 2x"
            );
        }
        Mode::Native(s.native)
    };
    let plan = plan_for(each, mode);
    SHOWN_NOW.store(plan.shown.len() as u32 + 1, Relaxed);
    // A read-back slot whose last frame has run (else this frame is not measured).
    let slot = gpu.and_then(|_| {
        let i = s.next % SLOTS;
        s.next = s.next.wrapping_add(1);
        s.slots[i].is_none().then_some(i)
    });
    if let Some(i) = slot {
        s.slots[i] = Some(Pending {
            value,
            probe: plan.probe,
            own: !plan.extras.is_empty(),
        });
    }
    Some(Frame {
        plan,
        slot,
        value,
        gpu,
        fence: fence.cloned(),
    })
}

impl Frame {
    /// The extra FSR outputs, in `generated`.
    pub(crate) fn native_outputs<'a>(
        &self,
        generated: &'a [ID3D12Resource],
    ) -> &'a [ID3D12Resource] {
        let from = (self.plan.fsr_slot + 1).min(generated.len());
        let to = (from + self.plan.native).min(generated.len());
        &generated[from..to]
    }

    /// Before the generation: under the check, the extra outputs (at `rest`)
    /// take the title's picture (`kept`, read outside the pixel stage), so an
    /// output the runtime does not write is told apart.
    pub(crate) fn before_generate(
        &self,
        list: &ID3D12GraphicsCommandList,
        kept: &ID3D12Resource,
        generated: &[ID3D12Resource],
        rest: D3D12_RESOURCE_STATES,
    ) {
        if !self.plan.probe {
            return;
        }
        let outputs = self.native_outputs(generated);
        // SAFETY: an open list of ours; textures in the states named.
        unsafe {
            list.ResourceBarrier(&[transition(
                kept,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            for o in outputs {
                list.ResourceBarrier(&[transition(o, rest, D3D12_RESOURCE_STATE_COPY_DEST)]);
                list.CopyResource(o, kept);
                list.ResourceBarrier(&[transition(o, D3D12_RESOURCE_STATE_COPY_DEST, rest)]);
            }
            list.ResourceBarrier(&[transition(
                kept,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )]);
        }
    }

    /// A timestamp (`0`/`1` around FSR's dispatch).
    pub(crate) fn stamp(&self, list: &ID3D12GraphicsCommandList, which: u32) {
        if let (Some(gpu), Some(slot)) = (self.gpu, self.slot) {
            // SAFETY: an open list; our query heap.
            unsafe {
                list.EndQuery(
                    &gpu.queries,
                    D3D12_QUERY_TYPE_TIMESTAMP,
                    slot as u32 * STAMPS + which.min(STAMPS - 1),
                )
            };
        }
    }

    /// After the generation, with the generated pictures back at rest: the
    /// check's counts, our warps (none where `halves` made the pictures, [`Frame::halves`]),
    /// the timestamps resolved. Every texture is
    /// left in the state it came in.
    pub(crate) fn after_generate(
        &self,
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        i: &Inputs,
        halves: &dyn Fn() -> bool,
    ) {
        let Some(gpu) = self.gpu else { return };
        let size = dims(i.kept);
        let npsr = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let float = matches!(
            format_of(i.kept),
            DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R32G32B32A32_FLOAT
        );
        let (ui_min, differs_min) = if float {
            (0.02f32, 0.01f32)
        } else {
            (2.5 / 255.0, 1.5 / 255.0)
        };
        // SAFETY: an open list of ours; live textures in the states named,
        // our heap, pipelines and buffers.
        unsafe {
            list.SetDescriptorHeaps(&[Some(gpu.heap.clone())]);
            list.SetComputeRootSignature(&gpu.root);
            list.SetComputeRootUnorderedAccessView(2, gpu.counts.GetGPUVirtualAddress());
            if let (true, Some(slot)) = (self.plan.probe, self.slot) {
                let outputs = self.native_outputs(i.generated);
                let first = &i.generated[self.plan.fsr_slot];
                if let Some(second) = outputs.first() {
                    let at = slot as u64 * 16;
                    // (Buffers rest in the common state and are promoted by the copy.)
                    list.CopyBufferRegion(&gpu.counts, at, &gpu.zeros, 0, 16);
                    list.ResourceBarrier(&[transition(
                        &gpu.counts,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    )]);
                    list.ResourceBarrier(&[
                        transition(first, i.rest, npsr),
                        transition(second, i.rest, npsr),
                    ]);
                    list.SetPipelineState(&gpu.probe);
                    for (src, prev, field) in [(first, first, 0u64), (second, first, 8)] {
                        let table = gpu.views(host, [src, i.kept, prev, i.vectors, i.vectors], first, self.value, self.fence.as_ref());
                        list.SetComputeRootDescriptorTable(0, table);
                        let c = constants(
                            size,
                            i.vectors_size,
                            i.vectors_scale,
                            0.0,
                            0.0,
                            0,
                            (at + field) as u32,
                            ui_min,
                            differs_min,
                        );
                        list.SetComputeRoot32BitConstants(1, c.len() as u32, c.as_ptr().cast(), 0);
                        list.Dispatch(GRID[0].div_ceil(8), GRID[1].div_ceil(8), 1);
                    }
                    list.ResourceBarrier(&[
                        transition(first, npsr, i.rest),
                        transition(second, npsr, i.rest),
                    ]);
                    list.ResourceBarrier(&[transition(
                        &gpu.counts,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    )]);
                    list.CopyBufferRegion(
                        &gpu.back,
                        slot as u64 * SLOT_BYTES + 8 * u64::from(STAMPS),
                        &gpu.counts,
                        at,
                        16,
                    );
                }
            }
            self.stamp(list, 2);
            let halved = halves();
            // (FSR's dispatches leave their own.)
            list.SetDescriptorHeaps(&[Some(gpu.heap.clone())]);
            list.SetComputeRootSignature(&gpu.root);
            list.SetComputeRootUnorderedAccessView(2, gpu.counts.GetGPUVirtualAddress());
            if !self.plan.extras.is_empty() && !halved {
                // Where the interface is no plane: the title's colour without it is warped.
                let plain = i.hudless.unwrap_or(i.kept);
                let flags = u32::from(i.hudless.is_some());
                // The title's two pictures with both depths. (With the interface in the
                // picture the older one's would move with the scene: one source.)
                let two = i.earlier.zip(i.depth).zip(i.depth_before).filter(|_| i.hudless.is_none()).and_then(
                    |((older, (depth, part, near_is_one)), depth_before)| {
                        depth_view(format_of(depth))?;
                        Some((older, depth, depth_before, part, near_is_one, gpu.grid(host, 0, i.vectors_size)?, gpu.grid(host, 1, i.vectors_size)?, gpu.grid(host, 2, i.vectors_size)?))
                    },
                );
                // Where the newer frame's points are at time `t`, by depth, into `grid`.
                let splat = |grid: &ID3D12Resource, to: &ID3D12Resource, depth: &ID3D12Resource, c: &[u32; CONSTANTS]| {
                    list.SetComputeRootUnorderedAccessView(2, grid.GetGPUVirtualAddress());
                    let table = gpu.views(host, [i.kept, i.kept, i.kept, i.vectors, depth], to, self.value, self.fence.as_ref());
                    list.SetComputeRootDescriptorTable(0, table);
                    list.SetComputeRoot32BitConstants(1, c.len() as u32, c.as_ptr().cast(), 0);
                    let written = written(grid);
                    list.ResourceBarrier(std::slice::from_ref(&written));
                    list.SetPipelineState(&gpu.wipe);
                    let groups = (i.vectors_size[0] * i.vectors_size[1]).div_ceil(64);
                    list.Dispatch(groups.min(1024), groups.div_ceil(1024), 1);
                    list.ResourceBarrier(std::slice::from_ref(&written));
                    list.SetPipelineState(&gpu.splat);
                    list.Dispatch(i.vectors_size[0].div_ceil(8), i.vectors_size[1].div_ceil(8), 1);
                    list.ResourceBarrier(std::slice::from_ref(&written));
                };
                // How the title darkens its corners, from its two pictures: twice, the second time closer.
                if let Some((older, _, depth_before, _, _, _, _, lights)) = &two {
                    let written = written(lights);
                    list.ResourceBarrier(&[transition(older, i.rest, npsr)]);
                    list.SetComputeRootUnorderedAccessView(4, lights.GetGPUVirtualAddress());
                    let table = gpu.views(host, [i.kept, *older, i.kept, i.vectors, *depth_before], &i.generated[self.plan.extras[0].to], self.value, self.fence.as_ref());
                    list.SetComputeRootDescriptorTable(0, table);
                    for near in [0.15f32, 0.05] {
                        let c = constants(size, i.vectors_size, i.vectors_scale, near, 0.0, 0, 0, ui_min, differs_min);
                        list.SetComputeRoot32BitConstants(1, c.len() as u32, c.as_ptr().cast(), 0);
                        list.SetPipelineState(&gpu.lens);
                        list.Dispatch(160 / 8, 90u32.div_ceil(8), 1);
                        list.ResourceBarrier(std::slice::from_ref(&written));
                        list.SetPipelineState(&gpu.lens_solve);
                        list.Dispatch(1, 1, 1);
                        list.ResourceBarrier(std::slice::from_ref(&written));
                    }
                    list.ResourceBarrier(&[transition(older, npsr, i.rest)]);
                }
                let mut middle_is_there = false;
                for e in &self.plan.extras {
                    let (Some(to), from) = (i.generated.get(e.to), e.from) else {
                        continue;
                    };
                    let src = match from {
                        Source::Slot(k) => i.generated.get(k),
                        Source::Title => Some(plain),
                    };
                    let Some(src) = src else { continue };
                    let middle = e.middle.filter(|_| two.is_some()).and_then(|k| i.generated.get(k));
                    // The two pictures it stands between, and their times.
                    let pair = two.as_ref().map(|(older, ..)| match middle {
                        Some(middle) if e.t < 0.5 => ([*older, middle], [0.0, 0.5]),
                        Some(middle) => ([middle, i.kept], [0.5, 1.0]),
                        None => ([*older, i.kept], [0.0, 1.0]),
                    });
                    let mut reads: Vec<&ID3D12Resource> = Vec::new();
                    if let Some((pair, _)) = &pair {
                        reads.extend(pair.iter().filter(|p| **p != i.kept));
                    } else if !matches!(from, Source::Title) {
                        reads.push(src);
                    }
                    let mut before = vec![transition(to, i.rest, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)];
                    before.extend(reads.iter().map(|r| transition(r, i.rest, npsr)));
                    list.ResourceBarrier(&before);
                    let mut c = constants(size, i.vectors_size, i.vectors_scale, e.s, e.t, flags, 0, ui_min, differs_min);
                    if let (Some((_, depth, depth_before, [w, h], near_is_one, grid, half, lights)), Some((pair, times))) = (&two, &pair) {
                        let per = [0, 1].map(|k| i.vectors_size[k] as f32 / [*w, *h][k].max(1) as f32);
                        let [now, was] = i.jitter;
                        c[10] = [(*near_is_one, F_NEAR_IS_ONE), (times[0] == 0.0, F_FROM_OLDER), (times[1] == 1.0, F_TO_NEWER)]
                            .iter()
                            .map(|(on, flag)| if *on { *flag } else { 0 })
                            .sum();
                        c[14] = w & 0xffff | h << 16;
                        c[16..20].copy_from_slice(&[now[0] * per[0], now[1] * per[1], was[0], was[1]].map(f32::to_bits));
                        c[20..22].copy_from_slice(&times.map(f32::to_bits));
                        for (to, from) in c[24..36].iter_mut().zip(i.back.unwrap_or_default().iter().flatten()) {
                            *to = from.to_bits();
                        }
                        list.SetComputeRootUnorderedAccessView(3, half.GetGPUVirtualAddress());
                        if middle.is_some() && !middle_is_there {
                            let mut c = c;
                            c[9] = 0.5f32.to_bits();
                            splat(half, to, depth, &c);
                            middle_is_there = true;
                        }
                        splat(grid, to, depth, &c);
                        list.SetComputeRootUnorderedAccessView(4, lights.GetGPUVirtualAddress());
                        let table = gpu.views(host, [pair[1], pair[0], depth, i.vectors, depth_before], to, self.value, self.fence.as_ref());
                        list.SetComputeRootDescriptorTable(0, table);
                        // Where the light moved another way than the ground, by blocks; then the picture.
                        let lit = written(lights);
                        list.ResourceBarrier(std::slice::from_ref(&lit));
                        list.SetPipelineState(&gpu.light);
                        let groups = [size[0].div_ceil(BLOCK * 8), size[1].div_ceil(BLOCK * 8)];
                        list.Dispatch(groups[0], groups[1], 1);
                        list.ResourceBarrier(std::slice::from_ref(&lit));
                        list.SetPipelineState(&gpu.calm);
                        list.Dispatch(groups[0], groups[1], 1);
                        list.ResourceBarrier(std::slice::from_ref(&lit));
                        list.SetPipelineState(&gpu.between);
                    } else {
                        list.SetPipelineState(&gpu.warp);
                        let table = gpu.views(host, [src, i.kept, plain, i.vectors, i.vectors], to, self.value, self.fence.as_ref());
                        list.SetComputeRootDescriptorTable(0, table);
                        list.SetComputeRoot32BitConstants(1, c.len() as u32, c.as_ptr().cast(), 0);
                    }
                    list.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
                    let mut after = vec![transition(to, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, i.rest)];
                    after.extend(reads.iter().map(|r| transition(r, npsr, i.rest)));
                    list.ResourceBarrier(&after);
                }
            }
            self.stamp(list, 3);
            if let (Some(slot), false, false) = (self.slot, self.plan.extras.is_empty(), self.plan.probe) {
                // Whether they were held at 2x, for the log ([`HELD`]).
                let lights = (i.hudless.is_none() && i.earlier.is_some() && i.depth.is_some() && i.depth_before.is_some()).then(|| gpu.grid(host, 2, i.vectors_size)).flatten();
                let to = slot as u64 * SLOT_BYTES + 8 * u64::from(STAMPS);
                if halved {
                    list.CopyBufferRegion(&gpu.back, to, &gpu.zeros, 0, 4);
                } else if let Some(lights) = lights {
                    list.ResourceBarrier(&[transition(&lights, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                    list.CopyBufferRegion(&gpu.back, to, &lights, HELD, 4);
                    list.ResourceBarrier(&[transition(&lights, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                }
            }
            if let Some(slot) = self.slot {
                list.ResolveQueryData(
                    &gpu.queries,
                    D3D12_QUERY_TYPE_TIMESTAMP,
                    slot as u32 * STAMPS,
                    STAMPS,
                    &gpu.back,
                    slot as u64 * SLOT_BYTES,
                );
            }
        }
    }
}

impl Frame {
    /// The pictures at 1/4 and 3/4 made by FSR itself, by `context` (one apart from the one that made the middle
    /// picture): what it is given goes older picture, middle, newer, middle... as if the title ran twice as fast, so
    /// what it makes is the middle of each half. Our own passes moved the picture's pieces and left some of them
    /// doubled or torn where a car hid the road (kept frames: 46663 wrong pixels in nine scenes, 36147 so).
    /// `given`: what the middle picture was made from; `was`: the camera before (right, up, forward, position);
    /// `seed`: the last picture `context` was given is not the older one. Every texture is left in the state it came
    /// in. Err: not made, our passes do it.
    pub(crate) fn halves(
        &self,
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        i: &Inputs,
        context: &crate::fsrfg::Context,
        given: &crate::fsrfg::Frame,
        was: Option<[[f32; 3]; 4]>,
        seed: bool,
    ) -> Result<(), String> {
        let gpu = self.gpu.ok_or("no passes")?;
        let [first, last] = self.plan.extras.as_slice() else { return Err("not 4x".to_owned()) };
        if first.middle.is_none() || last.middle.is_none() || i.hudless.is_some() {
            return Err("not 4x with the interface apart".to_owned());
        }
        let ((older, (depth, part, near_is_one)), depth_before) =
            i.earlier.zip(i.depth).zip(i.depth_before).ok_or("no older picture")?;
        if part != i.vectors_size || depth_view(format_of(depth)).is_none() {
            return Err("the motion vectors have another size than the depth".to_owned());
        }
        let grid = gpu.grid(host, 1, i.vectors_size).ok_or("no grid")?;
        let [mid_vectors, mid_depth] = gpu.midway_inputs(i.vectors_size).ok_or("no textures")?;
        let (quarter, middle, three_quarters) =
            (&i.generated[first.to], &i.generated[self.plan.fsr_slot], &i.generated[last.to]);
        let (npsr, uav) = (D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let scale = given.vectors_scale.map(|v| if v == 0.0 { 0.5 } else { v * 0.5 });
        let was = was.unwrap_or([given.right, given.up, given.forward, given.position]);
        // SAFETY: an open list of ours; live textures in the states named, our heap, pipelines and buffers.
        let turn = |texture: &ID3D12Resource, from, to| unsafe { list.ResourceBarrier(&[transition(texture, from, to)]) };
        let make = |frame: crate::fsrfg::Frame, to: &ID3D12Resource| {
            let ours = frame.picture != i.kept;
            if ours {
                turn(frame.picture, i.rest, npsr);
            }
            turn(to, i.rest, uav);
            let made = context.generate(list, &crate::fsrfg::Frame { output: Some(to), frame_ms: given.frame_ms * 0.5, ..frame });
            turn(to, uav, i.rest);
            if ours {
                turn(frame.picture, npsr, i.rest);
            }
            made.map(|_| ())
        };
        let given = crate::fsrfg::Frame { extra_outputs: &[], hudless: None, reset: false, ..*given };
        #[cfg(test)]
        let mends = std::env::var_os("FG_NO_MEND").is_none();
        #[cfg(not(test))]
        let mends = true;
        // (The middle one before the halves are made of it.)
        if mends {
            self.mend(host, list, i, middle, 0.5, true);
        }
        if seed {
            // (What it makes of it is written over below.)
            let [right, up, forward, position] = was;
            make(
                crate::fsrfg::Frame {
                    picture: older, depth: depth_before, vectors_scale: scale, reset: true, right, up, forward, position, ..given
                },
                quarter,
            )?;
        }
        let mut c = constants(dims(i.kept), i.vectors_size, i.vectors_scale, 0.0, 0.5, if near_is_one { F_NEAR_IS_ONE } else { 0 }, 0, 0.0, 0.0);
        c[14] = part[0] & 0xffff | part[1] << 16;
        c[16..18].copy_from_slice(&i.jitter[0].map(f32::to_bits));
        for (to, from) in c[24..36].iter_mut().zip(i.back.unwrap_or_default().iter().flatten()) {
            *to = from.to_bits();
        }
        // SAFETY: as above.
        unsafe {
            list.SetDescriptorHeaps(&[Some(gpu.heap.clone())]);
            list.SetComputeRootSignature(&gpu.root);
            list.SetComputeRootUnorderedAccessView(2, grid.GetGPUVirtualAddress());
            let written = written(&grid);
            for (k, to) in [&mid_vectors, &mid_depth].into_iter().enumerate() {
                let table = gpu.views(host, [i.kept, i.kept, i.kept, i.vectors, depth], to, self.value, self.fence.as_ref());
                list.SetComputeRootDescriptorTable(0, table);
                c[10] |= if k == 1 { F_DEPTH } else { 0 };
                list.SetComputeRoot32BitConstants(1, c.len() as u32, c.as_ptr().cast(), 0);
                let groups = [i.vectors_size[0].div_ceil(8), i.vectors_size[1].div_ceil(8)];
                if k == 0 {
                    list.ResourceBarrier(std::slice::from_ref(&written));
                    list.SetPipelineState(&gpu.wipe);
                    let all = (i.vectors_size[0] * i.vectors_size[1]).div_ceil(64);
                    list.Dispatch(all.min(1024), all.div_ceil(1024), 1);
                    list.ResourceBarrier(std::slice::from_ref(&written));
                    list.SetPipelineState(&gpu.splat);
                    list.Dispatch(groups[0], groups[1], 1);
                    list.ResourceBarrier(std::slice::from_ref(&written));
                    list.SetPipelineState(&gpu.midway);
                }
                turn(to, npsr, uav);
                list.Dispatch(groups[0], groups[1], 1);
                turn(to, uav, npsr);
            }
        }
        // The camera halfway too, its turn as its place: with the turn already made, FSR took what stands still for
        // something moving and blurred it (only with a past of its own, so never right after a seed).
        #[cfg(test)]
        let was = if std::env::var_os("FG_TURN_DONE").is_some() { [given.right, given.up, given.forward, was[3]] } else { was };
        let halfway = std::array::from_fn(|k| (given.position[k] + was[3][k]) * 0.5);
        let [right, up, forward] = [(given.right, was[0]), (given.up, was[1]), (given.forward, was[2])].map(|(now, was)| {
            let sum: [f32; 3] = std::array::from_fn(|k| now[k] + was[k]);
            let long = sum.iter().map(|v| v * v).sum::<f32>().sqrt();
            if long > 1.0 { sum.map(|v| v / long) } else { now }
        });
        make(
            crate::fsrfg::Frame {
                picture: middle, vectors: &mid_vectors, depth: &mid_depth, vectors_scale: [1.0; 2], jitter: [0.0; 2], right, up, forward, position: halfway, ..given
            },
            quarter,
        )?;
        make(crate::fsrfg::Frame { vectors_scale: scale, ..given }, three_quarters)?;
        if mends {
            self.mend(host, list, i, quarter, 0.25, false);
            self.mend(host, list, i, three_quarters, 0.75, false);
        }
        Ok(())
    }
}

impl Frame {
    /// Draws what goes out of the picture between the title's two over `made`, one of the generated pictures, of time
    /// `t` ([`SOURCE`]'s `leaving` and `left`); `first`: of this frame's, the first. Nothing where the camera or a
    /// picture is missing.
    fn mend(&self, host: &crate::host::Host, list: &ID3D12GraphicsCommandList, i: &Inputs, made: &ID3D12Resource, t: f32, first: bool) {
        let (Some(gpu), Some(older), Some((depth, part, near_is_one)), Some(depth_before), Some(back), Some(forth)) =
            (self.gpu, i.earlier, i.depth, i.depth_before, i.back, i.forth)
        else {
            return;
        };
        if !read_and_written(host, format_of(made)) {
            return;
        }
        let grids = [3, 4].map(|k| gpu.grid(host, k, i.vectors_size));
        let [Some(matched), Some(leaves)] = &grids else { return };
        let (npsr, uav) = (D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let size = dims(i.kept);
        let set = |t: f32, camera: &[[f32; 4]; 3]| {
            let mut c = constants(size, i.vectors_size, i.vectors_scale, 0.0, t, if near_is_one { F_NEAR_IS_ONE } else { 0 }, 0, 0.0, 0.0);
            let per = [0, 1].map(|k| i.vectors_size[k] as f32 / part[k].max(1) as f32);
            c[14] = part[0] & 0xffff | part[1] << 16;
            let [now, was] = i.jitter;
            c[16..20].copy_from_slice(&[now[0] * per[0], now[1] * per[1], was[0], was[1]].map(f32::to_bits));
            for (to, from) in c[24..36].iter_mut().zip(camera.iter().flatten()) {
                *to = from.to_bits();
            }
            // SAFETY: an open list of ours with our root signature.
            unsafe { list.SetComputeRoot32BitConstants(1, c.len() as u32, c.as_ptr().cast(), 0) };
        };
        // SAFETY: an open list of ours; live textures in the states named, our heap, pipelines and buffers.
        unsafe {
            list.SetDescriptorHeaps(&[Some(gpu.heap.clone())]);
            list.SetComputeRootSignature(&gpu.root);
            list.ResourceBarrier(&[transition(made, i.rest, uav), transition(older, i.rest, npsr)]);
            let groups = i.vectors_size.map(|v| v.div_ceil(8));
            let all = (i.vectors_size[0] * i.vectors_size[1]).div_ceil(64);
            let points = |grid: &ID3D12Resource, pass: &ID3D12PipelineState| {
                let written = written(grid);
                list.SetComputeRootUnorderedAccessView(2, grid.GetGPUVirtualAddress());
                list.ResourceBarrier(std::slice::from_ref(&written));
                list.SetPipelineState(&gpu.wipe);
                list.Dispatch(all.min(1024), all.div_ceil(1024), 1);
                list.ResourceBarrier(std::slice::from_ref(&written));
                list.SetPipelineState(pass);
                list.Dispatch(groups[0], groups[1], 1);
                list.ResourceBarrier(std::slice::from_ref(&written));
            };
            list.SetComputeRootUnorderedAccessView(3, matched.GetGPUVirtualAddress());
            if first {
                let now = gpu.views(host, [i.kept, older, i.kept, i.vectors, depth], made, self.value, self.fence.as_ref());
                list.SetComputeRootDescriptorTable(0, now);
                set(0.0, &back);
                points(matched, &gpu.splat);
            }
            let was = gpu.views(host, [i.kept, older, depth, i.vectors, depth_before], made, self.value, self.fence.as_ref());
            list.SetComputeRootDescriptorTable(0, was);
            set(t, &forth);
            points(leaves, &gpu.leaving);
            list.SetComputeRootUnorderedAccessView(4, leaves.GetGPUVirtualAddress());
            list.SetPipelineState(&gpu.left);
            list.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
            list.ResourceBarrier(&[transition(made, uav, i.rest), transition(older, npsr, i.rest)]);
        }
    }
}

/// Whether a shader may read a picture of this format through the view it writes it by, as `over` does: not every card.
fn read_and_written(host: &crate::host::Host, format: DXGI_FORMAT) -> bool {
    static ASKED: Mutex<Vec<(DXGI_FORMAT, bool)>> = Mutex::new(Vec::new());
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, may)) = asked.iter().find(|(f, _)| *f == format) {
        return *may;
    }
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: typed(format).unwrap_or(format), ..Default::default() };
    // SAFETY: a plain query into a structure of the size named.
    let answered = unsafe {
        host.device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
    };
    let both = D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD.0 | D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0;
    let may = answered.is_ok() && support.Support2.0 & both == both;
    if !may {
        tracing::info!(format = format.0, "frame generation past 2x: what leaves the picture is left to FSR: this card cannot read the format it writes");
    }
    asked.push((format, may));
    may
}

/// Whether [`reduce`] can make smaller a frame's motion vectors and depth of these formats.
pub(crate) fn reduces(vectors: &ID3D12Resource, depth: &ID3D12Resource) -> bool {
    typed(format_of(vectors)).is_some() && depth_view(format_of(depth)).is_some() && Gpu::get().is_some()
}

/// Records the motion vectors and depth `from` (their part of `size` in use) into `to`, whole textures of `smaller`. All
/// rest where a shader reads them. The vectors keep their values: their scale is the caller's to change.
pub(crate) fn reduce(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    from: [&ID3D12Resource; 2],
    size: [u32; 2],
    to: [&ID3D12Resource; 2],
    smaller: [u32; 2],
    value: u64,
    fence: &ID3D12Fence,
) {
    let Some(gpu) = Gpu::get() else { return };
    let (npsr, uav) = (D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
    let c = constants(size, smaller, [1.0; 2], 0.0, 0.0, 0, 0, 0.0, 0.0);
    // SAFETY: an open list of ours; live textures in the states named, our heap, pipeline and constants.
    unsafe {
        list.SetDescriptorHeaps(&[Some(gpu.heap.clone())]);
        list.SetComputeRootSignature(&gpu.root);
        list.SetPipelineState(&gpu.reduce);
        list.SetComputeRoot32BitConstants(1, c.len() as u32, c.as_ptr().cast(), 0);
        list.ResourceBarrier(&to.map(|t| transition(t, npsr, uav)));
        for (from, to) in from.into_iter().zip(to) {
            list.SetComputeRootDescriptorTable(0, gpu.views(host, [from; 5], to, value, Some(fence)));
            list.Dispatch(smaller[0].div_ceil(8), smaller[1].div_ceil(8), 1);
        }
        list.ResourceBarrier(&to.map(|t| transition(t, uav, npsr)));
    }
}

/// Whether a second context of FSR's is of use now: the 4x of the "Bogdy" generator.
pub(crate) fn halves_wanted(each: u32) -> bool {
    each == 3 && config().own
}

/// The frame's list ran (`ran`) with FSR writing `written` outputs (0: the
/// generation failed): the generated pictures to show (time order). A frame
/// whose list did not run or whose generation failed frees its read-back slot.
pub(crate) fn finish(frame: Frame, ran: bool, written: u32) -> Vec<(u32, u32, usize)> {
    let mut s = state();
    if !ran || written == 0 {
        if let Some(i) = frame.slot
            && s.slots[i].is_some_and(|p| p.value == frame.value)
        {
            s.slots[i] = None;
        }
        return Plan::standard().shown;
    }
    s.stats.made += frame.plan.extras.len() as u64;
    let wanted = 1 + frame.plan.native as u32;
    if frame.plan.native > 0 && written < wanted {
        // Refused and done again with one: only that one is there.
        if let Some(i) = frame.slot {
            s.slots[i] = s.slots[i].map(|p| Pending { probe: false, ..p });
        }
        return vec![(1, 2, frame.plan.fsr_slot)];
    }
    if frame.plan.native > 0 && !frame.plan.probe {
        s.stats.made += u64::from(written.saturating_sub(1));
    }
    frame.plan.shown
}

// ---------------------------------------------------------------- the card's part

const SOURCE: &str = r#"
// V3.0 C (crate::fgmulti): frames between the title's, warped with its motion vectors; and the check of FSR's extra
// outputs. Motion vectors point from the newer frame B (t = 1) to the older A (t = 0): A(p + m(p)) = B(p).
Texture2D<float4> src : register(t0);    // the picture warped (FSR's middle frame, or B) / checked / between: the later
Texture2D<float4> titleB : register(t1); // B with its interface / between: the earlier
Texture2D<float4> plainB : register(t2); // B without its interface (or B) / the first output
Texture2D<float4> mv : register(t3);
Texture2D<float4> depth : register(t4);  // splat: the newer frame's; between: the older's
RWTexture2D<float4> dst : register(u0);
RWByteAddressBuffer counts : register(u1);
RWByteAddressBuffer half_grid : register(u2); // between: the grid at the middle picture's time
RWByteAddressBuffer lights : register(u3); // light's blocks
SamplerState lin : register(s0);
cbuffer C : register(b0) {
    uint2 osz;      // the pictures' size
    uint2 vsz;      // the part of the motion vectors used
    float2 vscale;  // motion vectors to pixels of that part
    float2 to_out;  // those pixels to the pictures'
    float s;        // the source's time
    float t;        // the time made
    uint flags;
    uint at;        // the check: the counts' byte offset
    float ui_min;   // B against B without the interface: the interface where they differ more
    float differs_min;
    uint dsz;       // splat, between: the depths' part used, 16 bits each
    uint pad;
    float2 jitter;   // of the newer frame's vectors and depth, in the vectors' pixels
    float2 jitter_a; // of the older frame's depth, in its pixels
    float2 times;    // between: the times of its two sources
    float2 unused;
    // A point of the newer frame that stands still in the world (its place, -1 to 1, 1, its nearness) to its place in
    // the older frame, times its distance there over its distance here, which is the third; all 0: not known.
    float4 back[3];
};
#define F_UI 1u
float2 motion(float2 q) {
    const int2 i = clamp(int2(q * float2(vsz) / float2(osz)), int2(0, 0), int2(vsz) - 1);
    return mv.Load(int3(i, 0)).xy * vscale * to_out;
}
float most(float3 d) { return max(d.x, max(d.y, d.z)); }
bool on_ui(float2 q) {
    const int2 i = clamp(int2(q), int2(0, 0), int2(osz) - 1);
    return most(abs(titleB.Load(int3(i, 0)).rgb - plainB.Load(int3(i, 0)).rgb)) > ui_min;
}
float4 sampled(Texture2D<float4> tex, float2 q) { return tex.SampleLevel(lin, q / float2(osz), 0.0); }

[numthreads(8, 8, 1)] void warp(uint3 id : SV_DispatchThreadID) {
    if (id.x >= osz.x || id.y >= osz.y)
        return;
    const float2 q = float2(id.xy) + 0.5;
    // The interface stays where B has it.
    if ((flags & F_UI) != 0u && on_ui(q)) {
        dst[id.xy] = titleB.Load(int3(id.xy, 0));
        return;
    }
    // The texel p of B that is at q at time t: q = p + m(p) (1 - t), two steps.
    float2 p = q - motion(q) * (1.0 - t);
    p = q - motion(p) * (1.0 - t);
    // Where p's point is at the source's time.
    const float2 from = p + motion(p) * (1.0 - s);
    const bool inside = all(from >= 0.0) && all(from < float2(osz));
    float4 c;
    // Outside the source, or on the interface FSR's frame carries: B's own colour at p.
    if (!inside || ((flags & F_UI) != 0u && s < 1.0 && on_ui(from)))
        c = sampled(plainB, clamp(p, 0.5, float2(osz) - 0.5));
    else
        c = sampled(src, from);
    dst[id.xy] = c;
}

// Morelarpvnz-AMD: the newer frame's points put where they are at time t (after Mob-FGSR's depth-aware splatting, SIGGRAPH
// 2024; our own code), on the motion vectors' grid: of the points that land on a cell the nearest stays, by its
// distance at that time. A cell is 12 bits of that nearness (larger is nearer) and the way back to the point's texel;
// 0: no point of the newer frame is there at t, so the older one has what is seen.
#define F_FROM_OLDER 2u  // between: the earlier source is the title's older picture, with its depth
#define F_NEAR_IS_ONE 4u
#define F_TO_NEWER 8u    // between: the later source is the title's newer picture
#define REACH 511
uint cell(int2 g) { return 4u * (uint(g.y) * vsz.x + uint(g.x)); }
float nearness(int2 i) {
    const float z = depth.Load(int3(i, 0)).x;
    return max((flags & F_NEAR_IS_ONE) != 0u ? z : 1.0 - z, 0.0);
}
// A float's leading bits keep the order and the same relative step (under a hundredth) near and far.
// (The sky's, 0, is the least there is: 1.)
uint key_of(float z) { return uint(min(max(int(asuint(max(z, 0.0)) >> 16) - 12288, 1), 4095)); }
float nearness_of(uint v) { return asfloat(((v >> 20) + (96u << 7)) << 16); }
// How much farther a point of the newer frame was in the older one: what stands still in the world, by the camera;
// what moves by itself, as far as it is now.
float farther(float2 p, float z, float2 m) {
    const float4 at = float4(p.x * 2.0 / float(osz.x) - 1.0, 1.0 - p.y * 2.0 / float(osz.y), 1.0, z);
    const float w = dot(back[2], at);
    if (w <= 1e-3)
        return 1.0;
    const float2 was = float2(dot(back[0], at), dot(back[1], at)) / w;
    const float2 still = float2(was.x + 1.0, 1.0 - was.y) * 0.5 * float2(osz) - p;
    return all(abs(still - m) < 1.5 + 0.03 * abs(m)) ? w : 1.0;
}
// The nearness in the older frame of a point at p in the newer one, from its nearness z at time t; and how much
// nearer than that the older frame's depth may be before something else hides the point there.
float2 back_then(float2 p, float z, float2 m) {
    const float k = dot(back[2].xyz, float3(p.x * 2.0 / float(osz.x) - 1.0, 1.0 - p.y * 2.0 / float(osz.y), 1.0));
    const float now = z * (t + (1.0 - t) * k) / max(1.0 - z * (1.0 - t) * back[2].w, 1e-3);
    const float w = farther(p, now, m);
    return w == 1.0 ? float2(z, 1.12) : float2(now / w, 1.04);
}
[numthreads(64, 1, 1)] void wipe(uint3 group : SV_GroupID, uint3 id : SV_GroupThreadID) {
    const uint i = (group.y * 1024u + group.x) * 64u + id.x;
    if (i < vsz.x * vsz.y)
        counts.Store(4u * i, 0u);
}
[numthreads(8, 8, 1)] void splat(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= vsz))
        return;
    const float2 m = mv.Load(int3(id.xy, 0)).xy * vscale;
    const int2 to = int2(floor(float2(id.xy) + 0.5 - jitter + m * (1.0 - t)));
    const int2 way = to - int2(id.xy);
    if (any(to < 0) || any(to >= int2(vsz)) || any(abs(way) > REACH))
        return;
    const float z = nearness(int2(id.xy * uint2(dsz & 0xffffu, dsz >> 16) / vsz));
    const float w = farther((float2(id.xy) + 0.5 - jitter) * to_out, z, m * to_out);
    counts.InterlockedMax(cell(to), key_of(z / lerp(1.0, w, 1.0 - t)) << 20 | uint(way.x + REACH + 1) << 10 | uint(way.y + REACH + 1));
}
// (The load is always made, both sides of a choice are: kept inside, a root view has no bounds of its own.)
uint seen(RWByteAddressBuffer grid, int2 g) {
    const uint v = grid.Load(cell(clamp(g, 0, int2(vsz) - 1)));
    return any(g < 0) || any(g >= int2(vsz)) ? 0u : v;
}
int2 texel_of(uint v, int2 g) { return clamp(g - (int2(v >> 10 & 1023u, v & 1023u) - (REACH + 1)), 0, int2(vsz) - 1); }
float2 motion_of(uint v, int2 g) { return mv.Load(int3(texel_of(v, g), 0)).xy * vscale * to_out; }
// The newer frame's motion at its point p, between texels.
float2 motion_at(float2 p) {
    const float2 i = p / to_out + jitter - 0.5;
    const int2 a = int2(floor(i));
    const float2 f = i - float2(a);
    float2 m[4];
    for (int k = 0; k < 4; ++k)
        m[k] = mv.Load(int3(clamp(a + int2(k & 1, k >> 1), 0, int2(vsz) - 1), 0)).xy;
    return lerp(lerp(m[0], m[1], f.x), lerp(m[2], m[3], f.x), f.y) * vscale * to_out;
}
bool inside(float2 q) { return all(q >= 0.0) && all(q < float2(osz)); }

// The title darkens its picture towards the corners, more the faster it goes: that stands still on the screen while what
// is under it moves, so a picture moved carried it along, and its edge was seen as a frame inside the picture. How much
// is found from the title's two pictures, frame by frame: the logarithm of the gain at a place, three weights of LENS_OF.
// They are kept from frame to frame at the start of `lights`; the sums of the fit behind them; then `light`'s blocks.
#define LENS_SUMS 16u
#define LIGHTS_AT 64u
float3 lens_of(float2 q) {
    const float2 u = q * 2.0 / float2(osz) - 1.0, uu = u * u;
    return float3(uu, 0.25 * (uu.x + uu.y) * (uu.x + uu.y));
}
static float3 lens_now = 0.0;
// What a colour at p is worth at q.
float gain(float2 p, float2 q) { return exp(dot(lens_now, lens_of(q) - lens_of(p))); }
float bright(Texture2D<float4> tex, float2 q) {
    float3 sum = 0.0;
    for (int k = 0; k < 4; ++k)
        sum += sampled(tex, q + float2(k & 1 ? 3.0 : -3.0, k & 2 ? 3.0 : -3.0)).rgb;
    return dot(sum, 1.0 / 12.0);
}
[numthreads(8, 8, 1)] void lens(uint3 id : SV_DispatchThreadID) {
    if (id.x >= 160u || id.y >= 90u)
        return;
    const float2 q = (float2(id.xy) + 0.5) * float2(osz) / float2(160.0, 90.0), m = motion(q), a = q + m;
    if (!inside(a) || dot(m, m) < 36.0)
        return;
    const float was = bright(titleB, a), now = bright(src, q);
    if (min(was, now) < 0.04)
        return;
    const float d = clamp(log(was / now), -1.0, 1.0);
    const float3 by = lens_of(a) - lens_of(q);
    // (s: how far from what is known a point may be before it is taken for something else, a shadow or a car.)
    const float off = (d - dot(by, asfloat(lights.Load3(0u)))) / s;
    const float w = 65536.0 / ((1.0 + off * off) * (1.0 + off * off));
    const float sums[9] = { by.x * by.x, by.x * by.y, by.x * by.z, by.y * by.y, by.y * by.z, by.z * by.z, by.x * d, by.y * d, by.z * d };
    for (uint k = 0; k < 9u; ++k)
        lights.InterlockedAdd(LENS_SUMS + 4u * k, asuint(int(sums[k] * w)));
}
[numthreads(1, 1, 1)] void lens_solve() {
    float v[9];
    for (uint k = 0; k < 9u; ++k) {
        v[k] = float(asint(lights.Load(LENS_SUMS + 4u * k))) / 65536.0;
        lights.Store(LENS_SUMS + 4u * k, 0u);
    }
    // With little that moves, near what it was.
    const float hold = 1.0;
    float3 was = asfloat(lights.Load3(0u));
    was = any(isnan(was)) ? 0.0 : clamp(was, -4.0, 4.0);
    const float3 r0 = float3(v[0] + hold, v[1], v[2]), r1 = float3(v[1], v[3] + hold, v[4]), r2 = float3(v[2], v[4], v[5] + hold);
    const float3 to = float3(v[6], v[7], v[8]) + hold * was;
    const float whole = dot(r0, cross(r1, r2));
    const float3 found = float3(dot(to, cross(r1, r2)), dot(to, cross(r2, r0)), dot(to, cross(r0, r1))) / max(whole, 1e-6);
    lights.Store3(0u, asuint(any(isnan(found)) ? was : clamp(found, -4.0, 4.0)));
}
// How far inside the picture: none at its edge, all of it two dozen pixels in.
float inward(float2 q) {
    const float2 d = min(q, float2(osz) - q) - 1.0;
    return saturate(min(d.x, d.y) / 24.0);
}

// tex at q through a Catmull-Rom kernel (nine bilinear reads), kept between the four texels around q: a picture moved
// by a part of a pixel stays as sharp as the title's own beside it.
float3 sharp(Texture2D<float4> tex, float2 q) {
    const float2 c = floor(q - 0.5) + 0.5, f = q - c;
    const float2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f)), w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    const float2 w2 = f * (0.5 + f * (2.0 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f), w12 = w1 + w2;
    const float2 at[3] = { c - 1.0, c + w2 / w12, c + 2.0 }, w[3] = { w0, w12, w3 };
    float3 sum = 0.0;
    for (int y = 0; y < 3; ++y)
        for (int x = 0; x < 3; ++x)
            sum += sampled(tex, float2(at[x].x, at[y].y)).rgb * (w[x].x * w[y].y);
    float3 low = 1e9, high = -1e9;
    for (int k = 0; k < 4; ++k) {
        const float3 v = tex.Load(int3(clamp(int2(c) + int2(k & 1, k >> 1), 0, int2(osz) - 1), 0)).rgb;
        low = min(low, v);
        high = max(high, v);
    }
    return clamp(sum, low, high);
}

// Between its two sources, of times.x (titleB) and times.y (src): where a point seen at q at t, of motion m, is in each.
float2 in_first(float2 q, float2 m) { return q + m * (t - times.x); }
float2 in_second(float2 q, float2 m) { return q - m * (times.y - t); }
float differ(float2 q, float2 m) {
    const float2 a = in_first(q, m), b = in_second(q, m);
    return inside(a) && inside(b) ? most(abs(sampled(titleB, a).rgb * gain(a, q) - sampled(src, b).rgb * gain(b, q))) : 0.25;
}
// Whether the middle picture has a point of motion m and nearness key at q (0: ground the newer frame hides): not where
// another, nearer one is, nor a cell from it, where the picture's edge has some of both.
bool in_middle(float2 q, float2 m, uint key, bool strict) {
    const int2 g = int2(floor(q / to_out));
    static const int2 by[5] = { int2(0, 0), int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1) };
    bool any_there = false;
    for (uint k = 0; k < (strict ? 5u : 1u); ++k) {
        const uint v = seen(half_grid, g + by[k]);
        if (v == 0u)
            continue;
        const float2 other = motion_of(v, g + by[k]) - m;
        if (dot(other, other) >= 4.0 + 0.0025 * dot(m, m) && (v >> 20) > key + 3u)
            return false;
        any_there = true;
    }
    return any_there || key == 0u;
}

// What is seen at q at time t: its motion, its grid entry (0: hidden in the newer frame, with the ground around it).
struct Seen { float2 m; uint v; bool hole; uint front; float2 beside; float2 front_m; };
Seen point_at(float2 q) {
    const int2 g = clamp(int2(q / to_out), 0, int2(vsz) - 1);
    uint here = seen(counts, g);
    uint nearest = here, filled = 0u;
    int2 near_at = g;
    for (int y = -1; y <= 1; ++y)
        for (int x = -1; x <= 1; ++x) {
            const uint v = seen(counts, g + int2(x, y));
            filled += v != 0u ? 1u : 0u;
            if (v > nearest) { nearest = v; near_at = g + int2(x, y); }
        }
    Seen s;
    s.front = 0u;
    s.beside = 0.0;
    s.front_m = 0.0;
    // The edge of something nearer that goes its own way: along with it, so that its smooth edge comes whole out of one
    // picture and not in steps out of two.
    const float2 aside = nearest != here && here != 0u ? motion_of(nearest, near_at) - motion_of(here, g) : 0.0;
    // (A cell nobody came to, among cells of one surface, is a crack in it; else a hole.)
    const bool edge = nearest != 0u && (here == 0u ? filled >= 5u : (nearest >> 20) > (here >> 20) + 3u && dot(aside, aside) > 0.5);
    s.hole = here == 0u && !edge;
    if (edge) {
        s.m = motion_of(nearest, near_at);
        s.v = nearest;
    } else if (!s.hole) {
        s.m = motion_of(here, g);
        s.v = here;
        // Between texels, where that is the same surface.
        const float2 fine = motion_at(q - s.m * (1.0 - t));
        if (all(abs(fine - s.m) < 0.75))
            s.m = fine;
    } else {
        // What the newer frame hides: the ground around it, the farthest point found.
        static const int2 ways[8] = { int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1), int2(1, 1), int2(-1, 1), int2(1, -1), int2(-1, -1) };
        s.m = motion_at(q);
        s.v = 0u;
        uint found[8], front = 0u, ground = 0xfffu;
        int far[8];
        uint k;
        for (k = 0; k < 8; ++k) {
            found[k] = 0u;
            far[k] = 1000;
            for (int r = 1; r <= 96; r += max(1, r / 3)) {
                const uint v = seen(counts, g + ways[k] * r);
                if (v != 0u) {
                    found[k] = v;
                    far[k] = r;
                    if ((v >> 20) > front)
                        s.front_m = motion_of(v, g + ways[k] * r);
                    front = max(front, v >> 20);
                    ground = min(ground, v >> 20);
                    break;
                }
            }
        }
        // The closest of what is well behind the nearest; with nothing before it, as past the edge of the picture, the farthest.
        int least = 1000;
        for (k = 0; k < 8; ++k)
            if (found[k] != 0u && (front > ground + 24u ? (found[k] >> 20) + 24u <= front && far[k] < least : (found[k] >> 20) == ground)) {
                least = far[k];
                s.v = found[k];
                s.m = motion_of(found[k], g + ways[k] * far[k]);
                s.beside = float2(ways[k] * (far[k] + 2)) * to_out;
            }
        s.front = max(front, ground) << 20;
        if (nearest != 0u && front > ground + 6u && (nearest >> 20) + 12u > front) {
            s.hole = false;
            s.v = nearest;
            s.m = motion_of(nearest, near_at);
        }
    }
    return s;
}
// What FSR reads to make the picture halfway to the middle one: the middle picture's motion to the older picture (half the
// way, in the vectors' pixels), or with F_DEPTH its depth, from the points put where they are then (`counts`, t = 0.5).
#define F_DEPTH 16u
[numthreads(8, 8, 1)] void midway(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= vsz))
        return;
    const Seen s = point_at((float2(id.xy) + 0.5) * to_out);
    if ((flags & F_DEPTH) != 0u) {
        const float z = s.v == 0u ? 0.0 : nearness_of(s.v);
        dst[id.xy] = (flags & F_NEAR_IS_ONE) != 0u ? z : 1.0 - z;
    } else {
        dst[id.xy] = float4(s.m * 0.5 / to_out, 0.0, 0.0);
    }
}
// The motion vectors, or the depth, at a smaller size (`vsz`, of `osz`): both of the same texel, so that they agree.
[numthreads(8, 8, 1)] void reduce(uint3 id : SV_DispatchThreadID) {
    if (all(id.xy < vsz))
        dst[id.xy] = src.Load(int3(min(uint2((float2(id.xy) + 0.5) * to_out), osz - 1u), 0));
}
// What goes out of the picture between the two frames: the newer one has nothing of it, no motion either, so FSR let it
// fade or doubled it beside the edge. Where it goes is known by the camera: `back` is the older frame's to the newer
// here, `depth` the older's. `half_grid`: the newer frame's points where they were in the older one (t = 0), which have
// a motion of their own and are none of these.
// Where a point of the older frame at p, of nearness z, is in the newer one if it stands still; w: its distance then
// over its distance here.
float2 still_at(float2 p, float z, out float w) {
    const float4 at = float4(p.x * 2.0 / float(osz.x) - 1.0, 1.0 - p.y * 2.0 / float(osz.y), 1.0, z);
    w = dot(back[2], at);
    const float2 to = float2(dot(back[0], at), dot(back[1], at)) / max(w, 1e-3);
    return float2(to.x + 1.0, 1.0 - to.y) * 0.5 * float2(osz);
}
// Whether the older frame's texel i, at p, leaves; by: its motion from t = 0 to t, in the pictures' pixels; z: its
// nearness then.
bool leaves(int2 i, out float2 p, out float2 by, out float z) {
    const float2 size = float2(dsz & 0xffffu, dsz >> 16);
    const int2 texel = clamp(int2((float2(i) + 0.5) * size / float2(vsz)), 0, int2(size) - 1);
    const float z0 = nearness(texel);
    z = z0;
    p = (float2(texel) + 0.5 - jitter_a) * float2(osz) / size;
    by = 0.0;
    float w;
    float2 to = still_at(p, z0, w);
    // (What comes nearer than that in one frame is all smear: FSR's is as good.)
    if (w < 0.62 || inside(to))
        return false;
    // Not the ground: the car's shadow lies on it and stays while it goes, and FSR makes it well. (A plane's nearness
    // is even over the picture, and grows downwards by its part to the horizon: a thing that stands has hardly any.)
    const float up = nearness(max(texel - int2(0, 4), 0)), down = nearness(min(texel + int2(0, 4), int2(size) - 1));
    if (min(z0 - up, down - z0) > z0 * 0.0024 * float(osz.y) / size.y)
        return false;
    const int2 g = int2(floor(p / to_out));
    const uint own = key_of(z0);
    for (int y = -1; y <= 1; ++y)
        for (int x = -1; x <= 1; ++x)
            if ((seen(half_grid, g + int2(x, y)) >> 20) + 24u > own)
                return false;
    // Nor what goes a way of its own: its part still in the newer picture went another way than the camera says. (Nor
    // that at a tenth of the picture in one frame, a wall close by: all smear, and the light on it does not go along.)
    const float2 way = to - p;
    const float far = length(way);
    // Nor what is seen past the edge of something nearer, as through a window.
    bool on_it = true;
    for (int r = 4; r < 160; r += max(4, r / 3)) {
        const int2 by_r = int2(way / far * float(r));
        const uint v = seen(half_grid, g - by_r);
        const int next = int(key_of(nearness(clamp(texel - by_r, 0, int2(size) - 1))));
        if (on_it && next > int(own) + 24)
            return false;
        if (v != 0u && abs(int(v >> 20) - int(own)) < 40) {
            const float2 there = (float2(g - by_r) + 0.5) * to_out;
            float w_there;
            const float2 apart = there - motion_of(v, g - by_r) - still_at(there, nearness_of(v), w_there);
            if (far > 0.11 * float(osz.x) || dot(apart, apart) > 6.0 + 0.0009 * far * far)
                return false;
            break;
        }
        on_it = on_it && next > int(own) - 24;
    }
    by = (to - p) * t;
    z /= lerp(1.0, w, t);
    return true;
}
// A piece of something, and no line along an outline.
bool whole(int2 i) {
    float2 p, by;
    float z;
    uint n = 0u;
    for (int k = 0; k < 4; ++k) {
        const int2 o = i + int2(k & 1 ? 4 : -4, k & 2 ? 4 : -4);
        n += any(o < 0) || any(o >= int2(vsz)) || leaves(o, p, by, z) ? 1u : 0u;
    }
    return n >= 2u;
}
[numthreads(8, 8, 1)] void leaving(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= vsz))
        return;
    float2 p, by;
    float z;
    if (!leaves(int2(id.xy), p, by, z))
        return;
    const int2 to = int2(floor((p + by) / to_out)), way = to - int2(id.xy);
    if (any(to < 0) || any(to >= int2(vsz)) || any(abs(way) > REACH))
        return;
    counts.InterlockedMax(cell(to), key_of(z) << 20 | uint(way.x + REACH + 1) << 10 | uint(way.y + REACH + 1));
}
// Over a picture made, at t: `lights` has what leaves, `plainB` is the newer frame's depth. Little by little where the
// two are nearly the same: the title darkens its corners, so what is moved is a little lighter or darker than FSR's.
void over(uint2 at, float3 c) {
    const float3 is = dst[at].rgb;
    dst[at] = float4(lerp(is, c, smoothstep(0.16, 0.32, most(abs(c - is)) / (most(max(c, is)) + 0.05))), 1.0);
}
float newer_at(int2 g) {
    const float z = plainB.Load(int3(clamp(g, 0, int2(vsz) - 1) * int2(dsz & 0xffffu, dsz >> 16) / int2(vsz), 0)).x;
    return max((flags & F_NEAR_IS_ONE) != 0u ? z : 1.0 - z, 0.0);
}
groupshared uint any_left;
[numthreads(8, 8, 1)] void left(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID, uint3 of : SV_GroupThreadID, uint n : SV_GroupIndex) {
    // Nearly every block has nothing of it: each of its threads looks at one cell in and around it.
    if (n == 0u)
        any_left = 0u;
    GroupMemoryBarrierWithGroupSync();
    if (seen(lights, int2(float2(group.xy * 8u + 4u) / to_out) + (int2(of.xy) - 4) * 2) != 0u)
        InterlockedOr(any_left, 1u);
    GroupMemoryBarrierWithGroupSync();
    if (any_left == 0u || any(id.xy >= osz))
        return;
    const float2 q = float2(id.xy) + 0.5;
    const int2 g = int2(floor(q / to_out));
    // It grows as it comes, so its points lie apart: one near gives the way, followed back to the texel that comes to q.
    uint v = 0u;
    int2 at = g;
    int k;
    for (k = 0; k < 25; ++k) {
        const int2 o = g + int2(k % 5 - 2, k / 5 - 2) * (k % 2 == 0 ? 2 : 1);
        const uint there = seen(lights, o);
        if (there > v) { v = there; at = o; }
    }
    float2 p, by;
    float z;
    if (v != 0u && leaves(texel_of(v, at), p, by, z)) {
        // (It grows about the middle of the picture by z's part, so the miss is as much more than the step back.)
        bool found = true;
        float2 a = p;
        for (k = 0; k < 5 && found; ++k) {
            const float2 miss = p + by - q;
            a = p - miss * nearness(clamp(int2(p / to_out + jitter_a), 0, int2(vsz) - 1)) / max(z, 1e-6);
            if (all(abs(miss) < 0.7 * to_out))
                break;
            found = inside(a) && leaves(int2(floor(a / to_out + jitter_a)), p, by, z);
        }
        const float2 off = p + by - q;
        if (found && dot(off, off) < 16.0 && key_of(newer_at(g)) < key_of(z) + 12u && whole(int2(p / to_out))) {
            over(id.xy, sharp(titleB, a));
            return;
        }
    }
}
// Whether the older frame shows that point, at a there: by its own depth, against the point's distance then.
bool in_older(float2 a, float2 q, Seen s, bool strict) {
    if (s.v == 0u)
        return true;
    const float2 size = float2(dsz & 0xffffu, dsz >> 16);
    const float2 then = back_then(q - s.m * (1.0 - t), nearness_of(s.v), s.m);
    float most_near = then.x * (s.hole ? 1.15 : then.y) + 1e-6;
    if (s.hole)
        // (What stands before it is not it; all that is well behind that may be.)
        most_near = max(most_near, then.x * sqrt(max(nearness_of(s.front) / max(nearness_of(s.v), 1e-6), 1.0)));
    for (int k = 0; k < (strict ? 4 : 1); ++k) {
        const float2 by = strict ? float2(k & 1 ? 1.25 : -1.25, k & 2 ? 1.25 : -1.25) : 0.0;
        if (nearness(clamp(int2(a * size / float2(osz) + jitter_a + by), 0, int2(size) - 1)) > most_near)
            return false;
    }
    return true;
}
// Whether the point at p in a source is by the outline of something nearer that goes another way. The title blurs what
// moves, so that thing's colour is over the ground some pixels beside it: ground taken from there and moved with the
// ground leaves an empty outline standing next to it. The way off that thing (none: 0).
#define OFF_SMEAR 5.0
#define SMEARED 0.9
static const int2 beside[8] = { int2(4, 4), int2(-4, 4), int2(4, -4), int2(-4, -4), int2(7, 0), int2(-7, 0), int2(0, 7), int2(0, -7) };
float2 smeared_middle(float2 p, float2 m, uint key) {
    const int2 g = int2(floor(p / to_out));
    float2 away = 0.0;
    for (uint k = 0; k < 8; ++k) {
        const uint v = seen(half_grid, g + beside[k]);
        const float2 other = motion_of(v, g + beside[k]) - m;
        if (v != 0u && (v >> 20) > key + 6u && dot(other, other) >= 64.0 + 0.0025 * dot(m, m))
            away -= float2(beside[k]);
    }
    return away;
}
float2 smeared_newer(float2 p, float2 m, float z) {
    const int2 size = int2(dsz & 0xffffu, dsz >> 16);
    const int2 g = int2(floor(p / to_out + jitter));
    float2 away = 0.0;
    for (uint k = 0; k < 8; ++k) {
        const int2 at = clamp(g + beside[k], 0, int2(vsz) - 1);
        const float there = plainB.Load(int3(at * size / int2(vsz), 0)).x;
        const float2 other = mv.Load(int3(at, 0)).xy * vscale * to_out - m;
        if (((flags & F_NEAR_IS_ONE) != 0u ? there : 1.0 - there) > z * 1.06 && dot(other, other) >= 64.0 + 0.0025 * dot(m, m))
            away -= float2(beside[k]);
    }
    return away;
}
float2 smeared_older(float2 a, float2 q, Seen s) {
    const int2 size = int2(dsz & 0xffffu, dsz >> 16);
    const float most_near = back_then(q - s.m * (1.0 - t), nearness_of(s.v), s.m).x * 1.12 + 1e-6;
    const int2 g = int2(floor(a * float2(size) / float2(osz) + jitter_a));
    float2 away = 0.0;
    for (uint k = 0; k < 8; ++k)
        if (nearness(clamp(g + beside[k], 0, size - 1)) > most_near)
            away -= float2(beside[k]);
    return away;
}
// Whether something nearer that moves is so near p, along the way of what is seen there, that its smear reaches p: the
// title's blur is as long as the way it goes. By the step in the depth: both sides of p are looked at, as ground alone
// comes nearer on one side as much as it goes away on the other. `which`: 0 the older, 1 the middle, 2 the newer picture.
int key_in(uint which, float2 p, out float2 way) {
    way = 1000.0;
    [branch] if (which == 1u) {
        const int2 g = int2(floor(p / to_out));
        const uint v = seen(half_grid, g);
        way = motion_of(v, g);
        return v == 0u ? -1 : int(v >> 20);
    }
    const int2 size = int2(dsz & 0xffffu, dsz >> 16);
    [branch] if (which == 0u)
        return int(key_of(nearness(clamp(int2(p * float2(size) / float2(osz) + jitter_a), 0, size - 1))));
    const int2 g = int2(floor(p / to_out + jitter));
    way = mv.Load(int3(clamp(g, 0, int2(vsz) - 1), 0)).xy * vscale * to_out;
    const float there = plainB.Load(int3(clamp(g * size / int2(vsz), 0, size - 1), 0)).x;
    return int(key_of(max((flags & F_NEAR_IS_ONE) != 0u ? there : 1.0 - there, 0.0)));
}
bool smear_reaches(uint which, float2 p, float2 m) {
    float2 way;
    int hits = 0;
    const int own = key_in(which, p, way);
    if (own < 0 || dot(m, m) < 400.0)
        return false;
    for (int k = 1; k <= 6; ++k) {
        const float2 by = m * (0.52 * float(k) / 6.0);
        float2 one_way, two_way;
        const int one = key_in(which, p + by, one_way), two = key_in(which, p - by, two_way);
        if (one < 0 || two < 0)
            continue;
        const float2 nearer = one > two ? one_way : two_way;
        if (max(one, two) > own + 36 && one + two > 2 * own + 36 && dot(nearer, nearer) > 400.0)
            if (++hits >= 1)
                return true;
    }
    return false;
}
// How much of that point each of the two sources has.
float2 shares(float2 q, Seen s, bool strict) {
    const float2 a = in_first(q, s.m), b = in_second(q, s.m);
    float2 has = float2(inward(a), inward(b));
    if (has.x > 0.0) {
        bool there = true;
        if ((flags & F_FROM_OLDER) != 0u)
            there = in_older(a, q, s, strict);
        else
            there = in_middle(a, s.m, s.hole ? 0u : s.v >> 20, strict);
        has.x *= there ? 1.0 : 0.0;
    }
    if (has.y > 0.0)
        has.y *= ((flags & F_TO_NEWER) != 0u ? !s.hole : in_middle(b, s.m, s.hole ? 0u : s.v >> 20, strict)) ? 1.0 : 0.0;
    return has;
}

// Light that moves another way than what it falls on (the shadow under a car or a runner, a reflection), which the
// motion vectors do not know: by blocks of the picture, over the ground around each, the way that joins the two sources
// better than the surfaces' own motion does, and by how much. (By regions: where a shadow is thin the ground's motion
// joins lit ground to lit ground across it, and only what is around tells.) A block is the way, two halves, and its weight.
#define BLOCK 16u
#define TAPS 5
// Of the picture's blocks, how many may be guessed (of 10000): more, and the picture before is shown again, as with FSR alone.
#define GUESSED 240u
// (And at least so many: of a small picture's few blocks some are soon a large part.)
#define GUESSED_LEAST 100u
#define GUESSES_NOW 52u
#define GUESSES 56u
#define HELD 60u // (whether it is, for the log)
#define LENS 0.02
#define CHANGED 0.016
uint2 blocks() { return (osz + BLOCK - 1u) / BLOCK; }
uint guesses_most() { return max(GUESSED_LEAST, GUESSED * blocks().x * blocks().y / 10000u); }
[numthreads(8, 8, 1)] void light(uint3 id : SV_DispatchThreadID) {
    lens_now = asfloat(lights.Load3(0u));
    if (any(id.xy >= blocks()))
        return;
    const float2 q = (float2(id.xy) + 0.5) * float(BLOCK);
    const float apart = 14.0;
    const Seen here = point_at(q);
    const float2 shown = shares(q, here, false);
    [branch] if (here.v != 0u && shown.x + shown.y <= 0.0) {
        uint was;
        lights.InterlockedAdd(GUESSES_NOW, 1u, was);
    }
    float own[TAPS * TAPS], total = 0.0, weights = 0.0;
    float3 apart_by[TAPS * TAPS], mean = 0.0;
    uint what[TAPS * TAPS];
    float rough = 0.0;
    float2 at[TAPS * TAPS];
    int k;
    for (k = 0; k < TAPS * TAPS; ++k) {
        const float2 by = float2(k % TAPS - TAPS / 2, k / TAPS - TAPS / 2);
        at[k] = q + by * apart;
        own[k] = 0.0;
        apart_by[k] = 0.0;
        what[k] = 0u;
        const int2 g = int2(floor(at[k] / to_out));
        const uint v = seen(counts, g);
        if (v == 0u || !inside(at[k]))
            continue;
        what[k] = v;
        const float2 m = motion_of(v, g), one = in_first(at[k], m), two = in_second(at[k], m);
        if (!inside(one) || !inside(two))
            continue;
        own[k] = exp(-dot(by, by) / 4.5);
        apart_by[k] = sampled(titleB, one).rgb * gain(one, at[k]) - sampled(src, two).rgb * gain(two, at[k]);
        rough += own[k] * most(abs(apart_by[k]));
        weights += own[k];
    }
    // (Most of a picture: nothing there moved another way.)
    if (rough <= 0.008 * weights) {
        lights.Store2(LIGHTS_AT + 8u * (id.y * blocks().x + id.x), uint2(0u, 0u));
        return;
    }
    weights = 0.0;
    for (k = 0; k < TAPS * TAPS; ++k) {
        if (own[k] <= 0.0)
            continue;
        Seen s;
    s.front = 0u;
    s.beside = 0.0;
    s.front_m = 0.0;
        s.m = motion_of(what[k], int2(floor(at[k] / to_out)));
        s.v = what[k];
        s.hole = false;
        const float2 has = shares(at[k], s, true);
        // (Ground that only one source has says nothing: beside whatever moves before it there is always some.)
        if (min(has.x, has.y) <= 0.0)
            own[k] = 0.0;
        mean += own[k] * apart_by[k];
        weights += own[k];
    }
    // (A little, and the same all over, is what `lens` left.)
    mean = clamp(mean / max(weights, 1e-3), -LENS, LENS);
    for (k = 0; k < TAPS * TAPS; ++k)
        total += own[k] * most(abs(apart_by[k] - mean));
    float2 way = 0.0;
    float won = 0.0;
    if (weights > 1.5 && total / weights > CHANGED) {
        static const int2 around[8] = { int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1), int2(1, 1), int2(-1, 1), int2(1, -1), int2(-1, -1) };
        float least = 1e9;
        for (uint c = 0; c < 25u; ++c) {
            float2 m = 0.0;
            if (c >= 17u)
                m = way + float2(around[c - 17u]) * 4.0;
            else if (c > 0u)
                m = motion_at(q + float2(around[(c - 1u) & 7u]) * (c < 9u ? 48.0 : 160.0));
            float sum = 0.0;
            for (k = 0; k < TAPS * TAPS; ++k)
                if (own[k] > 0.0)
                    sum += own[k] * differ(at[k], m);
            sum += c == 0u ? 0.0 : 0.0005 * weights;
            if (sum < least) { least = sum; way = m; }
        }
        won = smoothstep(0.35, 0.65, 1.0 - least / total) * smoothstep(0.012, 0.03, (total - least) / weights);
    }
    lights.Store2(LIGHTS_AT + 8u * (id.y * blocks().x + id.x), uint2(f32tof16(way.x) | f32tof16(way.y) << 16, asuint(won)));
}

// Each block's way by what the blocks around it found, so that one alone does not go its own: the way with the most
// blocks behind it, and their weight. Into the second half of the buffer.
[numthreads(8, 8, 1)] void calm(uint3 id : SV_DispatchThreadID) {
    const uint2 n = blocks();
    if (any(id.xy >= n))
        return;
    [branch] if (all(id.xy == 0u)) {
        // (Let go of little by little: both pictures of a pair alike, and not in and out of it from frame to frame.)
        const uint guesses = max(lights.Load(GUESSES_NOW), lights.Load(GUESSES) * 4u / 5u);
        lights.Store(GUESSES, guesses);
        lights.Store(HELD, guesses > guesses_most() ? 1u : 0u);
        lights.Store(GUESSES_NOW, 0u);
    }
    float2 ways[25];
    float w[25], sum = 0.0, all_of_it = 0.0;
    int k, j;
    for (k = 0; k < 25; ++k) {
        const int2 by = int2(k % 5 - 2, k / 5 - 2), b = int2(id.xy) + by;
        const bool there = all(b >= 0) && all(b < int2(n));
        const uint2 at = uint2(clamp(b, 0, int2(n) - 1));
        const uint2 v = lights.Load2(LIGHTS_AT + 8u * (at.y * n.x + at.x));
        ways[k] = float2(f16tof32(v.x), f16tof32(v.x >> 16));
        const float near = there ? exp(-dot(float2(by), float2(by)) / 3.0) : 0.0;
        w[k] = near * asfloat(v.y);
        all_of_it += near;
        sum += w[k];
    }
    float2 way = 0.0;
    if (sum > 0.0) {
        float most_behind = -1.0;
        for (k = 0; k < 25; ++k) {
            if (w[k] <= 0.0)
                continue;
            float behind = 0.0;
            for (j = 0; j < 25; ++j) {
                const float2 d = ways[j] - ways[k];
                behind += w[j] * saturate(1.0 - dot(d, d) / 100.0);
            }
            if (behind > most_behind) { most_behind = behind; way = ways[k]; }
        }
        float2 mean = 0.0;
        float part = 0.0;
        for (k = 0; k < 25; ++k) {
            const float2 d = ways[k] - way;
            const float in_line = w[k] * saturate(1.0 - dot(d, d) / 100.0);
            mean += in_line * ways[k];
            part += in_line;
        }
        way = mean / part;
        sum = part;
    }
    lights.Store2(LIGHTS_AT + 8u * ((id.y + n.y) * n.x + id.x), uint2(f32tof16(way.x) | f32tof16(way.y) << 16, asuint(smoothstep(0.08, 0.3, sum / all_of_it))));
}

// A colour read at p, without what is smeared over it: as much of it as is that thing's goes, for the ground around a few
// pixels off it. (Its mean: single pixels moved would stand out of the ground they come to.)
float3 off_smear(Texture2D<float4> tex, float2 p, float2 way, float3 c) {
    way /= max(length(way), 1e-3);
    const float2 across = float2(-way.y, way.x) * 2.0;
    const float3 thing = sampled(tex, p - way * 8.0).rgb;
    const float3 ground = 0.25 * (sampled(tex, p + way * OFF_SMEAR + across).rgb + sampled(tex, p + way * OFF_SMEAR - across).rgb
        + sampled(tex, p + way * (OFF_SMEAR + 3.0) + across).rgb + sampled(tex, p + way * (OFF_SMEAR + 3.0) - across).rgb);
    const float3 to = thing - ground;
    const float apart = dot(to, to);
    return apart < 0.004 ? c : lerp(c, ground, smoothstep(0.2, SMEARED, dot(c - ground, to) / apart));
}
// The picture at t between two others, the title's older or FSR's middle one, and FSR's middle or the title's newer one:
// both read along the motion of the point seen at q. A point only one of them sees is taken from that one; where the
// light moved another way than the point, both along the light's. Two that differ are never laid over each other: that
// is the ghost frame generation is known for.
float3 lit_at(Texture2D<float4> tex, float2 p, float2 q) { return sampled(tex, p).rgb * gain(p, q); }
// Where the two sources do not join along the motion of what is seen: the way that joins them there, if one does (of
// nothing, as beside a car the camera follows, or of what is around), and how surely. A shadow's edge, a reflection or
// smoke over the ground goes such a way; moved with the ground it stands a second time beside itself.
// (Pixels beside each other find the same, so 4x4 of them search as one: each reads one of the sixteen places around the
// one of them that stands for all, for every way. Alone, each pixel's own search was two thirds of all these passes cost.)
#define WAYS 33u
#define NOBODY 0xffffffffu
// How far the two sources are apart along a way, for a few pixels around.
float apart_near(float2 q, float2 m) {
    float sum = 0.0;
    for (int k = 0; k < 9; ++k) {
        const float a = 2.39996 * float(k);
        sum += differ(q + 6.0 * sqrt(float(k) / 9.0) * float2(cos(a), sin(a)), m);
    }
    return sum / 9.0;
}
// How much the light's way is gone rather than the surface's: a mark on the ground in a shadow that keeps up with a car
// goes with the ground, and the shadow's edge with the car. All of a block gone the light's way showed such marks twice.
float by_light(float along_it, float along_surface) {
    return smoothstep(0.7, 0.4, along_it / (along_it + along_surface + 0.006));
}
groupshared uint who[4], own_apart[4];
groupshared float2 whose_q[4], whose_m[4];
groupshared uint whose_v[4];
groupshared float2 tried[4u * WAYS];
groupshared uint apart_by_way[4u * WAYS];
float2 place_of(uint k) {
    const float a = 2.39996 * float(k);
    return 24.0 * sqrt((float(k) + 0.2) / 16.0) * float2(cos(a), sin(a));
}
// Without the light's and the other way: the colour, and in `asks` whether the two sources differ there.
float3 along_surface(float2 q, float part, bool middle_first, out Seen s, out bool asks, out bool both) {

    s = point_at(q);
    float2 a = in_first(q, s.m), b = in_second(q, s.m);
    float2 has = shares(q, s, true);
    bool gone = false, picked = false;
    float3 filled = 0.0;
    float filled_by = 0.0;
    if (has.x + has.y <= 0.0)
        // (Beside an edge in both: from whichever has it at all.)
        has = shares(q, s, false);
    float apart = has.x > 0.0 && has.y > 0.0 ? most(abs(lit_at(titleB, a, q) - lit_at(src, b, q))) : 0.0;
    // What goes out of the picture leaves such a hole too, with nothing behind it to be seen: it is there still, and the
    // earlier source has it.
    [branch] if (has.x + has.y <= 0.0 && s.hole && s.v != 0u && !inside(q - s.front_m * (1.0 - t))) {
        const float2 from = in_first(q, s.front_m);
        const uint key = s.front >> 20;
        bool there = inside(from);
        [branch] if ((flags & F_FROM_OLDER) != 0u) {
            const float2 size = float2(dsz & 0xffffu, dsz >> 16);
            for (int k = 0; k < 5; ++k) {
                const float2 by = k == 4 ? 0.0 : float2(k & 1 ? 4.0 : -4.0, k & 2 ? 4.0 : -4.0);
                const uint was = key_of(nearness(clamp(int2(from * size / float2(osz) + jitter_a + by), 0, int2(size) - 1)));
                there = there && was + 30u >= key && was <= key + 8u;
            }
        } else {
            // (Of the same surface; nor anything that stands before it, there or a few cells beside.)
            for (int k = 0; k < 5; ++k) {
                const int2 by = k == 4 ? int2(0, 0) : int2(k & 1 ? 4 : -4, k & 2 ? 4 : -4);
                const uint v = seen(half_grid, int2(floor(from / to_out)) + by);
                there = there && (v == 0u || ((v >> 20) + 30u >= key && (v >> 20) <= key + 8u));
            }
        }
        if (there) {
            a = from;
            has = float2(1.0, 0.0);
            apart = 0.0;
            gone = true;
        }
    }
    [branch] if (has.x + has.y <= 0.0 && s.v != 0u) {
        // Neither shows it: the closest of what is around that one of them does show, by its depth. (Anything read here
        // would be a piece of what stands before it.)
        static const int2 ways[8] = { int2(1, 0), int2(-1, 0), int2(1, 1), int2(-1, 1), int2(1, -1), int2(-1, -1), int2(0, 1), int2(0, -1) };
        // (From each side by how near it is, so that no side's end is seen as a line.)
        for (uint k = 0; k < 8u; ++k)
            for (int r = 2; r <= 90; r += max(2, r / 3)) {
                const float2 by = float2(ways[k] * r) * to_out, there = shares(q + by, s, true);
                if (there.x + there.y > 0.0) {
                    // (A little past the edge, off what is smeared over it.)
                    const float2 off = by + float2(ways[k]) * 6.0, more = shares(q + off, s, false);
                    const bool past = more.x + more.y > 0.0;
                    const float2 to = past ? off : by, w = past ? more : there;
                    const float near = 1.0 / float(r * r);
                    filled += near * (w.x > w.y ? sampled(titleB, a + to).rgb * gain(a + to, q) : sampled(src, b + to).rgb * gain(b + to, q));
                    filled_by += near;
                    break;
                }
            }
    }
    [branch] if (has.x > 0.0 && has.y > 0.0 && apart > 0.015 && !s.hole && s.v != 0u) {
        const bool x = smear_reaches((flags & F_FROM_OLDER) != 0u ? 0u : 1u, a, s.m);
        const bool y = smear_reaches((flags & F_TO_NEWER) != 0u ? 2u : 1u, b, s.m);
        if (x != y) {
            has *= x ? float2(0.0, 1.0) : float2(1.0, 0.0);
            apart = 0.0;
            picked = true;
        }
    }
    // Of two that differ, not the one it is smeared in; and what only a smeared one shows, some pixels off the smear.
    float2 a_off = 0.0, b_off = 0.0;
    [branch] if (!gone && !picked && s.v != 0u && (apart > 0.02 || (has.x > 0.0) != (has.y > 0.0))) {
        const uint key = s.v >> 20;
        [branch] if (has.x > 0.0) {
            [branch] if ((flags & F_FROM_OLDER) != 0u)
                a_off = smeared_older(a, q, s);
            else
                a_off = smeared_middle(a, s.m, key);
        }
        [branch] if (has.y > 0.0) {
            [branch] if ((flags & F_TO_NEWER) != 0u)
                b_off = smeared_newer(b, s.m, nearness_of(s.v));
            else
                b_off = smeared_middle(b, s.m, key);
        }
        const bool x = any(a_off != 0.0), y = any(b_off != 0.0);
        if (has.x > 0.0 && has.y > 0.0 && x != y) {
            has *= x ? float2(0.0, 1.0) : float2(1.0, 0.0);
            apart = 0.0;
        }
    }
    float3 c;
    // Nothing to go by: what FSR's own picture has at this place, as with it alone, unless something that stands before is
    // there in it; then the ground around.
    bool plain = false;
    [branch] if (has.x + has.y <= 0.0 && s.v != 0u) {
        const int2 g = int2(floor(q / to_out));
        // (Not the ground that goes out at the bottom, under a car the camera follows: FSR's own has the car's end there again.)
        plain = filled_by <= 0.0 || q.y - s.m.y * (1.0 - t) < float(osz.y);
        for (int k = 0; k < 5; ++k) {
            const uint v = seen(half_grid, g + (k == 4 ? int2(0, 0) : int2(k & 1 ? 3 : -3, k & 2 ? 3 : -3)));
            plain = plain && (v >> 20) <= (s.v >> 20) + 24u;
        }
    }
    if (plain)
        c = (middle_first ? sampled(titleB, q) : sampled(src, q)).rgb;
    else if (filled_by > 0.0)
        c = filled / filled_by;
    else if (has.x + has.y <= 0.0)
        // Neither has it: the middle picture as it is.
        c = middle_first ? sharp(titleB, q) : sharp(src, q);
    else {
        float2 w = has * float2(1.0 - part, part);
        if (has.x > 0.0 && has.y > 0.0)
            // Both have it and differ: the middle picture alone.
            w = lerp(w, middle_first ? float2(has.x, 0.0) : float2(0.0, has.y), smoothstep(0.02, 0.06, apart));
        c = 0.0;
        if (w.x > 0.0) {
            float3 one = sharp(titleB, a);
            [branch] if (any(a_off != 0.0))
                one = off_smear(titleB, a, a_off, one);
            c += w.x * gain(a, q) * one;
        }
        if (w.y > 0.0) {
            float3 one = sharp(src, b);
            [branch] if (any(b_off != 0.0))
                one = off_smear(src, b, b_off, one);
            c += w.y * gain(b, q) * one;
        }
        c /= w.x + w.y;
    }

    asks = has.x > 0.0 && has.y > 0.0 && apart > 0.015 && s.v != 0u && (!s.hole || (s.front >> 20) > (s.v >> 20) + 6u);
    both = has.x > 0.0 && has.y > 0.0;
    return c;
}
[numthreads(8, 8, 1)] void between(uint3 id : SV_DispatchThreadID, uint3 of : SV_GroupThreadID) {
    lens_now = asfloat(lights.Load3(0u));
    const float2 q = float2(id.xy) + 0.5;
    const float part = (t - times.x) / (times.y - times.x);
    const bool in_it = all(id.xy < osz), middle_first = (flags & F_FROM_OLDER) == 0u;
    const bool held = lights.Load(GUESSES) > guesses_most();
    const uint four = 0u, mine = of.x | of.y << 3;
    who[four] = NOBODY;
    Seen s = (Seen)0;
    bool asks = false, both = false;
    float3 c = 0.0;
    [branch] if (in_it && !held)
        c = along_surface(q, part, middle_first, s, asks, both);
    GroupMemoryBarrierWithGroupSync();
    // The one nearest their middle stands for them.
    const int2 off = int2(of.xy) * 2 - 7;
    const uint rank = uint(dot(off, off)) << 8 | mine;
    if (asks) {
        uint was;
        InterlockedMin(who[four], rank, was);
    }
    GroupMemoryBarrierWithGroupSync();
    if (who[four] == rank) {
        whose_q[four] = q;
        whose_m[four] = s.m;
        whose_v[four] = s.v;
    }
    GroupMemoryBarrierWithGroupSync();
    const bool search = who[four] != NOBODY;
    uint n;
    [branch] if (search) {
        static const int2 around[8] = { int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1), int2(1, 1), int2(-1, 1), int2(1, -1), int2(-1, -1) };
        static const float rings[4] = { 16.0, 36.0, 64.0, 110.0 };
        const int2 g = int2(floor(whose_q[four] / to_out));
        for (n = mine; n < WAYS; n += 64u) {
            // (Of nothing, or of what is around at this time: where the newer frame has it, it is elsewhere.)
            float2 to = 0.0;
            if (n > 0u) {
                const int2 there = g + int2(float2(around[(n - 1u) & 7u]) * rings[(n - 1u) >> 3] / to_out);
                const uint v = seen(counts, there);
                // (What stands before goes no way of what is behind it.)
                to = v != 0u && (v >> 20) + 6u >= (whose_v[four] >> 20) ? motion_of(v, there) : whose_m[four];
            }
            tried[four * WAYS + n] = to;
            apart_by_way[four * WAYS + n] = 0u;
        }
    }
    if (mine == 0u)
        own_apart[four] = 0u;
    GroupMemoryBarrierWithGroupSync();
    [branch] if (search) {
        const float2 at = whose_q[four] + place_of(mine & 15u);
        uint was;
        [branch] if (mine < 16u)
            InterlockedAdd(own_apart[four], uint(differ(at, whose_m[four]) * 65536.0), was);
        for (n = mine >> 4; n < WAYS; n += 4u) {
            const float2 to = tried[four * WAYS + n], by = to - whose_m[four];
            [branch] if (dot(by, by) > 4.0)
                InterlockedAdd(apart_by_way[four * WAYS + n], uint(differ(at, to) * 65536.0), was);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (!in_it)
        return;
    [branch] if (held) {
        dst[id.xy] = float4(titleB.Load(int3(id.xy, 0)).rgb, 1.0);
        return;
    }
    float3 other = 0.0;
    const float2 beside_it = s.m - whose_m[four];
    [branch] if (asks && search && dot(beside_it, beside_it) < 64.0 + 0.01 * dot(s.m, s.m)) {
        const float own = float(own_apart[four]) / (16.0 * 65536.0);
        float least = own;
        for (n = 0u; n < WAYS; ++n) {
            const float2 to = tried[four * WAYS + n], by = to - whose_m[four];
            const float d = float(apart_by_way[four * WAYS + n]) / (16.0 * 65536.0) + 0.001;
            if (dot(by, by) > 4.0 && d < least) { least = d; other.xy = to; }
        }
        other.z = smoothstep(0.06, 0.03, least) * smoothstep(0.35, 0.65, 1.0 - least / max(own, 1e-4)) * smoothstep(0.02, 0.05, own);
    }
    // The light's way, from the four blocks around.
    const float2 at = q / float(BLOCK) - 0.5;
    const int2 g = int2(floor(at));
    const float2 f = at - float2(g);
    float won = 0.0, along = -1.0;
    float3 lit = 0.0;
    for (int k = 0; k < 4; ++k) {
        const uint2 n = blocks(), i = uint2(clamp(g + int2(k & 1, k >> 1), 0, int2(n) - 1));
        const uint2 v = lights.Load2(LIGHTS_AT + 8u * ((i.y + n.y) * n.x + i.x));
        float share = asfloat(v.y) * (k & 1 ? f.x : 1.0 - f.x) * (k >> 1 ? f.y : 1.0 - f.y);
        if (share <= 0.0)
            continue;
        const float2 way = float2(f16tof32(v.x), f16tof32(v.x >> 16)), one = in_first(q, way), two = in_second(q, way);
        const float3 first = lit_at(titleB, one, q), second = lit_at(src, two, q);
        float2 w = max(float2(inward(one) * (1.0 - part), inward(two) * part), 1e-4);
        // (Where the two do not agree along it either, the middle picture alone here too.)
        w = lerp(w, middle_first ? float2(1.0, 1e-4) : float2(1e-4, 1.0), smoothstep(0.03, 0.08, most(abs(first - second))));
        [branch] if (both) {
            if (along < 0.0)
                along = apart_near(q, s.m);
            share *= by_light(apart_near(q, way), along);
        }
        lit += share * (first * w.x + second * w.y) / (w.x + w.y);
        won += share;
    }
    if (won > 0.0)
        c = lerp(c, lit / won, won);
    [branch] if (other.z > 0.0) {
        const float2 one = in_first(q, other.xy), two = in_second(q, other.xy);
        c = lerp(c, lerp(lit_at(titleB, one, q), lit_at(src, two, q), part), other.z * (1.0 - won) * by_light(apart_near(q, other.xy), along < 0.0 ? apart_near(q, s.m) : along));
    }
    dst[id.xy] = float4(c, 1.0);
}

[numthreads(8, 8, 1)] void probe(uint3 id : SV_DispatchThreadID) {
    if (id.x >= 64u || id.y >= 36u)
        return;
    const int2 i = int2((float2(id.xy) + 0.5) * float2(osz) / float2(64.0, 36.0));
    const float3 o = src.Load(int3(i, 0)).rgb;
    uint was;
    if (most(abs(o - titleB.Load(int3(i, 0)).rgb)) > differs_min)
        counts.InterlockedAdd(at, 1u, was);
    if (most(abs(o - plainB.Load(int3(i, 0)).rgb)) > differs_min)
        counts.InterlockedAdd(at + 4u, 1u, was);
}
"#;

/// [`SOURCE`]'s flags of the same names.
const F_FROM_OLDER: u32 = 2;
const F_NEAR_IS_ONE: u32 = 4;
const F_TO_NEWER: u32 = 8;
const F_DEPTH: u32 = 16;
const BLOCK: u32 = 16;
/// `HELD` of [`SOURCE`]: where in `lights` the card says it held a pair at 2x.
const HELD: u64 = 60;
const CONSTANTS: usize = 36;

/// The passes' root constants (those after the fourteenth are `between`'s and its grids').
#[allow(clippy::too_many_arguments)]
fn constants(
    size: [u32; 2],
    vsz: [u32; 2],
    vscale: [f32; 2],
    s: f32,
    t: f32,
    flags: u32,
    at: u32,
    ui_min: f32,
    differs_min: f32,
) -> [u32; CONSTANTS] {
    let vsz = [vsz[0].max(1), vsz[1].max(1)];
    let vscale = vscale.map(|v| if v == 0.0 { 1.0 } else { v });
    let to_out = [
        size[0] as f32 / vsz[0] as f32,
        size[1] as f32 / vsz[1] as f32,
    ];
    let mut c = [0; CONSTANTS];
    c[..14].copy_from_slice(&[
        size[0],
        size[1],
        vsz[0],
        vsz[1],
        vscale[0].to_bits(),
        vscale[1].to_bits(),
        to_out[0].to_bits(),
        to_out[1].to_bits(),
        s.to_bits(),
        t.to_bits(),
        flags,
        at,
        ui_min.to_bits(),
        differs_min.to_bits(),
    ]);
    c
}

/// A format a shader can read a texture of `format` in (typeless to its float
/// kind); None for one our passes do not read.
pub(crate) fn typed(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format {
        DXGI_FORMAT_R16G16_TYPELESS => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R32G32B32A32_TYPELESS => DXGI_FORMAT_R32G32B32A32_FLOAT,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => DXGI_FORMAT_R10G10B10A2_UNORM,
        DXGI_FORMAT_R16G16_FLOAT
        | DXGI_FORMAT_R32G32_FLOAT
        | DXGI_FORMAT_R16G16_SNORM
        | DXGI_FORMAT_R16G16_UNORM
        | DXGI_FORMAT_R16G16B16A16_FLOAT
        | DXGI_FORMAT_R32G32B32A32_FLOAT
        | DXGI_FORMAT_R8G8B8A8_UNORM
        | DXGI_FORMAT_B8G8R8A8_UNORM
        | DXGI_FORMAT_R10G10B10A2_UNORM
        | DXGI_FORMAT_R11G11B10_FLOAT => format,
        _ => return None,
    })
}

/// What was written into `buffer` is there for what follows.
fn written(buffer: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: a borrowed pointer; the barrier never releases it.
                pResource: unsafe { std::mem::transmute_copy(buffer) },
            }),
        },
    }
}

/// The format a shader reads the depth of a texture of `format` in.
fn depth_view(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format {
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R16_UNORM => DXGI_FORMAT_R16_UNORM,
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_R24_UNORM_X8_TYPELESS => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
        _ => return None,
    })
}

fn format_of(texture: &ID3D12Resource) -> DXGI_FORMAT {
    // SAFETY: a live resource.
    unsafe { texture.GetDesc() }.Format
}

fn dims(texture: &ID3D12Resource) -> [u32; 2] {
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    [u32::try_from(desc.Width).unwrap_or(u32::MAX), desc.Height]
}

/// Sets of views a pass uses (five textures, one target), in a ring: a set
/// lasts until its list has run (at most a few passes a frame), and is
/// written again only once the fence says so ([`Gpu::views`], audit B/C 10).
const SETS: u32 = 64;
const PER_SET: u32 = 6;
/// The most passes one frame records (two checks and three warps): the ring
/// never comes round within one frame, whose list has not run yet.
const MOST_PASSES: u32 = 14;
const _: () = assert!(SETS >= 2 * MOST_PASSES);

/// Audit B/C 10: whether a set last used by the frame signalling `last` may
/// be written again by the frame signalling `this`, with the fence at
/// `completed`.
#[derive(Debug, PartialEq, Eq)]
enum Reuse {
    /// Its frame has run (or it was never used).
    Free,
    /// Its frame is still on the card: wait for `last` first.
    Wait(u64),
    /// Used by this very frame (not reached: [`MOST_PASSES`]); waiting would
    /// never end, as this frame's list has not been sent.
    ThisFrame,
}

fn reuse(last: u64, completed: u64, this: u64) -> Reuse {
    if last <= completed {
        Reuse::Free
    } else if last >= this {
        Reuse::ThisFrame
    } else {
        Reuse::Wait(last)
    }
}

/// What our passes run with.
struct Gpu {
    root: ID3D12RootSignature,
    warp: ID3D12PipelineState,
    between: ID3D12PipelineState,
    light: ID3D12PipelineState,
    calm: ID3D12PipelineState,
    lens: ID3D12PipelineState,
    lens_solve: ID3D12PipelineState,
    wipe: ID3D12PipelineState,
    splat: ID3D12PipelineState,
    reduce: ID3D12PipelineState,
    midway: ID3D12PipelineState,
    leaving: ID3D12PipelineState,
    left: ID3D12PipelineState,
    /// The buffers made for [`Gpu::grid`], with their sizes: a smaller one may still
    /// be on the card, and a new size is rare, so none is let go.
    grids: [Mutex<Vec<(u64, ID3D12Resource)>>; 5],
    /// [`Gpu::midway_inputs`]'s textures, by size (none let go, as above).
    mids: Mutex<Vec<([u32; 2], [ID3D12Resource; 2])>>,
    probe: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    /// Per set: the fence value of the frame that last used it (audit B/C 10).
    used: [AtomicU64; SETS as usize],
    queries: ID3D12QueryHeap,
    /// The check's counts (rests common), sixteen zero bytes, the read-back.
    counts: ID3D12Resource,
    zeros: ID3D12Resource,
    back: ID3D12Resource,
    mapped: *const u8,
    frequency: u64,
}

// SAFETY: D3D12 objects are free-threaded; the mapping is read under the state's lock.
unsafe impl Send for Gpu {}
// SAFETY: as above.
unsafe impl Sync for Gpu {}

impl Gpu {
    fn get() -> Option<&'static Gpu> {
        static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
        GPU.get_or_init(|| {
            let host = crate::host::host()?;
            match Gpu::new(host) {
                Ok(gpu) => {
                    tracing::info!("frame generation past 2x: our warp and check passes made");
                    Some(gpu)
                }
                Err(e) => {
                    tracing::warn!(error = %e, "frame generation past 2x: our passes could not be made; 2x");
                    None
                }
            }
        })
        .as_ref()
    }

    fn new(host: &crate::host::Host) -> windows::core::Result<Gpu> {
        use windows::core::s;
        let device = &host.device;
        let ranges = [
            D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 5,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: 0,
            },
            D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
                NumDescriptors: 1,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: 5,
            },
        ];
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 2,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: CONSTANTS as u32,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Descriptor: D3D12_ROOT_DESCRIPTOR {
                        ShaderRegister: 1,
                        RegisterSpace: 0,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Descriptor: D3D12_ROOT_DESCRIPTOR {
                        ShaderRegister: 2,
                        RegisterSpace: 0,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Descriptor: D3D12_ROOT_DESCRIPTOR {
                        ShaderRegister: 3,
                        RegisterSpace: 0,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        #[cfg(not(test))]
        let source = SOURCE;
        // (A test may try another source.)
        #[cfg(test)]
        let source = std::env::var("FG_SHADER").map_or_else(|_| SOURCE.to_owned(), |path| std::fs::read_to_string(path).unwrap());
        let warp_code = crate::host::compile(source.as_ref(), s!("warp"), s!("cs_5_1"))?;
        let between_code = crate::host::compile(source.as_ref(), s!("between"), s!("cs_5_1"))?;
        let light_code = crate::host::compile(source.as_ref(), s!("light"), s!("cs_5_1"))?;
        let calm_code = crate::host::compile(source.as_ref(), s!("calm"), s!("cs_5_1"))?;
        let lens_code = crate::host::compile(source.as_ref(), s!("lens"), s!("cs_5_1"))?;
        let lens_solve_code = crate::host::compile(source.as_ref(), s!("lens_solve"), s!("cs_5_1"))?;
        let wipe_code = crate::host::compile(source.as_ref(), s!("wipe"), s!("cs_5_1"))?;
        let splat_code = crate::host::compile(source.as_ref(), s!("splat"), s!("cs_5_1"))?;
        let midway_code = crate::host::compile(source.as_ref(), s!("midway"), s!("cs_5_1"))?;
        let reduce_code = crate::host::compile(source.as_ref(), s!("reduce"), s!("cs_5_1"))?;
        let leaving_code = crate::host::compile(source.as_ref(), s!("leaving"), s!("cs_5_1"))?;
        let left_code = crate::host::compile(source.as_ref(), s!("left"), s!("cs_5_1"))?;
        let probe_code = crate::host::compile(source.as_ref(), s!("probe"), s!("cs_5_1"))?;
        let frequency = host
            .queue_clock(crate::queues::GRAPHICS)
            .map_or(0, |(_, f)| f);
        let buffer = |width: u64| D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: width,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let default = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let readback = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_READBACK,
            ..Default::default()
        };
        // SAFETY: descriptions that point at live data through each call; the
        // blobs' bytes used before they go; plain creation and queries; a
        // read-back buffer may stay mapped.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let pso = |code: &[u8]| -> windows::core::Result<ID3D12PipelineState> {
                device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
            };
            let warp = pso(&warp_code)?;
            let between = pso(&between_code)?;
            let light = pso(&light_code)?;
            let calm = pso(&calm_code)?;
            let lens = pso(&lens_code)?;
            let lens_solve = pso(&lens_solve_code)?;
            let wipe = pso(&wipe_code)?;
            let splat = pso(&splat_code)?;
            let midway = pso(&midway_code)?;
            let reduce = pso(&reduce_code)?;
            let leaving = pso(&leaving_code)?;
            let left = pso(&left_code)?;
            let probe = pso(&probe_code)?;
            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let heap: ID3D12DescriptorHeap =
                device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: SETS * PER_SET,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })?;
            let mut queries: Option<ID3D12QueryHeap> = None;
            device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                    Count: SLOTS as u32 * STAMPS,
                    NodeMask: 0,
                },
                &mut queries,
            )?;
            let mut counts: Option<ID3D12Resource> = None;
            let mut uav = buffer(SLOTS as u64 * 16);
            uav.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
            device.CreateCommittedResource(
                &default,
                D3D12_HEAP_FLAG_NONE,
                &uav,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut counts,
            )?;
            // Committed memory comes zeroed (no CREATE_NOT_ZEROED).
            let mut zeros: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(
                &default,
                D3D12_HEAP_FLAG_NONE,
                &buffer(16),
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut zeros,
            )?;
            let mut back: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(
                &readback,
                D3D12_HEAP_FLAG_NONE,
                &buffer(SLOTS as u64 * SLOT_BYTES),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut back,
            )?;
            let (counts, zeros, back) = (
                counts.ok_or_else(windows::core::Error::empty)?,
                zeros.ok_or_else(windows::core::Error::empty)?,
                back.ok_or_else(windows::core::Error::empty)?,
            );
            crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &default, &counts);
            crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &default, &zeros);
            crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &readback, &back);
            let mut at = std::ptr::null_mut();
            back.Map(0, None, Some(&mut at))?;
            Ok(Gpu {
                cpu: heap.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: heap.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                heap,
                next: AtomicU32::new(0),
                used: [const { AtomicU64::new(0) }; SETS as usize],
                root,
                warp,
                between,
                light,
                calm,
                lens,
                lens_solve,
                wipe,
                splat,
                midway,
                reduce,
                leaving,
                left,
                grids: [const { Mutex::new(Vec::new()) }; 5],
                mids: Mutex::new(Vec::new()),
                probe,
                queries: queries.ok_or_else(windows::core::Error::empty)?,
                counts,
                zeros,
                back,
                mapped: at.cast::<u8>().cast_const(),
                frequency,
            })
        }
    }

    /// The buffer of one of [`SOURCE`]'s grids (the third: `light`'s blocks) for motion vectors of `size`: a dword a texel.
    fn grid(&self, host: &crate::host::Host, which: usize, size: [u32; 2]) -> Option<ID3D12Resource> {
        let bytes = 4 * u64::from(size[0]) * u64::from(size[1]);
        let mut grids = self.grids[which].lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, grid)) = grids.iter().find(|(has, _)| *has >= bytes) {
            return Some(grid.clone());
        }
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes.max(4),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: a plain creation.
        unsafe {
            host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made)
        }
        .ok()?;
        let made = made?;
        crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, &made);
        grids.push((bytes, made.clone()));
        Some(made)
    }

    /// The middle picture's motion vectors and depth, of `size`, at rest where a shader reads them.
    fn midway_inputs(&self, size: [u32; 2]) -> Option<[ID3D12Resource; 2]> {
        let mut mids = self.mids.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, made)) = mids.iter().find(|(has, _)| *has == size) {
            return Some(made.clone());
        }
        let make = |format| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(size[0]),
                Height: size[1],
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            crate::dlssfg::texture(&desc, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)
        };
        let made = [make(DXGI_FORMAT_R16G16_FLOAT)?, make(DXGI_FORMAT_R32_FLOAT)?];
        mids.push((size, made.clone()));
        Some(made)
    }

    /// A set of views: `read` as t0..t4, `target` as u0; its table's address.
    /// For the frame signalling `value` on `fence`: a set whose last frame is
    /// still on the card is waited for before it is written (audit B/C 10).
    fn views(
        &self,
        host: &crate::host::Host,
        read: [&ID3D12Resource; 5],
        target: &ID3D12Resource,
        value: u64,
        fence: Option<&ID3D12Fence>,
    ) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        let set = self.next.fetch_add(1, Relaxed) % SETS;
        let last = self.used[set as usize].swap(value, Relaxed);
        if let Some(fence) = fence {
            // SAFETY: our live fence.
            let completed = unsafe { fence.GetCompletedValue() };
            match reuse(last, completed, value) {
                Reuse::Free => {}
                Reuse::Wait(last) => {
                    RING_WAITS.fetch_add(1, Relaxed);
                    // SAFETY: our live fence; no event: returns once it reaches `last`.
                    if let Err(e) = unsafe { fence.SetEventOnCompletion(last, windows::Win32::Foundation::HANDLE::default()) } {
                        tracing::warn!(error = %e, "frame generation past 2x: waiting for a set of views failed");
                    }
                }
                Reuse::ThisFrame => {
                    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                    if !SAID.swap(true, Relaxed) {
                        tracing::warn!("frame generation past 2x: the ring of views came round within one frame (said once)");
                    }
                }
            }
        }
        let at = |k: u32| (set * PER_SET + k) * self.step;
        for (k, texture) in read.iter().enumerate() {
            let format = format_of(texture);
            let format = typed(format).or_else(|| depth_view(format)).unwrap_or(format);
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MostDetailedMip: 0,
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            };
            let cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: self.cpu + at(k as u32) as usize,
            };
            // SAFETY: a slot of our heap; a live texture.
            unsafe {
                host.device
                    .CreateShaderResourceView(*texture, Some(&view), cpu);
            }
            crate::shows::wrote(cpu, Some(texture), "as a view of frame generation past 2x");
        }
        let target_view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: typed(format_of(target)).unwrap_or_else(|| format_of(target)),
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_UAV {
                    MipSlice: 0,
                    PlaneSlice: 0,
                },
            },
        };
        let cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + at(5) as usize,
        };
        // SAFETY: as above; a texture made with unordered access.
        unsafe {
            host.device.CreateUnorderedAccessView(
                target,
                None::<&ID3D12Resource>,
                Some(&target_view),
                cpu,
            );
        }
        crate::shows::wrote(cpu, Some(target), "as a target of frame generation past 2x");
        D3D12_GPU_DESCRIPTOR_HANDLE {
            ptr: self.gpu + u64::from(at(0)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_do_nothing_past_2x_when_both_switches_are_off() {
        let c = Config::from_text(None, None, None);
        assert!(!c.active());
        assert_eq!(c.offer(), 1);
        // (The test process sets neither switch.)
        assert!(!config().active());
        assert_eq!(fsr_offer(), 1);
        assert_eq!(live_most(1), 1);
        assert!(begin(1, 120.0, true, DXGI_FORMAT_R16G16_FLOAT, 0, 1, None).is_none());
        assert_eq!(status_note(3), "");
        // Audit B/C 10: a set of views is written again only once its frame has run.
        assert_eq!(reuse(0, 0, 1), Reuse::Free, "never used");
        assert_eq!(reuse(40, 40, 57), Reuse::Free, "its frame has run");
        assert_eq!(reuse(41, 40, 57), Reuse::Wait(41), "its frame is on the card: wait for it");
        assert_eq!(reuse(57, 40, 57), Reuse::ThisFrame, "never waited for: this frame's list is not sent");
        assert!(SETS >= 2 * MOST_PASSES);
        let on = Config::from_text(Some("3"), None, Some("60"));
        assert!(on.active() && on.offer() == 3 && on.min_fps == 60.0);
        assert_eq!(Config::from_text(Some("2"), Some("1"), None).offer(), 3);
    }

    #[test]
    fn should_show_only_the_first_output_until_fsr_is_seen_writing_the_others() {
        let testing = plan_for(3, Mode::Native(Native::START));
        assert_eq!(
            (testing.fsr_slot, testing.native, testing.probe),
            (0, 2, true)
        );
        assert_eq!(testing.shown, [(1, 2, 0)]);
        let honoured = plan_for(3, Mode::Native(Native::Honoured));
        assert!(!honoured.probe);
        assert_eq!(honoured.shown, [(1, 4, 0), (2, 4, 1), (3, 4, 2)]);
        assert_eq!(plan_for(2, Mode::Native(Native::Refused)), Plan::standard());
        assert_eq!(plan_for(1, Mode::Native(Native::START)), Plan::standard());
        assert_eq!(plan_for(1, Mode::Standard), Plan::standard());
    }

    #[test]
    fn should_decide_fsrs_count_only_from_frames_with_movement() {
        let mut n = Native::START;
        // A still picture tells nothing.
        for _ in 0..100 {
            n = n.observe(0, 0, 0);
        }
        assert!(matches!(
            n,
            Native::Testing {
                readings: 100,
                moving: 0,
                ..
            }
        ));
        // Moving, extra output written and unlike the first: honoured after 8.
        for _ in 0..7 {
            n = n.observe(500, 400, 300);
        }
        assert!(matches!(n, Native::Testing { .. }));
        assert_eq!(n.observe(500, 400, 300), Native::Honoured);
        // The extra output left as the title's picture (not written): refused.
        let mut r = Native::START;
        for _ in 0..PROBE_DECIDE {
            r = r.observe(500, 0, 500);
        }
        assert_eq!(r, Native::Refused);
        // A copy of the first output is not another frame.
        let mut c = Native::START;
        for _ in 0..PROBE_DECIDE {
            c = c.observe(500, 500, 0);
        }
        assert_eq!(c, Native::Refused);
        // Undecided for too long: refused; decided states stay.
        let mut u = Native::START;
        for _ in 0..PROBE_MOST {
            u = u.observe(0, 0, 0);
        }
        assert_eq!(u, Native::Refused);
        assert_eq!(Native::Honoured.observe(0, 0, 0), Native::Honoured);
    }

    #[test]
    fn should_warp_from_the_nearest_frame_and_fall_back_to_the_middle_when_not_ready() {
        let three = plan_for(2, Mode::Own { ready: true });
        assert_eq!(three.fsr_slot, 1);
        assert_eq!(three.shown, [(1, 3, 0), (2, 3, 1)]);
        // FSR's slot is read before it is written over.
        assert_eq!(three.extras[0].from, Source::Slot(1));
        assert_eq!(three.extras[1].to, 1);
        let four = plan_for(3, Mode::Own { ready: true });
        assert_eq!(four.shown, [(1, 4, 0), (2, 4, 1), (3, 4, 2)]);
        for e in three.extras.iter().chain(&four.extras) {
            assert!((e.t - e.s).abs() <= 0.34, "{e:?}");
            // FSR's middle picture is not read where it is written over.
            assert!(e.middle.is_none_or(|k| k != e.to), "{e:?}");
        }
        assert!(four.extras.iter().all(|e| e.middle == Some(four.fsr_slot)));
        assert_eq!(plan_for(3, Mode::Own { ready: false }).shown, [(1, 2, 1)]);
        assert_eq!(plan_for(1, Mode::Own { ready: true }), Plan::standard());
    }

    #[test]
    fn should_pace_pictures_at_their_times_and_the_titles_last() {
        let i = Duration::from_millis(20);
        let (first, at, kept) = timeline(i, &[(1, 2, 0)]);
        assert_eq!(
            (first, kept),
            (Duration::from_millis(10), Duration::from_millis(10))
        );
        assert_eq!(at, [(Duration::ZERO, 0)]);
        let (first, at, kept) = timeline(i, &[(1, 4, 0), (2, 4, 1), (3, 4, 2)]);
        assert_eq!(first, Duration::from_millis(5));
        assert_eq!(
            at,
            [
                (Duration::ZERO, 0),
                (Duration::from_millis(5), 1),
                (Duration::from_millis(10), 2)
            ]
        );
        assert_eq!(kept, Duration::from_millis(15));
        // Held at 2x within a 4x slot set: the middle frame, then the title's half a frame later.
        let (_, at, kept) = timeline(i, &[(1, 2, 1)]);
        assert_eq!(
            (at, kept),
            (vec![(Duration::ZERO, 1)], Duration::from_millis(10))
        );
        // The same as the old even steps (interval / (each + 1)).
        let i = Duration::from_micros(33_333);
        let (_, at, kept) = timeline(i, &[(1, 3, 0), (2, 3, 1)]);
        let step = i / 3;
        assert!(
            at[1].0.abs_diff(step) <= Duration::from_nanos(2)
                && kept.abs_diff(step * 2) <= Duration::from_nanos(2)
        );
    }

    #[test]
    fn should_label_what_is_shown_for_the_overlay() {
        assert_eq!(label_for(4, true, 30.0), "4x Experimental");
        assert_eq!(label_for(3, true, 30.0), "3x Experimental");
        assert_eq!(label_for(2, true, 30.0), "2x FSR (Experimental, base under 30 fps)");
        assert_eq!(label_for(2, false, 30.0), "2x FSR");
    }

    #[test]
    fn should_offer_nothing_past_2x_without_a_switch() {
        let off = Config::from_text(None, None, None);
        assert!(!off.active() && off.offer() == 1 && off.min_fps == 30.0);
    }

    #[test]
    fn should_gate_the_own_way_on_the_base_rate_with_a_band() {
        assert!(!gate(false, 49.0, 50.0));
        assert!(gate(false, 50.0, 50.0));
        assert!(gate(true, 46.0, 50.0));
        assert!(!gate(true, 44.0, 50.0));
    }

    #[test]
    fn should_compile_the_warp_and_check_passes() {
        use windows::core::s;
        crate::host::compile(SOURCE, s!("warp"), s!("cs_5_1")).expect("warp compiles");
        for (name, entry) in [("between", s!("between")), ("light", s!("light")), ("calm", s!("calm")), ("lens", s!("lens")), ("lens_solve", s!("lens_solve")), ("wipe", s!("wipe")), ("splat", s!("splat"))] {
            crate::host::compile(SOURCE, entry, s!("cs_5_1")).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        crate::host::compile(SOURCE, s!("probe"), s!("cs_5_1")).expect("check compiles");
    }

    #[test]
    fn should_read_the_motion_vectors_in_a_typed_format() {
        assert_eq!(
            typed(DXGI_FORMAT_R16G16_TYPELESS),
            Some(DXGI_FORMAT_R16G16_FLOAT)
        );
        assert_eq!(
            typed(DXGI_FORMAT_R16G16_FLOAT),
            Some(DXGI_FORMAT_R16G16_FLOAT)
        );
        assert_eq!(typed(DXGI_FORMAT_R32_TYPELESS), None);
        let c = constants(
            [2560, 1440],
            [1712, 960],
            [0.0, 2.0],
            0.5,
            0.25,
            1,
            8,
            0.01,
            0.005,
        );
        assert_eq!(f32::from_bits(c[4]), 1.0);
        assert!((f32::from_bits(c[6]) - 2560.0 / 1712.0).abs() < 1e-6);
        assert_eq!((c[10], c[11]), (1, 8));
    }

    /// The scene of the test below at time `t`: a finely textured ground going right, a box in front
    /// of it going left, two legs of a runner passing each other and, on the ground, a soft shadow going its own way,
    /// which the motion vectors do not know of; its colour, and the way across and the depth of what is seen.
    fn scene(x: usize, y: usize, t: f32) -> ([u8; 4], (f32, f32)) {
        let at = |xf: f32, yf: f32| {
            let left = 340.3 - 35.6 * t;
            let boxed = xf >= left && xf < left + 90.0 && (120.0..230.0).contains(&yf);
            // (Across, width, way and depth of each leg, the near one first.)
            let leg = [(506.0, 15.0, 26.0, 0.12), (534.0, 13.0, -24.0, 0.11)]
                .into_iter()
                .find(|(at, wide, way, _)| (at + way * t..at + way * t + wide).contains(&xf) && (110.0..240.0).contains(&yf));
            let u = if let Some((at, _, way, _)) = leg { xf - at - way * t } else if boxed { xf - left } else { xf - 27.4 * t };
            let wave = |a: f32, b: f32, c: f32| ((u * a + yf * b + c).sin() * 0.5 + 0.5) * 110.0;
            let mut c = if let Some((_, wide, ..)) = leg {
                [150.0 + 60.0 * (u / wide * 3.0).sin(), 100.0 + wave(0.0, 0.21, wide) * 0.4, 80.0]
            } else if boxed {
                [230.0 - wave(0.41, 0.05, 0.0) * 0.5, 40.0 + wave(1.13, 0.17, 1.0) * 0.4, 30.0]
            } else {
                [20.0 + wave(0.31, 0.47, 2.0) * 0.6, 60.0 + wave(1.27, -0.39, 0.5), 110.0 + wave(0.75, 0.93, 3.0)]
            };
            if !boxed && leg.is_none() {
                let edge = |v: f32| (v / 6.0).clamp(0.0, 1.0);
                let from = 130.0 + 9.0 * t;
                let dark = edge(xf - from) * edge(from + 70.0 - xf) * edge(yf - 250.0) * edge(330.0 - yf);
                c = c.map(|c| c * (1.0 - 0.5 * dark));
            }
            (c, leg.map_or(if boxed { (-35.6, 0.2) } else { (27.4, 0.01) }, |(_, _, way, depth)| (way, depth)))
        };
        // (Four points a pixel, as an antialiased picture has.)
        let mut sum = [0.0; 3];
        for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
            let (c, _) = at(x as f32 + dx, y as f32 + dy);
            (0..3).for_each(|k| sum[k] += c[k] / 4.0);
        }
        (sum.map(|c| c.round() as u8).iter().copied().chain([255]).collect::<Vec<_>>().try_into().unwrap(), at(x as f32 + 0.5, y as f32 + 0.5).1)
    }

    // The 4x frame's two pictures of ours against the true ones, by the old way (one source) and between two.
    #[test]
    #[ignore = "requires a D3D12 adapter"]
    fn should_make_pictures_nearer_the_truth_between_two_than_from_one() {
        const W: usize = 640;
        const H: usize = 360;
        let host = crate::host::host().expect("a D3D12 device");
        let gpu = Gpu::get().expect("our passes");
        let npsr = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let rest = D3D12_RESOURCE_STATE_COPY_SOURCE;
        let desc = |format| D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: W as u64,
            Height: H as u32,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let pitch = (W * 4).next_multiple_of(256);
        let buffer = |heap, state| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: (pitch * H) as u64,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: a plain creation.
            unsafe {
                host.device.CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made,
                )
            }
            .unwrap();
            made.unwrap()
        };
        let texture = |format| crate::dlssfg::texture(&desc(format), D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
        let place = |buffer: &ID3D12Resource, format| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: the location borrows the buffer for the call it is used in.
            pResource: unsafe { std::mem::transmute_copy(buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: format, Width: W as u32, Height: H as u32, Depth: 1, RowPitch: pitch as u32,
                    },
                },
            },
        };
        let whole = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let (rgba, rg) = (DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R16G16_SNORM);
        let picture = |t: f32| -> Vec<u8> {
            (0..H).flat_map(|y| (0..W).flat_map(move |x| scene(x, y, t).0)).collect()
        };
        // From the newer frame to the older, of 64 pixels (the vectors' scale below).
        let vectors: Vec<u8> = (0..H)
            .flat_map(|y| {
                (0..W).flat_map(move |x| {
                    let m = -scene(x, y, 1.0).1.0;
                    let [a, b] = ((m / 64.0 * 32767.0) as i16).to_le_bytes();
                    [a, b, 0, 0]
                })
            })
            .collect();
        // SAFETY: a queue, lists and buffers of the test's own, waited for before anything is let go.
        unsafe {
            let queue: ID3D12CommandQueue = host.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let sent = std::cell::Cell::new(0u64);
            let run = |record: &dyn Fn(&ID3D12GraphicsCommandList)| {
                let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList =
                    host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                record(&list);
                list.Close().unwrap();
                queue.ExecuteCommandLists(&[Some(windows::core::Interface::cast(&list).unwrap())]);
                sent.set(sent.get() + 1);
                queue.Signal(&fence, sent.get()).unwrap();
                fence.SetEventOnCompletion(sent.get(), windows::Win32::Foundation::HANDLE::default()).unwrap();
                host.device.GetDeviceRemovedReason().unwrap();
            };
            let filled = |bytes: &[u8], format, state| {
                let up = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut at = std::ptr::null_mut();
                up.Map(0, None, Some(&mut at)).unwrap();
                for y in 0..H {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr().add(y * W * 4), at.cast::<u8>().add(y * pitch), W * 4);
                }
                up.Unmap(0, None);
                let to = texture(format);
                run(&|list| {
                    list.CopyTextureRegion(&whole(&to), 0, 0, 0, &place(&up, format), None);
                    list.ResourceBarrier(&[transition(&to, D3D12_RESOURCE_STATE_COPY_DEST, state)]);
                });
                to
            };
            let kept = filled(&picture(1.0), rgba, npsr);
            let earlier = filled(&picture(0.0), rgba, rest);
            let vectors = filled(&vectors, rg, npsr);
            let depths = |t: f32| -> Vec<u8> {
                (0..H).flat_map(|y| (0..W).flat_map(move |x| scene(x, y, t).1.1.to_le_bytes())).collect()
            };
            let depth = filled(&depths(1.0), DXGI_FORMAT_R32_FLOAT, npsr);
            let depth_before = filled(&depths(0.0), DXGI_FORMAT_R32_FLOAT, npsr);
            let generated: Vec<_> = (0..3).map(|_| filled(&picture(0.5), rgba, rest)).collect();
            // The mean error over the picture, near the box (what it hides and uncovers), at the shadow and at the legs.
            let error = |texture: &ID3D12Resource, t: f32| -> [f64; 4] {
                let back = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
                run(&|list| list.CopyTextureRegion(&place(&back, rgba), 0, 0, 0, &whole(texture), None));
                let mut at = std::ptr::null_mut();
                back.Map(0, None, Some(&mut at)).unwrap();
                let (mut sum, mut n) = ([0f64; 4], [0f64; 4]);
                for y in 8..H - 8 {
                    for x in 48..W - 48 {
                        let truth = scene(x, y, t).0;
                        let got = std::slice::from_raw_parts(at.cast::<u8>().add(y * pitch + x * 4), 3);
                        let d: f64 = (0..3).map(|c| f64::from(got[c].abs_diff(truth[c]))).sum::<f64>() / 3.0;
                        let near = (290..445).contains(&x) && (112..238).contains(&y);
                        let shadow = (125..215).contains(&x) && (248..332).contains(&y);
                        let legs = (500..555).contains(&x) && (105..245).contains(&y);
                        for (k, counts) in [true, near, shadow, legs].into_iter().enumerate() {
                            if counts {
                                sum[k] += d;
                                n[k] += 1.0;
                            }
                        }
                    }
                }
                back.Unmap(0, None);
                [0, 1, 2, 3].map(|k| sum[k] / n[k])
            };
            let make = |two: bool, middle: f32| {
                run(&|list| {
                    list.ResourceBarrier(&[transition(&generated[1], rest, D3D12_RESOURCE_STATE_COPY_DEST)]);
                });
                let other = filled(&picture(middle), rgba, rest);
                run(&|list| {
                    list.CopyResource(&generated[1], &other);
                    list.ResourceBarrier(&[transition(&generated[1], D3D12_RESOURCE_STATE_COPY_DEST, rest)]);
                });
                let plan = plan_for(3, Mode::Own { ready: true });
                let frame = Frame { plan, slot: Some(0), value: 0, gpu: Some(gpu), fence: None };
                run(&|list| {
                    frame.after_generate(host, list, &Inputs {
                        kept: &kept,
                        earlier: two.then_some(&earlier),
                        generated: &generated,
                        rest,
                        hudless: None,
                        vectors: &vectors,
                        vectors_size: [W as u32, H as u32],
                        vectors_scale: [64.0, 64.0],
                        depth: Some((&depth, [W as u32, H as u32], true)),
                        depth_before: Some(&depth_before),
                        jitter: [[0.0; 2]; 2],
                        back: None,
                        forth: None,
                    }, &|| false);
                });
                [error(&generated[0], 0.25), error(&generated[2], 0.75)]
            };
            let one = make(false, 0.5);
            let two = make(true, 0.5);
            println!("mean error of 255 [picture, near the box, at the shadow, at the legs] at 1/4 and 3/4:");
            println!("from one {one:.2?}\nbetween two {two:.2?}");
            for k in 0..2 {
                // (The shadow is where the middle picture has it, a few pixels off, and never twice.)
                // (The last: the scene's hard outlines a texel out, for the title's smooth ones to come whole.)
                assert!(two[k][0] < 1.0 && two[k][1] < 1.6 && two[k][2] < 5.6 && two[k][3] < 4.0, "{two:?}");
            }
        }
    }

    // What a 4x frame's passes cost at the size played. Prints only.
    #[test]
    #[ignore = "a measurement: requires an idle D3D12 adapter"]
    fn measure_our_passes_at_1440p() {
        const FRAMES: u64 = 60;
        let host = crate::host::host().expect("a D3D12 device");
        let gpu = Gpu::get().expect("our passes");
        let (npsr, rest) = (D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_SOURCE);
        let made = |[w, h]: [u32; 2], format, state| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(w),
                Height: h,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            crate::dlssfg::texture(&desc, state).unwrap()
        };
        let (out, render) = ([2560, 1440], [1968, 1104]);
        let kept = made(out, DXGI_FORMAT_R8G8B8A8_UNORM, npsr);
        let earlier = made(out, DXGI_FORMAT_R8G8B8A8_UNORM, rest);
        let generated: Vec<_> = (0..3).map(|_| made(out, DXGI_FORMAT_R8G8B8A8_UNORM, rest)).collect();
        let vectors = made(render, DXGI_FORMAT_R16G16_FLOAT, npsr);
        let depth = made(render, DXGI_FORMAT_R32_FLOAT, npsr);
        for by_depth in [false, true] {
            // SAFETY: a queue and lists of the test's own, waited for before anything is let go.
            unsafe {
                let queue: ID3D12CommandQueue = host.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
                let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                let lists: Vec<_> = (0..FRAMES)
                    .map(|k| {
                        let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                        // (Every frame's views are the same: a set written again while read holds what it held.)
                        let frame = Frame { plan: plan_for(3, Mode::Own { ready: true }), slot: Some(k as usize % SLOTS), value: k, gpu: Some(gpu), fence: None };
                        frame.after_generate(host, &list, &Inputs {
                            kept: &kept, earlier: Some(&earlier), generated: &generated, rest, hudless: None,
                            vectors: &vectors, vectors_size: render, vectors_scale: [1.0, 1.0],
                            depth: by_depth.then_some((&depth, render, true)),
                            depth_before: Some(&depth),
                            jitter: [[0.0; 2]; 2],
                            back: Some([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]),
                            forth: None,
                        }, &|| false);
                        list.Close().unwrap();
                        (allocator, Some(windows::core::Interface::cast::<ID3D12CommandList>(&list).unwrap()))
                    })
                    .collect();
                let began = Instant::now();
                for (_, list) in &lists {
                    queue.ExecuteCommandLists(std::slice::from_ref(list));
                }
                queue.Signal(&fence, 1).unwrap();
                fence.SetEventOnCompletion(1, windows::Win32::Foundation::HANDLE::default()).unwrap();
                println!("by depth {by_depth}: {:.2} ms a frame", began.elapsed().as_secs_f64() * 1e3 / FRAMES as f64);
                host.device.GetDeviceRemovedReason().unwrap();
            }
        }
    }

    // The pictures made again from frames kept of the title (`BOGDY_FG_KEEP`), for looking at: FG_FRAMES names the
    // folder, FG_OUT where the pictures go (raw, as wide as they are).
    #[test]
    #[ignore = "requires a D3D12 adapter and frames kept of the title"]
    fn make_again_the_pictures_of_kept_frames() {
        let (Ok(from), Ok(out)) = (std::env::var("FG_FRAMES"), std::env::var("FG_OUT")) else { return };
        let host = crate::host::host().expect("a D3D12 device");
        let gpu = Gpu::get().expect("our passes");
        let (npsr, rest) = (D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_SOURCE);
        let mut texts: Vec<_> = std::fs::read_dir(from).unwrap().flatten().map(|e| e.path()).collect();
        texts.retain(|p| p.extension().is_some_and(|e| e == "txt"));
        for path in texts {
            let text = std::fs::read_to_string(&path).unwrap();
            let bytes = std::fs::read(path.with_extension("bin")).unwrap();
            let after = |name: &str| text.lines().next().unwrap().split(&format!("{name} ")).nth(1).unwrap();
            let numbers = |name: &str, n: usize| -> Vec<f64> {
                let found = after(name).split(|c: char| !(c.is_ascii_digit() || "+-.e".contains(c))).filter_map(|w| w.parse().ok());
                found.take(n).collect()
            };
            let pair = |name| <[f64; 2]>::try_from(numbers(name, 2)).unwrap();
            let view = |name| {
                let n = numbers(name, 16);
                std::array::from_fn(|r| std::array::from_fn(|c| n[r * 4 + c]))
            };
            let render = pair("render").map(|v| v as u32);
            // SAFETY: a queue, lists and buffers of the test's own, waited for before anything is let go.
            unsafe {
                let queue: ID3D12CommandQueue = host.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
                let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                let sent = std::cell::Cell::new(0u64);
                let run = |record: &dyn Fn(&ID3D12GraphicsCommandList)| {
                    let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let list: ID3D12GraphicsCommandList =
                        host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                    record(&list);
                    list.Close().unwrap();
                    queue.ExecuteCommandLists(&[Some(windows::core::Interface::cast(&list).unwrap())]);
                    sent.set(sent.get() + 1);
                    queue.Signal(&fence, sent.get()).unwrap();
                    fence.SetEventOnCompletion(sent.get(), windows::Win32::Foundation::HANDLE::default()).unwrap();
                    host.device.GetDeviceRemovedReason().unwrap();
                };
                let buffer = |heap, bytes: usize, state| {
                    let desc = D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER, Width: bytes as u64, Height: 1, DepthOrArraySize: 1, MipLevels: 1,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ..Default::default()
                    };
                    let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
                    let mut made: Option<ID3D12Resource> = None;
                    host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made).unwrap();
                    let made = made.unwrap();
                    let mut at = std::ptr::null_mut();
                    made.Map(0, None, Some(&mut at)).unwrap();
                    (made, at.cast::<u8>())
                };
                let place = |buffer: &ID3D12Resource, offset, format, w, h, pitch| D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(buffer),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: offset,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: w, Height: h, Depth: 1, RowPitch: pitch },
                        },
                    },
                };
                let whole = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(texture),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                let (up, at) = buffer(D3D12_HEAP_TYPE_UPLOAD, bytes.len(), D3D12_RESOURCE_STATE_GENERIC_READ);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
                let mut size = [0; 2];
                let mut texture = |name: &str, state| {
                    let line = text.lines().find(|l| l.split(' ').next() == Some(name)).unwrap();
                    let n: Vec<u32> = line.split(' ').skip(1).map(|w| w.parse().unwrap()).collect();
                    let format = if n[4] == 39 { DXGI_FORMAT_R32_FLOAT } else { DXGI_FORMAT(n[4] as i32) };
                    let desc = D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: u64::from(n[1]), Height: n[2], DepthOrArraySize: 1,
                        MipLevels: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, ..Default::default()
                    };
                    let to = crate::dlssfg::texture(&desc, D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
                    run(&|list| {
                        list.CopyTextureRegion(&whole(&to), 0, 0, 0, &place(&up, u64::from(n[0]), format, n[1], n[2], n[3]), None);
                        list.ResourceBarrier(&[transition(&to, D3D12_RESOURCE_STATE_COPY_DEST, state)]);
                    });
                    if name == "newer" {
                        size = [n[1], n[2]];
                    }
                    to
                };
                let (earlier, kept) = (texture("older", rest), texture("newer", npsr));
                let (vectors, depth, depth_before) = (texture("vectors", npsr), texture("depth", npsr), texture("depth_before", npsr));
                let generated = ["quarter", "half", "three_quarters"].map(|n| texture(n, rest));
                // (`FG_SMALL=1920x1080`: made at that size, as for a window smaller than the picture.)
                let small = std::env::var("FG_SMALL").ok().and_then(|v| {
                    let (w, h) = v.split_once('x')?;
                    Some([w.parse::<u32>().ok()?, h.parse::<u32>().ok()?])
                });
                let least = small.map_or(render, |s| [render[0].min(s[0]), render[1].min(s[1])]);
                let per = [0, 1].map(|k| f64::from(least[k]) / f64::from(render[k]));
                let of_render = |name| {
                    let v = pair(name);
                    [v[0] * per[0], v[1] * per[1]]
                };
                let (earlier, kept, vectors, depth, depth_before, generated) = if let Some(small) = small {
                    let like = |size: [u32; 2], format, flags| {
                        let desc = D3D12_RESOURCE_DESC {
                            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: u64::from(size[0]), Height: size[1], DepthOrArraySize: 1,
                            MipLevels: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Flags: flags, ..Default::default()
                        };
                        crate::dlssfg::texture(&desc, npsr).unwrap()
                    };
                    // (A target view is found by its texture's address, which one of the frame before may have had.)
                    crate::host::invalidate_target_views();
                    let (target, read) = (D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
                    let format = format_of(&kept);
                    let picture = |from: &ID3D12Resource, is, then| {
                        let to = like(small, format, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
                        run(&|list| {
                            list.ResourceBarrier(&[transition(from, is, read), transition(&to, npsr, target)]);
                            assert!(crate::planes::resize(host, list, from, &to, small, format));
                            list.ResourceBarrier(&[transition(&to, target, then)]);
                        });
                        to
                    };
                    let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
                    let inputs = |depth: &ID3D12Resource| {
                        let to = [like(least, typed(format_of(&vectors)).unwrap(), uav), like(least, DXGI_FORMAT_R32_FLOAT, uav)];
                        run(&|list| reduce(host, list, [&vectors, depth], render, [&to[0], &to[1]], least, 0, &fence));
                        to
                    };
                    let ([v, d], [_, before]) = (inputs(&depth), inputs(&depth_before));
                    let made = [0; 3].map(|_| {
                        let t = like(small, format, uav);
                        run(&|list| list.ResourceBarrier(&[transition(&t, npsr, rest)]));
                        t
                    });
                    let both = (picture(&earlier, rest, rest), picture(&kept, npsr, npsr));
                    size = small;
                    (both.0, both.1, v, d, before, made)
                } else {
                    (earlier, kept, vectors, depth, depth_before, generated)
                };
                let vectors_size = if small.is_some() { least } else { pair("vectors_size").map(|v| v as u32) };
                let render = least;
                let fov = numbers("fov", 1)[0];
                let camera = |to_world| crate::dlssfg::View::for_test(to_world, fov, f64::from(size[0]) / f64::from(size[1]));
                let frame = Frame { plan: plan_for(3, Mode::Own { ready: true }), slot: Some(0), value: 0, gpu: Some(gpu), fence: None };
                let inputs = || Inputs {
                        kept: &kept, earlier: Some(&earlier), generated: &generated, rest, hudless: None,
                        vectors: &vectors,
                        vectors_size,
                        vectors_scale: of_render("vectors_scale").map(|v| v as f32),
                        depth: Some((&depth, render, after("inverted").starts_with("true"))),
                        depth_before: Some(&depth_before),
                        jitter: [of_render("jitter"), of_render("jitter_before")].map(|j| j.map(|v| v as f32)),
                        back: Some(camera(view("view")).back_to(&camera(view("view_before")), pair("planes"))),
                        forth: Some(camera(view("view_before")).back_to(&camera(view("view")), pair("planes"))),
                };
                let record = |frame: &Frame, list: &ID3D12GraphicsCommandList| frame.after_generate(host, list, &inputs(), &|| false);
                for _ in 0..4 {
                    run(&|list| record(&frame, list));
                }
                // (What it costs on a real frame, the uploads and waits left out by many runs in one list, no more than the ring of views holds.)
                let began = Instant::now();
                run(&|list| {
                    for _ in 0..7 {
                        let frame = Frame { plan: plan_for(3, Mode::Own { ready: true }), slot: Some(0), value: 0, gpu: Some(gpu), fence: None };
                        record(&frame, list);
                    }
                });
                let held = gpu.mapped.add(8 * STAMPS as usize).read_volatile();
                assert!(held <= 1, "{held}");
                println!("{}: {:.2} ms a frame, held at 2x: {held}", path.file_stem().unwrap().to_string_lossy(), began.elapsed().as_secs_f64() * 1e3 / 7.0);
                // As in a run: FSR once more in each half (`FG_OWN_PASSES` leaves the pictures above).
                if std::env::var_os("FG_OWN_PASSES").is_none() {
                    let inverted = after("inverted").starts_with("true");
                    crate::ffx::prepare().expect("the runtime");
                    let format = format_of(&kept);
                    let context = crate::fsrfg::Context::make(size, format, render, crate::fsrfg::flags(inverted, false, false, format)).expect("a context");
                    let middle_context = crate::fsrfg::Context::make(size, format, render, crate::fsrfg::flags(inverted, false, false, format)).expect("a context");
                    let (now, was) = (view("view"), view("view_before"));
                    let axis = |m: &[[f64; 4]; 4], r: usize, sign: f64| std::array::from_fn::<f32, 3, _>(|i| (m[r][i] * sign) as f32);
                    let axes = |m| [axis(m, 0, 1.0), axis(m, 1, 1.0), axis(m, 2, -1.0), axis(m, 3, 1.0)];
                    let [right, up, forward, position] = axes(&now);
                    let given = crate::fsrfg::Frame {
                        swap_chain: std::ptr::null_mut(), depth: &depth, vectors: &vectors, picture: &kept, output: None, extra_outputs: &[],
                        size, rect: [0, 0, size[0] as i32, size[1] as i32], format, render, jitter: of_render("jitter").map(|v| v as f32),
                        vectors_scale: of_render("vectors_scale").map(|v| v as f32), planes: pair("planes").map(|v| v as f32),
                        fov: fov as f32, frame_ms: numbers("frame_ms", 1)[0] as f32, reset: false, position, up, right, forward, hudless: None,
                    };
                    // (Each time from the older picture: the same frame again is no next frame. The last time it has been
                    // given that one twice, so it has a past as in a run.)
                    for seed in [true, true, false] {
                        if !seed {
                            let i = inputs();
                            let [right, up, forward, position] = axes(&was);
                            for reset in [true, false] {
                                run(&|list| {
                                    let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
                                    list.ResourceBarrier(&[transition(&earlier, rest, npsr), transition(&generated[0], rest, uav)]);
                                    context.generate(list, &crate::fsrfg::Frame {
                                        picture: &earlier, depth: i.depth_before.unwrap(), vectors_scale: [1e-6; 2], output: Some(&generated[0]),
                                        reset, right, up, forward, position, ..given
                                    }).unwrap();
                                    list.ResourceBarrier(&[transition(&earlier, npsr, rest), transition(&generated[0], uav, rest)]);
                                });
                            }
                        }
                        // (The middle picture as FSR makes it, for scenes that came with the true one.)
                        if std::env::var_os("FG_MIDDLE").is_some() {
                            run(&|list| {
                                let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
                                let [right, up, forward, position] = axes(&was);
                                list.ResourceBarrier(&[transition(&earlier, rest, npsr), transition(&generated[1], rest, uav)]);
                                for (picture, depth, reset) in [(&earlier, &depth_before, true), (&earlier, &depth_before, false)] {
                                    middle_context.generate(list, &crate::fsrfg::Frame {
                                        picture, depth, vectors_scale: [1e-6; 2], output: Some(&generated[1]), reset, right, up, forward, position, ..given
                                    }).unwrap();
                                }
                                middle_context.generate(list, &crate::fsrfg::Frame { output: Some(&generated[1]), ..given }).unwrap();
                                list.ResourceBarrier(&[transition(&earlier, npsr, rest), transition(&generated[1], uav, rest)]);
                            });
                        }
                        let began = Instant::now();
                        run(&|list| {
                            let i = inputs();
                            frame.halves(host, list, &i, &context, &given, Some(axes(&was)), seed).unwrap();
                        });
                        println!("  FSR {} in each half: {:.2} ms", context.provider, began.elapsed().as_secs_f64() * 1e3);
                    }
                }
                let pitch = (size[0] * 4).next_multiple_of(256);
                for (name, made) in [("quarter", &generated[0]), ("half", &generated[1]), ("three_quarters", &generated[2])] {
                    let (back, at) = buffer(D3D12_HEAP_TYPE_READBACK, (pitch * size[1]) as usize, D3D12_RESOURCE_STATE_COPY_DEST);
                    run(&|list| {
                        let to = place(&back, 0, format_of(made), size[0], size[1], pitch);
                        list.CopyTextureRegion(&to, 0, 0, 0, &whole(made), None);
                    });
                    let picture = std::slice::from_raw_parts(at, (pitch * size[1]) as usize);
                    let file = format!("{}-{name}.raw", path.file_stem().unwrap().to_string_lossy());
                    std::fs::write(std::path::Path::new(&out).join(file), picture).unwrap();
                }
            }
        }
    }
}
