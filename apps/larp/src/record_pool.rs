//! A bigger pool of the title's 48-byte draw records (`gpupool_record48`).
//!
//! The title sizes that pool once, at the frame heaps' setup
//! (`frameheap_init_q(config, a, b)`, `title+0xCC8170` on 1.0.2.1), from the
//! u32 at `config + 0x18`: 20,000 records on the console. Its allocation
//! (`gpupool_record48_rebuild_q`, `title+0x4F3FAD0`) pops a free list with
//! no check, so when the list runs empty it writes through a null record and
//! the game stops (0xC0000005 at `title+0x4F3FC13`, write to 0x10). Draw
//! distances above the console's (`lod_scale`, `draw_scale`) and dense parts
//! of the map get there; on the console they do not.
//!
//! Everything else follows the count: the setup adds `48 * count` to the
//! region it allocates and stores it (`title+0x77AE300`), and the pool's
//! builder (`title+0xCC0F80`) makes as many records from that size, linked
//! by 17-bit indices with `0x1FFFF` as the end, and refuses more than
//! `0x5FFFFF` bytes. So any count up to 131,071 is safe; the layer's mirror of
//! the regions (`heap_events`) reads their sizes from the title.
//!
//! `LARP_RECORD_POOL`: the count (default 100,000; `0` leaves the title's).

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const SCARLETT_BLAKE3: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `frameheap_init_q(config, a, b)`.
const INIT_RVA: usize = 0x00CC_8170;
/// `push r15; push r14; push r13` (6 bytes, no RIP-relative operand).
const INIT_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];
/// In `config`: the record count (u32).
const COUNT_AT: usize = 0x18;

/// What fits: the builder's limit is `0x5FFFFF` bytes and the free list's
/// end marker is index `0x1FFFF`.
const MOST: u32 = 0x5F_FFFF / 48;
const DEFAULT: u32 = 100_000;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static WANTED: AtomicU32 = AtomicU32::new(0);

/// The count asked for: `LARP_RECORD_POOL`, or the default; 0 is the title's own.
fn wanted() -> u32 {
    match std::env::var("LARP_RECORD_POOL") {
        Ok(v) => match v.trim().parse::<u32>() {
            Ok(n) => n.min(MOST),
            Err(_) => {
                tracing::warn!("record pool: LARP_RECORD_POOL={v:?} is not a number; using {DEFAULT}");
                DEFAULT
            }
        },
        Err(_) => DEFAULT,
    }
}

/// In place of `frameheap_init_q(config, a, b)`: the record count in the
/// config raised to the wanted one (never lowered), then the function.
extern "system" fn frame_heaps_init(config: usize, a: usize, b: u32) -> u64 {
    let want = WANTED.load(Ordering::Relaxed);
    if config != 0 && want != 0 {
        // SAFETY: the caller's config, a 32-byte struct on its stack that
        // this function only reads; +0x18 is its record count.
        unsafe {
            let at = (config + COUNT_AT) as *mut u32;
            let title = at.read_unaligned();
            if title < want {
                at.write_unaligned(want);
                tracing::info!("record pool: {title} draw records raised to {want}");
            } else {
                tracing::info!("record pool: the title asks for {title} draw records; left as is");
            }
        }
    }
    // SAFETY: the function as it was, with its own arguments.
    let original: extern "system" fn(usize, usize, u32) -> u64 = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    original(config, a, b)
}

/// Detours the frame heaps' setup in the image at `base` when it is the
/// build we know. Call before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    let want = wanted();
    if want == 0 {
        tracing::info!("record pool: LARP_RECORD_POOL=0, the title's own size");
        return;
    }
    if blake3_hex != SCARLETT_BLAKE3 {
        tracing::warn!("record pool: not known for this build; the title's own size");
        return;
    }
    WANTED.store(want, Ordering::Relaxed);
    // SAFETY: the image of this exact hash, mapped at `base`, its first bytes
    // compared by the call; the hook has the function's signature; no title
    // code runs yet.
    match unsafe { larp_loader::detour(base + INIT_RVA, &INIT_PROLOGUE, &[], frame_heaps_init as *const () as usize, &ORIGINAL) } {
        Ok(()) => tracing::debug!("hook: frameheap_init_q at title+{INIT_RVA:#x} (record pool {want})"),
        Err(e) => tracing::warn!("record pool: frameheap_init_q at title+{INIT_RVA:#x} not placed: {e}; the title's own size"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_most_fits_the_builder_and_the_free_list() {
        assert!(MOST as usize * 48 <= 0x5F_FFFF);
        // The last record's index stays below the end marker.
        assert!(MOST - 1 < 0x1_FFFF);
        assert!(DEFAULT <= MOST);
    }
}
