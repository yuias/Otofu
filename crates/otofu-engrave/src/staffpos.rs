//! Vertical placement on a staff.
//!
//! A staff position counts diatonic steps upwards from the bottom staff line,
//! so a five-line staff spans positions 0 to 8 and one step is half a staff
//! space.

use otofu_model::{Clef, Note, NotePlacement, Pitch, Step};

/// Number of lines on an ordinary staff.
pub const STAFF_LINES: i32 = 5;

/// The topmost position still on the staff.
pub const TOP_POSITION: i32 = (STAFF_LINES - 1) * 2;

/// The position of the middle staff line, which decides default stem
/// direction.
pub const MIDDLE_POSITION: i32 = TOP_POSITION / 2;

/// Where `pitch` sits on a staff carrying `clef`.
pub fn position(clef: &Clef, pitch: Pitch) -> i32 {
    pitch.diatonic_position() - clef.bottom_line_position()
}

/// Where a note is drawn on a staff carrying `clef`.
///
/// An unpitched note is read as if the staff carried a treble clef whatever it
/// actually carries, which is what MusicXML says a percussion staff means; a
/// pitched note is read against the clef that is there.
pub fn note_position(clef: &Clef, note: &Note) -> i32 {
    let reading = match note.placement {
        NotePlacement::Pitched(_) => clef,
        NotePlacement::Unpitched { .. } => &Clef::TREBLE,
    };
    diatonic(note) - reading.bottom_line_position()
}

/// A note's place on the diatonic ladder, without a clef to read it against.
///
/// Only differences between notes of one staff mean anything here — which is
/// all the callers want, since they are ordering accidentals and finding
/// collisions within a single measure.
pub fn diatonic(note: &Note) -> i32 {
    match note.placement {
        NotePlacement::Pitched(pitch) => pitch.diatonic_position(),
        NotePlacement::Unpitched {
            display: Some((step, octave)),
            ..
        } => octave as i32 * 7 + step.diatonic_index(),
        // The middle line, read the way an unpitched note is read: B in the
        // fourth octave is the middle line of a treble staff.
        NotePlacement::Unpitched { display: None, .. } => {
            Pitch::new(Step::B, 0, 4).diatonic_position()
        }
    }
}

/// Converts a staff position to a `y` offset below the top staff line.
pub fn offset(position: i32) -> f32 {
    (TOP_POSITION - position) as f32 * 0.5
}

/// The staff positions of the ledger lines a notehead at `position` needs.
///
/// Ledger lines only ever sit on even positions, and the note's own line is
/// included when the note sits on one.
pub fn ledger_positions(position: i32) -> Vec<i32> {
    if position < 0 {
        // Below the staff: -2, -4, ... down to the note.
        (1..=(-position) / 2).map(|step| -2 * step).collect()
    } else if position > TOP_POSITION {
        (1..=(position - TOP_POSITION) / 2)
            .map(|step| TOP_POSITION + 2 * step)
            .collect()
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use otofu_model::{Step, score::Clef};

    #[test]
    fn treble_middle_c_sits_one_ledger_line_below() {
        let position = position(&Clef::TREBLE, Pitch::new(Step::C, 0, 4));
        assert_eq!(position, -2);
        assert_eq!(ledger_positions(position), vec![-2]);
    }

    #[test]
    fn a_note_in_the_staff_needs_no_ledger_lines() {
        let position = position(&Clef::TREBLE, Pitch::new(Step::B, 0, 4));
        assert_eq!(position, MIDDLE_POSITION);
        assert!(ledger_positions(position).is_empty());
    }

    #[test]
    fn a_note_above_the_staff_gets_a_line_per_step_pair() {
        let position = position(&Clef::TREBLE, Pitch::new(Step::A, 0, 5));
        assert_eq!(position, 10);
        assert_eq!(ledger_positions(position), vec![10]);
        assert_eq!(ledger_positions(13), vec![10, 12]);
    }

    #[test]
    fn offsets_grow_downwards() {
        assert_eq!(offset(TOP_POSITION), 0.0);
        assert_eq!(offset(0), 4.0);
        assert_eq!(offset(-2), 5.0);
    }
}
