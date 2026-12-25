// The interface id, structures, bit field and call sequence below follow
// AMD's `ffx_antilag2_dx12.h` (Anti-Lag 2.0 SDK), which carries this notice:
//
// Copyright (c) 2024 Advanced Micro Devices, Inc. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

//! AMD Radeon Anti-Lag 2 (AMD's driver low latency mode): the
//! driver holds the title's update thread just before a game tick reads its
//! input until the card can take the frame that tick makes, so the input is
//! read as late as it can be and fewer frames wait in the queue. Latency
//! only: it gives no frames a second.
//!
//! Off unless `VICTORY_ANTILAG2=1` (or the settings' `antilag2 = on`, the
//! menu's "AMD Radeon Anti-Lag 2"), and then only on an AMD card whose
//! driver offers it (RX 5000 or newer, Adrenalin 24.7.1 or newer for
//! D3D12). Anywhere else it stays off with one line in the log.
//! `VICTORY_ANTILAG2_MAX_FPS` (default 0, none) is the driver's own frame
//! limit, given with the mode.
//!
//! The calls are those of AMD's header-only SDK (`ffx_antilag2_dx12.h`,
//! AntiLag2-SDK, MIT licence, Copyright (c) 2024 Advanced Micro Devices,
//! Inc.), written here in Rust from that header: `AmdExtD3DCreateInterface`
//! of the driver's already loaded `amdxc64.dll` gives `IAmdExtAntiLagApi`,
//! whose one method `UpdateAntiLagState` takes a version 1 structure (the
//! mode and the frame limit), null (the wait), or a version 2 structure
//! (the frame generation signals). Nothing is loaded that the driver has
//! not loaded already. BaysideVI's `antilag2.rs` (7858ddd5) was read for the
//! idea only; no code is taken from it.
//!
//! Where the layer calls it, by the SDK's rules:
//!
//! - `Update` "just before the input to the game is polled": at the start of
//!   the title's in-game tick on its update thread (`apps/bogdy`
//!   `hooks::ingame_ticking`), whose job
//!   graph reads the pads. The mode is given to the driver there too, only
//!   when it changes, as the SDK's `Update` does. A build with no tick hook
//!   has no place for the wait: the mode stays off, the log says so where
//!   the hooks are placed and the menu's row says so too.
//! - `MarkEndOfFrameRendering` once the frame's work is submitted and
//!   before the present: at the title's present, after the queues ran
//!   ([`frame_rendered`]), only while frame generation runs, the case the
//!   SDK asks for it.
//! - `SetFrameGenFrameType` just before each swap chain present of frame
//!   generation ([`frame_type`]): the layer drives FSR's generation by hand
//!   and presents both pictures itself ([`crate::dlssfg`]), so AMD's
//!   replacement swap chain, which would make this call from the swap
//!   chain's private data, is not there to make it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use windows::core::{GUID, Interface};

/// The switch that asks for the mode, and the one of its frame limit.
pub const SWITCH: &str = "VICTORY_ANTILAG2";
pub const MAX_FPS_SWITCH: &str = "VICTORY_ANTILAG2_MAX_FPS";

/// `IAmdExtAntiLagApi`'s interface id.
const IID_ANTILAG_API: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);

/// `IAmdExtAntiLagApi`'s table: `IUnknown`'s three, then
/// `UpdateAntiLagState(void*)`.
#[repr(C)]
struct Vtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    update_anti_lag_state: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}

/// `APIData_v1`: the mode and the frame limit.
#[repr(C)]
struct StateV1 {
    size: u32,
    version: u32,
    /// 1 on, 2 off.
    mode: u32,
    control: *const u8,
    control_length: u32,
    max_fps: u32,
}

/// `APIData_v2`: the frame generation signals.
#[repr(C)]
struct SignalsV2 {
    size: u32,
    version: u32,
    /// `APIData_v2::Flags`, a bit field from the lowest bit.
    flags: u32,
    frame_index: u64,
    reserved: [u64; 19],
}

const _: () = assert!(size_of::<StateV1>() == 32 && size_of::<SignalsV2>() == 176);
const _: () = assert!(
    std::mem::offset_of!(StateV1, control) == 16
        && std::mem::offset_of!(SignalsV2, frame_index) == 16
);

const MODE_ON: u32 = 1;
const MODE_OFF: u32 = 2;

/// `APIData_v2::Flags`' bits: `unused0`, `unused1`, then these.
#[allow(dead_code)] // VIctory Bogdy: ported from V2.1, not wired on the upstream base yet
const SIGNAL_FRAME_TYPE: u32 = 1 << 2;
#[allow(dead_code)] // VIctory Bogdy: ported from V2.1, not wired on the upstream base yet
const INTERPOLATED: u32 = 1 << 3;
const SIGNAL_END_OF_FRAME: u32 = 1 << 5;

/// The driver's interface: it lives as long as the process, as the host
/// device does, and is never released.
struct Api {
    iface: usize,
}

impl Api {
    /// `UpdateAntiLagState(data)`.
    fn update(&self, data: *mut c_void) -> i32 {
        let this = self.iface as *mut c_void;
        // SAFETY: a live `IAmdExtAntiLagApi` (a COM object whose first word
        // is its table) and null or a structure of a version it takes.
        unsafe {
            let vtbl = *this.cast::<*const Vtbl>();
            ((*vtbl).update_anti_lag_state)(this, data)
        }
    }

    fn signal(&self, flags: u32) -> i32 {
        let mut data = SignalsV2 {
            size: size_of::<SignalsV2>() as u32,
            version: 2,
            flags,
            frame_index: 0,
            reserved: [0; 19],
        };
        self.update((&raw mut data).cast())
    }
}

/// Whether a switch's text asks for the mode: `1`, `on`, `true`, `yes`.
pub fn asked(text: Option<&str>) -> bool {
    text.is_some_and(|t| {
        matches!(
            t.trim().to_ascii_lowercase().as_str(),
            "1" | "on" | "true" | "yes"
        )
    })
}

/// The driver's frame limit a switch's text gives: 0 (none) for no text,
/// text that is not a number, or 0; at most 1000.
pub fn max_fps(text: Option<&str>) -> u32 {
    text.and_then(|t| t.trim().parse::<u32>().ok())
        .unwrap_or(0)
        .min(1000)
}

/// The mode and the frame limit as one word, for one atomic: on above the
/// limit.
const fn word(on: bool, fps: u32) -> u64 {
    (on as u64) << 32 | fps as u64
}

const fn unword(w: u64) -> (bool, u32) {
    (w >> 32 & 1 != 0, w as u32)
}

/// What is asked for (`UNREAD` before the switches are first read), what
/// was last given to the driver (`NONE` before the first), and whether the
/// driver has the mode on.
static WANTED: AtomicU64 = AtomicU64::new(UNREAD);
static GIVEN: AtomicU64 = AtomicU64::new(NONE);
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// V2.8: whether the driver's Anti-Lag 2 is on now (the frame latency wait
/// of `BOGDY_FRAME_LATENCY` steps aside for it).
pub(crate) fn is_on() -> bool {
    ACTIVE.load(Relaxed)
}
const UNREAD: u64 = u64::MAX;
const NONE: u64 = u64::MAX - 1;

/// The driver's interface, or why there is none; looked for when the mode
/// is first asked to be on.
static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// Reads the switches again (the settings changed them): from any thread,
/// taken at the next game tick.
pub fn changed() {
    // Off unless asked (V1.4 measured a frame-rate cost with it on): the
    // switch, else the settings file's `antilag2` (F10 row, AMD only).
    WANTED.store(
        word(
            asked(bogdy_core::switches::var(SWITCH).as_deref()),
            max_fps(bogdy_core::switches::var(MAX_FPS_SWITCH).as_deref()),
        ),
        Relaxed,
    );
}

fn wanted() -> u64 {
    if WANTED.load(Relaxed) == UNREAD {
        changed();
    }
    WANTED.load(Relaxed)
}

/// The title's in-game tick is hooked: the wait has its place.
static TICK_HOOKED: AtomicBool = AtomicBool::new(false);

/// The hook of the title's in-game tick is placed (`apps/bogdy`
/// `hooks::frame_ticks`); without it the mode can never be given.
pub fn tick_hooked() {
    TICK_HOOKED.store(true, Relaxed);
}

/// For the settings menu: how the mode stands now.
pub fn status() -> String {
    let wanted = wanted();
    let (on, _) = unword(wanted);
    if !on {
        return String::new();
    }
    if !TICK_HOOKED.load(Relaxed) {
        return "This game build has no tick to wait at; left off.".to_owned();
    }
    // What `tick_begin` gives: with frame generation running it is off
    // (`BOGDY_ANTILAG_WITH_FG`), which is said, not "given at the next frame".
    let fg = fg_running();
    let paused = paused_for_fg(wanted, fg, with_fg());
    if paused != wanted && GIVEN.load(Relaxed) == paused {
        return "Paused while frame generation runs (BOGDY_ANTILAG_WITH_FG=1 keeps it on).".to_owned();
    }
    if GIVEN.load(Relaxed) != with_base_cap(paused, fg, crate::fgcap::target_now()) {
        return "Given to the driver at the title's next frame.".to_owned();
    }
    match API.get() {
        Some(Err(why)) => format!("Not there: {why}."),
        _ if !ACTIVE.load(Relaxed) => "The driver refused the mode.".to_owned(),
        _ => String::new(),
    }
}

/// Gives the mode asked for to the driver, one thread at a time (the SDK's
/// `Update`: only when it changed).
#[cold]
fn give(wanted: u64) {
    static GIVING: Mutex<()> = Mutex::new(());
    let _one = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    if GIVEN.load(Relaxed) == wanted {
        return;
    }
    let (on, fps) = unword(wanted);
    // No host device yet: asked again at the next tick, so the lookup does
    // not keep "no host device" for the whole run.
    if on && API.get().is_none() && crate::host::host().is_none() {
        return;
    }
    // Off with the driver never asked: nothing to tell it.
    let api = if on {
        Some(API.get_or_init(load))
    } else {
        API.get()
    };
    let active = match api {
        None => false,
        Some(Err(why)) => {
            if on {
                tracing::info!("Anti-Lag 2: not available, left off: {why}");
            }
            false
        }
        Some(Ok(api)) => {
            let mut state = StateV1 {
                size: size_of::<StateV1>() as u32,
                version: 1,
                mode: if on { MODE_ON } else { MODE_OFF },
                control: std::ptr::null(),
                control_length: 0,
                max_fps: fps,
            };
            let hr = api.update((&raw mut state).cast());
            if hr < 0 {
                tracing::warn!(
                    hr = format_args!("{hr:#x}"),
                    on,
                    "Anti-Lag 2: the driver refused the mode"
                );
                false
            } else if on {
                tracing::info!(
                    max_fps = fps,
                    "Anti-Lag 2: on; the update thread waits before each game tick for as long as the driver says"
                );
                true
            } else {
                tracing::info!("Anti-Lag 2: off");
                false
            }
        }
    };
    ACTIVE.store(active, Relaxed);
    // Morelarpvnz-AMD: what AMD's swap chain reads at each present ([`give_to_swap_chain`]).
    let iface = if active { API.get().and_then(|a| a.as_ref().ok()).map_or(0, |a| a.iface) } else { 0 };
    FFX_CONTEXT.store(iface, Relaxed);
    GIVEN.store(wanted, Relaxed);
}

/// Morelarpvnz-AMD: the context AMD's frame generation swap chain is given
/// ([`give_to_swap_chain`]). Its first word is the driver's interface while
/// the mode is on, else 0. The swap chain (`amd_fidelityfx_framegeneration_dx12`,
/// FSR 4.0.2, read in its code) reads that word at every present and, when
/// it is not 0, signals the picture's type (`UpdateAntiLagState`, version 2,
/// flags 4, plus 8 for a generated one) just before presenting it; it reads
/// nothing else of the context.
static FFX_CONTEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The swap chain's private data `IID_IFfxAntiLag2Data`: the context and
/// whether it is used (16 bytes, the size the swap chain asks for).
#[repr(C)]
struct FfxAntiLag2Data {
    context: *const c_void,
    enabled: bool,
}

const _: () = assert!(size_of::<FfxAntiLag2Data>() == 16 && std::mem::offset_of!(FfxAntiLag2Data, enabled) == 8);

/// `IID_IFfxAntiLag2Data` (in the swap chain's code at its one look-up).
const IID_FFX_ANTILAG2_DATA: GUID = GUID::from_u128(0x5083ae5b_8070_4fca_8ee5_3582dd367d13);

/// Whether AMD's swap chain signals the frame types ([`give_to_swap_chain`]
/// succeeded on the swap chain now presenting).
static SWAP_CHAIN_SIGNALS: AtomicBool = AtomicBool::new(false);

/// Morelarpvnz-AMD: the swap chain presenting is not AMD's (`crate::fsrfg_proxy::wrap`).
pub(crate) fn no_swap_chain_signals() {
    SWAP_CHAIN_SIGNALS.store(false, Relaxed);
}

/// Morelarpvnz-AMD: AMD's frame generation swap chain (`crate::fsrfg_proxy::wrap`)
/// is given our context, so that with Anti-Lag 2 on it tells the driver which
/// picture is generated, as the SDK's integration does. Without it Anti-Lag 2
/// with frame generation held 20-180 ms of a frame in reported lock-ups.
pub(crate) fn give_to_swap_chain(swap: &windows::Win32::Graphics::Dxgi::IDXGISwapChain4) {
    let data = FfxAntiLag2Data { context: std::ptr::from_ref(&FFX_CONTEXT).cast(), enabled: true };
    // SAFETY: plain data copied by the call; the context it points at is a static.
    let given = unsafe {
        swap.SetPrivateData(&IID_FFX_ANTILAG2_DATA, size_of::<FfxAntiLag2Data>() as u32, (&raw const data).cast())
    };
    let ok = given.is_ok();
    SWAP_CHAIN_SIGNALS.store(ok, Relaxed);
    tracing::info!(
        ok,
        "Anti-Lag 2: AMD's frame generation swap chain signals each picture's type (generated or the title's)"
    );
}

/// The SDK's `Initialize`: the driver's interface for the host device, in
/// the off state.
fn load() -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let host = crate::host::host().ok_or("no host device")?;
    if !host.is_amd() {
        return Err("the card is not an AMD Radeon".into());
    }
    let name: Vec<u16> = "amdxc64.dll\0".encode_utf16().collect();
    // SAFETY: a terminated name; the module is only looked up, not loaded.
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() {
        return Err("the driver's amdxc64.dll is not loaded".into());
    }
    // SAFETY: a loaded module and a terminated name.
    let create = unsafe { GetProcAddress(module, c"AmdExtD3DCreateInterface".as_ptr().cast()) }
        .ok_or("amdxc64.dll has no AmdExtD3DCreateInterface (driver too old)")?;
    // SAFETY: the export's signature in the SDK's header
    // (`PFNAmdExtD3DCreateInterface`, `__cdecl`).
    let create: unsafe extern "C" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
        unsafe { std::mem::transmute(create) };
    let mut iface: *mut c_void = std::ptr::null_mut();
    // SAFETY: the host device (an `IUnknown`), the interface's id and a
    // writable out-pointer.
    let hr = unsafe { create(host.device.as_raw(), &IID_ANTILAG_API, &mut iface) };
    if hr != 0 || iface.is_null() {
        return Err(format!(
            "the driver does not offer it (hr {hr:#x}; needs an RX 5000 or newer and Adrenalin 24.7.1 or newer)"
        ));
    }
    let api = Api {
        iface: iface as usize,
    };
    let mut state = StateV1 {
        size: size_of::<StateV1>() as u32,
        version: 1,
        mode: MODE_OFF,
        control: std::ptr::null(),
        control_length: 0,
        max_fps: 0,
    };
    let hr = api.update((&raw mut state).cast());
    if hr != 0 {
        // SAFETY: the interface just made, released once (the SDK's
        // `DeInitialize`).
        unsafe {
            let vtbl = *iface.cast::<*const Vtbl>();
            ((*vtbl).release)(iface);
        }
        return Err(format!("the driver refused its first state (hr {hr:#x})"));
    }
    tracing::debug!("Anti-Lag 2: the driver's interface is there (amdxc64.dll)");
    Ok(api)
}

/// The interface while the driver has the mode on.
fn active() -> Option<&'static Api> {
    if ACTIVE.load(Relaxed) {
        API.get()?.as_ref().ok()
    } else {
        None
    }
}

/// Since the last line: waits, their microseconds and the longest; ends of
/// frames and frame types signalled; calls the driver refused.
static WAITS: AtomicU64 = AtomicU64::new(0);
static WAITED_US: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
static ENDS: AtomicU64 = AtomicU64::new(0);
static TYPES: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

/// V2.1 `BOGDY_ANTILAG_WITH_FG`: whether Anti-Lag 2 stays on while frame
/// generation runs. Default `0` (paused: the mode is given as off while
/// generation runs, and on again once it stops); `1` the V2.0 way. Ported code: see
/// NOTICE.md. In reported
/// lock-ups Anti-Lag 2 with FSR frame generation held 20-180 ms of every
/// frame. (Since V1.4 our mode is never asked to be on, see [`changed`]: this
/// keeps the pair from coming back with it.)
fn with_fg() -> bool {
    static SWITCH: OnceLock<Option<bool>> = OnceLock::new();
    let switch = *SWITCH.get_or_init(|| {
        let text = bogdy_core::switches::var("BOGDY_ANTILAG_WITH_FG");
        let set = text.as_deref().map(|t| asked(Some(t)));
        tracing::info!(
            switch = ?set,
            "Anti-Lag 2 with frame generation (BOGDY_ANTILAG_WITH_FG; unset: on where AMD's swap chain signals the \
             frame types, else paused while frame generation runs; 0 = paused)"
        );
        set
    });
    with_fg_for(switch, SWAP_CHAIN_SIGNALS.load(Relaxed))
}

/// Morelarpvnz-AMD: the switch where it is set; unset, on only where AMD's swap
/// chain signals the frame types ([`give_to_swap_chain`]), the case the
/// SDK's integration covers.
const fn with_fg_for(switch: Option<bool>, signals: bool) -> bool {
    match switch {
        Some(on) => on,
        None => signals,
    }
}

/// Morelarpvnz-AMD: with frame generation and no frame limit of the user's, the
/// base cap (`crate::fgcap`) as the driver's limit, so its wait does the
/// holding and no second wait follows it.
fn with_base_cap(wanted: u64, fg: bool, cap: Option<u32>) -> u64 {
    if wanted >= NONE {
        return wanted;
    }
    match (unword(wanted), cap) {
        ((true, 0), Some(fps)) if fg => word(true, fps),
        _ => wanted,
    }
}

/// Whether frame generation runs (FSR's by hand, or XeSS's).
fn fg_running() -> bool {
    crate::dlssfg::generated_each() != 0 || crate::xefg::status().is_some()
}

/// The mode to give: `wanted`, or off (its frame limit kept) while frame
/// generation runs and `with_fg` is not set.
const fn paused_for_fg(wanted: u64, fg: bool, with_fg: bool) -> u64 {
    if wanted >= NONE {
        return wanted;
    }
    let (on, fps) = unword(wanted);
    if on && fg && !with_fg { word(false, fps) } else { wanted }
}

/// The title's update thread is about to run a game tick, which reads the
/// pads: the SDK's `Update` (a change of mode given first, then the wait).
pub fn tick_begin() {
    let wanted = wanted();
    // (only looked at with the mode asked on: off, the tick is as before)
    let wanted = if wanted < NONE && unword(wanted).0 {
        let fg = fg_running();
        with_base_cap(paused_for_fg(wanted, fg, with_fg()), fg, crate::fgcap::target_now())
    } else {
        wanted
    };
    if GIVEN.load(Relaxed) != wanted {
        give(wanted);
    }
    let Some(api) = active() else {
        // Morelarpvnz-AMD: with no driver wait here, the base cap under frame
        // generation (`crate::fgcap`; nothing without generation).
        crate::fgcap::tick();
        return;
    };
    let _zone = bogdy_tracy::zone!("Anti-Lag 2: the driver's wait before the game tick");
    let before = Instant::now();
    // Null: the latency-reducing wait (S_OK or S_FALSE).
    if api.update(std::ptr::null_mut()) < 0 {
        REFUSED.fetch_add(1, Relaxed);
    }
    let waited = before.elapsed().as_micros() as u64;
    WAITS.fetch_add(1, Relaxed);
    WAITED_US.fetch_add(waited, Relaxed);
    LONGEST_US.fetch_max(waited, Relaxed);
}

/// The title presents a frame whose work the queues have run: the SDK's
/// `MarkEndOfFrameRendering`, only while frame generation runs (the SDK
/// asks for it with frame generation; without it the driver is given the
/// plain `Update` sequence alone, as in AMD's non-frame-generation case).
pub(crate) fn frame_rendered() {
    let Some(api) = active() else { return };
    if crate::dlssfg::generated_each() == 0 && crate::xefg::status().is_none() {
        return;
    }
    if api.signal(SIGNAL_END_OF_FRAME) < 0 {
        REFUSED.fetch_add(1, Relaxed);
    }
    ENDS.fetch_add(1, Relaxed);
}

/// Frame generation presents a picture: the SDK's `SetFrameGenFrameType`,
/// `interpolated` for a generated one.
#[allow(dead_code)] // VIctory Bogdy: ported from V2.1, not wired on the upstream base yet
pub(crate) fn frame_type(interpolated: bool) {
    let Some(api) = active() else { return };
    let flags = SIGNAL_FRAME_TYPE | if interpolated { INTERPOLATED } else { 0 };
    if api.signal(flags) < 0 {
        REFUSED.fetch_add(1, Relaxed);
    }
    TYPES.fetch_add(1, Relaxed);
}

/// The log's line of what was counted since the last, while the mode is on.
pub(crate) fn line() {
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let waits = WAITS.swap(0, Relaxed);
    let waited = WAITED_US.swap(0, Relaxed);
    tracing::info!(
        "Anti-Lag 2 since the last line: {} waits before a game tick, {:.2} ms on average, the longest {:.1} ms; frame ends {} and frame generation types {} signalled; calls refused {}",
        waits,
        waited as f64 / 1e3 / waits.max(1) as f64,
        LONGEST_US.swap(0, Relaxed) as f64 / 1e3,
        ENDS.swap(0, Relaxed),
        TYPES.swap(0, Relaxed),
        REFUSED.swap(0, Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Morelarpvnz-AMD: unset, Anti-Lag 2 stays on with frame generation only where
    /// AMD's swap chain signals the frame types; the switch decides when set.
    #[test]
    fn with_fg_follows_the_swap_chain_unless_the_switch_says() {
        assert!(with_fg_for(None, true));
        assert!(!with_fg_for(None, false));
        assert!(!with_fg_for(Some(false), true));
        assert!(with_fg_for(Some(true), false));
    }

    /// Morelarpvnz-AMD: the base cap becomes the driver's limit only with the mode
    /// on, frame generation running and no limit of the user's.
    #[test]
    fn the_base_cap_is_the_drivers_limit_only_in_its_case() {
        assert_eq!(with_base_cap(word(true, 0), true, Some(80)), word(true, 80));
        assert_eq!(with_base_cap(word(true, 60), true, Some(80)), word(true, 60), "the user's limit wins");
        assert_eq!(with_base_cap(word(true, 0), false, Some(80)), word(true, 0), "no generation");
        assert_eq!(with_base_cap(word(false, 0), true, Some(80)), word(false, 0), "paused");
        assert_eq!(with_base_cap(word(true, 0), true, None), word(true, 0));
        assert_eq!(with_base_cap(NONE, true, Some(80)), NONE);
    }

    /// Morelarpvnz-AMD: the context's first word is all the swap chain reads.
    #[test]
    fn the_swap_chain_context_is_the_interface_word() {
        FFX_CONTEXT.store(0x1234, Relaxed);
        // SAFETY: a static's first word.
        assert_eq!(unsafe { *std::ptr::from_ref(&FFX_CONTEXT).cast::<usize>() }, 0x1234);
        FFX_CONTEXT.store(0, Relaxed);
    }

    #[test]
    fn should_ask_for_the_mode_only_when_the_switch_says_on() {
        for on in ["1", "on", " ON ", "true", "yes"] {
            assert!(asked(Some(on)), "{on:?}");
        }
        for off in ["0", "off", "", "2", "enabled"] {
            assert!(!asked(Some(off)), "{off:?}");
        }
        assert!(!asked(None));
    }

    #[test]
    fn should_read_the_frame_limit_as_zero_unless_a_number() {
        assert_eq!(max_fps(None), 0);
        assert_eq!(max_fps(Some("abc")), 0);
        assert_eq!(max_fps(Some(" 60 ")), 60);
        assert_eq!(max_fps(Some("-5")), 0);
        assert_eq!(max_fps(Some("99999")), 1000);
    }

    #[test]
    fn should_pause_the_mode_while_frame_generation_runs_unless_asked() {
        let on = word(true, 90);
        assert_eq!(paused_for_fg(on, true, false), word(false, 90));
        assert_eq!(paused_for_fg(on, true, true), on);
        assert_eq!(paused_for_fg(on, false, false), on);
        assert_eq!(paused_for_fg(word(false, 0), true, false), word(false, 0));
        assert_eq!(paused_for_fg(UNREAD, true, false), UNREAD);
    }

    #[test]
    fn should_keep_mode_and_limit_apart_in_one_word() {
        for (on, fps) in [(false, 0), (true, 0), (true, 60), (false, 1000)] {
            assert_eq!(unword(word(on, fps)), (on, fps));
        }
        assert_ne!(word(true, 0), word(false, 0));
        // Neither sentinel is a word the switches can make.
        assert!(word(true, 1000) < NONE && NONE < UNREAD);
    }

    #[test]
    fn should_match_the_sdk_header_layout_and_bit_field() {
        // `APIData_v1`: four u32, a pointer at 16, two u32.
        assert_eq!(std::mem::offset_of!(StateV1, max_fps), 28);
        // `APIData_v2`: flags at 8, the frame index aligned to 16, 19 more.
        assert_eq!(std::mem::offset_of!(SignalsV2, flags), 8);
        assert_eq!(std::mem::offset_of!(SignalsV2, reserved), 24);
        // unused0, unused1, signalFgFrameType, isInterpolatedFrame,
        // signalGetUserInputIdx, signalEndOfFrameIdx.
        assert_eq!(
            (SIGNAL_FRAME_TYPE, INTERPOLATED, SIGNAL_END_OF_FRAME),
            (4, 8, 32)
        );
        assert_eq!(
            format!("{IID_ANTILAG_API:?}").to_ascii_lowercase(),
            "44085fbe-e839-40c5-bf38-0ebc5ab4d0a6"
        );
    }

    #[test]
    fn should_do_nothing_while_off() {
        // No host device and nothing asked: no driver call, nothing active.
        frame_type(true);
        assert!(active().is_none());
        assert_eq!(TYPES.load(Relaxed), 0);
    }
}
