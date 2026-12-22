//! The quick menu's camera row (D-pad down held: CINEMATIC, MARKERS,
//! CAMERA 1 / 2 / 3; X steps the camera) with the first-person view as its
//! fourth camera (`crate::firstperson::cycled`): CAMERA 1 / 2 / 3 / 4.
//!
//! The row is a text of the title's text table, the same in every language
//! but for the word and the separator:
//!
//! ```text
//! Camera  ~1~1~s~~COLOR_GREY~ / ~s~~2~2~s~~COLOR_GREY~ / ~s~~3~3~s~
//! ```
//!
//! The menu's script fills `~1~` to `~3~` with the colour of each number
//! (the current camera's is the default white, the others grey), asking
//! the title "is the camera n" (`larp_game::hooks::CameraCycle::is_camera`)
//! for n = 0, 1, 2. The table also has the row with four numbers
//! (`... ~COLOR_GREY~ / ~s~~4~4~s~`), and with two, for other contexts;
//! only the camera's row has four, which tells it from the speed row of the
//! cinematic camera, built the same way.
//!
//! Once the world is up the process's memory is searched for the three-
//! number row in the table as the title loaded it. In its place, which is
//! long enough, the row is written with four numbers coloured by the
//! camera now in use: `Camera  1~COLOR_GREY~ / 2 / 3 / 4`, ...,
//! `Camera  ~COLOR_GREY~1 / 2 / 3 / ~s~4` in the first-person view. It is
//! rewritten whenever the script asks "is the camera n" and the camera has
//! changed since, so the script reads the new row right after. In the
//! first-person view the menu shows its row without numbers when it finds
//! no current camera or the view first person: the title's own answer
//! stands (the third-person camera it keeps), and while the menu is held
//! open the scripts are told the view is not first person
//! ([`first_person_asked`]).
//!
//! `LARP_CAMERA_PROBE=1` logs the view-state object's camera fields
//! whenever they change ("camera menu: view state" lines).

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use larp_loader::callhook::{self, Regs};

/// The view-state object (`larp_game::hooks::FirstPerson::view_state`), as
/// the camera selector's hook finds it each frame.
static STATE: AtomicUsize = AtomicUsize::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);
/// The offsets of the camera the scripts see (`larp_game::hooks::CameraCycle`).
static FIELDS: OnceLock<Fields> = OnceLock::new();
/// The rows found, and the camera number last written into them.
static ROWS: Mutex<Vec<Row>> = Mutex::new(Vec::new());
static SHOWN: AtomicU8 = AtomicU8::new(UNSHOWN);
/// "Never written": the first refresh after rows are found writes them.
const UNSHOWN: u8 = 0xFF;
/// Calls of "is the camera n", for the log.
static ASKED: AtomicU32 = AtomicU32::new(0);

/// Where the view-state object keeps the camera the scripts see.
#[derive(Debug, Clone, Copy)]
pub struct Fields {
    pub zoom_at: usize,
    pub alt_flag_at: usize,
    pub alt_zoom_at: usize,
    pub second_flags_at: [usize; 2],
}

fn probe() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_CAMERA_PROBE").as_deref() == Ok("1"))
}

/// The view-state object, each frame (`apps/larp` `hooks.rs`
/// `first_person_selecting`): the world is up, so the search for the row
/// starts at the first.
pub fn note_state(state: usize) {
    STATE.store(state, Ordering::Relaxed);
    if FIELDS.get().is_some() && !STARTED.swap(true, Ordering::Relaxed) {
        let _ = std::thread::Builder::new()
            .name("camera menu".into())
            .spawn(watch);
    }
}

/// Places the hook on the scripts' "is the camera n" (`entry`, whose first
/// bytes are `prologue`) and keeps `fields`. Call before the title runs.
pub fn install(entry: usize, prologue: &[u8], fields: Fields) {
    if !crate::firstperson::fourth_camera() {
        return;
    }
    // SAFETY: the title's function with its checked prologue, before the title runs.
    match unsafe { callhook::hook_entry(entry, prologue, is_camera_asked) } {
        Ok(()) => {
            let _ = FIELDS.set(fields);
            tracing::info!(
                "camera menu: the camera row will show the first-person view as camera 4"
            );
        }
        Err(e) => tracing::warn!(
            "camera menu: \"is the camera n\" not hooked ({e}); the row keeps three cameras"
        ),
    }
}

/// At the entry of "is the camera n" (n in rcx), on the script's thread:
/// the row is brought up to date for the script, which reads it next. The
/// title answers as always, in the first-person view for the third-person
/// camera it keeps: told no for every n, the menu shows its row without
/// numbers (seen in play, 2026-12-21).
unsafe extern "C" fn is_camera_asked(_regs: *mut Regs) {
    ASKED.fetch_add(1, Ordering::Relaxed);
    refresh();
}

/// The scripts' "is first person" (`larp_game::hooks::CameraCycle::
/// is_first_person_call`), `title` the title's answer, on the script's
/// thread: no while the quick menu is held open (D-pad down) in our
/// first-person view, else the menu shows its camera row without numbers
/// (seen in play). The row it shows instead is ours, with 4 current.
pub fn first_person_asked(title: bool) -> bool {
    if title && crate::firstperson::on() && crate::firstperson::quick_menu_held() {
        refresh();
        return false;
    }
    title
}

/// Reads `buf.len()` bytes at `at` of this process, or none if any is not there.
fn read(at: usize, buf: &mut [u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut got = 0usize;
    // SAFETY: the buffer is ours and its length is passed; the system checks the read, so
    // memory freed meanwhile fails the call instead of faulting.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const _,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut got,
        )
    };
    ok != 0 && got == buf.len()
}

fn write(at: usize, bytes: &[u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut put = 0usize;
    // SAFETY: as `read`: the system checks the write.
    let ok = unsafe {
        WriteProcessMemory(
            GetCurrentProcess(),
            at as *mut _,
            bytes.as_ptr().cast(),
            bytes.len(),
            &mut put,
        )
    };
    ok != 0 && put == bytes.len()
}

fn read_u32(at: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    read(at, &mut b).then(|| u32::from_le_bytes(b))
}

fn read_u8(at: usize) -> Option<u8> {
    let mut b = [0u8; 1];
    read(at, &mut b).then_some(b[0])
}

/// The camera the row shows: 1 to 3 the title's (as the scripts see it,
/// title+0x50A0BF0), 4 the first-person view, 0 none of them.
fn current() -> u8 {
    if crate::firstperson::on() {
        return 4;
    }
    let (Some(f), state) = (FIELDS.get(), STATE.load(Ordering::Relaxed)) else {
        return 0;
    };
    if state == 0 {
        return 0;
    }
    let zoom = if read_u8(state + f.alt_flag_at) == Some(1) {
        read_u32(state + f.alt_zoom_at)
    } else if f
        .second_flags_at
        .iter()
        .any(|&at| read_u8(state + at).is_some_and(|v| v != 0))
    {
        Some(1)
    } else {
        read_u32(state + f.zoom_at)
    };
    match zoom {
        Some(z @ 0..=2) => z as u8 + 1,
        _ => 0,
    }
}

/// The texts are kept with `~` as 0x01 in our own memory, so that a search
/// never finds our copies of what it looks for.
const MASK: u8 = 0x01;

fn masked(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .map(|&b| if b == b'~' { MASK } else { b })
        .collect()
}

/// The row as the table has it with three numbers, masked.
fn template(head: &[u8], sep: &[u8]) -> Vec<u8> {
    let mut t = head.to_vec();
    for (i, piece) in [
        &b"~1~1~s~~COLOR_GREY~"[..],
        b"~s~~2~2~s~~COLOR_GREY~",
        b"~s~~3~3~s~",
    ]
    .iter()
    .enumerate()
    {
        if i > 0 {
            t.extend_from_slice(sep);
        }
        t.extend(masked(piece));
    }
    t
}

/// A camera row found in memory: where, the bytes it may take (the
/// template's, with its NUL), its word and separator, and the bytes last
/// written there (all masked).
struct Row {
    at: usize,
    room: usize,
    head: Vec<u8>,
    sep: Vec<u8>,
    written: Vec<u8>,
}

/// Brings every row found to the camera now in use, if it changed. A row
/// whose bytes are no longer the template's or ours is forgotten (its
/// memory went to something else).
pub fn refresh() {
    let now = current();
    if now == SHOWN.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut rows) = ROWS.try_lock() else {
        return;
    };
    if rows.is_empty() {
        return;
    }
    rows.retain_mut(|row| {
        let mut there = [0u8; 256];
        let there = &mut there[..row.room];
        if !read(row.at, there) {
            return false;
        }
        let mut original = template(&row.head, &row.sep);
        original.resize(row.room, 0);
        let found = masked(there);
        if found != original && found != row.written {
            tracing::warn!(
                "camera menu: the row at {:#x} changed under us; left alone",
                row.at
            );
            return false;
        }
        let mut new = shown(&row.head, &row.sep, now);
        new.resize(row.room, 0);
        // Unmasked on the stack, written whole.
        for (b, &m) in there.iter_mut().zip(&new) {
            *b = if m == MASK { b'~' } else { m };
        }
        if write(row.at, there) {
            row.written = new;
        }
        true
    });
    SHOWN.store(now, Ordering::Relaxed);
}

/// The row with four numbers, `current` (1 to 4) in the default colour and
/// the rest grey (none for 0), masked like `head` and `sep`.
fn shown(head: &[u8], sep: &[u8], current: u8) -> Vec<u8> {
    let grey_token = masked(b"~COLOR_GREY~");
    let plain_token = masked(b"~s~");
    let mut out = head.to_vec();
    let mut grey = false;
    let mut put = |out: &mut Vec<u8>, piece: &[u8], want_grey: bool| {
        if want_grey && !grey {
            out.extend_from_slice(&grey_token);
        } else if !want_grey && grey {
            out.extend_from_slice(&plain_token);
        }
        grey = want_grey;
        out.extend_from_slice(piece);
    };
    for n in 1..=4u8 {
        if n > 1 {
            put(&mut out, sep, true);
        }
        put(&mut out, &[b'0' + n], n != current);
    }
    out
}

/// What a masked text of the table is, if a row of numbers like the
/// camera's: its word, separator and count of numbers (2, 3 or 4).
fn parse(text: &[u8]) -> Option<(&[u8], &[u8], u8)> {
    let first = masked(b"~1~1~s~~COLOR_GREY~");
    let second = masked(b"~s~~2~2~s~");
    let at = find(text, &first)?;
    let (head, mut rest) = (&text[..at], &text[at + first.len()..]);
    let sep_end = find(rest, &second)?;
    let sep = &rest[..sep_end];
    if sep.is_empty() || sep.contains(&MASK) {
        return None;
    }
    rest = &rest[sep_end + second.len()..];
    let mut count = 2u8;
    for n in *b"34" {
        if rest.is_empty() {
            break;
        }
        let mut next = masked(b"~COLOR_GREY~");
        next.extend_from_slice(sep);
        next.extend(masked(&[
            b'~', b's', b'~', b'~', n, b'~', n, b'~', b's', b'~',
        ]));
        rest = rest.strip_prefix(next.as_slice())?;
        count += 1;
    }
    rest.is_empty().then_some((head, sep, count))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Every place of `needle` in `hay`, eight bytes at a time for its first.
fn each(hay: &[u8], needle: &[u8], mut f: impl FnMut(usize)) {
    let first = needle[0];
    let spread = u64::from_ne_bytes([first; 8]);
    let mut i = 0usize;
    while i + 8 <= hay.len() {
        let x = u64::from_le_bytes(hay[i..i + 8].try_into().unwrap()) ^ spread;
        if x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080 != 0 {
            for k in i..i + 8 {
                if hay[k..].starts_with(needle) {
                    f(k);
                }
            }
        }
        i += 8;
    }
    for k in i..hay.len() {
        if hay[k..].starts_with(needle) {
            f(k);
        }
    }
}

/// A text found in memory: where it starts, and its bytes (masked, no NUL).
type Found = (usize, Vec<u8>);

/// Searches the process's readable memory for the texts with a grey colour
/// (`~COLOR_GREY~`), whole: from the NUL before to the NUL after (at most
/// 160 bytes before and 224 after); none in the search's own buffer.
fn search() -> (Vec<Found>, u64) {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_IMAGE, MEM_MAPPED, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ,
        PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE,
        PAGE_WRITECOMBINE, PAGE_WRITECOPY, VirtualQuery,
    };
    use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const CHUNK: usize = 4 << 20;
    const BEFORE: usize = 160;
    const AFTER: usize = 224;
    let needle = b"~COLOR_GREY~";
    let mut found: Vec<Found> = Vec::new();
    let mut scanned = 0u64;
    let mut buf = vec![0u8; BEFORE + CHUNK + AFTER];
    let ours = buf.as_ptr() as usize..buf.as_ptr() as usize + buf.len();
    let mut at = 0x10000usize;
    // SAFETY: plain data, filled by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let readable = PAGE_READONLY
        | PAGE_READWRITE
        | PAGE_WRITECOPY
        | PAGE_EXECUTE_READ
        | PAGE_EXECUTE_READWRITE;
    while at < 0x7FFF_FFFF_0000 {
        // SAFETY: a query of our own address space into our struct.
        if unsafe {
            VirtualQuery(
                at as *const _,
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        } == 0
        {
            break;
        }
        let (base, size) = (info.BaseAddress as usize, info.RegionSize);
        // Programs' images hold no texts of the table, and a view of a file would be read
        // from the disk: only memory of the process's own (sections backed by the page file,
        // as the title's memory is, have no file name).
        let file_view = info.Type == MEM_MAPPED && {
            let mut name = [0u16; 8];
            // SAFETY: our own process and buffer, its length passed.
            let named = unsafe {
                K32GetMappedFileNameW(
                    GetCurrentProcess(),
                    base as *const _,
                    name.as_mut_ptr(),
                    name.len() as u32,
                )
            };
            named != 0
        };
        if info.State == MEM_COMMIT
            && info.Type != MEM_IMAGE
            && !file_view
            && info.Protect & readable != 0
            && info.Protect & (PAGE_GUARD | PAGE_NOACCESS | PAGE_WRITECOMBINE) == 0
        {
            let mut off = 0usize;
            while off < size {
                // The chunk with margins inside the region, so that a text across the
                // chunk's edge is read whole.
                let from = off.saturating_sub(BEFORE);
                let to = (off + CHUNK + AFTER).min(size);
                let body = (off + CHUNK).min(size) - from;
                let lead = off - from;
                let chunk = &mut buf[..to - from];
                if read(base + from, chunk) {
                    scanned += (body - lead) as u64;
                    let chunk = &*chunk;
                    let mut last_start = usize::MAX;
                    each(&chunk[..body], needle, |k| {
                        if k < lead || ours.contains(&(base + from + k)) {
                            return;
                        }
                        let back = k.saturating_sub(BEFORE);
                        let Some(start) = chunk[back..k]
                            .iter()
                            .rposition(|&b| b == 0)
                            .map(|p| back + p + 1)
                        else {
                            return;
                        };
                        let Some(end) = chunk[k..(k + AFTER).min(chunk.len())]
                            .iter()
                            .position(|&b| b == 0)
                            .map(|p| k + p)
                        else {
                            return;
                        };
                        if start != last_start {
                            last_start = start;
                            found.push((base + from + start, masked(&chunk[start..end])));
                        }
                    });
                }
                off += CHUNK;
            }
        }
        let next = base + size;
        if next <= at {
            break;
        }
        at = next;
    }
    (found, scanned)
}

/// The camera rows among `found`: the three-number rows whose word is the
/// word of a four-number row (only the camera has one), and rows we wrote
/// (a copy made since, or ours from before).
fn rows(found: &[Found]) -> Vec<Row> {
    let parsed: Vec<_> = found
        .iter()
        .filter_map(|(at, text)| parse(text).map(|p| (*at, p)))
        .collect();
    let heads: Vec<&[u8]> = parsed
        .iter()
        .filter(|(_, (_, _, n))| *n == 4)
        .map(|(_, (head, _, _))| *head)
        .collect();
    let mut words: Vec<(&[u8], &[u8])> = parsed
        .iter()
        .filter(|(_, (_, _, n))| *n == 4)
        .map(|(_, (h, s, _))| (*h, *s))
        .collect();
    let mut rows = Vec::new();
    for (at, (head, sep, n)) in &parsed {
        if *n == 3 && heads.contains(head) {
            let room = template(head, sep).len() + 1;
            let mut written = template(head, sep);
            written.resize(room, 0);
            rows.push(Row {
                at: *at,
                room,
                head: head.to_vec(),
                sep: sep.to_vec(),
                written,
            });
            words.push((head, sep));
        }
    }
    for (at, text) in found {
        if rows.iter().any(|r| r.at == *at) {
            continue;
        }
        let Some((head, sep)) = words
            .iter()
            .find(|(head, sep)| (0..=4).any(|c| shown(head, sep, c) == *text))
        else {
            continue;
        };
        let room = template(head, sep).len() + 1;
        let mut written = text.clone();
        written.resize(room, 0);
        rows.push(Row {
            at: *at,
            room,
            head: head.to_vec(),
            sep: sep.to_vec(),
            written,
        });
    }
    rows.retain(|r| r.room <= 256);
    rows
}

/// A masked text for the log, with `~` shown as `_`.
fn logged(text: &[u8]) -> String {
    let shown: Vec<u8> = text
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| if b == MASK { b'_' } else { b })
        .collect();
    String::from_utf8_lossy(&shown).into_owned()
}

fn watch() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: this thread's own priority. The searches yield to the title's threads.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    // The text table is loaded before the world is up; give the title a moment all the same.
    std::thread::sleep(Duration::from_secs(5));
    let mut tries = 0u32;
    let mut asked_logged = Instant::now();
    let mut last_fields = String::new();
    loop {
        let missing = ROWS.lock().map(|r| r.is_empty()).unwrap_or(false);
        if missing && tries < 8 {
            tries += 1;
            let started = Instant::now();
            let (found, scanned) = search();
            let new = rows(&found);
            tracing::info!(
                "camera menu: search {tries}: {} grey texts, {} camera rows, {} MiB in {:.1} s",
                found.len(),
                new.len(),
                scanned >> 20,
                started.elapsed().as_secs_f64()
            );
            if new.is_empty() {
                for (at, text) in found.iter().filter(|(_, t)| parse(t).is_some()).take(16) {
                    tracing::info!("camera menu:   {at:#x}: {}", logged(text));
                }
            } else {
                for row in &new {
                    tracing::info!(
                        "camera menu:   row at {:#x}: {}",
                        row.at,
                        logged(&row.written)
                    );
                }
                if let Ok(mut rows) = ROWS.lock() {
                    *rows = new;
                }
                SHOWN.store(UNSHOWN, Ordering::Relaxed);
                refresh();
            }
        }
        // F7, the F10 menu, or the camera changed by the title: keep the row right between asks.
        refresh();
        if probe() {
            let state = STATE.load(Ordering::Relaxed);
            let mut block = [0u8; 0x100];
            if state != 0 && read(state, &mut block) {
                let now = format!(
                    "mode={} zoom={} b4={} d0={} d9={} e0={} fp={} row={}",
                    u32::from_le_bytes(block[0x98..0x9c].try_into().unwrap()),
                    u32::from_le_bytes(block[0xac..0xb0].try_into().unwrap()),
                    u32::from_le_bytes(block[0xb4..0xb8].try_into().unwrap()),
                    block[0xd0],
                    block[0xd9],
                    block[0xe0],
                    crate::firstperson::on(),
                    SHOWN.load(Ordering::Relaxed)
                );
                if now != last_fields {
                    tracing::info!("camera menu: view state {state:#x} {now}");
                    last_fields = now;
                }
            }
            if asked_logged.elapsed() >= Duration::from_secs(5) {
                asked_logged = Instant::now();
                let n = ASKED.swap(0, Ordering::Relaxed);
                if n != 0 {
                    tracing::info!("camera menu: \"is the camera n\" asked {n} times in 5 s");
                }
            }
        }
        let wait = if missing && tries < 8 {
            Duration::from_secs(20)
        } else {
            Duration::from_millis(100)
        };
        std::thread::sleep(wait);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN3: &[u8] = b"Camera  ~1~1~s~~COLOR_GREY~ / ~s~~2~2~s~~COLOR_GREY~ / ~s~~3~3~s~";
    const EN4: &[u8] = b"Camera  ~1~1~s~~COLOR_GREY~ / ~s~~2~2~s~~COLOR_GREY~ / ~s~~3~3~s~~COLOR_GREY~ / ~s~~4~4~s~";
    const EN2: &[u8] = b"Camera  ~1~1~s~~COLOR_GREY~ / ~s~~2~2~s~";
    const SPEED: &[u8] = b"Speed  ~1~1~s~~COLOR_GREY~ / ~s~~2~2~s~~COLOR_GREY~ / ~s~~3~3~s~";

    fn plain(text: &[u8]) -> Vec<u8> {
        text.iter()
            .map(|&b| if b == MASK { b'~' } else { b })
            .collect()
    }

    #[test]
    fn reads_the_rows_of_every_language() {
        let en3 = masked(EN3);
        assert_eq!(parse(&en3), Some((&b"Camera  "[..], &b" / "[..], 3)));
        assert_eq!(parse(&masked(EN4)).map(|p| p.2), Some(4));
        assert_eq!(parse(&masked(EN2)).map(|p| p.2), Some(2));
        assert_eq!(template(b"Camera  ", b" / "), en3);
        let zh = masked("視角\u{a0}~1~1~s~~COLOR_GREY~\u{a0}/\u{a0}~s~~2~2~s~~COLOR_GREY~\u{a0}/\u{a0}~s~~3~3~s~".as_bytes());
        assert_eq!(
            parse(&zh),
            Some(("視角\u{a0}".as_bytes(), "\u{a0}/\u{a0}".as_bytes(), 3))
        );
        let de = masked(b"Kamera ~1~1~s~~COLOR_GREY~/~s~~2~2~s~~COLOR_GREY~/~s~~3~3~s~");
        assert_eq!(parse(&de), Some((&b"Kamera "[..], &b"/"[..], 3)));
        let mut more = EN3.to_vec();
        more.extend_from_slice(b" more");
        assert_eq!(parse(&masked(&more)), None);
        assert_eq!(parse(EN3), None, "our texts are masked");
        assert_eq!(parse(b"Camera"), None);
    }

    #[test]
    fn only_the_camera_row_is_taken() {
        let found: Vec<Found> = [EN3, EN4, EN2, SPEED]
            .iter()
            .enumerate()
            .map(|(i, t)| (0x1000 * (i + 1), masked(t)))
            .collect();
        let rows = rows(&found);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].at, rows[0].room), (0x1000, EN3.len() + 1));
        let mut original = masked(EN3);
        original.resize(EN3.len() + 1, 0);
        assert_eq!(rows[0].written, original);
    }

    #[test]
    fn a_row_written_before_is_known_again() {
        let ours = shown(b"Camera  ", b" / ", 2);
        let found: Vec<Found> = vec![
            (0x1000, masked(EN4)),
            (0x2000, ours.clone()),
            (0x3000, masked(SPEED)),
        ];
        let rows = rows(&found);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].at, rows[0].room), (0x2000, EN3.len() + 1));
        assert_eq!(&rows[0].written[..ours.len()], &ours[..]);
    }

    #[test]
    fn four_numbers_fit_where_three_were() {
        let (head, sep) = (&b"Camera  "[..], &b" / "[..]);
        assert_eq!(
            plain(&shown(head, sep, 1)),
            b"Camera  1~COLOR_GREY~ / 2 / 3 / 4"
        );
        assert_eq!(
            plain(&shown(head, sep, 2)),
            b"Camera  ~COLOR_GREY~1 / ~s~2~COLOR_GREY~ / 3 / 4"
        );
        assert_eq!(
            plain(&shown(head, sep, 3)),
            b"Camera  ~COLOR_GREY~1 / 2 / ~s~3~COLOR_GREY~ / 4"
        );
        assert_eq!(
            plain(&shown(head, sep, 4)),
            b"Camera  ~COLOR_GREY~1 / 2 / 3 / ~s~4"
        );
        assert_eq!(
            plain(&shown(head, sep, 0)),
            b"Camera  ~COLOR_GREY~1 / 2 / 3 / 4"
        );
        // The longest separator of the table's languages.
        let (head, sep) = ("視角\u{a0}".as_bytes(), "\u{a0}/\u{a0}".as_bytes());
        for n in 0..=4 {
            assert!(
                shown(head, sep, n).len() < template(head, sep).len(),
                "camera {n}"
            );
        }
    }

    #[test]
    fn finds_every_place_of_a_needle() {
        let mut hay = vec![0u8; 100];
        // Across a word's edge (7), at a word's start (16), and in the tail (97).
        for at in [0usize, 7, 16, 63, 97] {
            hay[at..at + 3].copy_from_slice(b"~1~");
        }
        let mut seen = Vec::new();
        each(&hay, b"~1~", |k| seen.push(k));
        assert_eq!(seen, [0, 7, 16, 63, 97]);
    }
}
