//! The helper's shared picture and its command lines.
//!
//! # The picture
//!
//! A file mapping named [`map_name`], [`MAP_BYTES`] long: a header of
//! [`HEADER`] bytes, then the page's picture as BGRA rows, top row first,
//! `width * 4` bytes apart. The header's fields, little endian:
//!
//! | at | field | |
//! |---|---|---|
//! | 0 | `magic: u32` | [`MAGIC`] |
//! | 4 | `version: u32` | [`VERSION`] |
//! | 8 | `seq: u64` | odd while the helper writes; two more a picture |
//! | 16 | `width: u32` | at most [`MAX_SIDE`] |
//! | 20 | `height: u32` | at most [`MAX_SIDE`] |
//!
//! A reader takes `seq`, copies, and takes `seq` again: the copy is whole if
//! both are the same even number. The event named [`event_name`] (auto
//! reset) is set after each picture.
//!
//! # Commands (the helper's standard input, one a line)
//!
//! ```text
//! nav <url>                 open a page
//! play [<ms>]               play what the page holds, fading in over <ms> (answered with an `eval` line)
//! start [<ms>]              the same, or with nothing picked yet start the first thing the page offers
//! pause [<ms>]              fade out over <ms>, then pause
//! toggle | next | prev
//! volume <0-100>            how loud the page plays
//! blur                      the focus off the page's field (its keyboard goes)
//! mute <0|1>                the whole browser's sound
//! size <w> <h>              the picture's size, in pixels
//! show | hide               the window on the desktop (to sign in, to browse with the mouse)
//! tap <x> <y>               a touch at a point of the picture, each 0 to 1
//! scroll <dy>               wheel steps, down positive
//! key <name>                Enter, Escape, Backspace, Tab, ArrowUp, ...
//! text <words>              typed into the page's focused field
//! back | reload
//! eval <javascript>         answered with an `eval` line
//! shot <path>               the current picture as a BMP file
//! quit
//! ```
//!
//! # Events (the helper's standard output, one a line)
//!
//! ```text
//! ready                     the browser is up
//! state <json>              {"playing":bool,"loaded":bool,"ad":bool,"title":str,"artist":str,"t":s,"dur":s,
//!                            "video":bool,"typing":bool,"keys":bool,"url":str}
//! eval <json>
//! shown | hidden
//! error <words>
//! ```

pub const MAGIC: u32 = 0x4255_5456; // "VTUB"
pub const VERSION: u32 = 1;
pub const HEADER: usize = 64;
/// The page's keyboard (`apps/tube/src/page.js`): where its top is, as a
/// part of the page's height, and its rows of keys; a key of its ten-key
/// rows is a tenth of the page wide.
pub const KEYS_TOP: f32 = 0.58;
pub const KEY_ROWS: u32 = 4;
/// The longest side a picture may have.
pub const MAX_SIDE: u32 = 1440;
pub const MAP_BYTES: usize = HEADER + (MAX_SIDE as usize) * (MAX_SIDE as usize) * 4;

pub const AT_MAGIC: usize = 0;
pub const AT_VERSION: usize = 4;
pub const AT_SEQ: usize = 8;
pub const AT_WIDTH: usize = 16;
pub const AT_HEIGHT: usize = 20;

/// The mapping's name for the helper started with `--name <name>`.
pub fn map_name(name: &str) -> String {
    format!("Local\\vodka-tube-{name}-picture")
}

/// The name of the event set after each picture.
pub fn event_name(name: &str) -> String {
    format!("Local\\vodka-tube-{name}-frame")
}

/// What the page plays, from a `state` line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub playing: bool,
    /// The page shows moving pictures (not only sound).
    pub video: bool,
    /// A field of the page has the focus: what is typed goes into it.
    pub typing: bool,
    /// The page shows its keyboard, over its foot ([`KEYS_TOP`] on).
    pub keys: bool,
    /// The page holds something to play (playing or paused).
    pub loaded: bool,
    /// What plays is an advertisement.
    pub ad: bool,
    pub title: String,
    pub artist: String,
    pub seconds: f32,
    pub duration: f32,
    pub url: String,
}

impl State {
    /// Reads the flat JSON object of a `state` line. Keys it does not know
    /// are passed over; a line that is not such an object gives `None`.
    pub fn parse(json: &str) -> Option<State> {
        let mut state = State::default();
        let mut rest = json.trim().strip_prefix('{')?.trim_start();
        if let Some(after) = rest.strip_prefix('}') {
            return after.trim().is_empty().then_some(state);
        }
        loop {
            let (key, after) = string(rest)?;
            rest = after.trim_start().strip_prefix(':')?.trim_start();
            if rest.starts_with('"') {
                let (value, after) = string(rest)?;
                rest = after;
                match key.as_str() {
                    "title" => state.title = value,
                    "artist" => state.artist = value,
                    "url" => state.url = value,
                    _ => {}
                }
            } else {
                let end = rest.find([',', '}']).unwrap_or(rest.len());
                let value = rest[..end].trim();
                rest = &rest[end..];
                match key.as_str() {
                    "playing" => state.playing = value == "true",
                    "video" => state.video = value == "true",
                    "typing" => state.typing = value == "true",
                    "keys" => state.keys = value == "true",
                    "loaded" => state.loaded = value == "true",
                    "ad" => state.ad = value == "true",
                    "t" => state.seconds = value.parse().unwrap_or(0.0),
                    "dur" => state.duration = value.parse().unwrap_or(0.0),
                    _ => {}
                }
            }
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix(',') {
                rest = after.trim_start();
            } else {
                return rest.strip_prefix('}').map(|_| state);
            }
        }
    }
}

/// A JSON string at the start of `s`: its text and what follows it.
fn string(s: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = s.strip_prefix('"')?.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 2..])),
            '\\' => match chars.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' | 'f' => {}
                'u' => {
                    let unit = |chars: &mut std::str::CharIndices| -> Option<u32> {
                        let mut v = 0;
                        for _ in 0..4 {
                            v = v * 16 + chars.next()?.1.to_digit(16)?;
                        }
                        Some(v)
                    };
                    let mut code = unit(&mut chars)?;
                    if (0xD800..0xDC00).contains(&code) {
                        // A surrogate pair: `😀`.
                        let mut ahead = chars.clone();
                        if ahead.next().map(|c| c.1) == Some('\\') && ahead.next().map(|c| c.1) == Some('u') {
                            if let Some(low @ 0xDC00..0xE000) = unit(&mut ahead) {
                                code = 0x1_0000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                chars = ahead;
                            }
                        }
                    }
                    out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// `s` as a JSON string, quotes included.
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_lines_are_read() {
        let s = State::parse(
            r#"{"playing":true,"title":"A \"quoted\" song é 😀","artist":"Someone","t":12.5,"dur":200,"video":false,"url":"https://music.youtube.com/watch?v=x","more":null}"#,
        )
        .unwrap();
        assert!(s.playing && !s.video);
        assert_eq!(s.title, "A \"quoted\" song \u{e9} \u{1F600}");
        assert_eq!(s.artist, "Someone");
        assert_eq!((s.seconds, s.duration), (12.5, 200.0));
        assert_eq!(s.url, "https://music.youtube.com/watch?v=x");
        assert_eq!(State::parse("{}"), Some(State::default()));
        assert_eq!(State::parse("nonsense"), None);
        assert_eq!(State::parse(r#"{"title":"unterminated"#), None);
    }

    #[test]
    fn json_strings_round_trip() {
        let text = "line\n\"quoted\" \\ tab\t \u{1} é";
        let json = json_string(text);
        let (back, rest) = string(&json).unwrap();
        assert_eq!(back, text);
        assert_eq!(rest, "");
    }
}
