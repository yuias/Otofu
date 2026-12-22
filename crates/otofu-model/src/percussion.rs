//! General MIDI drum keys: which there are, and how each is written.
//!
//! The table is Otofu's own, following the common drum-set convention
//! (MuseScore's default drumset is the reference); Finale's own percussion
//! layout is UNVERIFIED.

use crate::{NoteheadShape, Step};
use std::ops::RangeInclusive;

/// The drum keys an instrument can be expected to have: General MIDI 2's. A
/// source can state others, for an instrument of its own, and playing those
/// would be silence.
pub const DRUM_KEYS: RangeInclusive<u8> = 27..=87;

/// The display position (read as if the staff carried a treble clef, the same
/// convention [`crate::NotePlacement::Unpitched`] itself follows) and
/// notehead shape a General MIDI drum key is drawn with. A key the table does
/// not cover has no display of its own — the model's middle line — with an X
/// head, since an unidentified percussion sound is still struck rather than
/// shaken or scraped.
pub fn drum(key: u8) -> (Option<(Step, i8)>, NoteheadShape) {
    use NoteheadShape::{CircleX, Diamond, Normal, Triangle, X};
    use Step::{A, B, C, D, E, F, G};
    match key {
        35 | 36 => (Some((F, 4)), Normal), // bass drum
        37 => (Some((C, 5)), X),           // side stick
        38 | 40 => (Some((C, 5)), Normal), // snare
        39 => (Some((C, 5)), X),           // hand clap
        41 => (Some((G, 4)), Normal),      // low floor tom
        42 => (Some((G, 5)), X),           // closed hi-hat
        43 => (Some((A, 4)), Normal),      // high floor tom
        44 => (Some((D, 4)), X),           // pedal hi-hat
        45 => (Some((B, 4)), Normal),      // low tom
        46 => (Some((G, 5)), CircleX),     // open hi-hat
        47 => (Some((D, 5)), Normal),      // low-mid tom
        48 => (Some((E, 5)), Normal),      // hi-mid tom
        49 => (Some((A, 5)), X),           // crash 1
        50 => (Some((F, 5)), Normal),      // high tom
        51 => (Some((F, 5)), X),           // ride 1
        52 => (Some((B, 5)), X),           // chinese cymbal
        53 => (Some((F, 5)), Diamond),     // ride bell
        54 => (Some((D, 5)), X),           // tambourine
        55 => (Some((B, 5)), X),           // splash
        56 => (Some((E, 5)), Triangle),    // cowbell
        57 => (Some((B, 5)), X),           // crash 2
        59 => (Some((D, 5)), X),           // ride 2
        _ => (None, X),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drum_is_written_where_drum_set_parts_put_it() {
        assert_eq!(drum(36), (Some((Step::F, 4)), NoteheadShape::Normal));
        assert_eq!(drum(38), (Some((Step::C, 5)), NoteheadShape::Normal));
        assert_eq!(drum(42), (Some((Step::G, 5)), NoteheadShape::X));
        // The vibraslap has no place of its own.
        assert_eq!(drum(58), (None, NoteheadShape::X));
    }
}
