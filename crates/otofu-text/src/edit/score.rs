use super::StaffAt;
use otofu_model::{Beats, Clef, Event, Measure, Note, Pitch, Score, TimeSignature, TupletRatio};

/// The metre of each bar of a staff.
pub(super) fn metres(staff: &otofu_model::Staff) -> Vec<TimeSignature> {
    let mut time = TimeSignature::new(4, 4);
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            time.clone()
        })
        .collect()
}

/// The lowest voice number on a staff, which the text calls 1.
pub(super) fn lowest_voice(staff: &otofu_model::Staff) -> u8 {
    staff
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .filter(|voice| !voice.events.is_empty())
        .map(|voice| voice.number)
        .min()
        .unwrap_or(1)
}

pub(super) fn source_voice(score: &Score, (part, staff): StaffAt, voice: u8) -> u8 {
    lowest_voice(&score.parts[part].staves[staff]).saturating_add(voice.saturating_sub(1))
}

/// An event with the moment it starts at.
pub(super) fn onsets(events: &[Event], time: &TimeSignature) -> Vec<Beats> {
    let mut onset = Beats::from_integer(0);
    events
        .iter()
        .map(|event| {
            let at = onset;
            onset += event.whole_notes(time);
            at
        })
        .collect()
}

pub(super) fn events_of(measure: &Measure, number: u8) -> &[Event] {
    measure
        .voices
        .iter()
        .find(|voice| voice.number == number)
        .map_or(&[], |voice| &voice.events)
}

/// The lengths of the events of a voice and the tuplets they are in.
pub(super) fn rhythm(events: &[Event], time: &TimeSignature) -> Vec<(Beats, Option<TupletRatio>)> {
    events
        .iter()
        .map(|event| (event.whole_notes(time), event.duration().tuplet()))
        .collect()
}

pub(super) fn pitches(notes: &[Note]) -> Vec<Pitch> {
    let mut pitches: Vec<Pitch> = notes.iter().filter_map(Note::pitch).collect();
    pitches.sort_by_key(|pitch| (pitch.diatonic_position(), pitch.alter_quarters));
    pitches
}

/// The notes of a chord from the lowest up, as the heads of its token are.
pub(super) fn from_lowest(notes: &[Note]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&at| {
        notes[at]
            .pitch()
            .map(|pitch| (pitch.diatonic_position(), pitch.alter_quarters))
    });
    order
}

/// The clef a staff reads in as the bar at `index` starts, before what the bar
/// states, and at its end.
pub(super) fn clef_before(score: &Score, (part, staff): StaffAt, index: usize) -> Clef {
    let mut time = TimeSignature::new(4, 4);
    let mut clef = Clef::TREBLE;
    for measure in score.parts[part].staves[staff].measures.iter().take(index) {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        if let Some(stated) = measure.attributes.clef {
            clef = stated;
        }
        if let Some(&(_, changed)) = measure.clef_changes(&time).last() {
            clef = changed;
        }
        clef = measure.closing_clef.unwrap_or(clef);
    }
    clef
}
