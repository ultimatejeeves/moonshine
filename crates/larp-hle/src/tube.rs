//! VODKA Tube: YouTube and YouTube Music in the game. A browser of the
//! player's own (`vodka-tube.exe`, `apps/tube`, started here when it is
//! beside the executable, unless `LARP_TUBE=0`) plays the sites; this
//! decides when it is heard and where it is seen:
//!
//! - **The car's stereo.** What the browser plays is heard while the player
//!   sits in a vehicle ([`crate::vehicle::seat`]) and fades out a moment
//!   after they leave it; it fades back in when they get in again. With
//!   nothing picked yet the first thing the page offers is started, and the
//!   page that played last is opened again at the next start, so there is
//!   always something on. A card at the top of the screen says what plays
//!   when the player gets in and when the track changes. `F2` turns the
//!   stereo off and on, `Ctrl+F2` skips to the next track, `Shift+F2` goes
//!   back one. While the wheel is open in a vehicle the card stays up. The
//!   wheel there is the title's vehicle menu (the right stick picks
//!   Vehicle, Radio or On Demand, the bumpers an item, `A`, `X` and the
//!   right stick's click act on it), so the stereo has what that menu
//!   leaves: `Y` is the next track and, held, turns the stereo off and
//!   on; the D-pad's up and down (or the mouse's wheel) are louder and
//!   quieter. The keyboard's bindings press these too.
//! - **The title's own radio** is silent while the stereo plays in a
//!   vehicle (`crate::streams`, [`HUSH`]).
//! - **The phone.** With the game's phone in the hand, `F3` (the right
//!   stick's click on a pad) opens the browser's page on the phone's own
//!   screen (`larp_gpu::phone`: the title draws its phone with the page on
//!   it), and its sound is heard on foot too while it shows. A pointer on
//!   the page is moved with the mouse or the left stick; a click or `A` is
//!   a tap, the wheel or the D-pad scrolls, `B` goes back a page, `X` plays
//!   and pauses, `LB` and `RB` skip. While a field of the page has the
//!   focus (a tap on the search field) the page shows a keyboard over its
//!   foot: its keys are tapped with the pointer (the D-pad steps from key
//!   to key; `X` rubs out, `Y` is a space, `B` puts the keyboard away), and
//!   the PC's keyboard types into the field too, while the title gets no
//!   keys. `F3` or the stick's click again, or putting the phone away,
//!   closes the page. With no phone in the hand `F3` shows the page as a
//!   picture over the frame instead (`larp_gpu::overlay::picture`): with
//!   the cursor free (`F6`) a click on it is a tap and the wheel scrolls.
//! - **The browser itself.** `F4` brings its window onto the desktop, as a
//!   desktop browser, to sign in to YouTube or to pick something with mouse
//!   and keyboard, and puts it away again.
//!
//! Its options are in `tube\tube.ini` beside the executable, written with
//! their defaults at the first start; the browser's profile (the sign-in)
//! is in `tube\profile`, and what is kept from one run to the next (the
//! page that played last, how loud) in `tube\last.txt`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use larp_gpu::overlay::{self, Band, Panel, Row, Span, Tone};
use larp_tube::client::{Helper, Pictures};
use larp_tube::proto::{KEY_ROWS, KEYS_TOP, MAX_SIDE, State};

use crate::streams::{self, Rule};

/// What the mod asks of the layer it is built into (a file of each base's own).
mod host;

const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_MOUSEWHEEL: u32 = 0x020A;
const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_F2: usize = 0x71;
const VK_F3: usize = 0x72;
const VK_F4: usize = 0x73;

/// The pad's buttons, as `modules::gameinput` reads them (checked there).
pub(crate) mod button {
    pub(crate) const MENU: u32 = 0x1;
    pub(crate) const A: u32 = 0x4;
    pub(crate) const B: u32 = 0x8;
    pub(crate) const X: u32 = 0x10;
    pub(crate) const Y: u32 = 0x20;
    pub(crate) const UP: u32 = 0x40;
    pub(crate) const DOWN: u32 = 0x80;
    pub(crate) const LEFT: u32 = 0x100;
    pub(crate) const RIGHT: u32 = 0x200;
    pub(crate) const LEFT_SHOULDER: u32 = 0x400;
    pub(crate) const RIGHT_SHOULDER: u32 = 0x800;
    pub(crate) const RIGHT_STICK: u32 = 0x2000;
}

/// How long the player may be out of a seat (a pause, the map, a cutscene's
/// cut) before the stereo counts as left.
const SEAT_GRACE: Duration = Duration::from_millis(1200);
/// How long a note stays at the top of the screen.
const NOTE: Duration = Duration::from_secs(5);
/// With nothing picked, how long the page is given to start something
/// before it is asked again, and after how many askings the first page is
/// opened afresh.
const START_AGAIN: Duration = Duration::from_secs(5);
const STARTS: u32 = 4;
/// After the page's field loses the focus, how long the pad's presses are
/// passed over: the key that ended the typing is still down, and is a
/// button by the keyboard's bindings.
const SETTLE: Duration = Duration::from_millis(350);
/// A D-pad direction held over the page's keyboard steps again after this
/// long, then this often.
const STEP_AFTER: Duration = Duration::from_millis(350);
const STEP_EVERY: Duration = Duration::from_millis(110);
/// The centres of the keys of the page's keyboard, row by row, as parts of
/// the page's width (`apps/tube/src/page.js`: ten keys; nine, half a key in;
/// a key and a half, seven keys, a key and a half; a key and a half, a
/// key, five keys' space, a key, a key and a half).
const KEY_CENTRES: [&[f32]; KEY_ROWS as usize] = [
    &[0.05, 0.15, 0.25, 0.35, 0.45, 0.55, 0.65, 0.75, 0.85, 0.95],
    &[0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9],
    &[0.075, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.925],
    &[0.075, 0.2, 0.5, 0.8, 0.925],
];
/// How long the pointer shows on the phone's page after it last moved.
const POINTER_SHOWS: Duration = Duration::from_secs(4);
/// Mouse counts across the phone's page, side to side.
const MOUSE_COUNTS: f32 = 700.0;
/// The left stick held over takes the pointer across the page in this long.
const STICK_ACROSS_S: f32 = 0.9;
/// Wheel steps a second while the D-pad scrolls.
const PAD_SCROLL: f32 = 7.0;

#[derive(Debug, Clone, PartialEq)]
struct Config {
    url: String,
    /// The phone picture over the frame: its height as a part of the
    /// output's, its width over its height, and where it stands
    /// (`overlay::picture::set`).
    height: f32,
    shape: f32,
    at: (f32, f32),
    /// The size of the texture the title draws its phone's screen into
    /// (`larp_gpu::phone::look_for`); (0, 0): the phone's own screen is
    /// left alone.
    screen: (u32, u32),
    /// Heard in vehicles (and while the phone shows) only.
    car_only: bool,
    fade_in_ms: u32,
    fade_out_ms: u32,
    /// How loud, 0 to 100, until the player sets it in the game.
    volume: u32,
    /// The page that played last is opened at the start, not `url`.
    resume: bool,
    /// Which of the title's own sounds are silent while the stereo plays
    /// in a vehicle (`crate::streams`): its radio's.
    hush: Rule,
    /// The title's streams are listed in the log (`crate::streams`).
    census: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            url: "https://music.youtube.com/".into(),
            height: 0.62,
            shape: 0.5625,
            at: (0.96, 0.86),
            screen: SCREEN,
            car_only: true,
            fade_in_ms: 700,
            fade_out_ms: 1200,
            volume: 70,
            resume: true,
            hush: HUSH,
            census: false,
        }
    }
}

/// The title's streams that carry its own radio, in build 1.0.2.1
/// (`crate::streams`): silent while the stereo plays in a vehicle. The
/// census of 2026-12-14 (`LARP_AUDIO_CENSUS=1`): the title decodes some
/// hundred Opus streams at a time, nearly all mono at about 30 kbit/s and
/// two to four seconds long (effects, speech, engines), and no XMA in the
/// open world. Music is the exception, one stereo stream that lasts: the
/// front screens' (128 kbit/s) and, from the moment a station is picked
/// on the wheel, the radio's (128 kbit/s for songs, about 66 for talk).
/// So the rule is the stereo Opus streams; in a vehicle that also takes a
/// mission's score, which is music under the stereo's too.
const HUSH: Rule = Rule(Rule::OPUS_STEREO);
/// How long after the stereo last played the title's radio stays silent.
const HUSH_KEPT: Duration = Duration::from_secs(4);

/// The texture the title draws its phone's screen into, in build 1.0.2.1:
/// the one target of this size in a frame (8-bit sRGB colour), drawn while
/// the phone is in the hand.
const SCREEN: (u32, u32) = (512, 1024);

const INI_HEAD: &str = "\
; Moonshine Tube: YouTube and YouTube Music in the game.
;   The car's stereo plays by itself when you get in a vehicle: what played last, or the first thing on the page.
;   F2        the stereo off / on        Ctrl+F2 next track, Shift+F2 previous
;             with the vehicle menu (the radio wheel) open, on the pad (and the keys bound to these buttons):
;             Y next track   hold Y: off / on   D-pad up / down or the mouse's wheel: louder / quieter
;             The game's own radio is silent while the stereo plays, and back when it is off.
;   F3        the page on the phone in your hand (pad: click the right stick), or over the frame with no phone out
;             mouse / left stick: pointer   click / A: tap   wheel / D-pad: scroll   B: back   X: play / pause   LB RB: skip
;             to search: tap the page's search field; a keyboard comes up on the phone: tap its keys with the pointer
;             (D-pad: key to key   X: rub out   Y: space   B: keyboard away), or just type on the PC's keyboard
;             (Escape puts the keyboard away)
;   F4        the browser's window on the desktop, to sign in or pick something
; Read at the start of the game.
";

impl Config {
    fn ini(&self) -> String {
        format!(
            "{INI_HEAD}\n\
             ; The page the browser opens with.\n\
             url = {}\n\
             ; At the start, open the page that played last (on) or always the page above (off).\n\
             resume = {}\n\
             ; How loud, 0 to 100, until you set it in the game (the game's setting is kept in last.txt).\n\
             volume = {}\n\
             ; Heard only while in a vehicle or while the phone's page shows (on), or everywhere (off).\n\
             car_only = {}\n\
             ; The game's own radio while the stereo plays in a vehicle: silent, or heard (both play).\n\
             game_radio = {}\n\
             ; Fades when getting in and out, in milliseconds.\n\
             fade_in_ms = {}\n\
             fade_out_ms = {}\n\
             ; The texture the game draws its phone's screen into, in texels (off: never drawn on the phone itself).\n\
             phone_screen = {}\n\
             ; The page over the frame, with no phone in the hand: its height as a part of the screen's,\n\
             ; its width over its height, and where it stands (0 = left / top edge, 1 = right / bottom edge).\n\
             phone_height = {}\n\
             phone_shape = {}\n\
             phone_x = {}\n\
             phone_y = {}\n",
            self.url,
            if self.resume { "on" } else { "off" },
            self.volume,
            if self.car_only { "on" } else { "off" },
            if self.hush == Rule::NONE { "heard" } else { "silent" },
            self.fade_in_ms,
            self.fade_out_ms,
            if self.screen.0 == 0 { "off".into() } else { format!("{}x{}", self.screen.0, self.screen.1) },
            self.height,
            self.shape,
            self.at.0,
            self.at.1,
        )
    }

    fn parse(text: &str) -> Config {
        let mut c = Config::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with([';', '#']) {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            let part = |low: f32, high: f32| value.parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v.clamp(low, high));
            match key.trim() {
                "url" if value.starts_with("https://") => c.url = value.into(),
                "car_only" => c.car_only = !matches!(value, "off" | "0" | "false" | "no"),
                "resume" => c.resume = !matches!(value, "off" | "0" | "false" | "no"),
                "volume" => c.volume = value.parse().unwrap_or(c.volume).min(100),
                "game_radio" => {
                    c.hush = match value {
                        "silent" | "on" => HUSH,
                        "heard" | "off" => Rule::NONE,
                        words => Rule::parse(words).unwrap_or(c.hush),
                    }
                }
                "audio_census" => c.census = matches!(value, "on" | "1" | "true" | "yes"),
                "fade_in_ms" => c.fade_in_ms = value.parse().unwrap_or(c.fade_in_ms).min(10_000),
                "fade_out_ms" => c.fade_out_ms = value.parse().unwrap_or(c.fade_out_ms).min(10_000),
                "phone_screen" => {
                    let side = |s: &str| s.trim().parse::<u32>().ok().filter(|v| (64..=8192).contains(v));
                    c.screen = match value.split_once(['x', 'X']) {
                        Some((w, h)) => side(w).zip(side(h)).unwrap_or(c.screen),
                        None if matches!(value, "off" | "0" | "no") => (0, 0),
                        None => c.screen,
                    };
                }
                "phone_height" => c.height = part(0.2, 1.0).unwrap_or(c.height),
                "phone_shape" => c.shape = part(0.3, 2.0).unwrap_or(c.shape),
                "phone_x" => c.at.0 = part(0.0, 1.0).unwrap_or(c.at.0),
                "phone_y" => c.at.1 = part(0.0, 1.0).unwrap_or(c.at.1),
                _ => {}
            }
        }
        c
    }

    /// The options of `tube.ini` in `folder`, which is written with the
    /// defaults if it is not there.
    fn load(folder: &Path) -> Config {
        let path = folder.join("tube.ini");
        match std::fs::read_to_string(&path) {
            Ok(text) => Config::parse(&text),
            Err(_) => {
                let c = Config::default();
                let _ = std::fs::create_dir_all(folder);
                if let Err(e) = std::fs::write(&path, c.ini()) {
                    tracing::warn!("tube: {} not written: {e}", path.display());
                }
                c
            }
        }
    }

    /// The picture's size in pixels for an output of `output` pixels: even
    /// sides, within what the helper's pictures may be.
    fn picture(&self, output: (u32, u32)) -> (u32, u32) {
        let height = ((output.1 as f32 * self.height) as u32).clamp(240, MAX_SIDE.min(output.1.max(240)));
        let width = ((height as f32 * self.shape) as u32).clamp(160, MAX_SIDE.min(output.0.max(160)));
        (width & !1, height & !1)
    }
}

/// The helper's picture for a phone's screen of `screen` texels: the
/// screen's own size, or the largest whole part of it the helper makes, and
/// how many times over each of its texels is then written.
fn screen_picture(screen: (u32, u32)) -> ((u32, u32), u32) {
    let times = screen.0.max(screen.1).div_ceil(MAX_SIDE).max(1);
    ((screen.0 / times, screen.1 / times), times)
}

/// What is kept from one run to the next, in `last.txt` beside the
/// options: the page that played last and how loud the player set it.
#[derive(Debug, Clone, Default, PartialEq)]
struct Kept {
    url: Option<String>,
    volume: Option<u32>,
}

impl Kept {
    fn parse(text: &str) -> Kept {
        let mut kept = Kept::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            match key.trim() {
                "url" if resumable(value) => kept.url = Some(value.into()),
                "volume" => kept.volume = value.parse::<u32>().ok().map(|v| v.min(100)),
                _ => {}
            }
        }
        kept
    }

    fn text(&self) -> String {
        let mut text = String::from("; Moonshine Tube: what the game keeps from one run to the next.\n");
        if let Some(url) = &self.url {
            text.push_str(&format!("url = {url}\n"));
        }
        if let Some(volume) = self.volume {
            text.push_str(&format!("volume = {volume}\n"));
        }
        text
    }

    fn load(folder: &Path) -> Kept {
        std::fs::read_to_string(folder.join("last.txt")).map(|text| Kept::parse(&text)).unwrap_or_default()
    }

    fn save(&self, folder: &Path) {
        if let Err(e) = std::fs::write(folder.join("last.txt"), self.text()) {
            tracing::debug!("tube: last.txt not written: {e}");
        }
    }
}

/// Whether `url` is a page worth opening again at the next start: one of
/// YouTube's or YouTube Music's that plays something.
fn resumable(url: &str) -> bool {
    url.len() <= 600
        && !url.contains(char::is_whitespace)
        && ["https://music.youtube.com/watch?", "https://m.youtube.com/watch?", "https://www.youtube.com/watch?"]
            .iter()
            .any(|start| url.starts_with(start))
}

/// What a key, a button or a click asked for; the tube's thread does it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ask {
    Stereo,
    Next,
    Previous,
    /// Louder by so many parts in a hundred (quieter: negative).
    Volume(i32),
    Phone,
    Window,
    /// The focus off the page's field: its keyboard goes.
    Blur,
    /// A tap at a point of the picture, each 0 to 1.
    Tap(f32, f32),
    /// A tap where the pointer is.
    TapPointer,
    /// Wheel steps, down positive.
    Scroll(f32),
    Back,
    Toggle,
    /// Typed into the page's field: a character, a key by the helper's name.
    Text(char),
    Key(&'static str),
}

static RUNNING: AtomicBool = AtomicBool::new(false);
/// The page shows: on the phone's screen or over the frame.
static PHONE: AtomicBool = AtomicBool::new(false);
/// The page shows on the screen of the phone in the player's hand: the
/// mouse and the pad are the page's.
static ON_SCREEN: AtomicBool = AtomicBool::new(false);
/// The page shows on the phone in the hand and a field of it has the focus:
/// the keyboard is the page's.
static TYPING: AtomicBool = AtomicBool::new(false);
/// The page on the phone in the hand shows its keyboard.
static KEYS: AtomicBool = AtomicBool::new(false);
/// The phone is in the player's hand (the page may be opened on it).
static PHONE_OUT: AtomicBool = AtomicBool::new(false);
/// A wheel is open in a vehicle: the stereo's buttons are its own.
static WHEEL: AtomicBool = AtomicBool::new(false);
/// `Y` went down with the wheel open: when, and whether it has been held
/// long enough to turn the stereo off or on ([`HOLD`]).
static Y_DOWN: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
/// How long `Y` is held to turn the stereo off or on; let go sooner, it
/// is the next track.
const HOLD: Duration = Duration::from_millis(450);
/// The buttons pressed while the wheel was open, or held while the page
/// was on the phone, and not let go since: the tube's, not the title's,
/// until they are (a button held from before the wheel opened, such as the
/// one that holds it open, stays the title's).
static WHEEL_OWN: AtomicU32 = AtomicU32::new(0);
/// Until when the pad's presses are passed over ([`SETTLE`]).
static SETTLING: Mutex<Option<Instant>> = Mutex::new(None);
static ASKED: Mutex<Vec<Ask>> = Mutex::new(Vec::new());
/// The picture's left, top, right and bottom as parts of the output, while
/// it shows over the frame.
static PLACE: Mutex<Option<[f32; 4]>> = Mutex::new(None);
/// The pointer on the phone's page.
struct Pointer {
    at: (f32, f32),
    moved: Option<Instant>,
    /// Scrolling the pad's D-pad has asked for and the thread has not sent.
    scroll: f32,
    /// The pad's last poll.
    polled: Option<Instant>,
    /// When a D-pad direction held over the keyboard steps again.
    step: Option<Instant>,
}
static POINTER: Mutex<Pointer> = Mutex::new(Pointer { at: (0.5, 0.5), moved: None, scroll: 0.0, polled: None, step: None });
/// The pad's buttons at its last poll.
static PAD_HELD: AtomicU32 = AtomicU32::new(0);

fn ask(what: Ask) {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).push(what);
}

fn pointer() -> std::sync::MutexGuard<'static, Pointer> {
    POINTER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Moves the pointer by parts of the page's width and height.
fn move_pointer(dx: f32, dy: f32) {
    let mut p = pointer();
    p.at = ((p.at.0 + dx).clamp(0.0, 1.0), (p.at.1 + dy).clamp(0.0, 1.0));
    p.moved = Some(Instant::now());
}

/// The pointer at `at`, one key on over the page's keyboard: `dx` and `dy`
/// are -1, 0 or 1, and `dy` goes first. From above the keyboard, down goes
/// onto its first row; from its first row, up goes off it, back to the page.
fn key_step(at: (f32, f32), dx: i32, dy: i32) -> (f32, f32) {
    let rows = KEY_CENTRES.len();
    let height = (1.0 - KEYS_TOP) / rows as f32;
    let middle = |row: usize| KEYS_TOP + (row as f32 + 0.5) * height;
    let nearest = |row: usize, x: f32| {
        KEY_CENTRES[row].iter().copied().min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs())).unwrap_or(x)
    };
    if at.1 < KEYS_TOP {
        return if dy > 0 {
            (nearest(0, at.0), middle(0))
        } else {
            ((at.0 + dx as f32 * 0.1).clamp(0.0, 1.0), (at.1 + dy as f32 * 0.08).clamp(0.0, 1.0))
        };
    }
    let row = (((at.1 - KEYS_TOP) / height) as usize).min(rows - 1);
    if dy < 0 && row == 0 {
        return (at.0, KEYS_TOP - 0.06);
    }
    if dy != 0 {
        let to = if dy < 0 { row - 1 } else { (row + 1).min(rows - 1) };
        return (nearest(to, at.0), middle(to));
    }
    let keys = KEY_CENTRES[row];
    let here = nearest(row, at.0);
    let i = keys.iter().position(|&c| c == here).unwrap_or(0);
    let to = if dx < 0 { i.saturating_sub(1) } else { (i + 1).min(keys.len() - 1) };
    (keys[to], middle(row))
}

/// For the windows' message handler, before anything else sees `message`:
/// true when it was the tube's (a key of its own, a click or the wheel on
/// the phone's page) and goes no further.
pub fn window_message(hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> bool {
    if !RUNNING.load(Relaxed) {
        return false;
    }
    match message {
        WM_KEYDOWN => {
            let repeat = lparam & (1 << 30) != 0;
            // SAFETY: plain queries of the keyboard's state.
            let held = |vk| unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) } < 0;
            let what = match wparam {
                VK_F2 if held(VK_CONTROL) => Ask::Next,
                VK_F2 if held(VK_SHIFT) => Ask::Previous,
                VK_F2 => Ask::Stereo,
                VK_F3 => Ask::Phone,
                VK_F4 => Ask::Window,
                _ if TYPING.load(Relaxed) => return typed(wparam, lparam),
                _ => return false,
            };
            if !repeat {
                ask(what);
            }
            true
        }
        // Characters the window's own translation makes of the keys above.
        WM_CHAR if TYPING.load(Relaxed) => true,
        // On the phone in the hand: the pointer's.
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if ON_SCREEN.load(Relaxed) => {
            ask(Ask::TapPointer);
            true
        }
        WM_LBUTTONUP if ON_SCREEN.load(Relaxed) => true,
        WM_MOUSEWHEEL if ON_SCREEN.load(Relaxed) => {
            ask(Ask::Scroll(-f32::from((wparam >> 16) as u16 as i16) / 120.0));
            true
        }
        // With a wheel open in a vehicle: the stereo's volume.
        WM_MOUSEWHEEL if WHEEL.load(Relaxed) => {
            ask(Ask::Volume(if (wparam >> 16) as u16 as i16 > 0 { 5 } else { -5 }));
            true
        }
        // Over the frame: the cursor's, while it is free.
        WM_LBUTTONDOWN | WM_MOUSEWHEEL if PHONE.load(Relaxed) && !host::mouse_captured() => {
            if message == WM_MOUSEWHEEL {
                ask(Ask::Scroll(-f32::from((wparam >> 16) as u16 as i16) / 120.0));
                return true;
            }
            let Some([left, top, right, bottom]) = *PLACE.lock().unwrap_or_else(|e| e.into_inner()) else { return false };
            let mut client = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 };
            // SAFETY: the window this message is for, on its thread.
            if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client) } == 0
                || client.right <= 0
                || client.bottom <= 0
            {
                return false;
            }
            let x = f32::from(lparam as u16 as i16) / client.right as f32;
            let y = f32::from((lparam >> 16) as u16 as i16) / client.bottom as f32;
            if x < left || x >= right || y < top || y >= bottom {
                return false;
            }
            ask(Ask::Tap((x - left) / (right - left), (y - top) / (bottom - top)));
            true
        }
        _ => false,
    }
}

/// A key went down while a field of the phone's page has the focus: it is
/// typed there (a character by the keyboard's layout, or the key itself).
/// True when the key was the page's; the function keys and the like are not.
fn typed(vk: usize, lparam: isize) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardState, ToUnicode};
    if vk == 0x1B {
        // Escape: the keyboard goes, and the keys are the game's again.
        ask(Ask::Blur);
        return true;
    }
    let key = match vk {
        0x08 => Some("Backspace"),
        0x09 => Some("Tab"),
        0x0D => Some("Enter"),
        0x20 => Some("Space"),
        0x25 => Some("ArrowLeft"),
        0x26 => Some("ArrowUp"),
        0x27 => Some("ArrowRight"),
        0x28 => Some("ArrowDown"),
        _ => None,
    };
    if let Some(key) = key {
        ask(Ask::Key(key));
        return true;
    }
    // Shift, Control, Alt and the like: held for the characters, not typed.
    if matches!(vk, 0x10..=0x14 | 0x5B | 0x5C | 0x90 | 0x91 | 0xA0..=0xA5) {
        return true;
    }
    // The function keys stay the game's and the layer's.
    if (0x70..=0x87).contains(&vk) {
        return false;
    }
    let mut keys = [0u8; 256];
    let mut out = [0u16; 8];
    // SAFETY: plain queries on the window's thread; the buffers are as long
    // as said. Flag 4: the keyboard's dead-key state is left as it is.
    let n = unsafe {
        if GetKeyboardState(keys.as_mut_ptr()) == 0 {
            return true;
        }
        ToUnicode(vk as u32, ((lparam >> 16) & 0xFF) as u32, keys.as_ptr(), out.as_mut_ptr(), out.len() as i32, 4)
    };
    if n > 0 {
        for c in char::decode_utf16(out[..n as usize].iter().copied()).flatten().filter(|c| !c.is_control()) {
            ask(Ask::Text(c));
        }
    }
    true
}

/// Whether the keyboard is the phone's page's: the title gets no keys.
pub(crate) fn typing() -> bool {
    TYPING.load(Relaxed)
}

/// The mouse moved by `dx`, `dy` counts while the look holds it: true when
/// the motion was the phone's pointer's and is not the look's.
pub(crate) fn mouse(dx: i32, dy: i32) -> bool {
    if !ON_SCREEN.load(Relaxed) {
        return false;
    }
    // The page is about twice as tall as wide: a count moves the pointer as
    // far down as across.
    move_pointer(dx as f32 / MOUSE_COUNTS, dy as f32 / (MOUSE_COUNTS * 2.0));
    true
}

/// What of a poll is the tube's and not the title's: buttons, and with
/// `page` the left stick and the triggers too (the page on the phone has
/// the pad, and the mouse's buttons, to itself).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Taken {
    pub(crate) buttons: u32,
    pub(crate) page: bool,
}

/// A poll of the pad as the title would get it (the host's pads joined,
/// with what the keyboard's bindings press): the buttons held and the left
/// stick (up positive). Gives what of it is the tube's.
pub(crate) fn pad(buttons: u32, left: (f32, f32)) -> Taken {
    use button::*;
    if !RUNNING.load(Relaxed) {
        return Taken::default();
    }
    let now = Instant::now();
    let mut pressed = buttons & !PAD_HELD.swap(buttons, Relaxed);
    if SETTLING.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|until| now < until) {
        pressed = 0;
    }
    let mut own = WHEEL_OWN.load(Relaxed) & buttons;
    let mut y_down = Y_DOWN.lock().unwrap_or_else(|e| e.into_inner());
    if ON_SCREEN.load(Relaxed) {
        *y_down = None;
        let keys = KEYS.load(Relaxed);
        let mut p = pointer();
        let dt = p.polled.map_or(0.0, |at| now.duration_since(at).as_secs_f32().min(0.1));
        p.polled = Some(now);
        let reach = (left.0 * left.0 + left.1 * left.1).sqrt();
        if reach > 0.2 {
            // Past the dead zone, faster the further the stick is held.
            let speed = (reach - 0.2) / 0.8 * dt / STICK_ACROSS_S / reach;
            p.at = ((p.at.0 + left.0 * speed).clamp(0.0, 1.0), (p.at.1 - left.1 * speed * 0.5).clamp(0.0, 1.0));
            p.moved = Some(now);
        }
        let dpad = buttons & (UP | DOWN | LEFT | RIGHT);
        if keys {
            // Over the keyboard the D-pad steps from key to key, again
            // while it is held.
            let step = if pressed & dpad != 0 {
                p.step = Some(now + STEP_AFTER);
                pressed & dpad
            } else if dpad != 0 && p.step.is_some_and(|at| now >= at) {
                p.step = Some(now + STEP_EVERY);
                dpad
            } else {
                0
            };
            if dpad == 0 {
                p.step = None;
            }
            if step != 0 {
                let dy = i32::from(step & DOWN != 0) - i32::from(step & UP != 0);
                let dx = if dy != 0 { 0 } else { i32::from(step & RIGHT != 0) - i32::from(step & LEFT != 0) };
                p.at = key_step(p.at, dx, dy);
                p.moved = Some(now);
            }
        } else {
            p.step = None;
            if buttons & (UP | DOWN) != 0 {
                p.scroll += if buttons & DOWN != 0 { PAD_SCROLL } else { -PAD_SCROLL } * dt;
            }
        }
        drop(p);
        let asks: &[(u32, Ask)] = if keys {
            &[
                (A, Ask::TapPointer),
                (B, Ask::Blur),
                (X, Ask::Key("Backspace")),
                (Y, Ask::Key("Space")),
                (MENU, Ask::Key("Enter")),
                (RIGHT_STICK, Ask::Phone),
            ]
        } else {
            &[
                (A, Ask::TapPointer),
                (B, Ask::Back),
                (X, Ask::Toggle),
                (LEFT_SHOULDER, Ask::Previous),
                (RIGHT_SHOULDER, Ask::Next),
                (RIGHT_STICK, Ask::Phone),
                (MENU, Ask::Phone),
            ]
        };
        for &(bit, what) in asks {
            if pressed & bit != 0 {
                ask(what);
            }
        }
        // What is held when the page closes (the button that closed it)
        // stays the tube's until it is let go.
        let page = MENU | A | B | X | Y | UP | DOWN | LEFT | RIGHT | LEFT_SHOULDER | RIGHT_SHOULDER | RIGHT_STICK;
        own |= buttons & page;
        WHEEL_OWN.store(own, Relaxed);
        return Taken { buttons: page | own, page: true };
    }
    pointer().polled = None;
    let mut taken = 0;
    if PHONE_OUT.load(Relaxed) {
        if pressed & RIGHT_STICK != 0 {
            ask(Ask::Phone);
        }
        taken = RIGHT_STICK;
    } else if WHEEL.load(Relaxed) {
        // The title's vehicle menu has the right stick, the bumpers, A, X
        // and the right stick's click; the stereo has Y and the D-pad's up
        // and down.
        own |= pressed & (Y | UP | DOWN);
        for (bit, what) in [(UP, Ask::Volume(10)), (DOWN, Ask::Volume(-10))] {
            if pressed & bit != 0 {
                ask(what);
            }
        }
        if pressed & Y != 0 {
            *y_down = Some((now, false));
        }
    }
    // A Y that went down in the wheel: held, the stereo off or on; let go
    // before that, the next track (wherever the wheel is by then).
    match *y_down {
        Some((since, false)) if buttons & Y != 0 => {
            if now.duration_since(since) >= HOLD {
                *y_down = Some((since, true));
                ask(Ask::Stereo);
            }
        }
        Some((_, held)) if buttons & Y == 0 => {
            *y_down = None;
            if !held {
                ask(Ask::Next);
            }
        }
        _ => {}
    }
    WHEEL_OWN.store(own, Relaxed);
    Taken { buttons: taken | own, page: false }
}

/// `s` as the panels' font has it (ASCII), cut to `most` characters.
fn plain(s: &str, most: usize) -> String {
    let s: String = s.chars().map(|c| if c == '\u{2019}' { '\'' } else { c }).filter(|c| (' '..='~').contains(c)).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.len() > most { format!("{}..", s[..most.saturating_sub(2)].trim_end()) } else { s }
}

/// A note at the top of the screen: a heading and a line under it.
fn note(head: &str, line: &str) {
    let (head, line) = (plain(head, 58), plain(line, 58));
    let mut rows = vec![Row { band: Band::Title, spans: vec![Span { column: 1, text: head, tone: Tone::Heading }] }];
    if !line.is_empty() {
        rows.push(Row { band: Band::Plain, spans: vec![Span { column: 1, text: line, tone: Tone::Text }] });
    }
    overlay::show_note(Panel { columns: 60, rows });
}

/// Minutes and seconds.
fn clock(seconds: f32) -> String {
    let s = seconds.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The stereo's card's width, in the panels' columns.
const CARD: u16 = 54;

/// The stereo's card: what plays (`seconds` into it), how loud, and with
/// `wheel` what the buttons do.
fn card(state: &State, seconds: f32, stereo: bool, volume: u32, wheel: bool, keyboard: bool) -> Panel {
    let span = |column: u16, text: String, tone: Tone| Span { column, text, tone };
    let site = if state.url.contains("music.youtube") { "YouTube Music" } else { "YouTube" };
    let right = |text: &str| CARD.saturating_sub(text.len() as u16 + 1);
    let level = if stereo { format!("vol {volume}%") } else { "off".into() };
    let mut rows = vec![Row {
        band: Band::Title,
        spans: vec![span(1, "YOUTUBE STEREO".into(), Tone::Heading), span(right(&level), level, if stereo { Tone::Dim } else { Tone::Later })],
    }];
    // A head row's first span is twice the size: half the columns.
    let most = usize::from(CARD / 2 - 2);
    let (title, under) = if !state.loaded {
        (if stereo { "Starting..." } else { "Nothing picked yet" }.to_string(), format!("the first thing on {site}"))
    } else if state.ad {
        ("Advert".to_string(), site.to_string())
    } else {
        let title = plain(&state.title, most);
        let artist = plain(&state.artist, 34);
        (if title.is_empty() { "Untitled".into() } else { title }, if artist.is_empty() { site.into() } else { artist })
    };
    rows.push(Row { band: Band::Head, spans: vec![span(1, title, if stereo { Tone::Text } else { Tone::Dim })] });
    let mut under = vec![span(1, under, Tone::Value)];
    if state.loaded && state.duration > 0.0 {
        let time = format!("{} / {}", clock(seconds.min(state.duration)), clock(state.duration));
        under.push(span(right(&time), time, Tone::Dim));
    } else if state.loaded && !state.playing {
        under.push(span(right("paused"), "paused".into(), Tone::Dim));
    }
    rows.push(Row { band: Band::Plain, spans: under });
    if state.loaded && state.duration > 0.0 {
        let done = ((seconds / state.duration).clamp(0.0, 1.0) * 65_535.0) as u16;
        rows.push(Row { band: Band::Meter { parts: vec![(done, [255, 48, 64])], mark: None, thick: 3 }, spans: vec![] });
    }
    if wheel {
        rows.push(Row { band: Band::Rule, spans: vec![] });
        let hints = if keyboard {
            [
                if stereo { "F2 off    Ctrl+F2 next    Shift+F2 previous" } else { "F2 on" },
                "Mouse wheel: louder / quieter    F3: YouTube on the phone",
            ]
        } else {
            [
                if stereo { "Y next    Hold Y: off    D-pad up / down: louder / quieter" } else { "Hold Y: on" },
                "Phone out, click the right stick: YouTube on the phone",
            ]
        };
        for hint in hints {
            rows.push(Row { band: Band::Plain, spans: vec![span(1, hint.into(), Tone::Dim)] });
        }
        if stereo {
            rows.push(Row { band: Band::Plain, spans: vec![span(1, "Game radio: pick Radio Off on the wheel to hear only this".into(), Tone::Dim)] });
        }
    }
    Panel { columns: CARD, rows }
}

/// Starts the tube if its helper is beside the executable, whatever
/// started the game (`LARP_TUBE=0`: not; `LARP_TUBE=1` with no helper is
/// said). Call once, when the title is about to run.
pub fn start() {
    let asked = std::env::var("LARP_TUBE").ok().map(|v| v.trim() == "1");
    if asked == Some(false) {
        return;
    }
    let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) else { return };
    let exe = dir.join("vodka-tube.exe");
    if !exe.is_file() {
        if asked == Some(true) {
            tracing::warn!("tube: LARP_TUBE=1, but there is no {}: off", exe.display());
        }
        return;
    }
    // `LARP_TUBE_DIR`: another folder for the options, the browser's profile
    // and what is kept (test runs, apart from the player's own).
    let folder = std::env::var_os("LARP_TUBE_DIR").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| dir.join("tube"));
    let config = Config::load(&folder);
    tracing::info!(?config, "tube: on (F2 stereo, Ctrl/Shift+F2 next/previous, F3 phone, F4 browser window)");
    let spawned = std::thread::Builder::new().name("larp tube".into()).spawn(move || run(config, exe, folder));
    if let Err(e) = spawned {
        tracing::warn!("tube: no thread: {e}: off");
    }
}

/// The page's picture `from` (`size` BGRA texels) as the phone's screen
/// shows it, into `to`: each texel `times` over, and the pointer drawn at
/// `pointer` (parts of the page) if there is one.
fn compose(from: &[u8], size: (u32, u32), times: u32, pointer: Option<(f32, f32)>, to: &mut Vec<u8>) {
    let (w, h, k) = (size.0 as usize, size.1 as usize, times.max(1) as usize);
    let (ow, oh) = (w * k, h * k);
    to.clear();
    if k == 1 {
        to.extend_from_slice(&from[..w * h * 4]);
    } else {
        to.resize(ow * oh * 4, 0);
        for y in 0..oh {
            let row = &from[(y / k) * w * 4..(y / k + 1) * w * 4];
            let out = &mut to[y * ow * 4..(y + 1) * ow * 4];
            for (x, texel) in out.chunks_exact_mut(4).enumerate() {
                texel.copy_from_slice(&row[(x / k) * 4..(x / k) * 4 + 4]);
            }
        }
    }
    let Some((px, py)) = pointer else { return };
    // A white disc with a dark rim, a fortieth of the page's width in radius.
    let radius = (ow as f32 / 40.0).max(4.0);
    let (cx, cy) = (px * (ow - 1) as f32, py * (oh - 1) as f32);
    let reach = radius.ceil() as i32 + 1;
    for y in (cy as i32 - reach).max(0)..=(cy as i32 + reach).min(oh as i32 - 1) {
        for x in (cx as i32 - reach).max(0)..=(cx as i32 + reach).min(ow as i32 - 1) {
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            if d > radius {
                continue;
            }
            let texel = &mut to[(y as usize * ow + x as usize) * 4..][..4];
            let shade: u32 = if d > radius * 0.72 { 24 } else { 250 };
            // Three parts in four the pointer's, one the page's.
            for c in &mut texel[..3] {
                *c = ((u32::from(*c) + 3 * shade) / 4) as u8;
            }
        }
    }
}

fn run(config: Config, exe: PathBuf, folder: PathBuf) {
    use crate::modules::gameinput::{LastInput, last_input};
    let mut size = config.picture((1920, 1080));
    // `LARP_TUBE_MUTED=1`: no sound at all (unattended test runs).
    let silent = std::env::var("LARP_TUBE_MUTED").is_ok_and(|v| v.trim() == "1");
    let mut kept = Kept::load(&folder);
    let mut volume = kept.volume.unwrap_or(config.volume);
    let first = kept.url.clone().filter(|_| config.resume).unwrap_or_else(|| config.url.clone());
    // The browser starts with its sound off and has it only while the tube
    // is to be heard: what a page starts by itself in between is not.
    let helper = match Helper::start(&exe, &folder.join("profile"), size, true, &first, |line| tracing::info!("tube: helper: {line}")) {
        Ok(helper) => helper,
        Err(e) => {
            tracing::warn!("tube: {} did not start: {e}: off", exe.display());
            return;
        }
    };
    tracing::info!(page = %first, volume, "tube: the browser is started");
    RUNNING.store(true, Relaxed);
    larp_gpu::phone::look_for(config.screen.0, config.screen.1);
    let seat_known = crate::vehicle::seat_known();
    if !seat_known && config.car_only {
        tracing::warn!("tube: the seat is not known in this run (vehicle controls are off): heard everywhere");
    }
    // `LARP_AUDIO_CENSUS=1` lists the title's streams in the log, and
    // `LARP_TUBE_HUSH=<rule>` tries another rule for its radio's.
    let census = config.census || std::env::var("LARP_AUDIO_CENSUS").is_ok_and(|v| v.trim() == "1");
    streams::set_census(census);
    let rule = std::env::var("LARP_TUBE_HUSH").ok().and_then(|words| Rule::parse(&words)).unwrap_or(config.hush);
    let mut hushing = false;
    let mut played: Option<Instant> = None;
    let mut counted = Instant::now();
    let mut stereo = true;
    // What the helper was last told to do, and when; whether the browser
    // has its sound, and when it loses it after a fade out.
    let mut heard = false;
    let mut told = Instant::now();
    let mut sounding = false;
    let mut mute_at: Option<Instant> = None;
    // With nothing picked: when the page was last asked to start
    // something, and how many times so far.
    let mut started = Instant::now();
    let mut starts = 0u32;
    let mut seated: Option<Instant> = None;
    let mut seat_checked = Instant::now() - Duration::from_secs(1);
    let mut wheel = false;
    let mut pictures: Option<Pictures> = None;
    // The helper's last picture, and what the phone's screen shows of it.
    let mut buffer = Vec::new();
    let mut picture: Option<(u32, u32)> = None;
    let mut composed = Vec::new();
    let mut pointer_drawn: Option<(f32, f32)> = None;
    let mut output = None;
    // Where the page was last drawn: over the frame, on the phone's screen.
    let mut drawn = false;
    let mut on_screen = false;
    // At the top of the screen: the stereo's card (until then, or while a
    // wheel is open), else a note.
    let mut card_until: Option<Instant> = None;
    let mut card_shown: Option<Panel> = None;
    let mut note_until: Option<Instant> = None;
    let mut title = String::new();
    // The page's state as last heard: its count, where its track stood then.
    let mut changes = u64::MAX;
    let mut stood = (0.0f32, Instant::now());
    let mut logged = (false, false, false, String::new(), String::new());
    let mut page = String::new();
    loop {
        if helper.gone() {
            tracing::warn!("tube: the helper ended: off");
            break;
        }
        let now = Instant::now();
        let (state, count) = helper.state();
        if count != changes {
            changes = count;
            stood = (state.seconds, now);
            let seen = (state.playing, state.loaded, state.ad, state.title.clone(), state.url.clone());
            if seen != logged {
                tracing::info!(playing = seen.0, loaded = seen.1, advert = seen.2, title = %seen.3, url = %seen.4, "tube: the page");
                logged = seen;
            }
            if state.url != page {
                // Another page: as loud as the last, and the one to open
                // again at the next start if it plays something.
                page = state.url.clone();
                helper.send(&format!("volume {volume}"));
                if resumable(&page) && kept.url.as_deref() != Some(page.as_str()) {
                    kept.url = Some(page.clone());
                    kept.save(&folder);
                }
            }
        }
        let seconds = if state.playing { stood.0 + now.duration_since(stood.1).as_secs_f32() } else { stood.0 };
        let screen = larp_gpu::phone::screen();
        PHONE_OUT.store(screen.is_some(), Relaxed);

        // In a vehicle or not, and a wheel open in it or not.
        if now.duration_since(seat_checked) >= Duration::from_millis(100) {
            seat_checked = now;
            let in_seat = seat_known && crate::vehicle::seat() != crate::vehicle::Seat::None;
            if !seat_known || in_seat {
                seated = Some(now);
            }
            // While a wheel is open the stereo's card shows and the
            // stereo's buttons are its own.
            wheel = in_seat && host::wheel_open();
            WHEEL.store(wheel, Relaxed);
        }
        let in_car = seated.is_some_and(|at| now.duration_since(at) < SEAT_GRACE);
        let window = helper.shown();
        // The stereo plays by itself: in the car, with nobody picking on the page.
        let car = stereo && (!config.car_only || in_car);
        let alone = !PHONE.load(Relaxed) && !window;

        for what in std::mem::take(&mut *ASKED.lock().unwrap_or_else(|e| e.into_inner())) {
            match what {
                Ask::Stereo => {
                    stereo = !stereo;
                    tracing::info!(stereo, "tube: the stereo is turned");
                    card_until = Some(now + NOTE);
                }
                Ask::Next | Ask::Previous => {
                    if !state.loaded && car && alone {
                        started = now;
                        helper.send(&format!("start {}", config.fade_in_ms));
                    } else {
                        helper.send(if what == Ask::Next { "next" } else { "prev" });
                    }
                }
                Ask::Volume(by) => {
                    volume = (volume as i32 + by).clamp(0, 100) as u32;
                    helper.send(&format!("volume {volume}"));
                    kept.volume = Some(volume);
                    kept.save(&folder);
                    card_until = Some(now + NOTE);
                }
                Ask::Phone => {
                    let on = !PHONE.load(Relaxed);
                    PHONE.store(on, Relaxed);
                    if let Some(p) = pictures.as_mut() {
                        p.rewind();
                    }
                    if on && screen.is_some() {
                        *pointer() = Pointer { at: (0.5, 0.5), moved: Some(now), scroll: 0.0, polled: None, step: None };
                        card_until = None;
                        note(
                            "YouTube",
                            "Mouse / left stick: pointer   click / A: tap   B: back   F3 / R3: close",
                        );
                        note_until = Some(now + NOTE);
                    }
                }
                Ask::Window => {
                    helper.send(if helper.shown() { "hide" } else { "show" });
                }
                Ask::Blur => {
                    helper.send("blur");
                }
                Ask::Tap(x, y) => {
                    helper.send(&format!("tap {x:.4} {y:.4}"));
                }
                Ask::TapPointer => {
                    let mut p = pointer();
                    p.moved = Some(now);
                    let (x, y) = p.at;
                    drop(p);
                    helper.send(&format!("tap {x:.4} {y:.4}"));
                }
                Ask::Scroll(steps) => {
                    helper.send(&format!("scroll {steps:.2}"));
                }
                Ask::Back => {
                    helper.send("back");
                }
                Ask::Toggle => {
                    helper.send("toggle");
                }
                Ask::Text(c) => {
                    helper.send(&format!("text {c}"));
                }
                Ask::Key(name) => {
                    helper.send(&format!("key {name}"));
                }
            }
        }
        // The D-pad's scrolling, a tenth of a step or more at a time.
        let steps = {
            let mut p = pointer();
            if p.scroll.abs() >= 0.1 { std::mem::take(&mut p.scroll) } else { 0.0 }
        };
        if steps != 0.0 {
            helper.send(&format!("scroll {steps:.2}"));
        }

        // Heard or not.
        let mut phone = PHONE.load(Relaxed);
        let alone = !phone && !window;
        let want = helper.ready() && (window || phone || car);
        if want != heard {
            heard = want;
            told = now;
            if want {
                mute_at = None;
                if !silent && !sounding {
                    sounding = true;
                    helper.send("mute 0");
                }
                helper.send(&format!("volume {volume}"));
                if car && alone {
                    // Getting in: something plays, and the card says what.
                    started = now;
                    starts = 1;
                    helper.send(&format!("start {}", config.fade_in_ms));
                    card_until = Some(now + NOTE);
                } else {
                    helper.send(&format!("play {}", config.fade_in_ms));
                }
            } else {
                helper.send(&format!("pause {}", config.fade_out_ms));
                mute_at = Some(now + Duration::from_millis(u64::from(config.fade_out_ms) + 250));
            }
            tracing::info!(heard = want, in_car, phone, window, stereo, loaded = state.loaded, "tube: heard or not");
        } else if !want && state.playing && now.duration_since(told) > Duration::from_millis(config.fade_out_ms.into()) + Duration::from_secs(1) {
            // Something started by itself (the page opened at the start,
            // the next video): not now.
            told = now;
            helper.send("pause 0");
        }
        if mute_at.is_some_and(|at| now >= at) {
            mute_at = None;
            if !want && sounding {
                sounding = false;
                helper.send("mute 1");
            }
        }
        // Nothing picked and nobody picking: the page is asked to start
        // something until it has, and opened afresh if it never does.
        if want && car && alone && !state.loaded {
            if now.duration_since(started) >= START_AGAIN {
                started = now;
                starts += 1;
                if starts % STARTS == 0 {
                    tracing::info!(page = %config.url, "tube: nothing starts on this page: the first page again");
                    helper.send(&format!("nav {}", config.url));
                } else {
                    helper.send(&format!("start {}", config.fade_in_ms));
                }
            }
        } else if state.loaded {
            starts = 0;
        }
        if want && state.playing && !state.ad && state.title != title {
            title = state.title.clone();
            if alone {
                card_until = Some(now + NOTE);
            }
        }

        // The title's own radio is silent while the stereo plays in the car.
        // A gap in the playing (the next track loading, an advert's end)
        // does not bring it back for a moment: only a pause that lasts.
        if state.playing {
            played = Some(now);
        }
        let hush = seat_known
            && stereo
            && in_car
            && heard
            && played.is_some_and(|at| now.duration_since(at) < HUSH_KEPT);
        if hush != hushing {
            hushing = hush;
            streams::hush(if hush { rule } else { Rule::NONE });
            tracing::info!(hush, ?rule, "tube: the game's own radio");
        }
        if census && now.duration_since(counted) >= Duration::from_secs(2) {
            counted = now;
            tracing::info!(seat = ?crate::vehicle::seat(), wheel, hush, "audio census: {}", streams::census());
        }

        // At the top of the screen.
        if card_until.is_some_and(|until| now >= until) {
            card_until = None;
        }
        if wheel || card_until.is_some() {
            let keyboard = !matches!(last_input(), Some(LastInput::Pad | LastInput::PlayStationPad));
            let panel = card(&state, seconds, stereo, volume, wheel, keyboard);
            if card_shown.as_ref() != Some(&panel) {
                // Under the title's vehicle menu, which has the top of the screen.
                if wheel {
                    overlay::show_note_low(panel.clone());
                } else {
                    overlay::show_note(panel.clone());
                }
                card_shown = Some(panel);
            }
            note_until = None;
        } else if card_shown.take().is_some() || note_until.is_some_and(|until| now >= until) {
            overlay::hide_note();
            note_until = None;
        }

        // Seen or not, and where: on the phone in the hand, else over the frame.
        if phone && on_screen && screen.is_none() {
            // The phone was put away with the page on it: the page goes with it.
            PHONE.store(false, Relaxed);
            phone = false;
        }
        let was_on_screen = on_screen;
        on_screen = phone && screen.is_some();
        ON_SCREEN.store(on_screen, Relaxed);
        let typing = on_screen && state.typing;
        if TYPING.swap(typing, Relaxed) && !typing {
            // The key that ended the typing is still down.
            *SETTLING.lock().unwrap_or_else(|e| e.into_inner()) = Some(now + SETTLE);
        }
        let keys = on_screen && state.keys;
        if !KEYS.swap(keys, Relaxed) && keys {
            // The keyboard came up: the pointer onto its middle.
            let mut p = pointer();
            p.at = (0.5, KEYS_TOP + (1.0 - KEYS_TOP) * 0.375);
            p.moved = Some(now);
        }
        if was_on_screen && !on_screen {
            larp_gpu::phone::release();
        }
        if !phone || on_screen {
            if drawn {
                drawn = false;
                overlay::picture::hide();
                *PLACE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        }
        if !phone {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        // The helper's pictures, of the size for where they go.
        let times = match screen {
            Some(screen) if on_screen => {
                let (wanted, times) = screen_picture(screen);
                if wanted != size {
                    size = wanted;
                    helper.send(&format!("size {} {}", size.0, size.1));
                }
                times
            }
            _ => {
                let seen = overlay::picture::output();
                if seen != output {
                    // Another output: pictures of the size for it, and the
                    // last one drawn again.
                    output = seen;
                    if let Some(p) = pictures.as_mut() {
                        p.rewind();
                    }
                }
                let wanted = config.picture(seen.unwrap_or((1920, 1080)));
                if wanted != size {
                    size = wanted;
                    helper.send(&format!("size {} {}", size.0, size.1));
                }
                1
            }
        };
        if was_on_screen != on_screen
            && let Some(p) = pictures.as_mut()
        {
            // The last picture again, where the page shows now.
            p.rewind();
        }
        if pictures.is_none() {
            pictures = helper.pictures();
        }
        let Some(p) = pictures.as_mut() else {
            std::thread::sleep(Duration::from_millis(30));
            continue;
        };
        p.wait(if on_screen { 16 } else { 30 });
        let fresh = match p.read(&mut buffer) {
            Some(read) => {
                picture = Some(read);
                true
            }
            None => false,
        };
        let Some((width, height)) = picture else { continue };
        if on_screen {
            let Some(screen) = screen else { continue };
            if (width * times, height * times) != screen {
                // A picture of the size before: the next one fits.
                continue;
            }
            // The pointer shows for a while after it moved, and all the
            // time the keyboard is up.
            let shown = {
                let p = pointer();
                if keys { Some(p.at) } else { p.moved.filter(|at| now.duration_since(*at) < POINTER_SHOWS).map(|_| p.at) }
            };
            if fresh || shown != pointer_drawn {
                compose(&buffer, (width, height), times, shown, &mut composed);
                if larp_gpu::phone::set(&composed, screen.0, screen.1) {
                    pointer_drawn = shown;
                } else {
                    p.rewind();
                }
            }
        } else if fresh {
            let seen = overlay::picture::output();
            drawn = true;
            if overlay::picture::set(&buffer, width, height, config.at) {
                if let Some((ow, oh)) = seen {
                    let (ow, oh, w, h) = (ow as f32, oh as f32, width as f32, height as f32);
                    let (left, top) = (config.at.0 * (ow - w) / ow, config.at.1 * (oh - h) / oh);
                    *PLACE.lock().unwrap_or_else(|e| e.into_inner()) = Some([left, top, left + w / ow, top + h / oh]);
                }
            } else {
                // Not taken (no present seen yet): this one again.
                p.rewind();
            }
        }
    }
    RUNNING.store(false, Relaxed);
    PHONE.store(false, Relaxed);
    ON_SCREEN.store(false, Relaxed);
    TYPING.store(false, Relaxed);
    KEYS.store(false, Relaxed);
    PHONE_OUT.store(false, Relaxed);
    WHEEL.store(false, Relaxed);
    WHEEL_OWN.store(0, Relaxed);
    streams::hush(Rule::NONE);
    larp_gpu::phone::look_for(0, 0);
    overlay::picture::hide();
    overlay::hide_note();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_written_ini_reads_back_as_the_defaults() {
        let c = Config::default();
        assert_eq!(Config::parse(&c.ini()), c);
        let off = Config { screen: (0, 0), ..Config::default() };
        assert_eq!(Config::parse(&off.ini()), off);
    }

    #[test]
    fn options_are_read_and_kept_in_range() {
        let c = Config::parse(
            "url = https://m.youtube.com/\ncar_only = off\nphone_height = 7\nphone_x=0.25\nfade_out_ms = 99999999\nurl = file:///c:/x\nphone_screen = 512x1024\n",
        );
        assert_eq!(c.url, "https://m.youtube.com/");
        assert!(!c.car_only);
        assert_eq!(c.height, 1.0);
        assert_eq!(c.at.0, 0.25);
        assert_eq!(c.fade_out_ms, 10_000);
        assert_eq!(c.screen, (512, 1024));
        assert_eq!(Config::parse("phone_screen = off").screen, (0, 0));
        assert_eq!(Config::parse("phone_screen = 3x9").screen, Config::default().screen);
    }

    #[test]
    fn the_picture_fits_the_output_and_the_helper() {
        let c = Config::default();
        assert_eq!(c.picture((3840, 2160)), (752, 1338));
        assert_eq!(c.picture((1920, 1080)), (376, 668));
        let tall = Config { height: 1.0, ..Config::default() };
        assert_eq!(tall.picture((3840, 2160)).1, MAX_SIDE);
    }

    #[test]
    fn what_is_kept_reads_back_and_only_pages_that_play_are_kept() {
        let kept = Kept { url: Some("https://music.youtube.com/watch?v=abc&list=RDx".into()), volume: Some(55) };
        assert_eq!(Kept::parse(&kept.text()), kept);
        assert_eq!(Kept::parse("url = https://music.youtube.com/\nvolume = 900\n"), Kept { url: None, volume: Some(100) });
        assert!(resumable("https://m.youtube.com/watch?v=abc"));
        assert!(!resumable("https://example.com/watch?v=abc"));
        assert!(!resumable("https://music.youtube.com/search?q=x"));
    }

    #[test]
    fn the_dpad_steps_from_key_to_key() {
        let height = (1.0 - KEYS_TOP) / 4.0;
        let row = |n: f32| KEYS_TOP + (n + 0.5) * height;
        // From the page above, down onto the first row's nearest key.
        assert_eq!(key_step((0.52, 0.3), 0, 1), (0.55, row(0.0)));
        // Along a row, and no further than its ends.
        let (x, y) = key_step((0.55, row(0.0)), 1, 0);
        assert!((x - 0.65).abs() < 1e-6 && y == row(0.0));
        assert_eq!(key_step((0.95, row(0.0)), 1, 0).0, 0.95);
        assert_eq!(key_step((0.05, row(0.0)), -1, 0).0, 0.05);
        // Down a row to the nearest key there; the last row's space is wide.
        assert_eq!(key_step((0.55, row(0.0)), 0, 1), (0.5, row(1.0)));
        assert_eq!(key_step((0.4, row(2.0)), 0, 1), (0.5, row(3.0)));
        assert_eq!(key_step((0.5, row(3.0)), 0, 1), (0.5, row(3.0)));
        // Up from the first row: off the keyboard.
        assert!(key_step((0.5, row(0.0)), 0, -1).1 < KEYS_TOP);
    }

    #[test]
    fn the_card_says_what_plays() {
        let state = State {
            playing: true,
            loaded: true,
            title: "A song with a very long name that will not fit on the card".into(),
            artist: "Somebody".into(),
            duration: 200.0,
            url: "https://music.youtube.com/watch?v=x".into(),
            ..State::default()
        };
        let panel = card(&state, 50.0, true, 70, true, false);
        let text: Vec<String> = panel.rows.iter().flat_map(|row| row.spans.iter().map(|s| s.text.clone())).collect();
        assert!(text.iter().any(|t| t == "vol 70%"));
        assert!(text.iter().any(|t| t.starts_with("A song with a very") && t.ends_with("..") && t.len() <= 25), "{text:?}");
        assert!(text.iter().any(|t| t == "0:50 / 3:20"));
        assert!(text.iter().any(|t| t.contains("Y next")));
        assert!(panel.rows.iter().any(|row| matches!(&row.band, Band::Meter { parts, .. } if parts[0].0 == 16_383)));
        let nothing = card(&State::default(), 0.0, true, 70, false, true);
        assert!(nothing.rows.iter().any(|row| row.spans.iter().any(|s| s.text == "Starting...")));
        assert_eq!(plain("  Caf\u{e9}  \u{2019}n\u{2019}  bar ", 40), "Caf 'n' bar");
    }

    #[test]
    fn a_screen_larger_than_the_helpers_pictures_is_written_in_whole_multiples() {
        assert_eq!(screen_picture((512, 1024)), ((512, 1024), 1));
        assert_eq!(screen_picture((1024, 2048)), ((512, 1024), 2));
        assert_eq!(screen_picture((1440, 1440)), ((1440, 1440), 1));
    }

    #[test]
    fn composing_repeats_texels_and_draws_the_pointer() {
        let from = [1u8, 2, 3, 255, 4, 5, 6, 255];
        let mut to = Vec::new();
        compose(&from, (2, 1), 2, None, &mut to);
        assert_eq!(to.len(), 4 * 2 * 4);
        assert_eq!(&to[..8], &[1, 2, 3, 255, 1, 2, 3, 255]);
        assert_eq!(&to[8..16], &[4, 5, 6, 255, 4, 5, 6, 255]);
        assert_eq!(&to[16..24], &to[..8]);
        let page = vec![0u8; 80 * 160 * 4];
        compose(&page, (80, 160), 1, Some((0.5, 0.5)), &mut to);
        let centre = (80 * 79 + 39) * 4;
        assert!(to[centre] > 150, "the pointer's middle is light");
        assert_eq!(to[0], 0, "a corner is the page's");
    }
}
