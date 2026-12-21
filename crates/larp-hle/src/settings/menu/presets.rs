//! Moonshine's one-choice presets (the Presets tab) and the steps our hotkeys
//! take through options and presets (`crate::hotkeys`).

use super::*;
use crate::settings::Pick;
use larp_game::settings::{Page, When};

/// What a preset sets.
enum PresetSet {
    /// These options, by the file's key, to these values (the file's text;
    /// `default` for the option left alone).
    Keys(&'static [(&'static str, &'static str)]),
    /// Every option of the title's own quality fields (`Page::Untested`) that
    /// offers this level, to it; `None`: every one back to the title's own.
    GameLevel(Option<&'static str>),
}

/// One choice that sets a group of options.
pub(super) struct Preset {
    pub name: &'static str,
    pub about: &'static str,
    set: PresetSet,
}

/// The presets, in the order shown. A preset names only what it is about:
/// HDR, the window and the controls are the player's and stay as they are.
pub(super) const PRESETS: &[Preset] = &[
    Preset {
        name: "Ultimate (RTX 50)",
        about: "The full look: DLSS quality with Ray Reconstruction, DLSS 5 at its main model and full strength, 4x \
                frame generation and the longest draw distance.",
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
        about: "DLSS quality with Ray Reconstruction, DLSS 5 at its fast model and trained strength, 2x frame \
                generation. A few milliseconds a frame lighter than Ultimate.",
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
        about: "DLSS balanced with Ray Reconstruction and 2x frame generation, no DLSS 5: a sharp picture with frame \
                rate to spare.",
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
        about: "DLSS performance, 2x frame generation, no Ray Reconstruction and no DLSS 5: the highest frame rate \
                that still looks right.",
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
        about: "The game as it was made to look: no DLSS 5, no generated frames, its own screen effects and its own \
                draw distance.",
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
        about: "A film look on top of what is set: DLSS 5's cinematic style, with depth of field, the vignette and \
                dark edges kept.",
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
        about: "A clear picture on top of what is set: DLSS 5's natural style, no depth of field, no vignette and no \
                dark screen edges.",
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
        about: "Every engine quality field (Advanced tab) that has an ultra level, at ultra. Most take effect at the \
                next start.",
        set: PresetSet::GameLevel(Some("ultra")),
    },
    Preset {
        name: "Game detail: high",
        about: "Every engine quality field (Advanced tab) that has a high level, at high. Most take effect at the \
                next start.",
        set: PresetSet::GameLevel(Some("high")),
    },
    Preset {
        name: "Game detail: game's own",
        about: "Every engine quality field (Advanced tab) back to the game's own value.",
        set: PresetSet::GameLevel(None),
    },
];

/// The rows of the Presets tab, one per [`PRESETS`] entry.
pub(super) const ROWS: &[Item] = &[
    Item::Preset(0),
    Item::Preset(1),
    Item::Preset(2),
    Item::Preset(3),
    Item::Preset(4),
    Item::Preset(5),
    Item::Preset(6),
    Item::Preset(7),
    Item::Preset(8),
    Item::Preset(9),
];
const _: () = assert!(ROWS.len() == PRESETS.len());

/// What `preset` sets of the options there are: each with the choice it
/// gets. An option fixed by the environment, or a value left out here, is
/// passed over.
fn picks(s: &State, preset: &Preset) -> Vec<(usize, Pick)> {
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
        if !to.is_some_and(|i| change::hidden(opt.def, i)) {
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
                if def.page == Page::Untested && level.is_none_or(|l| def.choices.iter().any(|c| c.text == l)) {
                    add(o, level);
                }
            }
        }
    }
    picks
}

/// How many of a preset's options stand at another value than its own, of
/// how many it sets.
pub(super) fn differs(s: &State, preset: &Preset) -> (usize, usize) {
    let picks = picks(s, preset);
    (picks.iter().filter(|&&(o, to)| s.opts[o].wanted != to).count(), picks.len())
}

/// Sets every option of `preset` that stands at another value; returns how
/// many were set and how many of those wait for the next start.
fn apply(s: &mut State, preset: &Preset) -> (usize, usize) {
    let (mut changed, mut later) = (0, 0);
    for (o, to) in picks(s, preset) {
        if s.opts[o].wanted == to {
            continue;
        }
        change::change(s, o, to);
        if s.opts[o].wanted == to {
            changed += 1;
            if matches!(s.opts[o].when(s.live), When::Start(_)) {
                later += 1;
            }
        }
    }
    (changed, later)
}

/// A press on the preset row `at`: applies it and says what it did.
pub(super) fn press(s: &mut State, at: usize) -> bool {
    let Some(preset) = PRESETS.get(at) else { return false };
    s.menu.status = None;
    let (changed, later) = apply(s, preset);
    // A failed save leaves its own status.
    if s.menu.status.as_ref().is_some_and(|st| st.problem) {
        return true;
    }
    let text = match (changed, later) {
        (0, _) => format!("{}: already set.", preset.name),
        (n, 0) => format!("{}: {n} options set, all in effect now.", preset.name),
        (n, l) => format!("{}: {n} options set, {l} of them at the next start.", preset.name),
    };
    s.menu.report(Ok(()), &text);
    true
}

/// The presets' names, for the tests of what steps through them.
#[cfg(test)]
pub(crate) fn preset_names() -> impl Iterator<Item = &'static str> {
    PRESETS.iter().map(|p| p.name)
}

/// Opens the tab of option `key` with it selected (tests).
#[cfg(test)]
pub(crate) fn go_to(s: &mut State, key: &str) {
    for (page, &tab) in Tab::ALL.iter().enumerate() {
        let found = catalog::groups(tab).iter().flat_map(|g| g.items).copied()
            .find(|&i| matches!(i, Item::Option(k) if k == key));
        if found.is_some() {
            s.menu.page = page;
            s.menu.positions[page].item = found;
            return;
        }
    }
    panic!("{key} is on no tab");
}

fn redraw(s: &mut State) {
    if s.menu.open {
        view::refresh(s, Instant::now(), true);
    }
}

/// A key's step of option `key` to the one of `among` (the file's texts)
/// after the one it stands at, the first if it stands at none of them: saved
/// and given to the title as a choice in the menu is. Returns the line to
/// tell the player; `None` before the settings are loaded.
pub(crate) fn step_option(key: &str, among: &[&str]) -> Option<String> {
    let mut guard = crate::settings::state();
    let s = guard.as_mut()?;
    let o = s.opts.iter().position(|o| o.def.key == key)?;
    let def = s.opts[o].def;
    let label = catalog::words(key).label;
    if let (Some(var), Some(_)) = (def.env, &s.opts[o].env) {
        return Some(format!("{label}: fixed by {var} in the environment"));
    }
    let now = match s.opts[o].wanted {
        Some(i) => def.choices[i].text,
        None => crate::settings::layer_default(def).unwrap_or(""),
    };
    let from = among.iter().position(|t| *t == now);
    let (next, to) = (1..=among.len()).find_map(|step| {
        let text = among[from.map_or(step - 1, |at| (at + step) % among.len())];
        let i = def.choices.iter().position(|c| c.text == text)?;
        (!change::hidden(def, i)).then_some((def.choices[i].text, i))
    })?;
    change::flush(s);
    change::change(s, o, Some(to));
    let shown = catalog::choice(key, next);
    let said = if s.opts[o].wanted != Some(to) {
        format!("{label}: could not save settings.ini")
    } else if matches!(s.opts[o].when(s.live), When::Start(_)) {
        format!("{label}: {shown} (at the next start)")
    } else {
        format!("{label}: {shown}")
    };
    redraw(s);
    Some(said)
}

/// A key's step to the preset of `names` after the one in use, the first if
/// none of them is. Returns the line to tell the player; `None` before the
/// settings are loaded.
pub(crate) fn step_preset(names: &[&str]) -> Option<String> {
    let mut guard = crate::settings::state();
    let s = guard.as_mut()?;
    let presets: Vec<&Preset> = names.iter().filter_map(|n| PRESETS.iter().find(|p| p.name == *n)).collect();
    if presets.is_empty() {
        return None;
    }
    let from = presets.iter().position(|p| differs(s, p).0 == 0);
    let preset = presets[from.map_or(0, |at| (at + 1) % presets.len())];
    change::flush(s);
    let (changed, later) = apply(s, preset);
    let said = match (changed, later) {
        (_, 0) => format!("Preset: {}", preset.name),
        (_, l) => format!("Preset: {} ({l} at the next start)", preset.name),
    };
    redraw(s);
    Some(said)
}
