//! The colour of a presented frame without the title's interface, for
//! FSR frame generation's UI exclusion (its `hudless` input), on AMD cards
//! with `BOGDY_FSR_HUDLESS=1` only: where the interface is drawn into the
//! texture the title presents by one triangle of the interface composite,
//! the texture as it is before that draw is copied into one of our
//! textures in front of it, and the present after the list's submission
//! hands the copy to FSR's generation, so the interface is not moved with
//! the scene (ghosting of the interface in generated frames).
//!
//! A copy is recorded by [`before_target_draw`], called from
//! `crate::draw` before a draw into a single colour target with no
//! depth, while it is wanted ([`wanted`]): the target is one the title
//! presents ([`SHOWN`]) and the draw is the title's interface composite
//! ([`INTERFACE_COMPOSITE`]; `triangle`: one triangle, one instance). One
//! copy a list ([`crate::host::HostList::hudless`]); a list that recorded
//! one has it taken at its submission ([`submitted`], from `crate::host`),
//! and the present of its target ([`presented`], from `crate::dlssfg`)
//! takes the first copy submitted for it since the target's last present.
//! DLSS (Streamline) is not touched: it keeps its own colour.
//!
//! Morelarpvnz-AMD: where the composite draws into a texture of the title's own
//! that a last pass (a dither) then puts into the presented one, no draw
//! into the presented texture is the composite and nothing was copied: the
//! HUD and subtitles were generated with the scene and shook. There the
//! title's texture is copied in front of the composite and the present
//! composes the colour from it ([`Pre`], [`combine`]).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST,
    ID3D12Resource,
};
use windows::core::Interface;

use crate::host::HostList;
use crate::object::This;
use crate::pipeline::host::HostPipeline;

/// The title's interface composite where the interface is no plane of the
/// present: one triangle that blends the interface target over the
/// frame's colour, the frame's last draw into the texture it presents.
/// The hashes are the shaders' content hashes (`pipeline.rs` `Shader::hash`,
/// blake3's first 16 hex digits).
pub(crate) const INTERFACE_COMPOSITE: [&str; 2] = ["0602c2384acbb3b2", "a78d088fa55aa495"];

/// Whether draws are looked at for the colour without the interface: FSR
/// frame generation is on (`crate::dlssfg`) with [`fsr_hudless`].
#[inline]
pub(crate) fn wanted() -> bool {
    fsr_hudless()
        && crate::dlssfg::generated_each() != 0
        && crate::dlssfg::running() == Some(crate::dlssfg::Generator::Fsr)
}

/// `BOGDY_FSR_HUDLESS=1` (off by default, as in V2.1; AMD cards with FSR
/// frame generation only): the colour without the interface is captured
/// for FSR, in a ring of 6 textures; a copy FSR reads stays leased until
/// the present's list has run ([`hold`]), and a copy of a list reset
/// unsubmitted is let go ([`cancel`]). Off, with DLSS, or on another
/// vendor's card: nothing is captured, as before.
pub(crate) fn fsr_hudless() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = parse_switch(bogdy_core::switches::var("BOGDY_FSR_HUDLESS").as_deref()) == Some(true);
        let amd = crate::vendor::card_vendor() == Some(crate::vendor::AMD);
        let on = asked && amd;
        tracing::info!(on, asked, amd, "frame generation: colour without the interface for FSR, leased ring (BOGDY_FSR_HUDLESS)");
        on
    })
}

/// The number of ring textures.
fn ring_len() -> usize {
    6
}

/// V2.8 (`BOGDY_FG_POOL_TRIM=1`): the ring starts with this many textures
/// and grows by one, up to [`ring_len`], only when every texture is in use;
/// it is let go whole after [`RING_IDLE_MS`] without being wanted.
const RING_START: usize = 2;
const RING_IDLE_MS: u64 = 10_000;

fn ring_trim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        bogdy_core::switches::var("BOGDY_FG_POOL_TRIM").is_some_and(|v| matches!(v.trim(), "1" | "on" | "true" | "yes"))
    })
}

/// The ring's size to make: all of it, or the start with the trim.
fn ring_first(trim: bool) -> usize {
    if trim { RING_START.min(ring_len()) } else { ring_len() }
}
/// Ring textures FSR's generation still reads (their addresses), with the lease that keeps
/// them from being written over ([`hold`]; `BOGDY_FSR_HUDLESS`).
static HUD_HELD: Mutex<Vec<(usize, Weak<()>)>> = Mutex::new(Vec::new());

/// `BOGDY_FSR_HUDLESS`: a lease on `texture`, a copy handed to FSR's generation,
/// kept with what the present's list names until it has run; while it lives the ring does not
/// write over the texture. None (no lease, as before) with the switch off or another generator.
pub(crate) fn hold(texture: &ID3D12Resource) -> Option<Arc<()>> {
    if !fsr_hudless() || crate::dlssfg::running() != Some(crate::dlssfg::Generator::Fsr) {
        return None;
    }
    let lease = Arc::new(());
    let mut held = lock(&HUD_HELD);
    held.retain(|(_, l)| l.strong_count() > 0);
    held.push((texture.as_raw() as usize, Arc::downgrade(&lease)));
    Some(lease)
}

/// `BOGDY_FSR_HUDLESS`: the pending copy `id` of a list reset without being
/// submitted is let go, so its ring texture is free at once.
pub(crate) fn cancel(id: u64) {
    if id == 0 {
        return;
    }
    let mut pending = lock(&HUD_PENDING);
    if let Some(i) = pending.iter().position(|c| c.id == id) {
        pending.swap_remove(i);
    }
}

/// A switch's value: off, on, or not said.
fn parse_switch(value: Option<&str>) -> Option<bool> {
    match value?.trim() {
        "0" | "off" | "false" | "no" => Some(false),
        "1" | "on" | "true" | "yes" => Some(true),
        _ => None,
    }
}


/// The host textures of the last presents (their addresses): the textures
/// the title presents (it has two, in turn).
static SHOWN: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static SHOWN_NEXT: AtomicU32 = AtomicU32::new(0);

/// Morelarpvnz-AMD: the description of the last presented texture: where the
/// interface is composed into a texture of the title's own that a last
/// pass then puts into the presented one, the ring's textures are made like
/// this ([`before_composite_elsewhere`]).
static SHOWN_DESC: Mutex<Option<windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC>> = Mutex::new(None);

/// A copy of a presented texture taken in front of the interface composite.
struct Copied {
    id: u64,
    /// The host texture copied (its address).
    target: usize,
    texture: ID3D12Resource,
    /// Where the composite drew into a texture of the title's own, not the
    /// presented one: what the present composes the colour from ([`combine`]).
    pre: Option<Pre>,
}

/// Morelarpvnz-AMD: the colour without the interface where the title composes
/// the interface into a texture of its own (`source`) and a last pass
/// (a dither) puts that into the presented texture. `before` is `source`
/// copied in front of the composite; at the present, `source` (with the
/// interface) and the presented texture are copied into `scratch`, and the
/// colour without the interface is the presented one plus `before` minus
/// `source`: where no interface was drawn the two are the same bits and the
/// result is the presented picture exactly, the last pass's dither and all;
/// under the interface it is the scene with the same dither.
pub(crate) struct Pre {
    before: ID3D12Resource,
    source: Arc<crate::resource::HostTexture>,
    /// [`source`'s copy at the present, the presented texture's copy].
    scratch: [ID3D12Resource; 2],
}

/// What a present takes for FSR: the ring texture, and how it is to be
/// composed first if the copy was of a texture of the title's own.
pub(crate) struct Hudless {
    pub(crate) texture: ID3D12Resource,
    pub(crate) pre: Option<Pre>,
}

/// The copies recorded in lists not submitted yet, and those submitted and
/// not presented yet, in submission order.
static HUD_PENDING: Mutex<Vec<Copied>> = Mutex::new(Vec::new());
static HUD_SUBMITTED: Mutex<Vec<Copied>> = Mutex::new(Vec::new());
static HUD_NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// The textures the copies go to in turn (a present reads one while later
/// lists may already be recorded), with their size and format.
struct HudlessTextures {
    size: [u32; 2],
    format: i32,
    textures: Vec<ID3D12Resource>,
    /// The description they were made with (V2.8: the ring grows with it).
    desc: windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
    /// Morelarpvnz-AMD ([`Pre`]): beside each ring texture, the copy of the
    /// title's own texture in front of the composite, made when first
    /// wanted, like `before_desc`; and the two copies a present composes
    /// from (one pair: the presents' lists run in turn on one queue).
    before: Vec<Option<ID3D12Resource>>,
    before_desc: Option<windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC>,
    scratch: Option<[ID3D12Resource; 2]>,
}

/// A ring texture, and for a copy of a texture of the title's own
/// ([`Pre`]) its `before` and the scratch pair.
struct Slot {
    texture: ID3D12Resource,
    before: Option<(ID3D12Resource, [ID3D12Resource; 2])>,
}

static HUD_TEXTURES: Mutex<Option<HudlessTextures>> = Mutex::new(None);

// Since the last line about it (every ten seconds): copies recorded,
// presents tagged with one, presents with frame generation on that had
// none, composite draws, those after a copy in their list, draws of other
// pipelines into a presented texture, copies with no free texture.
static HUD_COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
const HUD_COPIES: usize = 0;
const HUD_TAGGED: usize = 1;
const HUD_MISSING: usize = 2;
const HUD_COMPOSITES: usize = 3;
const HUD_AGAIN: usize = 4;
const HUD_OTHERS: usize = 5;
const HUD_BUSY: usize = 6;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Before a draw of `pipeline` into `target` alone (no depth), with frame
/// generation: if `target` is a texture the title presents and the draw is
/// the title's interface composite ([`INTERFACE_COMPOSITE`]; `triangle`:
/// one triangle, one instance), the target as it is now, the frame
/// without the interface, is copied into a texture of ours, recorded into
/// `list` in front of the draw; the present after the list's submission
/// takes it as the colour without the interface. One copy a list. Other
/// pipelines that draw into a presented texture are named in the log once
/// each with their shader hashes: the interface is in the copy if one of
/// them draws it before the composite, and the hashes say whether the
/// composite's are [`INTERFACE_COMPOSITE`]'s.
pub(crate) fn before_target_draw(list: &HostList, target: This, pipeline: &HostPipeline, triangle: bool) {
    let Some(texture) = crate::resource::host_resource(target) else { return };
    let shown = texture.as_raw() as usize;
    let composite =
        triangle && INTERFACE_COMPOSITE.iter().all(|hash| pipeline.stages.iter().any(|s| s.shader.hash == *hash));
    if !SHOWN.iter().any(|s| s.load(Ordering::Relaxed) == shown) {
        if composite {
            SEEN_COMPOSITE.store(true, Ordering::Relaxed);
            before_composite_elsewhere(list, target, texture, pipeline);
        } else if triangle && !SEEN_COMPOSITE.load(Ordering::Relaxed) {
            name_blending_triangle(texture, pipeline);
        }
        return;
    }
    if !composite {
        HUD_COUNTS[HUD_OTHERS].fetch_add(1, Ordering::Relaxed);
        static SEEN: Mutex<Vec<usize>> = Mutex::new(Vec::new());
        let key = std::ptr::from_ref(pipeline) as usize;
        let mut seen = lock(&SEEN);
        if !seen.contains(&key) && seen.len() < 24 {
            seen.push(key);
            let hashes: Vec<&str> = pipeline.stages.iter().map(|s| s.shader.hash.as_str()).collect();
            tracing::info!(
                pipeline = %pipeline.name,
                state = %pipeline.state,
                triangle,
                hashes = ?hashes,
                after_the_copy_in_its_list = list.hudless() != 0,
                "frame generation: this pipeline draws into the texture the title presents (the scene's \
                 composite does; an interface drawn here before the interface composite would be in the \
                 colour without the interface)"
            );
        }
        return;
    }
    HUD_COUNTS[HUD_COMPOSITES].fetch_add(1, Ordering::Relaxed);
    if list.hudless() != 0 {
        HUD_COUNTS[HUD_AGAIN].fetch_add(1, Ordering::Relaxed);
        return;
    }
    let id = HUD_NEXT_ID.fetch_add(1, Ordering::Relaxed) + 1;
    // The target's host copy and the layout it is in at this point of the
    // list's recording: the copy's barriers bracket from and back to it.
    let Some(host_texture) = crate::resource::host_copy(target) else { return };
    let Some(layout) = list.layout_now(&host_texture) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "frame generation: the presented texture has more than one subresource; no colour without \
                 the interface is copied for it (said once)"
            );
        }
        return;
    };
    // SAFETY: a live texture.
    let desc = unsafe { texture.GetDesc() };
    let Some(Slot { texture: copy, .. }) = hudless_texture(&desc, None, id) else { return };
    // To a layout that holds the copy's read, the copy, back to the layout
    // the draw's own preparation finds it in.
    let [to, back] = crate::barriers::around(texture, crate::barriers::WHOLE, layout, crate::barriers::ACCESS_COPY_SOURCE);
    crate::barriers::record_textures(&list.list, std::slice::from_ref(&to));
    // SAFETY: an open list; the source is in a copy-source layout in it,
    // ours is a copy's destination; same size, one level, formats of one
    // family.
    unsafe { list.list.CopyResource(&copy, texture) };
    crate::barriers::record_textures(&list.list, std::slice::from_ref(&back));
    list.keep(&copy);
    // The host copy outlives the title's release of its resource until the
    // list has run.
    list.hold(Box::new(host_texture));
    let mut pending = lock(&HUD_PENDING);
    pending.retain(|c| id.saturating_sub(c.id) < 16);
    pending.push(Copied { id, target: shown, texture: copy, pre: None });
    drop(pending);
    list.mark_hudless(id);
    HUD_COUNTS[HUD_COPIES].fetch_add(1, Ordering::Relaxed);
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.swap(true, Ordering::Relaxed) {
        // SAFETY: a live texture.
        let desc = unsafe { texture.GetDesc() };
        tracing::info!(
            width = desc.Width,
            height = desc.Height,
            format = desc.Format.0,
            pipeline = %pipeline.name,
            state = %pipeline.state,
            "frame generation: the colour without the interface is copied in front of the title's \
             interface composite (first time)"
        );
    }
}

/// Whether the interface composite ([`INTERFACE_COMPOSITE`]) was seen
/// drawing anywhere.
static SEEN_COMPOSITE: AtomicBool = AtomicBool::new(false);

/// Morelarpvnz-AMD: until the interface composite is seen, the pipelines that
/// blend one triangle over a texture of the presented one's size are named
/// in the log, once each (16 at most): the composite is one of them if the
/// title's shaders for it changed.
fn name_blending_triangle(texture: &ID3D12Resource, pipeline: &HostPipeline) {
    static SEEN: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    const MOST: usize = 16;
    let key = std::ptr::from_ref(pipeline) as usize;
    let mut seen = lock(&SEEN);
    if seen.len() >= MOST || seen.contains(&key) {
        return;
    }
    let Some(shown_desc) = *lock(&SHOWN_DESC) else { return };
    // SAFETY: a live texture.
    let desc = unsafe { texture.GetDesc() };
    if (desc.Width, desc.Height) != (shown_desc.Width, shown_desc.Height) {
        return;
    }
    let state = pipeline.state.to_string();
    if !state.contains("blend true") {
        return;
    }
    seen.push(key);
    let hashes: Vec<&str> = pipeline.stages.iter().map(|s| s.shader.hash.as_str()).collect();
    tracing::info!(
        pipeline = %pipeline.name,
        hashes = ?hashes,
        format = desc.Format.0,
        state = %state,
        "frame generation: no interface composite seen yet; this pipeline blends one triangle over a texture \
         of the presented one's size"
    );
}

/// Morelarpvnz-AMD: the interface composite drawing into `texture`, a texture of
/// the title's own (not one it presents), as GTA VI does where a last pass
/// (its dither) puts that texture into the presented one: the texture as it
/// is now is copied beside a ring texture, and the present composes the
/// colour without the interface from it ([`Pre`], [`combine`]). Only for a
/// texture of the presented one's size (a composite into a smaller picture,
/// a phone's screen say, is no frame's). One copy a list, as above.
fn before_composite_elsewhere(list: &HostList, target: This, texture: &ID3D12Resource, pipeline: &HostPipeline) {
    HUD_COUNTS[HUD_COMPOSITES].fetch_add(1, Ordering::Relaxed);
    if list.hudless() != 0 {
        HUD_COUNTS[HUD_AGAIN].fetch_add(1, Ordering::Relaxed);
        return;
    }
    let Some(shown_desc) = *lock(&SHOWN_DESC) else { return };
    // SAFETY: a live texture.
    let desc = unsafe { texture.GetDesc() };
    if (desc.Width, desc.Height) != (shown_desc.Width, shown_desc.Height) {
        return;
    }
    let Some(host_texture) = crate::resource::host_copy(target) else { return };
    let Some(layout) = list.layout_now(&host_texture) else { return };
    let id = HUD_NEXT_ID.fetch_add(1, Ordering::Relaxed) + 1;
    let Some(Slot { texture: ring, before: Some((before, scratch)) }) = hudless_texture(&shown_desc, Some(&desc), id) else {
        return;
    };
    let [to, back] = crate::barriers::around(texture, crate::barriers::WHOLE, layout, crate::barriers::ACCESS_COPY_SOURCE);
    crate::barriers::record_textures(&list.list, std::slice::from_ref(&to));
    // SAFETY: an open list; the source is in a copy-source layout in it,
    // ours is a copy's destination; same size, one level, formats of one
    // family.
    unsafe { list.list.CopyResource(&before, texture) };
    crate::barriers::record_textures(&list.list, std::slice::from_ref(&back));
    list.keep(&before);
    list.hold(Box::new(Arc::clone(&host_texture)));
    let mut pending = lock(&HUD_PENDING);
    pending.retain(|c| id.saturating_sub(c.id) < 16);
    let target = texture.as_raw() as usize;
    pending.push(Copied { id, target, texture: ring, pre: Some(Pre { before, source: host_texture, scratch }) });
    drop(pending);
    list.mark_hudless(id);
    HUD_COUNTS[HUD_COPIES].fetch_add(1, Ordering::Relaxed);
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.swap(true, Ordering::Relaxed) {
        tracing::info!(
            width = desc.Width,
            height = desc.Height,
            format = desc.Format.0,
            presented_format = shown_desc.Format.0,
            pipeline = %pipeline.name,
            "frame generation: the title composes its interface into a texture of its own, then puts it into \
             the presented one; that texture is copied in front of the interface composite and the present \
             composes the colour without the interface from it (first time)"
        );
    }
}

/// One of the ring's textures the colour without the interface goes to
/// (the first of them, from `id` on, that no pending or submitted copy
/// still names), made like `desc` (the presented texture's) in the swap
/// chain's format; with `before` (Morelarpvnz-AMD, [`Pre`]: the description of
/// the title's texture the composite draws into), also the copy beside it
/// and the scratch pair. `None` if a texture is no plain 2D texture of a
/// format that is shown, or all are in use.
fn hudless_texture(
    desc: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
    before: Option<&windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC>,
    id: u64,
) -> Option<Slot> {
    let plain = |d: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC| {
        d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && d.DepthOrArraySize == 1 && d.MipLevels == 1 && d.SampleDesc.Count == 1
    };
    let format = crate::host::swap_format(desc.Format).filter(|_| plain(desc));
    let before_format = before.map(|b| crate::host::swap_format(b.Format).filter(|_| plain(b)));
    let (Some(format), None | Some(Some(_))) = (format, before_format) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            let d = before.unwrap_or(desc);
            tracing::warn!(
                format = d.Format.0,
                levels = d.MipLevels,
                samples = d.SampleDesc.Count,
                "frame generation: the presented texture cannot be copied for the colour without the \
                 interface; none is tagged (said once)"
            );
        }
        return None;
    };
    let size = [desc.Width as u32, desc.Height];
    let mut slot = lock(&HUD_TEXTURES);
    if slot.as_ref().is_none_or(|t| t.size != size || t.format != format.0) {
        let mut ours = *desc;
        ours.Format = format;
        // (A render target: the colour of a [`Pre`] is drawn into it.)
        ours.Flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
        ours.Alignment = 0;
        let textures = (0..ring_first(ring_trim()))
            .map(|_| crate::dlssfg::texture(&ours, D3D12_RESOURCE_STATE_COPY_DEST))
            .collect::<Option<Vec<_>>>()?;
        let before = vec![None; textures.len()];
        *slot = Some(HudlessTextures { size, format: format.0, textures, desc: ours, before, before_desc: None, scratch: None });
    }
    RING_WANTED_MS.store(crate::host::now_ms(), Ordering::Relaxed);
    let ring = slot.as_mut()?;
    let pick = {
        let textures = &ring.textures;
        // A texture a copy still to be presented names is not written over.
        let pending = lock(&HUD_PENDING);
        let submitted = lock(&HUD_SUBMITTED);
        // (nor one FSR's generation still reads, [`hold`].)
        let held = lock(&HUD_HELD);
        let busy = |t: &ID3D12Resource| {
            let at = t.as_raw() as usize;
            pending.iter().chain(submitted.iter()).any(|c| c.texture.as_raw() as usize == at)
                || held.iter().any(|(a, l)| *a == at && l.strong_count() > 0)
        };
        let count = textures.len();
        (0..count).map(|i| (id as usize + i) % count).find(|&pick| !busy(&textures[pick]))
    };
    let pick = match pick {
        Some(pick) => pick,
        // V2.8 (`BOGDY_FG_POOL_TRIM`): every texture is in use: one more, up to the ring's size.
        None if ring_trim() && ring.textures.len() < ring_len() => {
            let more = crate::dlssfg::texture(&ring.desc, D3D12_RESOURCE_STATE_COPY_DEST)?;
            ring.textures.push(more);
            ring.before.push(None);
            tracing::debug!(textures = ring.textures.len(), "frame generation: the colour-without-interface ring grows (BOGDY_FG_POOL_TRIM)");
            ring.textures.len() - 1
        }
        None => {
            HUD_COUNTS[HUD_BUSY].fetch_add(1, Ordering::Relaxed);
            return None;
        }
    };
    let texture = ring.textures[pick].clone();
    let (Some(before), Some(Some(before_format))) = (before, before_format) else {
        return Some(Slot { texture, before: None });
    };
    // The copies beside the ring, like the title's texture (in its shown
    // format, which a copy keeps the bits of), made anew if it changed.
    let mut theirs = *before;
    theirs.Format = before_format;
    theirs.Flags = D3D12_RESOURCE_FLAG_NONE;
    theirs.Alignment = 0;
    let same = |a: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC| {
        (a.Width, a.Height, a.Format) == (theirs.Width, theirs.Height, theirs.Format)
    };
    if !ring.before_desc.as_ref().is_some_and(same) {
        ring.before.iter_mut().for_each(|b| *b = None);
        ring.scratch = None;
        ring.before_desc = Some(theirs);
    }
    if ring.scratch.is_none() {
        let after = crate::dlssfg::texture(&theirs, D3D12_RESOURCE_STATE_COPY_DEST)?;
        let mut shown = ring.desc;
        shown.Flags = D3D12_RESOURCE_FLAG_NONE;
        let shown = crate::dlssfg::texture(&shown, D3D12_RESOURCE_STATE_COPY_DEST)?;
        ring.scratch = Some([after, shown]);
    }
    if ring.before[pick].is_none() {
        ring.before[pick] = Some(crate::dlssfg::texture(&theirs, D3D12_RESOURCE_STATE_COPY_DEST)?);
    }
    let pair = (ring.before[pick].clone()?, ring.scratch.clone()?);
    Some(Slot { texture, before: Some(pair) })
}

/// When a copy was last asked for (`crate::host::now_ms`).
static RING_WANTED_MS: AtomicU64 = AtomicU64::new(0);

/// V2.8 (`BOGDY_FG_POOL_TRIM`): the ring is let go once it has not been
/// wanted for [`RING_IDLE_MS`] and no copy still names one of its textures
/// (lists that recorded a copy keep their own reference until they have run).
fn trim_ring() {
    if !ring_trim() || wanted() {
        return;
    }
    if crate::host::now_ms().saturating_sub(RING_WANTED_MS.load(Ordering::Relaxed)) < RING_IDLE_MS {
        return;
    }
    let mut slot = lock(&HUD_TEXTURES);
    if slot.is_none() {
        return;
    }
    let idle = lock(&HUD_PENDING).is_empty()
        && lock(&HUD_SUBMITTED).is_empty()
        && lock(&HUD_HELD).iter().all(|(_, l)| l.strong_count() == 0);
    if idle {
        let gone = slot.take();
        drop(slot);
        tracing::debug!(
            textures = gone.map_or(0, |r| r.textures.len()),
            "frame generation: the colour-without-interface ring is let go (not wanted for 10 s, BOGDY_FG_POOL_TRIM)"
        );
    }
}

/// A host list that recorded copy `id` of the colour without the interface
/// is submitted (in submission order, before the present that follows it).
pub(crate) fn submitted(id: u64) {
    if id == 0 {
        return;
    }
    let copied = {
        let mut pending = lock(&HUD_PENDING);
        let at = pending.iter().position(|c| c.id == id);
        at.map(|i| pending.swap_remove(i))
    };
    if let Some(copied) = copied {
        let mut submitted = lock(&HUD_SUBMITTED);
        if submitted.len() >= 8 {
            submitted.remove(0);
        }
        submitted.push(copied);
    }
}

/// Prefer the first direct capture. Only the intermediate fallback uses the last composite.
fn capture_index(
    mut captures: impl DoubleEndedIterator<Item = (usize, bool)> + ExactSizeIterator + Clone,
    shown: usize,
) -> Option<usize> {
    captures.clone().position(|(target, pre)| !pre && target == shown)
        .or_else(|| captures.rposition(|(_, pre)| pre))
}

/// The scratch copy was allocated from the previous present's description.
fn compatible_copy(shown: &D3D12_RESOURCE_DESC, scratch: &D3D12_RESOURCE_DESC) -> bool {
    shown.Dimension == scratch.Dimension
        && shown.Width == scratch.Width
        && shown.Height == scratch.Height
        && shown.DepthOrArraySize == scratch.DepthOrArraySize
        && shown.MipLevels == scratch.MipLevels
        && shown.SampleDesc.Count == scratch.SampleDesc.Count
        && shown.SampleDesc.Quality == scratch.SampleDesc.Quality
        && crate::host::swap_format(shown.Format) == Some(scratch.Format)
}

/// At a present of host texture `shown`: it is one the title presents
/// ([`SHOWN`]), and the first copy of it submitted since its last present,
/// if any, is the frame's colour without the interface. Called for every
/// present, frame generation or not: a copy is never left for a later
/// frame's present to take.
pub(crate) fn presented(shown: &ID3D12Resource) -> Option<Hudless> {
    let shown_addr = shown.as_raw() as usize;
    if !SHOWN.iter().any(|s| s.load(Ordering::Relaxed) == shown_addr) {
        SHOWN[SHOWN_NEXT.fetch_add(1, Ordering::Relaxed) as usize % SHOWN.len()].store(shown_addr, Ordering::Relaxed);
    }
    let shown_desc = wanted().then(|| {
        // SAFETY: a live texture.
        let desc = unsafe { shown.GetDesc() };
        *lock(&SHOWN_DESC) = Some(desc);
        desc
    });
    let mut submitted = lock(&HUD_SUBMITTED);
    let index = capture_index(submitted.iter().map(|c| (c.target, c.pre.is_some())), shown_addr);
    let first = index.map(|i| submitted.remove(i));
    submitted.retain(|c| c.target != shown_addr && c.pre.is_none());
    // (Not held past here: the ten-second trim below takes it again.)
    drop(submitted);
    // Discard stale intermediate captures before scheduling any GPU work.
    let first = first.filter(|c| c.pre.as_ref().is_none_or(|pre| {
        // SAFETY: the capture owns its scratch textures.
        let scratch = unsafe { pre.scratch[1].GetDesc() };
        shown_desc.is_some_and(|desc| compatible_copy(&desc, &scratch))
    }));
    if first.is_some() {
        HUD_COUNTS[HUD_TAGGED].fetch_add(1, Ordering::Relaxed);
    } else if wanted() {
        HUD_COUNTS[HUD_MISSING].fetch_add(1, Ordering::Relaxed);
    }
    // Every ten seconds: where the copies stand.
    static REPORT: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut report = lock(&REPORT);
    let now = std::time::Instant::now();
    if report.is_none_or(|last| now.duration_since(last) >= std::time::Duration::from_secs(10)) {
        *report = Some(now);
        drop(report);
        trim_ring();
        let take = |n: usize| HUD_COUNTS[n].swap(0, Ordering::Relaxed);
        let counts = [HUD_COPIES, HUD_TAGGED, HUD_MISSING, HUD_COMPOSITES, HUD_AGAIN, HUD_OTHERS, HUD_BUSY].map(take);
        // (Morelarpvnz-AMD: in the log while FSR generates; it says whether the
        // HUD is kept out of the generated pictures.)
        if wanted() {
            let [copies, tagged, missing, composites, again, others, busy] = counts;
            tracing::info!(
                copies,
                tagged,
                missing,
                composites,
                again,
                others,
                busy,
                composed = COMBINED.swap(0, Ordering::Relaxed),
                "frame generation: hudless copies, last ten seconds"
            );
        }
    }
    first.map(|c| Hudless { texture: c.texture, pre: c.pre })
}

const DRAWS: u32 = 16;

/// Each draw owns three shader views and one render target until its fence completes.
/// The presenting lock serializes selection, recording and submission.
#[derive(Default)]
pub(crate) struct DescriptorSlots([u64; DRAWS as usize]);

impl DescriptorSlots {
    pub(crate) fn available(&self, completed: u64) -> Option<u32> {
        self.0.iter().position(|&sent| sent <= completed).map(|slot| slot as u32)
    }

    pub(crate) fn submitted(&mut self, slot: u32, sent: u64) {
        self.0[slot as usize] = sent;
    }
}

#[test]
fn descriptor_slots_wait_for_their_own_submission() {
    let mut slots = DescriptorSlots::default();
    for i in 0..DRAWS {
        let slot = slots.available(0).unwrap();
        assert_eq!(slot, i);
        slots.submitted(slot, 10 + u64::from(i) * 2);
    }
    assert_eq!(slots.available(9), None);
    assert_eq!(slots.available(10), Some(0));
    slots.submitted(0, 100);
    assert_eq!(slots.available(11), None);
    assert_eq!(slots.available(12), Some(1));
}

/// Colours without the interface composed at a present ([`combine`]).
static COMBINED: AtomicU64 = AtomicU64::new(0);

/// Morelarpvnz-AMD ([`Pre`]): records into `list`, a list of the layer's own run
/// at the present on the graphics queue, the colour without the interface
/// into `out` (the ring texture, at rest as a copy's destination, as it is
/// left): `shown` (the presented texture) plus the copy in front of the
/// composite minus the title's texture as it is now. False if nothing was
/// recorded (then `out` holds nothing of this frame's: not to be used).
pub(crate) fn combine(list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList, shown: &crate::resource::HostTexture, pre: &Pre, out: &ID3D12Resource, slot: u32) -> bool {
    use windows::Win32::Graphics::Direct3D12::*;
    let Some(host) = crate::host::host() else { return false };
    let Some(pass) = compose::pass(&host.device) else { return false };
    // SAFETY: live textures.
    let (out_desc, after_desc) = unsafe { (out.GetDesc(), pre.scratch[0].GetDesc()) };
    let Some(pipeline) = pass.pipeline(&host.device, out_desc.Format, false) else { return false };
    let [after, shown_copy] = &pre.scratch;
    let t = crate::host::transition;
    let (copy_dest, read, target) =
        (D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET);
    // SAFETY: an open list of ours; the title's textures bracketed from the
    // layouts their submitted lists left them in to a copy's read and back;
    // ours from and back to their rest as a copy's destination.
    unsafe {
        let (mut there, mut back) = crate::barriers::bracket(shown, crate::barriers::ACCESS_COPY_SOURCE);
        let (more, more_back) = crate::barriers::bracket(&pre.source, crate::barriers::ACCESS_COPY_SOURCE);
        there.extend(more);
        back.extend(more_back);
        crate::barriers::record_textures(list, &there);
        list.CopyResource(shown_copy, &shown.texture);
        list.CopyResource(after, &pre.source.texture);
        crate::barriers::record_textures(list, &back);
        list.ResourceBarrier(&[
            t(shown_copy, copy_dest, read),
            t(after, copy_dest, read),
            t(&pre.before, copy_dest, read),
            t(out, copy_dest, target),
        ]);
        let ok = pass.record(&host.device, list, slot, &pipeline, [shown_copy, &pre.before, after], [out_desc.Format, after_desc.Format], out, [out_desc.Width as u32, out_desc.Height]);
        list.ResourceBarrier(&[
            t(shown_copy, read, copy_dest),
            t(after, read, copy_dest),
            t(&pre.before, read, copy_dest),
            t(out, target, copy_dest),
        ]);
        if ok {
            COMBINED.fetch_add(1, Ordering::Relaxed);
        }
        ok
    }
}

/// Whether [`split`] can take the interface off pictures of `format`: display
/// values from 0 to 1, as its arithmetic and the draw of planes have them.
pub(crate) fn splits(format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT) -> bool {
    use windows::Win32::Graphics::Dxgi::Common::*;
    matches!(format, DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_R10G10B10A2_UNORM)
        && !crate::hdr::hdr_active()
        && crate::host::host()
            .and_then(|host| compose::pass(&host.device)?.pipeline(&host.device, SPLIT_FORMAT, true))
            .is_some()
}

/// Records into `list` the title's interface alone into `out` (a render
/// target of [`SPLIT_FORMAT`]), as a plane laid over the picture by its alpha:
/// what `shown` (the picture with the interface) has that `scene` (the copy in
/// front of the interface's composite, of the same size and `format`) has not.
/// Laid over `scene` it is `shown` again. Both are in a pixel shader's read
/// state. False if nothing was recorded.
pub(crate) fn split(
    list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    [shown, scene]: [&ID3D12Resource; 2],
    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT,
    out: &ID3D12Resource,
    slot: u32,
) -> bool {
    let Some(host) = crate::host::host() else { return false };
    let Some(pass) = compose::pass(&host.device) else { return false };
    let Some(pipeline) = pass.pipeline(&host.device, SPLIT_FORMAT, true) else { return false };
    // SAFETY: a live texture.
    let desc = unsafe { out.GetDesc() };
    // SAFETY: as the caller says.
    unsafe { pass.record(&host.device, list, slot, &pipeline, [shown, scene, scene], [format, format], out, [desc.Width as u32, desc.Height]) }
}

/// The plane [`split`] makes.
pub(crate) const SPLIT_FORMAT: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT =
    windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;

/// The pass of [`combine`]: one triangle over the target, each pixel the
/// presented one's plus the copy in front of the composite's minus the
/// title's texture's (`before - after` first: exactly 0 where they match).
mod compose {
    use super::DRAWS;
    use std::sync::{Mutex, OnceLock};

    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    const SOURCE: &str = r#"
Texture2D<float4> shown : register(t0);
Texture2D<float4> before : register(t1);
Texture2D<float4> after : register(t2);
float4 corner(uint i : SV_VertexID) : SV_Position {
    float2 uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    return float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}
float4 texel(float4 at : SV_Position) : SV_Target {
    int3 p = int3(int2(at.xy), 0);
    float4 s = shown.Load(p);
    return float4(s.rgb + (before.Load(p).rgb - after.Load(p).rgb), s.a);
}
// The interface (`split`). A pixel is `behind * (1 - a) + own`: the least `a` that can give it is known from the
// pixel alone. How much of what is behind really comes through is seen beside it: with none, the picture does not
// follow what is behind (the map), and the least would let the scene of another moment shine through it.
float least_of(float3 with, float3 behind) {
    const float3 d = with - behind, needs = d > 0.0 ? d / max(1.0 - behind, 0.001) : -d / max(behind, 0.001);
    return saturate(max(needs.r, max(needs.g, needs.b)));
}
float4 hud_alone(float4 at : SV_Position) : SV_Target {
    const int3 p = int3(int2(at.xy), 0);
    const float3 with = shown.Load(p).rgb, behind = before.Load(p).rgb, d = with - behind;
    [branch] if (all(abs(d) < 0.0005)) return 0.0;
    const float least = least_of(with, behind);
    [branch] if (least > 0.97) return float4(with, 1.0);
    uint2 size;
    shown.GetDimensions(size.x, size.y);
    float3 sum_with = 0.0, sum_behind = 0.0;
    float both = 0.0, own = 0.0, all_with = 0.0, n = 0.0;
    [loop] for (int y = -8; y <= 8; y += 2)
        [loop] for (int x = -8; x <= 8; x += 2) {
            const int3 q = int3(clamp(p.xy + int2(x, y), 0, int2(size) - 1), 0);
            const float3 a = shown.Load(q).rgb, b = before.Load(q).rgb;
            // (Not the words on a panel, whole whatever it lets through.)
            if (any(abs(a - b) >= 0.0005) && least_of(a, b) <= 0.97) {
                sum_with += a;
                sum_behind += b;
                both += dot(a, b);
                own += dot(b, b);
                all_with += dot(a, a);
                n += 1.0;
            }
        }
    own -= dot(sum_behind, sum_behind) / n;
    both -= dot(sum_with, sum_behind) / n;
    all_with -= dot(sum_with, sum_with) / n;
    // (Only where the two clearly go together: by chance alone some of it always seems to come through. Taken for whole,
    // a part keeps the title's own picture behind it, which is right but moves at the title's rate.)
    const float together = both > 0.0 ? both * both / max(own * all_with, 1e-9) : 0.0;
    const float through = saturate(both / max(own, 1e-9)) * smoothstep(0.5, 0.8, together);
    // Flat behind: nothing is seen of it. A strong part is taken for whole, a faint one for a tint over the scene.
    const float hides = own > n * 0.0004 ? 1.0 - through : lerp(least, 1.0, smoothstep(0.15, 0.4, least));
    const float alpha = max(least, hides);
    return float4(saturate(with - behind * (1.0 - alpha)), alpha);
}
"#;

    pub(super) struct Pass {
        views: ID3D12DescriptorHeap,
        /// (Kept: the views' targets live in it.)
        _targets: ID3D12DescriptorHeap,
        cpu: usize,
        gpu: u64,
        target_cpu: usize,
        step: u32,
        target_step: u32,
        root: ID3D12RootSignature,
        made: Mutex<Vec<((i32, bool), Option<ID3D12PipelineState>)>>,
    }

    // SAFETY: D3D12 objects are free-threaded.
    unsafe impl Send for Pass {}
    // SAFETY: as above.
    unsafe impl Sync for Pass {}

    pub(super) fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
        static PASS: OnceLock<Option<Pass>> = OnceLock::new();
        PASS.get_or_init(|| match Pass::new(device) {
            Ok(pass) => Some(pass),
            Err(e) => {
                tracing::warn!(error = %e, "frame generation: no pass to compose the colour without the interface; the HUD is generated with the scene");
                None
            }
        })
        .as_ref()
    }

    impl Pass {
        fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
            let range = D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 3,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: 0,
            };
            let param = D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            };
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: &param, ..Default::default() };
            // SAFETY: the description points at the live parameter and range;
            // the blob's bytes are used before it is dropped; plain creation.
            unsafe {
                let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
                D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
                let blob = blob.ok_or_else(windows::core::Error::empty)?;
                let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
                let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
                let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: DRAWS * 3,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })?;
                let targets: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: DRAWS,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                    NodeMask: 0,
                })?;
                Ok(Pass {
                    cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                    gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                    target_cpu: targets.GetCPUDescriptorHandleForHeapStart().ptr,
                    step: device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV),
                    target_step: device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV),
                    views,
                    _targets: targets,
                    root,
                    made: Mutex::default(),
                })
            }
        }

        /// The pipeline that draws into a target of `format`: the picture
        /// without the interface, or (`interface`) the interface alone.
        pub(super) fn pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT, interface: bool) -> Option<ID3D12PipelineState> {
            let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, pipeline)) = made.iter().find(|m| m.0 == (format.0, interface)) {
                return pipeline.clone();
            }
            let pipeline = match self.make(device, format, interface) {
                Ok(pipeline) => Some(pipeline),
                Err(e) => {
                    tracing::warn!(error = %e, format = format.0, "frame generation: no pipeline to compose the colour without the interface");
                    None
                }
            };
            made.push(((format.0, interface), pipeline.clone()));
            pipeline
        }

        fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT, interface: bool) -> windows::core::Result<ID3D12PipelineState> {
            use windows::core::s;
            let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
            let ps = crate::host::compile(SOURCE, if interface { s!("hud_alone") } else { s!("texel") }, s!("ps_5_1"))?;
            let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
            let mut blending = D3D12_BLEND_DESC::default();
            blending.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
            targets[0] = format;
            // SAFETY: the description points at live data through the call.
            unsafe {
                let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&self.root),
                    VS: code(&vs[..]),
                    PS: code(&ps[..]),
                    BlendState: blending,
                    SampleMask: u32::MAX,
                    RasterizerState: D3D12_RASTERIZER_DESC {
                        FillMode: D3D12_FILL_MODE_SOLID,
                        CullMode: D3D12_CULL_MODE_NONE,
                        DepthClipEnable: true.into(),
                        ..Default::default()
                    },
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: 1,
                    RTVFormats: targets,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                };
                device.CreateGraphicsPipelineState(&desc)
            }
        }

        /// Records the draw into `out` (a render target of `size`, of
        /// format `formats[0]`) reading `[shown, before, after]` (viewed in
        /// `formats[0]` and twice `formats[1]`, the formats they were made
        /// in). Sets the list's heap, root signature, pipeline, target,
        /// viewport, scissor and topology, and puts none of them back.
        ///
        /// # Safety
        /// `list` is open; the textures are live, the three in a pixel
        /// shader's read state and `out` a render target's.
        #[allow(clippy::too_many_arguments)]
        pub(super) unsafe fn record(
            &self,
            device: &ID3D12Device,
            list: &ID3D12GraphicsCommandList,
            slot: u32,
            pipeline: &ID3D12PipelineState,
            read: [&ID3D12Resource; 3],
            formats: [DXGI_FORMAT; 2],
            out: &ID3D12Resource,
            size: [u32; 2],
        ) -> bool {
            debug_assert!(slot < DRAWS);
            let first = slot * 3;
            let target = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.target_cpu + (slot * self.target_step) as usize };
            // SAFETY: as the caller says; slots of our heaps.
            unsafe {
                for (i, (texture, format)) in read.iter().zip([formats[0], formats[1], formats[1]]).enumerate() {
                    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                        Format: format,
                        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
                        },
                    };
                    let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu + ((first + i as u32) * self.step) as usize };
                    device.CreateShaderResourceView(*texture, Some(&view), at);
                }
                device.CreateRenderTargetView(out, None, target);
                list.SetDescriptorHeaps(&[Some(self.views.clone())]);
                list.SetGraphicsRootSignature(&self.root);
                list.SetPipelineState(pipeline);
                list.SetGraphicsRootDescriptorTable(0, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.gpu + u64::from(first * self.step) });
                list.OMSetRenderTargets(1, Some(&target), false, None);
                list.RSSetViewports(&[D3D12_VIEWPORT {
                    TopLeftX: 0.0,
                    TopLeftY: 0.0,
                    Width: size[0] as f32,
                    Height: size[1] as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                }]);
                list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: size[0] as i32, bottom: size[1] as i32 }]);
                list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
                list.DrawInstanced(3, 1, 0, 0);
            }
            true
        }
    }

    #[cfg(test)]
    #[test]
    fn the_compose_shader_compiles() {
        use windows::core::s;
        crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1")).expect("vertex shader compiles");
        for entry in [s!("texel"), s!("hud_alone")] {
            crate::host::compile(SOURCE, entry, s!("ps_5_1")).expect("pixel shader compiles");
        }
    }
}

#[cfg(test)]
#[test]
fn should_capture_nothing_when_the_fsr_switch_is_off() {
    // (The test process sets no BOGDY_FSR_HUDLESS and has no AMD card made.)
    assert!(!fsr_hudless());
    assert!(!wanted());
    assert_eq!(parse_switch(Some("1")), Some(true));
    assert_eq!(parse_switch(Some("off")), Some(false));
    assert_eq!(parse_switch(Some("x")), None);
    assert_eq!(ring_first(false), 6);
    assert_eq!(ring_first(true), RING_START);
}

#[test]
fn direct_capture_wins_and_intermediate_fallback_is_latest() {
    let captures = [(1, true), (2, false), (3, true), (2, false)];
    assert_eq!(capture_index(captures.into_iter(), 2), Some(1));
    assert_eq!(capture_index(captures.into_iter(), 4), Some(2));
    assert_eq!(capture_index([(1, false)].into_iter(), 4), None);
}

#[test]
fn stale_hud_copies_are_rejected_on_resize_or_format_change() {
    use windows::Win32::Graphics::Dxgi::Common::*;
    let mut shown = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 1920, Height: 1080, DepthOrArraySize: 1, MipLevels: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    };
    let scratch = shown;
    shown.Format = DXGI_FORMAT_R8G8B8A8_TYPELESS;
    assert!(compatible_copy(&shown, &scratch));
    shown.Width = 1280;
    assert!(!compatible_copy(&shown, &scratch));
    shown.Width = 1920;
    shown.Height = 720;
    assert!(!compatible_copy(&shown, &scratch));
    shown.Height = 1080;
    shown.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    assert!(!compatible_copy(&shown, &scratch));
}

/// Laid over the scene, the plane gives the picture back; over the scene of
/// another moment, nothing of it shines through what is opaque.
#[test]
#[ignore = "requires a D3D12 adapter"]
fn the_interface_comes_off_and_goes_back_on() {
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
    const W: usize = 512;
    const H: usize = 256;
    let scene = |x: usize, y: usize, shift: usize| {
        let v = ((x + shift) / 5 * 37 + y / 7 * 53) % 200;
        [30 + v as u8, 40 + (v * 2 / 3) as u8, 60 + (v / 2) as u8]
    };
    // A map (its own lines, opaque), a dark panel over the scene, white words, a faint tint.
    let over = |x: usize, y: usize| match (x, y) {
        (20..=119, 40..=199) => ([[70u8, 90, 60], [150, 140, 120], [40, 60, 90]][(x / 9 + y / 13) % 3], 1.0f32),
        (160..=259, 40..=199) if (y / 6) % 4 == 0 && x % 3 != 0 => ([255; 3], 1.0),
        (160..=259, 40..=199) => ([0; 3], 0.6),
        (300..=479, 40..=199) => ([200, 0, 0], 0.08),
        _ => ([0; 3], 0.0),
    };
    let mut with = Vec::new();
    let mut behind = Vec::new();
    for (x, y) in (0..H).flat_map(|y| (0..W).map(move |x| (x, y))) {
        let (own, a) = over(x, y);
        let s = scene(x, y, 0);
        behind.extend([s[0], s[1], s[2], 255]);
        with.extend((0..3).map(|c| (f32::from(s[c]) * (1.0 - a) + f32::from(own[c]) * a).round() as u8).chain([255]));
    }
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    assert!(splits(format));
    let size = [W as u32, H as u32];
    use crate::overlay::on_card;
    let (plane, _) = on_card(size, &[&with, &behind], format, SPLIT_FORMAT, &vec![0; W * H * 4], |list, read, out| {
        assert!(split(list, [&read[0], &read[1]], format, out, 0));
    });
    let (mut worst, mut shines) = (0.0f32, [0.0f32; 3]);
    for (i, p) in plane.chunks_exact(4).enumerate() {
        let (x, y) = (i % W, i / W);
        let through = 1.0 - f32::from(p[3]) / 255.0;
        let later = scene(x, y, 11);
        for c in 0..3 {
            let laid = |s: u8| f32::from(p[c]) + f32::from(s) * through;
            worst = worst.max((laid(behind[4 * i + c]) - f32::from(with[4 * i + c])).abs());
            let (own, a) = over(x, y);
            let truth = f32::from(later[c]) * (1.0 - a) + f32::from(own[c]) * a;
            let part = if x < 140 { 0 } else if x < 280 { 1 } else { 2 };
            shines[part] += (laid(later[c]) - truth).abs() / (100.0 * 160.0 * 3.0);
        }
    }
    println!("back on: {worst:.1} of 255 off at most; over a later scene, on average: map {:.2}, panel {:.2}, tint {:.2}", shines[0], shines[1], shines[2]);
    assert!(worst <= 1.6, "{worst}");
    // At 4K, the HUD on a tenth of it.
    let (w, h) = (3840usize, 2160usize);
    let behind: Vec<u8> = (0..w * h).flat_map(|i| [(i % 201) as u8, (i / w % 199) as u8, 90, 255]).collect();
    let mut with = behind.clone();
    for p in with.chunks_exact_mut(4).enumerate().filter(|(i, _)| i % w < 1200 && i / w < 700).map(|(_, p)| p) {
        (p[0], p[1], p[2]) = (p[0] / 2, p[1] / 2, 30);
    }
    let under = vec![0; w * h * 4];
    let times: Vec<f64> = (0..5)
        .map(|_| on_card([w as u32, h as u32], &[&with, &behind], format, SPLIT_FORMAT, &under, |list, read, out| {
            assert!(split(list, [&read[0], &read[1]], format, out, 0));
        }).1)
        .collect();
    println!("the card, at 4K: {times:.3?} ms");
    assert!(shines[0] < 2.5 && shines[1] < 6.0 && shines[2] < 2.5, "{shines:?}");
}
