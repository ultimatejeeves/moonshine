//! The screen of the title's phone: the texture the title draws its phone's
//! pages into and then shows on the phone in the player's hand. A picture of
//! the layer's (`larp_hle::tube`, the browser's page) can take the pages'
//! place there, and is then shown by the title itself: on the phone's glass,
//! in the hand, lit, tilted and hidden as the phone is.
//!
//! - The screen is known by what it is ([`look_for`]: its size, a single
//!   8-bit colour target), each time the title sets it as a target
//!   ([`bound`]). While the title sets it, the phone is out ([`screen`]).
//! - While a picture is held on it ([`set`], until [`release`]), the title's
//!   own draws and clears into the texture are left out (`crate::draw`,
//!   `crate::list`), and each new picture goes into the texture's host copy
//!   ahead of a submission's lists, as a video's planes do
//!   (`Host::object_send`, [`take`]). The title's draws of the phone read it
//!   as they read their own pages.
//!
//! With nothing looked for, a target's setting reads one value here.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::overlay::Texel;
use crate::resource::HostTexture;

/// The screen as last seen: its host copy (held, so that no other texture
/// takes its address while it is known here) and what it is.
struct Screen {
    host: Arc<HostTexture>,
    width: u32,
    height: u32,
    texel: Texel,
}

/// A picture for the screen, and the screen (its host texture's address) it
/// was last sent to, and when ([`clock`]).
struct Picture {
    bgra: Vec<u8>,
    width: u32,
    height: u32,
    sent: usize,
    sent_at: u64,
}

/// A picture held is sent again this often: a list the title recorded
/// before the picture was held may draw the title's page over it after it
/// went up, and a picture that does not change would then never show.
const AGAIN_MS: u64 = 250;

/// The size looked for, width in the high half; 0: none.
static WANTED: AtomicU64 = AtomicU64::new(0);
/// The address of the host texture of [`SCREEN`]; 0: none known.
static KNOWN: AtomicUsize = AtomicUsize::new(0);
static SCREEN: Mutex<Option<Screen>> = Mutex::new(None);
/// When the title last set the screen as a target, in milliseconds on
/// [`clock`], plus one; 0: never.
static SEEN: AtomicU64 = AtomicU64::new(0);
static HELD: AtomicBool = AtomicBool::new(false);
static PICTURE: Mutex<Option<Picture>> = Mutex::new(None);
/// Pictures sent, and the title's draws and clears left out.
static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The title has stopped setting the screen for this long: the phone is away.
const AWAY_MS: u64 = 400;

fn clock() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64 + 1
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// How a texture of `format` holds an 8-bit colour, if it does.
fn texel(format: DXGI_FORMAT) -> Option<Texel> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => Texel::Rgba8,
        DXGI_FORMAT_B8G8R8A8_TYPELESS
        | DXGI_FORMAT_B8G8R8A8_UNORM
        | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
        | DXGI_FORMAT_B8G8R8X8_TYPELESS
        | DXGI_FORMAT_B8G8R8X8_UNORM
        | DXGI_FORMAT_B8G8R8X8_UNORM_SRGB => Texel::Bgra8,
        _ => return None,
    })
}

/// From now on a target of `width` x `height` texels of 8-bit colour is the
/// phone's screen; (0, 0): nothing is.
pub fn look_for(width: u32, height: u32) {
    WANTED.store(u64::from(width) << 32 | u64::from(height), Relaxed);
    if width == 0 {
        release();
        KNOWN.store(0, Relaxed);
        *lock(&SCREEN) = None;
    }
}

/// Whether a screen is looked for at all.
pub(crate) fn looked_for() -> bool {
    WANTED.load(Relaxed) != 0
}

/// The screen's size while the phone is out: the title set it as a target a
/// moment ago.
pub fn screen() -> Option<(u32, u32)> {
    let seen = SEEN.load(Relaxed);
    if seen == 0 || clock().saturating_sub(seen) > AWAY_MS {
        return None;
    }
    lock(&SCREEN).as_ref().map(|s| (s.width, s.height))
}

/// Holds `bgra` (rows of `width` BGRA texels, top first) on the screen from
/// the next submission on, in place of the title's pages and of the picture
/// before. False when it is not taken: no screen is known, or the picture
/// is not of its size.
pub fn set(bgra: &[u8], width: u32, height: u32) -> bool {
    if bgra.len() < width as usize * height as usize * 4 {
        return false;
    }
    if !lock(&SCREEN).as_ref().is_some_and(|s| (s.width, s.height) == (width, height)) {
        return false;
    }
    let mut picture = lock(&PICTURE);
    match picture.as_mut() {
        Some(p) => {
            p.bgra.clear();
            p.bgra.extend_from_slice(&bgra[..width as usize * height as usize * 4]);
            (p.width, p.height, p.sent) = (width, height, 0);
        }
        None => {
            *picture = Some(Picture { bgra: bgra[..width as usize * height as usize * 4].to_vec(), width, height, sent: 0, sent_at: 0 })
        }
    }
    HELD.store(true, Relaxed);
    true
}

/// The screen is the title's again: its pages show from its next draws on.
pub fn release() {
    if HELD.swap(false, Relaxed) {
        tracing::debug!(
            pictures = COUNTS[0].load(Relaxed),
            draws_left_out = COUNTS[1].load(Relaxed),
            clears_left_out = COUNTS[2].load(Relaxed),
            "phone: the screen is the title's again"
        );
    }
    *lock(&PICTURE) = None;
}

/// The title sets `texture`, the host copy of its texture `resource`, as
/// its first target: whether it is the phone's screen.
pub(crate) fn bound(resource: crate::object::This, texture: &ID3D12Resource) -> bool {
    let wanted = WANTED.load(Relaxed);
    if wanted == 0 {
        return false;
    }
    let address = texture.as_raw() as usize;
    if KNOWN.load(Relaxed) == address {
        SEEN.store(clock(), Relaxed);
        return true;
    }
    // SAFETY: a live resource.
    let d = unsafe { texture.GetDesc() };
    if d.Width << 32 | u64::from(d.Height) != wanted
        || d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || d.SampleDesc.Count != 1
        || d.DepthOrArraySize != 1
    {
        return false;
    }
    let Some(texel) = texel(d.Format) else { return false };
    let Some(host) = crate::resource::host_copy(resource) else { return false };
    if host.texture.as_raw() as usize != address {
        return false;
    }
    tracing::info!(
        width = d.Width,
        height = d.Height,
        format = d.Format.0,
        mips = d.MipLevels,
        "phone: the screen's texture is found"
    );
    *lock(&SCREEN) = Some(Screen { host, width: d.Width as u32, height: d.Height, texel });
    KNOWN.store(address, Relaxed);
    SEEN.store(clock(), Relaxed);
    true
}

/// Whether a picture is held on the screen: the title's draws into it are
/// left out (`what`: 1 a draw, 2 a clear, counted). The title is at the
/// screen either way: the phone is out.
pub(crate) fn held(what: usize) -> bool {
    SEEN.store(clock(), Relaxed);
    let held = HELD.load(Relaxed);
    if held {
        COUNTS[what].fetch_add(1, Relaxed);
    }
    held
}

/// Whether `texture` is the screen's host copy and a picture is held on it
/// (a clear of the title's, left out).
pub(crate) fn holds(texture: &ID3D12Resource) -> bool {
    HELD.load(Relaxed) && KNOWN.load(Relaxed) == texture.as_raw() as usize && held(2)
}

/// Ahead of a submission's lists: the upload of a picture the screen has
/// not been sent yet, if one is held.
///
/// Returns the screen's host copy, the upload buffer (the layer's to retire
/// once the copy has run) and the footprint of the picture's bytes in it.
pub(crate) fn take(
    host: &crate::host::Host,
) -> Option<(std::sync::Arc<crate::resource::HostTexture>, ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
    if !HELD.load(Relaxed) {
        return None;
    }
    let screen = lock(&SCREEN);
    let screen = screen.as_ref()?;
    let address = screen.host.texture.as_raw() as usize;
    let mut picture = lock(&PICTURE);
    let picture = picture.as_mut()?;
    let now = clock();
    if (picture.width, picture.height) != (screen.width, screen.height)
        || (picture.sent == address && now.saturating_sub(picture.sent_at) < AGAIN_MS)
    {
        return None;
    }
    // SAFETY: a live resource.
    let d = unsafe { screen.host.texture.GetDesc() };
    let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut total = 0u64;
    // SAFETY: plain query of the first subresource's layout.
    unsafe { host.device.GetCopyableFootprints(&d, 0, 1, 0, Some(&mut footprint), None, None, Some(&mut total)) };
    let pitch = footprint.Footprint.RowPitch as usize;
    if total == 0 || pitch < screen.width as usize * 4 {
        return None;
    }
    let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, total)?;
    // SAFETY: the buffer holds the footprint (`pitch` bytes a row, `height`
    // rows from its offset); the picture holds `width * height * 4` bytes.
    unsafe {
        crate::overlay::picture::encode(
            &picture.bgra,
            picture.width,
            picture.height,
            screen.texel,
            false,
            data.add(footprint.Offset as usize),
            pitch,
        );
    }
    (picture.sent, picture.sent_at) = (address, now);
    COUNTS[0].fetch_add(1, Relaxed);
    Some((screen.host.clone(), buffer, footprint))
}
