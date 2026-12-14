//! VODKA Tube: YouTube and YouTube Music in the game (the car's stereo, the
//! phone's screen), played by a browser of the player's own in a helper
//! process, `vodka-tube.exe` (`apps/tube`): Microsoft's WebView2 showing the
//! sites themselves, signed in as the player, nothing downloaded or
//! converted.
//!
//! This crate is what the two sides share ([`proto`]) and the layer's side
//! ([`client`]): the helper is started with its standard input and output
//! piped, takes one command a line and answers with one event a line, and
//! writes each picture of its page into shared memory.

pub mod proto;

#[cfg(windows)]
pub mod client;
