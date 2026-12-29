use super::score::from_lowest;
use super::tokens::{Flat, Sort};
use crate::form::{self, Mark, SignMark};
use otofu_model::{Accidental, Beats, Clef, Event, Note, Pitch, QuarterForm};

/// The clefs `show` writes within a bar, and where.
pub(super) fn clef_tokens(flats: &[Flat], onsets: &[Beats]) -> Vec<(Beats, Clef)> {
    flats
        .iter()
        .zip(onsets)
        .skip(1)
        .filter_map(|(flat, &onset)| Some((onset, *flat.clefs.last()?)))
        .collect()
}

fn sign_of(pitch: Pitch) -> Option<Accidental> {
    Accidental::of_quarters(pitch.alter_quarters, QuarterForm::default())
}

/// Prints what `?` and `=` ask for, or takes it off again.
pub(super) fn set_sign(note: &mut Note, sign: SignMark) {
    note.accidental = match sign {
        SignMark::Needed => None,
        _ => note.pitch().and_then(sign_of),
    };
    note.accidental_parentheses = sign == SignMark::Bracketed;
}

/// Prints what `?` and `=` ask of the notes of a new event, its grace notes
/// among them.
pub(super) fn ask_signs(event: &mut Event, flat: &Flat) {
    let Event::Chord(chord) = event else {
        return;
    };
    let graces = chord.graces.iter_mut().zip(&flat.graces);
    for (notes, heads) in graces
        .map(|(grace, flat)| (&mut grace.notes, &flat.heads))
        .chain([(&mut chord.notes, &flat.heads)])
    {
        let order = from_lowest(notes);
        for (at, head) in order.into_iter().zip(heads) {
            if head.sign != SignMark::Needed {
                set_sign(&mut notes[at], head.sign);
            }
        }
    }
}

/// Puts on `event` what the line says of it now and did not before. The rest
/// stays, whether the form can write it or not.
pub(super) fn apply_marks(event: &mut Event, old: &Flat, new: &Flat, laid: &Event) {
    let changed = |wanted: fn(&Mark) -> bool| {
        !old.marks
            .iter()
            .filter(|mark| wanted(mark))
            .eq(new.marks.iter().filter(|mark| wanted(mark)))
    };
    if changed(|mark| *mark == Mark::Fermata) {
        *event.fermata_mut() = laid.fermata();
    }
    match (event, laid) {
        (Event::Rest(rest), Event::Rest(_)) => {
            if old.sort != new.sort {
                rest.visible = new.sort == Sort::Rest;
            }
        }
        (Event::Chord(chord), Event::Chord(laid)) => {
            let order = from_lowest(&chord.notes);
            for ((&at, was), is) in order.iter().zip(&old.heads).zip(&new.heads) {
                if was.sign != is.sign {
                    set_sign(&mut chord.notes[at], is.sign);
                }
            }
            if changed(|mark| matches!(mark, Mark::Articulation(_))) {
                let nameable = |articulation: &otofu_model::Articulation| {
                    form::ARTICULATIONS
                        .iter()
                        .any(|(_, named)| named == articulation)
                };
                chord
                    .articulations
                    .retain(|held| !nameable(held) || laid.articulations.contains(held));
                for &articulation in &laid.articulations {
                    if !chord.articulations.contains(&articulation) {
                        chord.articulations.push(articulation);
                    }
                }
            }
            if changed(|mark| matches!(mark, Mark::Ornament(_))) {
                chord.ornament = laid.ornament;
            }
            if changed(|mark| *mark == Mark::Arpeggio) {
                chord.arpeggio = laid.arpeggio;
            }
            if changed(|mark| matches!(mark, Mark::Tremolo(_))) {
                chord.tremolo = laid.tremolo;
            }
            if changed(|mark| matches!(mark, Mark::Finger(_))) {
                let fingered = from_lowest(&laid.notes);
                for (&at, &from) in order.iter().zip(&fingered) {
                    chord.notes[at].fingering = laid.notes[from].fingering.clone();
                }
            }
            if changed(|mark| matches!(mark, Mark::Staff(_))) {
                chord.staff_shift = laid.staff_shift;
            }
        }
        _ => {}
    }
}

pub(super) fn set_tuplet(event: &mut Event, from: &Event) {
    let (start, stop) = match from {
        Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop),
        Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop),
    };
    match event {
        Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop) = (start, stop),
        Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop) = (start, stop),
    }
}

/// What belongs to the place of an event in its voice rather than to its note.
pub(super) fn take_slot(event: &mut Event, was: &Event) {
    let (start, stop, style) = match was {
        Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop, chord.tuplet_style),
        Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop, rest.tuplet_style),
    };
    match event {
        Event::Chord(chord) => {
            (chord.tuplet_start, chord.tuplet_stop, chord.tuplet_style) = (start, stop, style);
            if let Event::Chord(was) = was {
                chord.beams.clone_from(&was.beams);
            }
        }
        Event::Rest(rest) => {
            (rest.tuplet_start, rest.tuplet_stop, rest.tuplet_style) = (start, stop, style);
        }
    }
}
