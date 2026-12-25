//! The submit path's zones in the profiler (builds that are its client,
//! `bogdy_tracy::ON`; nothing otherwise): the title's queue calls and
//! present, the frame event wait, the layer's places around a submission
//! ([`enter`]), the stages of a submission one after another inside it
//! ([`submission`], [`to`]), and the waits and host calls inside those
//! ([`within`], [`host`]).
//!
//! A place entered is a zone until its guard goes; a stage is a zone from
//! its [`to`] until the next one or the end of the place it is in. A place
//! entered inside a stage is a zone inside the stage's, its own stages end
//! with it, and the stage goes on after it: zones end in the order they
//! began.
//! A reader of the trace finds the frames by "the title's present".

use std::cell::RefCell;
use bogdy_tracy::Zone;

/// A place or stage that has a zone.
#[derive(Clone, Copy)]
pub(crate) enum Place {
    // `Host::submit`, stage by stage.
    /// Waiting for the submission lock.
    Lock,
    /// `plan_card_order`.
    Plan,
    /// `late_blocked` and the settle or wait it asks for.
    Blocked,
    /// The sweep, with the settle made for it.
    Sweep,
    /// `make_waiting`, `shadow::preparing`.
    Begin,
    /// The one write-watch asking, its rechecks and the settles they ask for.
    AskOnce,
    /// `run_deferred` of each list (with its planned fills' wait).
    Steps,
    /// `prelude` of each list.
    Preludes,
    /// `Batch::flush`.
    Flush,
    /// `ask_once_end`, `take_snapshots`, the settle for card results.
    Snapshots,
    PiecesSend,
    TextureSend,
    SmallSend,
    CardBefore,
    /// The host's `ExecuteCommandLists` of the lists, its `Signal`, the
    /// card clock's signal.
    Execute,
    /// After the send: the ranges the flight declares, until the return.
    After,
    /// A submission that is waited for: from its execute to the return.
    Sync,
    // Outside `Host::submit`.
    /// The title's `ExecuteCommandLists`, outside what is below.
    Queue,
    /// `execute_late` around its submission: joining the line of flights.
    Join,
    /// `execute_late` after the join: the settle or wait it asks for
    /// (fewer than 256 lists in the air; bottom-of-pipe writes).
    Most,
    /// `land`: landed flights' lists reset and kept.
    Land,
    /// `queue::release_held`, outside the submissions it makes.
    Release,
    /// The title's present, outside the above.
    Present,
    /// The title's queue `Signal`.
    Signal,
    /// The title's queue `Wait`.
    Wait,
    /// The frame event wait (`frame::wait`, sleeping to the tick).
    FrameWait,
    // Morelarpvnz-AMD: parts inside the stages above, entered as places, so the
    // stage's time leaves them out (the submit ahead parts line).
    /// `mips::submission`, the kept textures' look, once a submission.
    MipsKeep,
    /// `Host::mips_send`, less the above.
    MipsSend,
    /// `Host::texture_drain`.
    TexDrain,
    /// The texture events' due slots.
    TexDue,
    /// The texture events' lingered slots.
    TexLinger,
    /// `Host::heap_send`.
    HeapSend,
    /// `Host::small_send` (taken buffers' and objects' bytes).
    OwnedSend,
    /// `Host::object_send`.
    ObjectSend,
    /// `descriptor::make_waiting`.
    MakeWaiting,
    /// `slotfree::send`.
    SlotFree,
    /// `list_fence_submitted`.
    Ledger,
    /// The queues' order for the submission (`order`, `title_ordered`).
    Ordered,
    /// `shadow::preparing`.
    Preparing,
    /// A list on the short path.
    ShortPath,
    /// A list on the barrier path.
    BarrierPath,
    /// `Host::flush_prelude` of a list's prelude.
    PreludeFlush,
    /// `Host::signal_copies`.
    CopySignal,
    /// `sparse::send` and `poolheap::send`.
    TileSend,
    /// A title list's own close, parked for the submit thread.
    TitleClose,
}

/// A wait or host call inside a place ([`within`]).
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// Waiting for flights to land, or for the card.
    Landings,
    /// Waiting for the submission lock outside a submission.
    Lock,
    /// A host call of the layer's own: list resets and closes,
    /// `ExecuteCommandLists`, `UpdateTileMappings`, signals.
    Host,
}

thread_local! {
    /// The zone of the stage this thread is in.
    static STAGE: RefCell<Option<Zone>> = const { RefCell::new(None) };
}

fn of(place: Place) -> Zone {
    use bogdy_tracy::location as at;
    if !bogdy_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match place {
        Place::Lock => at!("submit: the submission lock"),
        Place::Plan => at!("submit: plan_card_order"),
        Place::Blocked => at!("submit: late_blocked"),
        Place::Sweep => at!("submit: sweep"),
        Place::Begin => at!("submit: make_waiting"),
        Place::AskOnce => at!("submit: the write-watch asking"),
        Place::Steps => at!("submit: steps (copies, refreshes, fills)"),
        Place::Preludes => at!("submit: preludes"),
        Place::Flush => at!("submit: flushes"),
        Place::Snapshots => at!("submit: snapshots"),
        Place::PiecesSend => at!("submit: pieces_send"),
        Place::TextureSend => at!("submit: texture_send"),
        Place::SmallSend => at!("submit: small_send"),
        Place::CardBefore => at!("submit: card_before"),
        Place::Execute => at!("submit: execute and signal"),
        Place::After => at!("submit: after the send"),
        Place::Sync => at!("submit: waited-for submission"),
        Place::Queue => at!("the title's ExecuteCommandLists"),
        Place::Join => at!("execute_late: join the line"),
        Place::Most => at!("execute_late: the wait under 256 lists"),
        Place::Land => at!("land: lists reset"),
        Place::Release => at!("release_held"),
        Place::Present => at!("the title's present"),
        Place::Signal => at!("the title's queue Signal"),
        Place::Wait => at!("the title's queue Wait"),
        Place::FrameWait => at!("frame event wait"),
        Place::MipsKeep => at!("submit: mips kept look"),
        Place::MipsSend => at!("submit: mips_send"),
        Place::TexDrain => at!("submit: texture_drain"),
        Place::TexDue => at!("submit: texture events due"),
        Place::TexLinger => at!("submit: texture events lingered"),
        Place::HeapSend => at!("submit: heap_send"),
        Place::OwnedSend => at!("submit: owned small_send"),
        Place::ObjectSend => at!("submit: object_send"),
        Place::MakeWaiting => at!("submit: make_waiting"),
        Place::SlotFree => at!("submit: slotfree send"),
        Place::Ledger => at!("submit: list fence ledger"),
        Place::Ordered => at!("submit: queue order"),
        Place::Preparing => at!("submit: shadow preparing"),
        Place::ShortPath => at!("submit: short path list"),
        Place::BarrierPath => at!("submit: barrier path list"),
        Place::PreludeFlush => at!("submit: flush_prelude"),
        Place::CopySignal => at!("submit: signal_copies"),
        Place::TileSend => at!("submit: tile mappings"),
        Place::TitleClose => at!("submit: title list close"),
    })
}

/// A place's zone and the stage it interrupts, until the guard goes.
#[must_use]
pub(crate) struct Opened {
    zone: Option<Zone>,
    outer: Option<Zone>,
    #[cfg(feature = "diagnostics")]
    timed: bool,
}

impl Opened {
    fn new(_place: Place) -> Self {
        Self {
            zone: None,
            outer: None,
            #[cfg(feature = "diagnostics")]
            timed: timing::open(_place),
        }
    }
}

/// In `place` until the guard goes.
pub(crate) fn enter(place: Place) -> Opened {
    let mut opened = Opened::new(place);
    if bogdy_tracy::ON {
        opened.zone = Some(of(place));
        opened.outer = STAGE.with(|s| s.take());
    }
    opened
}

/// `Host::submit` until the guard goes: its first stage is the lock.
pub(crate) fn submission() -> Opened {
    let mut opened = Opened::new(Place::Lock);
    if bogdy_tracy::ON {
        opened.zone = Some(bogdy_tracy::zone!("submission"));
        opened.outer = STAGE.with(|s| s.replace(Some(of(Place::Lock))));
    }
    opened
}

impl Drop for Opened {
    fn drop(&mut self) {
        #[cfg(feature = "diagnostics")]
        if self.timed {
            timing::close();
        }
        if !bogdy_tracy::ON {
            return;
        }
        // Its last stage, then itself, then the stage it interrupted
        // goes on: zones end in the order they began.
        drop(STAGE.with(|s| s.take()));
        drop(self.zone.take());
        let outer = self.outer.take();
        STAGE.with(|s| *s.borrow_mut() = outer);
    }
}

/// The next stage of a submission (or the next part of a place).
pub(crate) fn to(place: Place) {
    #[cfg(feature = "diagnostics")]
    timing::to(place);
    if !bogdy_tracy::ON {
        return;
    }
    drop(STAGE.with(|s| s.take()));
    let next = of(place);
    STAGE.with(|s| *s.borrow_mut() = Some(next));
}

/// A wait or host call, a zone until it goes.
pub(crate) fn within(kind: Kind) -> Zone {
    use bogdy_tracy::location as at;
    if !bogdy_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match kind {
        Kind::Landings => at!("wait: landings or the card"),
        Kind::Lock => at!("wait: the submission lock"),
        Kind::Host => at!("host call"),
    })
}

/// `f`, a host call of the layer's own ([`Kind::Host`]).
pub(crate) fn host<R>(f: impl FnOnce() -> R) -> R {
    let _host = within(Kind::Host);
    f()
}

/// Morelarpvnz-AMD: the places' and stages' own time while profiling diagnostic builds (the zones
/// above are the profiler's only), for the submit ahead line
/// (`crate::submitahead::line`): which part of a submission the frame's
/// processor time goes to. A place or stage counts until the next stage or
/// its end; one entered inside it pauses it (the zones' order). Two clock
/// reads a change, some 600 a frame.
#[cfg(feature = "diagnostics")]
mod timing {
    use super::Place;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::time::Instant;

    pub(super) const PLACES: usize = Place::TitleClose as usize + 1;

    /// Nanoseconds by place since the last line.
    pub(super) static NS: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];

    struct State {
        /// The place or stage counting now, since when.
        now: Option<(Place, Instant)>,
        /// For each open place, the one it paused (or none).
        paused: Vec<Option<Place>>,
    }

    thread_local! {
        static STATE: RefCell<State> = const { RefCell::new(State { now: None, paused: Vec::new() }) };
    }

    fn count(open: Option<(Place, Instant)>, now: Instant) {
        if let Some((place, since)) = open {
            NS[place as usize].fetch_add(now.duration_since(since).as_nanos() as u64, Relaxed);
        }
    }

    pub(super) fn open(place: Place) -> bool {
        if !crate::prof::sampling() {
            return false;
        }
        open_at(place, Instant::now());
        true
    }

    fn open_at(place: Place, now: Instant) {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let paused = s.now.take();
            count(paused, now);
            s.paused.push(paused.map(|(p, _)| p));
            s.now = Some((place, now));
        });
    }

    pub(super) fn to(place: Place) {
        if crate::prof::sampling() {
            to_at(place, Instant::now());
        }
    }

    fn to_at(place: Place, now: Instant) {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            // (A stage only inside an open place: none counts on unclosed.)
            if s.paused.is_empty() {
                return;
            }
            count(s.now.take(), now);
            s.now = Some((place, now));
        });
    }

    pub(super) fn close() {
        close_at(Instant::now());
    }

    fn close_at(now: Instant) {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            count(s.now.take(), now);
            s.now = s.paused.pop().flatten().map(|p| (p, now));
        });
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn inactive_profiler_leaves_the_timing_stack_empty() {
            if crate::prof::sampling() {
                return;
            }
            let guard = super::super::enter(Place::Join);
            assert!(!guard.timed);
            super::super::to(Place::Steps);
            STATE.with(|s| assert!(s.borrow().now.is_none() && s.borrow().paused.is_empty()));
        }

        #[test]
        fn short_intervals_accumulate_before_conversion() {
            let counter = &NS[Place::TitleClose as usize];
            let before = counter.load(Relaxed);
            let start = Instant::now();
            for _ in 0..3 {
                count(Some((Place::TitleClose, start)), start + std::time::Duration::from_nanos(450));
            }
            assert_eq!(counter.load(Relaxed) - before, 1350);
        }

        /// A nested place pauses the outer one, which goes on after it.
        #[test]
        fn nested_places_count_their_own_time() {
            let before: Vec<u64> = NS.iter().map(|a| a.load(Relaxed)).collect();
            let start = Instant::now();
            let at = |ms| start + std::time::Duration::from_millis(ms);
            open_at(Place::Join, start);
            open_at(Place::Lock, at(2));
            to_at(Place::Steps, at(5));
            close_at(at(12));
            close_at(at(23));
            let got = |p: Place| NS[p as usize].load(Relaxed) - before[p as usize];
            assert_eq!(got(Place::Join), 13_000_000);
            assert_eq!(got(Place::Lock), 3_000_000);
            assert_eq!(got(Place::Steps), 7_000_000);
            STATE.with(|s| assert!(s.borrow().now.is_none() && s.borrow().paused.is_empty()));
        }
    }
}

/// The places' and stages' processor-or-wait time a frame over `frames`
/// frames since the last call, the most first (at most `top`), as text.
#[cfg(feature = "diagnostics")]
pub(crate) fn per_frame_text(frames: f64, top: usize) -> String {
    use std::sync::atomic::Ordering::Relaxed;
    if frames <= 0.0 {
        return String::new();
    }
    let mut all: Vec<(usize, u64)> = timing::NS.iter().map(|a| a.swap(0, Relaxed)).enumerate().filter(|(_, ns)| *ns > 0).collect();
    all.sort_by_key(|a| std::cmp::Reverse(a.1));
    all.iter()
        .take(top)
        .map(|&(i, ns)| format!("{} {:.2}", name(i), ns as f64 / 1e6 / frames))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A short name of place `i` (its discriminant) for the log.
#[cfg(feature = "diagnostics")]
fn name(i: usize) -> &'static str {
    const NAMES: [&str; timing::PLACES] = [
        "lock", "plan", "blocked", "sweep", "begin", "ask_once", "steps", "preludes", "flush", "snapshots",
        "pieces_send", "texture_send", "small_send", "card_before", "execute", "after", "sync", "queue", "join",
        "most", "land", "release", "present", "signal", "wait", "frame_wait", "mips_keep", "mips_send", "tex_drain",
        "tex_due", "tex_linger", "heap_send", "owned_send", "object_send", "make_waiting", "slot_free", "ledger",
        "ordered", "preparing", "short_path", "barrier_path", "prelude_flush", "copy_signal", "tile_send",
        "title_close",
    ];
    NAMES.get(i).copied().unwrap_or("?")
}
