//! The layer's own keys that do one thing at a press: a card of every key
//! (`F1`), DLSS 5 on and off, its comparison and its look (`F11` with
//! Ctrl or Shift), and steps through frame generation, the upscaler's mode
//! and the quality presets (`F12` with Shift or Ctrl). Each answers with a
//! short note at the top of the picture. `Shift+F1` takes a performance
//! alert away (`larp_gpu::overlay::advisor`).
//!
//! The keys are these unless `hotkeys.ini` beside `settings.ini` names
//! others, one `action = key` a line: a key's name as in `bindings.ini`,
//! with `Ctrl+`, `Shift+` and `Alt+` before it, or `none`. A chord is held
//! exactly: `F11` does not answer to `Ctrl+F11`. `F2` to `F10` have fixed
//! purposes of their own and are not taken.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use larp_gpu::overlay::{self, Band, Panel, Row, Span, Tone};

use crate::modules::gameinput::mnk;

/// A key with the modifiers held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chord {
    vk: u8,
    ctrl: bool,
    shift: bool,
    alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    KeyCard,
    Dlss5,
    Dlss5Compare,
    Dlss5Look,
    FrameGeneration,
    UpscalerMode,
    Preset,
    PerfAlerts,
}

struct Def {
    action: Action,
    /// Its name in `hotkeys.ini`.
    name: &'static str,
    /// What the card says it does.
    label: &'static str,
    default: &'static str,
}

const ACTIONS: [Def; 8] = [
    Def { action: Action::KeyCard, name: "key_card", label: "This card", default: "F1" },
    Def { action: Action::Dlss5, name: "dlss5", label: "DLSS 5 on / off", default: "F11" },
    Def { action: Action::Dlss5Compare, name: "dlss5_compare", label: "DLSS 5 side-by-side comparison", default: "Ctrl+F11" },
    Def { action: Action::Dlss5Look, name: "dlss5_look", label: "DLSS 5 look: natural, cinematic, standard", default: "Shift+F11" },
    Def { action: Action::FrameGeneration, name: "frame_generation", label: "Frame generation: off, 2x, 3x, 4x", default: "F12" },
    Def { action: Action::UpscalerMode, name: "upscaler_mode", label: "Upscaler: quality, balanced, performance", default: "Shift+F12" },
    Def { action: Action::Preset, name: "preset", label: "Next quality preset", default: "Ctrl+F12" },
    Def { action: Action::PerfAlerts, name: "perf_alerts", label: "Dismiss a performance alert", default: "Shift+F1" },
];

/// The quality presets the preset key steps through, by the menu's names.
const PRESET_STEPS: [&str; 4] = ["Ultimate (RTX 50)", "High fidelity", "Balanced", "Performance"];

/// The keys with a purpose of their own, shown on the card under the
/// layer's: Tube's, mouse and keyboard's, the menu's and the panel's.
const FIXED: [(&str, &str); 9] = [
    ("F2", "YouTube stereo off / on  (Ctrl next, Shift previous)"),
    ("F3", "YouTube on the phone, or over the picture"),
    ("F4", "YouTube's own window, to sign in or pick"),
    ("F5", "Hold the on-foot controls"),
    ("F6", "Free or lock the mouse cursor"),
    ("F7", "First person"),
    ("F8", "Vehicle camera auto-centre"),
    ("F9", "Performance panel"),
    ("F10", "Settings and presets"),
];

/// `F2` to `F10`: not to be bound here.
fn fixed(vk: u8) -> bool {
    (0x71..=0x79).contains(&vk)
}

/// A chord as the file writes it; `Some(None)`: no key. `None`: not one.
fn parse_chord(text: &str) -> Option<Option<Chord>> {
    let text = text.trim();
    if text.is_empty() || ["none", "off", "unbound"].iter().any(|n| text.eq_ignore_ascii_case(n)) {
        return Some(None);
    }
    let mut chord = Chord { vk: 0, ctrl: false, shift: false, alt: false };
    let mut parts = text.split('+').map(str::trim).peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            chord.vk = mnk::key(part).filter(|vk| !fixed(*vk) && !matches!(vk, 0x10..=0x12 | 0xA0..=0xA5))?;
        } else if part.eq_ignore_ascii_case("ctrl") || part.eq_ignore_ascii_case("control") {
            chord.ctrl = true;
        } else if part.eq_ignore_ascii_case("shift") {
            chord.shift = true;
        } else if part.eq_ignore_ascii_case("alt") {
            chord.alt = true;
        } else {
            return None;
        }
    }
    Some(Some(chord))
}

fn chord_name(chord: Chord) -> String {
    let mut name = String::new();
    for (held, text) in [(chord.ctrl, "Ctrl+"), (chord.shift, "Shift+"), (chord.alt, "Alt+")] {
        if held {
            name.push_str(text);
        }
    }
    name + &mnk::vk_name(chord.vk)
}

type Keys = [Option<Chord>; ACTIONS.len()];

fn defaults() -> Keys {
    ACTIONS.map(|def| parse_chord(def.default).expect("a default is a chord"))
}

/// The keys a file's text gives, over the defaults, and what it has that
/// is not understood. Of two actions on one chord the first keeps it.
fn parse_file(text: &str) -> (Keys, Vec<String>) {
    let mut keys = defaults();
    let mut wrong = Vec::new();
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with([';', '#', '[']) {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            wrong.push(line.to_owned());
            continue;
        };
        let value = value.split(';').next().unwrap_or("");
        match (ACTIONS.iter().position(|def| def.name.eq_ignore_ascii_case(name.trim())), parse_chord(value)) {
            (Some(at), Some(chord)) => keys[at] = chord,
            _ => wrong.push(line.to_owned()),
        }
    }
    for at in 1..keys.len() {
        if keys[at].is_some() && keys[..at].contains(&keys[at]) {
            wrong.push(format!("{}: its key is taken by an action before it", ACTIONS[at].name));
            keys[at] = None;
        }
    }
    (keys, wrong)
}

struct Bound {
    keys: Keys,
    /// Where `hotkeys.ini` is looked for.
    file: Option<PathBuf>,
}

static BOUND: Mutex<Option<Bound>> = Mutex::new(None);

fn bound() -> std::sync::MutexGuard<'static, Option<Bound>> {
    BOUND.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Reads `hotkeys.ini` of folder `dir` (the settings file's), if there is
/// one; else the keys are the defaults.
pub(crate) fn load(dir: Option<&Path>) {
    let file = dir.map(|dir| dir.join("hotkeys.ini"));
    let keys = match file.as_deref().map(std::fs::read_to_string) {
        Some(Ok(text)) => {
            let (keys, wrong) = parse_file(&text);
            for line in wrong {
                tracing::warn!("hotkeys: not understood in hotkeys.ini, left out: {line}");
            }
            keys
        }
        _ => defaults(),
    };
    let alerts = ACTIONS.iter().position(|def| def.action == Action::PerfAlerts).and_then(|at| keys[at]);
    overlay::advisor::set_dismiss_key(alerts.map(chord_name));
    *bound() = Some(Bound { keys, file });
}

/// The action on `chord`.
fn action_on(keys: &Keys, chord: Chord) -> Option<Action> {
    keys.iter().position(|key| *key == Some(chord)).map(|at| ACTIONS[at].action)
}

/// A key went down on the title's window (not a repeat, the menu closed).
/// Returns whether it was one of these keys and did something.
pub(crate) fn key_down(vk: u8) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    if fixed(vk) {
        return false;
    }
    // SAFETY: plain Win32 calls.
    let held = |key: i32| unsafe { GetAsyncKeyState(key) } < 0;
    let chord = Chord { vk, ctrl: held(0x11), shift: held(0x10), alt: held(0x12) };
    let action = {
        let guard = bound();
        match guard.as_ref() {
            Some(b) => action_on(&b.keys, chord),
            None => action_on(&defaults(), chord),
        }
    };
    action.is_some_and(act)
}

fn act(action: Action) -> bool {
    use larp_gpu::dlssnr;
    let said = match action {
        Action::KeyCard => {
            card();
            return true;
        }
        // Only once DLSS 5 is loaded, so its keys stay free for the game otherwise.
        Action::Dlss5 | Action::Dlss5Compare | Action::Dlss5Look if !dlssnr::ready() => return false,
        // With no alert or limiter bar shown the key stays the game's.
        Action::PerfAlerts => return overlay::advisor::hotkey(),
        Action::Dlss5 => Some(format!("DLSS 5: {}", if dlssnr::toggle() { "on" } else { "off" })),
        Action::Dlss5Compare => Some(if dlssnr::cycle_split() > 0.0 {
            "DLSS 5 comparison: left half without it".to_owned()
        } else {
            "DLSS 5 comparison: off".to_owned()
        }),
        Action::Dlss5Look => crate::settings::step_option("dlss_nr_style", &["natural", "cinematic", "standard"]),
        Action::FrameGeneration => crate::settings::step_option("frame_generation", &["off", "2x", "3x", "4x"]),
        Action::UpscalerMode => crate::settings::step_option("upscaler_mode", &["quality", "balanced", "performance"]),
        Action::Preset => crate::settings::step_preset(&PRESET_STEPS),
    };
    match said {
        Some(text) => {
            note(text);
            true
        }
        None => false,
    }
}

/// Counts the notes shown, so that one is taken away only by its own timer.
static NOTES: AtomicU64 = AtomicU64::new(0);
static CARD_SHOWN: AtomicBool = AtomicBool::new(false);
const NOTE_FOR: Duration = Duration::from_millis(2500);

fn line(band: Band, spans: Vec<(u16, String, Tone)>) -> Row {
    Row { band, spans: spans.into_iter().map(|(column, text, tone)| Span { column, text, tone }).collect() }
}

/// A line at the top of the picture for a moment.
fn note(text: String) {
    let mine = NOTES.fetch_add(1, Ordering::Relaxed) + 1;
    CARD_SHOWN.store(false, Ordering::Relaxed);
    let columns = (text.chars().count() as u16 + 4).max(32);
    overlay::show_note(Panel { columns, rows: vec![line(Band::Plain, vec![(2, text, Tone::Value)])] });
    std::thread::spawn(move || {
        std::thread::sleep(NOTE_FOR);
        if NOTES.load(Ordering::Relaxed) == mine {
            overlay::hide_note();
        }
    });
}

/// The card's rows: the layer's keys as they are bound, then the fixed ones.
fn card_rows(keys: &Keys, file: Option<&Path>) -> Vec<Row> {
    const WHAT_AT: u16 = 14;
    let mut rows = vec![
        line(Band::Title, vec![(1, "Moonshine keys".to_owned(), Tone::Heading)]),
        line(Band::Rule, Vec::new()),
    ];
    for (def, key) in ACTIONS.iter().zip(keys) {
        let (name, tone) = match key {
            Some(chord) => (chord_name(*chord), Tone::Value),
            None => ("not set".to_owned(), Tone::Dim),
        };
        rows.push(line(Band::Plain, vec![(1, name, tone), (WHAT_AT, def.label.to_owned(), Tone::Text)]));
    }
    rows.push(line(Band::Rule, Vec::new()));
    for (key, what) in FIXED {
        rows.push(line(Band::Plain, vec![(1, key.to_owned(), Tone::Value), (WHAT_AT, what.to_owned(), Tone::Text)]));
    }
    rows.push(line(
        Band::Plain,
        vec![(1, "[ ]".to_owned(), Tone::Value), (WHAT_AT, "Aim sensitivity down / up".to_owned(), Tone::Text)],
    ));
    rows.push(line(
        Band::Plain,
        vec![(1, "Alt+Enter".to_owned(), Tone::Value), (WHAT_AT, "Window or borderless full screen".to_owned(), Tone::Text)],
    ));
    rows.push(line(Band::Rule, Vec::new()));
    let folder = file.and_then(Path::parent).and_then(Path::file_name).and_then(|n| n.to_str());
    let change = match folder {
        Some(folder) => format!("Change the top keys in hotkeys.ini, beside settings.ini ({folder})."),
        None => "Change the top keys in hotkeys.ini beside settings.ini.".to_owned(),
    };
    rows.push(line(Band::Plain, vec![(1, change, Tone::Dim)]));
    rows
}

const CARD_COLUMNS: u16 = 78;

/// Shows the card of every key, or takes it away if it is shown.
fn card() {
    NOTES.fetch_add(1, Ordering::Relaxed);
    if CARD_SHOWN.swap(false, Ordering::Relaxed) {
        overlay::hide_note();
        return;
    }
    let rows = {
        let guard = bound();
        match guard.as_ref() {
            Some(b) => card_rows(&b.keys, b.file.as_deref()),
            None => card_rows(&defaults(), None),
        }
    };
    CARD_SHOWN.store(true, Ordering::Relaxed);
    overlay::show_note(Panel { columns: CARD_COLUMNS, rows });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> Chord {
        parse_chord(text).unwrap().unwrap()
    }

    #[test]
    fn the_defaults_are_distinct_chords_and_read_back_as_written() {
        let keys = defaults();
        for (at, (def, key)) in ACTIONS.iter().zip(&keys).enumerate() {
            let key = key.unwrap_or_else(|| panic!("{}", def.name));
            assert_eq!(chord_name(key), def.default);
            assert!(!keys[..at].contains(&Some(key)), "{}", def.name);
            assert_eq!(action_on(&keys, key), Some(def.action));
        }
        // A chord is held exactly.
        assert_eq!(action_on(&keys, chord("F11")), Some(Action::Dlss5));
        assert_eq!(action_on(&keys, chord("Ctrl+F11")), Some(Action::Dlss5Compare));
        assert_eq!(action_on(&keys, chord("Ctrl+Shift+F11")), None);
        assert_eq!(action_on(&keys, chord("Alt+F1")), None);
        // The alerts name the key that is theirs.
        assert_eq!(action_on(&keys, chord(overlay::advisor::DISMISS_KEY)), Some(Action::PerfAlerts));
    }

    #[test]
    fn a_file_rebinds_clears_and_leaves_out_what_it_cannot_take() {
        let text = "\u{feff}; mine\n[hotkeys]\ndlss5 = Ctrl+Shift+K ; comment\nkey_card = none\n\
                    frame_generation = F10\nupscaler_mode = Hyper+F12\nnonsense = F1\npreset = ctrl+shift+k\nno equals\n";
        let (keys, wrong) = parse_file(text);
        assert_eq!(keys[0], None);
        assert_eq!(keys[1], Some(Chord { vk: b'K', ctrl: true, shift: true, alt: false }));
        // F10 is the menu's; an unknown modifier and an unknown action are not taken.
        assert_eq!(keys[4], defaults()[4]);
        assert_eq!(keys[5], defaults()[5]);
        // The same chord twice: the first action keeps it.
        assert_eq!(keys[6], None);
        assert_eq!(wrong.len(), 5, "{wrong:?}");
        for vk in 0x71..=0x79u8 {
            assert!(parse_chord(&mnk::vk_name(vk)).is_none());
        }
        assert_eq!(parse_chord("Shift"), None);
    }

    #[test]
    fn the_card_fits_its_panel_and_names_every_key() {
        let rows = card_rows(&defaults(), Some(Path::new("data/7952987A/hotkeys.ini")));
        assert_eq!(rows.len(), 2 + ACTIONS.len() + 1 + FIXED.len() + 2 + 2);
        for row in &rows {
            for span in &row.spans {
                assert!(usize::from(span.column) + span.text.chars().count() < usize::from(CARD_COLUMNS), "{}", span.text);
            }
            if let [key, what] = &row.spans[..] {
                assert!(key.text.chars().count() + 2 < usize::from(what.column), "{}", key.text);
            }
        }
        let text: String = rows.iter().flat_map(|r| &r.spans).map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n");
        for def in &ACTIONS {
            assert!(text.contains(def.default) && text.contains(def.label));
        }
        assert!(text.contains("7952987A"));
        let none = card_rows(&parse_file("dlss5 = none").0, None);
        assert!(none.iter().any(|r| r.spans.first().is_some_and(|s| s.text == "not set")));
    }

    #[test]
    fn the_preset_steps_are_presets_of_the_menu() {
        for name in PRESET_STEPS {
            assert!(crate::settings::preset_names().any(|n| n == name), "{name}");
        }
    }
}
