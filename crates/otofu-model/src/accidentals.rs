//! Deriving which notes need a printed accidental from their written pitch
//! and the key signature in force.

use std::collections::{HashMap, HashSet};

use crate::duration::Beats;
use crate::pitch::{Accidental, Step};
use crate::score::{Event, Id, Key, Measure, Note, Staff, TimeSignature};

impl Staff {
    /// Sets every note's printed accidental, walking the staff's measures in
    /// order under the key signature in force at each.
    ///
    /// Within a measure, the alteration in force for a step and octave starts
    /// from the key signature; a note whose alteration differs from what is
    /// in force gets an accidental, which then holds for that step and octave
    /// until the barline. `tied_continuations` names notes that continue a
    /// tie from the note before them: such a note never prints an accidental
    /// of its own — even where the key signature would otherwise call for one
    /// at the start of its measure — though it still sets the alteration in
    /// force for the rest of that measure. All voices on the staff share one
    /// state per measure, visited in onset order, the lower voice number first
    /// where two voices share an onset. A chord's graces are sounded before
    /// it, so each is visited first, in order, under the same in-force state —
    /// a grace can both need an accidental and set one that the chord, or a
    /// later chord in the bar, then inherits. Nothing here prints a courtesy
    /// accidental.
    pub fn write_accidentals(&mut self, tied_continuations: &HashSet<Id>) {
        let mut key = Key::default();
        let mut time = TimeSignature::new(4, 4);
        for measure in &mut self.measures {
            if let Some(measure_key) = &measure.attributes.key {
                key = measure_key.clone();
            }
            if let Some(measure_time) = &measure.attributes.time {
                time = measure_time.clone();
            }
            measure.write_accidentals(&key, &time, tied_continuations);
        }
    }
}

impl Measure {
    /// Sets every note's printed accidental in this measure alone, under the
    /// `key` and `time` in force there. The rules are those of
    /// [`Staff::write_accidentals`], which calls this for each of its
    /// measures; the measure's own attributes are not read, so a caller that
    /// moved its notes can write them again under another key.
    pub fn write_accidentals(
        &mut self,
        key: &Key,
        time: &TimeSignature,
        tied_continuations: &HashSet<Id>,
    ) {
        self.read_through(key, time, |note, in_force| {
            let Some(pitch) = note.pitch() else {
                return;
            };
            note.accidental =
                if pitch.alter_quarters == in_force || tied_continuations.contains(&note.id) {
                    None
                } else if pitch.alter_quarters % 2 == 0 {
                    Accidental::from_alter(pitch.alter_quarters / 2)
                } else {
                    // A microtonal alteration has no accidental glyph to
                    // draw, the same way `Pitch::midi_number` rounds one
                    // toward its natural.
                    None
                };
        });
    }

    /// Calls `visit` on every pitched note in the order signs are read, with
    /// the alteration in quarter tones then in force on its step and octave:
    /// that of the last note there in this measure, else the key's. The pitch
    /// a note has when `visit` returns is what holds from there on.
    pub fn read_through(
        &mut self,
        key: &Key,
        time: &TimeSignature,
        mut visit: impl FnMut(&mut Note, i8),
    ) {
        // Onset order across voices, computed rather than stored: the
        // model keeps events in performance order per voice, not their
        // absolute position.
        let mut entries: Vec<(Beats, usize, usize)> = Vec::new();
        for (voice_index, voice) in self.voices.iter().enumerate() {
            let mut onset = Beats::from_integer(0);
            for (event_index, event) in voice.events.iter().enumerate() {
                if matches!(event, Event::Chord(_)) {
                    entries.push((onset, voice_index, event_index));
                }
                onset += event.duration().whole_notes(time);
            }
        }
        entries.sort_by_key(|&(onset, voice_index, _)| (onset, voice_index));

        let mut forced: HashMap<(Step, i8), i8> = HashMap::new();
        for (_, voice_index, event_index) in entries {
            let Event::Chord(chord) = &mut self.voices[voice_index].events[event_index] else {
                unreachable!("only chord events were gathered above");
            };
            // Graces are played before the chord they ornament, so their
            // accidentals both need and set the in-force state exactly as
            // the chord's own notes do — the same rule, walked first.
            let grace_notes = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
            for note in grace_notes.chain(&mut chord.notes) {
                let Some(pitch) = note.pitch() else {
                    continue;
                };
                let position = (pitch.step, pitch.octave);
                let in_force = forced
                    .get(&position)
                    .copied()
                    .unwrap_or_else(|| key.alteration(pitch.step) * 2);
                visit(note, in_force);
                if let Some(pitch) = note.pitch() {
                    forced.insert(position, pitch.alter_quarters);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::duration::{Duration, NoteValue};
    use crate::pitch::Pitch;
    use crate::score::{
        Chord, Grace, Measure, MeasureAttributes, Score, Spanner, SpannerKind, Voice,
    };

    fn measure_of(number: u32, key: Option<Key>, pitches: &[Pitch]) -> Measure {
        let mut measure = Measure::new(number);
        measure.attributes = MeasureAttributes {
            clef: None,
            key,
            time: None,
            ..MeasureAttributes::default()
        };
        let mut voice = Voice::new(1);
        for &pitch in pitches {
            voice.events.push(Event::Chord(Chord::single(
                pitch,
                Duration::new(NoteValue::Quarter),
            )));
        }
        measure.voices.push(voice);
        measure
    }

    fn note_id(staff: &Staff, measure: usize, event: usize) -> Id {
        match &staff.measures[measure].voices[0].events[event] {
            Event::Chord(chord) => chord.notes[0].id,
            Event::Rest(_) => unreachable!("expected a chord"),
        }
    }

    fn accidental_of(staff: &Staff, measure: usize, event: usize) -> Option<Accidental> {
        match &staff.measures[measure].voices[0].events[event] {
            Event::Chord(chord) => chord.notes[0].accidental,
            Event::Rest(_) => unreachable!("expected a chord"),
        }
    }

    #[test]
    fn one_measure_is_written_under_the_key_given() {
        let f_natural = Pitch::new(Step::F, 0, 4);
        let f_sharp = Pitch::new(Step::F, 1, 4);
        let pitches = [f_sharp, f_natural, f_natural, f_sharp];
        // The measure states a key of its own, which is not what is used.
        let mut score = Score::new();
        score.parts.push(crate::score::Part {
            staves: vec![Staff::new(vec![measure_of(
                1,
                Some(Key::Fifths(3)),
                &pitches,
            )])],
            ..Default::default()
        });
        score.assign_ids();
        let first = note_id(&score.parts[0].staves[0], 0, 0);
        let mut measure = score.parts[0].staves[0].measures.remove(0);
        let signs = |measure: &Measure| -> Vec<Option<Accidental>> {
            measure.voices[0]
                .events
                .iter()
                .map(|event| match event {
                    Event::Chord(chord) => chord.notes[0].accidental,
                    Event::Rest(_) => unreachable!("expected a chord"),
                })
                .collect()
        };
        let time = TimeSignature::new(4, 4);

        measure.write_accidentals(&Key::Fifths(1), &time, &HashSet::new());
        assert_eq!(
            signs(&measure),
            [
                None,
                Some(Accidental::Natural),
                None,
                Some(Accidental::Sharp)
            ]
        );

        // Written again under another key, nothing of the first is left.
        measure.write_accidentals(&Key::C_MAJOR, &time, &HashSet::new());
        assert_eq!(
            signs(&measure),
            [
                Some(Accidental::Sharp),
                Some(Accidental::Natural),
                None,
                Some(Accidental::Sharp)
            ]
        );

        // A note that continues a tie prints nothing, and still holds.
        measure.write_accidentals(&Key::C_MAJOR, &time, &HashSet::from([first]));
        assert_eq!(
            signs(&measure),
            [
                None,
                Some(Accidental::Natural),
                None,
                Some(Accidental::Sharp)
            ]
        );
    }

    #[test]
    fn a_natural_holds_until_the_barline_then_the_key_takes_back_over() {
        // G major: F is sharp by the signature. An F natural needs a natural,
        // a second F natural in the same bar needs nothing, an F sharp after
        // it needs a sharp again, and the next bar's F sharp needs nothing —
        // the signature is back in force.
        let g_major = Key::Fifths(1);
        let f_natural = Pitch::new(Step::F, 0, 4);
        let f_sharp = Pitch::new(Step::F, 1, 4);
        let measures = vec![
            measure_of(1, Some(g_major), &[f_natural, f_natural, f_sharp]),
            measure_of(2, None, &[f_sharp]),
        ];
        let mut score = Score::new();
        score.parts.push(crate::score::Part {
            source_id: "P1".into(),
            staves: vec![Staff::new(measures)],
            ..Default::default()
        });
        score.assign_ids();

        score.parts[0].staves[0].write_accidentals(&HashSet::new());
        let staff = &score.parts[0].staves[0];

        assert_eq!(accidental_of(staff, 0, 0), Some(Accidental::Natural));
        assert_eq!(accidental_of(staff, 0, 1), None);
        assert_eq!(accidental_of(staff, 0, 2), Some(Accidental::Sharp));
        assert_eq!(accidental_of(staff, 1, 0), None);
    }

    #[test]
    fn a_tie_across_the_barline_does_not_reprint_but_still_forces() {
        let c_major = Key::C_MAJOR;
        let g_sharp = Pitch::new(Step::G, 1, 4);
        let g_natural = Pitch::new(Step::G, 0, 4);
        let measures = vec![
            measure_of(1, Some(c_major.clone()), &[g_sharp]),
            // The tied G# is followed by a plain G in the same bar: even
            // though the tied note itself prints nothing, its alteration
            // still holds, so the plain G needs a natural.
            measure_of(2, None, &[g_sharp, g_natural]),
        ];
        let mut score = Score::new();
        score.parts.push(crate::score::Part {
            source_id: "P1".into(),
            staves: vec![Staff::new(measures)],
            ..Default::default()
        });
        score.assign_ids();

        let from = note_id(&score.parts[0].staves[0], 0, 0);
        let to = note_id(&score.parts[0].staves[0], 1, 0);
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));

        let mut tied = HashSet::new();
        tied.insert(to);
        score.parts[0].staves[0].write_accidentals(&tied);
        let staff = &score.parts[0].staves[0];

        assert_eq!(accidental_of(staff, 0, 0), Some(Accidental::Sharp));
        assert_eq!(accidental_of(staff, 1, 0), None);
        assert_eq!(accidental_of(staff, 1, 1), Some(Accidental::Natural));
    }

    #[test]
    fn a_grace_that_sets_the_alteration_the_following_chord_then_inherits() {
        // The grace is played before its own chord, so its accidental prints
        // and forces the alteration for F4 the same way a full note would —
        // a later F# chord then needs no accidental of its own.
        let c_major = Key::C_MAJOR;
        let f_sharp = Pitch::new(Step::F, 1, 4);
        let c_natural = Pitch::new(Step::C, 0, 4);
        let mut with_grace = Chord::single(c_natural, Duration::new(NoteValue::Quarter));
        with_grace
            .graces
            .push(Grace::single(f_sharp, NoteValue::Eighth));
        let mut measure = Measure::new(1);
        measure.attributes = MeasureAttributes {
            clef: None,
            key: Some(c_major),
            time: None,
            ..MeasureAttributes::default()
        };
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(with_grace));
        voice.events.push(Event::Chord(Chord::single(
            f_sharp,
            Duration::new(NoteValue::Quarter),
        )));
        measure.voices.push(voice);

        let mut score = Score::new();
        score.parts.push(crate::score::Part {
            source_id: "P1".into(),
            staves: vec![Staff::new(vec![measure])],
            ..Default::default()
        });
        score.assign_ids();

        score.parts[0].staves[0].write_accidentals(&HashSet::new());
        let staff = &score.parts[0].staves[0];
        let grace_accidental = match &staff.measures[0].voices[0].events[0] {
            Event::Chord(chord) => chord.graces[0].notes[0].accidental,
            Event::Rest(_) => unreachable!("expected a chord"),
        };

        assert_eq!(grace_accidental, Some(Accidental::Sharp));
        assert_eq!(accidental_of(staff, 0, 1), None);
    }

    #[test]
    fn different_octaves_are_spelled_separately() {
        // Both are F sharp against a C major signature that alters neither.
        // If the state were kept per step rather than per step-and-octave,
        // forcing F4 sharp would wrongly excuse F5 sharp from its own
        // accidental.
        let c_major = Key::C_MAJOR;
        let f4_sharp = Pitch::new(Step::F, 1, 4);
        let f5_sharp = Pitch::new(Step::F, 1, 5);
        let measures = vec![measure_of(1, Some(c_major), &[f4_sharp, f5_sharp])];
        let mut score = Score::new();
        score.parts.push(crate::score::Part {
            source_id: "P1".into(),
            staves: vec![Staff::new(measures)],
            ..Default::default()
        });
        score.assign_ids();

        score.parts[0].staves[0].write_accidentals(&HashSet::new());
        let staff = &score.parts[0].staves[0];

        assert_eq!(accidental_of(staff, 0, 0), Some(Accidental::Sharp));
        assert_eq!(accidental_of(staff, 0, 1), Some(Accidental::Sharp));
    }
}
