//! Joining the ends of curves into spanners after import.
//!
//! MusicXML writes a tie or a slur as a mark at each of its ends and links the
//! two by nothing at all, so the pairing has to be worked out here. It cannot
//! be done while reading: a `Spanner` names its ends by `Id`, and nothing
//! carries one until the score adopts it. Ends are therefore recorded as where
//! they sit, and turned into spanners once the ids exist.
//!
//! Pairing is scoped to the part rather than to a staff, which is what lets a
//! tie leave one hand of a keyboard part and land on the other. An end whose
//! partner never arrives produces no spanner at all: a source may write one
//! that closes nothing, and a grace note folded into the chord it ornaments can
//! take the slur that reached it out of the score.

use std::collections::BTreeMap;
use std::collections::HashMap;

use otofu_model::{Event, Id, NotePlacement, Part, Placement, Score, Spanner, SpannerKind};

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
    pub at: Place,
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
}

/// Where an end sits inside a part.
///
/// Ordered measure first, then staff, then voice, then position within the
/// voice — close enough to the order the music is played in for "the next stop
/// after this start" to mean what a reader would expect. A curve running
/// backwards within one measure across two staves is not paired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Place {
    pub measure: usize,
    pub staff: usize,
    pub voice: u8,
    pub event: usize,
    /// Which ornament of the event, where the end sits on a grace note.
    pub grace: Option<usize>,
    /// Which note of the chord, or of the grace. `None` for a slur, which
    /// hangs on the chord as a whole.
    pub note: Option<usize>,
}

/// Turns each part's recorded ends into the spanners they describe.
///
/// Called after `Score::assign_ids`, because an end can only name what it
/// connects once that thing has an id.
pub(crate) fn gather(score: &mut Score, ends: Vec<Vec<SpannerEnd>>) {
    for (part, mut part_ends) in score.parts.iter_mut().zip(ends) {
        part_ends.sort_by_key(|end| end.at);
        let places = identify(part);
        part.spanners = pair(&part_ends)
            .into_iter()
            .filter_map(|(from, to, placement)| {
                Some(Spanner {
                    id: Id::UNASSIGNED,
                    kind: part_ends[from].kind,
                    from: *places.get(&part_ends[from].at)?,
                    to: *places.get(&part_ends[to].at)?,
                    placement,
                })
            })
            .collect();
    }
    // The spanners themselves are still waiting for ids of their own.
    score.assign_ids();
}

/// Joins each opening end to the end that closes what it opened.
///
/// Open ends are stacked per key so that nested curves close innermost first,
/// which is what a source writing `1` throughout means by two slurs one inside
/// the other.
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
        if end.stops
            && let Some(start) = open.entry(key).or_default().pop()
        {
            joined.push((start, index, ends[start].placement.or(end.placement)));
        }
        if end.starts {
            open.entry(key).or_default().push(index);
        }
    }
    joined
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
