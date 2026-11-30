//! Entering an event in insert mode: it goes in at the onset and the later
//! events of the voice move later by its length, while the rests after it
//! take up the push.
//!
//! The plan is one stretch of the voice, from where the rest holding the onset
//! starts to where the push has been absorbed, written again as the rests
//! before the onset, the entered event, whatever the push moved, and what is
//! left of the rest that absorbed the last of it. The stretch runs on into
//! the following bars of the staff when the rests of the first one are not
//! enough, the voice followed by its number and each bar read under its own
//! metre. Events are moved by being removed and inserted again with their
//! ids, which is what keeps their curves, and what lets an undo put back the
//! same things. What would cross a barline is written as one piece in each
//! bar, tied where it is a chord. Where the staff ends before the push is
//! absorbed, bars are appended to every staff of the score.

use super::{
    Entry, Landing, Mint, Session, filled_value, is_plain_rest, is_spacer, is_tuplet_member,
    rehomed, silence_rest,
};
use otofu_engrave::place::Spot;
use otofu_model::{
    Barline, Beats, Command, Direction, Duration, Event, Id, Measure, NoteValue, Rest, Spanner,
    SpannerKind, TimeSignature, Voice, VoiceRef,
};
use std::collections::{BTreeMap, BTreeSet};

/// Whether the push may use an event up: a rest that is only time. A rest
/// carrying a fermata or a clef change says something at that moment, so it is
/// moved rather than absorbed.
fn is_absorbable(event: &Event) -> bool {
    is_plain_rest(event) && event.fermata().is_none() && event.clef_change().is_none()
}

/// How a chord is written over `length` from `position` in a bar: one value
/// where it fills the bar and has one, and otherwise the rest spelling of the
/// stretch, which keeps every piece on the beat grid. `None` where that takes a
/// length no written value expresses, since a note cannot be written as one.
fn chord_spelling(position: Beats, length: Beats, time: &TimeSignature) -> Option<Vec<Duration>> {
    if position == Beats::default()
        && length == time.measure_length()
        && let Some(value) = filled_value(length, time)
    {
        return Some(vec![value]);
    }
    let mut spelled = time.rests(position, length);
    if spelled == [Duration::Measure] {
        // A bar of no single value: the longest value that fits, then the
        // rest of it from where that ends.
        let value = NoteValue::ALL
            .into_iter()
            .find(|value| value.whole_notes() <= length)?;
        let first = value.whole_notes();
        spelled = std::iter::once(Duration::new(value))
            .chain(time.rests(first, length - first))
            .collect();
    }
    spelled
        .iter()
        .all(|duration| !matches!(duration, Duration::Exact(_)))
        .then_some(spelled)
}

/// Writes `held` as one event for each of `spelled` (a bar, a position in it
/// and a duration), in order. The first keeps what it had, ids included, and
/// the fermata goes to the last. The others are new events: a chord's notes
/// keep their placement and head but not the accidental, and nothing tied to
/// the attack is repeated.
fn pieces(
    held: &Event,
    spelled: Vec<(usize, Beats, Duration)>,
    mint: &mut Mint<impl Iterator<Item = Id>>,
) -> Vec<(usize, Beats, Event)> {
    let last = spelled.len() - 1;
    let fermata = held.fermata();
    spelled
        .into_iter()
        .enumerate()
        .map(|(index, (bar, position, duration))| {
            let mut piece = held.clone();
            match &mut piece {
                Event::Chord(chord) => chord.duration = duration,
                Event::Rest(rest) => rest.duration = duration,
            }
            *piece.fermata_mut() = if index == last { fermata } else { None };
            if index > 0 {
                match &mut piece {
                    Event::Chord(chord) => {
                        chord.id = Id::UNASSIGNED;
                        for note in &mut chord.notes {
                            note.id = Id::UNASSIGNED;
                            note.accidental = None;
                            note.accidental_parentheses = false;
                            note.fingering = None;
                        }
                        chord.beams.clear();
                        chord.articulations.clear();
                        chord.lyrics.clear();
                        chord.graces.clear();
                        chord.arpeggio = None;
                        chord.ornament = None;
                    }
                    Event::Rest(rest) => rest.id = Id::UNASSIGNED,
                }
                piece.directions_mut().clear();
                *piece.clef_change_mut() = None;
                mint.adopt(&mut piece);
            }
            (bar, position, piece)
        })
        .collect()
}

/// One bar of the voice that a push runs through.
struct Stretch<'a> {
    measure: Id,
    events: &'a [Event],
    /// The start of each event, from the start of the bar.
    onsets: Vec<Beats>,
    time: TimeSignature,
    /// How long the events run; the silence after it up to `capacity` is
    /// unwritten.
    filled: Beats,
    /// What the bar holds: its metre, or the length it is written at where
    /// that is more.
    capacity: Beats,
    /// The events from `first` up to `end` are the ones the push takes out.
    first: usize,
    end: usize,
    /// Each absorbed rest's directions, with where the rest stood in the bar.
    spent: Vec<(Beats, Vec<Direction>)>,
}

impl Session {
    /// The existing bar `index` of a staff as the voice `number` has it, which
    /// is silence where the bar lacks the voice. `previous` is the metre of the
    /// bar before, which holds where this one states none. `None` where the
    /// bar has no metre to fill.
    fn stretch(
        &self,
        part: usize,
        staff: usize,
        index: usize,
        number: u8,
        previous: &TimeSignature,
    ) -> Option<Stretch<'_>> {
        let measure = self
            .score
            .parts
            .get(part)?
            .staves
            .get(staff)?
            .measures
            .get(index)?;
        let time = measure
            .attributes
            .time
            .clone()
            .unwrap_or_else(|| previous.clone());
        if matches!(time, TimeSignature::Free) {
            return None;
        }
        let events = measure
            .voices
            .iter()
            .find(|voice| voice.number == number)
            .map_or(&[][..], |voice| &voice.events);
        let mut onsets = Vec::with_capacity(events.len());
        let mut filled = Beats::default();
        for event in events {
            onsets.push(filled);
            filled += event.whole_notes(&time);
        }
        Some(Stretch {
            measure: measure.id,
            events,
            onsets,
            capacity: time.measure_length().max(filled),
            time,
            filled,
            first: 0,
            end: events.len(),
            spent: Vec::new(),
        })
    }

    /// What putting `event` in at the landing takes in insert mode, as one
    /// batch; see [`Session::entry`].
    ///
    /// `event` carries the ids its notes are entered under, and `mint` names
    /// the rest of what the batch inserts: once any id is named ahead of
    /// time, every new thing in the batch has to be, or the ones left for
    /// apply time are minted the same numbers.
    ///
    /// What crosses a barline is split into tied pieces, which is what
    /// `Entry::entered` names for the entered event, piece by piece. A push
    /// that outlasts the staff appends bars to every staff of the score, which
    /// needs the staves to be of one length and none to end on a closing clef.
    /// Every bar the push runs through has to have a metre and no tuplet or
    /// tremolo pair. A chord that cannot be spelled in written values where it
    /// is cut is refused too. Anything else answers `None`.
    pub(super) fn insertion(
        &self,
        spot: Spot,
        landing: &Landing,
        event: Event,
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Option<Entry> {
        let onset = landing.onset;
        let zero = Beats::from_integer(0);
        let number = landing.at.number;

        // A free bar has no length to fill, so there is nothing to absorb a
        // push into.
        if matches!(landing.time, TimeSignature::Free) {
            return None;
        }
        let length = event.whole_notes(&landing.time);

        // Where the rewritten stretch starts: at the rest the onset is in,
        // or at the onset itself on a note.
        let (first, from) = landing.rest.unwrap_or((landing.first, onset));

        // Walk forward from the onset, bar by bar. A rest absorbs what it
        // can, and so does the silence at the end of a short bar; anything
        // else is carried along behind the entered event.
        let mut absorbed = zero;
        // What is carried, with its length where it stood.
        let mut moved: Vec<(Event, Beats)> = Vec::new();
        let mut bars: Vec<Stretch> = Vec::new();
        let existing = self
            .score
            .parts
            .get(spot.part)?
            .staves
            .get(spot.staff)?
            .measures
            .len();
        // Where the last rest absorbing the push ends, in the last bar, and
        // whether that rest was a spacer.
        let (until, spacer_left) = 'walk: loop {
            let index = spot.measure + bars.len();
            let mut bar = if bars.is_empty() {
                Stretch {
                    measure: landing.at.measure,
                    events: landing.events,
                    onsets: landing.onsets.clone(),
                    time: landing.time.clone(),
                    filled: landing.filled,
                    capacity: landing.time.measure_length().max(landing.filled),
                    first,
                    end: landing.events.len(),
                    spent: Vec::new(),
                }
            } else if index >= existing {
                // Past the last bar: a new one, which is silence for the
                // whole of its metre. It is named here, since the commands
                // that fill it refer to it.
                let time = bars[bars.len() - 1].time.clone();
                Stretch {
                    measure: mint.id(),
                    events: &[],
                    onsets: Vec::new(),
                    capacity: time.measure_length(),
                    time,
                    filled: zero,
                    first: 0,
                    end: 0,
                    spent: Vec::new(),
                }
            } else {
                self.stretch(
                    spot.part,
                    spot.staff,
                    index,
                    number,
                    &bars[bars.len() - 1].time,
                )?
            };
            for at in bar.first..bar.events.len() {
                let held = &bar.events[at];
                if is_tuplet_member(held) {
                    return None;
                }
                // A rest holding the onset is cut there: what follows the
                // onset is a bare rest, and what precedes it stays as it was.
                let cut = bars.is_empty()
                    && at == first
                    && landing.rest.is_some()
                    && onset > bar.onsets[at];
                if !cut && !is_absorbable(held) {
                    moved.push((held.clone(), held.whole_notes(&bar.time)));
                    continue;
                }
                let start = if cut { onset } else { bar.onsets[at] };
                let span = bar.onsets[at] + held.whole_notes(&bar.time) - start;
                let directions = if cut {
                    Vec::new()
                } else {
                    held.directions().to_vec()
                };
                bar.spent.push((start, directions));
                if absorbed + span >= length {
                    bar.end = at + 1;
                    let left = (start + span, is_spacer(held));
                    bars.push(bar);
                    break 'walk left;
                }
                absorbed += span;
            }

            // The silence nobody wrote down, at the end of the bar.
            let start = if bars.is_empty() {
                bar.filled.max(onset)
            } else {
                bar.filled
            };
            if start < bar.capacity {
                let span = bar.capacity - start;
                if absorbed + span >= length {
                    let left = (bar.capacity, false);
                    bars.push(bar);
                    break 'walk left;
                }
                absorbed += span;
            }
            bars.push(bar);
        };

        // The bars the push ran past the end of the staff into. Every staff
        // gets them, so they have to line up, and a clef closing the last bar
        // has no command to move it into the new one.
        let appended = bars.len().saturating_sub(existing - spot.measure);
        if appended > 0
            && self
                .score
                .parts
                .iter()
                .flat_map(|part| &part.staves)
                .any(|staff| {
                    staff.measures.len() != existing
                        || staff
                            .measures
                            .last()
                            .is_some_and(|last| last.closing_clef.is_some())
                })
        {
            return None;
        }

        // The stretch, as it is written afterwards, each with how long it
        // runs.
        let time = &landing.time;
        let mut standing: Vec<(Event, Beats)> = Vec::new();
        if onset > from {
            let mut durations = time.rests(from, onset - from).into_iter();
            let mut spacer = false;
            if let Some(cut) = landing.events.get(first) {
                // The rest that was cut keeps everything it carried.
                let mut kept = cut.clone();
                spacer = is_spacer(cut);
                if let (Event::Rest(rest), Some(duration)) = (&mut kept, durations.next()) {
                    rest.duration = duration;
                }
                standing.push((kept, zero));
            }
            standing.extend(
                durations.map(|duration| (Event::Rest(silence_rest(spacer, duration)), zero)),
            );
            for (held, span) in &mut standing {
                *span = held.whole_notes(time);
            }
        }
        let entered_at = standing.len();
        standing.push((event, length));
        // Explicit beaming does not survive a rhythmic shift.
        for (held, _) in &mut moved {
            if let Event::Chord(chord) = held {
                chord.beams.clear();
            }
        }
        standing.extend(moved);
        for (held, _) in &mut standing {
            mint.adopt(held);
        }

        // Lay the stretch out from where it starts, each bar filled to what
        // it holds. What does not end where its bar does is written as a
        // piece in each bar it runs through.
        let last = bars.len() - 1;
        let mut laid: Vec<Vec<(Beats, Event)>> = bars.iter().map(|_| Vec::new()).collect();
        let mut entered: Vec<Id> = Vec::new();
        // Where each note and chord that was split ends up, for the curves
        // that have to leave from the last piece, and the notes that the
        // pieces of a chord are tied across.
        let mut last_piece: BTreeMap<Id, Id> = BTreeMap::new();
        let mut ties: Vec<(Id, Id)> = Vec::new();
        let (mut at, mut position) = (0, from);
        for (index, (held, span)) in standing.into_iter().enumerate() {
            let mut shares: Vec<(usize, Beats, Beats)> = Vec::new();
            let mut left = span;
            loop {
                let room = bars[at].capacity - position;
                if room <= zero && left > zero {
                    return None;
                }
                let share = left.min(room);
                shares.push((at, position, share));
                left -= share;
                position += share;
                if position == bars[at].capacity && at < last {
                    at += 1;
                    position = zero;
                }
                if left <= zero {
                    break;
                }
            }

            // `Measure` is the length of the bar that holds it, so a moved
            // one is spelled for where it lands. Anything else keeps its
            // duration unless it is cut at a barline.
            let measure_rest =
                matches!(&held, Event::Rest(rest) if rest.duration == Duration::Measure);
            let written = if shares.len() > 1 || measure_rest {
                // The ratio and the bracket cannot be cut across bars.
                if is_tuplet_member(&held) {
                    return None;
                }
                let mut spelled = Vec::new();
                for &(bar, start, share) in &shares {
                    let time = &bars[bar].time;
                    let durations = match &held {
                        Event::Rest(_) => time.rests(start, share),
                        Event::Chord(_) => chord_spelling(start, share, time)?,
                    };
                    let mut start = start;
                    for duration in durations {
                        spelled.push((bar, start, duration));
                        start += duration.whole_notes(time);
                    }
                }
                let written = pieces(&held, spelled, mint);
                if let (Event::Chord(first), Some((_, _, Event::Chord(final_piece)))) =
                    (&held, written.last())
                {
                    last_piece.insert(first.id, final_piece.id);
                    for (note, ending) in first.notes.iter().zip(&final_piece.notes) {
                        last_piece.insert(note.id, ending.id);
                    }
                    for pair in written.windows(2) {
                        if let [(_, _, Event::Chord(before)), (_, _, Event::Chord(after))] = pair {
                            ties.extend(
                                before
                                    .notes
                                    .iter()
                                    .zip(&after.notes)
                                    .map(|(source, target)| (source.id, target.id)),
                            );
                        }
                    }
                }
                written
            } else {
                vec![(shares[0].0, shares[0].1, held)]
            };
            for (bar, start, piece) in written {
                if index == entered_at {
                    entered.extend(match &piece {
                        Event::Chord(chord) => chord.notes.iter().map(|note| note.id).collect(),
                        Event::Rest(rest) => vec![rest.id],
                    });
                }
                laid[bar].push((start, piece));
            }
        }

        // What is left of the rest that absorbed the last of the push is
        // whatever the other content leaves of the last bar's stretch, so the
        // bars come out exactly as long as what they held.
        if at != last || position > until {
            return None;
        }
        let time_last = &bars[last].time;
        for duration in time_last.rests(position, until - position) {
            let mut rest = Event::Rest(silence_rest(spacer_left, duration));
            mint.adopt(&mut rest);
            let span = rest.whole_notes(time_last);
            laid[last].push((position, rest));
            position += span;
        }

        // A direction keeps the bar position it was written at, on whatever
        // now stands there. They go in back to front so that those of
        // earlier rests end up first.
        for (bar, laid) in bars.iter().zip(&mut laid) {
            for (was, directions) in bar.spent.iter().rev() {
                if directions.is_empty() {
                    continue;
                }
                let target = laid.iter().rposition(|(start, _)| start <= was)?;
                let mut merged = rehomed(directions.clone(), *was, laid[target].0);
                merged.extend(laid[target].1.directions().to_vec());
                *laid[target].1.directions_mut() = merged;
            }
        }

        // What goes into the appended bars is inserted with them, in one piece
        // for each bar.
        let added = laid.split_off(bars.len() - appended);

        // A curve with an end on an event that is taken out has to go before
        // it, and comes back after the event is in again. A tie into the
        // event at the onset from outside it would now jump over the entered
        // one, so that one does not come back.
        let removed: BTreeSet<Id> = bars
            .iter()
            .flat_map(|bar| &bar.events[bar.first..bar.end])
            .flat_map(Event::ids)
            .collect();
        let at_onset: BTreeSet<Id> = match landing.rest {
            Some(_) => BTreeSet::new(),
            None => landing.events[first].ids().into_iter().collect(),
        };
        let curves: Vec<Spanner> = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| removed.contains(&spanner.from) || removed.contains(&spanner.to))
            .copied()
            .collect();

        let mut commands: Vec<Command> = curves
            .iter()
            .map(|spanner| Command::RemoveSpanner { id: spanner.id })
            .collect();
        commands.extend(bars.iter().flat_map(|bar| {
            bar.events[..bar.first]
                .iter()
                .chain(&bar.events[bar.end..])
                .filter_map(|held| match held {
                    Event::Chord(chord) if !chord.beams.is_empty() => Some(Command::SetBeams {
                        chord: chord.id,
                        beams: Vec::new(),
                    }),
                    _ => None,
                })
        }));
        commands.extend(
            bars.iter()
                .flat_map(|bar| &bar.events[bar.first..bar.end])
                .map(|held| Command::RemoveEvent { id: held.id() }),
        );
        // The model puts a bar at one index of every staff, so each appended
        // bar is a command of its own. Each is built in full, since it names
        // what it holds, and the new barline is one the old last bar gives up.
        let mut barlines: Vec<Command> = Vec::new();
        for (step, (bar, content)) in bars[bars.len() - appended..].iter().zip(added).enumerate() {
            let mut content: Vec<Event> = content.into_iter().map(|(_, held)| held).collect();
            let mut measures: Vec<Vec<Measure>> = Vec::new();
            for (part_index, part) in self.score.parts.iter().enumerate() {
                let mut staves = Vec::new();
                for (staff_index, staff) in part.staves.iter().enumerate() {
                    let last = &staff.measures[existing - 1];
                    let edited = (part_index, staff_index) == (spot.part, spot.staff);
                    let mut measure = Measure::new(last.number + step as u32 + 1);
                    measure.id = if edited { bar.measure } else { mint.id() };
                    if step + 1 == appended && last.right_barline == Barline::Final {
                        measure.right_barline = Barline::Final;
                        barlines.push(Command::SetRightBarline {
                            measure: last.id,
                            barline: Barline::Regular,
                        });
                    }
                    // The voice that was entered into holds what was laid out;
                    // voice 1 is otherwise the whole bar's rest.
                    if !edited || number != 1 {
                        let mut whole = Event::Rest(Rest::new(Duration::Measure));
                        mint.adopt(&mut whole);
                        measure.voices.push(Voice {
                            number: 1,
                            events: vec![whole],
                        });
                    }
                    if edited {
                        measure.voices.push(Voice {
                            number,
                            events: std::mem::take(&mut content),
                        });
                    }
                    staves.push(measure);
                }
                measures.push(staves);
            }
            commands.push(Command::InsertMeasure {
                at: existing + step,
                measures,
            });
        }
        // They share one `after` in a bar and so go in backwards, each
        // landing in front of the one before it. In the bars after the first
        // the stretch starts at the front.
        for (bar, laid) in bars.iter().zip(laid) {
            let anchor = bar.first.checked_sub(1).map(|index| bar.events[index].id());
            commands.extend(
                laid.into_iter()
                    .rev()
                    .map(|(_, held)| Command::InsertEvent {
                        voice: VoiceRef {
                            measure: bar.measure,
                            number,
                        },
                        after: anchor,
                        event: held,
                    }),
            );
        }
        commands.extend(barlines);
        // A curve leaving a chord that was split leaves from its last piece,
        // and a line over chords ends there too. One entering it, or a slur,
        // stays on the first.
        commands.extend(
            curves
                .into_iter()
                .filter(|spanner| {
                    spanner.kind != SpannerKind::Tie
                        || !at_onset.contains(&spanner.to)
                        || at_onset.contains(&spanner.from)
                })
                .map(|mut spanner| {
                    match spanner.kind {
                        SpannerKind::Tie | SpannerKind::Glissando { .. } => {
                            spanner.from = *last_piece.get(&spanner.from).unwrap_or(&spanner.from);
                        }
                        SpannerKind::OctaveLine { .. } | SpannerKind::TrillLine => {
                            spanner.to = *last_piece.get(&spanner.to).unwrap_or(&spanner.to);
                        }
                        SpannerKind::Slur => {}
                    }
                    Command::AddSpanner { spanner }
                }),
        );
        commands.extend(ties.into_iter().map(|(from, to)| Command::AddSpanner {
            spanner: Spanner {
                id: mint.id(),
                ..Spanner::new(SpannerKind::Tie, from, to)
            },
        }));
        Some(Entry {
            onset,
            commands,
            entered,
        })
    }
}
