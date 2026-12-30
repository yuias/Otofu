//! Commands on whole bars chosen by a [`BarRange`]: what to apply and what to
//! select once it has been.
//!
//! A measure index means the same bar in every staff of the score, so these
//! reach every staff whichever ones the range names; the range's staves only
//! say what to select afterwards.

use super::{BarAt, BarRange, Mint, Session};
use crate::lines::paired_pedals;
use otofu_model::{
    Accidental, Barline, Beats, Break, Command, Direction, DirectionKind, Duration, Event, Id,
    Instrument, InstrumentSwitch, Key, Measure, Part, PartLabel, Placement, QuarterForm, Rest,
    Score, SpannerKind, TimeSignature, Transpose, Voice,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// What a command on selected bars takes, and what to select once it is
/// applied.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BarEdit {
    pub commands: Vec<Command>,
    pub select: Option<BarRange>,
}

/// Why a command on bars did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BarRefusal {
    /// Every bar of the score would go.
    EveryBar,
    /// The staves do not all have the same number of measures.
    Uneven,
    /// The text is not a copy of bars made by this build's format version.
    NotBars,
    /// A copied bar is not as long as the bar it would go in.
    Metre,
    /// The range is not drawn any more.
    Gone,
    /// A second ending needs a first one that closes a repeat right before it.
    NoFirstEnding,
    /// An ending would get a number an earlier one of its group has, or the
    /// first of a group would be without 1.
    EndingNumbers,
    /// Something in the bar with this number cannot be cut at a new barline.
    Crosses { number: u32 },
    /// The music is in free time.
    FreeTime,
    /// The bar has notes, so it cannot be made shorter.
    HasNotes,
    /// Notes would come from a bar of drums to one that is not, or the
    /// reverse.
    Drums,
    /// The bars from the one with this number do not fit on one system.
    NoRoom { number: u32 },
}

impl Session {
    /// Adds as many empty bars as `range` holds, before it or after it, on
    /// every staff of the score.
    pub fn insert_bars(&self, range: &BarRange, after: bool) -> Result<BarEdit, BarRefusal> {
        let span = self.span(range).ok_or(BarRefusal::Gone)?;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;
        let count = span.len();
        let at = if after { span.end } else { span.start };
        let mut mint = Mint(self.score.unminted());
        let mut commands = self.blank_bars(at, count, &mut mint);

        let staves = || self.score.parts.iter().flat_map(|part| &part.staves);

        // The numbers count on from the bars before, until the source starts
        // counting again: what follows that is numbered by its own run.
        let numbers: Vec<u32> = staves().next().map_or_else(Vec::new, |staff| {
            staff.measures.iter().map(|bar| bar.number).collect()
        });
        let restarts_here = at > 0 && at < len && numbers[at] < numbers[at - 1];
        if at < len && !restarts_here {
            let stop = (at + 1..len)
                .find(|&bar| numbers[bar] < numbers[bar - 1])
                .unwrap_or(len);
            commands.push(Command::ShiftMeasureNumbers {
                from: at + count,
                to: stop + count,
                by: count as i32,
            });
        }

        // A declared rest the new bars land inside has to cover them too.
        for staff in staves() {
            for (first, bar) in staff.measures.iter().enumerate() {
                if let Some(bars) = bar.multiple_rest
                    && first < at
                    && at < first + bars as usize
                {
                    commands.push(Command::SetMultipleRest {
                        measure: bar.id,
                        count: Some(bars + count as u32),
                    });
                }
            }
        }

        // A tie cannot run over the new bars. Its second note no longer takes
        // its alteration from the first, so it prints it itself.
        let places = places(&self.score);
        for (tie, note, sign) in cut_ties(&self.score, &places, |from, to| {
            from.measure < at && at <= to.measure
        }) {
            commands.push(Command::RemoveSpanner { id: tie });
            if sign.is_some() {
                commands.push(Command::SetAccidental {
                    note,
                    accidental: sign,
                });
            }
        }

        let last = at + count - 1;
        let (from, to) = if range.from.measure <= range.to.measure {
            (at, last)
        } else {
            (last, at)
        };
        Ok(BarEdit {
            commands,
            select: Some(BarRange {
                from: BarAt {
                    measure: from,
                    ..range.from
                },
                to: BarAt {
                    measure: to,
                    ..range.to
                },
                stack: range.stack,
            }),
        })
    }

    /// Takes the bars `range` covers out of every staff of the score, leaving
    /// the bar after them reading and sounding as it did. Where the first bars
    /// go and another instrument then leads, it becomes the part's own, under
    /// the part's names. An octave or trill line that loses one end with them
    /// stays over the notes left, and no note moves on the page against its
    /// staff.
    pub fn remove_bars(&self, range: &BarRange) -> Result<BarEdit, BarRefusal> {
        let span = self.span(range).ok_or(BarRefusal::Gone)?;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;
        if span.start == 0 && span.end >= len {
            return Err(BarRefusal::EveryBar);
        }
        let (a, b) = (span.start, span.end);

        // A curve with an end in a removed bar has to go before the bar can.
        let separated = separate(&self.score, |_, _, measure| !span.contains(&measure));
        let mut commands = separated.into_commands();

        for (part, whole) in self.score.parts.iter().enumerate() {
            // The change of instrument the bar after the block has to state.
            let mut switch = None;
            if b < len {
                let playing = whole.switch_at(b);
                if a > 0 {
                    switch = playing
                        .filter(|_| plays(whole, playing) != plays(whole, whole.switch_at(a - 1)))
                        .cloned();
                } else if let Some(leading) = playing {
                    // The first bar states none: what plays there is the part's
                    // own.
                    if leading.transpose != whole.transpose {
                        commands.push(Command::SetTranspose {
                            part: whole.id,
                            transpose: leading.transpose,
                        });
                    }
                    if leading.instrument != whole.instrument {
                        commands.push(Command::SetPartLabel {
                            part: whole.id,
                            label: PartLabel {
                                instrument: leading.instrument,
                                ..PartLabel::of(whole)
                            },
                        });
                    }
                }
            }

            for (staff, held) in whole.staves.iter().enumerate() {
                // The bar that follows inherited its clef, key and metre from
                // the bars that go, and the first bar has nothing to inherit
                // from but the defaults.
                if let Some(next) = held.measures.get(b)
                    && let Some(after) = self.entering(part, staff, b)
                    && let Some(before) = self.entering(part, staff, a)
                {
                    let mut attributes = next.attributes.clone();
                    attributes.switch = switch.clone();
                    let moved = |differs: bool| a == 0 || differs;
                    if attributes.clef.is_none() && moved(after.clef != before.clef) {
                        attributes.clef = Some(after.clef);
                    }
                    if attributes.key.is_none() && moved(after.key != before.key) {
                        attributes.key = Some(after.key);
                    }
                    if attributes.time.is_none() && moved(after.time != before.time) {
                        attributes.time = Some(after.time);
                    }
                    // A run of drums that states an open key, which is not
                    // printed, goes on stating it at its head; and the pitched
                    // bar after such a run states its key, even the open one.
                    let drums = held.drum_bars();
                    let open = |bars: &[Measure]| {
                        bars.iter().any(|bar| {
                            let attributes = &bar.attributes;
                            attributes.key_hidden && attributes.key == Some(Key::C_MAJOR)
                        })
                    };
                    let comes_after = a > 0 && drums[a - 1];
                    if drums[b] && !comes_after {
                        let head = (0..b).rev().take_while(|&bar| drums[bar]).last();
                        if open(&held.measures[head.unwrap_or(b)..b]) {
                            attributes.key = Some(Key::C_MAJOR);
                            attributes.key_hidden = true;
                        }
                    } else if !drums[b] && comes_after && attributes.key.is_none() {
                        let head = (0..a).rev().take_while(|&bar| drums[bar]).last();
                        if whole.switches()
                            || head.is_some_and(|head| open(&held.measures[head..a]))
                        {
                            attributes.key = Some(
                                self.entering(part, staff, b)
                                    .map_or(Key::C_MAJOR, |force| force.key),
                            );
                        }
                    }
                    if attributes != next.attributes {
                        commands.push(Command::SetAttributes {
                            measure: next.id,
                            attributes,
                        });
                    }
                }

                let gone = &held.measures[a..b];
                let before = a.checked_sub(1).map(|bar| &held.measures[bar]);
                let next = held.measures.get(b);

                // A repeat or ending that loses only one of its two ends is
                // closed or opened on the bar beside the block, since removing
                // bars does not ask to take the sign off. A repeat closing with
                // nothing to open it goes back to the start, so it is carried
                // alike.
                let mut repeat_signs = gone.iter().flat_map(|bar| {
                    [
                        (bar.left_barline == Some(Barline::RepeatStart)).then_some((true, bar)),
                        (bar.right_barline == Barline::RepeatEnd).then_some((false, bar)),
                    ]
                    .into_iter()
                    .flatten()
                });
                let first_sign = repeat_signs.next();
                let last_sign = repeat_signs.last().or(first_sign);
                let mut closed = false;
                if let Some((false, bar)) = first_sign
                    && let Some(before) = before
                    && before.right_barline != Barline::RepeatEnd
                {
                    commands.push(Command::SetRightBarline {
                        measure: before.id,
                        barline: Barline::RepeatEnd,
                    });
                    commands.push(Command::SetRepeatTimes {
                        measure: before.id,
                        times: bar.repeat_times,
                    });
                    closed = true;
                }
                if let Some((true, _)) = last_sign
                    && let Some(next) = next
                    && next.left_barline != Some(Barline::RepeatStart)
                {
                    commands.push(Command::SetLeftBarline {
                        measure: next.id,
                        barline: Some(Barline::RepeatStart),
                    });
                }

                // An ending's start sits at a bar's left and its stop at the
                // right, so a bar reads start then stop.
                let mut ending_marks = gone.iter().flat_map(|bar| {
                    [
                        bar.ending_start.as_ref().map(|start| (Some(start), None)),
                        bar.ending_stop.map(|stop| (None, Some(stop))),
                    ]
                    .into_iter()
                    .flatten()
                });
                let first_mark = ending_marks.next();
                let last_mark = ending_marks.last().or(first_mark);
                if let Some((None, Some(stop))) = first_mark
                    && let Some(before) = before
                    && before.ending_stop.is_none()
                {
                    commands.push(Command::SetEnding {
                        measure: before.id,
                        start: before.ending_start.clone(),
                        stop: Some(stop),
                    });
                }
                if let Some((Some(start), None)) = last_mark
                    && let Some(next) = next
                    && next.ending_start.is_none()
                {
                    commands.push(Command::SetEnding {
                        measure: next.id,
                        start: Some(start.clone()),
                        stop: next.ending_stop,
                    });
                }

                if let Some(next) = next {
                    // The bar after takes the strongest break of the bars that
                    // go and its own, keeping a `Never` only where there is
                    // none. The first bar of the score holds neither.
                    let carried = |field: fn(&Measure) -> Option<Break>| {
                        before.and_then(|_| {
                            let bars = gone.iter().chain([next]);
                            bars.map(field).fold(None, stronger).or(field(next))
                        })
                    };
                    let system_break = carried(|bar| bar.system_break);
                    let part_break = carried(|bar| bar.part_break);
                    let staff_size = next
                        .staff_size
                        .or_else(|| gone.iter().rev().find_map(|bar| bar.staff_size));
                    if (system_break, part_break, staff_size)
                        != (next.system_break, next.part_break, next.staff_size)
                    {
                        commands.push(Command::SetMeasureLayout {
                            measure: next.id,
                            system_break,
                            part_break,
                            staff_size,
                        });
                    }
                }

                // A declared rest cut by the block loses the bars it covered,
                // and one begun inside it goes on from the bar after.
                for (start, bar) in held.measures.iter().enumerate() {
                    let Some(count) = bar.multiple_rest else {
                        continue;
                    };
                    let end = start + count as usize;
                    if start < a && end > a {
                        let lost = end.min(b) - a;
                        commands.push(Command::SetMultipleRest {
                            measure: bar.id,
                            count: Some(count - lost as u32),
                        });
                    } else if (a..b).contains(&start)
                        && end > b
                        && let Some(next) = next
                        && next.multiple_rest.is_none()
                    {
                        commands.push(Command::SetMultipleRest {
                            measure: next.id,
                            count: Some((end - b) as u32),
                        });
                    }
                }

                // The ending moves up to the bar that is last now, unless a
                // repeat closes there.
                if b == len
                    && held.measures[b - 1].right_barline == Barline::Final
                    && !closed
                    && matches!(
                        held.measures[a - 1].right_barline,
                        Barline::Regular | Barline::Double
                    )
                {
                    commands.push(Command::SetRightBarline {
                        measure: held.measures[a - 1].id,
                        barline: Barline::Final,
                    });
                }
            }
        }

        commands.extend((a..b).map(|_| Command::RemoveMeasure { at: a }));

        // The bars after count on from the last one before them, until the
        // source starts counting again.
        if b < len
            && let Some(first) = self.score.parts.iter().flat_map(|part| &part.staves).next()
        {
            let numbers: Vec<u32> = first.measures.iter().map(|bar| bar.number).collect();
            let by = i64::from(numbers[a].max(1)) - i64::from(numbers[b]);
            if by < 0
                && let Ok(by) = i32::try_from(by)
            {
                let stop = (b + 1..len)
                    .find(|&bar| numbers[bar] < numbers[bar - 1])
                    .unwrap_or(len);
                commands.push(Command::ShiftMeasureNumbers {
                    from: a,
                    to: stop - (b - a),
                    by,
                });
            }
        }

        Ok(BarEdit {
            commands: self.bars_with_lines(commands, &HashMap::new()),
            select: None,
        })
    }

    /// The measures `range` covers: from the first one drawn in it to the end
    /// of the last, a gathered rest counting as every bar it stands for.
    pub(super) fn span(&self, range: &BarRange) -> Option<Range<usize>> {
        if !self.drawn {
            // With every bar of every staff on the page by itself, the page
            // says of a range what the score does.
            let first = range.from.measure.min(range.to.measure);
            let last = range.from.measure.max(range.to.measure);
            let len = self
                .rows(range)
                .into_iter()
                .map(|(part, staff)| self.score.parts[part].staves[staff].measures.len())
                .max()?;
            let end = len.min(last + 1);
            return (first < end).then_some(first..end);
        }
        let covered = self.covered(range);
        let start = covered.iter().map(|bar| bar.span.start).min()?;
        let end = covered.iter().map(|bar| bar.span.end).max()?;
        Some(start..end)
    }

    /// `range` with its ends on the first and last measure it covers. An end
    /// on a gathered rest names its first bar only, which is all the range
    /// would keep once an edit breaks the rest up.
    pub fn bars_spanned(&self, range: &BarRange) -> Option<BarRange> {
        let span = self.span(range)?;
        let (mut from, mut to) = (range.from, range.to);
        if from.measure <= to.measure {
            (from.measure, to.measure) = (span.start, span.end - 1);
        } else {
            (from.measure, to.measure) = (span.end - 1, span.start);
        }
        Some(BarRange { from, to, ..*range })
    }

    /// How many measures every staff has, or `None` where they differ or there
    /// is no staff.
    pub(super) fn even_len(&self) -> Option<usize> {
        let mut lengths = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .map(|staff| staff.measures.len());
        let first = lengths.next()?;
        lengths.all(|len| len == first).then_some(first)
    }

    /// `count` empty bars put in at `at` on every staff, which read as the bar
    /// before them: they state no clef, key or metre. Each holds one whole-bar
    /// rest in the lowest voice number its neighbour has.
    pub(super) fn blank_bars(
        &self,
        at: usize,
        count: usize,
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Vec<Command> {
        let mut commands = Vec::new();
        // These move something off the bar that was last or first, so they
        // follow the insertions.
        let mut moved = Vec::new();
        for step in 0..count {
            let measures = self
                .score
                .parts
                .iter()
                .map(|part| {
                    part.staves
                        .iter()
                        .map(|staff| {
                            let ending = at == staff.measures.len();
                            let beside = &staff.measures[at.saturating_sub(1)];
                            let counted = step as u32 + u32::from(at > 0);
                            let mut measure = Measure::new(beside.number.saturating_add(counted));
                            measure.id = mint.id();
                            let mut whole = Event::Rest(Rest::new(Duration::Measure));
                            mint.adopt(&mut whole);
                            let number = beside.voices.iter().map(|voice| voice.number).min();
                            measure.voices.push(Voice {
                                number: number.unwrap_or(1),
                                events: vec![whole],
                            });
                            // Put between two bars in one style, it has that.
                            let after = staff.measures.get(at);
                            if at > 0 && after.is_some_and(|after| after.style == beside.style) {
                                measure.style = beside.style;
                            }
                            // Put between two bars of a kept system, it stays
                            // on that system.
                            if let Some(follower) = staff.measures.get(at).filter(|_| at > 0) {
                                let never = |held: &Break| *held == Break::Never;
                                measure.system_break = follower.system_break.filter(never);
                                measure.part_break = follower.part_break.filter(never);
                            }

                            if step == 0 && at == 0 {
                                // The old first bar is where a page starts at a
                                // new size, so the size goes to the new one.
                                measure.attributes = beside.attributes.clone();
                                measure.staff_size = beside.staff_size;
                                if beside.staff_size.is_some() {
                                    moved.push(Command::SetMeasureLayout {
                                        measure: beside.id,
                                        system_break: beside.system_break,
                                        part_break: beside.part_break,
                                        staff_size: None,
                                    });
                                }
                            }
                            if step == 0 && ending {
                                // A clef closing the staff is not read once a bar
                                // follows it.
                                measure.attributes.clef = beside.closing_clef;
                            }
                            if step + 1 == count && ending && beside.right_barline == Barline::Final
                            {
                                measure.right_barline = Barline::Final;
                                moved.push(Command::SetRightBarline {
                                    measure: beside.id,
                                    barline: Barline::Regular,
                                });
                            }
                            measure
                        })
                        .collect()
                })
                .collect();
            commands.push(Command::InsertMeasure {
                at: at + step,
                measures,
            });
        }
        commands.extend(moved);
        commands
    }
}

/// What `part` plays under `switch`: the instrument, its transposition and the
/// short name printed. A switch back to the part's own thus equals no switch.
pub(super) fn plays<'a>(
    part: &'a Part,
    switch: Option<&'a InstrumentSwitch>,
) -> (Option<Instrument>, Option<Transpose>, Option<&'a str>) {
    let own = part
        .abbreviation_display
        .as_deref()
        .or(part.abbreviation.as_deref());
    match switch {
        Some(switch) => (
            switch.instrument,
            switch.transpose,
            switch.short.as_deref().or(own),
        ),
        None => (part.instrument, part.transpose, own),
    }
}

/// The break of a bar where two meet: a page break if either is, else a system
/// break if either is. `Never` speaks only of the bar that has it, so it is
/// never handed on.
pub(super) fn stronger(one: Option<Break>, other: Option<Break>) -> Option<Break> {
    match (one, other) {
        (Some(Break::Page), _) | (_, Some(Break::Page)) => Some(Break::Page),
        (Some(Break::System), _) | (_, Some(Break::System)) => Some(Break::System),
        _ => None,
    }
}

/// Where a staff's bar is in the score.
#[derive(Debug, Clone, Copy)]
pub(super) struct Place {
    pub(super) part: usize,
    staff: usize,
    pub(super) measure: usize,
}

/// The bar that holds each chord, rest, grace and note.
pub(super) fn places(score: &Score) -> HashMap<Id, Place> {
    let mut places = HashMap::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            for (measure, held) in held.measures.iter().enumerate() {
                let place = Place {
                    part,
                    staff,
                    measure,
                };
                let events = held.voices.iter().flat_map(|voice| &voice.events);
                for id in events.flat_map(Event::ids) {
                    places.insert(id, place);
                }
            }
        }
    }
    places
}

/// The ties `cut` says are cut, each with the note it led to and the sign that
/// note needs once nothing carries its alteration over: a tied note prints no
/// accidental of its own, even where the key does not hold its alteration.
///
/// A quarter tone takes the sign of the note it was tied from. Where that
/// spells none, it gets `None`, and the session's pass for missing signs, which
/// knows the form the score prints, gives it one.
pub(super) fn cut_ties(
    score: &Score,
    places: &HashMap<Id, Place>,
    cut: impl Fn(Place, Place) -> bool,
) -> Vec<(Id, Id, Option<Accidental>)> {
    let mut cuts = Vec::new();
    for part in &score.parts {
        for tie in part.spanners.iter().filter(|s| s.kind == SpannerKind::Tie) {
            let (Some(&from), Some(&to)) = (places.get(&tie.from), places.get(&tie.to)) else {
                continue;
            };
            if !cut(from, to) {
                continue;
            }
            let note = |id: Id| {
                let place = places.get(&id)?;
                score.parts[place.part].staves[place.staff].measures[place.measure]
                    .voices
                    .iter()
                    .flat_map(|voice| &voice.events)
                    .filter_map(|event| match event {
                        Event::Chord(chord) => Some(chord),
                        Event::Rest(_) => None,
                    })
                    .flat_map(|chord| {
                        chord
                            .graces
                            .iter()
                            .flat_map(|grace| &grace.notes)
                            .chain(&chord.notes)
                    })
                    .find(|note| note.id == id)
            };
            // The sign printed where the chain of ties into this one starts.
            let carried = || {
                let back = |&id: &Id| {
                    let mut ties = part.spanners.iter().filter(|s| s.kind == SpannerKind::Tie);
                    ties.find(|s| s.to == id).map(|s| s.from)
                };
                std::iter::successors(Some(tie.from), back)
                    // A faulty file may tie in a circle.
                    .take(part.spanners.len())
                    .find_map(|id| note(id)?.accidental)
            };
            let staff = &score.parts[to.part].staves[to.staff];
            let key = staff.measures[..=to.measure]
                .iter()
                .rev()
                .find_map(|measure| measure.attributes.key.clone())
                .unwrap_or(Key::C_MAJOR);
            let sign = note(tie.to)
                .filter(|note| note.accidental.is_none())
                .and_then(|note| note.pitch())
                .filter(|pitch| pitch.alter_quarters != key.alteration_quarters(pitch.step))
                .and_then(|pitch| {
                    if pitch.alter_quarters % 2 == 0 {
                        // A semitone has one sign, whatever the form.
                        Accidental::of_quarters(pitch.alter_quarters, QuarterForm::default())
                    } else {
                        carried().filter(|sign| sign.quarters() == pitch.alter_quarters)
                    }
                });
            cuts.push((tie.id, tie.to, sign));
        }
    }
    cuts
}

/// What has to change so that nothing is left running into a bar that is gone.
#[derive(Debug, Default)]
pub(super) struct Separated {
    /// Curves with an end in a bar that is not kept.
    pub(super) curves: Vec<Id>,
    /// Kept events, with their directions less the halves of cut lines.
    pub(super) directions: Vec<(Id, Vec<Direction>)>,
    /// Notes whose tie was cut, with the sign they now need.
    pub(super) accidentals: Vec<(Id, Accidental)>,
}

impl Separated {
    /// The commands that make the cuts, in an order a measure's contents can
    /// then be replaced or removed: curves first, since they refuse that.
    pub(super) fn into_commands(self) -> Vec<Command> {
        let mut commands: Vec<Command> = self
            .curves
            .into_iter()
            .map(|id| Command::RemoveSpanner { id })
            .collect();
        commands.extend(
            self.directions
                .into_iter()
                .map(|(event, directions)| Command::SetDirections { event, directions }),
        );
        commands.extend(self.accidentals.into_iter().map(|(note, accidental)| {
            Command::SetAccidental {
                note,
                accidental: Some(accidental),
            }
        }));
        commands
    }
}

/// Pairs the ends of one kind of line on a staff, given in order as their
/// number and whether they open: each start takes the first unused stop of its
/// number after it. Answers every start by its position, with its stop's.
pub(super) fn paired(ends: &[(u8, bool)]) -> Vec<(usize, Option<usize>)> {
    let mut used = vec![false; ends.len()];
    let mut pairs = Vec::new();
    for (start, &(number, opens)) in ends.iter().enumerate() {
        if !opens {
            continue;
        }
        let stop =
            (start + 1..ends.len()).find(|&other| !used[other] && ends[other] == (number, false));
        if let Some(stop) = stop {
            used[stop] = true;
        }
        pairs.push((start, stop));
    }
    pairs
}

/// Cuts what crosses an edge between the bars `kept` (given part, staff and
/// measure) names and the rest.
///
/// Lines are paired as the engraver draws them, so what is taken off is what
/// would be drawn as a stub: each start takes the first unused stop of its
/// kind and number after it. A pair with both ends kept, or neither, stays as
/// it is, whatever lies between; a mark that pairs with nothing is not ours to
/// touch.
pub(super) fn separate(score: &Score, kept: impl Fn(usize, usize, usize) -> bool) -> Separated {
    /// A direction on its event, in the order the engraver collects them.
    struct Mark<'a> {
        event: &'a Event,
        index: usize,
        kept: bool,
        measure: usize,
        moment: Beats,
        direction: &'a Direction,
    }

    /// The line a kind opens or closes: which of hairpin, dashes and bracket,
    /// its number, and whether it opens.
    fn line(kind: &DirectionKind) -> Option<(u8, u8, bool)> {
        match *kind {
            DirectionKind::HairpinStart { number, .. } => Some((0, number, true)),
            DirectionKind::HairpinStop { number } => Some((0, number, false)),
            DirectionKind::DashesStart { number } => Some((1, number, true)),
            DirectionKind::DashesStop { number } => Some((1, number, false)),
            DirectionKind::BracketStart { number, .. } => Some((2, number, true)),
            DirectionKind::BracketStop { number, .. } => Some((2, number, false)),
            _ => None,
        }
    }

    let places = places(score);
    let keeps = |place: Place| kept(place.part, place.staff, place.measure);

    let curves = score
        .parts
        .iter()
        .flat_map(|part| &part.spanners)
        .filter(|curve| {
            [curve.from, curve.to]
                .iter()
                .filter_map(|id| places.get(id))
                .any(|&place| !keeps(place))
        })
        .map(|curve| curve.id)
        .collect();
    let accidentals = cut_ties(score, &places, |from, to| !keeps(from) && keeps(to))
        .into_iter()
        .filter_map(|(_, note, sign)| Some((note, sign?)))
        .collect();

    // `None` takes the direction off; `Some` writes it again as another kind.
    let mut edits: HashMap<(Id, usize), Option<DirectionKind>> = HashMap::new();
    let mut touched: BTreeMap<Id, &Event> = BTreeMap::new();
    for (part_at, part) in score.parts.iter().enumerate() {
        for (staff_at, staff) in part.staves.iter().enumerate() {
            let sung =
                staff.measures.iter().any(|measure| {
                    measure.voices.iter().flat_map(|voice| &voice.events).any(
                        |event| matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty()),
                    )
                });
            let mut marks = Vec::new();
            let mut time = TimeSignature::new(4, 4);
            for (measure_at, measure) in staff.measures.iter().enumerate() {
                if let Some(stated) = &measure.attributes.time {
                    time = stated.clone();
                }
                let kept = kept(part_at, staff_at, measure_at);
                for voice in &measure.voices {
                    let mut onset = Beats::from_integer(0);
                    for event in &voice.events {
                        for (index, direction) in event.directions().iter().enumerate() {
                            marks.push(Mark {
                                event,
                                index,
                                kept,
                                measure: measure_at,
                                moment: onset + direction.offset,
                                direction,
                            });
                        }
                        onset += event.whole_notes(&time);
                    }
                }
            }

            // Hairpins pair in the order they are collected, dashes and
            // brackets in the order they sound.
            let mut taken_off = Vec::new();
            for family in 0..3 {
                let mut ends: Vec<(usize, u8, bool)> = marks
                    .iter()
                    .enumerate()
                    .filter_map(|(at, mark)| match line(&mark.direction.kind) {
                        Some((kind, number, opens)) if kind == family => Some((at, number, opens)),
                        _ => None,
                    })
                    .collect();
                if family != 0 {
                    ends.sort_by_key(|&(at, ..)| (marks[at].measure, marks[at].moment));
                }
                let lines: Vec<(u8, bool)> = ends
                    .iter()
                    .map(|&(_, number, opens)| (number, opens))
                    .collect();
                for (start, stop) in paired(&lines) {
                    let Some(stop) = stop else {
                        continue;
                    };
                    let (start, stop) = (ends[start].0, ends[stop].0);
                    if marks[start].kept != marks[stop].kept {
                        taken_off.push(if marks[start].kept { start } else { stop });
                    }
                }
            }
            for at in taken_off {
                edits.insert((marks[at].event.id(), marks[at].index), None);
            }

            // A pedal is its down, its changes and its up, on one side of the
            // staff. A down ends the pedal still open, unless it is written at
            // the same moment, which is one pedal written twice.
            for side in [false, true] {
                let pedals = paired_pedals(marks.iter().enumerate().filter_map(|(at, mark)| {
                    let below = mark
                        .direction
                        .placement
                        .map_or(!sung, |placement| placement == Placement::Below);
                    (below == side).then_some((
                        at,
                        (mark.measure, mark.moment),
                        &mark.direction.kind,
                    ))
                }));

                for pedal in pedals {
                    let marks_kept: Vec<usize> =
                        pedal.iter().copied().filter(|&at| marks[at].kept).collect();
                    if marks_kept.is_empty() || marks_kept.len() == pedal.len() {
                        continue;
                    }
                    let [first, .., last] = marks_kept[..] else {
                        // Alone, a down, an up or a retake says nothing.
                        edits.insert(
                            (marks[marks_kept[0]].event.id(), marks[marks_kept[0]].index),
                            None,
                        );
                        continue;
                    };
                    let id = |at: usize| (marks[at].event.id(), marks[at].index);
                    // What comes first is a down and what comes last is an up,
                    // so a retake that has become either is written as one.
                    let DirectionKind::PedalDown { line } = marks[pedal[0]].direction.kind else {
                        unreachable!("a pedal opens with a down");
                    };
                    if marks[first].direction.kind == DirectionKind::PedalChange {
                        edits.insert(id(first), Some(DirectionKind::PedalDown { line }));
                    }
                    if marks[last].direction.kind == DirectionKind::PedalChange
                        && pedal.last() != Some(&last)
                    {
                        edits.insert(id(last), Some(DirectionKind::PedalUp));
                    }
                }
            }
            for mark in &marks {
                if edits.contains_key(&(mark.event.id(), mark.index)) {
                    touched.insert(mark.event.id(), mark.event);
                }
            }
        }
    }

    let directions = touched
        .into_iter()
        .map(|(id, event)| {
            let written = event
                .directions()
                .iter()
                .enumerate()
                .filter_map(|(index, direction)| match edits.get(&(id, index)) {
                    None => Some(direction.clone()),
                    Some(None) => None,
                    Some(Some(kind)) => Some(Direction {
                        kind: kind.clone(),
                        ..direction.clone()
                    }),
                })
                .collect();
            (id, written)
        })
        .collect();

    Separated {
        curves,
        directions,
        accidentals,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use otofu_model::{
        Chord, Hairpin, LineEnd, Note, NoteValue, Part, Pitch, Spanner, Staff, Step,
    };

    fn direction(kind: DirectionKind) -> Direction {
        Direction {
            kind,
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }
    }

    fn chord(pitches: &[Pitch]) -> Chord {
        let mut chord = Chord::single(pitches[0], Duration::new(NoteValue::Whole));
        chord
            .notes
            .extend(pitches[1..].iter().map(|&pitch| Note::new(pitch)));
        chord
    }

    /// One part, one staff: a whole-note chord in each bar, carrying the
    /// directions listed for it.
    fn staff_of(bars: Vec<Vec<DirectionKind>>) -> Score {
        let measures = bars
            .into_iter()
            .enumerate()
            .map(|(at, kinds)| {
                let mut chord = chord(&[Pitch::new(Step::C, 0, 4)]);
                chord.directions = kinds.into_iter().map(direction).collect();
                let mut measure = Measure::new(at as u32 + 1);
                measure.voices.push(Voice {
                    number: 1,
                    events: vec![Event::Chord(chord)],
                });
                measure
            })
            .collect();
        let mut score = Score {
            parts: vec![Part {
                staves: vec![Staff::new(measures)],
                ..Part::default()
            }],
            ..Score::default()
        };
        score.assign_ids();
        score
    }

    fn event(score: &Score, bar: usize) -> &Chord {
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[bar].voices[0].events[0]
        else {
            unreachable!("every bar holds one chord");
        };
        chord
    }

    /// What `separate` leaves of the directions of each bar it names.
    fn written(score: &Score, separated: &Separated) -> Vec<(usize, Vec<DirectionKind>)> {
        let mut bars: Vec<_> = separated
            .directions
            .iter()
            .map(|(id, directions)| {
                let bar = (0..score.parts[0].staves[0].measures.len())
                    .find(|&bar| event(score, bar).id == *id)
                    .expect("the event is in the score");
                let kinds = directions.iter().map(|d| d.kind.clone()).collect();
                (bar, kinds)
            })
            .collect();
        bars.sort_by_key(|(bar, _)| *bar);
        bars
    }

    fn hairpin(start: bool) -> DirectionKind {
        if start {
            DirectionKind::HairpinStart {
                number: 1,
                shape: Hairpin::Crescendo,
            }
        } else {
            DirectionKind::HairpinStop { number: 1 }
        }
    }

    fn outside(block: Range<usize>) -> impl Fn(usize, usize, usize) -> bool {
        move |_, _, measure| !block.contains(&measure)
    }

    #[test]
    fn separate_takes_the_kept_half_of_a_hairpin() {
        let score = staff_of(vec![
            vec![],
            vec![hairpin(true)],
            vec![],
            vec![hairpin(false)],
        ]);

        let before = separate(&score, outside(2..4));
        assert_eq!(written(&score, &before), [(1, vec![])]);
        let after = separate(&score, |_, _, measure| measure >= 2);
        assert_eq!(written(&score, &after), [(3, vec![])]);
    }

    #[test]
    fn separate_leaves_a_line_around_the_block() {
        let score = staff_of(vec![
            vec![hairpin(true)],
            vec![],
            vec![],
            vec![hairpin(false)],
            vec![DirectionKind::DashesStart { number: 1 }],
            vec![DirectionKind::PedalDown { line: false }],
            vec![DirectionKind::HairpinStop { number: 2 }],
        ]);

        // The hairpin goes over the block, and what pairs with nothing is not
        // ours: a start never closed, a pedal never released, a stray stop.
        let separated = separate(&score, outside(1..3));
        assert!(separated.directions.is_empty());
        assert!(separated.curves.is_empty());
        assert!(separate(&score, |_, _, _| true).directions.is_empty());
        let nothing = separate(&score, |_, _, _| false);
        assert!(nothing.directions.is_empty());
    }

    #[test]
    fn separate_shortens_a_pedal_with_changes() {
        let down = DirectionKind::PedalDown { line: true };
        let change = DirectionKind::PedalChange;
        let up = DirectionKind::PedalUp;
        let score = staff_of(vec![
            vec![down.clone()],
            vec![change.clone()],
            vec![change.clone()],
            vec![up.clone()],
        ]);

        // The first retake kept becomes the down, in the pedal's own shape.
        let cut = separate(&score, outside(0..1));
        assert_eq!(written(&score, &cut), [(1, vec![down.clone()])]);
        // The last retake kept becomes the up.
        let cut = separate(&score, outside(2..4));
        assert_eq!(written(&score, &cut), [(1, vec![up.clone()])]);
        // Both ends kept: it stays, however much goes between.
        assert!(separate(&score, outside(1..3)).directions.is_empty());
        // One mark alone is no pedal.
        let cut = separate(&score, outside(0..3));
        assert_eq!(written(&score, &cut), [(3, vec![])]);
        let cut = separate(&score, outside(1..4));
        assert_eq!(written(&score, &cut), [(0, vec![])]);
        // Only two retakes left are a down and an up.
        let cut = separate(&score, |_, _, measure| (1..3).contains(&measure));
        assert_eq!(written(&score, &cut), [(1, vec![down]), (2, vec![up])]);
    }

    #[test]
    fn separate_names_curves_with_an_end_inside() {
        let mut score = staff_of(vec![vec![]; 4]);
        let chords: Vec<Id> = (0..4).map(|bar| event(&score, bar).id).collect();
        let slur =
            |from: usize, to: usize| Spanner::new(SpannerKind::Slur, chords[from], chords[to]);
        score.parts[0].spanners = vec![slur(0, 2), slur(1, 2), slur(0, 3)];
        score.assign_ids();
        let ids: Vec<Id> = score.parts[0].spanners.iter().map(|s| s.id).collect();

        let separated = separate(&score, outside(1..3));
        assert_eq!(separated.curves, [ids[0], ids[1]]);
        // Copy keeps the block: only a curve with both ends in it survives.
        let copied = separate(&score, |_, _, measure| (1..3).contains(&measure));
        assert_eq!(copied.curves, [ids[0], ids[2]]);
    }

    #[test]
    fn separate_prints_the_accidental_of_a_cut_tie() {
        let f_sharp = Pitch::new(Step::F, 1, 4);
        let a = Pitch::new(Step::A, 0, 4);
        let mut score = staff_of(vec![vec![]; 4]);
        // F sharp tied through four bars, and an A tied from bar 2 to bar 3
        // inside a chord with it.
        let measures = &mut score.parts[0].staves[0].measures;
        for (bar, measure) in measures.iter_mut().enumerate() {
            let notes: &[Pitch] = if bar >= 2 { &[f_sharp, a] } else { &[f_sharp] };
            measure.voices[0].events = vec![Event::Chord(chord(notes))];
        }
        score.assign_ids();
        let notes: Vec<Vec<Id>> = (0..4)
            .map(|bar| {
                event(&score, bar)
                    .notes
                    .iter()
                    .map(|note| note.id)
                    .collect()
            })
            .collect();
        let tie = |from: Id, to: Id| Spanner::new(SpannerKind::Tie, from, to);
        score.parts[0].spanners = vec![
            tie(notes[0][0], notes[1][0]),
            tie(notes[1][0], notes[2][0]),
            tie(notes[2][0], notes[3][0]),
            tie(notes[2][1], notes[3][1]),
        ];
        score.assign_ids();

        // Bar 1 goes: bar 2 no longer carries the sharp over, and bar 1 is
        // gone with its own tie.
        let separated = separate(&score, outside(1..2));
        assert_eq!(separated.accidentals, [(notes[2][0], Accidental::Sharp)]);
        assert_eq!(separated.curves.len(), 2);
        // A note that prints one already, or reads as the key does, needs
        // nothing.
        let mut printed = score.clone();
        let Event::Chord(chord) = &mut printed.parts[0].staves[0].measures[2].voices[0].events[0]
        else {
            unreachable!();
        };
        chord.notes[0].accidental = Some(Accidental::Sharp);
        assert!(separate(&printed, outside(1..2)).accidentals.is_empty());
        let mut in_g = score.clone();
        in_g.parts[0].staves[0].measures[0].attributes.key = Some(Key::Fifths(1));
        assert!(separate(&in_g, outside(1..2)).accidentals.is_empty());
        // Both notes of the chord lose their tie, but only the one that differs
        // from the key is written: the A is natural.
        let cut = separate(&score, outside(2..3));
        assert_eq!(cut.accidentals, [(notes[3][0], Accidental::Sharp)]);
        assert_eq!(cut.curves.len(), 3);
    }

    #[test]
    fn separate_pairs_ends_as_they_are_drawn() {
        let score = staff_of(vec![
            vec![hairpin(true)],
            vec![hairpin(false)],
            vec![hairpin(true)],
            vec![hairpin(false)],
        ]);
        // Bars 1 and 2 go: each stop belongs to the start before it, so the
        // outer start and stop are halves of two cut lines, not one line.
        let cut = separate(&score, outside(1..3));
        assert_eq!(written(&score, &cut), [(0, vec![]), (3, vec![])]);

        // A start that opens while another of its number is open does not close
        // it: the first stop belongs to the first start, as it is drawn.
        let score = staff_of(vec![
            vec![hairpin(true)],
            vec![hairpin(true)],
            vec![hairpin(false)],
        ]);
        let cut = separate(&score, outside(1..2));
        assert!(cut.directions.is_empty());
        let cut = separate(&score, outside(0..1));
        assert_eq!(written(&score, &cut), [(2, vec![])]);

        // Lines of other kinds or numbers do not pair, and a bracket pairs by
        // number alone.
        let bracket = |number, start| {
            if start {
                DirectionKind::BracketStart {
                    number,
                    end: LineEnd::None,
                }
            } else {
                DirectionKind::BracketStop {
                    number,
                    end: LineEnd::None,
                }
            }
        };
        let score = staff_of(vec![
            vec![bracket(1, true), DirectionKind::DashesStart { number: 1 }],
            vec![bracket(2, false), DirectionKind::DashesStop { number: 1 }],
            vec![bracket(1, false)],
        ]);
        let cut = separate(&score, outside(1..2));
        assert_eq!(written(&score, &cut), [(0, vec![bracket(1, true)])]);
    }
}
