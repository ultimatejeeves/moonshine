//! The title's sounds as the layer decodes them, one stream each: an Opus
//! stream of the audio decoder (`modules::apu`) or an XMA context of the
//! audio hardware (`modules::audio`). Two things are done with them here:
//!
//! - **The hush.** While VODKA Tube's stereo plays in a vehicle
//!   ([`hush`], from `crate::tube`), the streams that carry the title's
//!   own radio are decoded to silence, so the car has one stereo and not
//!   two. Which streams those are is a rule on what a stream is
//!   ([`Rule`]); a stream fades out and back in over [`FADE_S`].
//! - **The census.** With `LARP_AUDIO_CENSUS=1` (or `audio_census = on` in
//!   `tube.ini`) the streams that sound are listed every few seconds
//!   ([`census`]) and each longer one when it ends: what the rule was
//!   found with, and what it is checked against in another build of the
//!   title.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Opus,
    Xma,
}

/// Which streams are hushed: bits of [`Rule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rule(pub(crate) u32);

impl Rule {
    pub(crate) const NONE: Rule = Rule(0);
    pub(crate) const OPUS_STEREO: u32 = 1;
    pub(crate) const OPUS_MONO: u32 = 2;
    pub(crate) const XMA_STEREO: u32 = 4;
    pub(crate) const XMA_MONO: u32 = 8;

    /// From words: `opus`, `opus2`, `opus1`, `xma`, `xma2`, `xma1`, `all`,
    /// `off`, joined with `+` or `,`.
    pub(crate) fn parse(text: &str) -> Option<Rule> {
        let mut bits = 0;
        for word in text.split(['+', ',']).map(str::trim).filter(|w| !w.is_empty()) {
            bits |= match word.to_ascii_lowercase().as_str() {
                "off" | "none" | "0" => 0,
                "opus" => Self::OPUS_STEREO | Self::OPUS_MONO,
                "opus2" => Self::OPUS_STEREO,
                "opus1" => Self::OPUS_MONO,
                "xma" => Self::XMA_STEREO | Self::XMA_MONO,
                "xma2" => Self::XMA_STEREO,
                "xma1" => Self::XMA_MONO,
                "all" => 15,
                _ => return None,
            };
        }
        Some(Rule(bits))
    }

    fn takes(self, kind: Kind, channels: u32) -> bool {
        let bit = match (kind, channels >= 2) {
            (Kind::Opus, true) => Self::OPUS_STEREO,
            (Kind::Opus, false) => Self::OPUS_MONO,
            (Kind::Xma, true) => Self::XMA_STEREO,
            (Kind::Xma, false) => Self::XMA_MONO,
        };
        self.0 & bit != 0
    }
}

/// How long a stream takes to fade out when the hush begins, and back in.
const FADE_S: f32 = 0.35;

struct Stream {
    kind: Kind,
    index: u32,
    channels: u32,
    rate: u32,
    since: Instant,
    /// Frames decoded since the stream began, and how many of them hushed.
    frames: u64,
    hushed: u64,
    /// The decoder was reset (another sound on the same stream).
    resets: u32,
    /// Since the last census: frames, encoded bytes, the samples' squares.
    window_frames: u64,
    window_bytes: u64,
    window_squares: f64,
    /// An Opus stream's last packet's first byte (its mode and bandwidth).
    toc: u8,
    /// What the stream's samples are multiplied by: 1, or less in the hush.
    gain: f32,
}

static STREAMS: Mutex<Vec<Stream>> = Mutex::new(Vec::new());
static CENSUS: AtomicBool = AtomicBool::new(false);
/// The rule's bits while the hush is on, else 0.
static HUSH: AtomicU32 = AtomicU32::new(0);

fn streams() -> std::sync::MutexGuard<'static, Vec<Stream>> {
    STREAMS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Turns the census on or off.
pub(crate) fn set_census(on: bool) {
    CENSUS.store(on, Relaxed);
}

/// The streams `rule` takes are silent from now on ([`Rule::NONE`]: none).
pub(crate) fn hush(rule: Rule) {
    HUSH.store(rule.0, Relaxed);
}

/// A stream is in use from now on.
pub(crate) fn began(kind: Kind, index: u32, channels: u32, rate: u32) {
    let mut all = streams();
    all.retain(|s| (s.kind, s.index) != (kind, index));
    // A stream that begins in the hush is silent from its first sample.
    let gain = if Rule(HUSH.load(Relaxed)).takes(kind, channels) { 0.0 } else { 1.0 };
    all.push(Stream {
        kind,
        index,
        channels,
        rate,
        since: Instant::now(),
        frames: 0,
        hushed: 0,
        resets: 0,
        window_frames: 0,
        window_bytes: 0,
        window_squares: 0.0,
        toc: 0,
        gain,
    });
}

/// The stream's decoder starts afresh: another sound.
pub(crate) fn reset(kind: Kind, index: u32) {
    if let Some(s) = streams().iter_mut().find(|s| (s.kind, s.index) == (kind, index)) {
        s.resets += 1;
    }
}

/// A stream is no longer in use.
pub(crate) fn ended(kind: Kind, index: u32) {
    let mut all = streams();
    let Some(at) = all.iter().position(|s| (s.kind, s.index) == (kind, index)) else { return };
    let s = all.swap_remove(at);
    drop(all);
    let seconds = s.frames as f32 / s.rate.max(1) as f32;
    if CENSUS.load(Relaxed) && seconds >= 3.0 {
        tracing::info!(
            kind = ?s.kind,
            index = s.index,
            channels = s.channels,
            rate = s.rate,
            lived_s = s.since.elapsed().as_secs(),
            sound_s = seconds as u32,
            hushed_s = (s.hushed as f32 / s.rate.max(1) as f32) as u32,
            resets = s.resets,
            "audio census: a stream ended"
        );
    }
}

/// The gain's next step over `frames` frames: toward 0 in the hush for a
/// stream the rule takes, toward 1 otherwise. Gives the gain at the first
/// and after the last frame.
fn fade(s: &mut Stream, frames: usize) -> (f32, f32) {
    let target = if Rule(HUSH.load(Relaxed)).takes(s.kind, s.channels) { 0.0 } else { 1.0 };
    let from = s.gain;
    let step = frames as f32 / (s.rate.max(1) as f32 * FADE_S);
    let to = if target > from { (from + step).min(target) } else { (from - step).max(target) };
    s.gain = to;
    s.frames += frames as u64;
    if to < 0.5 {
        s.hushed += frames as u64;
    }
    (from, to)
}

/// An Opus stream's packet was decoded into `pcm` (interleaved): counted,
/// and faded or silenced if the stream is hushed.
pub(crate) fn opus(index: u32, packet: &[u8], pcm: &mut [f32], channels: usize) {
    let channels = channels.max(1);
    let frames = pcm.len() / channels;
    let mut all = streams();
    let Some(s) = all.iter_mut().find(|s| (s.kind, s.index) == (Kind::Opus, index)) else { return };
    if CENSUS.load(Relaxed) {
        s.window_frames += frames as u64;
        s.window_bytes += packet.len() as u64;
        s.window_squares += pcm.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>();
        s.toc = packet.first().copied().unwrap_or(0);
    }
    let (from, to) = fade(s, frames);
    drop(all);
    scale(pcm, channels, from, to, |v, gain| v * gain);
}

/// An XMA context's frame was decoded into `pcm` (interleaved): as [`opus`].
// (Not every layer the mod is built into has its XMA decoder hooked.)
#[allow(dead_code)]
pub(crate) fn xma(index: u32, pcm: &mut [i16], channels: usize) {
    let channels = channels.max(1);
    let frames = pcm.len() / channels;
    let mut all = streams();
    let Some(s) = all.iter_mut().find(|s| (s.kind, s.index) == (Kind::Xma, index)) else { return };
    if CENSUS.load(Relaxed) {
        s.window_frames += frames as u64;
        s.window_squares += pcm.iter().map(|&v| (f64::from(v) / 32_768.0).powi(2)).sum::<f64>();
    }
    let (from, to) = fade(s, frames);
    drop(all);
    scale(pcm, channels, from, to, |v, gain| (f32::from(v) * gain) as i16);
}

/// Multiplies interleaved samples by a gain that goes from `from` to `to`
/// over them.
fn scale<T: Copy + Default>(pcm: &mut [T], channels: usize, from: f32, to: f32, times: impl Fn(T, f32) -> T) {
    if from == 1.0 && to == 1.0 {
        return;
    }
    if from == 0.0 && to == 0.0 {
        pcm.fill(T::default());
        return;
    }
    let frames = (pcm.len() / channels).max(1) as f32;
    for (i, frame) in pcm.chunks_mut(channels).enumerate() {
        let gain = from + (to - from) * (i as f32 / frames);
        for v in frame {
            *v = times(*v, gain);
        }
    }
}

/// The streams that sounded since the last census, as one line: each
/// stream's kind and index, channels, age, loudness, and for an Opus
/// stream its bit rate and its packets' first byte. Streams younger than
/// two seconds are only counted. Starts the next census.
pub(crate) fn census() -> String {
    let mut all = streams();
    all.sort_by_key(|s| (s.kind == Kind::Xma, s.index));
    let mut out = String::new();
    let mut young = [0u32; 2];
    let mut silent = [0u32; 2];
    for s in all.iter_mut() {
        let which = usize::from(s.kind == Kind::Xma);
        let frames = std::mem::take(&mut s.window_frames);
        let bytes = std::mem::take(&mut s.window_bytes);
        let squares = std::mem::take(&mut s.window_squares);
        if frames == 0 {
            silent[which] += 1;
            continue;
        }
        let age = s.since.elapsed().as_secs();
        if age < 2 {
            young[which] += 1;
            continue;
        }
        let level = 10.0 * (squares / (frames * u64::from(s.channels.max(1))) as f64).max(1e-10).log10();
        let name = if s.kind == Kind::Opus { 'o' } else { 'x' };
        out.push_str(&format!(" {name}{}:{}ch", s.index, s.channels));
        if s.kind == Kind::Opus {
            let kbps = bytes as f64 * 8.0 / (frames as f64 / f64::from(s.rate.max(1))) / 1000.0;
            out.push_str(&format!(",{kbps:.0}k,toc{:02x}", s.toc));
        } else {
            out.push_str(&format!(",{}Hz", s.rate));
        }
        out.push_str(&format!(",{age}s,{level:.0}dB"));
        if s.gain < 1.0 {
            out.push_str(&format!(",gain{:.2}", s.gain));
        }
        if s.resets > 0 {
            out.push_str(&format!(",r{}", s.resets));
        }
    }
    format!(
        "{} streams (opus: {} young, {} idle; xma: {} young, {} idle):{out}",
        all.len(),
        young[0],
        silent[0],
        young[1],
        silent[1]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_read_from_words() {
        assert_eq!(Rule::parse("opus2"), Some(Rule(Rule::OPUS_STEREO)));
        assert_eq!(Rule::parse("opus + xma2"), Some(Rule(Rule::OPUS_STEREO | Rule::OPUS_MONO | Rule::XMA_STEREO)));
        assert_eq!(Rule::parse("off"), Some(Rule::NONE));
        assert_eq!(Rule::parse("loud"), None);
        assert!(Rule(Rule::OPUS_STEREO).takes(Kind::Opus, 2));
        assert!(!Rule(Rule::OPUS_STEREO).takes(Kind::Opus, 1));
        assert!(!Rule(Rule::OPUS_STEREO).takes(Kind::Xma, 2));
    }

    #[test]
    fn a_hushed_stream_fades_out_and_back_in() {
        // Streams of this test's own (indices no title uses).
        let (music, voice) = (900_001, 900_002);
        began(Kind::Opus, music, 2, 48_000);
        began(Kind::Opus, voice, 1, 48_000);
        let mut block = vec![1.0f32; 960 * 2];
        opus(music, &[0xfc], &mut block, 2);
        assert!(block.iter().all(|&v| v == 1.0));
        hush(Rule(Rule::OPUS_STEREO));
        // A second and more of 20 ms packets: silent by the end.
        for _ in 0..60 {
            block.fill(1.0);
            opus(music, &[0xfc], &mut block, 2);
        }
        assert!(block.iter().all(|&v| v == 0.0));
        let mut speech = vec![1.0f32; 960];
        opus(voice, &[0x48], &mut speech, 1);
        assert!(speech.iter().all(|&v| v == 1.0), "a mono stream is not taken by the rule");
        // A stream that begins in the hush is silent at once.
        began(Kind::Xma, music, 2, 48_000);
        hush(Rule(Rule::XMA_STEREO));
        let mut frame = vec![1000i16; 512 * 2];
        xma(music, &mut frame, 2);
        assert!(frame[0] == 1000 && frame[1023] < 1000, "begun before this rule: fading from 1");
        began(Kind::Xma, music, 2, 48_000);
        xma(music, &mut frame, 2);
        assert!(frame.iter().all(|&v| v == 0));
        hush(Rule::NONE);
        for _ in 0..60 {
            block.fill(1.0);
            opus(music, &[0xfc], &mut block, 2);
        }
        assert!(block.iter().all(|&v| v == 1.0));
        for index in [music, voice] {
            ended(Kind::Opus, index);
        }
        ended(Kind::Xma, music);
    }
}
