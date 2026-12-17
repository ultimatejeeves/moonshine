//! The settings menu over the game: toggled with F10, driven by a pad's
//! d-pad or left stick, A and B and the shoulders, or by the keyboard's
//! arrows, Enter, Escape, Tab and the page keys (`crate::modules::gameinput`
//! gives the buttons held at each of its polls). The menu takes the input
//! while open and through release of the closing press. Other held inputs
//! can delay handoff only briefly. Drawn by `larp_gpu::overlay`.
//!
//! The options are shown on tabs by what they are for ([`Tab`], [`tab_of`]):
//! a grouping of the menu's alone. The file's sections and the launcher go
//! by the option table's own pages (`larp_game::settings::Page`), which the
//! tabs leave as they are. The first tab holds presets ([`PRESETS`]): one
//! choice that sets a group of options, each of which stays an ordinary
//! option on its own tab.

mod fov;

use std::time::{Duration, Instant};

use larp_game::settings::{Page, Target, When};
use larp_gpu::overlay::{self, Band, Panel, Row, Span, Tone, advisor};

use crate::modules::gameinput::mnk;
use crate::vehicle::AutoCenterMode;

use super::{Pick, QUEUED, State, file, save_choice, state};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// F7 switches the `first_person` option even when the menu is closed.
pub const FIRST_PERSON: u32 = 0x200;
/// Keep each host slot and the selected HID input distinct from Escape
/// until we compute navigation edges. Only the closing sources get a hold.
pub(crate) const PAD_BACK: u32 = 0x400;
pub(crate) const BACK_PADS: usize = 5;
pub(crate) const SCRIPT_BACK: u32 = PAD_BACK << BACK_PADS;
const BACK_SOURCES: u32 = BACK | SCRIPT_BACK | (((1 << BACK_PADS) - 1) * PAD_BACK);

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BackPads {
    pub held: u32,
    pub ids: [u64; BACK_PADS],
}

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// Bound the wait for neutral input after closing (#1078, @oVolkra's #1118).
const SWALLOW_MAX: Duration = Duration::from_secs(2);

const COLUMNS: u16 = 76;
/// Options shown at once; the list scrolls past them.
const VISIBLE: usize = 14;
const LABEL_AT: u16 = 2;
const VALUE_AT: u16 = 34;
const WHEN_AT: u16 = 60;
/// Rows of the selected option's description.
const ABOUT_ROWS: usize = 2;
/// Rows of when its change takes effect.
const EFFECT_ROWS: usize = 2;

/// A tab of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    /// [`PRESETS`].
    Presets,
    Display,
    Upscale,
    Dlss5,
    World,
    Camera,
    /// The title's own quality fields (`Page::Untested`).
    Game,
    /// Test switches and options most players leave alone.
    Expert,
    /// The pad's sticks, mouse and keyboard ([`ControlRow`]).
    Controls,
}

/// The tabs in the order shown: each with its name on the tab strip and a
/// line about what is on it.
const TABS: [(Tab, &str, &str); 9] = [
    (Tab::Presets, "Presets", "One choice sets a group of options; each stays yours to adjust."),
    (Tab::Display, "Display", "The window, HDR, frame-rate cap, brightness and overlays."),
    (Tab::Upscale, "Upscale", "Upscaling, ray reconstruction, frame generation and latency."),
    (Tab::Dlss5, "DLSS 5", "Neural Rendering of the finished picture. F11 turns it on and off."),
    (Tab::World, "World", "How far and how much of the world is drawn."),
    (Tab::Camera, "Camera", "The view and the screen effects laid over it."),
    (Tab::Game, "Game", "The title's own quality fields; their effect here is not known."),
    (Tab::Expert, "Expert", "Test switches. Leave these alone unless you are chasing a fault."),
    (Tab::Controls, "Controls", "Controller and Mouse & Keyboard (use Classic for mouse input)."),
];
const PAGE_COUNT: usize = TABS.len();
const PRESETS_PAGE: usize = 0;
#[cfg(test)]
const DISPLAY_PAGE: usize = 1;
#[cfg(test)]
const UPSCALE_PAGE: usize = 2;
#[cfg(test)]
const WORLD_PAGE: usize = 4;
#[cfg(test)]
const CAMERA_PAGE: usize = 5;
#[cfg(test)]
const GAME_PAGE: usize = 6;
#[cfg(test)]
const EXPERT_PAGE: usize = 7;
const CONTROLS_PAGE: usize = 8;
const _: () = {
    assert!(matches!(TABS[PRESETS_PAGE].0, Tab::Presets));
    assert!(matches!(TABS[CONTROLS_PAGE].0, Tab::Controls));
};

/// The tab an option of the table is shown on.
fn tab_of(def: &larp_game::settings::Setting) -> Tab {
    use larp_game::settings::DlssNr;
    if def.page == Page::Untested {
        return Tab::Game;
    }
    match def.target {
        Target::DlssNr(DlssNr::MaskBlend | DlssNr::Depth | DlssNr::Mvec) => Tab::Expert,
        Target::DlssNr(_) => Tab::Dlss5,
        // The built-in neural rendering, which runs only while ours is off.
        Target::NeuralRendering | Target::NeuralRenderingScale => Tab::Expert,
        Target::WaitPipelines | Target::RainFix => Tab::World,
        Target::Upscaler
        | Target::DlssPreset
        | Target::UpscalerScale
        | Target::Sharpening
        | Target::Sharpener
        | Target::RayReconstruction
        | Target::FrameGeneration
        | Target::FrameGenerator
        | Target::Reflex
        | Target::FrameWarp
        | Target::FrameWarpReach => Tab::Upscale,
        Target::TextureDetail | Target::DrawScale | Target::CrowdDensity | Target::TrafficDensity => Tab::World,
        Target::FirstPerson | Target::FirstPersonFov | Target::ScreenEffect(_) => Tab::Camera,
        Target::DisplayMode
        | Target::Hdr
        | Target::HdrPaperWhite
        | Target::PanelScale
        | Target::PerfAlerts
        | Target::OutputSize { .. } => Tab::Display,
        Target::StickSensitivity(_) | Target::StickCurve(_) => Tab::Controls,
        Target::Field { .. } => match def.key {
            "taa" | "motion_blur" | "motion_blur_limit" | "motion_blur_scale" => Tab::Camera,
            "scaling_mode" | "sync_interval" => Tab::Expert,
            _ => Tab::Display,
        },
    }
}

/// What a preset sets.
enum PresetSet {
    /// These options, by the file's key, to these values (the file's text;
    /// `default` for the option left alone).
    Keys(&'static [(&'static str, &'static str)]),
    /// Every option of the Game tab that offers this level, to it; `None`:
    /// every one back to the title's own value.
    GameLevel(Option<&'static str>),
}

/// One choice that sets a group of options ([`Tab::Presets`]).
struct Preset {
    name: &'static str,
    about: &'static str,
    set: PresetSet,
}

/// The presets, in the order shown. A preset names only what it is about:
/// HDR, the window and the controls are the player's and stay as they are.
const PRESETS: &[Preset] = &[
    Preset {
        name: "Ultimate (RTX 50)",
        about: "The full look: DLSS quality with Ray Reconstruction, DLSS 5 at its main model and full strength, 4x frame generation, the longest draw distance.",
        set: PresetSet::Keys(&[
            ("upscaler", "dlss"),
            ("upscaler_mode", "quality"),
            ("upscaler_sharpening", "0.4"),
            ("ray_reconstruction", "on"),
            ("frame_generation", "4x"),
            ("frame_generator", "dlss"),
            ("dlss_nr", "on"),
            ("dlss_nr_preset", "A (main)"),
            ("dlss_nr_style", "natural"),
            ("dlss_nr_intensity", "2.0"),
            ("dlss_nr_local_structure", "1.0"),
            ("dlss_nr_skin_structure", "0.5"),
            ("dlss_nr_blend", "direct"),
            ("dlss_nr_passes", "1x"),
            ("dlss_nr_scale", "0.75"),
            ("dlss_nr_hdr_bridge", "on"),
            ("dlss_nr_hdr_fade", "1-2"),
            ("texture_detail", "full"),
            ("draw_scale", "150%"),
        ]),
    },
    Preset {
        name: "High fidelity",
        about: "DLSS quality with Ray Reconstruction, DLSS 5 at its fast model and trained strength, 2x frame generation. Lighter than Ultimate by a few milliseconds a frame.",
        set: PresetSet::Keys(&[
            ("upscaler", "dlss"),
            ("upscaler_mode", "quality"),
            ("ray_reconstruction", "on"),
            ("frame_generation", "2x"),
            ("frame_generator", "dlss"),
            ("dlss_nr", "on"),
            ("dlss_nr_preset", "B (fast)"),
            ("dlss_nr_style", "natural"),
            ("dlss_nr_intensity", "1.0"),
            ("dlss_nr_local_structure", "0.8"),
            ("dlss_nr_skin_structure", "0.5"),
            ("dlss_nr_blend", "direct"),
            ("dlss_nr_passes", "1x"),
            ("dlss_nr_scale", "0.67"),
            ("dlss_nr_hdr_bridge", "on"),
            ("dlss_nr_hdr_fade", "1-2"),
            ("texture_detail", "full"),
            ("draw_scale", "125%"),
        ]),
    },
    Preset {
        name: "Balanced",
        about: "DLSS balanced with Ray Reconstruction and 2x frame generation, no DLSS 5: a sharp picture with frame rate to spare.",
        set: PresetSet::Keys(&[
            ("upscaler_mode", "balanced"),
            ("ray_reconstruction", "on"),
            ("frame_generation", "2x"),
            ("dlss_nr", "off"),
            ("texture_detail", "full"),
            ("draw_scale", "100%"),
        ]),
    },
    Preset {
        name: "Performance",
        about: "DLSS performance, 2x frame generation, no Ray Reconstruction and no DLSS 5: the highest frame rate that still looks right.",
        set: PresetSet::Keys(&[
            ("upscaler_mode", "performance"),
            ("ray_reconstruction", "off"),
            ("frame_generation", "2x"),
            ("dlss_nr", "off"),
            ("draw_scale", "100%"),
        ]),
    },
    Preset {
        name: "Original look",
        about: "The game as it was made to look: no DLSS 5, no generated frames, every screen effect of its own kept, its own draw distance.",
        set: PresetSet::Keys(&[
            ("upscaler_mode", "quality"),
            ("frame_generation", "off"),
            ("dlss_nr", "off"),
            ("depth_of_field", "default"),
            ("vignette", "default"),
            ("aim_vignette", "default"),
            ("dark_edges", "default"),
            ("heat_haze", "default"),
            ("draw_scale", "100%"),
            ("crowd_density", "default"),
            ("traffic_density", "default"),
        ]),
    },
    Preset {
        name: "Look: cinematic",
        about: "A film look on top of what is set: DLSS 5's cinematic style, with depth of field, the vignette and dark edges kept.",
        set: PresetSet::Keys(&[
            ("dlss_nr", "on"),
            ("dlss_nr_hdr_bridge", "on"),
            ("dlss_nr_style", "cinematic"),
            ("depth_of_field", "on"),
            ("vignette", "on"),
            ("dark_edges", "on"),
        ]),
    },
    Preset {
        name: "Look: clean",
        about: "A clear picture on top of what is set: DLSS 5's natural style, no depth of field, no vignette and no dark screen edges.",
        set: PresetSet::Keys(&[
            ("dlss_nr_style", "natural"),
            ("depth_of_field", "off"),
            ("vignette", "off"),
            ("aim_vignette", "off"),
            ("dark_edges", "off"),
        ]),
    },
    Preset {
        name: "Game detail: ultra",
        about: "Every quality field of the title's own (the Game tab) that has an ultra level, at ultra. Most take effect at the next start.",
        set: PresetSet::GameLevel(Some("ultra")),
    },
    Preset {
        name: "Game detail: high",
        about: "Every quality field of the title's own (the Game tab) that has a high level, at high. Most take effect at the next start.",
        set: PresetSet::GameLevel(Some("high")),
    },
    Preset {
        name: "Game detail: as the game sets it",
        about: "Every quality field of the title's own (the Game tab) back to the title's own value.",
        set: PresetSet::GameLevel(None),
    },
];

/// What `preset` sets of the options there are: each with the choice it
/// gets. An option fixed by the environment, or a value the menu leaves out
/// here, is passed over.
fn preset_picks(s: &State, preset: &Preset) -> Vec<(usize, Pick)> {
    let mut picks = Vec::new();
    let mut add = |o: usize, text: Option<&str>| {
        let opt = &s.opts[o];
        if opt.env.is_some() || opt.def.at_launch() || opt.def.ini_only() {
            return;
        }
        let to = match text {
            None | Some("default") => None,
            Some(text) => match opt.def.choices.iter().position(|c| c.text == text) {
                Some(i) => Some(i),
                None => return,
            },
        };
        if !hidden(opt.def, index(to)) {
            picks.push((o, to));
        }
    };
    match preset.set {
        PresetSet::Keys(keys) => {
            for &(key, text) in keys {
                if let Some(o) = s.opts.iter().position(|o| o.def.key == key) {
                    add(o, Some(text));
                }
            }
        }
        PresetSet::GameLevel(level) => {
            for o in 0..s.opts.len() {
                let def = s.opts[o].def;
                if tab_of(def) == Tab::Game && level.is_none_or(|l| def.choices.iter().any(|c| c.text == l)) {
                    add(o, level);
                }
            }
        }
    }
    picks
}

/// How many of a preset's options stand at another value than its own.
fn preset_differs(s: &State, preset: &Preset) -> (usize, usize) {
    let picks = preset_picks(s, preset);
    (picks.iter().filter(|&&(o, to)| s.opts[o].wanted != to).count(), picks.len())
}

fn act_on_presets(s: &mut State, act: u32) {
    let at = s.menu.cursor[PRESETS_PAGE].min(PRESETS.len() - 1);
    s.menu.note = None;
    if act & UP != 0 {
        s.menu.cursor[PRESETS_PAGE] = (at + PRESETS.len() - 1) % PRESETS.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[PRESETS_PAGE] = (at + 1) % PRESETS.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (s.menu.page + PAGE_COUNT - 1) % PAGE_COUNT;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (s.menu.page + 1) % PAGE_COUNT;
    } else if act & CONFIRM != 0 {
        let preset = &PRESETS[at];
        let (changed, later) = apply_preset(s, preset);
        // A failed save leaves its own note.
        if s.menu.note.is_none() {
            s.menu.note = Some(match (changed, later) {
                (0, _) => format!("{}: already set.", preset.name),
                (n, 0) => format!("{}: {n} options set, all in effect now.", preset.name),
                (n, l) => format!("{}: {n} options set, {l} of them at the next start.", preset.name),
            });
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    let at = s.menu.cursor[PRESETS_PAGE];
    let top = &mut s.menu.top[PRESETS_PAGE];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

/// The presets' names, for the tests of what steps through them.
#[cfg(test)]
pub(crate) fn preset_names() -> impl Iterator<Item = &'static str> {
    PRESETS.iter().map(|p| p.name)
}

/// Sets every option of `preset` that stands at another value; returns how
/// many were set and how many of those wait for the next start.
fn apply_preset(s: &mut State, preset: &Preset) -> (usize, usize) {
    let (mut changed, mut later) = (0, 0);
    for (o, to) in preset_picks(s, preset) {
        if s.opts[o].wanted == to {
            continue;
        }
        change(s, o, to);
        if s.opts[o].wanted == to {
            changed += 1;
            if matches!(s.opts[o].when(s.live), When::Start(_)) {
                later += 1;
            }
        }
    }
    (changed, later)
}

/// A key's step of option `key` to the one of `among` (the file's texts)
/// after the one it stands at, the first if it stands at none of them: saved
/// and given to the title as a choice in the menu is. Returns the line to
/// tell the player; `None` before the settings are loaded.
pub(crate) fn step_option(key: &str, among: &[&str]) -> Option<String> {
    let mut guard = state();
    let s = guard.as_mut()?;
    let o = s.opts.iter().position(|o| o.def.key == key)?;
    let def = s.opts[o].def;
    if let (Some(var), Some(_)) = (def.env, &s.opts[o].env) {
        return Some(format!("{}: fixed by {var} in the environment", def.label));
    }
    let now = match s.opts[o].wanted {
        Some(i) => def.choices[i].text,
        None => def.target.layer_default().unwrap_or(""),
    };
    let from = among.iter().position(|t| *t == now);
    let (next, to) = (1..=among.len()).find_map(|step| {
        let text = among[from.map_or(step - 1, |at| (at + step) % among.len())];
        let i = def.choices.iter().position(|c| c.text == text)?;
        (!hidden(def, index(Some(i)))).then_some((text, i))
    })?;
    s.menu.note = None;
    change(s, o, Some(to));
    let said = if s.opts[o].wanted != Some(to) {
        format!("{}: could not save settings.ini", def.label)
    } else if matches!(s.opts[o].when(s.live), When::Start(_)) {
        format!("{}: {next} (at the next start)", def.label)
    } else {
        format!("{}: {next}", def.label)
    };
    if s.menu.open {
        show(s);
    }
    Some(said)
}

/// A key's step to the preset of `names` after the one in use, the first
/// if none of them is. Returns the line to tell the player; `None` before
/// the settings are loaded.
pub(crate) fn step_preset(names: &[&str]) -> Option<String> {
    let mut guard = state();
    let s = guard.as_mut()?;
    let presets: Vec<&Preset> = names.iter().filter_map(|n| PRESETS.iter().find(|p| p.name == *n)).collect();
    let in_use = presets.iter().position(|p| matches!(preset_differs(s, p), (0, of) if of > 0));
    let preset = presets.get(in_use.map_or(0, |at| (at + 1) % presets.len()))?;
    s.menu.note = None;
    let (changed, later) = apply_preset(s, preset);
    let said = match (&s.menu.note, changed, later) {
        (Some(failed), ..) => failed.clone(),
        (None, 0, _) => format!("Preset: {} (already set)", preset.name),
        (None, _, 0) => format!("Preset: {}", preset.name),
        (None, _, l) => format!("Preset: {} ({l} options at the next start)", preset.name),
    };
    if s.menu.open {
        show(s);
    }
    Some(said)
}

fn show_presets(s: &State) {
    let at = s.menu.cursor[PRESETS_PAGE].min(PRESETS.len() - 1);
    let top = s.menu.top[PRESETS_PAGE];
    let mut rows = title_bar(PRESETS_PAGE, at, PRESETS.len());
    for slot in 0..VISIBLE {
        let Some(preset) = PRESETS.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let selected = top + slot == at;
        let (differ, of) = preset_differs(s, preset);
        let (state, tone) = match (differ, of) {
            (_, 0) => ("nothing to set here".to_owned(), Tone::Dim),
            (0, _) => ("in use".to_owned(), Tone::Now),
            (n, of) => (format!("{n} of {of} options differ"), Tone::Dim),
        };
        rows.push(row(
            if selected { Band::Selected } else { Band::Plain },
            vec![
                span(LABEL_AT, preset.name, if selected { Tone::Heading } else { Tone::Text }),
                span(VALUE_AT + 6, state, tone),
            ],
        ));
    }
    rows.push(rule());
    let preset = &PRESETS[at];
    let mut about = wrap(preset.about, (COLUMNS - 2) as usize);
    about.resize(ABOUT_ROWS + EFFECT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS + EFFECT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    let line = s.menu.note.clone().unwrap_or_else(|| "Sets only what it names: HDR, the window and the controls stay yours.".to_owned());
    rows.push(row(Band::Plain, vec![span(1, line, Tone::Later)]));
    rows.push(rule());
    rows.push(row(
        Band::Plain,
        vec![span(1, "Up/Down move   Left/Right tab   A/Enter apply   B/Esc close   F10 hide", Tone::Dim)],
    ));
    overlay::show(Panel { columns: COLUMNS, rows });
}

const AIM_SENS_STEPS: &[f32] = &[
    0.0004, 0.0006, 0.0008, 0.0010, 0.0012, 0.0015, 0.0018, 0.0022, 0.0026, 0.0030, 0.0040, 0.0050,
    0.0060,
];

const STICK_SENS_STEPS: &[f32] = &[0.045, 0.075, 0.100, 0.135, 0.175, 0.220, 0.280, 0.350];

#[derive(Clone, Copy, Debug)]
enum ControlRow {
    PadSetting(usize),
    AimSensitivity,
    StickSensitivity,
    InvertY,
    SprintMode,
    KeyboardDriving,
    VehicleAutoCenter,
    NativeActions,
    WheelWeaponSwitch,
    AutoPadLayout,
    PromptStyle,
    Bind(usize),
    ResetDefaults,
}

fn control_rows(s: &State) -> Vec<ControlRow> {
    let mut rows: Vec<_> = on_page(s, CONTROLS_PAGE).into_iter().map(ControlRow::PadSetting).collect();
    rows.extend([
        ControlRow::AimSensitivity,
        ControlRow::StickSensitivity,
        ControlRow::InvertY,
        ControlRow::SprintMode,
        ControlRow::KeyboardDriving,
        ControlRow::VehicleAutoCenter,
        ControlRow::NativeActions,
        ControlRow::WheelWeaponSwitch,
        ControlRow::AutoPadLayout,
        ControlRow::PromptStyle,
    ]);
    for i in 0..mnk::CONTROLS.len() {
        rows.push(ControlRow::Bind(i));
    }
    rows.push(ControlRow::ResetDefaults);
    rows
}

fn nearest_idx(steps: &[f32], cur: f32) -> usize {
    steps
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - cur).abs().total_cmp(&(*b - cur).abs()))
        .map_or(0, |(i, _)| i)
}

#[derive(Debug)]
struct Rebind {
    control_idx: usize,
    /// Wait for the Enter/A press that started rebinding to be released first.
    wait_release: bool,
    /// A key already down when capture starts is not the player's next press.
    ignored: Vec<u8>,
}

impl Rebind {
    fn next_key(&mut self, raw_vks: &[u8]) -> Option<u8> {
        self.ignored.retain(|key| raw_vks.contains(key));
        let mut fresh = raw_vks.iter().copied().filter(|vk| *vk != 0 && !self.ignored.contains(vk));
        fresh.clone().find(|&vk| !matches!(vk, 0x10..=0x12 | 0xA0..=0xA5)).or_else(|| fresh.next())
    }
}

struct CloseHold {
    /// Only closing buttons held continuously since close can outlast the deadline.
    sources: u32,
    deadline: Instant,
}

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    page: usize,
    /// Per page: the option the cursor is on and the first one shown.
    cursor: [usize; PAGE_COUNT],
    top: [usize; PAGE_COUNT],
    /// While a value is being chosen: its index in the option's picks
    /// (0 the default on settings pages).
    edit: Option<usize>,
    /// Present only while the FOV row is visible on the Camera tab.
    slider: Option<fov::Slider>,
    /// While listening for a key or Mouse1..Mouse5 click to rebind.
    rebind: Option<Rebind>,
    /// What was held at the last poll.
    held: u32,
    back_ids: [u64; BACK_PADS],
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    swallow: Option<CloseHold>,
    /// A line for the next panel (status / feedback note).
    note: Option<String>,
    /// The advisor's generation the `Limiter:` row was drawn at
    /// (`larp_gpu::overlay::advisor::generation`).
    limiter_seen: u64,
}

/// The options on tab `page`, by index into the state's: not one given at
/// the launch alone. None on the presets' tab, which holds no options of
/// the table; on the controls' tab the pad's, shown above its own rows.
fn on_page(s: &State, page: usize) -> Vec<usize> {
    (0..s.opts.len())
        .filter(|&i| {
            let def = s.opts[i].def;
            tab_of(def) == TABS[page].0 && !def.at_launch() && !def.ini_only()
        })
        .collect()
}

/// For the tests: the cursor on option `key`, on the tab it is shown on.
#[cfg(test)]
pub(super) fn go_to(s: &mut State, key: &str) {
    let (page, row) = (0..PAGE_COUNT)
        .find_map(|p| on_page(s, p).iter().position(|&o| s.opts[o].def.key == key).map(|row| (p, row)))
        .expect("an option the menu shows");
    s.menu.page = page;
    s.menu.cursor[page] = row;
    s.menu.top[page] = (row + 1).saturating_sub(VISIBLE);
}

fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Hide Native when the active profile, output or backend cannot use it.
/// Recheck on confirmation too, in case the backend changed while editing.
fn hidden(def: &larp_game::settings::Setting, index: usize) -> bool {
    matches!(def.target, Target::UpscalerScale)
        && pick(index).is_some_and(|i| def.choices[i].value == 1.0)
        && !larp_gpu::dlss::native_available()
}

/// The next choice from `from` by `step` (1 or `n - 1`) of `n`, past those
/// the menu leaves out.
fn step_choice(def: &larp_game::settings::Setting, from: usize, step: usize, n: usize) -> usize {
    let mut at = from;
    for _ in 0..n {
        at = (at + step) % n;
        if !hidden(def, at) {
            break;
        }
    }
    at
}

/// The menu's share of a poll of the input (without raw keyboard keys).
pub fn input(held: u32, anything: bool) -> bool {
    input_with_keys(held, anything, &[])
}

/// The menu's share of a poll of the input: `held` actions, `anything` pressed,
/// and `raw_vks` (currently held keyboard virtual keys for live key rebinding).
/// Returns true if the title is to get no input from this poll.
pub fn input_with_keys(held: u32, anything: bool, raw_vks: &[u8]) -> bool {
    input_with_pad_ids(held, anything, raw_vks, [0; BACK_PADS]).0
}

/// Return full capture and the individual closing presses still hidden
/// from gameplay together, using the same poll and connection identities.
pub(crate) fn input_with_pad_ids(held: u32, anything: bool, raw_vks: &[u8], ids: [u64; BACK_PADS]) -> (bool, u32) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return (false, 0);
    };
    let taken = poll_with_pad_ids(s, held, anything, raw_vks, ids);
    (taken, s.menu.swallow.as_ref().map_or(0, |hold| hold.sources))
}

fn poll_with_pad_ids(s: &mut State, held: u32, anything: bool, raw_vks: &[u8], ids: [u64; BACK_PADS]) -> bool {
    // Retire a replaced connection permanently, even if it returns during grace.
    // Leave the navigation mask alone so uninterrupted B is still one Back edge.
    if let Some(hold) = &mut s.menu.swallow {
        for (slot, (&old, &new)) in s.menu.back_ids.iter().zip(&ids).enumerate() {
            if old != new {
                hold.sources &= !(PAD_BACK << slot);
            }
        }
    }
    s.menu.back_ids = ids;
    poll(s, held, anything, raw_vks)
}

fn poll(s: &mut State, held: u32, anything: bool, raw_vks: &[u8]) -> bool {
    // Switching between Escape and B without releasing both is still one
    // Back action, but a different button must not prolong the closing press.
    let escape_pressed = held & BACK != 0 && s.menu.held & BACK == 0;
    let mut pressed = held & !s.menu.held & !BACK_SOURCES;
    if held & BACK_SOURCES != 0 && s.menu.held & BACK_SOURCES == 0 {
        pressed |= BACK;
    }
    s.menu.held = held;

    // F10 is reserved even while waiting for Enter/A to go up or capturing
    // a new binding. Neither a stuck key nor a simultaneous click can trap it.
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close_with(s, TOGGLE);
        } else {
            s.menu.open = true;
            s.menu.swallow = None;
            show(s);
        }
        return true;
    }

    // While listening for a rebind, capture the next keyboard key or Mouse1..Mouse5 click.
    if s.menu.open
        && let Some(rb) = &mut s.menu.rebind
    {
        // A fresh Escape cancels even on the exact poll that releases
        // Enter/A. Otherwise it becomes an ignored key and a later click
        // or keystroke can silently save a binding.
        if rb.wait_release && !escape_pressed {
            mnk::set_capturing_rebind(false);
            let _ = mnk::take_rebind_mouse_vk();
            if held & CONFIRM == 0 {
                rb.wait_release = false;
                rb.ignored.extend_from_slice(raw_vks);
                mnk::set_capturing_rebind(true);
            }
            return true;
        }
        let mouse = mnk::take_rebind_mouse_vk();
        let key_vk = if escape_pressed { Some(0x1b) } else { mouse.or_else(|| rb.next_key(raw_vks)) };
        if let Some(vk) = key_vk {
            mnk::set_capturing_rebind(false);
            let meta = mnk::CONTROLS[rb.control_idx];
            // The next poll uses rising edges against this poll's held mask.
            // The captured key cannot navigate or repeat until pressed again.
            s.menu.rebind = None;
            s.menu.repeat = None;
            if vk == 0x1B /* Esc */ {
                s.menu.note = Some("Rebind cancelled.".to_owned());
            } else if vk == 0x2E /* Delete */ {
                s.menu.note = Some(match mnk::set_binding(meta.key, None) {
                    Ok(path) => format!(
                        "Cleared {} (saved {}).",
                        meta.label,
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("bindings.ini")
                    ),
                    Err(e) => format!("Cleared {}, could not save ({e}).", meta.label),
                });
            } else {
                let name = mnk::vk_name(vk);
                s.menu.note = Some(match mnk::set_binding(meta.key, Some(vk)) {
                    Ok(path) => format!(
                        "Bound {} -> {name} ({}).",
                        meta.label,
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("bindings.ini")
                    ),
                    Err(e) => format!("Could not bind {} -> {name} ({e}).", meta.label),
                });
            }
            show(s);
        }
        return true;
    }

    if pressed & FIRST_PERSON != 0
        && let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson)
    {
        change(s, o, Some(usize::from(!crate::firstperson::on())));
        if s.menu.open {
            show(s);
        }
    }
    if !s.menu.open {
        if let Some(hold) = &mut s.menu.swallow {
            hold.sources &= held;
            if anything && Instant::now() < hold.deadline {
                return true;
            }
            // The grace period is bounded even if Escape, F10 or a single
            // pad's B never comes up. GameInput filters just those sources.
            if hold.sources == 0 {
                s.menu.swallow = None;
            }
        }
        return false;
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    } else if fov::mouse(s) || s.menu.limiter_seen != advisor::generation() {
        // The `Limiter:` row follows the advisor's samples (twice a
        // second at most, only when its text changed).
        show(s);
    }
    true
}

fn close(s: &mut State) {
    close_with(s, BACK_SOURCES);
}

fn close_with(s: &mut State, sources: u32) {
    fov::cancel(s);
    s.menu.slider = None;
    mnk::set_capturing_rebind(false);
    s.menu.open = false;
    s.menu.edit = None;
    s.menu.rebind = None;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.swallow = Some(CloseHold {
        sources: s.menu.held & sources,
        deadline: Instant::now() + SWALLOW_MAX,
    });
    overlay::hide();
}

fn control_choice_count(row: ControlRow) -> usize {
    match row {
        ControlRow::AimSensitivity => AIM_SENS_STEPS.len(),
        ControlRow::StickSensitivity => STICK_SENS_STEPS.len(),
        ControlRow::InvertY
        | ControlRow::KeyboardDriving
        | ControlRow::NativeActions
        | ControlRow::AutoPadLayout
        | ControlRow::WheelWeaponSwitch => 2,
        ControlRow::SprintMode => mnk::SprintMode::ALL.len(),
        ControlRow::VehicleAutoCenter => 3,
        ControlRow::PromptStyle => mnk::PromptMode::ALL.len(),
        ControlRow::PadSetting(_) | ControlRow::Bind(_) | ControlRow::ResetDefaults => 0,
    }
}

fn control_current_idx(row: ControlRow) -> usize {
    match row {
        ControlRow::AimSensitivity => nearest_idx(AIM_SENS_STEPS, mnk::aim_sensitivity()),
        ControlRow::StickSensitivity => nearest_idx(STICK_SENS_STEPS, mnk::stick_sensitivity()),
        ControlRow::InvertY => usize::from(mnk::invert_y()),
        ControlRow::SprintMode => mnk::SprintMode::ALL
            .iter()
            .position(|&m| m == mnk::sprint_mode())
            .unwrap_or(0),
        ControlRow::KeyboardDriving => usize::from(mnk::keyboard_driving_setting()),
        ControlRow::VehicleAutoCenter => match mnk::vehicle_auto_center_mode() {
            AutoCenterMode::Off => 0,
            AutoCenterMode::Auto => 1,
            AutoCenterMode::On => 2,
        },
        ControlRow::NativeActions => usize::from(mnk::native_actions_enabled()),
        ControlRow::WheelWeaponSwitch => usize::from(mnk::wheel_weapon_switch_enabled()),
        ControlRow::AutoPadLayout => usize::from(mnk::auto_pad_layout_enabled()),
        ControlRow::PromptStyle => mnk::PromptMode::ALL
            .iter()
            .position(|&m| m == mnk::prompt_mode())
            .unwrap_or(0),
        ControlRow::PadSetting(_) | ControlRow::Bind(_) | ControlRow::ResetDefaults => 0,
    }
}

fn control_choice_text(row: ControlRow, idx: usize) -> String {
    match row {
        ControlRow::AimSensitivity => {
            format!("{:.4}", AIM_SENS_STEPS[idx.min(AIM_SENS_STEPS.len() - 1)])
        }
        ControlRow::StickSensitivity => {
            format!("{:.3}", STICK_SENS_STEPS[idx.min(STICK_SENS_STEPS.len() - 1)])
        }
        ControlRow::InvertY
        | ControlRow::KeyboardDriving
        | ControlRow::NativeActions
        | ControlRow::AutoPadLayout
        | ControlRow::WheelWeaponSwitch => {
            if idx != 0 { "on" } else { "off" }.to_owned()
        }
        ControlRow::SprintMode => mnk::SprintMode::ALL
            .get(idx)
            .copied()
            .unwrap_or_default()
            .as_str()
            .to_owned(),
        ControlRow::VehicleAutoCenter => match idx {
            0 => "off",
            1 => "auto (1.5s)",
            _ => "on",
        }
        .to_owned(),
        ControlRow::PromptStyle => mnk::PromptMode::ALL
            .get(idx)
            .copied()
            .unwrap_or_default()
            .as_str()
            .to_owned(),
        ControlRow::PadSetting(_) | ControlRow::Bind(_) | ControlRow::ResetDefaults => String::new(),
    }
}

fn apply_control_choice(s: &mut State, row: ControlRow, idx: usize) {
    let file_label = |p: &std::path::Path| {
        p.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("bindings.ini")
            .to_owned()
    };
    let res = match row {
        ControlRow::AimSensitivity => {
            let v = AIM_SENS_STEPS[idx.min(AIM_SENS_STEPS.len() - 1)];
            mnk::set_aim_sensitivity(v).map(|p| format!("AimSensitivity -> {v:.4} ({})", file_label(&p)))
        }
        ControlRow::StickSensitivity => {
            let v = STICK_SENS_STEPS[idx.min(STICK_SENS_STEPS.len() - 1)];
            mnk::set_stick_sensitivity(v).map(|p| format!("Sensitivity -> {v:.3} ({})", file_label(&p)))
        }
        ControlRow::InvertY => {
            let on = idx != 0;
            mnk::set_invert_y(on).map(|p| {
                format!("InvertY -> {} ({})", if on { "on" } else { "off" }, file_label(&p))
            })
        }
        ControlRow::SprintMode => {
            let mode = mnk::SprintMode::ALL.get(idx).copied().unwrap_or_default();
            mnk::set_sprint_mode(mode)
                .map(|p| format!("SprintMode -> {} ({})", mode.as_str(), file_label(&p)))
        }
        ControlRow::KeyboardDriving => {
            let on = idx != 0;
            mnk::set_keyboard_driving(on).map(|p| {
                format!("KeyboardDriving -> {} ({})", if on { "on" } else { "off" }, file_label(&p))
            })
        }
        ControlRow::VehicleAutoCenter => {
            let mode = match idx {
                0 => AutoCenterMode::Off,
                1 => AutoCenterMode::Auto,
                _ => AutoCenterMode::On,
            };
            mnk::set_vehicle_auto_center_mode(mode)
                .map(|p| format!("VehicleAutoCenter -> {} ({})", mode.as_str(), file_label(&p)))
        }
        ControlRow::NativeActions => {
            let on = idx != 0;
            mnk::set_native_actions_enabled(on).map(|p| {
                format!("NativeActions -> {} ({})", if on { "on" } else { "off" }, file_label(&p))
            })
        }
        ControlRow::WheelWeaponSwitch => {
            let on = idx != 0;
            mnk::set_wheel_weapon_switch_enabled(on).map(|p| {
                format!(
                    "WheelWeaponSwitch -> {} ({})",
                    if on { "on" } else { "off" },
                    file_label(&p)
                )
            })
        }
        ControlRow::AutoPadLayout => {
            let on = idx != 0;
            mnk::set_auto_pad_layout(on).map(|p| {
                format!("AutoPadLayout -> {} ({})", if on { "on" } else { "off" }, file_label(&p))
            })
        }
        ControlRow::PromptStyle => {
            let mode = mnk::PromptMode::ALL.get(idx).copied().unwrap_or_default();
            mnk::set_prompt_mode(mode).map(|p| {
                format!("Prompts -> {} (next start, {})", mode.as_str(), file_label(&p))
            })
        }
        ControlRow::PadSetting(_) | ControlRow::Bind(_) | ControlRow::ResetDefaults => return,
    };
    s.menu.note = Some(match res {
        Ok(msg) => msg,
        Err(e) => format!("Could not save bindings.ini ({e})."),
    });
}

fn edit_setting(s: &mut State, o: usize, e: usize, act: u32) {
    let def = s.opts[o].def;
    if def.target == Target::FirstPersonFov {
        fov::adjust(s, o, e, act);
        return;
    }
    let n = def.choices.len() + 1;
    if act & (UP | LEFT) != 0 {
        s.menu.edit = Some(step_choice(def, e, n - 1, n));
    } else if act & (DOWN | RIGHT) != 0 {
        s.menu.edit = Some(step_choice(def, e, 1, n));
    } else if act & CONFIRM != 0 {
        s.menu.edit = None;
        if !hidden(def, e) {
            change(s, o, pick(e));
        }
    } else if act & BACK != 0 {
        s.menu.edit = None;
    }
}

fn act_on_controls(s: &mut State, act: u32) {
    let list = control_rows(s);
    let at = s.menu.cursor[CONTROLS_PAGE].min(list.len().saturating_sub(1));
    let Some(&row) = list.get(at) else { return };
    s.menu.note = None;

    if let Some(e) = s.menu.edit {
        if let ControlRow::PadSetting(o) = row {
            edit_setting(s, o, e, act);
            return;
        }
        let n = control_choice_count(row).max(1);
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some((e + n - 1) % n);
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some((e + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            apply_control_choice(s, row, e);
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }

    if act & UP != 0 {
        s.menu.cursor[CONTROLS_PAGE] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[CONTROLS_PAGE] = (at + 1) % list.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (s.menu.page + PAGE_COUNT - 1) % PAGE_COUNT;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (s.menu.page + 1) % PAGE_COUNT;
    } else if act & CONFIRM != 0 {
        if let ControlRow::PadSetting(o) = row {
            s.menu.edit = Some(index(s.opts[o].wanted));
            return;
        }
        if !mnk::enabled() {
            s.menu.note = Some("Mouse & Keyboard inactive (check Enabled=1 or bindings.ini syntax).".to_owned());
            return;
        }
        match row {
            ControlRow::Bind(i) => {
                s.menu.rebind = Some(Rebind { control_idx: i, wait_release: true, ignored: Vec::new() });
                return;
            }
            ControlRow::ResetDefaults => {
                s.menu.note = Some(match mnk::reset_defaults() {
                    Ok(p) => format!(
                        "Reset controls to defaults ({}).",
                        p.file_name().and_then(|n| n.to_str()).unwrap_or("bindings.ini")
                    ),
                    Err(e) => format!("Could not reset bindings.ini ({e})."),
                });
            }
            _ => s.menu.edit = Some(control_current_idx(row)),
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }

    let page = s.menu.page;
    let at = s.menu.cursor[page];
    let top = &mut s.menu.top[page];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

fn act_on(s: &mut State, act: u32) {
    let page = s.menu.page;
    if page == CONTROLS_PAGE {
        act_on_controls(s, act);
        return;
    }
    if page == PRESETS_PAGE {
        act_on_presets(s, act);
        return;
    }
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let Some(&o) = list.get(at) else {
        // A tab with nothing on it for this build: only the tabs turn.
        if act & (LEFT | PREV_PAGE) != 0 {
            s.menu.page = (page + PAGE_COUNT - 1) % PAGE_COUNT;
        } else if act & (RIGHT | NEXT_PAGE) != 0 {
            s.menu.page = (page + 1) % PAGE_COUNT;
        } else if act & BACK != 0 {
            close(s);
        }
        return;
    };
    s.menu.note = None;
    if let Some(e) = s.menu.edit {
        edit_setting(s, o, e, act);
        return;
    }
    if act & UP != 0 {
        s.menu.cursor[page] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[page] = (at + 1) % list.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (page + PAGE_COUNT - 1) % PAGE_COUNT;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (page + 1) % PAGE_COUNT;
    } else if act & CONFIRM != 0 {
        match s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
            Some(var) => {
                s.menu.note = Some(format!(
                    "Fixed by {var} in the environment: not changed here."
                ))
            }
            None => {
                let opt = &s.opts[o];
                let current = index(opt.wanted);
                // A saved Native may have come from a different profile.
                // Open on the effective choice without overwriting the file.
                s.menu.edit = Some(if hidden(opt.def, current) {
                    index(opt.def.choices.iter().position(|c| c.text == "quality"))
                } else {
                    current
                });
            }
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    let page = s.menu.page;
    let at = s.menu.cursor[page];
    let top = &mut s.menu.top[page];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start.
fn change(s: &mut State, o: usize, to: Pick) {
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    let text = to.map_or("default", |i| def.choices[i].text);
    if let Err(e) = save_choice(&s.path, &mut s.file, def, text) {
        // The FOV slider previews before confirmation. All other choices
        // remain unapplied until the save succeeds, so retry stays possible.
        if def.target == Target::FirstPersonFov {
            super::ours(def.target, opt.written());
        }
        s.menu.note = Some("Could not save settings.ini. Check file access and try again.".into());
        tracing::warn!(path = %s.path.display(), %e, "settings: menu choice not saved");
        return;
    }
    opt.wanted = to;
    let saved = format!("written to {}", s.path.display());
    let when = match opt.when(s.live) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now { "at once, by the layer" } else { "at the title's frame reset, which the layer asks for" }
                .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}",
        def.key,
        was,
        opt.text(to)
    );
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

fn when_text(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => ("now", Tone::Now),
        When::Reset => ("now, resets", Tone::Now),
        When::Start(_) => ("next start", Tone::Later),
    }
}

/// The head of every tab's panel: the title, the tab strip with tab `page`
/// marked, what limits the frame rate now, what the tab is about with the cursor's place (`at` of `of`),
/// and a rule.
fn title_bar(page: usize, at: usize, of: usize) -> Vec<Row> {
    let mut strip = Vec::new();
    let mut column = 1;
    for (i, (_, name, _)) in TABS.iter().enumerate() {
        let (text, tone) = if i == page { (format!("[{name}]"), Tone::Value) } else { (format!(" {name} "), Tone::Dim) };
        let width = text.len() as u16;
        strip.push(span(column, text, tone));
        column += width;
    }
    let place = if of == 0 { String::new() } else { format!("{}/{}", (at + 1).min(of), of) };
    vec![
        row(
            Band::Title,
            vec![span(1, "Moonshine settings", Tone::Heading), span(WHEN_AT - 8, "LB/RB or Tab: next tab", Tone::Dim)],
        ),
        row(Band::Plain, strip),
        limiter_row(),
        rule(),
        row(Band::Plain, vec![span(1, TABS[page].2, Tone::Dim), span(WHEN_AT + 10, place, Tone::Dim)]),
        rule(),
    ]
}

/// Where the `Limiter:` row's text starts: after its label, the text has
/// [`advisor::SUMMARY_MOST`] columns.
const LIMITER_AT: u16 = 10;

/// What limits the frame rate now (`larp_gpu::overlay::advisor`), under
/// the title on every page, so opening F10 says what to change.
fn limiter_row() -> Row {
    let (text, tone) = advisor::limiter();
    row(Band::Plain, vec![span(1, "Limiter:", Tone::Dim), span(LIMITER_AT, text, tone)])
}

fn control_row_view(s: &State, r: ControlRow) -> (&'static str, String, &'static str, &'static str) {
    match r {
        ControlRow::PadSetting(o) => {
            let opt = &s.opts[o];
            (opt.def.label, opt.text(opt.wanted), when_text(opt.when(s.live)).0, opt.def.about)
        }
        ControlRow::AimSensitivity => (
            "Aim sensitivity",
            format!("{:.4}", mnk::aim_sensitivity()),
            "now",
            "1:1 native mouse sensitivity (rad/count). Hotkeys: [ / ] adjust live.",
        ),
        ControlRow::StickSensitivity => (
            "Mouse stick sensitivity",
            format!("{:.3}", mnk::stick_sensitivity()),
            "now",
            "Mouse-to-right-stick speed (used on weapon wheel and Alt RightStickMouse).",
        ),
        ControlRow::InvertY => (
            "Invert Y",
            if mnk::invert_y() { "on" } else { "off" }.to_owned(),
            "now",
            "Invert vertical 1:1 mouse aiming.",
        ),
        ControlRow::SprintMode => (
            "Sprint mode",
            mnk::sprint_mode().as_str().to_owned(),
            "now",
            "Optional Auto-Sprint mode: tap (auto-tap A), holda (hold A), click/hold (LS for Standard FPS).",
        ),
        ControlRow::KeyboardDriving => (
            "Keyboard driving",
            if mnk::keyboard_driving_setting() { "on" } else { "off" }.to_owned(),
            "now",
            "W/S gas/brake or throttle, Shift/Ctrl lean or pitch, Space handbrake/boat jump, Q/E yaw, G gear. F5 toggles.",
        ),
        ControlRow::VehicleAutoCenter => (
            "Vehicle auto-center",
            match mnk::vehicle_auto_center_mode() {
                AutoCenterMode::Off => "off",
                AutoCenterMode::Auto => "auto (1.5s)",
                AutoCenterMode::On => "on",
            }
            .to_owned(),
            if crate::vehicle::auto_center_hook_active() { "now" } else { "next start" },
            "Vehicle follow camera: auto (1.5s mouse hold), off (never), or on (stock). F8 cycles live.",
        ),
        ControlRow::NativeActions => (
            "Native PC actions",
            if mnk::native_actions_enabled() { "on" } else { "off" }.to_owned(),
            "now",
            "Direct PC native controls: wheel weapon switch, H headlights, G quick-throw, X shoulder, Ctrl dive, RMB car aim.",
        ),
        ControlRow::WheelWeaponSwitch => (
            "Wheel weapon switch",
            if mnk::wheel_weapon_switch_enabled() { "on" } else { "off" }.to_owned(),
            "now",
            "Scroll wheel cycles weapons on foot and items inside Weapon Wheel (Map zoom and Menus unaffected).",
        ),
        ControlRow::AutoPadLayout => (
            "Automatic controller layout",
            if mnk::auto_pad_layout_enabled() { "on" } else { "off" }.to_owned(),
            "now",
            "Adapt on-foot keys to the controller layout. Turn off to send the buttons you mapped.",
        ),
        ControlRow::PromptStyle => (
            "Button prompts",
            mnk::prompt_mode().as_str().to_owned(),
            "next start",
            "On-screen icon style: auto (PC key caps with bindings.ini), keys, xbox, or playstation.",
        ),
        ControlRow::Bind(i) => {
            let m = mnk::CONTROLS[i];
            (m.label, mnk::format_binding(m.key), "rebind", m.about)
        }
        ControlRow::ResetDefaults => (
            "Reset Mouse & Keyboard",
            "press Enter".to_owned(),
            "now",
            "Restore all default Mouse & Keyboard settings and bindings in bindings.ini.",
        ),
    }
}

fn show_controls(s: &State) {
    let list = control_rows(s);
    let at = s.menu.cursor[CONTROLS_PAGE].min(list.len().saturating_sub(1));
    let top = s.menu.top[CONTROLS_PAGE];
    let mut rows = title_bar(CONTROLS_PAGE, at, list.len());

    for slot in 0..VISIBLE {
        let Some(&item) = list.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let selected = top + slot == at;
        let (label, value, when, _) = control_row_view(s, item);
        let label_tone = if selected { Tone::Heading } else { Tone::Text };
        let when_tone = match when {
            "next start" => Tone::Later,
            "rebind" => Tone::Dim,
            _ => Tone::Now,
        };
        let mut spans = vec![span(LABEL_AT, label, label_tone)];
        if selected && s.menu.rebind.is_some() {
            spans.push(span(VALUE_AT, "[ Press key... ]", Tone::Later));
            spans.push(span(WHEN_AT, "listening", Tone::Later));
        } else if let Some(e) = s.menu.edit.filter(|_| selected) {
            let value = match item {
                ControlRow::PadSetting(o) => s.opts[o].text(pick(e)),
                _ => control_choice_text(item, e),
            };
            spans.push(span(VALUE_AT, format!("< {value} >"), Tone::Value));
            spans.push(span(WHEN_AT, when, when_tone));
        } else {
            spans.push(span(VALUE_AT, value, Tone::Value));
            spans.push(span(WHEN_AT, when, when_tone));
        }
        rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
    }

    rows.push(rule());
    let about_text = list.get(at).map_or("", |&item| control_row_view(s, item).3);
    let mut about = wrap(about_text, (COLUMNS - 2) as usize);
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }

    let pad = match list.get(at) {
        Some(&ControlRow::PadSetting(o)) => Some(&s.opts[o]),
        _ => None,
    };
    let effect_text = if pad.is_some() {
        "Saved to settings.ini. Applies during gameplay. Menus always use the original stick response.".to_owned()
    } else if s.menu.rebind.is_some() {
        "Press any keyboard key or Mouse1..Mouse5 to bind. Esc cancels; Delete clears.".to_owned()
    } else if let Some(ControlRow::Bind(i)) = list.get(at).copied() {
        format!("Default: {}. Applies immediately and saves to bindings.ini.", mnk::CONTROLS[i].default_text)
    } else {
        "Applies immediately and saves to bindings.ini. F5 on-foot, F6 cursor, F8 auto-center, [/] sens. F1 shows every key.".to_owned()
    };
    let mut effect = wrap(&effect_text, (COLUMNS - 2) as usize);
    effect.resize(EFFECT_ROWS, String::new());
    for line in effect.into_iter().take(EFFECT_ROWS) {
        rows.push(row(
            Band::Plain,
            vec![span(1, line, if s.menu.rebind.is_some() { Tone::Later } else { Tone::Now })],
        ));
    }

    let status = s.menu.note.clone().unwrap_or_else(|| {
        if let Some(o) = pad {
            return super::ours_status(o.def);
        }
        match mnk::bindings_path() {
            Some(p) => format!("File: {}", p.display()),
            None => "Inactive: Mouse & Keyboard disabled (LARP_MNK=0, Enabled=0, or invalid bindings.ini).".to_owned(),
        }
    });
    let max_status = (COLUMNS - 2) as usize;
    let status = if status.chars().count() > max_status {
        let tail: String = status
            .chars()
            .rev()
            .take(max_status - 3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!("...{tail}")
    } else {
        status
    };
    rows.push(row(Band::Plain, vec![span(1, status, Tone::Later)]));
    rows.push(rule());
    let hints = if s.menu.rebind.is_some() {
        "Press key or Mouse1-5   Esc cancel   Delete clear"
    } else if s.menu.edit.is_some() {
        "Left/Right choose   A/Enter set   B/Esc cancel"
    } else {
        "Up/Down move  Left/Right tab  Enter edit/rebind  Esc close  F10 hide"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel { columns: COLUMNS, rows });
}

/// The panel for the menu as it stands, shown from the next present.
fn show(s: &mut State) {
    let page = s.menu.page;
    s.menu.limiter_seen = advisor::generation();
    let mut previous = s.menu.slider.take();
    if page == CONTROLS_PAGE {
        show_controls(s);
        return;
    }
    if page == PRESETS_PAGE {
        show_presets(s);
        return;
    }
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let top = s.menu.top[page];
    let mut rows = title_bar(page, at, list.len());
    for slot in 0..VISIBLE {
        let Some(&o) = list.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let opt = &s.opts[o];
        let selected = top + slot == at;
        if opt.def.target == Target::FirstPersonFov {
            let edit = s.menu.edit.filter(|_| selected);
            rows.push(fov::row(opt, selected, edit));
            if selected || s.menu.edit.is_none() {
                s.menu.slider = Some(previous.take().unwrap_or_else(|| fov::Slider::new(top + slot, o)));
            }
            continue;
        }
        let label_tone = if selected { Tone::Heading } else { Tone::Text };
        let mut spans = vec![span(LABEL_AT, opt.def.label, label_tone)];
        match (&opt.env, s.menu.edit.filter(|_| selected)) {
            (Some((text, _)), _) => {
                spans.push(span(VALUE_AT, text.clone(), Tone::Fixed));
                spans.push(span(WHEN_AT, "environment", Tone::Fixed));
            }
            (None, Some(e)) => {
                spans.push(span(
                    VALUE_AT,
                    format!("< {} >", opt.text(pick(e))),
                    Tone::Value,
                ));
                let (w, t) = when_text(opt.when(s.live));
                spans.push(span(WHEN_AT, w, t));
            }
            (None, None) => {
                // Left at default it is dim; a value of the player's own stands out.
                let tone = if opt.wanted.is_some() { Tone::Value } else { Tone::Dim };
                spans.push(span(VALUE_AT, opt.text(opt.wanted), tone));
                let (w, t) = when_text(opt.when(s.live));
                spans.push(span(WHEN_AT, w, t));
            }
        }
        rows.push(row(
            if selected {
                Band::Selected
            } else {
                Band::Plain
            },
            spans,
        ));
    }
    rows.push(rule());
    let selected = list.get(at).map(|&o| &s.opts[o]);
    let mut about = selected.map_or_else(Vec::new, |o| wrap(o.def.about, (COLUMNS - 2) as usize));
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    let (effect, effect_tone, state_line) = match selected {
        Some(o) => match (&o.env, o.def.env) {
            (Some((text, _)), Some(var)) => (
                format!("Fixed by {var}={text} in the environment; the file's value is not used."),
                Tone::Fixed,
                if o.def.target == Target::UpscalerScale {
                    super::ours_status(o.def)
                } else {
                    String::new()
                },
            ),
            _ => {
                let when = o.when(s.live);
                let tone = if matches!(when, When::Now | When::Reset) {
                    Tone::Now
                } else {
                    Tone::Later
                };
                let running = if o.wanted != o.running && !matches!(when, When::Now | When::Reset) {
                    format!("This run: {}.", o.text(o.running))
                } else {
                    super::ours_status(o.def)
                };
                (file::when(when), tone, running)
            }
        },
        None => (String::new(), Tone::Dim, String::new()),
    };
    let mut effect = wrap(&effect, (COLUMNS - 2) as usize);
    effect.resize(EFFECT_ROWS, String::new());
    for line in effect.into_iter().take(EFFECT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, effect_tone)]));
    }
    let line = s.menu.note.clone().unwrap_or(state_line);
    rows.push(row(Band::Plain, vec![span(1, line, Tone::Later)]));
    if s.menu.note.is_none() && s.manager.is_none() && selected.is_some_and(|o| o.def.target.in_block()) {
        let last = rows.len() - 1;
        rows[last] = row(
            Band::Plain,
            vec![span(
                1,
                "No hooks for this build: the title's settings are not changed.",
                Tone::Fixed,
            )],
        );
    }
    rows.push(rule());
    let hints = if s.menu.edit.is_some() && selected.is_some_and(|o| o.def.target == Target::FirstPersonFov) {
        "Left/Right adjust   Down reset   A/Enter save   B/Esc cancel"
    } else if s.menu.edit.is_some() {
        "Left/Right choose   A/Enter set   B/Esc cancel"
    } else {
        "Up/Down move   Left/Right tab   A/Enter change   B/Esc close   F10 hide"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel {
        columns: COLUMNS,
        rows,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_menu() -> State {
        State {
            path: Default::default(),
            file: file::File::parse(""),
            opts: Vec::new(),
            menu: Menu { open: true, ..Menu::default() },
            manager: None,
            live: false,
            applied: false,
        }
    }

    fn menu_with_options() -> State {
        let mut s = open_menu();
        s.opts = crate::settings::options(&s.path, &s.file);
        s
    }

    #[test]
    fn the_hdr_sliders_and_the_alerts_are_on_the_display_tab() {
        let s = menu_with_options();
        let keys: Vec<_> = on_page(&s, DISPLAY_PAGE).into_iter().map(|i| s.opts[i].def.key).collect();
        let hdr = keys.iter().position(|&k| k == "hdr").unwrap();
        assert_eq!(
            keys[hdr..hdr + 5],
            ["hdr", "hdr_peak_brightness", "hdr_black_level", "hdr_brightness", "hdr_paper_white"]
        );
        assert!(keys.contains(&"panel_scale") && keys.contains(&"perf_alerts"));
        let pad: Vec<_> = on_page(&s, CONTROLS_PAGE).into_iter().map(|i| s.opts[i].def.key).collect();
        assert_eq!(pad, ["left_stick_sensitivity", "left_stick_curve", "right_stick_sensitivity", "right_stick_curve"]);
        // What the alerts' last line says about where to turn them off.
        assert_eq!(TABS[DISPLAY_PAGE].1, "Display");
        assert!(advisor::alert_lines(advisor::Cause::Shaders { left: 1 })[2].contains("F10 -> Display -> Perf Alerts"));
    }

    #[test]
    fn page_keys_and_arrows_wrap_and_preserve_scroll_positions() {
        let mut s = menu_with_options();
        assert_eq!(s.menu.page, 0);
        for page in 0..PAGE_COUNT {
            assert_eq!(s.menu.page, page);
            assert_eq!((s.menu.cursor[page], s.menu.top[page]), (0, 0));
            act_on(&mut s, UP);
            assert!(s.menu.cursor[page] > 0, "{page}");
            act_on(&mut s, NEXT_PAGE);
        }
        assert_eq!(s.menu.page, 0);
        let positions = (s.menu.cursor, s.menu.top);
        for (action, back) in [(PREV_PAGE, true), (RIGHT, false), (LEFT, true), (NEXT_PAGE, false)] {
            for step in 1..=PAGE_COUNT {
                act_on(&mut s, action);
                assert_eq!(s.menu.page, if back { PAGE_COUNT - step } else { step % PAGE_COUNT });
                assert_eq!((s.menu.cursor, s.menu.top), positions);
            }
        }
    }

    #[test]
    fn fov_slider_activates_only_on_the_camera_tab() {
        let mut s = menu_with_options();
        show(&mut s);
        assert!(s.menu.slider.is_none());
        go_to(&mut s, "first_person_fov");
        assert_eq!(s.menu.page, CAMERA_PAGE);
        let row = s.menu.cursor[CAMERA_PAGE];
        show(&mut s);
        assert!(s.menu.slider.is_some());
        act_on(&mut s, CONFIRM);
        show(&mut s);
        assert!(s.menu.slider.is_some() && s.menu.edit.is_some());
        act_on(&mut s, CONFIRM);
        act_on(&mut s, NEXT_PAGE);
        show(&mut s);
        assert!(s.menu.slider.is_none());
        act_on(&mut s, PREV_PAGE);
        show(&mut s);
        assert_eq!(s.menu.cursor[CAMERA_PAGE], row);
        assert!(s.menu.slider.is_some());
        overlay::hide();
    }

    #[test]
    fn controller_rows_save_cancel_and_reset_without_mouse_or_keyboard() {
        // Keep live stick settings, bindings and the overlay private to this test.
        const CHILD: &str = "LARP_TEST_PAD_MENU";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env(CHILD, "1")
                .env("LARP_MNK", "0")
                .output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed;"), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
            return;
        }
        assert!(!mnk::enabled());
        let mut s = menu_with_options();
        s.menu.page = CONTROLS_PAGE;
        let path = std::env::temp_dir().join(format!("larp-pad-menu-{}.ini", std::process::id()));
        let text = "[picture]\n; keep\nperf_alerts = auto\n";
        std::fs::write(&path, text).unwrap();
        s.file = file::File::parse(text);
        let rows = control_rows(&s);
        let options = on_page(&s, CONTROLS_PAGE);
        assert_eq!(options.len(), 4);
        for (at, o) in options.into_iter().enumerate() {
            assert!(matches!(rows[at], ControlRow::PadSetting(i) if i == o));
            assert_eq!(s.menu.cursor[CONTROLS_PAGE], at);
            assert!(super::super::ours_status(s.opts[o].def).contains("inactive"));
            let (_, value, when, _) = control_row_view(&s, rows[at]);
            assert_eq!(value, s.opts[o].text(None));
            assert_eq!(when, "now");
            act_on(&mut s, CONFIRM);
            assert_eq!(s.menu.edit, Some(0));
            act_on(&mut s, LEFT);
            let last = s.opts[o].def.choices.len();
            assert_eq!(s.menu.edit, Some(last));
            show(&mut s);
            act_on(&mut s, BACK);
            assert!(s.menu.open && s.menu.edit.is_none());
            let before = s.file.text();
            // A file cannot be its own parent directory. Saving must fail.
            s.path = path.join("settings.ini");
            for action in [CONFIRM, LEFT, CONFIRM] {
                act_on(&mut s, action);
            }
            assert!(s.menu.note.as_deref().unwrap().contains("Could not save"));
            assert_eq!((s.opts[o].wanted, s.opts[o].running), (None, None));
            assert_eq!(s.file.text(), before);
            s.path = path.clone();
            for (direction, expected) in [(LEFT, Some(last - 1)), (RIGHT, None)] {
                for action in [CONFIRM, direction, CONFIRM] {
                    act_on(&mut s, action);
                }
                assert_eq!((s.opts[o].wanted, s.opts[o].running), (expected, expected));
                assert!(s.opts[o].queued.is_none());
                let saved = std::fs::read_to_string(&path).unwrap();
                assert!(saved.contains("; keep") && saved.contains("perf_alerts = auto"));
                assert_eq!(crate::settings::options(&path, &file::File::parse(&saved))[o].wanted, expected);
            }
            act_on(&mut s, DOWN);
        }
        act_on(&mut s, CONFIRM);
        assert!(s.menu.note.as_deref().unwrap().contains("Mouse & Keyboard inactive"));
        let first = rows.iter().position(|row| matches!(row, ControlRow::Bind(0))).unwrap();
        while s.menu.cursor[CONTROLS_PAGE] < first {
            act_on(&mut s, DOWN);
        }
        assert_eq!(s.menu.top[CONTROLS_PAGE] + VISIBLE, first + 1);
        show(&mut s);
        assert!(matches!(rows.last(), Some(ControlRow::ResetDefaults)));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn automatic_pad_layout_is_one_switch_outside_the_action_list() {
        let rows = control_rows(&menu_with_options());
        assert_eq!(rows.iter().filter(|r| matches!(r, ControlRow::AutoPadLayout)).count(), 1);
        assert_eq!(control_choice_count(ControlRow::AutoPadLayout), 2);
        assert_eq!(control_choice_text(ControlRow::AutoPadLayout, 0), "off");
        assert_eq!(control_choice_text(ControlRow::AutoPadLayout, 1), "on");
        assert!(!mnk::CONTROLS.iter().any(|m| m.key == "AutoPadLayout"));
    }

    #[test]
    fn close_returns_gameplay_at_the_deadline_and_tracks_only_the_original_press() {
        for (action, keys) in [(TOGGLE, &[0x79][..]), (BACK, &[0x1b][..]), (PAD_BACK, &[][..])] {
            let mut s = open_menu();
            // Controls accepts Back without a settings file or picture rows.
            s.menu.page = CONTROLS_PAGE;
            assert!(poll(&mut s, action, true, keys));
            assert!(!s.menu.open);
            assert!(poll(&mut s, action, true, keys));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            let mut moving = keys.to_vec();
            moving.push(b'W');
            assert!(!poll(&mut s, action | UP, true, &moving));
            assert_eq!(s.menu.swallow.as_ref().unwrap().sources, action);
            assert!(!poll(&mut s, UP, true, b"W"));
            assert!(s.menu.swallow.is_none());
            assert!(!poll(&mut s, 0, false, &[]));
            assert!(!poll(&mut s, BACK, true, &[0x1b]));
        }
    }

    #[test]
    fn closing_back_follows_only_continuous_visible_connections() {
        use crate::modules::gameinput::back_sample;
        let sample = |reports: &[(u64, bool)]| back_sample(true, Some((1, true)), true, reports);
        let hid = sample(&[(8, true)]);
        let replaced = sample(&[(7, true), (8, false)]);
        let disconnected = sample(&[(7, true)]);
        let overlap = back_sample(false, Some((1, true)), false, &[(8, true)]);
        let host = back_sample(false, Some((1, true)), false, &[]);
        let script = back_sample(false, None, true, &[]);
        let script_on_idle_pad = back_sample(false, Some((1, false)), true, &[]);
        assert_eq!(script_on_idle_pad.held, SCRIPT_BACK);
        let both = back_sample(false, Some((1, true)), true, &[]);
        assert_eq!(hid.held, PAD_BACK << 4);
        assert_eq!(sample(&[(7, false), (8, true)]).held, 0);
        assert_eq!(both.held, PAD_BACK | SCRIPT_BACK);
        assert_eq!(overlap.held, PAD_BACK | (PAD_BACK << 4));
        let read = |s: &mut State, b: BackPads| poll_with_pad_ids(s, b.held, b.held != 0, &[], b.ids);
        for (first, next, last, taken) in [
            (hid, hid, hid, true),
            (hid, replaced, replaced, false),
            (hid, replaced, hid, false),
            (hid, disconnected, disconnected, false),
            (overlap, host, host, true),
            (overlap, hid, hid, true),
            (host, both, script, false),
            (script, both, host, false),
            (script_on_idle_pad, both, host, false),
            (both, script, script, true),
            (host, host, back_sample(false, Some((2, true)), false, &[]), false),
            (both, hid, hid, false),
        ] {
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            assert!(read(&mut s, first));
            assert!(!s.menu.open);
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now() + Duration::from_secs(3600);
            assert!(read(&mut s, next));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!read(&mut s, last));
            assert_eq!(s.menu.swallow.is_some(), taken, "{first:?} -> {next:?} -> {last:?}");
        }
    }

    fn poll_back(s: &mut State, sources: u32) -> bool {
        let keys: &[u8] = if sources & BACK != 0 { &[0x1b] } else { &[] };
        poll(s, sources, sources != 0, keys)
    }

    #[test]
    fn back_handoff_without_a_neutral_poll_keeps_only_the_grace_period() {
        for (first, second) in [(BACK, PAD_BACK), (PAD_BACK, BACK), (PAD_BACK, PAD_BACK << 1)] {
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            assert!(poll_back(&mut s, first));
            assert!(!s.menu.open);
            assert!(poll_back(&mut s, second));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll_back(&mut s, second));
            assert!(s.menu.swallow.is_none());
        }
    }

    #[test]
    fn back_handoff_during_overlap_waits_only_for_continuous_closing_presses() {
        for (first, second) in [(BACK, PAD_BACK), (PAD_BACK, BACK), (PAD_BACK << 4, PAD_BACK << 1)] {
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            assert!(poll_back(&mut s, first));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll_back(&mut s, first | second));
            assert_eq!(s.menu.swallow.as_ref().unwrap().sources, first);
            assert!(!poll_back(&mut s, second));
            assert!(s.menu.swallow.is_none());

            // Both closed together. Once released, the first button cannot
            // take over again when the second is finally released.
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            assert!(poll_back(&mut s, first | second));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll_back(&mut s, second));
            assert!(!poll_back(&mut s, first | second));
            assert_eq!(s.menu.swallow.as_ref().unwrap().sources, second);
            assert!(!poll_back(&mut s, first));
            assert!(s.menu.swallow.is_none());
        }
    }

    #[test]
    fn back_handoff_does_not_turn_edit_cancel_into_a_second_navigation_press() {
        let mut s = open_menu();
        // Redraw an in-memory settings row without loading live bindings.
        s.opts = crate::settings::options(&s.path, &s.file);
        s.opts.retain(|o| o.def.key == "reflection_quality");
        s.menu.page = GAME_PAGE;
        s.menu.edit = Some(0);
        assert!(poll_back(&mut s, PAD_BACK));
        assert!(s.menu.open && s.menu.edit.is_none());
        let mut ids = [0; BACK_PADS];
        ids[0] = 7;
        assert!(poll_with_pad_ids(&mut s, PAD_BACK, true, &[], ids));
        assert!(s.menu.open);
        assert!(poll_back(&mut s, PAD_BACK | BACK));
        assert!(poll_back(&mut s, BACK));
        assert!(s.menu.open);
        assert!(poll_back(&mut s, 0));
        assert!(poll_back(&mut s, BACK));
        assert!(!s.menu.open);
    }

    #[test]
    fn a_neutral_poll_releases_immediately_but_drift_and_unrelated_holds_are_bounded() {
        let mut s = open_menu();
        assert!(poll(&mut s, TOGGLE, true, &[0x79]));
        assert!(!poll(&mut s, 0, false, &[]));
        assert!(!poll(&mut s, 0, true, b"W"));

        // A trigger or mild drift contributes only to "anything". Larger
        // left-stick drift also contributes a menu direction.
        for (held, keys) in [(0, &[][..]), (UP, &[][..]), (0, &b"W"[..]), (BACK, &[0x1b][..])] {
            let mut s = open_menu();
            assert!(poll(&mut s, TOGGLE | held, true, &[0x79]));
            assert!(poll(&mut s, held, true, keys));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll(&mut s, held, true, keys));
            assert!(s.menu.swallow.is_none());
            assert!(!poll(&mut s, held, true, keys));
        }
    }

    #[test]
    fn reopening_cancels_the_previous_hold_and_a_new_back_press_is_not_the_old_one() {
        let mut s = open_menu();
        assert!(poll(&mut s, TOGGLE, true, &[0x79]));
        assert!(poll(&mut s, 0, true, &[]));
        assert!(poll(&mut s, TOGGLE, true, &[0x79]));
        assert!(s.menu.open && s.menu.swallow.is_none());
        assert!(poll(&mut s, 0, false, &[]));
        s.menu.page = CONTROLS_PAGE;
        assert!(poll(&mut s, PAD_BACK, true, &[]));
        assert!(poll(&mut s, 0, true, &[]));
        s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
        assert!(!poll(&mut s, PAD_BACK, true, &[]));
    }

    #[test]
    fn escape_cancels_even_when_confirm_releases_in_the_same_poll() {
        for confirm in [0, CONFIRM] {
            let mut s = open_menu();
            s.menu.rebind = Some(Rebind { control_idx: 0, wait_release: true, ignored: Vec::new() });
            assert!(poll(&mut s, CONFIRM, true, &[0x0d]));
            assert!(poll(&mut s, confirm | BACK, true, &[0x1b]));
            assert!(s.menu.open && s.menu.rebind.is_none());
            assert_eq!(s.menu.note.as_deref(), Some("Rebind cancelled."));
            assert!(poll(&mut s, BACK, true, &[0x1b, b'K']));
            assert!(s.menu.open && s.menu.rebind.is_none());
        }
    }

    #[test]
    fn escape_beats_a_fresh_key_and_click_on_release_or_during_rebind() {
        use windows_sys::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN;

        // The bindings store and mouse queue are process-wide. An empty file
        // loads built-in defaults. Block the atomic writer even on regression.
        const CHILD: &str = "LARP_TEST_REBIND_ESCAPE";
        let Some(root) = std::env::var_os(CHILD) else {
            let root = std::env::temp_dir().join(format!("larp-rebind-{}", std::process::id()));
            std::fs::create_dir(&root).unwrap();
            let path = root.join("bindings.ini");
            std::fs::File::create_new(&path).unwrap();
            let blocker = path.with_extension("ini.new");
            std::fs::create_dir(&blocker).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env(CHILD, &root)
                .env("LARP_MNK", "1")
                .env("LARP_MNK_BINDINGS", &path)
                .env("LARP_DATA_DIR", &path)
                .output();
            std::fs::remove_dir(blocker).unwrap();
            std::fs::remove_file(path).unwrap();
            std::fs::remove_dir(root).unwrap();
            let output = output.unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed;"),
                "{stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let root = std::path::PathBuf::from(root);
        let path = root.join("bindings.ini");
        assert_eq!(root.parent(), Some(std::env::temp_dir().as_path()));
        assert_eq!(std::env::var_os("LARP_MNK_BINDINGS").as_deref(), Some(path.as_os_str()));
        assert!(path.is_file() && path.with_extension("ini.new").is_dir());
        assert_eq!(mnk::bindings_path(), Some(path));

        for (capturing, click) in [(false, false), (true, false), (true, true)] {
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            s.menu.cursor[CONTROLS_PAGE] = control_rows(&s)
                .iter()
                .position(|r| matches!(r, ControlRow::Bind(0)))
                .unwrap();
            assert!(poll(&mut s, CONFIRM, true, &[0x0d, b'W']));
            assert!(s.menu.rebind.as_ref().unwrap().wait_release);
            if capturing {
                assert!(poll(&mut s, 0, true, b"W"));
                assert!(!s.menu.rebind.as_ref().unwrap().wait_release);
            }
            if click {
                assert_eq!(mnk::window_message(std::ptr::null_mut(), WM_LBUTTONDOWN, 0, 0), Some(0));
            }
            // K precedes Escape so ordinary first-key selection would try to save.
            assert!(poll(&mut s, BACK, true, &[b'W', b'K', 0x1b]));
            assert!(s.menu.open && s.menu.rebind.is_none());
            // A save attempt, including a failed one, reports a different note.
            assert_eq!(s.menu.note.as_deref(), Some("Rebind cancelled."));
            assert_eq!(mnk::take_rebind_mouse_vk(), None);
            assert!(poll(&mut s, BACK, true, &[b'W', b'K', 0x1b]));
            assert!(s.menu.open);

            // Start another edit without releasing W or K. Neither key nor
            // the cancelled click may complete it, even after both keys lift.
            assert!(poll(&mut s, CONFIRM, true, &[0x0d, b'W', b'K']));
            assert!(poll(&mut s, 0, true, b"WK"));
            assert!(poll(&mut s, 0, true, b"WK"));
            assert!(poll(&mut s, 0, false, &[]));
            let rb = s.menu.rebind.as_mut().unwrap();
            assert!(!rb.wait_release);
            assert_eq!(rb.next_key(b"K"), Some(b'K'));
            assert!(poll(&mut s, BACK, true, &[0x1b]));
            assert_eq!(s.menu.note.as_deref(), Some("Rebind cancelled."));
        }
    }

    #[test]
    fn rebind_ignores_preexisting_keys_and_f10_can_always_close() {
        let mut s = open_menu();
        s.menu.rebind = Some(Rebind { control_idx: 0, wait_release: true, ignored: Vec::new() });
        assert!(poll(&mut s, CONFIRM, true, &[0x0d, b'W']));
        assert!(poll(&mut s, 0, true, b"W"));
        let rb = s.menu.rebind.as_mut().unwrap();
        assert!(!rb.wait_release);
        assert_eq!(rb.next_key(b"W"), None);
        assert_eq!(rb.next_key(&[b'W', 0x10, b'K']), Some(b'K'));
        assert_eq!(rb.next_key(&[]), None);
        assert_eq!(rb.next_key(b"W"), Some(b'W'));
        // Escape cancels the rebind. A held Escape must not close the menu too.
        assert!(poll(&mut s, BACK, true, &[0x1b]));
        assert!(s.menu.open && s.menu.rebind.is_none());
        assert!(poll(&mut s, BACK, true, &[0x1b]));
        assert!(s.menu.open);
        assert!(poll(&mut s, BACK | TOGGLE, true, &[0x1b, 0x79]));
        assert!(!s.menu.open);
        for wait_release in [false, true] {
            let mut s = open_menu();
            s.menu.rebind = Some(Rebind { control_idx: 0, wait_release, ignored: Vec::new() });
            assert!(poll(&mut s, CONFIRM | TOGGLE, true, &[0x0d, 0x79]));
            assert!(!s.menu.open && s.menu.rebind.is_none());
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll(&mut s, TOGGLE, true, &[0x79]));
            assert_eq!(s.menu.swallow.as_ref().unwrap().sources, TOGGLE);
            assert!(!poll(&mut s, CONFIRM, true, &[0x0d]));
        }
    }

    #[test]
    fn reflection_quality_waits_for_restart_in_both_directions() {
        use crate::settings::{BLOCK_SIZE, applying, load};
        use std::sync::atomic::Ordering;

        // load and applying touch process-wide settings shared with other tests.
        const CHILD: &str = "LARP_TEST_REFLECTION_RESTART";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed;"),
                "{stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        let root = std::env::temp_dir().join(format!("larp-reflections-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("settings.ini");
        std::fs::write(&path, "[untested]\nreflection_quality = default\n").unwrap();
        let apply = |title: i32| {
            let mut block = [0u8; BLOCK_SIZE];
            block[0x4c4..0x4c8].copy_from_slice(&title.to_le_bytes());
            // SAFETY: this test owns a complete, writable settings block.
            unsafe { applying(block.as_mut_ptr()) };
            i32::from_le_bytes(block[0x4c4..0x4c8].try_into().unwrap())
        };
        load(path.clone());
        assert_eq!(apply(0), 0);
        for (actions, saved, title, current, next) in [
            (&[LEFT][..], "ultra", 0, 0, 3),
            (&[RIGHT, RIGHT][..], "low", 1, 3, 0),
            (&[LEFT][..], "default", 1, 0, 1),
        ] {
            {
                let mut guard = state();
                let s = guard.as_mut().unwrap();
                s.live = true;
                s.menu.page = GAME_PAGE;
                let rows = on_page(s, GAME_PAGE);
                let row = rows.iter()
                    .position(|&i| s.opts[i].def.key == "reflection_quality")
                    .unwrap();
                s.menu.cursor[GAME_PAGE] = row;
                act_on(s, CONFIRM);
                for &action in actions {
                    act_on(s, action);
                }
                act_on(s, CONFIRM);
                let opt = &s.opts[rows[row]];
                assert_eq!(when_text(opt.when(s.live)).0, "next start");
                assert_ne!(opt.wanted, opt.running);
                assert_eq!(opt.queued, None);
                assert!(!QUEUED.load(Ordering::Acquire));
            }
            assert_eq!(apply(title), current);
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                format!("[untested]\nreflection_quality = {saved}\n")
            );
            load(path.clone());
            assert_eq!(apply(1), next);
        }

        let mut guard = state();
        let s = guard.as_mut().unwrap();
        s.live = true;
        for (key, when) in [("mirror_quality", When::Reset), ("particle_quality", When::Now)] {
            let i = s.opts.iter().position(|o| o.def.key == key).unwrap();
            assert_eq!(s.opts[i].when(s.live), when);
            change(s, i, Some(1));
            assert_eq!(s.opts[i].queued, Some(Some(1)));
            assert!(QUEUED.swap(false, Ordering::AcqRel));
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn the_limiter_row_fits_and_follows_the_advisor() {
        let r = limiter_row();
        assert_eq!(r.band, Band::Plain);
        assert_eq!(r.spans[0].text, "Limiter:");
        assert!(1 + r.spans[0].text.len() < usize::from(LIMITER_AT));
        assert_eq!(r.spans[1].column, LIMITER_AT);
        // Every summary the advisor makes fits the menu's width.
        assert!(usize::from(LIMITER_AT) + advisor::SUMMARY_MOST <= usize::from(COLUMNS));
        assert!(r.spans[1].text.chars().count() <= advisor::SUMMARY_MOST);
        // Drawing records the advisor's generation, so the menu redraws
        // only when the summary moves.
        let mut s = open_menu();
        s.menu.limiter_seen = u64::MAX;
        show(&mut s);
        assert_ne!(s.menu.limiter_seen, u64::MAX);
        s.menu.page = CONTROLS_PAGE;
        s.menu.limiter_seen = u64::MAX;
        show(&mut s);
        assert_ne!(s.menu.limiter_seen, u64::MAX);
        overlay::hide();
    }

    #[test]
    fn upscaler_mode_default_fits_and_resets_without_baking_in_the_profile() {
        use crate::console::{self, Console};
        // The profile and frame-reset hooks are process-wide.
        const CHILD: &str = "LARP_TEST_F10_UPSCALER";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env(CHILD, "1")
                .output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed;"), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
            return;
        }
        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-upscaler-menu-{}.ini", std::process::id()));
        let contents = "[picture]\nupscaler = off\nupscaler_mode = performance\n";
        std::fs::write(&s.path, contents).unwrap();
        s.file = file::File::parse(contents);
        s.opts = crate::settings::options(&s.path, &s.file);
        let i = s.opts.iter().position(|o| o.def.target == Target::UpscalerScale).unwrap();
        s.opts[i].env = None;
        let def = s.opts[i].def;
        assert!(on_page(&s, UPSCALE_PAGE).contains(&i));
        assert!(wrap(def.about, (COLUMNS - 2) as usize).len() <= ABOUT_ROWS);
        assert!(def.label.len() < usize::from(VALUE_AT - LABEL_AT));
        for (profile, label) in [
            (Console::SeriesX, "default (performance)"),
            (Console::SeriesS, "default (quality)"),
            (Console::SeriesX, "default (performance)"),
        ] {
            console::set(profile);
            assert_eq!(s.opts[i].text(None), label);
            assert!(format!("< {label} >").len() < usize::from(WHEN_AT - VALUE_AT));
            assert_eq!(s.opts[i].text(s.opts[i].wanted), "performance");
        }
        console::set(Console::SeriesS);
        let mut request = 0_u8;
        larp_gpu::dlss::reset_hooked(&raw mut request as usize);
        larp_gpu::dlss::render_thread_hooked();
        assert_eq!(s.opts[i].when(s.live), When::Reset);
        let performance = s.opts[i].wanted;
        for choice in [None, performance, None] {
            change(&mut s, i, choice);
            assert_eq!(s.opts[i].running, choice);
            assert_eq!(s.opts[i].text(choice), if choice.is_some() { "performance" } else { "default (quality)" });
            let saved = std::fs::read_to_string(&s.path).unwrap();
            assert!(saved.contains("upscaler = off"));
            assert_eq!(crate::settings::options(&s.path, &file::File::parse(&saved))[i].running, choice);
        }
        std::fs::remove_file(s.path).unwrap();
    }

    #[test]
    fn rain_fix_changes_live_and_reset_restores_the_launcher_default() {
        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-rain-menu-{}.ini", std::process::id()));
        let contents = "[picture]\nrain_fix = default\n; keep\n";
        std::fs::write(&s.path, contents).unwrap();
        s.file = file::File::parse(contents);
        s.opts = crate::settings::options(&s.path, &s.file);
        let i = s.opts.iter().position(|o| o.def.target == Target::RainFix).unwrap();
        assert!(on_page(&s, WORLD_PAGE).contains(&i));
        assert_eq!(s.opts[i].when(false), When::Now);
        assert_eq!(s.opts[i].written(), None);
        for (pick, expected) in [(Some(1), Some(true)), (Some(0), Some(false)), (None, None)] {
            change(&mut s, i, pick);
            assert_eq!(crate::settings::rain_fix(), expected);
            let saved = std::fs::read_to_string(&s.path).unwrap();
            assert!(saved.contains("; keep"));
            let reread = crate::settings::options(&s.path, &file::File::parse(&saved));
            assert_eq!(reread[i].running, pick);
        }
        std::fs::remove_file(s.path).unwrap();
    }

    #[test]
    fn neural_rendering_round_trips_launcher_and_f10_choices() {
        use crate::settings::options;
        use larp_gpu::dlss::nr;

        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-nr-menu-{}.ini", std::process::id()));
        let launcher = "[picture]\nneural_rendering = off\nneural_rendering_scale = 75%\n; keep\n";
        std::fs::write(&s.path, launcher).unwrap();
        s.file = file::File::parse(launcher);
        s.opts = options(&s.path, &s.file);
        let find = |target| s.opts.iter().position(|o| o.def.target == target).unwrap();
        let on = find(Target::NeuralRendering);
        let scale = find(Target::NeuralRenderingScale);
        for index in [on, scale] {
            let opt = &s.opts[index];
            assert!(on_page(&s, EXPERT_PAGE).contains(&index));
            assert!(wrap(opt.def.about, (COLUMNS - 2) as usize).len() <= ABOUT_ROWS);
            assert!(opt.def.label.chars().count() < usize::from(VALUE_AT - LABEL_AT));
            assert_eq!(opt.when(false), When::Now);
            crate::settings::ours(opt.def.target, opt.written());
        }
        assert!(!nr::asked());
        assert_eq!(nr::scale(), 0.75);
        change(&mut s, on, Some(1));
        change(&mut s, scale, Some(2));
        assert!(nr::asked());
        assert_eq!(nr::scale(), 0.5);
        assert!(nr::status().chars().count() <= usize::from(COLUMNS - 2));
        let saved = std::fs::read_to_string(&s.path).unwrap();
        assert!(saved.contains("; keep"));
        let reread = options(&s.path, &file::File::parse(&saved));
        assert_eq!(reread[on].written(), Some(1.0));
        assert_eq!(reread[scale].written(), Some(0.5));
        change(&mut s, on, None);
        change(&mut s, scale, None);
        assert!(!nr::asked());
        assert_eq!(nr::scale(), 1.0);
        std::fs::remove_file(s.path).unwrap();
    }

    /// The screen effects' help texts carry their warnings: each is shown whole in the
    /// panel's rows for it, and each label fits before the value's column.
    #[test]
    fn every_menu_option_is_on_one_tab_and_the_strip_fits() {
        let strip: usize = TABS.iter().map(|(_, name, _)| name.len() + 2).sum();
        assert!(strip < usize::from(COLUMNS), "{strip}");
        for (_, _, about) in TABS {
            assert!(about.chars().count() <= usize::from(WHEN_AT + 10 - 2), "{about}");
        }
        for def in larp_game::settings::SETTINGS {
            let tab = tab_of(def);
            assert_ne!(tab, Tab::Presets, "{}", def.key);
            assert_eq!(tab == Tab::Controls, def.key.contains("_stick_"), "{}", def.key);
            assert_eq!(TABS.iter().filter(|(t, ..)| *t == tab).count(), 1, "{}", def.key);
            assert_eq!(tab == Tab::Game, def.page == Page::Untested, "{}", def.key);
        }
        assert_eq!(TABS[GAME_PAGE].0, Tab::Game);
        assert_eq!(TABS[EXPERT_PAGE].0, Tab::Expert);
    }

    #[test]
    fn the_hdr_sliders_follow_the_hdr_switch_on_the_display_tab() {
        let keys: Vec<_> = larp_game::settings::SETTINGS
            .iter()
            .filter(|def| tab_of(def) == Tab::Display && !def.at_launch() && !def.ini_only())
            .map(|def| def.key)
            .collect();
        let hdr = keys.iter().position(|&k| k == "hdr").unwrap();
        assert_eq!(
            keys[hdr..hdr + 5],
            ["hdr", "hdr_peak_brightness", "hdr_black_level", "hdr_brightness", "hdr_paper_white"]
        );
    }

    #[test]
    fn presets_name_only_options_and_values_there_are() {
        use larp_game::settings::SETTINGS;
        for preset in PRESETS {
            assert!(preset.name.chars().count() < usize::from(VALUE_AT + 6 - LABEL_AT), "{}", preset.name);
            assert!(wrap(preset.about, (COLUMNS - 2) as usize).len() <= ABOUT_ROWS + EFFECT_ROWS, "{}", preset.name);
            match preset.set {
                PresetSet::Keys(keys) => {
                    for (i, (key, text)) in keys.iter().enumerate() {
                        let def = SETTINGS.iter().find(|s| s.key == *key).unwrap_or_else(|| panic!("{key}"));
                        assert!(!def.at_launch() && !def.ini_only() && def.page == Page::Picture, "{key}");
                        assert!(*text == "default" || def.choices.iter().any(|c| c.text == *text), "{key} = {text}");
                        assert!(keys[..i].iter().all(|(k, _)| k != key), "{key} twice in {}", preset.name);
                    }
                }
                PresetSet::GameLevel(Some(level)) => {
                    assert!(SETTINGS.iter().any(|s| tab_of(s) == Tab::Game && s.choices.iter().any(|c| c.text == level)));
                }
                PresetSet::GameLevel(None) => {}
            }
        }
    }

    #[test]
    fn a_preset_counts_what_differs_and_passes_over_what_the_environment_fixes() {
        use crate::settings::options;

        let mut s = open_menu();
        s.file = file::File::parse("[picture]\nupscaler_mode = performance\nframe_generation = 2x\n");
        s.opts = options(&s.path, &s.file);
        let performance = PRESETS.iter().find(|p| p.name == "Performance").unwrap();
        let picks = preset_picks(&s, performance);
        let (differ, of) = preset_differs(&s, performance);
        assert_eq!(of, picks.len());
        // The mode and the generated frames stand as the preset has them already.
        let stands = |key: &str| picks.iter().any(|&(o, to)| s.opts[o].def.key == key && s.opts[o].wanted == to);
        assert!(stands("upscaler_mode") && stands("frame_generation"));
        assert!(differ < of);

        let mode = s.opts.iter().position(|o| o.def.key == "upscaler_mode").unwrap();
        s.opts[mode].env = Some(("quality".to_owned(), 2.0 / 3.0));
        assert!(preset_picks(&s, performance).iter().all(|&(o, _)| o != mode));

        let game = PRESETS.iter().find(|p| matches!(p.set, PresetSet::GameLevel(None))).unwrap();
        let picks = preset_picks(&s, game);
        assert!(!picks.is_empty() && picks.iter().all(|&(o, to)| to.is_none() && tab_of(s.opts[o].def) == Tab::Game));
        assert_eq!(preset_differs(&s, game).0, 0);
    }

    #[test]
    fn the_tabs_turn_through_every_page_and_back() {
        let mut s = open_menu();
        for want in (1..PAGE_COUNT).chain([0]) {
            act_on(&mut s, NEXT_PAGE);
            assert_eq!(s.menu.page, want);
        }
        act_on(&mut s, PREV_PAGE);
        assert_eq!(s.menu.page, CONTROLS_PAGE);
        assert!(s.menu.open);
    }

    /// Nothing in the head of any tab runs past the panel's edge, where it would be cut.
    #[test]
    fn every_tabs_head_fits_the_panel() {
        for page in 0..TABS.len() {
            for row in title_bar(page, 98, 99) {
                for span in &row.spans {
                    let end = usize::from(span.column) + span.text.chars().count();
                    assert!(end < usize::from(COLUMNS), "`{}` ends at column {end}", span.text);
                }
            }
        }
    }

    #[test]
    fn the_screen_effects_help_fits_the_panel() {
        for key in ["depth_of_field", "vignette", "aim_vignette", "dark_edges", "heat_haze"] {
            let def = larp_game::settings::SETTINGS.iter().find(|s| s.key == key).expect(key);
            let about = wrap(def.about, (COLUMNS - 2) as usize);
            assert!(about.len() <= ABOUT_ROWS, "{key}: {about:?}");
            assert!(def.about.starts_with("Experimental"), "{key}");
            assert!(def.label.chars().count() < usize::from(VALUE_AT - LABEL_AT), "{key}");
        }
    }
}
