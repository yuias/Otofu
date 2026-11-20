//! Frames, entries and their notes: the music of the first layer.

use std::collections::HashMap;

use otofu_model::{
    Accidental, Beats, Chord, Duration, Event, Key, Note, NoteValue, Pitch, Rest, Score,
    StemDirection, Step, Voice,
};

use crate::enigma::Enigma;
use crate::score::StaffMap;

/// Where an entry's event lives in the model.
#[derive(Debug)]
pub(crate) struct EntryAddr {
    pub(crate) part: usize,
    pub(crate) staff: usize,
    pub(crate) measure: usize,
    pub(crate) voice: usize,
    pub(crate) event: usize,
    /// Finale's id of each note, in the chord's note order. Ties and marks
    /// name a note by this id.
    pub(crate) note_ids: Vec<i32>,
}

/// Entry number -> the event it became. An entry that became no event of its
/// own (a grace, or one of a second voice) is not in it.
#[derive(Debug, Default)]
pub(crate) struct EntryMap {
    pub(crate) entries: HashMap<i32, EntryAddr>,
}

/// An entry's length in EDU (1024 to the quarter) as a duration.
///
/// The highest set bit is the note value and each further bit just below it
/// is a dot. Any other length has no spelling and is kept exact. `dura` is
/// positive.
fn duration_of(dura: i32) -> Duration {
    let bits = dura.count_ones();
    let top = 31u32.saturating_sub(dura.leading_zeros());
    // The 256th note, 16 EDU, is the shortest value; a maxima is 32768.
    let spelled =
        (4..=15).contains(&top) && top + 1 >= bits && dura == ((1 << bits) - 1) << (top + 1 - bits);
    if spelled {
        Duration::dotted(NoteValue::ALL[(15 - top) as usize], (bits - 1) as u8)
    } else {
        Duration::Exact(Beats::new(i64::from(dura), 4096))
    }
}

/// Reads each staff's first layer into voice 1 of its measures. A measure
/// that has no such layer keeps the full-measure rest it started with.
pub(crate) fn fill(enigma: &Enigma, staff_map: &StaffMap, score: &mut Score) -> EntryMap {
    let mut map = EntryMap::default();
    for (&staff_number, addr) in &staff_map.staves {
        let measures = &mut score.parts[addr.part].staves[addr.staff].measures;
        for (measure_index, measure) in measures.iter_mut().enumerate() {
            let Some(frame) = enigma
                .detail("gfhold", (staff_number, measure.number as i32, 0))
                .and_then(|gfhold| gfhold.small("frame1"))
            else {
                continue;
            };
            let Some(first_record) = enigma.other("frameSpec", frame, 0) else {
                continue;
            };
            // A legacy pickup keeps its entries in the second record, and the
            // first says how far into the measure they start.
            let (spacer, record) = match first_record.small("startTime").filter(|time| *time > 0) {
                Some(time) => (time, enigma.other("frameSpec", frame, 1)),
                None => (0, Some(first_record)),
            };
            let Some(record) = record else {
                continue;
            };

            let spelling = addr.spelling[measure_index];
            let key = Key::Fifths(spelling.fifths);
            // (entry number, its events, the note ids it carries)
            let mut events: Vec<(Option<i32>, Event, Vec<i32>)> = Vec::new();
            if spacer > 0 {
                events.push((
                    None,
                    Event::Rest(Rest::spacer(duration_of(spacer))),
                    Vec::new(),
                ));
            }

            let end = record.small("endEntry");
            let mut number = record.small("startEntry");
            // The chain continues into other frames, so it ends at the frame's
            // last entry; it can hold no more steps than there are entries.
            for _ in 0..enigma.entries.len() {
                let Some((entry_number, entry)) = number.and_then(|n| Some((n, enigma.entry(n)?)))
                else {
                    break;
                };
                // A grace takes no time and belongs to the chord it precedes; a
                // second voice is not read. Neither is an event of this layer.
                if let (Some(dura), false, false) = (
                    entry.small("dura").filter(|dura| *dura > 0),
                    entry.flag("graceNote"),
                    entry.flag("v2"),
                ) {
                    let duration = duration_of(dura);
                    let hidden = entry.flag("ignore");
                    let mut note_ids = Vec::new();
                    let mut notes = Vec::new();
                    if entry.flag("isNote") {
                        for note in entry.children_named("note") {
                            // Degrees count from the tonic, which Finale places in
                            // the octave of middle C.
                            let position = spelling.tonic + note.small("harmLev").unwrap_or(0);
                            let step = Step::from_diatonic_index(position);
                            let alter = note.small("harmAlt").unwrap_or(0)
                                + i32::from(key.alteration(step));
                            let pitch =
                                Pitch::new(step, alter as i8, (4 + position.div_euclid(7)) as i8);
                            let mut written = Note::new(pitch);
                            written.visible = !hidden;
                            // The printed accidental is stored, never worked out.
                            if note.flag("showAcci") {
                                written.accidental = Accidental::from_alter(alter as i8);
                                written.accidental_parentheses = note.flag("parenAcci");
                            }
                            note_ids.push(note.small("id").unwrap_or(0));
                            notes.push(written);
                        }
                    }
                    let event = if notes.is_empty() {
                        let mut rest = Rest::new(duration);
                        rest.visible = !hidden;
                        Event::Rest(rest)
                    } else {
                        let stem = match (entry.flag("freezeStem"), entry.flag("upStem")) {
                            (true, true) => StemDirection::Up,
                            (true, false) => StemDirection::Down,
                            // Without the freeze the flag is only what Finale
                            // last chose, not something the user asked for.
                            (false, _) => StemDirection::Automatic,
                        };
                        // `single` supplies every default; its placeholder note
                        // is replaced.
                        Event::Chord(Chord {
                            notes,
                            stem,
                            ..Chord::single(Pitch::new(Step::C, 0, 4), duration)
                        })
                    };
                    events.push((Some(entry_number), event, note_ids));
                }
                if Some(entry_number) == end {
                    break;
                }
                number = entry.attr("next").and_then(|next| next.trim().parse().ok());
            }

            // A rest alone in its frame that is a whole rest is Finale's
            // full-measure rest, whatever the metre.
            if let [(_, Event::Rest(rest), _)] = events.as_mut_slice()
                && rest.duration == Duration::new(NoteValue::Whole)
            {
                rest.duration = Duration::Measure;
            }

            if events.is_empty() {
                continue;
            }
            let mut voice = Voice::new(1);
            for (event_index, (entry_number, event, note_ids)) in events.into_iter().enumerate() {
                if let Some(entry_number) = entry_number {
                    map.entries.insert(
                        entry_number,
                        EntryAddr {
                            part: addr.part,
                            staff: addr.staff,
                            measure: measure_index,
                            voice: 0,
                            event: event_index,
                            note_ids,
                        },
                    );
                }
                voice.events.push(event);
            }
            measure.voices = vec![voice];
        }
    }
    map
}
