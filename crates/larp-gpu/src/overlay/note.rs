//! Moonshine's notes at the top of the picture: VODKA Tube's "now playing"
//! card, the key card and the hotkeys' short notes. They are written as
//! rows of spans on a character grid ([`Panel`]) and drawn as a card
//! ([`larp_overlay::Notice::Card`]) in the place of the shaders' progress:
//! whichever is shown last is the one seen.

use std::sync::atomic::{AtomicBool, Ordering};

use larp_overlay::{CardKind, CardLine, CardSpan, CardTone, Notice};

/// How text is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Heading,
    Text,
    Dim,
    /// A value as it stands.
    Value,
    /// A value fixed elsewhere.
    Fixed,
    /// "Takes effect at once".
    Now,
    /// "Takes effect at the next start", or something off.
    Later,
}

/// What kind of row a row is.
#[derive(Debug, Clone, PartialEq)]
pub enum Band {
    Plain,
    /// The panel's title row.
    Title,
    /// A thin row with a line across.
    Rule,
    /// A row of two lines' height whose first span is twice the size.
    Head,
    /// A thin bar across the row: the parts laid on it from the left (each's
    /// length in 65,535ths of the track, and its colour). `mark` and `thick`
    /// are kept for the callers; the card draws one thin bar. Its spans are
    /// not drawn.
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

/// Text at a column of the panel's grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

/// A panel: rows of spans on a grid `columns` characters wide.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

impl Panel {
    /// The card it is drawn as.
    pub fn notice(&self) -> Notice {
        let lines = self
            .rows
            .iter()
            .map(|row| CardLine {
                kind: match &row.band {
                    Band::Plain => CardKind::Plain,
                    Band::Title => CardKind::Title,
                    Band::Rule => CardKind::Rule,
                    Band::Head => CardKind::Head,
                    Band::Meter { parts, .. } => CardKind::Meter { parts: parts.clone() },
                },
                spans: row
                    .spans
                    .iter()
                    .filter(|span| span.column < self.columns)
                    .map(|span| CardSpan {
                        column: span.column,
                        text: span.text.clone(),
                        tone: match span.tone {
                            Tone::Heading => CardTone::Heading,
                            Tone::Text | Tone::Now => CardTone::Text,
                            Tone::Dim => CardTone::Dim,
                            Tone::Value | Tone::Fixed => CardTone::Value,
                            Tone::Later => CardTone::Later,
                        },
                    })
                    .collect(),
            })
            .collect();
        Notice::Card(lines)
    }
}

/// The note stands a third of the way down the picture and not at its top.
static LOW: AtomicBool = AtomicBool::new(false);
/// How far down, as parts in a hundred of the output's height.
const LOW_AT: u32 = 33;

/// The top of the room a note shown low leaves above it, for an output
/// `height` high; 0 for one at the top.
pub(super) fn low_top(height: u32) -> u32 {
    if LOW.load(Ordering::Relaxed) { height * LOW_AT / 100 } else { 0 }
}

/// A note to the player: `panel` in the middle of the top of the picture.
pub fn show_note(panel: Panel) {
    LOW.store(false, Ordering::Relaxed);
    super::places::show_progress(panel.notice());
}

/// [`show_note`], below the top third of the picture: for while the title
/// has a menu of its own along the top (its vehicle menu).
pub fn show_note_low(panel: Panel) {
    LOW.store(true, Ordering::Relaxed);
    super::places::show_progress(panel.notice());
}

/// Takes the note away.
pub fn hide_note() {
    LOW.store(false, Ordering::Relaxed);
    super::places::hide_top();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_becomes_a_card_of_its_rows_within_its_columns() {
        let panel = Panel {
            columns: 20,
            rows: vec![
                Row { band: Band::Title, spans: vec![Span { column: 1, text: "Keys".into(), tone: Tone::Heading }] },
                Row { band: Band::Rule, spans: vec![] },
                Row {
                    band: Band::Plain,
                    spans: vec![
                        Span { column: 1, text: "F1".into(), tone: Tone::Value },
                        Span { column: 30, text: "past the edge".into(), tone: Tone::Text },
                    ],
                },
            ],
        };
        let Notice::Card(lines) = panel.notice() else { panic!("not a card") };
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[2].spans.len(), 1);
        let size = panel.notice().size(1000.0);
        assert!(size.width > 0.0 && size.height > 30.0, "{size:?}");
    }
}
