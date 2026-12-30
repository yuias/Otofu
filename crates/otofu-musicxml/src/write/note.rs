//! One `<note>`: a chord head by head, or a rest.

use otofu_model::{
    BeamAction, Chord, Duration, Grace, Lyric, LyricAlign, Note, NotePlacement, NoteValue,
    NoteheadShape, Pitch, Rest, StemDirection, Step, Syllabic, TupletRatio,
};

use otofu_format::SourceLayout;

use super::notations::{End, Mark, Spans};
use super::{Xml, accidental_name, layout, notations};
use crate::spanner::Place;

/// Where an event sits: the staff (counted from zero) and voice it is written
/// in, how many ticks it moves the cursor by, and where it is in the part,
/// which is what the ends of spanners are looked up by.
pub(super) struct Slot<'a> {
    pub layout: &'a SourceLayout,
    /// The id the part is written under.
    pub part: &'a str,
    pub staff: usize,
    pub voice: u8,
    pub length: i64,
    pub place: Place,
    pub spans: &'a Spans,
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

/// `cue_sized` marks a note that is drawn small but still sounds, which has
/// no `<cue/>` to say so.
fn type_and_dots(xml: &mut Xml, value: NoteValue, dots: u8, cue_sized: bool) {
    let attributes: &[(&str, &str)] = if cue_sized { &[("size", "cue")] } else { &[] };
    xml.text("type", attributes, value.as_str());
    for _ in 0..dots {
        xml.empty("dot", &[]);
    }
}

/// The staff a head is written on, counted from zero, for a staff `shift`
/// below the one its voice belongs to.
fn shifted(staff: usize, shift: i8) -> usize {
    staff.saturating_add_signed(isize::from(shift))
}

/// The `<tie>` of a note, which is what plays; the `<tied>` that draws it is
/// in `<notations>`.
fn ties(xml: &mut Xml, ends: &[End]) {
    for end in ends {
        if let Mark::Tie { placement: _ } = end.mark {
            xml.empty(
                "tie",
                &[("type", if end.starts { "start" } else { "stop" })],
            );
        }
    }
}

fn placement(xml: &mut Xml, placement: &NotePlacement) {
    match placement {
        NotePlacement::Pitched(note_pitch) => pitch(xml, note_pitch),
        NotePlacement::Unpitched { display, .. } => {
            position_element(xml, "unpitched", &[], *display);
        }
    }
}

/// Names the drum a note sounds as, which the part's list declares.
fn instrument(xml: &mut Xml, part: &str, placement: &NotePlacement) {
    if let Some(key) = drum_of(placement) {
        xml.empty("instrument", &[("id", &drum_id(part, key))]);
    }
}

/// The drum key to write for a placement. MusicXML has no more than 128.
pub(super) fn drum_of(placement: &NotePlacement) -> Option<u8> {
    match placement {
        NotePlacement::Unpitched { sound, .. } => sound.filter(|key| *key <= 127),
        NotePlacement::Pitched(_) => None,
    }
}

/// The id of the instrument that stands for a drum key in a part.
pub(super) fn drum_id(part: &str, key: u8) -> String {
    format!("{part}-I{}", key + 1)
}

fn accidental(xml: &mut Xml, note: &Note) {
    if let Some(accidental) = note.accidental {
        let attributes: &[(&str, &str)] = if note.accidental_parentheses {
            &[("parentheses", "yes")]
        } else {
            &[]
        };
        xml.text("accidental", attributes, accidental_name(accidental));
    }
}

/// A shape or a fill that the note value alone would not give.
fn notehead(xml: &mut Xml, head: NoteheadShape, filled: Option<bool>) {
    let attributes: &[(&str, &str)] = match filled {
        Some(true) => &[("filled", "yes")],
        Some(false) => &[("filled", "no")],
        None if head == NoteheadShape::Normal => return,
        None => &[],
    };
    xml.text("notehead", attributes, head.as_str());
}

fn beams(xml: &mut Xml, beams: &[BeamAction]) {
    for (index, action) in beams.iter().enumerate() {
        xml.text(
            "beam",
            &[("number", &(index + 1).to_string())],
            match action {
                BeamAction::Begin => "begin",
                BeamAction::Continue => "continue",
                BeamAction::End => "end",
                BeamAction::ForwardHook => "forward hook",
                BeamAction::BackwardHook => "backward hook",
            },
        );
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

fn write_lyrics(xml: &mut Xml, layout: &SourceLayout, lyrics: &[Lyric]) {
    for lyric in lyrics {
        let Lyric {
            number,
            text,
            syllabic,
            extend,
            align,
        } = lyric;
        let number = number.to_string();
        let mut attributes = vec![("number", number.as_str())];
        let default_y = layout::lyric_default_y(layout, lyric.number);
        if let Some(y) = &default_y {
            attributes.push(("default-y", y));
        }
        match align {
            LyricAlign::Center => {}
            LyricAlign::Left => attributes.push(("justify", "left")),
            LyricAlign::Right => attributes.push(("justify", "right")),
        }
        xml.open("lyric", &attributes);
        xml.text(
            "syllabic",
            &[],
            match syllabic {
                Syllabic::Single => "single",
                Syllabic::Begin => "begin",
                Syllabic::Middle => "middle",
                Syllabic::End => "end",
            },
        );
        xml.text("text", &[], text);
        if *extend {
            xml.empty("extend", &[]);
        }
        xml.close("lyric");
    }
}

/// Ornaments crushed in before their chord. Each is written in the chord's
/// voice with no `<backup>` between, which is how the reader finds the chord
/// it belongs to; `staff` is the one the chord itself is written on.
fn graces(xml: &mut Xml, at: &Slot, staff: usize, graces: &[Grace]) {
    for (grace_index, grace) in graces.iter().enumerate() {
        let Grace {
            id: _,
            notes,
            value,
            slash,
            staff_shift,
        } = grace;
        let staff = shifted(staff, *staff_shift);
        for (index, note) in notes.iter().enumerate() {
            let Note {
                id: _,
                placement: note_placement,
                head,
                filled,
                accidental: _,
                visible,
                // Read by `notations::grace`.
                fingering: _,
                accidental_parentheses: _,
            } = note;
            xml.open("note", print_object(*visible));
            xml.empty("grace", if *slash { &[("slash", "yes")] } else { &[] });
            if index > 0 {
                xml.empty("chord", &[]);
            }
            let ends = at.spans.at(Place {
                grace: Some(grace_index),
                note: Some(index),
                ..at.place
            });
            placement(xml, note_placement);
            ties(xml, ends);
            instrument(xml, at.part, note_placement);
            xml.text("voice", &[], &at.voice.to_string());
            // Without a `<type>` the reader takes an eighth.
            type_and_dots(xml, *value, 0, false);
            accidental(xml, note);
            notehead(xml, *head, *filled);
            xml.text("staff", &[], &(staff + 1).to_string());
            notations::grace(xml, note, ends);
            xml.close("note");
        }
    }
}

/// Every head of the chord is a `<note>` of its own, on the chord's staff and
/// in its voice, so that the reader joins them by `<chord/>` alone.
pub(super) fn chord(xml: &mut Xml, at: &Slot, chord: &Chord, tremolo_stop: Option<u8>) {
    // Every field is named, with no `..`, so that a field added to the model
    // fails to compile here until it is written or skipped on purpose.
    let Chord {
        id: _,
        duration,
        notes,
        stem,
        staff_shift,
        beams: chord_beams,
        // MusicXML has no way to say it.
        flat_beam: _,
        // Written in front of the chord by the part.
        directions: _,
        clef_change: _,
        // The marks below are written by `notations::chord`.
        tuplet_start: _,
        tuplet_stop: _,
        tuplet_style: _,
        articulations: _,
        fermata: _,
        arpeggio: _,
        tremolo: _,
        ornament: _,
        lyrics,
        graces: chord_graces,
        spaced_when_hidden,
        cue,
        cue_sounds,
    } = chord;
    // The shift moves where the heads are drawn, and the reader recovers it
    // from the `<staff>` of the heads where a beam group or the voice numbered
    // alike on that staff shows that the voice belongs elsewhere.
    let staff = shifted(at.staff, *staff_shift);
    graces(xml, at, staff, chord_graces);
    let written = written(duration);
    for (index, note) in notes.iter().enumerate() {
        let Note {
            id: _,
            placement: note_placement,
            head,
            filled,
            accidental: _,
            visible,
            fingering: _,
            accidental_parentheses: _,
        } = note;
        let mut attributes = print_object(*visible).to_vec();
        if !spaced_when_hidden {
            attributes.push(("print-spacing", "no"));
        }
        xml.open("note", &attributes);
        // A sounding cue-sized note has no `<cue/>`: that element silences it.
        let silent_cue = *cue && !cue_sounds;
        if silent_cue {
            xml.empty("cue", &[]);
        }
        if index > 0 {
            xml.empty("chord", &[]);
        }
        placement(xml, note_placement);
        xml.text("duration", &[], &at.length.to_string());
        let note_ends = at.spans.at(Place {
            note: Some(index),
            ..at.place
        });
        // The schema has no `<tie>` on a `<cue/>` note, which carries its tie
        // as `<tied>` alone.
        if !silent_cue {
            ties(xml, note_ends);
        }
        instrument(xml, at.part, note_placement);
        xml.text("voice", &[], &at.voice.to_string());
        if let Some((value, dots, _)) = written {
            type_and_dots(xml, value, dots, *cue && *cue_sounds);
        }
        accidental(xml, note);
        if let Some((_, _, Some(ratio))) = written {
            time_modification(xml, ratio);
        }
        match stem {
            StemDirection::Automatic => {}
            StemDirection::Up => xml.text("stem", &[], "up"),
            StemDirection::Down => xml.text("stem", &[], "down"),
            StemDirection::None => xml.text("stem", &[], "none"),
        }
        notehead(xml, *head, *filled);
        xml.text("staff", &[], &(staff + 1).to_string());
        beams(xml, chord_beams);
        notations::chord(
            xml,
            chord,
            note,
            index,
            tremolo_stop,
            note_ends,
            at.spans.at(at.place),
        );
        // The reader takes the lyrics from the first head only.
        if index == 0 {
            write_lyrics(xml, at.layout, lyrics);
        }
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
        // The room of a hidden rest is not carried: it reads back as a gap.
        spaced_when_hidden: _,
        tuplet_start: _,
        tuplet_stop: _,
        tuplet_style: _,
        // Written in front of the rest by the part.
        directions: _,
        clef_change: _,
        fermata: _,
        cue,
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
    if *cue {
        xml.empty("cue", &[]);
    }
    let attributes: &[(&str, &str)] = if whole_bar {
        &[("measure", "yes")]
    } else {
        &[]
    };
    position_element(xml, "rest", attributes, *position);
    xml.text("duration", &[], &at.length.to_string());
    xml.text("voice", &[], &at.voice.to_string());
    if let Some((value, dots, tuplet)) = written(duration) {
        type_and_dots(xml, value, dots, false);
        if let Some(ratio) = tuplet {
            time_modification(xml, ratio);
        }
    }
    xml.text("staff", &[], &(at.staff + 1).to_string());
    notations::rest(xml, rest);
    xml.close("note");
}
