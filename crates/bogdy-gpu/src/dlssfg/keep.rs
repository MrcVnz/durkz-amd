//! `BOGDY_FG_KEEP=<n>` (off): what the frames of ours past 2x were made from, and what came out, kept on
//! disk as the title runs: `n` times, a frame of it while the camera goes fast, at least
//! [`APART`] from each other, into `%LOCALAPPDATA%\MorelarpvnzAMD\fg-frames`. For looking at faults of generated
//! pictures that no picture of the screen shows. Nothing is kept once the folder holds `n`.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::{Host, transition};

const APART: Duration = Duration::from_secs(2);
/// Frames in a row, each into a buffer of its own.
const RUN: usize = 1;
/// Written this much at a time with a rest between: at once, it held the title up.
const PIECE: usize = 1 << 20;
const REST: Duration = Duration::from_millis(25);
/// The start of a run is loading and menus.
const START: Duration = Duration::from_secs(20);

/// A texture to keep, its name and the state it is in.
pub(super) type Kept<'a> = (&'a str, &'a ID3D12Resource, D3D12_RESOURCE_STATES);

enum State {
    /// Until [`START`] has passed.
    New(Option<Instant>),
    /// The buffers are being made or written to disk.
    Busy,
    Ready { buffers: Vec<ID3D12Resource>, since: Instant, taken: Vec<Taken> },
    Off,
}

struct Taken {
    buffer: ID3D12Resource,
    bytes: u64,
    text: String,
    fence: ID3D12Fence,
    value: u64,
}

// SAFETY: free-threaded host objects and plain values.
unsafe impl Send for State {}
// SAFETY: as above.
unsafe impl Send for Taken {}

static STATE: Mutex<State> = Mutex::new(State::New(None));

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("MorelarpvnzAMD").join("fg-frames"))
}

fn asked() -> usize {
    bogdy_core::switches::var("BOGDY_FG_KEEP").and_then(|v| v.trim().parse().ok()).unwrap_or(0).min(20)
}

fn runs_there() -> usize {
    let files = folder().and_then(|f| std::fs::read_dir(f).ok());
    files.map_or(0, |f| f.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "txt")).count() / RUN)
}

/// A frame recorded into one of the buffers, until its list is sent ([`Recorded::sent`]).
pub(super) struct Recorded(Taken);

/// Records the copies of `textures` on `list`, if this frame is one to keep (`moving`: the camera does);
/// `text` says what else belongs to it.
pub(super) fn record(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    textures: &[Kept],
    moving: bool,
    text: &str,
    fence: &ID3D12Fence,
    value: u64,
) -> Option<Recorded> {
    let mut state = super::held(&STATE);
    match &mut *state {
        State::New(None) => *state = if asked() == 0 { State::Off } else { State::New(Some(Instant::now())) },
        State::New(Some(began)) if began.elapsed() > START => {
            let bytes = footprints(host, textures).1;
            *state = State::Busy;
            let device = host.device.clone();
            let _ = std::thread::Builder::new().name("bogdy-fg-keep".into()).spawn(move || prepare(&device, bytes));
        }
        State::Ready { buffers, since, taken } => {
            if taken.is_empty() && (!moving || since.elapsed() < APART) {
                return None;
            }
            let (places, bytes) = footprints(host, textures);
            let buffer = buffers.last()?.clone();
            // SAFETY: a live buffer.
            if unsafe { buffer.GetDesc() }.Width < bytes {
                *state = State::Off;
                return None;
            }
            buffers.pop();
            let mut lines = format!("{text}\n");
            for ((name, texture, rest), place) in textures.iter().zip(&places) {
                let f = &place.Footprint;
                let _ = writeln!(lines, "{name} {} {} {} {} {}", place.Offset, f.Width, f.Height, f.RowPitch, f.Format.0);
                // SAFETY: an open list; a texture in the state named, a buffer the card only writes here.
                unsafe {
                    let copied = rest.0 & D3D12_RESOURCE_STATE_COPY_SOURCE.0 != 0;
                    if !copied {
                        list.ResourceBarrier(&[transition(texture, *rest, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                    }
                    let to = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(&buffer),
                        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *place },
                    };
                    let from = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(*texture),
                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                    };
                    list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                    if !copied {
                        list.ResourceBarrier(&[transition(texture, D3D12_RESOURCE_STATE_COPY_SOURCE, *rest)]);
                    }
                }
            }
            return Some(Recorded(Taken { buffer, bytes, text: lines, fence: fence.clone(), value }));
        }
        _ => {}
    }
    None
}

impl Recorded {
    /// Its list was sent; behind the last of a run the writer starts.
    pub(super) fn sent(self) {
        let mut state = super::held(&STATE);
        let State::Ready { taken, .. } = &mut *state else { return };
        taken.push(self.0);
        if taken.len() == RUN {
            let taken = std::mem::take(taken);
            *state = State::Busy;
            let _ = std::thread::Builder::new().name("bogdy-fg-keep".into()).spawn(move || write(taken));
        }
    }
}

fn footprints(host: &Host, textures: &[Kept]) -> (Vec<D3D12_PLACED_SUBRESOURCE_FOOTPRINT>, u64) {
    let mut at = 0u64;
    let places = textures
        .iter()
        .map(|(_, texture, _)| {
            let (mut place, mut bytes) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0u64);
            // SAFETY: a live texture; plain queries.
            unsafe {
                let desc = texture.GetDesc();
                host.device.GetCopyableFootprints(&desc, 0, 1, at, Some(&mut place), None, None, Some(&mut bytes));
            }
            at = (at + bytes).next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT));
            place
        })
        .collect();
    (places, at)
}

fn prepare(device: &ID3D12Device, bytes: u64) {
    let there = runs_there();
    if there >= asked() || folder().is_none_or(|f| std::fs::create_dir_all(f).is_err()) {
        tracing::info!(there, "frame generation: no frames kept, the folder has them (BOGDY_FG_KEEP)");
        *super::held(&STATE) = State::Off;
        return;
    }
    let made = (0..RUN)
        .map(|_| {
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain object creation.
            unsafe {
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made)
            }
            .ok()?;
            made
        })
        .collect::<Option<Vec<_>>>();
    *super::held(&STATE) = match made {
        Some(buffers) => State::Ready { buffers, since: Instant::now(), taken: Vec::new() },
        None => State::Off,
    };
}

fn write_slowly(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::File::create(path)?;
    for piece in bytes.chunks(PIECE) {
        file.write_all(piece)?;
        std::thread::sleep(REST);
    }
    Ok(())
}

fn write(taken: Vec<Taken>) {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // SAFETY: this thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    let name = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut written = true;
    for (k, t) in taken.iter().enumerate() {
        let until = Instant::now() + Duration::from_secs(5);
        // SAFETY: the fence of the list that wrote the buffer.
        while unsafe { t.fence.GetCompletedValue() } < t.value {
            if Instant::now() > until {
                *super::held(&STATE) = State::Off;
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let Some(folder) = folder() else { return };
        // SAFETY: a readback buffer of at least `bytes`, which the card has written.
        written &= unsafe {
            let mut data = std::ptr::null_mut();
            t.buffer.Map(0, None, Some(&mut data)).is_ok() && {
                let bytes = std::slice::from_raw_parts(data.cast::<u8>(), t.bytes as usize);
                let done = write_slowly(&folder.join(format!("{name}-{k}.bin")), bytes).is_ok()
                    && std::fs::write(folder.join(format!("{name}-{k}.txt")), &t.text).is_ok();
                t.buffer.Unmap(0, None);
                done
            }
        };
    }
    let there = runs_there();
    tracing::info!(written, there, "frame generation: a frame and what it was made from kept (BOGDY_FG_KEEP)");
    *super::held(&STATE) = if written && there < asked() {
        State::Ready { buffers: taken.into_iter().map(|t| t.buffer).collect(), since: Instant::now(), taken: Vec::new() }
    } else {
        State::Off
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    #[test]
    #[ignore = "requires a D3D12 adapter"]
    fn should_keep_a_frame_with_what_it_was_made_from() {
        let host = crate::host::host().expect("a D3D12 device");
        let there = std::env::temp_dir().join(format!("bogdy-fg-keep-{}", std::process::id()));
        // SAFETY: the only test of this run.
        unsafe {
            std::env::set_var("LOCALAPPDATA", &there);
            std::env::set_var("BOGDY_FG_KEEP", "1");
        }
        let make = |format, flags, rest| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: 300, Height: 200, DepthOrArraySize: 1, MipLevels: 1,
                Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Flags: flags, ..Default::default()
            };
            super::super::texture(&desc, rest).unwrap()
        };
        let picture = make(DXGI_FORMAT_R10G10B10A2_UNORM, D3D12_RESOURCE_FLAG_NONE, super::super::PICTURE_REST);
        let depth = make(DXGI_FORMAT_R32G8X24_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, super::super::INPUT_REST);
        let all = [("newer", &picture, super::super::PICTURE_REST), ("depth", &depth, super::super::INPUT_REST)];
        // SAFETY: plain object creation.
        let fence: ID3D12Fence = unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        prepare(&host.device, footprints(host, &all).1);
        if let State::Ready { since, .. } = &mut *super::super::held(&STATE) {
            *since = Instant::now().checked_sub(APART).unwrap();
        }
        let mut lists = Vec::new();
        for value in 1..=RUN as u64 {
            let mut kept = None;
            let own = super::super::record_own(&mut lists, 0, host, |list| {
                kept = record(host, list, &all, value == 1, "text", &fence, value);
            })
            .unwrap();
            own.sent = u64::MAX;
            host.run_own(&own.list, &fence, value).unwrap();
            kept.expect("a frame to keep").sent();
        }
        let until = Instant::now() + Duration::from_secs(5);
        while !matches!(*super::super::held(&STATE), State::Off) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(runs_there(), 1);
        let sizes: Vec<u64> = std::fs::read_dir(folder().unwrap()).unwrap().flatten().map(|e| e.metadata().unwrap().len()).collect();
        assert!(sizes.len() == 2 * RUN && sizes.iter().filter(|&&n| n >= 300 * 200 * 8).count() == RUN, "{sizes:?}");
        // SAFETY: a plain query.
        unsafe { host.device.GetDeviceRemovedReason() }.unwrap();
        std::fs::remove_dir_all(there).unwrap();
    }
}
