//! A moving picture drawn over the frame the layer presents, under its
//! panels: VODKA Tube's page (`larp_hle::tube`), on the phone's screen.
//!
//! Whoever has the pictures hands each one over as BGRA rows ([`set`]), on a
//! thread of its own: there it is written into an upload buffer as texels of
//! the back buffer's format (for an HDR10 output, BT.2020 in PQ at the
//! panels' paper white), and each present while it shows records one copy of
//! the newest into the back buffer, texel for texel: the picture is drawn
//! at its own size, so its maker sizes it for the output ([`output`]).
//! Nothing is drawn, and the present reads one flag, while none shows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::Texel;

/// What the presents draw into.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Output {
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    hdr: bool,
}

/// An upload buffer of the ring, mapped for good.
struct Buffer {
    resource: ID3D12Resource,
    data: *mut u8,
    bytes: u64,
}

// SAFETY: the mapping of an upload buffer is plain memory, valid from any
// thread for as long as the resource lives.
unsafe impl Send for Buffer {}

/// The newest picture, written and waiting to be copied.
struct Ready {
    buffer: ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    /// Its left and top in the output, as parts of the room left beside it.
    at: (f32, f32),
    output: Output,
}

/// Buffers a picture can be written into while lists still copy from the
/// ones before: a list has long run when its buffer comes round again.
const RING: usize = 6;

struct State {
    output: Option<Output>,
    ring: Vec<Buffer>,
    next: usize,
    ready: Option<Ready>,
}

static STATE: Mutex<State> = Mutex::new(State { output: None, ring: Vec::new(), next: 0, ready: None });
static SHOWN: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a picture is to be drawn.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// The size of what the presents draw into, once one has been seen while a
/// picture showed.
pub fn output() -> Option<(u32, u32)> {
    state().output.map(|o| (o.width, o.height))
}

/// Draws no picture from the next present on.
pub fn hide() {
    SHOWN.store(false, Ordering::Release);
    state().ready = None;
}

fn texel(format: DXGI_FORMAT) -> Option<Texel> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => Texel::Rgba8,
        DXGI_FORMAT_B8G8R8A8_UNORM => Texel::Bgra8,
        DXGI_FORMAT_R10G10B10A2_UNORM => Texel::Rgb10a2,
        DXGI_FORMAT_R16G16B16A16_FLOAT => Texel::Rgba16f,
        _ => return None,
    })
}

/// Shows `bgra` (rows of `width` BGRA texels, top first) from the next
/// present on, in place of the picture before, with its left and top edges
/// `at` those parts of the room the output leaves beside it (0 against the
/// left or top edge, 1 against the right or bottom). False when it could not
/// be taken: no present has been seen yet (the next call can), the picture
/// is larger than the output, or no buffer was to be had.
pub fn set(bgra: &[u8], width: u32, height: u32, at: (f32, f32)) -> bool {
    // From here on the presents look for a picture, and so tell the output.
    SHOWN.store(true, Ordering::Release);
    if width == 0 || height == 0 || bgra.len() < width as usize * height as usize * 4 {
        return false;
    }
    let Some(host) = crate::host::host() else { return false };
    // A buffer of the ring, taken under the lock and written outside it:
    // the present never waits for a picture being written.
    let (output, texel, to, resource, pitch) = {
        let mut state = state();
        let Some(output) = state.output else { return false };
        let Some(texel) = texel(output.format) else { return false };
        if width > output.width || height > output.height {
            return false;
        }
        let pitch = (u64::from(width) * texel.bytes() as u64).next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
        let bytes = pitch * u64::from(height);
        if state.ring.first().is_some_and(|b| b.bytes != bytes) {
            // Another size: buffers of the old one live on with the lists
            // that copy from them.
            state.ring.clear();
            state.next = 0;
        }
        if state.ring.len() < RING {
            let Some((resource, data)) = host.upload_buffer(crate::hostmem::Pool::Upload, bytes) else { return false };
            state.ring.push(Buffer { resource, data, bytes });
            state.next = state.ring.len() - 1;
        }
        let at = state.next;
        state.next = (at + 1) % RING;
        let buffer = &state.ring[at];
        (output, texel, buffer.data, buffer.resource.clone(), pitch as usize)
    };
    // SAFETY: the buffer holds `pitch * height` bytes, `pitch` at least a
    // row of `texel`s, and `bgra` at least `width * height * 4` (checked).
    unsafe { encode(bgra, width, height, texel, output.hdr, to, pitch) };
    let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        Offset: 0,
        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: output.format, Width: width, Height: height, Depth: 1, RowPitch: pitch as u32 },
    };
    state().ready = Some(Ready { buffer: resource, footprint, at, output });
    true
}

/// Records into `list` the copy of the picture into `back` (a copy
/// destination, `width` x `height` of `format`). Returns the buffer copied
/// from, which the caller keeps until the list has run.
pub(crate) fn record(
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    width: u32,
    height: u32,
) -> Option<ID3D12Resource> {
    let output = Output { width, height, format, hdr: format == DXGI_FORMAT_R10G10B10A2_UNORM && crate::hdr::hdr_active() };
    let mut state = state();
    if state.output != Some(output) {
        // Pictures written for another output are not for this one.
        state.output = Some(output);
        state.ready = None;
        return None;
    }
    let ready = state.ready.as_ref()?;
    let f = ready.footprint.Footprint;
    if ready.output != output || f.Width > width || f.Height > height {
        return None;
    }
    let place = |part: f32, room: u32| (part.clamp(0.0, 1.0) * room as f32).round() as u32;
    let (x, y) = (place(ready.at.0, width - f.Width), place(ready.at.1, height - f.Height));
    let from = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(&ready.buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: ready.footprint },
    };
    let to = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: as above.
        pResource: unsafe { std::mem::transmute_copy(back) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    // SAFETY: an open list; the back buffer is a copy destination and holds
    // the footprint at (x, y); the caller keeps the buffer until the list
    // has run.
    unsafe { list.CopyTextureRegion(&to, x, y, 0, &from, None) };
    Some(ready.buffer.clone())
}

/// For an HDR10 output: an 8-bit value made linear (gamma 2.2, as the
/// panels' colours are), and the PQ code of a linear value at the panels'
/// paper white, by its 16-bit rank.
struct Pq {
    linear: [f32; 256],
    code: Vec<u16>,
}

/// The table for `white` nits, made again when the HUD brightness changes.
fn pq(white: f32) -> Arc<Pq> {
    static PQ: Mutex<Option<(u32, Arc<Pq>)>> = Mutex::new(None);
    let mut kept = PQ.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((bits, table)) = kept.as_ref()
        && *bits == white.to_bits()
    {
        return table.clone();
    }
    let nits = f64::from(white);
    let table = Arc::new(Pq {
        linear: std::array::from_fn(|v| (v as f32 / 255.0).powf(2.2)),
        code: (0..=u16::MAX)
            .map(|i| (pq_encode(f64::from(i) / 65535.0 * nits) * 1023.0).round() as u16)
            .collect(),
    });
    *kept = Some((white.to_bits(), table.clone()));
    table
}

/// SMPTE ST 2084 inverse EOTF: nits (0 to 10000) to the 0 to 1 PQ signal.
fn pq_encode(nits: f64) -> f64 {
    const M1: f64 = 2610.0 / 16384.0;
    const M2: f64 = 2523.0 / 4096.0 * 128.0;
    const C1: f64 = 3424.0 / 4096.0;
    const C2: f64 = 2413.0 / 4096.0 * 32.0;
    const C3: f64 = 2392.0 / 4096.0 * 32.0;
    let y = if nits.is_finite() { nits.clamp(0.0, 10000.0) / 10000.0 } else { 0.0 };
    let p = y.powf(M1);
    ((C1 + C2 * p) / (1.0 + C3 * p)).powf(M2)
}

/// Linear BT.709 to linear BT.2020, as `crate::hdr` has it.
const P709_TO_P2020: [[f32; 3]; 3] =
    [[0.627_403_9, 0.329_283, 0.043_313_1], [0.069_097_3, 0.919_540_4, 0.011_362_3], [0.016_391_4, 0.088_013_3, 0.895_595_3]];

/// An 8-bit sRGB value as a linear half float.
fn halves() -> &'static [u16; 256] {
    static HALVES: OnceLock<[u16; 256]> = OnceLock::new();
    HALVES.get_or_init(|| {
        std::array::from_fn(|v| {
            let c = v as f32 / 255.0;
            super::half(if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) })
        })
    })
}

/// Writes BGRA rows into `to`, rows `pitch` bytes apart, as `texel`s
/// (display values, as the title's frame holds them; for `hdr`, BT.2020 in
/// PQ).
///
/// # Safety
/// `from` holds `width * height * 4` bytes; `to` is writable for
/// `pitch * height` bytes, `pitch` at least `width * texel.bytes()`.
pub(crate) unsafe fn encode(from: &[u8], width: u32, height: u32, texel: Texel, hdr: bool, to: *mut u8, pitch: usize) {
    let width = width as usize;
    let table = (hdr && texel == Texel::Rgb10a2).then(|| pq(crate::hdr::paper_white()));
    for y in 0..height as usize {
        let row = &from[y * width * 4..(y + 1) * width * 4];
        // SAFETY: inside the caller's rows.
        let out = unsafe { to.add(y * pitch) };
        match (texel, table.as_deref()) {
            // SAFETY (each arm): `x` is below the width, so the write lies
            // in this row.
            (Texel::Bgra8, _) => unsafe {
                std::ptr::copy_nonoverlapping(row.as_ptr(), out, width * 4);
            },
            (Texel::Rgba8, _) => {
                for (x, p) in row.chunks_exact(4).enumerate() {
                    unsafe { out.add(4 * x).cast::<[u8; 4]>().write_unaligned([p[2], p[1], p[0], 255]) };
                }
            }
            (Texel::Rgb10a2, Some(pq)) => {
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let lin = [pq.linear[p[2] as usize], pq.linear[p[1] as usize], pq.linear[p[0] as usize]];
                    let code = |m: &[f32; 3]| {
                        let l = m[0] * lin[0] + m[1] * lin[1] + m[2] * lin[2];
                        u32::from(pq.code[(l * 65535.0) as usize & 0xFFFF])
                    };
                    let v = code(&P709_TO_P2020[0]) | code(&P709_TO_P2020[1]) << 10 | code(&P709_TO_P2020[2]) << 20 | 3 << 30;
                    unsafe { out.add(4 * x).cast::<u32>().write_unaligned(v) };
                }
            }
            (Texel::Rgb10a2, None) => {
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let ten = |v: u8| u32::from(v) * 1023 / 255;
                    unsafe { out.add(4 * x).cast::<u32>().write_unaligned(ten(p[2]) | ten(p[1]) << 10 | ten(p[0]) << 20 | 3 << 30) };
                }
            }
            (Texel::Rgba16f, _) => {
                let h = halves();
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let v = [h[p[2] as usize], h[p[1] as usize], h[p[0] as usize], 0x3C00];
                    unsafe { out.add(8 * x).cast::<[u16; 4]>().write_unaligned(v) };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_bit_texels_keep_the_colours_and_swap_as_asked() {
        let from = [10u8, 20, 30, 0, 40, 50, 60, 255];
        let mut bgra = [0u8; 8];
        let mut rgba = [0u8; 8];
        unsafe {
            encode(&from, 2, 1, Texel::Bgra8, false, bgra.as_mut_ptr(), 8);
            encode(&from, 2, 1, Texel::Rgba8, false, rgba.as_mut_ptr(), 8);
        }
        assert_eq!(bgra, from);
        assert_eq!(rgba, [30, 20, 10, 255, 60, 50, 40, 255]);
    }

    #[test]
    fn ten_bit_texels_span_the_range() {
        let from = [0u8, 0, 0, 255, 255, 255, 255, 255];
        let mut out = [0u32; 2];
        unsafe { encode(&from, 2, 1, Texel::Rgb10a2, false, out.as_mut_ptr().cast(), 8) };
        assert_eq!(out, [3 << 30, 0xFFFF_FFFF]);
    }

    #[test]
    fn the_hdr_table_follows_the_hud_brightness() {
        let top = |white| *pq(white).code.last().unwrap();
        let (low, high) = (top(80.0), top(500.0));
        assert!(low < high, "{low} {high}");
        assert_eq!(top(80.0), low);
    }

    #[test]
    fn half_float_white_is_one() {
        let from = [255u8, 255, 255, 255];
        let mut out = [0u16; 4];
        unsafe { encode(&from, 1, 1, Texel::Rgba16f, false, out.as_mut_ptr().cast(), 8) };
        assert_eq!(out, [0x3C00; 4]);
    }
}
