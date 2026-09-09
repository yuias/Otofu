//! Reconciling the ends of curves after import.
//!
//! A tie or a slur is written as a pair of ends, and an end may be left without
//! its partner: a grace note is folded into the chord it ornaments and loses
//! the slur that reached it, and a source may simply write an end that closes
//! nothing. The engraver reads a lone end as a curve carrying on to another
//! system and draws a stub towards the edge of the page, so a leftover end
//! becomes ink that means nothing.
//!
//! Only the importer can tell the two apart, because only here is it known that
//! the partner never made it into the score at all.

use std::collections::BTreeMap;
use std::collections::HashMap;

use otofu_model::{Chord, Event, NotePlacement, Score, SlurEnd, Staff};

/// Where one end of a curve sits inside a staff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct EndAt {
    measure: usize,
    event: usize,
    /// The slur's index within its chord, or the note's index for a tie.
    index: usize,
}

/// Drops every slur and tie end whose partner is missing.
pub fn prune_unmatched(score: &mut Score) {
    for part in &mut score.parts {
        for staff in &mut part.staves {
            for voice in voice_numbers(staff) {
                drop_slurs(staff, voice, &unmatched_slurs(staff, voice));
                let (starts, stops) = unmatched_ties(staff, voice);
                clear_ties(staff, voice, &starts, &stops);
            }
        }
    }
}

/// The voice numbers a staff uses, in the order they first appear.
fn voice_numbers(staff: &Staff) -> Vec<u8> {
    let mut numbers = Vec::new();
    for measure in &staff.measures {
        for voice in &measure.voices {
            if !numbers.contains(&voice.number) {
                numbers.push(voice.number);
            }
        }
    }
    numbers
}

/// Walks one voice's chords in performance order.
fn chords(staff: &Staff, voice: u8) -> impl Iterator<Item = (usize, usize, &Chord)> {
    staff
        .measures
        .iter()
        .enumerate()
        .flat_map(move |(measure_index, measure)| {
            measure
                .voices
                .iter()
                .filter(move |candidate| candidate.number == voice)
                .flat_map(move |candidate| {
                    candidate
                        .events
                        .iter()
                        .enumerate()
                        .filter_map(move |(event_index, event)| match event {
                            Event::Chord(chord) => Some((measure_index, event_index, chord)),
                            Event::Rest(_) => None,
                        })
                })
        })
}

/// Slur ends of one voice that never found a partner.
///
/// Slurs of the same number nest rather than interleave, so the most recently
/// opened one is the one a stop closes.
fn unmatched_slurs(staff: &Staff, voice: u8) -> Vec<EndAt> {
    let mut open: BTreeMap<u8, Vec<EndAt>> = BTreeMap::new();
    let mut orphans = Vec::new();
    for (measure, event, chord) in chords(staff, voice) {
        for (index, slur) in chord.slurs.iter().enumerate() {
            let at = EndAt {
                measure,
                event,
                index,
            };
            match slur.end {
                SlurEnd::Start => open.entry(slur.number).or_default().push(at),
                SlurEnd::Stop => {
                    if open.get_mut(&slur.number).and_then(Vec::pop).is_none() {
                        orphans.push(at);
                    }
                }
            }
        }
    }
    orphans.extend(open.into_values().flatten());
    orphans
}

/// Tie ends of one voice that never found a partner, starts first.
///
/// A tie joins one pitch to the same pitch, which is what pairs the ends; a
/// note that both stops and starts a tie is the middle of a chain, so the stop
/// is resolved before the start is opened.
fn unmatched_ties(staff: &Staff, voice: u8) -> (Vec<EndAt>, Vec<EndAt>) {
    let mut open: HashMap<NotePlacement, Vec<EndAt>> = HashMap::new();
    let mut stops = Vec::new();
    for (measure, event, chord) in chords(staff, voice) {
        for (index, note) in chord.notes.iter().enumerate() {
            let at = EndAt {
                measure,
                event,
                index,
            };
            if note.tie_stop && open.get_mut(&note.placement).and_then(Vec::pop).is_none() {
                stops.push(at);
            }
            if note.tie_start {
                open.entry(note.placement).or_default().push(at);
            }
        }
    }
    (open.into_values().flatten().collect(), stops)
}

/// Applies `action` to every chord of one voice, giving it its own position.
fn edit_chords(staff: &mut Staff, voice: u8, mut action: impl FnMut(usize, usize, &mut Chord)) {
    for (measure_index, measure) in staff.measures.iter_mut().enumerate() {
        for candidate in measure.voices.iter_mut() {
            if candidate.number != voice {
                continue;
            }
            for (event_index, event) in candidate.events.iter_mut().enumerate() {
                if let Event::Chord(chord) = event {
                    action(measure_index, event_index, chord);
                }
            }
        }
    }
}

fn drop_slurs(staff: &mut Staff, voice: u8, orphans: &[EndAt]) {
    if orphans.is_empty() {
        return;
    }
    edit_chords(staff, voice, |measure, event, chord| {
        let mut index = 0;
        chord.slurs.retain(|_| {
            let at = EndAt {
                measure,
                event,
                index,
            };
            index += 1;
            !orphans.contains(&at)
        });
    });
}

fn clear_ties(staff: &mut Staff, voice: u8, starts: &[EndAt], stops: &[EndAt]) {
    if starts.is_empty() && stops.is_empty() {
        return;
    }
    edit_chords(staff, voice, |measure, event, chord| {
        for (index, note) in chord.notes.iter_mut().enumerate() {
            let at = EndAt {
                measure,
                event,
                index,
            };
            if starts.contains(&at) {
                note.tie_start = false;
            }
            if stops.contains(&at) {
                note.tie_stop = false;
            }
        }
    });
}
