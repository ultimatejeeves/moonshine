//! The layer's side of the helper: starting it, its command lines, its
//! events, and reading its picture.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Memory::{FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile};
use windows_sys::Win32::System::Threading::{OpenEventW, WaitForSingleObject};

use crate::proto::{self, State};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SYNCHRONIZE: u32 = 0x0010_0000;

/// What the helper has said so far.
#[derive(Default)]
struct Heard {
    ready: AtomicBool,
    gone: AtomicBool,
    shown: AtomicBool,
    /// One more at each `state` line.
    changes: AtomicU64,
    state: Mutex<State>,
}

/// A running helper.
pub struct Helper {
    child: Child,
    stdin: Mutex<ChildStdin>,
    heard: Arc<Heard>,
    name: String,
}

impl Helper {
    /// Starts `exe` with its browser profile in `profile`, a picture of
    /// `size` pixels, and its sound off or on. `log` is told each line the
    /// helper writes that is not a state (its errors, its `ready`).
    pub fn start(
        exe: &Path,
        profile: &Path,
        size: (u32, u32),
        muted: bool,
        url: &str,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> std::io::Result<Helper> {
        let name = std::process::id().to_string();
        let mut command = Command::new(exe);
        command
            .arg("--name")
            .arg(&name)
            .arg("--profile")
            .arg(profile)
            .arg("--size")
            .arg(format!("{}x{}", size.0, size.1))
            .arg("--url")
            .arg(url)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW);
        if muted {
            command.arg("--muted");
        }
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");
        let heard = Arc::new(Heard::default());
        let log = Arc::new(log);
        {
            let heard = heard.clone();
            let log = log.clone();
            std::thread::Builder::new().name("larp tube events".into()).spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    let (word, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                    match word {
                        "state" => {
                            if let Some(state) = State::parse(rest) {
                                *heard.state.lock().unwrap_or_else(|e| e.into_inner()) = state;
                                heard.changes.fetch_add(1, Ordering::Release);
                            }
                        }
                        "ready" => {
                            heard.ready.store(true, Ordering::Release);
                            log(&line);
                        }
                        "shown" => heard.shown.store(true, Ordering::Release),
                        "hidden" => heard.shown.store(false, Ordering::Release),
                        _ => log(&line),
                    }
                }
                heard.gone.store(true, Ordering::Release);
            })?;
        }
        std::thread::Builder::new().name("larp tube errors".into()).spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                log(&line);
            }
        })?;
        Ok(Helper { child, stdin: Mutex::new(stdin), heard, name })
    }

    /// Sends one command line ([`proto`]). False once the helper is gone.
    pub fn send(&self, line: &str) -> bool {
        let mut stdin = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
        writeln!(stdin, "{}", line.replace(['\r', '\n'], " ")).and_then(|()| stdin.flush()).is_ok()
    }

    /// The browser is up.
    pub fn ready(&self) -> bool {
        self.heard.ready.load(Ordering::Acquire)
    }

    /// The helper has ended (its output closed).
    pub fn gone(&self) -> bool {
        self.heard.gone.load(Ordering::Acquire)
    }

    /// The helper's window shows on the desktop.
    pub fn shown(&self) -> bool {
        self.heard.shown.load(Ordering::Acquire)
    }

    /// What the page plays, and the count of its changes so far.
    pub fn state(&self) -> (State, u64) {
        let state = self.heard.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        (state, self.heard.changes.load(Ordering::Acquire))
    }

    /// The helper's picture, once it has made its mapping.
    pub fn pictures(&self) -> Option<Pictures> {
        Pictures::open(&self.name)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.send("quit");
        let _ = self.child.kill();
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The helper's shared picture, opened for reading.
pub struct Pictures {
    mapping: HANDLE,
    event: HANDLE,
    view: *const u8,
    /// The `seq` of the last picture [`Pictures::read`] gave.
    last: u64,
}

// SAFETY: the view is read-only shared memory and the handles are plain
// kernel objects; nothing here is tied to a thread.
unsafe impl Send for Pictures {}

impl Pictures {
    fn open(name: &str) -> Option<Pictures> {
        // SAFETY: plain calls with NUL-terminated names; results checked.
        unsafe {
            let mapping = OpenFileMappingW(FILE_MAP_READ, 0, wide(&proto::map_name(name)).as_ptr());
            if mapping.is_null() {
                return None;
            }
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, proto::MAP_BYTES).Value as *const u8;
            let event = OpenEventW(SYNCHRONIZE, 0, wide(&proto::event_name(name)).as_ptr());
            if view.is_null() || event.is_null() {
                if !view.is_null() {
                    UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut _ });
                }
                if !event.is_null() {
                    CloseHandle(event);
                }
                CloseHandle(mapping);
                return None;
            }
            let pictures = Pictures { mapping, event, view, last: 0 };
            (pictures.u32_at(proto::AT_MAGIC) == proto::MAGIC && pictures.u32_at(proto::AT_VERSION) == proto::VERSION)
                .then_some(pictures)
        }
    }

    fn u32_at(&self, at: usize) -> u32 {
        // SAFETY: inside the header of a view of `MAP_BYTES`.
        unsafe { self.view.add(at).cast::<u32>().read_volatile() }
    }

    fn seq(&self) -> u64 {
        // SAFETY: as above; the helper changes it with atomic adds.
        unsafe { (*self.view.add(proto::AT_SEQ).cast::<AtomicU64>()).load(Ordering::Acquire) }
    }

    /// Forgets which picture [`Pictures::read`] gave last: the next call
    /// gives the current one again.
    pub fn rewind(&mut self) {
        self.last = 0;
    }

    /// Waits up to `ms` for the helper's next picture. False at a timeout.
    pub fn wait(&self, ms: u32) -> bool {
        // SAFETY: an event handle this owns.
        unsafe { WaitForSingleObject(self.event, ms) == WAIT_OBJECT_0 }
    }

    /// Copies the helper's picture into `to` (BGRA rows, `width * 4` bytes
    /// apart) if there is one newer than the last this gave, and returns its
    /// width and height. `None` when there is none newer, or the helper kept
    /// writing through every try.
    pub fn read(&mut self, to: &mut Vec<u8>) -> Option<(u32, u32)> {
        for _ in 0..4 {
            let before = self.seq();
            if before == self.last || before == 0 {
                return None;
            }
            if before & 1 == 1 {
                std::thread::yield_now();
                continue;
            }
            let (width, height) = (self.u32_at(proto::AT_WIDTH), self.u32_at(proto::AT_HEIGHT));
            if width == 0 || height == 0 || width > proto::MAX_SIDE || height > proto::MAX_SIDE {
                return None;
            }
            let bytes = width as usize * height as usize * 4;
            to.clear();
            to.reserve(bytes);
            // SAFETY: `bytes` lie inside the view (both sides within
            // `MAX_SIDE`), and `to` has room for them; the copy is checked
            // against the helper's writing below before its length is set.
            unsafe {
                std::ptr::copy_nonoverlapping(self.view.add(proto::HEADER), to.as_mut_ptr(), bytes);
                if self.seq() == before {
                    to.set_len(bytes);
                    self.last = before;
                    return Some((width, height));
                }
            }
        }
        None
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        // SAFETY: the view and handles this opened.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.view as *mut _ });
            CloseHandle(self.event);
            CloseHandle(self.mapping);
        }
    }
}
