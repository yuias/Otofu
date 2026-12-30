//! Ties and slurs, and the repair of the ties an edit cuts.

use crate::Session;
use crate::change::needed;
use crate::keys::{notes_of, sign_context};
use crate::lines::has_octave_lines;
use crate::switches::crosses;
use otofu_drawlist::PathCommand;
use otofu_engrave::layout::{MarkKind, Source};
use otofu_engrave::{Layout, staffpos};
use otofu_model::{
    Chord, Command, Event, EventAt, Id, Note, Placement, Score, Spanner, SpannerKind,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The event after `at` in its voice: past the bar's last, the first event of
/// the voice of the same number in the next bar of the staff. No other voice
/// stands in, since a tie cannot be said to go on into it.
pub(super) fn following(score: &Score, at: EventAt) -> Option<EventAt> {
    let measures = &score.parts[at.part].staves[at.staff].measures;
    let voice = &measures[at.measure].voices[at.voice];
    if at.event + 1 < voice.events.len() {
        return Some(EventAt {
            event: at.event + 1,
            ..at
        });
    }
    let measure = at.measure + 1;
    let voices = &measures.get(measure)?.voices;
    let next = voices.iter().position(|held| held.number == voice.number)?;
    (!voices[next].events.is_empty()).then_some(EventAt {
        measure,
        voice: next,
        event: 0,
        ..at
    })
}

/// [`following`] looking back.
pub(super) fn preceding(score: &Score, at: EventAt) -> Option<EventAt> {
    if let Some(event) = at.event.checked_sub(1) {
        return Some(EventAt { event, ..at });
    }
    let measures = &score.parts[at.part].staves[at.staff].measures;
    let number = measures[at.measure].voices[at.voice].number;
    let measure = at.measure.checked_sub(1)?;
    let voices = &measures[measure].voices;
    let voice = voices.iter().position(|held| held.number == number)?;
    let event = voices[voice].events.len().checked_sub(1)?;
    Some(EventAt {
        measure,
        voice,
        event,
        ..at
    })
}

/// The ties of `after` that no longer join a chord to the one right after it,
/// or two notes of one pitch, where those they joined in `before` did. A tie is
/// judged by the ends it had, since an edit may rename them. One that did not
/// before, as a file may write it across staves or over a change of
/// instrument, stays.
fn parted_ties(before: &Score, after: &Score) -> Vec<Id> {
    fn ties(score: &Score) -> impl Iterator<Item = &Spanner> {
        score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| spanner.kind == SpannerKind::Tie)
    }
    // Whether the two are neighbours, and whether they have one pitch.
    let joined = |score: &Score, places: &HashMap<Id, EventAt>, (from, to): (Id, Id)| {
        let end = |id: Id| {
            let at = *places.get(&id)?;
            let Some(Event::Chord(chord)) = score.event(at) else {
                return None;
            };
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            let note = graces.chain(&chord.notes).find(|note| note.id == id)?;
            Some((at, note.placement))
        };
        match (end(from), end(to)) {
            (Some((from, one)), Some((to, other))) => {
                (following(score, from) == Some(to), one == other)
            }
            _ => (false, false),
        }
    };
    let had: HashMap<Id, (Id, Id)> = ties(before)
        .map(|tie| (tie.id, (tie.from, tie.to)))
        .collect();
    let (old, new) = (places(before), places(after));
    ties(after)
        .filter(|tie| {
            let ends = (tie.from, tie.to);
            let was = joined(before, &old, had.get(&tie.id).copied().unwrap_or(ends));
            let is = joined(after, &new, ends);
            was.0 && !is.0 || was.1 && !is.1
        })
        .map(|tie| tie.id)
        .collect()
}

/// The notes a tie leads to, of any pitch.
fn led_to(score: &Score) -> HashSet<Id> {
    score
        .parts
        .iter()
        .flat_map(|part| &part.spanners)
        .filter(|spanner| spanner.kind == SpannerKind::Tie)
        .map(|spanner| spanner.to)
        .collect()
}

/// Takes the ties `parted` names off `score`.
fn untie(score: &mut Score, parted: &[Id]) {
    for part in &mut score.parts {
        part.spanners
            .retain(|spanner| !parted.contains(&spanner.id));
    }
}

/// What makes `slur` dashed or plain, keeping its id and side.
fn redrawn(slur: Spanner, dashed: bool) -> [Command; 2] {
    [
        Command::RemoveSpanner { id: slur.id },
        Command::AddSpanner {
            spanner: Spanner { dashed, ..slur },
        },
    ]
}

fn chord_at(score: &Score, at: EventAt) -> Option<&Chord> {
    match score.event(at)? {
        Event::Chord(chord) => Some(chord),
        Event::Rest(_) => None,
    }
}

/// A held chord, and the notes held of it: all of them where the chord itself
/// is held.
struct HeldChord<'a> {
    at: EventAt,
    chord: &'a Chord,
    notes: Vec<&'a Note>,
}

/// Where everything a chord or rest answers to sits, graces included.
pub(super) fn places(score: &Score) -> HashMap<Id, EventAt> {
    let mut places = HashMap::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            for (measure, held) in held.measures.iter().enumerate() {
                for (voice, held) in held.voices.iter().enumerate() {
                    for (event, held) in held.events.iter().enumerate() {
                        let at = EventAt {
                            part,
                            staff,
                            measure,
                            voice,
                            event,
                        };
                        places.extend(held.ids().into_iter().map(|id| (id, at)));
                    }
                }
            }
        }
    }
    places
}

impl Session {
    /// The ties and slurs of the score.
    pub(super) fn curves(&self) -> impl Iterator<Item = &Spanner> {
        self.score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| matches!(spanner.kind, SpannerKind::Tie | SpannerKind::Slur))
    }

    /// The held chords of each voice of each staff, in score order. Grace
    /// notes and rests are left out: no curve is made to them here.
    fn held_voices(&self, ids: &[Id]) -> Vec<Vec<HeldChord<'_>>> {
        let held = self.held(ids);
        let named: HashSet<Id> = ids.iter().copied().collect();
        let picked: HashSet<Id> = held.notes.into_iter().collect();
        let places = places(&self.score);
        let mut voices: BTreeMap<_, BTreeMap<EventAt, HeldChord>> = BTreeMap::new();
        for id in held.chords {
            let Some(&at) = places.get(&id) else {
                continue;
            };
            let Some(chord) = chord_at(&self.score, at) else {
                continue;
            };
            let notes = chord
                .notes
                .iter()
                .filter(|note| named.contains(&id) || picked.contains(&note.id))
                .collect();
            // By number: a voice's index may differ from bar to bar.
            let measure = &self.score.parts[at.part].staves[at.staff].measures[at.measure];
            let voice = (at.part, at.staff, measure.voices[at.voice].number);
            voices
                .entry(voice)
                .or_default()
                .insert(at, HeldChord { at, chord, notes });
        }
        voices
            .into_values()
            .map(|chords| chords.into_values().collect())
            .collect()
    }

    /// Ties each held note to the equal note of the next held chord of its
    /// voice, or takes the ties off where every one is already there. A chord
    /// held alone in its voice reaches to the next event, or else back to the
    /// one before.
    ///
    /// No tie is made over a change of instrument, since nobody plays one note
    /// on two; one that a file has there can still be taken off.
    ///
    /// `None` where no held note has a tie or can take one.
    pub fn tie_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let score = &self.score;
        // By the note each leaves, with where it leads, and by the note it
        // arrives at.
        let mut leaving: HashMap<Id, Vec<(Id, Id)>> = HashMap::new();
        let mut arriving: HashMap<Id, Vec<Id>> = HashMap::new();
        for spanner in score.parts.iter().flat_map(|part| &part.spanners) {
            if spanner.kind == SpannerKind::Tie {
                let ends = leaving.entry(spanner.from).or_default();
                ends.push((spanner.to, spanner.id));
                arriving.entry(spanner.to).or_default().push(spanner.id);
            }
        }

        // A set, since a tie across staves can be met from both its ends.
        let mut had = BTreeSet::new();
        let mut missing: Vec<(Id, &Note)> = Vec::new();
        // The partners given a new tie, which two unisons must not share.
        let mut claimed = HashSet::new();
        for chords in self.held_voices(ids) {
            if let [only] = &chords[..] {
                let playable = |other: &EventAt| {
                    let part = &score.parts[only.at.part];
                    !crosses(part, only.at.measure, other.measure)
                };
                let next = following(score, only.at)
                    .filter(playable)
                    .and_then(|at| chord_at(score, at));
                let mut found = false;
                for &note in &only.notes {
                    if let Some(ties) = leaving.get(&note.id) {
                        had.extend(ties.iter().map(|&(_, tie)| tie));
                        found = true;
                    } else if let Some(to) =
                        next.into_iter().flat_map(|chord| &chord.notes).find(|to| {
                            to.placement == note.placement
                                && !arriving.contains_key(&to.id)
                                && claimed.insert(to.id)
                        })
                    {
                        missing.push((note.id, to));
                        found = true;
                    }
                }
                if found {
                    continue;
                }
                let previous = preceding(score, only.at)
                    .filter(playable)
                    .and_then(|at| chord_at(score, at));
                for &note in &only.notes {
                    if let Some(ties) = arriving.get(&note.id) {
                        had.extend(ties);
                    } else if let Some(from) = previous
                        .into_iter()
                        .flat_map(|chord| &chord.notes)
                        .find(|from| {
                            from.placement == note.placement
                                && !leaving.contains_key(&from.id)
                                && claimed.insert(from.id)
                        })
                    {
                        missing.push((from.id, note));
                    }
                }
            }
            for pair in chords.windows(2) {
                let (first, second) = (&pair[0], &pair[1]);
                if following(score, first.at) != Some(second.at) {
                    continue;
                }
                let part = &score.parts[first.at.part];
                let over = crosses(part, first.at.measure, second.at.measure);
                for &note in &first.notes {
                    if let Some(ties) = leaving.get(&note.id) {
                        // A tie that leads elsewhere, as to another staff, is
                        // left as it is and gets no second one beside it.
                        had.extend(
                            ties.iter()
                                .filter(|&&(to, _)| second.notes.iter().any(|held| held.id == to))
                                .map(|&(_, tie)| tie),
                        );
                    } else if let Some(&to) = second.notes.iter().find(|to| {
                        !over
                            && to.placement == note.placement
                            && !arriving.contains_key(&to.id)
                            && claimed.insert(to.id)
                    }) {
                        missing.push((note.id, to));
                    }
                }
            }
        }

        let commands: Vec<Command> = if missing.is_empty() {
            had.into_iter()
                .map(|id| Command::RemoveSpanner { id })
                .collect()
        } else {
            let ties = missing.iter().map(|&(from, to)| Command::AddSpanner {
                spanner: Spanner::new(SpannerKind::Tie, from, to.id),
            });
            // A tied note prints no sign.
            let signs = missing
                .iter()
                .filter(|(_, to)| to.accidental.is_some())
                .map(|&(_, to)| Command::SetAccidental {
                    note: to.id,
                    accidental: None,
                });
            ties.chain(signs).collect()
        };
        (!commands.is_empty()).then(|| self.mended(commands))
    }

    /// Slurs the held chords of each voice from the first to the last, or takes
    /// those slurs off where every one is already there. A dashed one among
    /// them is made plain instead. A chord held alone is slurred to the next
    /// event, or from the one before where no chord comes next.
    ///
    /// `None` where no voice has two chords to slur.
    pub fn slur_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        self.slurred(ids, false)
    }

    /// The chords a slur over the held notes joins, voice by voice.
    fn slur_ends(&self, ids: &[Id]) -> Vec<(Id, Id)> {
        let score = &self.score;
        let mut joined = Vec::new();
        for chords in self.held_voices(ids) {
            let ends = match &chords[..] {
                [] => None,
                [only] => {
                    let chord = |at: Option<EventAt>| Some(chord_at(score, at?)?.id);
                    chord(following(score, only.at))
                        .map(|next| (only.chord.id, next))
                        .or_else(|| {
                            chord(preceding(score, only.at))
                                .map(|previous| (previous, only.chord.id))
                        })
                }
                [first, .., last] => Some((first.chord.id, last.chord.id)),
            };
            joined.extend(ends);
        }
        joined
    }

    fn slurs_between(&self, from: Id, to: Id) -> impl Iterator<Item = &Spanner> {
        self.curves().filter(move |slur| {
            slur.kind == SpannerKind::Slur && slur.from == from && slur.to == to
        })
    }

    /// The held slurs, where curves alone are held.
    fn slurs_alone(&self, ids: &[Id]) -> Option<Vec<Spanner>> {
        let curves = self.held(ids).curves;
        if ids.is_empty() || !ids.iter().all(|id| curves.contains(id)) {
            return None;
        }
        let slurs = self
            .curves()
            .filter(|curve| curve.kind == SpannerKind::Slur && curves.contains(&curve.id))
            .copied()
            .collect();
        Some(slurs)
    }

    /// Adds the slurs missing over the held notes and draws those there as
    /// `dashed` says, or takes them off where all are so already.
    fn slurred(&self, ids: &[Id], dashed: bool) -> Option<Vec<Command>> {
        let mut had = BTreeSet::new();
        let mut changed = Vec::new();
        for (from, to) in self.slur_ends(ids) {
            let there: Vec<&Spanner> = self.slurs_between(from, to).collect();
            if there.is_empty() {
                let mut spanner = Spanner::new(SpannerKind::Slur, from, to);
                spanner.dashed = dashed;
                changed.push(Command::AddSpanner { spanner });
            }
            for slur in there {
                had.insert(slur.id);
                if slur.dashed != dashed {
                    changed.extend(redrawn(*slur, dashed));
                }
            }
        }

        let commands: Vec<Command> = if changed.is_empty() {
            had.into_iter()
                .map(|id| Command::RemoveSpanner { id })
                .collect()
        } else {
            changed
        };
        (!commands.is_empty()).then_some(commands)
    }

    /// [`Session::line_toggle`] for dashed slurs.
    pub(super) fn dashed_slur_toggle(&self, held: &[Source]) -> Option<Vec<Command>> {
        let ids: Vec<Id> = held.iter().map(|source| source.id).collect();
        let Some(slurs) = self.slurs_alone(&ids) else {
            return self.slurred(&ids, true);
        };
        let dashed = !slurs.iter().all(|slur| slur.dashed);
        let commands: Vec<Command> = slurs
            .into_iter()
            .filter(|slur| slur.dashed != dashed)
            .flat_map(|slur| redrawn(slur, dashed))
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// Whether the menu ticks Dashed Slur for what is held.
    pub(super) fn dashed_slurs_there(&self, held: &[Source]) -> bool {
        let ids: Vec<Id> = held.iter().map(|source| source.id).collect();
        if let Some(slurs) = self.slurs_alone(&ids) {
            return !slurs.is_empty() && slurs.iter().all(|slur| slur.dashed);
        }
        let ends = self.slur_ends(&ids);
        !ends.is_empty()
            && ends.iter().all(|&(from, to)| {
                let mut there = self.slurs_between(from, to).peekable();
                there.peek().is_some() && there.all(|slur| slur.dashed)
            })
    }

    /// The notes glissandi over the held ones join: each held note of a chord
    /// to the note the next chord of the voice has as far from the top. Of
    /// chords held together only those before the last lead on; one held alone
    /// leads to whatever comes next.
    pub(super) fn glissando_notes(&self, ids: &[Id]) -> Vec<(Id, Id)> {
        let from_top = |chord: &Chord| {
            let mut notes: Vec<&Note> = chord.notes.iter().collect();
            notes.sort_by_key(|note| std::cmp::Reverse(staffpos::diatonic(note)));
            notes.into_iter().map(|note| note.id).collect::<Vec<_>>()
        };
        let mut pairs = Vec::new();
        for chords in self.held_voices(ids) {
            let leading = match &chords[..] {
                [only] => std::slice::from_ref(only),
                [leading @ .., _] => leading,
                [] => continue,
            };
            for (index, held) in leading.iter().enumerate() {
                let next = following(&self.score, held.at);
                if chords
                    .get(index + 1)
                    .is_some_and(|then| next != Some(then.at))
                {
                    continue;
                }
                let Some(chord) = next.and_then(|at| chord_at(&self.score, at)) else {
                    continue;
                };
                let (here, there) = (from_top(held.chord), from_top(chord));
                pairs.extend(
                    here.into_iter()
                        .zip(there)
                        .filter(|(from, _)| held.notes.iter().any(|note| note.id == *from)),
                );
            }
        }
        pairs
    }

    /// Turns the held slurs and ties to the side opposite the first one's, all
    /// to the one it leaves for, as [`Session::stem_flip`] does stems.
    ///
    /// `None` where no curve is held, or the first has no side set and is not
    /// drawn to read one off.
    pub fn curve_flip(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let curves = self.held(ids).curves;
        let first = *curves.first()?;
        let below = match self.curves().find(|curve| curve.id == first)?.placement {
            Some(side) => side == Placement::Below,
            None => self.drawn_below(first)?,
        };
        let wanted = if below {
            Placement::Above
        } else {
            Placement::Below
        };
        self.siding(&curves, Some(wanted))
    }

    /// Leaves the sides of the held slurs and ties to the engraver again.
    ///
    /// `None` where no held curve has a side set.
    pub fn curve_auto(&self, ids: &[Id]) -> Option<Vec<Command>> {
        self.siding(&self.held(ids).curves, None)
    }

    /// `SetSpannerPlacement` to `placement` on each of `curves` not already there.
    fn siding(&self, curves: &[Id], placement: Option<Placement>) -> Option<Vec<Command>> {
        let there: HashMap<Id, Option<Placement>> = self
            .curves()
            .map(|curve| (curve.id, curve.placement))
            .collect();
        let commands: Vec<Command> = curves
            .iter()
            .filter(|id| there.get(id).is_some_and(|&had| had != placement))
            .map(|&spanner| Command::SetSpannerPlacement { spanner, placement })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// Whether a curve is drawn bulging downwards. Of one broken over two
    /// systems, the first half answers.
    fn drawn_below(&self, curve: Id) -> Option<bool> {
        let source = Some(Source::new(curve));
        self.layout
            .pages
            .iter()
            .flat_map(Layout::page_marks)
            .filter(|mark| mark.source == source)
            .find_map(|mark| {
                let MarkKind::Path(shape) = &mark.kind else {
                    return None;
                };
                match shape.path.commands[..] {
                    // Each control point is set off from its own end, not from
                    // the line between the two, which a steep curve crosses.
                    [
                        PathCommand::MoveTo(from),
                        PathCommand::CubicTo { control1, .. },
                        ..,
                    ] => Some(control1.y > from.y),
                    _ => None,
                }
            })
    }

    /// `commands`, and what the syllables, lines, ties and written beams they
    /// leave behind need: the beam levels are made to agree with the values, the
    /// hyphens beside a syllable that goes with its chord are put right, a line
    /// that loses an end note keeps the rest of its notes, a tie they leave
    /// over a rest or between two pitches comes off, the pitches under octave
    /// lines change so that no other note moves on the page, and the notes of a
    /// bar whose ties changed gain or lose the signs that the change makes
    /// needed or not.
    ///
    /// A batch the score refuses is not looked into past its lines, and is
    /// left for [`Session::apply`] to report.
    pub(super) fn mended(&self, mut commands: Vec<Command>) -> Vec<Command> {
        commands.extend(self.evened_beams(&commands));
        commands.extend(self.mended_hyphens(&commands));
        commands.extend(self.followed_lines(&commands, false));
        let was_tied = led_to(&self.score);
        // Spares the copy of the score where there is nothing to repair.
        let adds = commands
            .iter()
            .any(|command| matches!(command, Command::AddSpanner { .. }));
        let lined = self.score.parts.iter().any(has_octave_lines);
        if commands.is_empty() || was_tied.is_empty() && !adds && !lined {
            return commands;
        }
        let mut after = self.score.clone();
        if after.apply_all(commands.clone()).is_err() {
            return commands;
        }

        // Before the lines, which grow over a tie that they would part.
        let parted = parted_ties(&self.score, &after);
        commands.extend(parted.iter().map(|&id| Command::RemoveSpanner { id }));
        // Off the copy too, so that the notes they led to get their signs.
        untie(&mut after, &parted);
        if lined {
            let settled = self.held_in_place(&after, &commands, &HashMap::new());
            if after.apply_all(settled.clone()).is_err() {
                return commands;
            }
            commands.extend(settled);
        }
        commands.extend(self.retied_signs(&after, &was_tied));
        commands
    }

    /// [`Session::mended`]'s taking off of ties alone, for a batch that writes
    /// whole bars: it keeps every curve it is given, and settles its lines and
    /// signs itself.
    pub(super) fn untied(&self, mut commands: Vec<Command>) -> Vec<Command> {
        // Ties the batch makes are between neighbours.
        if commands.is_empty() || led_to(&self.score).is_empty() {
            return commands;
        }
        let mut after = self.score.clone();
        // A batch the score refuses is left for `apply` to report.
        if after.apply_all(commands.clone()).is_err() {
            return commands;
        }
        let parted = parted_ties(&self.score, &after);
        if parted.is_empty() {
            return commands;
        }
        let was_tied = led_to(&after);
        commands.extend(parted.iter().map(|&id| Command::RemoveSpanner { id }));
        untie(&mut after, &parted);
        commands.extend(self.retied_signs(&after, &was_tied));
        commands
    }

    /// The signs notes gain or lose where `after` ties into other notes than
    /// `was_tied`.
    fn retied_signs(&self, after: &Score, was_tied: &HashSet<Id>) -> Vec<Command> {
        let mut commands = Vec::new();
        let tied = led_to(after);
        let changed: HashSet<Id> = tied.symmetric_difference(was_tied).copied().collect();
        let now = places(after);
        let parts: BTreeSet<usize> = changed
            .iter()
            .filter_map(|id| now.get(id))
            .map(|at| at.part)
            .collect();
        let form = self.quarter_form();
        for part in parts {
            // The bars of every staff of the part, since a chord drawn on
            // another staff is read by that staff's key and notes.
            let held: Vec<Vec<_>> = (0..after.parts[part].staves.len())
                .map(|staff| sign_context(after, part, staff).1.collect())
                .collect();
            for at in 0..held.iter().map(Vec::len).max().unwrap_or(0) {
                let bar: Vec<_> = held.iter().filter_map(|staff| staff.get(at)).collect();
                let touched = bar
                    .iter()
                    .any(|held| notes_of(held.0).any(|note| changed.contains(&note.id)));
                if !touched {
                    continue;
                }
                // The same bar with the ties of before and of now, so that only
                // what the ties change is touched: what else is unsigned was so
                // before, and a courtesy sign stays.
                let signed = |ties: &HashSet<Id>| {
                    needed(
                        bar.iter().map(|(measure, key, time)| (*measure, key, time)),
                        ties,
                        form,
                    )
                };
                let (needed_before, needed_now) = (signed(was_tied), signed(&tied));
                commands.extend(
                    bar.iter()
                        .flat_map(|held| notes_of(held.0))
                        .filter_map(|note| {
                            let before = needed_before.get(&note.id).copied().flatten();
                            let now = needed_now.get(&note.id).copied().flatten();
                            let sign = match (before, now) {
                                (None, Some(needed)) => note.accidental.or(Some(needed)),
                                (Some(_), None) => None,
                                _ => note.accidental,
                            };
                            (sign != note.accidental).then_some(Command::SetAccidental {
                                note: note.id,
                                accidental: sign,
                            })
                        }),
                );
            }
        }
        commands
    }
}
