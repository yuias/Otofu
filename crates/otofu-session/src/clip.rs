//! Bars copied to text, and the text read back.
//!
//! A clip is a [`Score`] of just the copied staves and bars, so that
//! serialising it, its curves and `otofu_document::repair` need nothing of
//! their own.

use super::bars::{places, separate};
use super::change::{clef_from, needed};
use super::keys::{notes_of, sign_context};
use super::lines::Displacement;
use super::switches::crosses;
use super::{BarAt, BarRange, Mint, Session, prepend_directions, rehomed};
use otofu_document::{VERSION, repair};
use otofu_model::score::is_for_the_score;
use otofu_model::{
    Accidental, Beats, Clef, Command, Direction, DirectionKind, Duration, Event, Id, Key, Measure,
    MeasureAttributes, NotePlacement, Part, QuarterForm, Rest, Score, Spanner, SpannerKind, Staff,
    TimeSignature, Transpose, Voice,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::{BarEdit, BarRefusal};

#[derive(Serialize, Deserialize)]
struct Clip {
    /// `otofu_document::VERSION` of the build that copied. Also marks the text
    /// as a clip.
    #[serde(rename = "otofu-bars")]
    version: u32,
    /// Only the copied staves, in their parts, holding only the copied
    /// measures.
    score: Score,
    /// The octaves an octave line displaced notes by where they were copied,
    /// whether or not the line is copied too, so that a paste leaves each
    /// where it stood on the page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shifts: Vec<(Id, i8)>,
}

/// Marks that belong to where they were written, so a paste leaves the ones
/// already there: those for the whole score, but for an alteration such as
/// "rit.", which is copied with the passage.
fn of_the_place(directions: &[Direction]) -> Vec<Direction> {
    directions
        .iter()
        .enumerate()
        .filter(|&(index, direction)| {
            // Italic words right before their metronome mark are part of it.
            let alteration = matches!(
                direction.kind,
                DirectionKind::Words {
                    italic: true,
                    bold: false,
                    ..
                }
            ) && !directions.get(index + 1).is_some_and(|next| {
                matches!(next.kind, DirectionKind::Metronome { .. })
                    && next.offset == direction.offset
                    && next.align.is_none()
            });
            !alteration && is_for_the_score(directions, index)
        })
        .map(|(_, direction)| direction.clone())
        .collect()
}

impl Clip {
    /// Reads copied text back, in the order a `.otofu` file is read: parse,
    /// version, deserialise, repair. The text is external data, so anything
    /// that is not a clip of this build's format is [`BarRefusal::NotBars`].
    fn read(text: &str) -> Result<Self, BarRefusal> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|_| BarRefusal::NotBars)?;
        if value.get("otofu-bars").and_then(serde_json::Value::as_u64) != Some(u64::from(VERSION)) {
            return Err(BarRefusal::NotBars);
        }
        let mut clip: Self = serde_json::from_value(value).map_err(|_| BarRefusal::NotBars)?;

        let parts = &clip.score.parts;
        let mut lengths = parts
            .iter()
            .flat_map(|part| &part.staves)
            .map(|staff| staff.measures.len());
        let uniform = lengths
            .next()
            .is_some_and(|first| first > 0 && lengths.all(|len| len == first));
        // No line reaches past three octaves.
        let shifted = clip.shifts.iter().any(|(_, by)| !(-3..=3).contains(by));
        if !uniform || shifted || parts.iter().any(|part| part.staves.is_empty()) {
            return Err(BarRefusal::NotBars);
        }

        // `repair` mints from the counter, which a file does not carry, so it
        // is recovered first or a repeated id could be handed out again.
        clip.score.assign_ids();
        repair(&mut clip.score);
        Ok(clip)
    }
}

impl Session {
    /// The staves `range` takes in the view shown, as (part, staff) in score
    /// order: those between its corners, or all of them for a stacked range.
    /// A staff the layout leaves out of its systems is counted, since the
    /// bars are there to be copied all the same.
    pub(super) fn rows(&self, range: &BarRange) -> Vec<(usize, usize)> {
        let key = |bar: &BarAt| (bar.part, bar.staff);
        let top = key(&range.from).min(key(&range.to));
        let bottom = key(&range.from).max(key(&range.to));
        self.score
            .parts
            .iter()
            .enumerate()
            .filter(|(_, part)| self.engraved.parts.covers(part.id))
            .flat_map(|(at, part)| (0..part.staves.len()).map(move |staff| (at, staff)))
            .filter(|row| range.stack || (top..=bottom).contains(row))
            .collect()
    }

    /// The bars `range` covers on the staves it takes, as text another
    /// document can paste. `None` where the range is not drawn any more or the
    /// staves differ in length.
    pub fn copy_bars(&self, range: &BarRange) -> Option<String> {
        let span = self.span(range)?;
        self.even_len()?;
        let rows = self.rows(range);
        if rows.is_empty() {
            return None;
        }

        let separated = separate(&self.score, |part, staff, measure| {
            rows.contains(&(part, staff)) && span.contains(&measure)
        });
        let cut: HashSet<Id> = separated.curves.into_iter().collect();
        let directions: HashMap<Id, Vec<Direction>> = separated.directions.into_iter().collect();
        let signs: HashMap<Id, Accidental> = separated.accidentals.into_iter().collect();

        let mut parts = Vec::new();
        let mut shifts = Vec::new();
        for (part_at, held) in self.score.parts.iter().enumerate() {
            let mut staves = Vec::new();
            for (staff_at, staff) in held.staves.iter().enumerate() {
                if !rows.contains(&(part_at, staff_at)) {
                    continue;
                }
                let mut measures = staff.measures[span.clone()].to_vec();

                // The first bar states what it would have inherited, so that
                // the clip reads the same wherever it is put.
                let force = self.in_force(part_at, staff_at, span.start)?;
                let first = &mut measures[0].attributes;
                first.clef = Some(force.clef);
                first.key = Some(force.key);
                first.time = Some(force.time.clone());

                let lines = Displacement::of(&self.score, part_at, staff_at);
                let mut clef = force.clef;
                let mut time = force.time;
                for (nth, measure) in measures.iter_mut().enumerate() {
                    if let Some(stated) = &measure.attributes.time {
                        time = stated.clone();
                    }
                    // A clef equal to the one already in force says nothing.
                    match measure.attributes.clef {
                        Some(stated) if nth > 0 && stated == clef => {
                            measure.attributes.clef = None;
                        }
                        Some(stated) => clef = stated,
                        None => {}
                    }
                    let mut repeated: Vec<(Beats, Clef)> = Vec::new();
                    for (onset, change) in measure.clef_changes(&time) {
                        if change == clef {
                            repeated.push((onset, change));
                        } else {
                            clef = change;
                        }
                    }

                    for voice in &mut measure.voices {
                        let mut onset = Beats::from_integer(0);
                        for event in &mut voice.events {
                            let length = event.whole_notes(&time);
                            // Told before the cut lines go: words that opened
                            // one are not to be taken for tempo words.
                            let stays = of_the_place(event.directions());
                            if let Some(written) = directions.get(&event.id()) {
                                *event.directions_mut() = written.clone();
                            }
                            event
                                .directions_mut()
                                .retain(|direction| !stays.contains(direction));
                            if let Some(change) = event.clef_change()
                                && repeated.contains(&(onset, change))
                            {
                                *event.clef_change_mut() = None;
                            }
                            if let Event::Chord(chord) = event {
                                let graces = chord.graces.iter_mut().flat_map(|g| &mut g.notes);
                                let by = lines.at((span.start + nth, onset));
                                for note in graces.chain(&mut chord.notes) {
                                    if let Some(&sign) = signs.get(&note.id) {
                                        note.accidental = Some(sign);
                                    }
                                    if by != 0 {
                                        shifts.push((note.id, by));
                                    }
                                }
                            }
                            onset += length;
                        }
                    }

                    if measure.voices.is_empty() {
                        measure.voices.push(Voice {
                            number: 1,
                            events: vec![Event::Rest(Rest::new(Duration::Measure))],
                        });
                    }
                }
                staves.push(Staff {
                    id: staff.id,
                    measures,
                });
            }
            if staves.is_empty() {
                continue;
            }
            // A clip's first bar states no change of instrument: what plays
            // there is its part's own.
            let (transpose, instrument) = held
                .switch_at(span.start)
                .map_or((held.transpose, held.instrument), |switch| {
                    (switch.transpose, switch.instrument)
                });
            for staff in &mut staves {
                staff.measures[0].attributes.switch = None;
            }
            parts.push(Part {
                transpose,
                instrument,
                staves,
                spanners: held
                    .spanners
                    .iter()
                    .filter(|curve| !cut.contains(&curve.id))
                    .cloned()
                    .collect(),
                ..held.clone()
            });
        }

        // Groups name parts by position, which a clip no longer shares.
        let mut score = Score {
            next_id: self.score.next_id,
            parts,
            ..Score::default()
        };
        score.assign_ids();
        let clip = Clip {
            version: VERSION,
            score,
            shifts,
        };
        Some(serde_json::to_string(&clip).expect("a score is plain data"))
    }

    /// Puts the bars `text` holds over the bars from the first one `range`
    /// covers, on the staves from its top one downwards. What belongs to the
    /// place, from barlines to rehearsal marks, stays; the rest of the bars is
    /// replaced under new ids. What runs past the last bar goes in new bars,
    /// added on every staff. Where a bar's key or its transposition differs
    /// from the copy's, the notes keep their sound and the bar's accidentals
    /// are written again under the key in force there. A change of instrument
    /// stays with the bar that states it, as that bar's clef does. Each note
    /// stands on the page as it did where it was copied, and its pitch follows
    /// the octave lines over the place it comes to.
    pub fn paste_bars(&self, range: &BarRange, text: &str) -> Result<BarEdit, BarRefusal> {
        let clip = Clip::read(text)?;
        let at = self.span(range).ok_or(BarRefusal::Gone)?.start;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;

        // Staves are matched downwards from the top one selected, over every
        // staff of the view, so that a hidden one is not skipped; the clip's
        // staves past the last one there are left out.
        let top = *self.rows(range).first().ok_or(BarRefusal::Gone)?;
        let view = self.rows(&BarRange {
            stack: true,
            ..*range
        });
        let pairs: Vec<(&Staff, &Part, (usize, usize))> = clip
            .score
            .parts
            .iter()
            .flat_map(|part| part.staves.iter().map(move |staff| (staff, part)))
            .zip(view.into_iter().skip_while(|&row| row != top))
            .map(|((staff, part), row)| (staff, part, row))
            .collect();
        let count = pairs.first().map_or(0, |(staff, ..)| staff.measures.len());

        // Each bar is read under the metre and key in force where it lands;
        // bars past the end go on in the last one's. Where the key or the
        // transposition differs from the copy's, the bar is written again
        // under that key, which is what `rewrites` holds, by the interval
        // `moves` holds.
        let free = |time: &TimeSignature| matches!(time, TimeSignature::Free);
        let mut times = Vec::new();
        let mut rewrites: Vec<Vec<Option<Key>>> = Vec::new();
        let mut moves: Vec<Vec<Option<Transpose>>> = Vec::new();
        // Whether each bar of each staff is of drums, here and in the copy.
        let mut drummed: Vec<(Vec<bool>, Vec<bool>)> = Vec::new();
        for &(staff, from, (part, row)) in &pairs {
            let target = &self.score.parts[part].staves[row];
            let (copied, played) = (from.transposes(), self.score.parts[part].transposes());
            let (here, copy) = (target.drum_bars(), staff.drum_bars());
            let mut was = TimeSignature::new(4, 4);
            let mut was_key = Key::C_MAJOR;
            let entering = self.entering(part, row, at).ok_or(BarRefusal::Gone)?;
            let (mut now, mut now_key) = (entering.time, entering.key);
            let mut bars = Vec::new();
            let mut keys = Vec::new();
            let mut intervals = Vec::new();
            for (nth, bar) in staff.measures.iter().enumerate() {
                if let Some(stated) = &bar.attributes.time {
                    was = stated.clone();
                }
                if let Some(stated) = &bar.attributes.key {
                    was_key = stated.clone();
                }
                let place = target.measures.get(at + nth).map(|bar| &bar.attributes);
                if let Some(stated) = place.and_then(|bar| bar.time.as_ref()) {
                    now = stated.clone();
                }
                if let Some(stated) = place.and_then(|bar| bar.key.as_ref()) {
                    now_key = stated.clone();
                }
                if free(&was) != free(&now) || was.measure_length() != now.measure_length() {
                    return Err(BarRefusal::Metre);
                }
                bars.push(now.clone());
                // Neither a drum nor a pitch can be read as the other. The
                // clef tells them apart, since some imports write a drum staff
                // with pitched notes.
                let drums = lands_on_drums(&here, at + nth);
                if drums != copy[nth] && notes_of(bar).next().is_some() {
                    return Err(BarRefusal::Drums);
                }
                // A bar past the end plays what the last one does.
                let there = played.get(at + nth).or(played.last()).copied().flatten();
                let by = Transpose::between(copied[nth], there);
                keys.push(
                    (!drums && (by.is_some() || was_key != now_key)).then(|| now_key.clone()),
                );
                intervals.push(by);
            }
            times.push(bars);
            rewrites.push(keys);
            moves.push(intervals);
            drummed.push((here, copy));
        }

        // A note a tie leads into prints no accidental of its own when the
        // bars are written again; one whose tie was cut at the copy does.
        let continued: HashSet<Id> = clip
            .score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|curve| curve.kind == SpannerKind::Tie)
            .map(|curve| curve.to)
            .collect();

        // The bars past the end are made first, from the same ids, so that a
        // command later in the batch can name them.
        let block = at..at + count;
        let mut mint = Mint(self.score.unminted());
        let mut commands = self.blank_bars(len, block.end.saturating_sub(len), &mut mint);
        let mut added: HashMap<(usize, usize, usize), Measure> = HashMap::new();
        for command in &commands {
            if let Command::InsertMeasure { at, measures } = command {
                for (part, staves) in measures.iter().enumerate() {
                    for (row, bar) in staves.iter().enumerate() {
                        added.insert((part, row, *at), bar.clone());
                    }
                }
            }
        }

        // What crosses the block's edge goes before its bars can be replaced.
        let rows: HashSet<(usize, usize)> = pairs.iter().map(|&(.., row)| row).collect();
        commands.extend(
            separate(&self.score, |part, staff, measure| {
                !(rows.contains(&(part, staff)) && block.contains(&measure))
            })
            .into_commands(),
        );

        // Each old id with its new one and the part it was pasted into.
        let mut renamed: HashMap<Id, (Id, usize)> = HashMap::new();
        let form = self.quarter_form();
        for ((((&(staff, _, (part, row)), times), rewrites), moves), (there, copy)) in pairs
            .iter()
            .zip(&times)
            .zip(&rewrites)
            .zip(&moves)
            .zip(&drummed)
        {
            let target = &self.score.parts[part].staves[row];
            let old_bars: Vec<&Measure> = block
                .clone()
                .map(|bar| {
                    target
                        .measures
                        .get(bar)
                        .unwrap_or_else(|| &added[&(part, row, bar)])
                })
                .collect();
            // The staff keeps its own voice numbers, which tell its voices
            // from those of the staves around it.
            let copied = staff
                .measures
                .iter()
                .flat_map(|bar| &bar.voices)
                .map(|voice| voice.number)
                .min();
            let here = old_bars
                .iter()
                .find_map(|bar| bar.voices.iter().map(|voice| voice.number).min());
            let shift = match (copied, here) {
                (Some(copied), Some(here)) => i16::from(here) - i16::from(copied),
                _ => 0,
            };
            let mut clef = self.entering(part, row, at).ok_or(BarRefusal::Gone)?.clef;
            // The clef the copy was read in, as it runs over its bars.
            let mut copied_clef = Clef::TREBLE;
            for (nth, bar) in staff.measures.iter().enumerate() {
                let old = old_bars[nth];

                // Marks of the place stay at the position they were written.
                let mut marks = Vec::new();
                for voice in &old.voices {
                    let mut onset = Beats::from_integer(0);
                    for event in &voice.events {
                        let here = of_the_place(event.directions());
                        marks.extend(rehomed(here, onset, Beats::from_integer(0)));
                        onset += event.whole_notes(&times[nth]);
                    }
                }

                let mut voices = bar.voices.clone();
                // A clef change of the copy would end the drums, or start
                // them, within the bar.
                let turns = lands_on_drums(there, at + nth) != copy[nth];
                if turns {
                    for event in voices.iter_mut().flat_map(|voice| &mut voice.events) {
                        *event.clef_change_mut() = None;
                    }
                }
                if let Some(key) = &rewrites[nth] {
                    let mut written = Measure {
                        voices,
                        ..Measure::default()
                    };
                    for event in written
                        .voices
                        .iter_mut()
                        .flat_map(|voice| &mut voice.events)
                    {
                        if let Some(by) = moves[nth] {
                            for direction in event.directions_mut() {
                                if let DirectionKind::Harmony(harmony) = &mut direction.kind {
                                    *harmony = harmony.transposed(by);
                                }
                            }
                        }
                        let Event::Chord(chord) = event else {
                            continue;
                        };
                        let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
                        for note in graces.chain(&mut chord.notes) {
                            // An unpitched note has no pitch to move.
                            if let (Some(by), NotePlacement::Pitched(pitch)) =
                                (moves[nth], &mut note.placement)
                            {
                                *pitch = pitch.transposed(by, key);
                            }
                            // A reminder in brackets was for the old key.
                            note.accidental_parentheses = false;
                        }
                    }
                    written.write_accidentals(key, &times[nth], &continued, form);
                    voices = written.voices;
                }
                // The first bar keeps the clef it states: the one the copy
                // opened in is not carried. So does one where another
                // instrument starts, whose clef it is. A later bar takes the
                // copy's, or states none and reads as the bar before.
                // Which bars are of drums stays as it is here.
                let drum = lands_on_drums(there, at + nth);
                let before = (at + nth).checked_sub(1);
                let heads = before.is_some_and(|bar| lands_on_drums(there, bar) != drum);
                let other = bar.attributes.clef.map(Clef::is_percussion) == Some(!drum);
                let mut attributes = old.attributes.clone();
                if nth > 0 && attributes.switch.is_none() && !heads && !other {
                    attributes.clef = bar.attributes.clef;
                }
                let start = attributes.clef.unwrap_or(clef);
                let changes = if turns {
                    Vec::new()
                } else {
                    bar.clef_changes(&times[nth])
                };
                copied_clef = bar.attributes.clef.unwrap_or(copied_clef);
                let copied_changes = bar.clef_changes(&times[nth]);
                for voice in &mut voices {
                    let number = i16::from(voice.number) + shift;
                    voice.number = u8::try_from(number).unwrap_or(u8::MAX);
                    let mut onset = Beats::from_integer(0);
                    for event in &mut voice.events {
                        let length = event.whole_notes(&times[nth]);
                        // A rest's place is a pitch, which another clef would
                        // put somewhere else on the staff.
                        if let Event::Rest(rest) = event
                            && clef_from(copied_clef, &copied_changes, onset)
                                != clef_from(start, &changes, onset)
                        {
                            rest.position = None;
                        }
                        onset += length;
                        for (was, now) in mint.renew(event) {
                            renamed.insert(was, (now, part));
                        }
                    }
                }
                if let Some(voice) = voices.iter_mut().find(|voice| !voice.events.is_empty()) {
                    prepend_directions(&mut voice.events, &marks);
                }
                commands.push(Command::SetVoices {
                    measure: old.id,
                    voices,
                });
                // How the bar prints goes with its notes.
                if bar.style != old.style {
                    commands.push(Command::SetBarStyle {
                        measure: old.id,
                        style: bar.style,
                    });
                }

                if attributes != old.attributes {
                    commands.push(Command::SetAttributes {
                        measure: old.id,
                        attributes,
                    });
                }
                clef = changes.last().map_or(start, |&(_, change)| change);
                copied_clef = copied_changes
                    .last()
                    .map_or(copied_clef, |&(_, change)| change);
            }

            // The bar after the block read the clef the old bars left, which
            // it keeps unless it states one.
            if let Some(next) = target.measures.get(block.end) {
                let was = self
                    .entering(part, row, block.end)
                    .ok_or(BarRefusal::Gone)?
                    .clef;
                if clef != was && next.attributes.clef.is_none() {
                    commands.push(Command::SetAttributes {
                        measure: next.id,
                        attributes: MeasureAttributes {
                            clef: Some(was),
                            ..next.attributes.clone()
                        },
                    });
                }
            }
        }

        // A curve needs both its ends pasted into one part. A tie the copy had
        // over a change of instrument, as a file may, joins nothing: nobody
        // plays one note on two.
        let bars = places(&clip.score);
        let over_a_change = |curve: &Spanner| {
            curve.kind == SpannerKind::Tie
                && bars
                    .get(&curve.from)
                    .zip(bars.get(&curve.to))
                    .is_some_and(|(from, to)| {
                        crosses(&clip.score.parts[from.part], from.measure, to.measure)
                    })
        };
        for curve in clip.score.parts.iter().flat_map(|part| &part.spanners) {
            if let (Some(&(from, a)), Some(&(to, b))) =
                (renamed.get(&curve.from), renamed.get(&curve.to))
                && a == b
                && !over_a_change(curve)
            {
                commands.push(Command::AddSpanner {
                    spanner: Spanner {
                        id: mint.id(),
                        from,
                        to,
                        ..*curve
                    },
                });
            }
        }

        let rewritten: Vec<(usize, usize, usize)> = pairs
            .iter()
            .zip(&rewrites)
            .flat_map(|(&(.., (part, row)), keys)| {
                let keys = keys.iter().enumerate().filter(|(_, key)| key.is_some());
                keys.map(move |(nth, _)| (part, at + nth, row))
            })
            .collect();
        commands.extend(self.crossed_signs(&commands, &rewritten, form));

        let shifts: HashMap<Id, i8> = clip.shifts.iter().copied().collect();
        let carried: HashMap<Id, i8> = renamed
            .iter()
            .map(|(was, &(now, _))| (now, shifts.get(was).copied().unwrap_or(0)))
            .collect();

        let corner = |(part, staff), measure| BarAt {
            part,
            staff,
            measure,
        };
        let (first, last) = (pairs[0].2, pairs[pairs.len() - 1].2);
        Ok(BarEdit {
            commands: self.bars_with_lines(commands, &carried),
            select: Some(BarRange {
                from: corner(first, at),
                to: corner(last, block.end - 1),
                stack: false,
            }),
        })
    }
}

/// Whether the bar at `bar` of a staff with `drums` is of drums, one past its
/// end being as the last.
fn lands_on_drums(drums: &[bool], bar: usize) -> bool {
    drums.get(bar).or(drums.last()) == Some(&true)
}

impl Session {
    /// What puts right the signs of bars that were written one staff at a time,
    /// which is not how a chord drawn on another staff is read. `bars` names
    /// each by part, bar and staff, as they stand once `commands` are applied.
    fn crossed_signs(
        &self,
        commands: &[Command],
        bars: &[(usize, usize, usize)],
        form: QuarterForm,
    ) -> Vec<Command> {
        if bars.is_empty() {
            return Vec::new();
        }
        let mut after = self.score.clone();
        if after.apply_all(commands.to_vec()).is_err() {
            return Vec::new();
        }
        let mut signs = Vec::new();
        for &(part, bar, row) in bars {
            let held: Vec<_> = (0..after.parts[part].staves.len())
                .filter_map(|staff| sign_context(&after, part, staff).1.nth(bar))
                .collect();
            let crosses = held
                .iter()
                .flat_map(|(measure, _, _)| &measure.voices)
                .flat_map(|voice| &voice.events)
                .any(|event| match event {
                    Event::Chord(chord) => {
                        chord.staff_shift != 0
                            || chord.graces.iter().any(|grace| grace.staff_shift != 0)
                    }
                    Event::Rest(_) => false,
                });
            if !crosses {
                continue;
            }
            let now = needed(
                held.iter()
                    .map(|(measure, key, time)| (*measure, key, time)),
                &after.parts[part].tied_to(),
                form,
            );
            signs.extend(notes_of(held[row].0).filter_map(|note| {
                let sign = now.get(&note.id).copied().flatten();
                (sign != note.accidental).then_some(Command::SetAccidental {
                    note: note.id,
                    accidental: sign,
                })
            }));
        }
        signs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::View;
    use otofu_document::{Document, lint};
    use otofu_engrave::EngraveOptions;
    use otofu_font::{NominalText, SmuflFont};
    use otofu_model::{
        Chord, Enclosure, Hairpin, Key, Measure, NoteValue, Pitch, Spanner, SpannerKind, Step,
        TimeSignature,
    };

    macro_rules! session_or_skip {
        ($score:expr) => {{
            let Some(assets) = otofu_font::assets_dir() else {
                eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
                return;
            };
            let font = SmuflFont::load_bravura(&assets).expect("assets are there but unreadable");
            Session::open(
                Document::new($score, EngraveOptions::default()),
                font,
                Box::new(NominalText),
            )
        }};
    }

    fn pitch(step: Step, alter: i8) -> Pitch {
        Pitch::new(step, alter, 4)
    }

    fn whole(pitch: Pitch) -> Event {
        Event::Chord(Chord::single(pitch, Duration::new(NoteValue::Whole)))
    }

    /// A bar holding one whole note in voice 1.
    fn played(number: u32) -> Measure {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(whole(pitch(Step::C, 0)));
        measure.voices.push(voice);
        measure
    }

    fn bars(count: u32) -> Vec<Measure> {
        (1..=count).map(played).collect()
    }

    /// One part per entry, each with one staff.
    fn parts_of(staves: Vec<Vec<Measure>>) -> Score {
        let mut score = Score {
            parts: staves
                .into_iter()
                .map(|measures| Part {
                    staves: vec![Staff::new(measures)],
                    ..Part::default()
                })
                .collect(),
            ..Score::default()
        };
        score.assign_ids();
        score
    }

    fn range(part: usize, staff: usize, first: usize, last: usize) -> BarRange {
        let at = |measure| BarAt {
            part,
            staff,
            measure,
        };
        BarRange {
            from: at(first),
            to: at(last),
            stack: false,
        }
    }

    fn read(text: &str) -> Score {
        Clip::read(text).expect("the text is a clip").score
    }

    fn events(measure: &Measure) -> Vec<&Event> {
        measure
            .voices
            .iter()
            .flat_map(|voice| &voice.events)
            .collect()
    }

    #[test]
    fn clip_states_what_was_in_force() {
        let mut staff = bars(7);
        staff[0].attributes.key = Some(Key::Fifths(1));
        staff[0].attributes.time = Some(TimeSignature::new(3, 4));
        // The clef changes inside bar 1, and bar 2 does not state it.
        *staff[1].voices[0].events[0].clef_change_mut() = Some(Clef::BASS);
        // Bar 3 states the clef already in force, bar 4 changes it, bar 5
        // changes it back inside the bar and bar 6 repeats that.
        staff[3].attributes.clef = Some(Clef::BASS);
        staff[4].attributes.clef = Some(Clef::TREBLE);
        *staff[5].voices[0].events[0].clef_change_mut() = Some(Clef::TREBLE);
        let session = session_or_skip!(parts_of(vec![staff]));

        let text = session
            .copy_bars(&range(0, 0, 2, 5))
            .expect("bars are drawn");
        let clip = read(&text);
        let copied = &clip.parts[0].staves[0].measures;

        assert_eq!(copied.len(), 4);
        let first = &copied[0].attributes;
        assert_eq!(first.clef, Some(Clef::BASS));
        assert_eq!(first.key, Some(Key::Fifths(1)));
        assert_eq!(first.time, Some(TimeSignature::new(3, 4)));
        assert_eq!(copied[1].attributes.clef, None);
        assert_eq!(copied[2].attributes.clef, Some(Clef::TREBLE));
        assert_eq!(copied[3].attributes.clef, None);
        assert_eq!(events(&copied[3])[0].clef_change(), None);
        assert!(lint(&clip).is_empty());
    }

    #[test]
    fn clip_keeps_curves_inside_and_drops_cut_ones() {
        let mut score = parts_of(vec![bars(5)]);
        // A second staff below the first, in the same part, and F sharp in the
        // first two bars of the first.
        score.parts[0].staves.push(Staff::new(bars(5)));
        for bar in [0, 1] {
            score.parts[0].staves[0].measures[bar].voices[0].events =
                vec![whole(pitch(Step::F, 1))];
        }
        score.assign_ids();

        let chord = |staff: usize, bar: usize| {
            score.parts[0].staves[staff].measures[bar].voices[0].events[0].id()
        };
        let slur = |from, to| Spanner::new(SpannerKind::Slur, from, to);
        let note = |bar: usize| match &score.parts[0].staves[0].measures[bar].voices[0].events[0] {
            Event::Chord(chord) => chord.notes[0].id,
            Event::Rest(_) => unreachable!("the bar holds a chord"),
        };
        let spanners = vec![
            slur(chord(0, 1), chord(0, 2)),
            // Runs out of the copy, and to a staff that is not in it.
            slur(chord(0, 2), chord(0, 4)),
            slur(chord(0, 1), chord(1, 1)),
            // Carries the sharp into the copy from the bar before it.
            Spanner::new(SpannerKind::Tie, note(0), note(1)),
        ];
        score.parts[0].spanners = spanners;
        score.assign_ids();

        // A hairpin opened in the copy and closed after it.
        let hairpin = |kind| Direction {
            kind,
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        };
        let open = DirectionKind::HairpinStart {
            number: 1,
            shape: Hairpin::Crescendo,
        };
        let close = DirectionKind::HairpinStop { number: 1 };
        for (bar, kind) in [(2, open), (4, close)] {
            score.parts[0].staves[0].measures[bar].voices[0].events[0]
                .directions_mut()
                .push(hairpin(kind));
        }
        let session = session_or_skip!(score);

        let text = session
            .copy_bars(&range(0, 0, 1, 3))
            .expect("bars are drawn");
        let clip = read(&text);

        assert_eq!(clip.parts.len(), 1);
        assert_eq!(clip.parts[0].staves.len(), 1);
        let kept: Vec<_> = clip.parts[0].spanners.iter().map(|c| c.kind).collect();
        assert_eq!(kept, [SpannerKind::Slur]);
        let copied = &clip.parts[0].staves[0].measures;
        assert!(events(&copied[1])[0].directions().is_empty());
        // The sharp the tie carried over is printed now that it is cut.
        let Event::Chord(first) = events(&copied[0])[0] else {
            unreachable!("the bar holds a chord");
        };
        assert_eq!(first.notes[0].accidental, Some(Accidental::Sharp));
        assert!(lint(&clip).is_empty());
    }

    #[test]
    fn clip_takes_hidden_staves_between_the_corners() {
        let mut middle = bars(4);
        for measure in &mut middle {
            measure.hidden_in_source = true;
            measure.voices.clear();
        }
        let session = session_or_skip!(parts_of(vec![bars(4), middle, bars(4), bars(4)]));
        let top_to_third = range(0, 0, 1, 2);
        let top_to_third = BarRange {
            to: BarAt {
                part: 2,
                ..top_to_third.to
            },
            ..top_to_third
        };

        // The layout leaves the empty staff out, so the selection never
        // reaches it, and the copy still has it between its neighbours.
        let drawn: HashSet<_> = session
            .covered(&top_to_third)
            .iter()
            .map(|bar| bar.staff.part)
            .collect();
        assert_eq!(drawn, HashSet::from([0, 2]));
        let clip = read(&session.copy_bars(&top_to_third).expect("bars are drawn"));
        assert_eq!(clip.parts.len(), 3);
        assert!(
            clip.parts
                .iter()
                .all(|part| part.staves[0].measures.len() == 2)
        );
        // The bars it holds are rests, since nothing was written in them.
        assert!(matches!(
            events(&clip.parts[1].staves[0].measures[0])[..],
            [Event::Rest(_)]
        ));

        // Showing one part takes its staves alone, whatever else is selected.
        let mut part_view = session;
        let id = part_view.score().parts[3].id;
        part_view.set_view(View::Part(id)).expect("the part exists");
        let mut all = range(3, 0, 0, 3);
        all.stack = true;
        let clip = read(&part_view.copy_bars(&all).expect("bars are drawn"));
        assert_eq!(clip.parts.len(), 1);
        assert_eq!(clip.parts[0].id, id);
        assert_eq!(clip.parts[0].staves[0].measures.len(), 4);
    }

    #[test]
    fn clip_leaves_marks_of_the_place() {
        let mark = |kind| Direction {
            kind,
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        };
        let kept = DirectionKind::Dynamic("p".to_owned());
        let mut staff = bars(2);
        staff[0].voices[0].events[0].directions_mut().extend([
            mark(DirectionKind::Rehearsal {
                text: "A".to_owned(),
                enclosure: Enclosure::Rectangle,
            }),
            mark(DirectionKind::Metronome {
                beat: NoteValue::Quarter,
                dots: 0,
                per_minute: "96".to_owned(),
                parentheses: false,
            }),
            mark(DirectionKind::Segno),
            mark(kept.clone()),
            mark(DirectionKind::Coda),
        ]);
        let session = session_or_skip!(parts_of(vec![staff]));

        let clip = read(
            &session
                .copy_bars(&range(0, 0, 0, 1))
                .expect("bars are drawn"),
        );

        let copied = &clip.parts[0].staves[0].measures[0];
        let marks: Vec<_> = events(copied)[0]
            .directions()
            .iter()
            .map(|d| &d.kind)
            .collect();
        assert_eq!(marks, [&kept]);
    }

    #[test]
    fn clip_refuses_other_text_and_versions() {
        let session = session_or_skip!(parts_of(vec![bars(3)]));
        let text = session
            .copy_bars(&range(0, 0, 0, 1))
            .expect("bars are drawn");
        assert!(Clip::read(&text).is_ok());

        let value: serde_json::Value = serde_json::from_str(&text).expect("it is JSON");
        let changed = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut other = value.clone();
            edit(&mut other);
            other.to_string()
        };
        let version = u64::from(VERSION);
        let refused = [
            String::new(),
            "bars".to_owned(),
            "[]".to_owned(),
            "null".to_owned(),
            "{\"otofu-bars\":".to_owned(),
            text[..text.len() / 2].to_owned(),
            // A whole document, which is not a copy of bars.
            Document::new(session.score().clone(), EngraveOptions::default()).to_json(),
            changed(&|clip| clip["otofu-bars"] = (version + 1).into()),
            changed(&|clip| clip["otofu-bars"] = (version - 1).into()),
            changed(&|clip| clip["otofu-bars"] = version.to_string().into()),
            changed(&|clip| {
                clip.as_object_mut()
                    .expect("an object")
                    .remove("otofu-bars");
            }),
            changed(&|clip| clip["score"] = serde_json::Value::Null),
            // Staves of different lengths, an empty one, and none at all.
            changed(&|clip| {
                let part = clip["score"]["parts"][0].clone();
                clip["score"]["parts"]
                    .as_array_mut()
                    .expect("parts")
                    .push(part);
                clip["score"]["parts"][1]["staves"][0]["measures"]
                    .as_array_mut()
                    .expect("measures")
                    .pop();
            }),
            changed(&|clip| {
                clip["score"]["parts"][0]["staves"][0]["measures"] = Vec::<u8>::new().into()
            }),
            changed(&|clip| clip["score"]["parts"][0]["staves"] = Vec::<u8>::new().into()),
            changed(&|clip| clip["score"]["parts"] = Vec::<u8>::new().into()),
        ];
        for text in refused {
            assert_eq!(
                Clip::read(&text).err(),
                Some(BarRefusal::NotBars),
                "{}",
                text.chars().take(80).collect::<String>()
            );
        }
    }

    #[test]
    fn clip_repairs_an_empty_chord() {
        let session = session_or_skip!(parts_of(vec![bars(3)]));
        let text = session
            .copy_bars(&range(0, 0, 0, 2))
            .expect("bars are drawn");
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("it is JSON");
        let bars = &mut value["score"]["parts"][0]["staves"][0]["measures"];

        // A chord with no notes, a note id used twice, and a curve to nothing.
        let held = bars[0]["voices"][0]["events"][0]["Chord"]["id"].clone();
        bars[0]["voices"][0]["events"][0]["Chord"]["notes"] = Vec::<u8>::new().into();
        let twice = bars[1]["voices"][0]["events"][0]["Chord"]["id"].clone();
        bars[2]["voices"][0]["events"][0]["Chord"]["id"] = twice;
        value["score"]["parts"][0]["spanners"] = serde_json::json!([
            {"id": 888_888, "kind": "Slur", "from": held, "to": 999_999}
        ]);

        let clip = read(&value.to_string());

        let measures = &clip.parts[0].staves[0].measures;
        assert!(matches!(events(&measures[0])[..], [Event::Rest(_)]));
        assert!(clip.parts[0].spanners.is_empty());
        assert_ne!(events(&measures[1])[0].id(), events(&measures[2])[0].id());
        assert!(lint(&clip).is_empty());
    }
}
