//! One `<note>`: a chord head by head, or a rest.

use otofu_model::{
    Chord, Duration, Note, NotePlacement, NoteValue, Pitch, Rest, StemDirection, Step, TupletRatio,
};

use super::{Xml, accidental_name};

/// Where an event sits: the staff (counted from zero) and voice it is written
/// in, and how many ticks it moves the cursor by.
pub(super) struct Slot {
    pub staff: usize,
    pub voice: u8,
    pub length: i64,
}

/// What a note value, its dots and its tuplet say, for a duration that has a
/// written value.
fn written(duration: &Duration) -> Option<(NoteValue, u8, Option<TupletRatio>)> {
    match duration {
        Duration::Written {
            value,
            dots,
            tuplet,
        } => Some((*value, *dots, *tuplet)),
        // No written value to state: `<duration>` alone is written, and the
        // reader takes the longest value that fits.
        Duration::Measure | Duration::Exact(_) => None,
    }
}

fn print_object(visible: bool) -> &'static [(&'static str, &'static str)] {
    if visible {
        &[]
    } else {
        &[("print-object", "no")]
    }
}

fn type_and_dots(xml: &mut Xml, value: NoteValue, dots: u8) {
    xml.text("type", &[], value.as_str());
    for _ in 0..dots {
        xml.empty("dot", &[]);
    }
}

fn time_modification(xml: &mut Xml, ratio: TupletRatio) {
    let TupletRatio { actual, normal } = ratio;
    xml.open("time-modification", &[]);
    xml.text("actual-notes", &[], &actual.to_string());
    xml.text("normal-notes", &[], &normal.to_string());
    xml.close("time-modification");
}

/// An element that may carry the step and octave a staff position is read
/// from; with no position it is written empty.
fn position_element(
    xml: &mut Xml,
    name: &str,
    attributes: &[(&str, &str)],
    position: Option<(Step, i8)>,
) {
    let Some((step, octave)) = position else {
        return xml.empty(name, attributes);
    };
    xml.open(name, attributes);
    xml.text("display-step", &[], step.as_str());
    xml.text("display-octave", &[], &octave.to_string());
    xml.close(name);
}

fn pitch(xml: &mut Xml, pitch: &Pitch) {
    let Pitch {
        step,
        alter_quarters,
        octave,
    } = pitch;
    xml.open("pitch", &[]);
    xml.text("step", &[], step.as_str());
    if *alter_quarters != 0 {
        // The model counts quarter tones and the schema semitones.
        xml.text(
            "alter",
            &[],
            &(f64::from(*alter_quarters) / 2.0).to_string(),
        );
    }
    xml.text("octave", &[], &octave.to_string());
    xml.close("pitch");
}

/// Every head of the chord is a `<note>` of its own, on the chord's staff and
/// in its voice, so that the reader joins them by `<chord/>` alone.
pub(super) fn chord(xml: &mut Xml, at: &Slot, chord: &Chord) {
    // Every field is named, with no `..`, so that a field added to the model
    // fails to compile here until it is written or skipped on purpose.
    let Chord {
        id: _,
        duration,
        notes,
        stem,
        staff_shift: _,
        beams: _,
        tuplet_start: _,
        tuplet_stop: _,
        tuplet_style: _,
        articulations: _,
        directions: _,
        clef_change: _,
        fermata: _,
        arpeggio: _,
        tremolo: _,
        ornament: _,
        lyrics: _,
        graces: _,
        spaced_when_hidden: _,
        cue: _,
        cue_sounds: _,
    } = chord;
    let written = written(duration);
    for (index, note) in notes.iter().enumerate() {
        let Note {
            id: _,
            placement,
            head: _,
            filled: _,
            accidental,
            visible,
            fingering: _,
            accidental_parentheses,
        } = note;
        xml.open("note", print_object(*visible));
        if index > 0 {
            xml.empty("chord", &[]);
        }
        match placement {
            NotePlacement::Pitched(note_pitch) => pitch(xml, note_pitch),
            NotePlacement::Unpitched { display } => {
                position_element(xml, "unpitched", &[], *display);
            }
        }
        xml.text("duration", &[], &at.length.to_string());
        xml.text("voice", &[], &at.voice.to_string());
        if let Some((value, dots, _)) = written {
            type_and_dots(xml, value, dots);
        }
        if let Some(accidental) = accidental {
            let attributes: &[(&str, &str)] = if *accidental_parentheses {
                &[("parentheses", "yes")]
            } else {
                &[]
            };
            xml.text("accidental", attributes, accidental_name(*accidental));
        }
        if let Some((_, _, Some(ratio))) = written {
            time_modification(xml, ratio);
        }
        match stem {
            StemDirection::Automatic => {}
            StemDirection::Up => xml.text("stem", &[], "up"),
            StemDirection::Down => xml.text("stem", &[], "down"),
            StemDirection::None => xml.text("stem", &[], "none"),
        }
        xml.text("staff", &[], &(at.staff + 1).to_string());
        xml.close("note");
    }
}

/// A rest is a `<note>`, hidden or not, except one of an exact length. The
/// reader makes those only to hold a gap open, so they are written as a
/// `<forward>`; as a note one would read back as a written value.
pub(super) fn rest(xml: &mut Xml, at: &Slot, rest: &Rest) {
    let Rest {
        id: _,
        duration,
        visible,
        tuplet_start: _,
        tuplet_stop: _,
        tuplet_style: _,
        directions: _,
        clef_change: _,
        fermata: _,
        cue: _,
        position,
    } = rest;
    let whole_bar = match duration {
        Duration::Written {
            value: _,
            dots: _,
            tuplet: _,
        } => false,
        Duration::Measure => true,
        Duration::Exact(_) => {
            xml.open("forward", &[]);
            xml.text("duration", &[], &at.length.to_string());
            xml.close("forward");
            return;
        }
    };
    xml.open("note", print_object(*visible));
    let attributes: &[(&str, &str)] = if whole_bar {
        &[("measure", "yes")]
    } else {
        &[]
    };
    position_element(xml, "rest", attributes, *position);
    xml.text("duration", &[], &at.length.to_string());
    xml.text("voice", &[], &at.voice.to_string());
    if let Some((value, dots, tuplet)) = written(duration) {
        type_and_dots(xml, value, dots);
        if let Some(ratio) = tuplet {
            time_modification(xml, ratio);
        }
    }
    xml.text("staff", &[], &(at.staff + 1).to_string());
    xml.close("note");
}
