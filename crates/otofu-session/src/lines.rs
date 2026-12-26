//! Lines over a run of notes, what an octave line does to the pitches under
//! it, and what keeps a line over its notes.

use crate::hairpins::Rewritten;
use crate::marks::{self, Sounding, host};
use crate::{BarAt, BarRange, Session};
use otofu_engrave::layout::{Attached, Source};
use otofu_model::{
    Beats, Chord, Command, Direction, DirectionKind, Event, EventAt, Id, Located, NotePlacement,
    Ornament, OrnamentKind, Part, Pitch, Placement, Score, Spanner, SpannerKind, Staff,
    TimeSignature,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A line [`Session::line_toggle`] draws over what is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    /// 8va.
    OctaveUp,
    /// 8vb.
    OctaveDown,
    /// 15ma.
    TwoOctavesUp,
    /// 15mb.
    TwoOctavesDown,
    /// A trill with a wavy line.
    Trill,
    /// Pedal signs.
    Pedal,
    PedalLine,
}

/// The kinds that can be turned into one another.
enum Family {
    /// [`SpannerKind::OctaveLine`]'s count.
    Octave(i8),
    Trill,
    /// Drawn as a line rather than as signs.
    Pedal {
        line: bool,
    },
}

impl LineKind {
    /// What the page menu offers, which is all it can tick.
    const OFFERED: [Self; 7] = [
        Self::OctaveUp,
        Self::OctaveDown,
        Self::TwoOctavesUp,
        Self::TwoOctavesDown,
        Self::Trill,
        Self::Pedal,
        Self::PedalLine,
    ];

    fn family(self) -> Family {
        match self {
            Self::OctaveUp => Family::Octave(1),
            Self::OctaveDown => Family::Octave(-1),
            Self::TwoOctavesUp => Family::Octave(2),
            Self::TwoOctavesDown => Family::Octave(-2),
            Self::Trill => Family::Trill,
            Self::Pedal => Family::Pedal { line: false },
            Self::PedalLine => Family::Pedal { line: true },
        }
    }
}

/// A bar, and a moment in it.
type Moment = (usize, Beats);

/// A chord of a staff, and when it starts.
struct Timed<'a> {
    moment: Moment,
    voice: u8,
    chord: &'a Chord,
}

/// The chords of a staff, in score order.
fn timed(staff: &Staff) -> Vec<Timed<'_>> {
    let mut chords = Vec::new();
    let mut time = TimeSignature::new(4, 4);
    for (bar, measure) in staff.measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                if let Event::Chord(chord) = event {
                    chords.push(Timed {
                        moment: (bar, onset),
                        voice: voice.number,
                        chord,
                    });
                }
                onset += event.whole_notes(&time);
            }
        }
    }
    chords
}

fn moments(chords: &[Timed]) -> HashMap<Id, Moment> {
    chords
        .iter()
        .map(|timed| (timed.chord.id, timed.moment))
        .collect()
}

/// The chords a line from `from` to `to` ends on: both in one voice where a
/// voice has a chord at each, since MusicXML looks for the end in the voice of
/// the start, and among those the ones `rank` puts first.
fn end_chords<R: Ord>(
    chords: &[Timed],
    from: Moment,
    to: Moment,
    rank: impl Fn(&Timed) -> R,
) -> Option<(Id, Id)> {
    let at = |moment: Moment| chords.iter().filter(move |timed| timed.moment == moment);
    let first = at(from).min_by_key(|start| {
        let alone = !at(to).any(|end| end.voice == start.voice);
        (alone, rank(start))
    })?;
    let last = at(to).min_by_key(|end| (end.voice != first.voice, rank(end)))?;
    Some((first.chord.id, last.chord.id))
}

/// `line` over what a batch has left of the notes it covered in `before`: the
/// chords it covered that still stand, and those the batch put in between its
/// two old moments. `None` where neither is left, and where both its ends
/// stand, since it was then taken off on purpose.
fn followed(before: &Part, after: &Part, line: Spanner) -> Option<Spanner> {
    before
        .staves
        .iter()
        .zip(&after.staves)
        .find_map(|(was, is)| {
            let had = timed(was);
            let was = moments(&had);
            let (&from, &to) = (was.get(&line.from)?, was.get(&line.to)?);
            let mut chords = timed(is);
            let stands = |id: Id| chords.iter().any(|timed| timed.chord.id == id);
            if stands(line.from) && stands(line.to) {
                return None;
            }

            // A trill line runs over the chords of its own voice only.
            let voices: Vec<u8> = had
                .iter()
                .filter(|timed| [line.from, line.to].contains(&timed.chord.id))
                .map(|timed| timed.voice)
                .collect();
            let span = from.min(to)..=from.max(to);
            // A chord that was there goes by where it was, so that one which only
            // slid up into the span is not taken in.
            chords.retain(|timed| {
                (line.kind != SpannerKind::TrillLine || voices.contains(&timed.voice))
                    && span.contains(was.get(&timed.chord.id).unwrap_or(&timed.moment))
            });
            let from = chords.iter().map(|timed| timed.moment).min()?;
            let to = chords.iter().map(|timed| timed.moment).max()?;
            let (first, last) = end_chords(&chords, from, to, |timed| {
                let own = [line.from, line.to].contains(&timed.chord.id);
                (!own, timed.voice)
            })?;
            Some(Spanner {
                from: first,
                to: last,
                ..line
            })
        })
}

/// A direction of a pedal where it stands on its staff.
#[derive(Debug, Clone, Copy)]
pub(super) struct PedalMark<'a> {
    pub(super) event: Id,
    pub(super) index: usize,
    voice: u8,
    below: bool,
    /// The bar, and the moment in it with the direction's own offset counted.
    moment: Moment,
    /// `moment`, with a barline named as the start of the next bar.
    at: Moment,
    kind: &'a DirectionKind,
}

/// The pedals among the marks of one side of a staff, each the places of its
/// down, changes and up, paired as the engraver does: in the order collected,
/// where a down ends the pedal still open, unless it stands at the same moment,
/// which is one pedal written twice. A down nothing releases is a pedal too.
///
/// Each mark is its place, its moment and its kind. Other kinds are passed
/// over.
pub(super) fn paired_pedals<'a, M: PartialEq>(
    marks: impl IntoIterator<Item = (usize, M, &'a DirectionKind)>,
) -> Vec<Vec<usize>> {
    let mut pedals = Vec::new();
    // With the moment it went down.
    let mut open: Option<(M, Vec<usize>)> = None;
    for (at, moment, kind) in marks {
        match kind {
            DirectionKind::PedalDown { .. } => match &mut open {
                Some((down, pedal)) if *down == moment => pedal.push(at),
                _ => pedals.extend(open.replace((moment, vec![at])).map(|(_, pedal)| pedal)),
            },
            DirectionKind::PedalChange => {
                if let Some((_, pedal)) = &mut open {
                    pedal.push(at);
                }
            }
            DirectionKind::PedalUp => {
                if let Some((_, mut pedal)) = open.take() {
                    pedal.push(at);
                    pedals.push(pedal);
                }
            }
            _ => {}
        }
    }
    pedals.extend(open.map(|(_, pedal)| pedal));
    pedals
}

/// The length of each bar of a staff, or `None` in free time.
fn bar_lengths(staff: &Staff) -> Vec<Option<Beats>> {
    let mut time = TimeSignature::new(4, 4);
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            (!matches!(time, TimeSignature::Free)).then(|| time.measure_length())
        })
        .collect()
}

/// `moment`, with a barline named as the start of the next bar, so that the two
/// ways of writing it compare equal.
fn barred((bar, onset): Moment, lengths: &[Option<Beats>]) -> Moment {
    match lengths[bar] {
        Some(length) if onset >= length => (bar + 1, Beats::default()),
        _ => (bar, onset),
    }
}

/// The side a direction is drawn on: below, above on a sung staff, unless it
/// says.
fn is_below(direction: &Direction, sung: bool) -> bool {
    direction
        .placement
        .map_or(!sung, |placement| placement == Placement::Below)
}

fn is_pedal(kind: &DirectionKind) -> bool {
    matches!(
        kind,
        DirectionKind::PedalDown { .. } | DirectionKind::PedalUp | DirectionKind::PedalChange
    )
}

/// The pedal marks of a staff, in the order the engraver collects them.
fn pedal_marks(staff: &Staff, sung: bool) -> Vec<PedalMark<'_>> {
    let lengths = bar_lengths(staff);
    let mut marks = Vec::new();
    let mut time = TimeSignature::new(4, 4);
    for (bar, measure) in staff.measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                for (index, direction) in event.directions().iter().enumerate() {
                    if !is_pedal(&direction.kind) {
                        continue;
                    }
                    let moment = (bar, onset + direction.offset);
                    marks.push(PedalMark {
                        event: event.id(),
                        index,
                        voice: voice.number,
                        below: is_below(direction, sung),
                        moment,
                        at: barred(moment, &lengths),
                        kind: &direction.kind,
                    });
                }
                onset += event.whole_notes(&time);
            }
        }
    }
    marks
}

/// The pedals of a staff, those above it first.
fn staff_pedals(staff: &Staff, sung: bool) -> Vec<Vec<PedalMark<'_>>> {
    let marks = pedal_marks(staff, sung);
    [false, true]
        .into_iter()
        .flat_map(|side| {
            paired_pedals(
                marks
                    .iter()
                    .enumerate()
                    .filter(|(_, mark)| mark.below == side)
                    .map(|(at, mark)| (at, mark.moment, mark.kind)),
            )
        })
        .map(|pedal| pedal.into_iter().map(|at| marks[at]).collect())
        .collect()
}

/// Whether a pedal goes down as a line rather than as a sign.
fn drawn_as_line(pedal: &[PedalMark]) -> bool {
    matches!(pedal[0].kind, DirectionKind::PedalDown { line: true })
}

/// Puts a down or an up of a pedal in the list of an event that starts at
/// `onset`, ahead of the marks of its side that come after it. An up goes ahead
/// of a down at its own moment too, since marks pair in the order listed.
fn put_pedal(
    slots: &mut Vec<Option<Direction>>,
    onset: Beats,
    kind: DirectionKind,
    offset: Beats,
    sung: bool,
) {
    let up = kind == DirectionKind::PedalUp;
    let moment = onset + offset;
    let place = slots.iter().position(|held| {
        held.as_ref().is_some_and(|held| {
            let at = onset + held.offset;
            is_pedal(&held.kind)
                && is_below(held, sung) != sung
                && (at > moment || up && at == moment && held.kind != DirectionKind::PedalUp)
        })
    });
    let direction = Direction {
        kind,
        placement: None,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    };
    slots.insert(place.unwrap_or(slots.len()), Some(direction));
}

/// What an octave line displaces: every chord from `from` to `to`, in any
/// voice.
#[derive(Debug, Clone, Copy)]
struct Reach {
    from: Moment,
    to: Moment,
    octaves: i8,
}

/// `spanner` as an octave line over the chords `moments` names, whichever of
/// its ends comes first.
fn reach(spanner: &Spanner, moments: &HashMap<Id, Moment>) -> Option<Reach> {
    let SpannerKind::OctaveLine { octaves } = spanner.kind else {
        return None;
    };
    let (from, to) = (*moments.get(&spanner.from)?, *moments.get(&spanner.to)?);
    Some(Reach {
        from: from.min(to),
        to: from.max(to),
        octaves,
    })
}

/// How many octaves each moment of a staff is displaced by its octave lines,
/// read as the engraver reads them.
pub(super) struct Displacement(Vec<Reach>);

impl Displacement {
    /// `lines` in the order their part lists them.
    fn over<'a>(
        lines: impl IntoIterator<Item = &'a Spanner>,
        moments: &HashMap<Id, Moment>,
    ) -> Self {
        Self(
            lines
                .into_iter()
                .filter_map(|line| reach(line, moments))
                .collect(),
        )
    }

    /// The octave lines of one staff of `score`.
    pub(super) fn of(score: &Score, part: usize, staff: usize) -> Self {
        let lines = score.parts.get(part).map_or(&[][..], |part| &part.spanners);
        // Spares the walk over the staff, which a pointer moving in entry mode
        // would repeat.
        let any = lines
            .iter()
            .any(|line| matches!(line.kind, SpannerKind::OctaveLine { .. }));
        match score
            .parts
            .get(part)
            .and_then(|part| part.staves.get(staff))
        {
            Some(staff) if any => Self::over(lines, &moments(&timed(staff))),
            _ => Self(Vec::new()),
        }
    }

    /// How many octaves nearer the staff a chord at `moment` is drawn than its
    /// pitch would place it. Where lines overlap the larger magnitude wins,
    /// and of two as large the one listed first.
    pub(super) fn at(&self, moment: (usize, Beats)) -> i8 {
        self.0
            .iter()
            .filter(|reach| reach.from <= moment && moment <= reach.to)
            .fold(0, |shift, reach| {
                if reach.octaves.unsigned_abs() > shift.unsigned_abs() {
                    reach.octaves
                } else {
                    shift
                }
            })
    }
}

/// What a line command acts on: lines themselves, where they alone are held,
/// and otherwise the notes and rests.
enum Picks {
    Lines {
        /// The octave lines, trill lines and glissandi.
        ids: Vec<Id>,
        /// Ink of pedals.
        pedals: Vec<Source>,
    },
    Notes(Vec<Id>),
}

/// The trill lines [`Session::line_toggle`] acts on for one held voice, or one
/// held by itself.
struct TrillAim {
    /// Those over just the held chords, or the held one.
    there: Vec<Spanner>,
    /// The line to draw, and those of the voice it overlaps.
    line: Spanner,
    overlapped: Vec<Spanner>,
}

/// The pedals [`Session::line_toggle`] acts on in one part.
struct PedalAim<'a> {
    part: usize,
    /// The staff the pedal goes under.
    staff: usize,
    sung: bool,
    /// Where the first held chord or rest starts and the last one ends.
    from: Moment,
    to: Moment,
    /// Those of the staff on the side a new one is drawn.
    pedals: Vec<Vec<PedalMark<'a>>>,
    /// The one of them over just this stretch.
    there: Option<usize>,
}

impl PedalAim<'_> {
    /// Whether the pedal already there is a line, where there is one.
    fn line(&self) -> Option<bool> {
        self.there.map(|there| drawn_as_line(&self.pedals[there]))
    }
}

/// What [`Session::line_toggle`] does about octave lines in one staff.
struct Aim {
    part: usize,
    staff: usize,
    /// The octave lines the staff has.
    had: Vec<Spanner>,
    /// Those of `had` acted on: the held ones, or those already over just the
    /// held notes.
    there: Vec<Spanner>,
    /// The line to draw over the held notes, and those of `had` it would
    /// leave. `None` where lines themselves are held.
    over: Option<(Spanner, Vec<Spanner>)>,
}

impl Aim {
    /// Whether the staff counts as having a line of `octaves` already.
    fn has(&self, octaves: i8) -> bool {
        let of = |line: &Spanner| line.kind == SpannerKind::OctaveLine { octaves };
        match self.over {
            Some(_) => self.there.iter().any(of),
            None => self.there.iter().all(of),
        }
    }
}

impl Session {
    /// The octave lines, trill lines and glissandi of the score.
    pub(super) fn lines(&self) -> impl Iterator<Item = &Spanner> {
        self.score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| {
                matches!(
                    spanner.kind,
                    SpannerKind::OctaveLine { .. }
                        | SpannerKind::TrillLine
                        | SpannerKind::Glissando { .. }
                )
            })
    }

    /// The octave lines on one staff, in the order its part lists them.
    fn octave_lines(&self, part: usize, moments: &HashMap<Id, Moment>) -> Vec<Spanner> {
        self.score.parts[part]
            .spanners
            .iter()
            .filter(|line| reach(line, moments).is_some())
            .copied()
            .collect()
    }

    /// The commands that leave a staff with these octave lines, every note
    /// staying where it stands on the page: each pitch moves by the octaves
    /// its displacement changes by. Printed signs are left alone, since
    /// nothing changes on the page.
    fn with_octave_lines(&self, part: usize, staff: usize, lines: &[Spanner]) -> Vec<Command> {
        let chords = timed(&self.score.parts[part].staves[staff]);
        let moments = moments(&chords);
        let had = self.octave_lines(part, &moments);
        let added: Vec<Spanner> = lines
            .iter()
            .filter(|line| !had.contains(line))
            .copied()
            .collect();
        let mut commands: Vec<Command> = had
            .iter()
            .filter(|line| !lines.contains(line))
            .map(|line| Command::RemoveSpanner { id: line.id })
            .collect();
        commands.extend(added.iter().map(|&spanner| Command::AddSpanner { spanner }));

        let before = Displacement::over(&had, &moments);
        // In the order the batch leaves them, which settles which of two as
        // large wins.
        let after = Displacement::over(
            had.iter().filter(|line| lines.contains(line)).chain(&added),
            &moments,
        );
        for Timed { moment, chord, .. } in &chords {
            let by = after.at(*moment) - before.at(*moment);
            if by == 0 {
                continue;
            }
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            commands.extend(graces.chain(&chord.notes).filter_map(|note| {
                let NotePlacement::Pitched(pitch) = note.placement else {
                    return None;
                };
                Some(Command::SetPlacement {
                    note: note.id,
                    placement: NotePlacement::Pitched(Pitch {
                        octave: pitch.octave + by,
                        ..pitch
                    }),
                })
            }));
        }
        commands
    }

    fn line_picks(&self, held: &[Source]) -> Picks {
        let (pedals, others): (Vec<Source>, Vec<Source>) = held
            .iter()
            .partition(|&&source| self.pedal_ink(source).is_some());
        // The ink of a pedal names the event it hangs on, which is not held.
        let ids: Vec<Id> = others.iter().map(|source| source.id).collect();
        let lines = self.held(&ids).lines;
        if !held.is_empty() && ids.iter().all(|id| lines.contains(id)) {
            Picks::Lines { ids: lines, pedals }
        } else {
            Picks::Notes(ids)
        }
    }

    /// The octave lines among those held by themselves, by staff.
    fn held_lines(&self, lines: &[Id]) -> Vec<Aim> {
        let mut aims = Vec::new();
        for (part, held) in self.score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let had = self.octave_lines(part, &moments(&timed(held)));
                let there: Vec<Spanner> = had
                    .iter()
                    .filter(|line| lines.contains(&line.id))
                    .copied()
                    .collect();
                if !there.is_empty() {
                    aims.push(Aim {
                        part,
                        staff,
                        had,
                        there,
                        over: None,
                    });
                }
            }
        }
        aims
    }

    /// Where a line over the held notes goes: one for each staff with a held
    /// pitched note, from its first held chord to its last and on over ties.
    fn held_stretches(&self, ids: &[Id]) -> Vec<Aim> {
        let held: HashSet<Id> = self.held(ids).chords.into_iter().collect();
        let mut aims = Vec::new();
        for (part, written) in self.score.parts.iter().enumerate() {
            for (staff, written_staff) in written.staves.iter().enumerate() {
                let chords = timed(written_staff);
                let picked = || chords.iter().filter(|timed| held.contains(&timed.chord.id));
                let pitched = picked()
                    .flat_map(|timed| &timed.chord.notes)
                    .any(|note| matches!(note.placement, NotePlacement::Pitched(_)));
                if !pitched {
                    continue;
                }
                let all = picked().map(|timed| timed.moment);
                let (Some(mut from), Some(mut to)) = (all.clone().min(), all.max()) else {
                    continue;
                };

                // No tie may join a note under the line to one outside it, in
                // any voice, since the two would differ in pitch.
                let notes: HashMap<Id, Moment> = chords
                    .iter()
                    .flat_map(|timed| {
                        let graces = timed.chord.graces.iter().flat_map(|grace| &grace.notes);
                        graces
                            .chain(&timed.chord.notes)
                            .map(|note| (note.id, timed.moment))
                    })
                    .collect();
                loop {
                    let before = (from, to);
                    for tie in &written.spanners {
                        if tie.kind != SpannerKind::Tie {
                            continue;
                        }
                        let (Some(&one), Some(&other)) = (notes.get(&tie.from), notes.get(&tie.to))
                        else {
                            continue;
                        };
                        if (from..=to).contains(&one) != (from..=to).contains(&other) {
                            from = from.min(one).min(other);
                            to = to.max(one).max(other);
                        }
                    }
                    if before == (from, to) {
                        break;
                    }
                }

                // Even a chord not held may be an end, since either of two at a
                // moment covers the same notes.
                let Some((first, last)) = end_chords(&chords, from, to, |timed| {
                    (!held.contains(&timed.chord.id), timed.voice)
                }) else {
                    continue;
                };

                let by_chord = moments(&chords);
                let had = self.octave_lines(part, &by_chord);
                let reaching = |wanted: fn(Reach, Moment, Moment) -> bool| -> Vec<Spanner> {
                    had.iter()
                        .filter(|line| {
                            reach(line, &by_chord).is_some_and(|reach| wanted(reach, from, to))
                        })
                        .copied()
                        .collect()
                };
                let there = reaching(|reach, from, to| (reach.from, reach.to) == (from, to));
                let clear = reaching(|reach, from, to| reach.to < from || to < reach.from);
                // The kind is the one asked for, set where the line is drawn.
                let line = Spanner::new(SpannerKind::OctaveLine { octaves: 0 }, first, last);
                aims.push(Aim {
                    part,
                    staff,
                    had,
                    there,
                    over: Some((line, clear)),
                });
            }
        }
        aims
    }

    fn octave_aims(&self, held: &[Source]) -> Vec<Aim> {
        match self.line_picks(held) {
            Picks::Lines { ids, .. } => self.held_lines(&ids),
            Picks::Notes(ids) => self.held_stretches(&ids),
        }
    }

    fn octave_toggle(&self, held: &[Source], octaves: i8) -> Vec<Command> {
        let wanted = SpannerKind::OctaveLine { octaves };
        let turned = |line: Spanner| Spanner {
            kind: wanted,
            ..line
        };
        let aims = self.octave_aims(held);
        let take_off = aims.iter().all(|aim| aim.has(octaves));

        let mut commands = Vec::new();
        for aim in aims {
            let there = &aim.there;
            let lines: Vec<Spanner> = if take_off {
                aim.had
                    .into_iter()
                    .filter(|line| !(there.contains(line) && line.kind == wanted))
                    .collect()
            } else {
                match aim.over {
                    None => aim
                        .had
                        .into_iter()
                        .map(|line| {
                            if there.contains(&line) {
                                turned(line)
                            } else {
                                line
                            }
                        })
                        .collect(),
                    Some(_) if there.iter().any(|line| line.kind == wanted) => continue,
                    Some((line, mut clear)) => {
                        // One over the same notes stays the same line.
                        clear.push(turned(there.first().copied().unwrap_or(line)));
                        clear
                    }
                }
            };
            commands.extend(self.with_octave_lines(aim.part, aim.staff, &lines));
        }
        commands
    }

    fn trill_aims(&self, held: &[Source]) -> Vec<TrillAim> {
        let ids = match self.line_picks(held) {
            Picks::Lines { ids, .. } => {
                return self
                    .lines()
                    .filter(|line| line.kind == SpannerKind::TrillLine && ids.contains(&line.id))
                    .map(|&line| TrillAim {
                        there: vec![line],
                        line,
                        overlapped: Vec::new(),
                    })
                    .collect();
            }
            Picks::Notes(ids) => ids,
        };
        let held: HashSet<Id> = self.held(&ids).chords.into_iter().collect();
        let mut aims = Vec::new();
        for written in &self.score.parts {
            for staff in &written.staves {
                let chords = timed(staff);
                // The first and last held chord of each voice.
                let mut voices: BTreeMap<u8, [(Moment, Id); 2]> = BTreeMap::new();
                for timed in chords.iter().filter(|timed| held.contains(&timed.chord.id)) {
                    let here = (timed.moment, timed.chord.id);
                    let ends = voices.entry(timed.voice).or_insert([here; 2]);
                    *ends = [ends[0].min(here), ends[1].max(here)];
                }
                if voices.is_empty() {
                    continue;
                }
                let by_chord: HashMap<Id, (Moment, u8)> = chords
                    .iter()
                    .map(|timed| (timed.chord.id, (timed.moment, timed.voice)))
                    .collect();
                for (voice, [(from, first), (to, last)]) in voices {
                    let mut there = Vec::new();
                    let mut overlapped = Vec::new();
                    for &line in &written.spanners {
                        if line.kind != SpannerKind::TrillLine {
                            continue;
                        }
                        let (Some(&(one, of)), Some(&(other, _))) =
                            (by_chord.get(&line.from), by_chord.get(&line.to))
                        else {
                            continue;
                        };
                        let (start, end) = (one.min(other), one.max(other));
                        if of != voice || end < from || to < start {
                            continue;
                        }
                        if (start, end) == (from, to) {
                            there.push(line);
                        } else {
                            overlapped.push(line);
                        }
                    }
                    aims.push(TrillAim {
                        there,
                        line: Spanner::new(SpannerKind::TrillLine, first, last),
                        overlapped,
                    });
                }
            }
        }
        aims
    }

    /// Draws or takes off trill lines, each with the `tr` it starts at.
    fn trill_toggle(&self, held: &[Source]) -> Vec<Command> {
        let aims = self.trill_aims(held);
        let take_off = aims.iter().all(|aim| !aim.there.is_empty());
        let ornament = |chord: Id| match self.event_of(chord) {
            Some(Event::Chord(chord)) => chord.ornament,
            _ => None,
        };

        let mut commands = Vec::new();
        // What each chord touched is to carry, so that one that loses a line
        // and starts another gets one command.
        let mut signs: BTreeMap<Id, Option<Ornament>> = BTreeMap::new();
        for aim in aims {
            if !take_off && !aim.there.is_empty() {
                continue;
            }
            let gone = if take_off { aim.there } else { aim.overlapped };
            for line in gone {
                commands.push(Command::RemoveSpanner { id: line.id });
                if ornament(line.from).is_some_and(|sign| sign.kind == OrnamentKind::Trill) {
                    signs.entry(line.from).or_insert(None);
                }
            }
            if take_off {
                continue;
            }
            let chord = aim.line.from;
            commands.push(Command::AddSpanner { spanner: aim.line });
            let kind = OrnamentKind::Trill;
            let sign = Ornament {
                kind,
                ..ornament(chord).unwrap_or(Ornament::new(kind))
            };
            signs.insert(chord, Some(sign));
        }
        commands.extend(
            signs
                .into_iter()
                .filter(|&(chord, sign)| ornament(chord) != sign)
                .map(|(chord, ornament)| Command::SetOrnament { chord, ornament }),
        );
        commands
    }

    /// Where `source` names a direction of a pedal.
    fn pedal_ink(&self, source: Source) -> Option<(EventAt, usize)> {
        let (Attached::Direction, index) = source.attachment()? else {
            return None;
        };
        let (Located::Chord(at) | Located::Rest(at)) = self.score.locate(source.id)? else {
            return None;
        };
        let direction = self.score.event(at)?.directions().get(index)?;
        is_pedal(&direction.kind).then_some((at, index))
    }

    /// The pedals with a mark among `sources`, each once.
    pub(super) fn picked_pedals(
        &self,
        sources: impl IntoIterator<Item = Source>,
    ) -> Vec<Vec<PedalMark<'_>>> {
        let mut picked: Vec<Vec<PedalMark>> = Vec::new();
        for source in sources {
            let Some((at, index)) = self.pedal_ink(source) else {
                continue;
            };
            let found = staff_pedals(
                &self.score.parts[at.part].staves[at.staff],
                self.is_sung(at.part, at.staff),
            )
            .into_iter()
            .find(|pedal| {
                pedal
                    .iter()
                    .any(|mark| mark.event == source.id && mark.index == index)
            });
            if let Some(found) = found
                && !picked.iter().any(|pedal| {
                    (pedal[0].event, pedal[0].index) == (found[0].event, found[0].index)
                })
            {
                picked.push(found);
            }
        }
        picked
    }

    /// The lowest drawn staff of a part with an event in both bars.
    fn pedal_staff(&self, part: usize, bars: [usize; 2]) -> Option<usize> {
        let first = BarAt {
            part: 0,
            staff: 0,
            measure: bars[0],
        };
        let stack = BarRange {
            stack: true,
            ..BarRange::one(first)
        };
        self.covered(&stack)
            .into_iter()
            .filter(|drawn| drawn.staff.part == part)
            .map(|drawn| drawn.staff.staff)
            .filter(|&staff| {
                let measures = &self.score.parts[part].staves[staff].measures;
                bars.iter().all(|&bar| {
                    measures.get(bar).is_some_and(|measure| {
                        measure.voices.iter().any(|voice| !voice.events.is_empty())
                    })
                })
            })
            .max()
    }

    fn pedal_aims(&self, ids: &[Id]) -> Vec<PedalAim<'_>> {
        let holds = self.held(ids);
        let held: HashSet<Id> = holds.chords.into_iter().chain(holds.rests).collect();
        let mut aims = Vec::new();
        for (part, written) in self.score.parts.iter().enumerate() {
            let mut stretch: Option<(Moment, Moment)> = None;
            for staff in &written.staves {
                let mut time = TimeSignature::new(4, 4);
                for (bar, measure) in staff.measures.iter().enumerate() {
                    if let Some(stated) = &measure.attributes.time {
                        time = stated.clone();
                    }
                    for voice in &measure.voices {
                        let mut onset = Beats::default();
                        for event in &voice.events {
                            let end = onset + event.whole_notes(&time);
                            if held.contains(&event.id()) {
                                let (from, to) = ((bar, onset), (bar, end));
                                stretch = Some(stretch.map_or((from, to), |(first, last)| {
                                    (first.min(from), last.max(to))
                                }));
                            }
                            onset = end;
                        }
                    }
                }
            }
            let Some((from, to)) = stretch else {
                continue;
            };
            let Some(staff) = self.pedal_staff(part, [from.0, to.0]) else {
                continue;
            };
            let under = &written.staves[staff];
            let sung = self.is_sung(part, staff);
            let pedals: Vec<Vec<PedalMark>> = staff_pedals(under, sung)
                .into_iter()
                .filter(|pedal| pedal[0].below != sung)
                .collect();
            let lengths = bar_lengths(under);
            let there = pedals.iter().position(|pedal| {
                pedal[0].at == barred(from, &lengths)
                    && pedal.last().is_some_and(|up| {
                        *up.kind == DirectionKind::PedalUp && up.at == barred(to, &lengths)
                    })
            });
            aims.push(PedalAim {
                part,
                staff,
                sung,
                from,
                to,
                pedals,
                there,
            });
        }
        aims
    }

    /// Writes a new pedal for `aim`, in place of those it overlaps by more
    /// than a moment.
    fn draw_pedal(&self, aim: &PedalAim, line: bool, rewritten: &mut Rewritten) -> Option<()> {
        let &PedalAim {
            part,
            staff,
            sung,
            from,
            to,
            ..
        } = aim;
        let under = &self.score.parts[part].staves[staff];
        let lengths = bar_lengths(under);
        let (start, stop) = (barred(from, &lengths), barred(to, &lengths));
        let mut gone = HashSet::new();
        for pedal in &aim.pedals {
            let down = pedal[0].at;
            let overlaps = match pedal.last() {
                Some(up) if *up.kind == DirectionKind::PedalUp => down < stop && start < up.at,
                // One never released has only the moment it goes down at.
                _ => start <= down && down < stop,
            };
            if overlaps {
                for mark in pedal {
                    self.slots(rewritten, mark.event)[mark.index] = None;
                    gone.insert((mark.event, mark.index));
                }
            }
        }

        // Pedals pair in the order their marks are collected, bar by bar and
        // voice by voice. So a new mark goes in the voice of the one before it
        // in its bar, else of the one after it, or another pedal could come to
        // stand between the two of the new one, or the new one between its two.
        let marks = pedal_marks(under, sung);
        let voice_in = |(bar, onset): Moment| {
            let kept = marks.iter().filter(|mark| {
                mark.moment.0 == bar
                    && mark.below != sung
                    && !gone.contains(&(mark.event, mark.index))
            });
            let before = kept.clone().filter(|mark| mark.moment.1 <= onset);
            before
                .max_by_key(|mark| mark.moment.1)
                .or_else(|| kept.min_by_key(|mark| mark.moment.1))
                .map(|mark| mark.voice)
        };
        let (events, _) = self.sounding(part, staff, from.0)?;
        let of = |events: &[Sounding<'_>], voice: u8| -> Vec<usize> {
            (0..events.len())
                .filter(|&at| events[at].voice == voice)
                .collect()
        };
        let in_voice: Vec<Sounding> = voice_in(from)
            .map(|voice| of(&events, voice))
            .unwrap_or_default()
            .into_iter()
            .map(|at| events[at])
            .collect();
        let down = *host(&in_voice, from.1).or_else(|| host(&events, from.1))?;

        let (events, _) = self.sounding(part, staff, to.0)?;
        let voice = if to.0 == from.0 {
            down.voice
        } else {
            voice_in(to).unwrap_or(down.voice)
        };
        let voice = if of(&events, voice).is_empty() {
            events.iter().map(|sounding| sounding.voice).min()?
        } else {
            voice
        };
        let in_voice: Vec<Sounding> = of(&events, voice)
            .into_iter()
            .map(|at| events[at])
            .collect();
        let up = *host(&in_voice, to.1)?;

        put_pedal(
            self.slots(rewritten, down.event.id()),
            down.onset,
            DirectionKind::PedalDown { line },
            from.1 - down.onset,
            sung,
        );
        put_pedal(
            self.slots(rewritten, up.event.id()),
            up.onset,
            DirectionKind::PedalUp,
            to.1 - up.onset,
            sung,
        );
        Some(())
    }

    fn pedal_toggle(&self, held: &[Source], line: bool) -> Option<Vec<Command>> {
        let mut rewritten = Rewritten::new();
        let take_off = |pedal: &[PedalMark], rewritten: &mut Rewritten| {
            for mark in pedal {
                self.slots(rewritten, mark.event)[mark.index] = None;
            }
        };
        let turn = |pedal: &[PedalMark], rewritten: &mut Rewritten| {
            let kind = DirectionKind::PedalDown { line };
            for mark in pedal {
                if matches!(mark.kind, DirectionKind::PedalDown { .. })
                    && *mark.kind != kind
                    && let Some(direction) = &mut self.slots(rewritten, mark.event)[mark.index]
                {
                    direction.kind = kind.clone();
                }
            }
        };
        match self.line_picks(held) {
            Picks::Lines { pedals, .. } => {
                let picked = self.picked_pedals(pedals);
                let all = picked.iter().all(|pedal| drawn_as_line(pedal) == line);
                for pedal in &picked {
                    if all {
                        take_off(pedal, &mut rewritten);
                    } else {
                        turn(pedal, &mut rewritten);
                    }
                }
            }
            Picks::Notes(ids) => {
                let aims = self.pedal_aims(&ids);
                let all = aims.iter().all(|aim| aim.line() == Some(line));
                for aim in &aims {
                    match aim.there {
                        Some(there) if all => take_off(&aim.pedals[there], &mut rewritten),
                        Some(there) => turn(&aim.pedals[there], &mut rewritten),
                        None => self.draw_pedal(aim, line, &mut rewritten)?,
                    }
                }
            }
        }
        Some(marks::set_directions(rewritten).collect())
    }

    /// Draws the line over what is held, or takes it off where it is already
    /// there. With such lines alone held, turns them to `kind`, or takes them
    /// off where all have it. A line held alone turns only into another of its
    /// family: an octave line into an octave line, a pedal into a pedal.
    ///
    /// An octave line goes over each held staff with a pitched note, from the
    /// first held chord to the last, and on over ties. It replaces the octave
    /// lines it overlaps, and no note moves on the page: the pitches do.
    ///
    /// A trill line goes over each held voice, from its first held chord to its
    /// last, with a `tr` on the first. It replaces those of the voice it
    /// overlaps, and each line that goes takes its `tr` with it.
    ///
    /// A pedal goes under the lowest staff of each held part, from the start of
    /// the first held chord or rest to the end of the last, in place of those
    /// it overlaps.
    ///
    /// `None` where nothing would change.
    pub fn line_toggle(&self, held: &[Source], kind: LineKind) -> Option<Vec<Command>> {
        let commands = match kind.family() {
            Family::Octave(octaves) => self.octave_toggle(held, octaves),
            Family::Trill => self.trill_toggle(held),
            Family::Pedal { line } => self.pedal_toggle(held, line)?,
        };
        (!commands.is_empty()).then_some(commands)
    }

    /// The kinds [`Session::line_toggle`] would take off: what the menu ticks.
    pub fn line_marks(&self, held: &[Source]) -> Vec<LineKind> {
        let octave_aims = self.octave_aims(held);
        let trills = self.trill_aims(held);
        // Whether each pedal acted on is a line, or `None` where one is to be
        // drawn.
        let pedals: Vec<Option<bool>> = match self.line_picks(held) {
            Picks::Lines { pedals, .. } => self
                .picked_pedals(pedals)
                .iter()
                .map(|pedal| Some(drawn_as_line(pedal)))
                .collect(),
            Picks::Notes(ids) => self.pedal_aims(&ids).iter().map(PedalAim::line).collect(),
        };
        LineKind::OFFERED
            .into_iter()
            .filter(|kind| match kind.family() {
                Family::Octave(octaves) => {
                    !octave_aims.is_empty() && octave_aims.iter().all(|aim| aim.has(octaves))
                }
                Family::Trill => {
                    !trills.is_empty() && trills.iter().all(|aim| !aim.there.is_empty())
                }
                Family::Pedal { line } => {
                    !pedals.is_empty() && pedals.iter().all(|&held| held == Some(line))
                }
            })
            .collect()
    }

    /// What puts back the octave and trill lines that `commands` take off with
    /// an end that leaves the score, over what is left of their notes. No pitch
    /// changes, since the line covered what now stands under it.
    pub(super) fn followed_lines(&self, commands: &[Command]) -> Vec<Command> {
        let mut taken: HashSet<Id> = commands
            .iter()
            .filter_map(|command| match command {
                Command::RemoveSpanner { id } => Some(*id),
                _ => None,
            })
            .collect();
        // Insert takes a line off and puts it back itself.
        for command in commands {
            if let Command::AddSpanner { spanner } = command {
                taken.remove(&spanner.id);
            }
        }
        let lines: Vec<(usize, Spanner)> = self
            .score
            .parts
            .iter()
            .enumerate()
            .flat_map(|(part, held)| held.spanners.iter().map(move |line| (part, *line)))
            .filter(|(_, line)| {
                matches!(
                    line.kind,
                    SpannerKind::OctaveLine { .. } | SpannerKind::TrillLine
                ) && taken.contains(&line.id)
            })
            .collect();
        if lines.is_empty() {
            return Vec::new();
        }
        let mut after = self.score.clone();
        // A batch the score refuses is left for `apply` to report.
        if after.apply_all(commands.to_vec()).is_err() {
            return Vec::new();
        }
        lines
            .into_iter()
            .filter_map(|(part, line)| followed(&self.score.parts[part], &after.parts[part], line))
            .map(|spanner| Command::AddSpanner { spanner })
            .collect()
    }

    /// The commands that take off the lines among `ids`.
    pub(super) fn lines_removed(&self, ids: &HashSet<Id>) -> Vec<Command> {
        let mut commands = Vec::new();
        for (part, held) in self.score.parts.iter().enumerate() {
            if !held.spanners.iter().any(|line| ids.contains(&line.id)) {
                continue;
            }
            for (staff, held) in held.staves.iter().enumerate() {
                let had = self.octave_lines(part, &moments(&timed(held)));
                let kept: Vec<Spanner> = had
                    .iter()
                    .filter(|line| !ids.contains(&line.id))
                    .copied()
                    .collect();
                if kept.len() < had.len() {
                    commands.extend(self.with_octave_lines(part, staff, &kept));
                }
            }
        }
        // Trill lines and glissandi move no pitch, nor does an octave line the
        // engraver does not read.
        for line in self.lines().filter(|line| ids.contains(&line.id)) {
            let removal = Command::RemoveSpanner { id: line.id };
            if !commands.contains(&removal) {
                commands.push(removal);
            }
        }
        commands
    }
}
