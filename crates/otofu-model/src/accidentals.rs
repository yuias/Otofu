//! Deriving which notes need a printed accidental from their written pitch
//! and the key signature in force.

use std::collections::{HashMap, HashSet};

use crate::duration::Beats;
use crate::pitch::{Accidental, QuarterForm, Step};
use crate::score::{
    Clef, ClefShape, Event, Id, Key, Measure, Note, Part, Score, Spanner, SpannerKind, Staff,
    TimeSignature,
};

impl Part {
    /// [`tied_to`] of the part's own curves and bars.
    pub fn tied_to(&self) -> HashSet<Id> {
        let measures = self.staves.iter().flat_map(|staff| &staff.measures);
        tied_to(&self.spanners, measures)
    }
}

/// The notes of `measures` that a tie of `spanners` leads to on the pitch it
/// comes from, which the sign before them covers. One a tie reaches under
/// another name is read as a note of its own.
pub fn tied_to<'a>(
    spanners: &[Spanner],
    measures: impl IntoIterator<Item = &'a Measure>,
) -> HashSet<Id> {
    let ties = spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Tie);
    let mut tied: HashSet<Id> = ties.clone().map(|spanner| spanner.to).collect();
    if tied.is_empty() {
        return tied;
    }
    let mut pitches = HashMap::new();
    let events = measures
        .into_iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events);
    for event in events {
        if let Event::Chord(chord) = event {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            pitches.extend(
                graces
                    .chain(&chord.notes)
                    .map(|note| (note.id, note.pitch())),
            );
        }
    }
    for tie in ties {
        // An end that names nothing is a fault of structure, left as it is.
        if let (Some(from), Some(to)) = (pitches.get(&tie.from), pitches.get(&tie.to))
            && from != to
        {
            tied.remove(&tie.to);
        }
    }
    tied
}

/// One staff's measure of a bar of a part, with what its signs are read by.
pub struct BarStaff<'a> {
    /// Counted from 0 within the part.
    pub staff: usize,
    pub measure: &'a mut Measure,
    pub key: &'a Key,
    pub time: &'a TimeSignature,
}

impl Score {
    /// Calls `visit` on every pitched note with the sign the page needs on it,
    /// as [`read_bar_signs`] has it, walking each part under the keys and
    /// metres in force. A drum takes none, so percussion staves are passed
    /// over. Quarter tones take the form [`Score::quarter_form`] finds, with
    /// `preferred` where the page does not say.
    pub fn read_signs(
        &mut self,
        preferred: QuarterForm,
        mut visit: impl FnMut(&mut Note, Option<Accidental>),
    ) {
        self.read_signs_against(preferred, |note, sign, _| visit(note, sign));
    }

    /// [`Score::read_signs`], giving as well the alteration in quarter tones
    /// in force where each note stands: what it reads as without a sign.
    pub fn read_signs_against(
        &mut self,
        preferred: QuarterForm,
        mut visit: impl FnMut(&mut Note, Option<Accidental>, i8),
    ) {
        // Before the walk changes anything, so that one form holds throughout.
        let form = self.quarter_form(preferred);
        for part in &mut self.parts {
            let tied = part.tied_to();
            let mut force =
                vec![(Key::default(), TimeSignature::new(4, 4), Clef::TREBLE); part.staves.len()];
            let bars = part.staves.iter().map(|staff| staff.measures.len()).max();
            for index in 0..bars.unwrap_or(0) {
                for (staff, (key, time, clef)) in part.staves.iter().zip(&mut force) {
                    let Some(measure) = staff.measures.get(index) else {
                        continue;
                    };
                    if let Some(stated) = &measure.attributes.key {
                        *key = stated.clone();
                    }
                    if let Some(stated) = &measure.attributes.time {
                        *time = stated.clone();
                    }
                    *clef = measure.attributes.clef.unwrap_or(*clef);
                }
                let mut bar: Vec<BarStaff> = part
                    .staves
                    .iter_mut()
                    .zip(&force)
                    .enumerate()
                    // Some imports write a drum staff with pitched notes.
                    .filter(|(_, (_, (_, _, clef)))| clef.shape != ClefShape::Percussion)
                    .filter_map(|(staff, (held, (key, time, _)))| {
                        let measure = held.measures.get_mut(index)?;
                        Some(BarStaff {
                            staff,
                            measure,
                            key,
                            time,
                        })
                    })
                    .collect();
                read_bar_signs(&mut bar, &tied, form, &mut visit);
            }
        }
    }
}

/// Calls `visit` on every pitched note of a bar of a part with the sign the
/// page needs on it, changing nothing itself. The staves are given top first,
/// and a note is read on the one it is drawn on, as [`read_bar_through`] says.
/// The rules are those of [`Staff::write_accidentals`].
///
/// Whether a sign is needed follows from the alteration alone. A quarter tone
/// has more than one: the sign the note prints now stays where it spells the
/// alteration, else an arrowed one stays arrowed, else it is of `form`.
pub fn read_bar_signs(
    bar: &mut [BarStaff<'_>],
    tied_continuations: &HashSet<Id>,
    form: QuarterForm,
    mut visit: impl FnMut(&mut Note, Option<Accidental>, i8),
) {
    // The lines where a tied note sounds other than the bar says. Its sign
    // was printed before the barline and covers that note alone, so the
    // next note struck there says what it is, a natural included.
    let mut unsaid: HashSet<(usize, Step, i8)> = HashSet::new();
    read_bar_through(bar, tied_continuations, |note, staff, in_force| {
        let Some(pitch) = note.pitch() else {
            return;
        };
        let position = (staff, pitch.step, pitch.octave);
        let as_the_bar_says = pitch.alter_quarters == in_force;
        let sign = if tied_continuations.contains(&note.id) {
            if !as_the_bar_says {
                unsaid.insert(position);
            }
            None
        // A hidden note shows no sign, so the line is still unsaid after it.
        } else if !(note.visible && unsaid.remove(&position)) && as_the_bar_says {
            None
        } else {
            match note.accidental {
                Some(printed) if printed.quarters() == pitch.alter_quarters => Some(printed),
                // A semitone has one sign, so the form given does not matter to it.
                Some(printed) if printed.is_arrowed() => {
                    Accidental::of_quarters(pitch.alter_quarters, QuarterForm::Arrows)
                }
                _ => Accidental::of_quarters(pitch.alter_quarters, form),
            }
        };
        visit(note, sign, in_force);
    });
}

/// Sets every note's printed accidental in a bar of a part, as
/// [`read_bar_signs`] has it.
pub fn write_bar_accidentals(
    bar: &mut [BarStaff<'_>],
    tied_continuations: &HashSet<Id>,
    form: QuarterForm,
) {
    read_bar_signs(bar, tied_continuations, form, |note, sign, _| {
        note.accidental = sign;
    });
}

/// Calls `visit` on every pitched note of a bar of a part in the order signs
/// are read, with the staff it is drawn on and the alteration in quarter tones
/// then in force on its step and octave there: that of the last note struck
/// there in this bar, else that staff's key's. A chord or grace moved across
/// staves is read where it is drawn, since that is where the eye finds it; one
/// moved to a staff that is not among those given is read at home. The pitch a
/// note has when `visit` returns is what holds from there on; a note a tie
/// leads to prints no sign, so nothing holds from it. Nor does anything hold
/// from a hidden note, or from a grace of a hidden chord: the reader sees no
/// sign there.
pub fn read_bar_through(
    bar: &mut [BarStaff<'_>],
    tied_continuations: &HashSet<Id>,
    mut visit: impl FnMut(&mut Note, usize, i8),
) {
    // Onset order across voices, computed rather than stored: the
    // model keeps events in performance order per voice, not their
    // absolute position.
    // The flag is false for a chord's graces, which sort before every
    // chord of their onset.
    let mut entries: Vec<(Beats, bool, usize, usize, usize)> = Vec::new();
    for (slot, held) in bar.iter().enumerate() {
        for (voice_index, voice) in held.measure.voices.iter().enumerate() {
            let mut onset = Beats::from_integer(0);
            for (event_index, event) in voice.events.iter().enumerate() {
                if let Event::Chord(chord) = event {
                    if !chord.graces.is_empty() {
                        entries.push((onset, false, slot, voice_index, event_index));
                    }
                    entries.push((onset, true, slot, voice_index, event_index));
                }
                onset += event.duration().whole_notes(held.time);
            }
        }
    }
    entries.sort();

    let staves: Vec<(usize, &Key)> = bar.iter().map(|held| (held.staff, held.key)).collect();
    // Where something `shift` staves below the one at `slot` is drawn.
    let moved = |slot: usize, shift: i8| {
        staves[slot]
            .0
            .checked_add_signed(shift.into())
            .and_then(|to| staves.iter().position(|&(staff, _)| staff == to))
            .unwrap_or(slot)
    };
    let mut forced: HashMap<(usize, Step, i8), i8> = HashMap::new();
    for (_, of_chord, slot, voice_index, event_index) in entries {
        let Event::Chord(chord) = &mut bar[slot].measure.voices[voice_index].events[event_index]
        else {
            unreachable!("only chord events were gathered above");
        };
        let chord_slot = moved(slot, chord.staff_shift);
        let chord_hidden = chord.is_hidden();
        let graces = chord.graces.iter_mut().filter(|_| !of_chord);
        let graces = graces.flat_map(|grace| {
            let drawn = moved(chord_slot, grace.staff_shift);
            grace.notes.iter_mut().map(move |note| (note, drawn))
        });
        let notes = chord.notes.iter_mut().filter(|_| of_chord);
        for (note, drawn) in graces.chain(notes.map(|note| (note, chord_slot))) {
            let Some(pitch) = note.pitch() else {
                continue;
            };
            let (staff, key) = staves[drawn];
            let position = (staff, pitch.step, pitch.octave);
            let in_force = forced
                .get(&position)
                .copied()
                .unwrap_or_else(|| key.alteration_quarters(pitch.step));
            visit(note, staff, in_force);
            // Graces are not hidden one by one: they are printed with their
            // chord or not at all.
            let printed = if of_chord {
                note.visible
            } else {
                !chord_hidden
            };
            if printed
                && let Some(pitch) = note.pitch()
                && !tied_continuations.contains(&note.id)
            {
                forced.insert(position, pitch.alter_quarters);
            }
        }
    }
}

impl Staff {
    /// Sets every note's printed accidental, walking the staff's measures in
    /// order under the key signature in force at each.
    ///
    /// Within a measure, the alteration in force for a step and octave starts
    /// from the key signature; a note whose alteration differs from what is
    /// in force gets an accidental, which then holds for that step and octave
    /// until the barline; a hidden note's holds for none, as
    /// [`read_bar_through`] says. `tied_continuations` names notes that continue a
    /// tie from the note before them: such a note never prints an accidental
    /// of its own — even where the key signature would otherwise call for one
    /// at the start of its measure. Where it sounds other than its own measure
    /// says, the sign it continues covers that note alone, and the next note
    /// struck on that step and octave prints its own. All voices on the staff
    /// share one state per measure, visited in onset order, the lower voice
    /// number first where two voices share an onset. Graces are sounded before
    /// the chord they lead to and drawn left of everything at its onset, so
    /// those of every voice are visited before any chord there, under the same
    /// in-force state — a grace can both need an accidental and set one that a
    /// chord, then or later in the bar, inherits. Nothing here prints a
    /// courtesy accidental.
    ///
    /// The staff is taken on its own, so a chord moved across staves is read
    /// with the notes here; [`Score::read_signs`] reads it where it is drawn.
    /// Nor is the score in hand, so a quarter tone with no sign to go by takes
    /// the default form.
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
            measure.write_accidentals(&key, &time, tied_continuations, QuarterForm::default());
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
        form: QuarterForm,
    ) {
        self.read_signs(key, time, tied_continuations, form, |note, sign| {
            note.accidental = sign;
        });
    }

    /// Calls `visit` on every pitched note with the accidental
    /// [`Measure::write_accidentals`] would print on it, changing nothing
    /// itself.
    pub fn read_signs(
        &mut self,
        key: &Key,
        time: &TimeSignature,
        tied_continuations: &HashSet<Id>,
        form: QuarterForm,
        mut visit: impl FnMut(&mut Note, Option<Accidental>),
    ) {
        let alone = BarStaff {
            staff: 0,
            measure: self,
            key,
            time,
        };
        read_bar_signs(&mut [alone], tied_continuations, form, |note, sign, _| {
            visit(note, sign)
        });
    }

    /// [`read_bar_through`] for this measure alone, where a chord moved across
    /// staves is read with the notes here.
    pub fn read_through(
        &mut self,
        key: &Key,
        time: &TimeSignature,
        tied_continuations: &HashSet<Id>,
        mut visit: impl FnMut(&mut Note, i8),
    ) {
        let alone = BarStaff {
            staff: 0,
            measure: self,
            key,
            time,
        };
        read_bar_through(&mut [alone], tied_continuations, |note, _, in_force| {
            visit(note, in_force);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::duration::{Duration, NoteValue};
    use crate::pitch::Pitch;
    use crate::score::{Chord, Grace, Measure, MeasureAttributes, Spanner, Voice};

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

        measure.write_accidentals(&Key::Fifths(1), &time, &HashSet::new(), QuarterForm::Stein);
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
        measure.write_accidentals(&Key::C_MAJOR, &time, &HashSet::new(), QuarterForm::Stein);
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
        measure.write_accidentals(
            &Key::C_MAJOR,
            &time,
            &HashSet::from([first]),
            QuarterForm::Stein,
        );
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
    fn a_sign_carried_by_a_tie_covers_the_tied_notes_alone() {
        let f_sharp = Pitch::new(Step::F, 1, 4);
        let signs_of = |key: Key, tied: usize| {
            let mut score = Score::new();
            score.parts.push(crate::score::Part {
                source_id: "P1".into(),
                staves: vec![Staff::new(vec![measure_of(1, Some(key), &[f_sharp; 4])])],
                ..Default::default()
            });
            score.assign_ids();
            let staff = &mut score.parts[0].staves[0];
            let continued = (0..tied).map(|index| note_id(staff, 0, index)).collect();
            staff.write_accidentals(&continued);
            [0, 1, 2, 3].map(|index| accidental_of(staff, 0, index))
        };
        let sharp = Some(Accidental::Sharp);
        assert_eq!(signs_of(Key::C_MAJOR, 1), [None, sharp, None, None]);
        assert_eq!(signs_of(Key::C_MAJOR, 2), [None, None, sharp, None]);
        assert_eq!(signs_of(Key::Fifths(1), 1), [None; 4]);
    }

    #[test]
    fn a_natural_after_a_note_tied_over_the_barline_is_printed() {
        let c_major = Key::C_MAJOR;
        let g_sharp = Pitch::new(Step::G, 1, 4);
        let g_natural = Pitch::new(Step::G, 0, 4);
        let measures = vec![
            measure_of(1, Some(c_major.clone()), &[g_sharp]),
            // The tied G# prints nothing, and the plain G after it would be
            // read as sharp too without its natural.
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

    /// One part of one staff: a bar for each list, its quarter notes given by
    /// pitch and the sign printed on each already.
    fn printed(key: Key, bars: &[&[(Pitch, Option<Accidental>)]]) -> Score {
        let measures = (1u32..)
            .zip(bars)
            .map(|(number, held)| {
                let pitches: Vec<Pitch> = held.iter().map(|&(pitch, _)| pitch).collect();
                let stated = (number == 1).then(|| key.clone());
                let mut measure = measure_of(number, stated, &pitches);
                let events = &mut measure.voices[0].events;
                for (event, &(_, sign)) in events.iter_mut().zip(*held) {
                    let Event::Chord(chord) = event else {
                        unreachable!("expected a chord")
                    };
                    chord.notes[0].accidental = sign;
                }
                measure
            })
            .collect();
        let mut score = Score::new();
        score.parts.push(crate::score::Part {
            staves: vec![Staff::new(measures)],
            ..Default::default()
        });
        score.assign_ids();
        score
    }

    /// The signs of `score` once they are worked out, in the order played.
    fn signs_read(score: &mut Score, preferred: QuarterForm) -> Vec<Option<Accidental>> {
        let mut signs = Vec::new();
        score.read_signs(preferred, |_, sign| signs.push(sign));
        signs
    }

    fn c(quarters: i8) -> Pitch {
        Pitch::altered(Step::C, quarters, 4)
    }

    fn chord_at(score: &mut Score, bar: usize, event: usize) -> &mut Chord {
        match &mut score.parts[0].staves[0].measures[bar].voices[0].events[event] {
            Event::Chord(chord) => chord,
            Event::Rest(_) => unreachable!("expected a chord"),
        }
    }

    #[test]
    fn an_f_sharp_after_a_hidden_one_needs_its_sign() {
        let fis = (Pitch::new(Step::F, 1, 4), None);
        let mut score = printed(Key::C_MAJOR, &[&[fis, fis]]);
        chord_at(&mut score, 0, 0).notes[0].visible = false;
        let sharp = Some(Accidental::Sharp);
        assert_eq!(
            signs_read(&mut score, QuarterForm::default()),
            [sharp, sharp]
        );
    }

    #[test]
    fn a_grace_of_a_hidden_chord_leaves_the_next_note_its_sign() {
        let fis = Pitch::new(Step::F, 1, 4);
        let mut score = printed(Key::C_MAJOR, &[&[(c(0), None), (fis, None)]]);
        let chord = chord_at(&mut score, 0, 0);
        chord.notes[0].visible = false;
        chord.graces.push(Grace {
            id: Id::UNASSIGNED,
            notes: vec![Note::new(fis)],
            value: NoteValue::Eighth,
            slash: false,
            staff_shift: 0,
        });
        score.assign_ids();
        assert_eq!(
            signs_read(&mut score, QuarterForm::default())[2],
            Some(Accidental::Sharp)
        );
    }

    #[test]
    fn a_hidden_note_does_not_cancel_a_sign_tied_over_the_barline() {
        let fis = (Pitch::new(Step::F, 1, 4), None);
        let f = (Pitch::new(Step::F, 0, 4), None);
        let mut score = printed(Key::C_MAJOR, &[&[fis], &[fis, f, f]]);
        let from = chord_at(&mut score, 0, 0).notes[0].id;
        let to = chord_at(&mut score, 1, 0).notes[0].id;
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
        chord_at(&mut score, 1, 1).notes[0].visible = false;
        assert_eq!(
            signs_read(&mut score, QuarterForm::default())[3],
            Some(Accidental::Natural)
        );
    }

    #[test]
    fn quarter_sign_is_printed_where_the_bar_does_not_say_it() {
        let mut score = printed(
            Key::C_MAJOR,
            &[&[(c(1), None), (c(1), None)], &[(c(1), None)]],
        );
        let sign = Some(Accidental::QuarterSharp);
        assert_eq!(
            signs_read(&mut score, QuarterForm::Stein),
            [sign, None, sign]
        );

        let every: Vec<_> = (4..)
            .zip([-3, -1, 1, 3])
            .map(|(octave, quarters)| (Pitch::altered(Step::C, quarters, octave), None))
            .collect();
        let mut score = printed(Key::C_MAJOR, &[&every]);
        assert_eq!(
            signs_read(&mut score, QuarterForm::Stein),
            [
                Some(Accidental::ThreeQuarterFlat),
                Some(Accidental::QuarterFlat),
                Some(Accidental::QuarterSharp),
                Some(Accidental::ThreeQuarterSharp),
            ]
        );
        assert_eq!(
            signs_read(&mut score, QuarterForm::Arrows),
            [
                Some(Accidental::FlatDown),
                Some(Accidental::NaturalDown),
                Some(Accidental::NaturalUp),
                Some(Accidental::SharpUp),
            ]
        );
        assert_eq!(Accidental::of_quarters(5, QuarterForm::Stein), None);
    }

    #[test]
    fn quarter_sign_is_cancelled_by_a_natural() {
        let mut score = printed(Key::C_MAJOR, &[&[(c(1), None), (c(0), None)]]);
        assert_eq!(
            signs_read(&mut score, QuarterForm::Stein),
            [Some(Accidental::QuarterSharp), Some(Accidental::Natural)]
        );
    }

    #[test]
    fn quarter_sign_keeps_its_arrow() {
        // Neither is what `Arrows` gives for its amount.
        for (quarters, sign) in [(1, Accidental::SharpDown), (-1, Accidental::FlatUp)] {
            let mut score = printed(Key::C_MAJOR, &[&[(c(quarters), Some(sign))]]);
            assert_eq!(signs_read(&mut score, QuarterForm::Stein), [Some(sign)]);
        }
        // Nor does the form given take a sign that still fits away.
        let held = Some(Accidental::QuarterSharp);
        let mut score = printed(Key::C_MAJOR, &[&[(c(1), held)]]);
        let measure = &mut score.parts[0].staves[0].measures[0];
        let mut signs = Vec::new();
        measure.read_signs(
            &Key::C_MAJOR,
            &TimeSignature::new(4, 4),
            &HashSet::new(),
            QuarterForm::Arrows,
            |_, sign| signs.push(sign),
        );
        assert_eq!(signs, [held]);
    }

    #[test]
    fn quarter_sign_of_another_amount_stays_arrowed() {
        let mut score = printed(
            Key::C_MAJOR,
            &[
                &[(c(3), Some(Accidental::NaturalUp))],
                &[(c(2), Some(Accidental::SharpDown))],
            ],
        );
        let measures = &mut score.parts[0].staves[0].measures;
        for (measure, expected) in measures
            .iter_mut()
            .zip([Accidental::SharpUp, Accidental::Sharp])
        {
            measure.write_accidentals(
                &Key::C_MAJOR,
                &TimeSignature::new(4, 4),
                &HashSet::new(),
                QuarterForm::Stein,
            );
            let Event::Chord(chord) = &measure.voices[0].events[0] else {
                unreachable!("expected a chord")
            };
            assert_eq!(chord.notes[0].accidental, Some(expected));
        }
    }

    #[test]
    fn quarter_sign_follows_a_score_of_arrows() {
        let down = Some(Accidental::NaturalDown);
        let mut score = printed(
            Key::C_MAJOR,
            &[
                &[(c(-1), down)],
                // A sharp says nothing about the form.
                &[(c(2), Some(Accidental::Sharp)), (c(1), None)],
            ],
        );
        assert_eq!(score.quarter_form(QuarterForm::Stein), QuarterForm::Arrows);
        assert_eq!(
            signs_read(&mut score, QuarterForm::Stein),
            [down, Some(Accidental::Sharp), Some(Accidental::NaturalUp)]
        );

        let stein = Some(Accidental::QuarterFlat);
        let mut score = printed(Key::C_MAJOR, &[&[(c(-1), stein)]]);
        assert_eq!(score.quarter_form(QuarterForm::Arrows), QuarterForm::Stein);
        // A hidden note prints nothing for the page to follow.
        let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0]
        else {
            unreachable!("expected a chord")
        };
        chord.notes[0].visible = false;
        assert_eq!(score.quarter_form(QuarterForm::Arrows), QuarterForm::Arrows);
    }

    #[test]
    fn quarter_sign_is_stein_where_both_are_printed() {
        let both = [
            (c(1), Some(Accidental::NaturalUp)),
            (c(-1), Some(Accidental::QuarterFlat)),
            (c(3), None),
        ];
        let mut score = printed(Key::C_MAJOR, &[&both]);
        assert_eq!(
            signs_read(&mut score, QuarterForm::default())[2],
            Some(Accidental::ThreeQuarterSharp)
        );
        // It is the preference that decides, whichever it is.
        assert_eq!(
            signs_read(&mut score, QuarterForm::Arrows)[2],
            Some(Accidental::SharpUp)
        );
    }

    #[test]
    fn quarter_sign_under_a_key_that_has_it_is_not_printed() {
        let key = Key::Custom(vec![(Step::C, Accidental::QuarterSharp)]);
        let mut score = printed(key, &[&[(c(1), None), (c(0), None), (c(1), None)]]);
        assert_eq!(
            signs_read(&mut score, QuarterForm::Stein),
            [
                None,
                Some(Accidental::Natural),
                Some(Accidental::QuarterSharp)
            ]
        );
    }
}
