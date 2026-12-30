//! Joining the ends of curves into spanners after import.
//!
//! MusicXML writes a tie or a slur as a mark at each of its
//! ends and links the two by nothing at all, so the pairing has to be worked
//! out here. It cannot be done while reading: a `Spanner` names its ends by
//! `Id`, and nothing carries one until the score adopts it. Ends are
//! therefore recorded as where they sit, and turned into spanners once the
//! ids exist.
//!
//! Pairing is scoped to the part rather than to a staff, which is what lets a
//! tie leave one hand of a keyboard part and land on the other. Within a part,
//! an end prefers a partner in its own voice, so two voices sharing one slur
//! number (exporters mostly do not bother giving each voice its own numbers)
//! do not cross-pair. An end whose partner never arrives produces no spanner
//! at all: a source may write one that closes nothing, and a grace note
//! folded into the chord it ornaments can take the slur that reached it out
//! of the score. A tie is the exception where the stray end that answers it
//! stands right after it on another pitch: see `pair_strays`.
//!
//! What is paired here: ties (`<tied>`), slurs (`<slur>`), a trill's wavy
//! line (`<wavy-line>`) and glissandi (`<glissando>`, `<slide>`), each kept
//! apart from the others by its own `EndKey` variant even where a source
//! reuses the same `number` across them. A glissando's ends are notes, as a
//! tie's are, where a slur's are chords. Octave lines (`<octave-shift>`)
//! arrive already paired.

use std::collections::{BTreeMap, HashMap, HashSet};

use otofu_model::{
    Barline, Beats, Event, Id, NotePlacement, Part, Placement, Score, Spanner, SpannerKind, Staff,
};

/// One end of a curve as the source wrote it.
#[derive(Debug, Clone)]
pub(crate) struct SpannerEnd {
    pub kind: SpannerKind,
    pub starts: bool,
    pub stops: bool,
    /// What this end pairs with. A tie joins two ends that are the same note;
    /// a slur joins the two the source gave the same number.
    pub key: EndKey,
    /// Set only where the source asked for a side. Read from the end that
    /// opens the curve, because a source may put a placement on the closing
    /// mark that it did not put on the opening one.
    pub placement: Option<Placement>,
    /// A slur drawn in dashes. Read, as the side is, from the opening end.
    pub dashed: bool,
    pub at: Place,
    /// Where in its bar the source's cursor stood at this end, in whole notes.
    /// Ties are paired in the order they sound, which `at` alone does not
    /// give.
    pub onset: Beats,
}

/// What tells one open curve from another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EndKey {
    /// A tie: two ends are the same tie when they are the same note. A drum
    /// ties to the same drum on the same line, as a pitch ties to itself.
    Note(NotePlacement),
    /// A slur, and the number the source gave it. Sources that never overlap
    /// slurs write 1 throughout.
    Number(u8),
    /// A trill's wavy line, and the `<wavy-line>` `number` the source gave
    /// it. Kept apart from `Number`, so a wavy line and a slur sharing a
    /// number never pair with each other.
    Trill(u8),
    /// A glissando or slide, and the `number` the source gave it. Kept apart
    /// from `Number` for the same reason, which matters most here: a note can
    /// open a slur and a glissando together, both numbered 1.
    Glissando(u8),
}

/// An octave line, paired while its part is read: its `<octave-shift>`s are
/// matched by the moments they stand at, not by their order in the file.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OctaveLine {
    /// See `SpannerKind::OctaveLine`.
    pub octaves: i8,
    pub from: Place,
    pub to: Place,
}

/// What one part's reading leaves to be made into spanners.
#[derive(Debug, Clone, Default)]
pub(crate) struct Curves {
    pub ends: Vec<SpannerEnd>,
    pub octave_lines: Vec<OctaveLine>,
}

/// Where an end sits inside a part.
///
/// Ordered measure first, then staff, then voice, then position within the
/// voice: the order spanners are listed in, and, for all but ties, close enough
/// to the order the music is played in for "the next stop after this start" to
/// mean what a reader would expect. Such a curve running backwards within one
/// measure across two staves is not paired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Place {
    pub measure: usize,
    pub staff: usize,
    /// The model voice the event sits in — what `identify` keys on to find
    /// its id. Not necessarily the `<voice>` the source wrote: a crossed
    /// chord head that had to take a free voice of the other staff is
    /// recorded here under that free voice. Pairing compares this field
    /// anyway, since it is all a curve's end carries; where it differs from
    /// the source voice, pairing falls back to the most recent start.
    pub voice: u8,
    pub event: usize,
    /// Which ornament of the event, where the end sits on a grace note.
    pub grace: Option<usize>,
    /// Which note of the chord, or of the grace. `None` for a slur, which
    /// hangs on the chord as a whole.
    pub note: Option<usize>,
}

/// Turns each part's recorded curves into the spanners they describe.
///
/// Called after `Score::assign_ids`, because an end can only name what it
/// connects once that thing has an id.
pub(crate) fn gather(score: &mut Score, curves: Vec<Curves>) {
    for (part, mut curves) in score.parts.iter_mut().zip(curves) {
        // Ties by time, a grace ahead of the note it leads to: voices and
        // staves are written one after another, and a tie can run from either
        // to the other. The other curves keep the order of their places, since
        // an end left without a partner (a slur on a grace note is not read)
        // would otherwise take a curve of another voice.
        curves.ends.sort_by_key(|end| {
            let time =
                (end.kind == SpannerKind::Tie).then_some((end.onset, end.at.grace.is_none()));
            (end.at.measure, time, end.at)
        });
        let places = identify(part);
        let ends = &curves.ends;
        let mut paired = pair(ends);
        paired.extend(pair_strays(part, ends, &paired));
        let mut joined: Vec<(SpannerKind, Place, Place, Option<Placement>, bool)> = paired
            .into_iter()
            .map(|(from, to, placement)| {
                let start = &ends[from];
                (start.kind, start.at, ends[to].at, placement, start.dashed)
            })
            .collect();
        joined.extend(curves.octave_lines.iter().map(|line| {
            let kind = SpannerKind::OctaveLine {
                octaves: line.octaves,
            };
            (kind, line.from, line.to, None, false)
        }));
        // Spanners stand in the order their closing ends do.
        joined.sort_by_key(|&(_, _, to, ..)| to);
        part.spanners = joined
            .into_iter()
            .filter_map(|(kind, from, to, placement, dashed)| {
                Some(Spanner {
                    id: Id::UNASSIGNED,
                    kind,
                    from: *places.get(&from)?,
                    to: *places.get(&to)?,
                    placement,
                    dashed,
                })
            })
            .collect();
    }
    // The spanners themselves are still waiting for ids of their own.
    score.assign_ids();
}

/// Joins each opening end to the end that closes what it opened.
///
/// Open ends are stacked per key. A closing end prefers the most recent start
/// in its own voice, so two voices that share one slur number (exporters
/// mostly do not bother giving each voice its own) pair within themselves
/// rather than crossing; failing that, the most recent start in its own voice
/// on another staff, which is what keeps a tie or slur that crosses from one
/// piano staff to the other paired; failing either, the most recent start
/// however placed, which is what a source writing `1` throughout and meaning
/// nested curves one inside the other relies on.
fn pair(ends: &[SpannerEnd]) -> Vec<(usize, usize, Option<Placement>)> {
    // Keys are looked up by position in a list rather than hashed, because a
    // tie's key and a slur's share one space and there are never many curves
    // open at one time.
    let mut keys: Vec<&EndKey> = Vec::new();
    let mut open: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut joined = Vec::new();

    for (index, end) in ends.iter().enumerate() {
        let key = match keys.iter().position(|known| **known == end.key) {
            Some(key) => key,
            None => {
                keys.push(&end.key);
                keys.len() - 1
            }
        };
        // A note in the middle of a tie chain closes one curve and opens the
        // next, so the closing is done first.
        if end.stops {
            let stack = open.entry(key).or_default();
            if let Some(position) = closing_start(stack, ends, end) {
                let start = stack.remove(position);
                // The side on an end that opens a curve too is that curve's.
                let closing = end.placement.filter(|_| !end.starts);
                joined.push((start, index, ends[start].placement.or(closing)));
            }
        }
        if end.starts {
            open.entry(key).or_default().push(index);
        }
    }
    joined
}

/// Joins the tie ends that found no note of their own pitch: those a chord
/// opens to those the very next note or chord of its voice closes. A file
/// that ties F sharp to G flat means one sound under two names, and one that
/// ties F sharp to G is wrong; either way the curve it asks for is better shown,
/// and checked, than gone without a word.
///
/// Notes of one sound are joined first, then the rest from the lowest up where
/// as many are left on either side.
fn pair_strays(
    part: &Part,
    ends: &[SpannerEnd],
    paired: &[(usize, usize, Option<Placement>)],
) -> Vec<(usize, usize, Option<Placement>)> {
    let opened: HashSet<usize> = paired.iter().map(|&(from, ..)| from).collect();
    let closed: HashSet<usize> = paired.iter().map(|&(_, to, _)| to).collect();
    // By the chord each stands on. A grace note's end is left alone, and a
    // drum is not the same one under another name.
    let mut starts: BTreeMap<Place, Vec<(i32, usize)>> = BTreeMap::new();
    let mut stops: BTreeMap<Place, Vec<(i32, usize)>> = BTreeMap::new();
    for (index, end) in ends.iter().enumerate() {
        let EndKey::Note(NotePlacement::Pitched(pitch)) = end.key else {
            continue;
        };
        if end.at.grace.is_some() {
            continue;
        }
        let sound = pitch.quarters();
        let chord = Place {
            note: None,
            ..end.at
        };
        if end.starts && !opened.contains(&index) {
            starts.entry(chord).or_default().push((sound, index));
        }
        if end.stops && !closed.contains(&index) {
            stops.entry(chord).or_default().push((sound, index));
        }
    }

    let mut joined = Vec::new();
    let mut join = |from: usize, to: usize| {
        // The side is taken as `pair` takes it.
        let closing = ends[to].placement.filter(|_| !ends[to].starts);
        joined.push((from, to, ends[from].placement.or(closing)));
    };
    for (chord, mut from) in starts {
        let Some(mut to) =
            following(&part.staves[chord.staff], chord).and_then(|next| stops.remove(&next))
        else {
            continue;
        };
        from.sort_unstable();
        to.sort_unstable();
        from.retain(|&(sound, start)| {
            let same = to.iter().position(|&(other, _)| other == sound);
            if let Some(same) = same {
                join(start, to.remove(same).1);
            }
            same.is_none()
        });
        if from.len() == to.len() {
            from.iter()
                .zip(&to)
                .for_each(|(&(_, start), &(_, stop))| join(start, stop));
        }
    }
    joined
}

/// The chord that follows the one at `at` in its voice with nothing between: no
/// rest, grace note, repeat sign or ending.
fn following(staff: &Staff, at: Place) -> Option<Place> {
    let voice = |measure: usize| {
        let voices = &staff.measures.get(measure)?.voices;
        voices.iter().find(|voice| voice.number == at.voice)
    };
    let (measure, event) = if at.event + 1 < voice(at.measure)?.events.len() {
        (at.measure, at.event + 1)
    } else {
        let here = &staff.measures[at.measure];
        let next = staff.measures.get(at.measure + 1)?;
        // Across these, the bar next on the page need not be next in time.
        if here.ending_stop.is_some()
            || here.right_barline == Barline::RepeatEnd
            || next.ending_start.is_some()
            || next.left_barline == Some(Barline::RepeatStart)
        {
            return None;
        }
        (at.measure + 1, 0)
    };
    match voice(measure)?.events.get(event)? {
        Event::Chord(chord) if chord.graces.is_empty() => Some(Place {
            measure,
            event,
            ..at
        }),
        _ => None,
    }
}

/// Which open start on `stack` the closing end `end` pairs with: the most
/// recent one that shares its staff and voice; failing that, the most recent
/// one that shares just its voice, on any staff; failing that, the most
/// recent one regardless, as if the file used one voice throughout.
fn closing_start(stack: &[usize], ends: &[SpannerEnd], end: &SpannerEnd) -> Option<usize> {
    // A tie cannot join two heads of the chord it stands on, which a chord
    // holding one pitch twice would otherwise have it do.
    let chord = |at: Place| Place { note: None, ..at };
    let elsewhere =
        |start: usize| end.kind != SpannerKind::Tie || chord(ends[start].at) != chord(end.at);
    stack
        .iter()
        .rposition(|&start| {
            elsewhere(start)
                && ends[start].at.staff == end.at.staff
                && ends[start].at.voice == end.at.voice
        })
        .or_else(|| {
            stack
                .iter()
                .rposition(|&start| elsewhere(start) && ends[start].at.voice == end.at.voice)
        })
        .or_else(|| stack.iter().rposition(|&start| elsewhere(start)))
}

/// The id of whatever sits at each place a curve could end on.
fn identify(part: &Part) -> HashMap<Place, Id> {
    let mut places = HashMap::new();
    for (staff_index, staff) in part.staves.iter().enumerate() {
        for (measure_index, measure) in staff.measures.iter().enumerate() {
            for voice in &measure.voices {
                for (event_index, event) in voice.events.iter().enumerate() {
                    let Event::Chord(chord) = event else { continue };
                    let at = |grace, note| Place {
                        measure: measure_index,
                        staff: staff_index,
                        voice: voice.number,
                        event: event_index,
                        grace,
                        note,
                    };
                    places.insert(at(None, None), chord.id);
                    for (index, note) in chord.notes.iter().enumerate() {
                        places.insert(at(None, Some(index)), note.id);
                    }
                    for (grace_index, grace) in chord.graces.iter().enumerate() {
                        for (index, note) in grace.notes.iter().enumerate() {
                            places.insert(at(Some(grace_index), Some(index)), note.id);
                        }
                    }
                }
            }
        }
    }
    places
}
