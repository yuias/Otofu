//! Lines over a run of notes, what an octave line does to the pitches under
//! it, and what keeps a line over its notes.

use crate::Session;
use otofu_engrave::layout::Source;
use otofu_model::{
    Beats, Chord, Command, Event, Id, NotePlacement, Part, Pitch, Score, Spanner, SpannerKind,
    Staff, TimeSignature,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// A line [`Session::line_toggle`] draws over what is held. Only the octave
/// lines are drawn so far: the other kinds change nothing.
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
    Trill,
    /// Pedal signs.
    Pedal,
    PedalLine,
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

    /// [`SpannerKind::OctaveLine`]'s count, for the kinds that are one.
    fn octaves(self) -> Option<i8> {
        match self {
            Self::OctaveUp => Some(1),
            Self::OctaveDown => Some(-1),
            Self::TwoOctavesUp => Some(2),
            Self::TwoOctavesDown => Some(-2),
            Self::Trill | Self::Pedal | Self::PedalLine => None,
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

/// What [`Session::line_toggle`] acts on in one staff.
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

    /// The lines held where nothing else is, by staff.
    fn held_lines(&self, ids: &[Id]) -> Option<Vec<Aim>> {
        let lines = self.held(ids).lines;
        if lines.is_empty() || !ids.iter().all(|id| lines.contains(id)) {
            return None;
        }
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
        Some(aims)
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

    fn line_aims(&self, held: &[Source]) -> Vec<Aim> {
        let ids: Vec<Id> = held.iter().map(|source| source.id).collect();
        self.held_lines(&ids)
            .unwrap_or_else(|| self.held_stretches(&ids))
    }

    /// Draws the line over what is held, or takes it off where it is already
    /// there. With such lines alone held, turns them to `kind`, or takes them
    /// off where all have it.
    ///
    /// An octave line goes over each held staff with a pitched note, from the
    /// first held chord to the last, and on over ties. It replaces the octave
    /// lines it overlaps, and no note moves on the page: the pitches do.
    ///
    /// `None` where nothing would change.
    pub fn line_toggle(&self, held: &[Source], kind: LineKind) -> Option<Vec<Command>> {
        let octaves = kind.octaves()?;
        let wanted = SpannerKind::OctaveLine { octaves };
        let turned = |line: Spanner| Spanner {
            kind: wanted,
            ..line
        };
        let aims = self.line_aims(held);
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
        (!commands.is_empty()).then_some(commands)
    }

    /// The kinds [`Session::line_toggle`] would take off: what the menu ticks.
    pub fn line_marks(&self, held: &[Source]) -> Vec<LineKind> {
        let aims = self.line_aims(held);
        LineKind::OFFERED
            .into_iter()
            .filter(|kind| {
                kind.octaves().is_some_and(|octaves| {
                    !aims.is_empty() && aims.iter().all(|aim| aim.has(octaves))
                })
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
