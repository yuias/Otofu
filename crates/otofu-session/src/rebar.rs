//! Changing the metre of selected bars, which divides their music again.
//!
//! The old bars are read as one timeline for each voice of each staff, in whole
//! notes from where the first starts ([`lay`]), and the new barlines cut it
//! ([`Grid`], [`cut`]). What no single event answers for, which is clefs,
//! directions and silence, is then settled on the new bars. One
//! `ReplaceMeasures` writes the lot, since a command for each bar or event
//! would walk the score each time.
//!
//! Before the cut, notes tied over an old barline are joined again where one
//! value writes them ([`join`]), so that going back to a metre does not leave
//! its notes in the pieces the other one made.
//!
//! Free time states no length, so going into it keeps every bar, with the
//! beams the metre drew written out, and leaving it always divides.
//!
//! The division starts afresh with each stretch: at what has to stay on a
//! barline, such as a repeat sign or a change of key or instrument. A pickup is
//! left as it is. Within a stretch every moment keeps its distance from where it
//! starts.
//! Bars without a note stay one for one and take the new length where they end
//! the score, or where none of the run has a note.

use super::bars::stronger;
use super::beaming::write_drawn_beams;
use super::change::{needed, range_end, resign, restate};
use super::insert::{
    chord_spelling, compound_beat, is_absorbable, parts_blocks, pieces, written_rests,
};
use super::keys::notes_of;
use super::{
    BarEdit, BarRange, BarRefusal, InForce, Mint, Session, filled_value, is_spacer,
    is_tuplet_member, rehomed,
};
use otofu_model::{
    Barline, Beats, Clef, Command, Direction, DirectionKind, Duration, Event, Id, Key, Measure,
    MeasureAttributes, Rest, Spanner, SpannerKind, TimeSignature, Voice,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// An event of a voice, on the run's timeline.
pub(super) struct Item {
    /// The old bar it comes from, counted within the run.
    pub(super) bar: usize,
    pub(super) at: Beats,
    pub(super) length: Beats,
    pub(super) event: Event,
}

/// One voice of a staff over the whole run.
struct Line {
    number: u8,
    items: Vec<Item>,
}

/// One voice of a new bar, each event with where it starts in the bar.
struct Held {
    number: u8,
    events: Vec<(Beats, Event)>,
}

impl Held {
    /// Where its last event ends.
    fn end(&self, time: &TimeSignature) -> Beats {
        self.events
            .last()
            .map_or_else(Beats::default, |(at, event)| *at + event.whole_notes(time))
    }
}

/// Where the barlines of a run stand, old and new, from where it starts.
struct Grid {
    /// Where each old bar starts, then where the run ends.
    starts: Vec<Beats>,
    /// How long each old bar lasts, which is short of the next start where it
    /// is filled out to a barline.
    lengths: Vec<Beats>,
    /// Where each new bar starts, then where the last ends.
    edges: Vec<Beats>,
    /// For each stretch, which the division starts afresh with, its old bars
    /// and the new ones they make.
    stretches: Vec<(Range<usize>, Range<usize>)>,
    time: TimeSignature,
    /// The length of a full new bar.
    full: Beats,
    /// How many old bars at the start stay as written: the pickup, if there is
    /// one.
    kept: usize,
}

impl Grid {
    /// `stretches` cover the old bars in order. The one ending before the old
    /// bar `filled` has its last new bar made full.
    fn new(
        lengths: Vec<Beats>,
        stretches: Vec<Range<usize>>,
        filled: Option<usize>,
        kept: usize,
        time: TimeSignature,
    ) -> Self {
        let full = time.measure_length();
        let mut starts = vec![Beats::default()];
        let mut edges = vec![Beats::default()];
        let stretches = stretches
            .into_iter()
            .map(|old| {
                let first = edges.len() - 1;
                let mut at = edges[first];
                let mut end = at;
                for &length in &lengths[old.clone()] {
                    end += length;
                    starts.push(end);
                }
                while at < end {
                    at = (at + full).min(end);
                    edges.push(at);
                }
                if filled == Some(old.end) {
                    let last = edges.len() - 1;
                    edges[last] = edges[last - 1] + full;
                    starts[old.end] = edges[last];
                }
                (old, first..edges.len() - 1)
            })
            .collect();
        Self {
            starts,
            lengths,
            edges,
            stretches,
            time,
            full,
            kept,
        }
    }

    /// The old bar a moment falls in; the last one past the end.
    fn old_at(&self, at: Beats) -> usize {
        self.starts[..self.starts.len() - 1]
            .partition_point(|&start| start <= at)
            .saturating_sub(1)
    }

    fn bars(&self) -> usize {
        self.edges.len() - 1
    }

    fn length(&self, bar: usize) -> Beats {
        self.edges[bar + 1] - self.edges[bar]
    }

    /// The new bar a moment falls in; the last one past the end.
    fn bar_of(&self, at: Beats) -> usize {
        self.edges[..self.bars()]
            .partition_point(|&edge| edge <= at)
            .saturating_sub(1)
    }

    /// Whether a new barline lies inside `from..to`.
    fn crosses(&self, from: Beats, to: Beats) -> bool {
        let bar = self.bar_of(from);
        bar + 1 < self.bars() && to > self.edges[bar + 1]
    }
}

/// The directions of an old event, to go where their moments are now.
struct Carried {
    at: Beats,
    /// Where its old bar starts and ends.
    from: Beats,
    to: Beats,
    /// The events it was written as, in order.
    pieces: Vec<Id>,
    directions: Vec<Direction>,
}

/// What splitting and joining the notes of a part does to its curves.
#[derive(Default)]
struct Splits {
    /// The chords and notes joined into an earlier one, with what they are now.
    joined: HashMap<Id, Id>,
    /// The last piece of each chord and note that was split.
    last: HashMap<Id, Id>,
    /// The notes the pieces are tied across.
    ties: Vec<(Id, Id)>,
}

/// The curves of a part by what they name: the kind, whether the curve starts
/// there, and the other end.
pub(super) type Ends = HashMap<Id, Vec<(SpannerKind, bool, Id)>>;

pub(super) fn named(ends: &Ends, id: Id) -> &[(SpannerKind, bool, Id)] {
    ends.get(&id).map_or(&[], Vec::as_slice)
}

/// A staff of the score, with what stands on its old bars.
pub(super) struct Source<'a> {
    pub(super) part: usize,
    /// The old bars of the run.
    pub(super) old: &'a [Measure],
    /// The metre of each.
    pub(super) times: Vec<TimeSignature>,
    /// What the first one inherits.
    pub(super) entering: InForce,
}

/// A staff as the division leaves it.
struct Divided {
    bars: Vec<Measure>,
    /// A clef that now takes effect after the last of them.
    past: Option<Clef>,
}

impl Session {
    /// Writes what makes `time` hold over the bars of `span`, or from its one
    /// bar up to the next change of metre, and divides their music by it.
    pub(super) fn change_time(
        &self,
        range: &BarRange,
        span: &Range<usize>,
        len: usize,
        time: TimeSignature,
    ) -> Result<BarEdit, BarRefusal> {
        let a = span.start;
        let staves: Vec<(usize, usize)> = self
            .score
            .parts
            .iter()
            .enumerate()
            .flat_map(|(part, held)| (0..held.staves.len()).map(move |staff| (part, staff)))
            .collect();
        let measures = |(part, staff): (usize, usize)| &self.score.parts[part].staves[staff];
        let entering = |at: usize| -> Result<Vec<InForce>, BarRefusal> {
            staves
                .iter()
                .map(|&(part, staff)| self.entering(part, staff, at).ok_or(BarRefusal::Gone))
                .collect()
        };
        // What each staff has in force after the first bar, which a later bar
        // has to differ from to change it.
        let running = entering(a + 1)?;
        let (b, _) = range_end(span, len, |at| {
            staves
                .iter()
                .zip(&running)
                .any(|(&row, force)| {
                    let stated = measures(row).measures[at].attributes.time.as_ref();
                    stated.is_some_and(|stated| *stated != force.time)
                })
                .then_some(Beats::default())
        });

        let after = entering(b)?;
        let sources: Vec<Source> = staves
            .iter()
            .zip(entering(a)?)
            .map(|(&row, entering)| {
                let old = &measures(row).measures[a..b];
                let mut metre = entering.time.clone();
                let times = old
                    .iter()
                    .map(|bar| {
                        if let Some(stated) = &bar.attributes.time {
                            metre = stated.clone();
                        }
                        metre.clone()
                    })
                    .collect();
                Source {
                    part: row.0,
                    old,
                    times,
                    entering,
                }
            })
            .collect();
        let mut metres = sources.iter().flat_map(|source| &source.times);
        let full = time.measure_length();
        // Bars of the right length stay, and only say so, as all do in free
        // time. A free bar is never of the right length, whatever it holds.
        let kept = time == TimeSignature::Free
            || metres.all(|metre| *metre != TimeSignature::Free && metre.measure_length() == full);
        let mut mint = Mint(self.score.unminted());
        let mut spanners: Vec<Vec<Spanner>> = self
            .score
            .parts
            .iter()
            .map(|part| part.spanners.clone())
            .collect();
        let (mut divided, grid) = if kept {
            let divided = sources
                .iter()
                .map(|source| {
                    let mut bars = source.old.to_vec();
                    for (bar, metre) in bars.iter_mut().zip(&source.times) {
                        if time == TimeSignature::Free {
                            write_drawn_beams(bar, metre);
                        // Another symbol beams nothing anew.
                        } else if metre.clone().with_symbol(time.symbol()) != time {
                            clear_beams(bar);
                        }
                    }
                    Divided { bars, past: None }
                })
                .collect();
            (divided, None)
        } else {
            let (divided, grid) =
                self.divide(&sources, a, b == len, &time, &mut mint, &mut spanners)?;
            (divided, Some(grid))
        };

        // The metre as each staff states it, on the new bars and the one after.
        let count = divided.first().map_or(0, |staff| staff.bars.len());
        let field: fn(&mut MeasureAttributes) -> &mut Option<TimeSignature> =
            |attributes| &mut attributes.time;
        let mut cuts = BTreeSet::new();
        for ((&row, staff), (source, after)) in staves
            .iter()
            .zip(&mut divided)
            .zip(sources.iter().zip(&after))
        {
            let held = &measures(row).measures;
            if let Some(next) = held.get(b) {
                let mut next = next.clone();
                if let Some(clef) = staff.past
                    && next.attributes.clef.is_none()
                    && next
                        .clef_changes(&after.time)
                        .first()
                        .is_none_or(|&(at, _)| at != Beats::default())
                {
                    next.attributes.clef = Some(clef);
                }
                if let Some(grid) = &grid {
                    // What stood after the last new barline waits for this one.
                    let last = grid.edges[grid.bars() - 1];
                    for (old, _) in source
                        .old
                        .iter()
                        .zip(&grid.starts)
                        .filter(|&(_, &at)| at > last)
                    {
                        // This bar is not divided anew, so its own `Never`
                        // stays unless a break lands on it.
                        next.system_break =
                            stronger(next.system_break, old.system_break).or(next.system_break);
                        next.part_break =
                            stronger(next.part_break, old.part_break).or(next.part_break);
                        next.staff_size = next.staff_size.or(old.staff_size);
                    }
                    for (start, bar) in held[..b].iter().enumerate() {
                        let end = start + bar.multiple_rest.unwrap_or(0) as usize;
                        if end > b {
                            next.multiple_rest = Some((end - b) as u32);
                        }
                    }
                }
                staff.bars.push(next);
            } else if let (Some(clef), Some(last)) = (staff.past, staff.bars.last_mut()) {
                last.closing_clef = last.closing_clef.or(Some(clef));
            }

            let opening = (a > 0).then_some(&source.entering.time);
            restate(
                &mut staff.bars,
                count,
                &time,
                opening,
                Some(&after.time),
                field,
            );
            // A metre newly written or taken away is no longer hidden.
            for (new, old) in staff.bars[..count].iter_mut().zip(source.old) {
                if new.attributes.time != old.attributes.time {
                    new.attributes.time_hidden = false;
                }
            }
            if let (Some(new), Some(old)) = (staff.bars.get_mut(count), held.get(b))
                && new.attributes.time != old.attributes.time
            {
                new.attributes.time_hidden = false;
            }
            for (at, (new, old)) in (a..).zip(staff.bars.iter().zip(&held[a..])) {
                if new.attributes.time.is_some() && new.attributes.time != old.attributes.time {
                    cuts.insert(at);
                }
            }
        }

        let next_changes = staves.iter().zip(&divided).any(|(&row, staff)| {
            matches!(
                (staff.bars.get(count), measures(row).measures.get(b)),
                (Some(new), Some(old)) if new != old
            )
        });
        let unchanged = !next_changes
            && count == b - a
            && sources
                .iter()
                .zip(&divided)
                .all(|(source, staff)| staff.bars[..count] == *source.old);
        if unchanged {
            return Ok(BarEdit {
                commands: Vec::new(),
                select: Some(*range),
            });
        }

        // How far the numbers of the bars after move: by the bars gained, and
        // by one more where a first bar numbered as a pickup is one no longer.
        let number = |bars: &[Measure]| bars.first().map_or(0, |bar| i64::from(bar.number));
        let renumbered = divided
            .first()
            .zip(sources.first())
            .map_or(0, |(staff, source)| {
                number(&staff.bars) - number(source.old)
            });
        let by = count as i64 - (b - a) as i64 + renumbered;
        let removed = b - a + usize::from(next_changes);
        let added = count + usize::from(next_changes);
        let mut rows = divided.into_iter().map(|mut staff| {
            staff.bars.truncate(added);
            staff.bars
        });
        let replace = Command::ReplaceMeasures {
            at: a,
            removed,
            measures: self
                .score
                .parts
                .iter()
                .map(|part| rows.by_ref().take(part.staves.len()).collect())
                .collect(),
            spanners,
        };

        let mut commands = Vec::new();
        let Some(grid) = grid else {
            commands.push(replace);
            commands.extend(self.split_rests(&cuts.into_iter().collect::<Vec<_>>()));
            return Ok(BarEdit {
                commands,
                select: Some(*range),
            });
        };
        // A declared rest running into the bars ends before them. These name
        // bars the replacement leaves alone.
        for &row in &staves {
            for (start, bar) in measures(row).measures[..a].iter().enumerate() {
                if start + bar.multiple_rest.unwrap_or(0) as usize > a {
                    commands.push(Command::SetMultipleRest {
                        measure: bar.id,
                        count: Some((a - start) as u32),
                    });
                }
            }
        }
        commands.push(replace);

        // The bars after count on, until the source starts counting again.
        if by != 0
            && b < len
            && let Some(&first) = staves.first()
        {
            let numbers = &measures(first).measures;
            let stop = (b.max(1)..len)
                .find(|&at| numbers[at].number < numbers[at - 1].number)
                .unwrap_or(len);
            let fits = staves.iter().all(|&row| {
                measures(row).measures[b..stop]
                    .iter()
                    .all(|bar| i64::from(bar.number) + by >= 0)
            });
            if stop > b && fits {
                commands.push(Command::ShiftMeasureNumbers {
                    from: a + count,
                    to: a + count + (stop - b),
                    by: by as i32,
                });
            }
        }

        // One selected bar gives the first new one, and several the new ones
        // that begin before their old end.
        let last = if span.len() == 1 {
            a
        } else {
            let end = grid.starts[span.end - a];
            a + grid.edges[..grid.bars()].partition_point(|&at| at < end) - 1
        };
        let mut select = *range;
        let (first_corner, last_corner) = if range.from.measure <= range.to.measure {
            (&mut select.from, &mut select.to)
        } else {
            (&mut select.to, &mut select.from)
        };
        first_corner.measure = a;
        last_corner.measure = last;
        Ok(BarEdit {
            commands,
            select: Some(select),
        })
    }

    /// The new bars of every staff where the metre changes the bar length. `a`
    /// is where the run starts, and `ends` says it reaches the end of the
    /// score. The metre statements are left to the caller.
    fn divide(
        &self,
        sources: &[Source],
        a: usize,
        ends: bool,
        time: &TimeSignature,
        mint: &mut Mint<impl Iterator<Item = Id>>,
        spanners: &mut [Vec<Spanner>],
    ) -> Result<(Vec<Divided>, Grid), BarRefusal> {
        let full = time.measure_length();
        let zero = Beats::default();
        let old_bars = sources.first().map_or(0, |source| source.old.len());
        let noted = (0..old_bars).rfind(|&bar| {
            sources
                .iter()
                .any(|source| notes_of(&source.old[bar]).next().is_some())
        });
        // The bars before this one hold the music that flows into the new
        // ones. In the rest there is no note whose moment to keep.
        let flowing = match noted {
            Some(last) if ends => last + 1,
            Some(_) => old_bars,
            None => 0,
        };
        let mut lengths = bar_lengths(sources, flowing);
        lengths.resize(old_bars, full);
        // A short bar in free time is only as long as its notes, which makes it
        // no pickup.
        let pickup = a == 0
            && flowing > 0
            && !is_free(sources, 0)
            && lengths[0] < full
            && lengths[0] < longest_metre(sources, 0);
        let kept = usize::from(pickup);

        let signs = self.boundaries(a, a + old_bars);
        // Each quiet bar is a stretch of its own.
        let mut cuts: BTreeSet<usize> = (flowing..old_bars).collect();
        cuts.extend(&signs);
        cuts.extend([0, kept, old_bars]);
        let cuts: Vec<usize> = cuts.into_iter().collect();
        let stretches: Vec<Range<usize>> = cuts.windows(2).map(|pair| pair[0]..pair[1]).collect();
        // An imported metre of no beats can leave a stretch no time, which
        // would give it no bar to hand its signs to.
        if let Some(empty) = stretches
            .iter()
            .find(|old| lengths[(*old).clone()].iter().all(|&length| length == zero))
        {
            return Err(BarRefusal::Crosses {
                number: sources[0].old[empty.start].number,
            });
        }

        // The score ends on a full bar, unless it ended on a short one, which
        // completes a pickup, or closes a repeat, which would play the silence.
        // Music followed by empty bars is filled out too, but not before a sign
        // that leaves a bar short. In free time a bar is short of nothing, so
        // one that ends the score is filled out too.
        let fill = ends
            && flowing > kept
            && if flowing < old_bars {
                !signs.contains(&flowing)
            } else {
                (is_free(sources, old_bars - 1)
                    || lengths[old_bars - 1] >= longest_metre(sources, old_bars - 1))
                    && sources
                        .iter()
                        .all(|source| source.old[old_bars - 1].right_barline != Barline::RepeatEnd)
            };
        let grid = Grid::new(
            lengths,
            stretches,
            fill.then_some(flowing),
            kept,
            time.clone(),
        );

        let mut splits: Vec<Splits> = spanners.iter().map(|_| Splits::default()).collect();
        let ends: Vec<Ends> = spanners
            .iter()
            .map(|curves| {
                let mut ends = Ends::new();
                for curve in curves {
                    let (kind, from, to) = (curve.kind, curve.from, curve.to);
                    ends.entry(from).or_default().push((kind, true, to));
                    ends.entry(to).or_default().push((kind, false, from));
                }
                ends
            })
            .collect();
        let mut staves = Vec::with_capacity(sources.len());
        for source in sources {
            let numbers: Vec<u32> = source.old.iter().map(|bar| bar.number).collect();
            if let Some(bar) = cut_block(source, &grid, kept..flowing) {
                return Err(BarRefusal::Crosses {
                    number: numbers[bar],
                });
            }
            let quiet = (flowing..old_bars)
                .map(|bar| {
                    hushed(&source.old[bar], &source.times[bar], time).ok_or(BarRefusal::Crosses {
                        number: numbers[bar],
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let run: Vec<(&Measure, &TimeSignature)> = source.old[..flowing]
                .iter()
                .zip(&source.times)
                .chain(quiet.iter().map(|bar| (bar, time)))
                .collect();
            let (mut lines, spare) = lay(&run, &grid);
            let joined = &mut splits[source.part].joined;
            join(&mut lines, source, &grid, &ends[source.part], joined);

            let (mut bars, carried) = cut(lines, &grid, &numbers, mint, &mut splits[source.part])?;
            let mut clefs = vec![None; grid.bars()];
            let past = place_clefs(source, &grid, &mut bars, &mut clefs);
            place_directions(carried, &grid, &mut bars);
            for (bar, held) in bars.iter_mut().enumerate().skip(kept) {
                // Named by the old bar it starts in.
                let number = numbers[grid.old_at(grid.edges[bar])];
                settle(held, &grid, bar, spare, mint).ok_or(BarRefusal::Crosses { number })?;
            }
            staves.push((bars, clefs, past));
        }

        // Playback leaves a lone whole-bar rest out of a bar's length, so
        // another voice may have to reach the barline in its place.
        for bar in 0..grid.bars() {
            let longest = staves
                .iter_mut()
                .flat_map(|(bars, ..)| &mut bars[bar])
                .filter(|voice| !is_whole_rest(voice.events.iter().map(|(_, event)| event)))
                .max_by_key(|voice| voice.end(time));
            if let Some(voice) = longest {
                let mut end = voice.end(time);
                if end < grid.length(bar) {
                    // Named by the old bar standing where the gap is.
                    let number = sources[0].old[grid.old_at(grid.edges[bar] + end)].number;
                    let rests = written_rests(time, end, grid.length(bar) - end)
                        .ok_or(BarRefusal::Crosses { number })?;
                    for duration in rests {
                        let mut rest = Event::Rest(Rest::spacer(duration));
                        mint.adopt(&mut rest);
                        let length = rest.whole_notes(time);
                        voice.events.push((end, rest));
                        end += length;
                    }
                }
            }
        }

        // The ties of each part before the pieces are joined, which say what
        // each note needed printed, and after.
        let tied_before: Vec<HashSet<Id>> = spanners.iter().map(|curves| tied(curves)).collect();
        for (curves, splits) in spanners.iter_mut().zip(&splits) {
            // A curve naming a note that was joined into an earlier one names
            // that one, and the tie that held the two goes.
            curves.retain_mut(|curve| {
                let now = |id: Id| *splits.joined.get(&id).unwrap_or(&id);
                let (from, to) = (now(curve.from), now(curve.to));
                let held = curve.kind == SpannerKind::Tie && from == to && curve.from != curve.to;
                (curve.from, curve.to) = (from, to);
                !held
            });
            let last = |id: Id| *splits.last.get(&id).unwrap_or(&id);
            for curve in curves.iter_mut() {
                match curve.kind {
                    SpannerKind::Tie | SpannerKind::Glissando { .. } => {
                        curve.from = last(curve.from);
                    }
                    SpannerKind::OctaveLine { .. } | SpannerKind::TrillLine => {
                        curve.to = last(curve.to);
                    }
                    SpannerKind::Slur => {}
                }
            }
            curves.extend(splits.ties.iter().map(|&(from, to)| Spanner {
                id: mint.id(),
                ..Spanner::new(SpannerKind::Tie, from, to)
            }));
        }
        let tied_after: Vec<HashSet<Id>> = spanners.iter().map(|curves| tied(curves)).collect();

        let mut divided: Vec<Divided> = sources
            .iter()
            .zip(staves)
            .map(|(source, (bars, clefs, past))| Divided {
                bars: assemble(source, &grid, bars, clefs, flowing == 0, mint),
                past,
            })
            .collect();

        // The signs are written a part at a time, since a chord drawn on
        // another staff is read by that staff's key and notes. The sources
        // of a part are its staves, top first.
        let form = self.quarter_form();
        for part in sources
            .iter()
            .map(|source| source.part)
            .collect::<BTreeSet<_>>()
        {
            let rows: Vec<usize> = (0..sources.len())
                .filter(|&row| sources[row].part == part)
                .collect();
            let old_keys: Vec<Vec<Key>> = rows
                .iter()
                .map(|&row| {
                    let mut key = sources[row].entering.key.clone();
                    sources[row]
                        .old
                        .iter()
                        .map(|old| {
                            if let Some(stated) = &old.attributes.key {
                                key = stated.clone();
                            }
                            key.clone()
                        })
                        .collect()
                })
                .collect();
            let mut before = HashMap::new();
            for bar in 0..old_bars {
                let held = rows.iter().zip(&old_keys).map(|(&row, keys)| {
                    let source = &sources[row];
                    (&source.old[bar], &keys[bar], &source.times[bar])
                });
                before.extend(needed(held, &tied_before[part], form));
            }
            for (old, new) in &grid.stretches {
                let keys: Vec<&Key> = old_keys.iter().map(|keys| &keys[old.start]).collect();
                for bar in new.start.max(kept)..new.end {
                    let held = rows
                        .iter()
                        .zip(&keys)
                        .map(|(&row, &key)| (&divided[row].bars[bar], key, time));
                    let now = needed(held, &tied_after[part], form);
                    for &row in &rows {
                        resign(&mut divided[row].bars[bar], &before, &now);
                    }
                }
            }
        }
        Ok((divided, grid))
    }

    /// The measures inside `a..b` that a division has to start afresh at,
    /// counted from `a`: a repeat sign, an ending, a barline that is not single
    /// or a change of key or instrument has to stay on a barline.
    fn boundaries(&self, a: usize, b: usize) -> BTreeSet<usize> {
        let mut found = BTreeSet::new();
        for (part, held) in self.score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let Some(mut key) = self.entering(part, staff, a + 1).map(|force| force.key) else {
                    continue;
                };
                for at in a + 1..b {
                    let (before, bar) = (&held.measures[at - 1], &held.measures[at]);
                    let keyed = bar.attributes.key.as_ref().filter(|&stated| *stated != key);
                    if keyed.is_some()
                        || bar
                            .left_barline
                            .is_some_and(|line| line != Barline::Regular)
                        || bar.ending_start.is_some()
                        || before.right_barline != Barline::Regular
                        || before.ending_stop.is_some()
                        || bar.attributes.switch.is_some()
                    {
                        found.insert(at - a);
                    }
                    if let Some(stated) = keyed {
                        key = stated.clone();
                    }
                }
            }
        }
        found
    }
}

/// How long each old bar lasts in playback: its longest voice, leaving out one
/// that is only a whole-bar rest, or else its metre.
fn bar_lengths(sources: &[Source], count: usize) -> Vec<Beats> {
    (0..count)
        .map(|bar| {
            sources
                .iter()
                .flat_map(|source| {
                    source.old[bar]
                        .voices
                        .iter()
                        .filter(|voice| !is_whole_rest(voice.events.iter()))
                        .map(move |voice| voice.length(&source.times[bar]))
                })
                .max()
                .filter(|&length| length > Beats::default())
                .unwrap_or_else(|| longest_metre(sources, bar))
        })
        .collect()
}

/// Whether the old bar `bar` is in free time on some staff.
fn is_free(sources: &[Source], bar: usize) -> bool {
    sources
        .iter()
        .any(|source| source.times[bar] == TimeSignature::Free)
}

/// The bar length the metres of the old bar `bar` ask for.
fn longest_metre(sources: &[Source], bar: usize) -> Beats {
    sources
        .iter()
        .map(|source| source.times[bar].measure_length())
        .max()
        .unwrap_or_default()
}

/// Whether a voice's events are one rest lasting the measure.
fn is_whole_rest<'a>(mut events: impl Iterator<Item = &'a Event>) -> bool {
    matches!(
        (events.next(), events.next()),
        (Some(Event::Rest(rest)), None) if rest.duration == Duration::Measure
    )
}

fn tied(curves: &[Spanner]) -> HashSet<Id> {
    curves
        .iter()
        .filter(|curve| curve.kind == SpannerKind::Tie)
        .map(|curve| curve.to)
        .collect()
}

/// Written beams say nothing once the bar is beamed by another metre.
fn clear_beams(bar: &mut Measure) {
    for event in bar.voices.iter_mut().flat_map(|voice| &mut voice.events) {
        if let Event::Chord(chord) = event {
            chord.beams.clear();
        }
    }
}

/// A bar with no note as one that lasts a bar of `time`: one rest, with what
/// its rests carried. A clef change inside it keeps its moment by cutting the
/// rest there; one that no longer fits is left to the next bar. `None` where no
/// written value reaches a change.
fn hushed(bar: &Measure, old: &TimeSignature, time: &TimeSignature) -> Option<Measure> {
    let full = time.measure_length();
    let mut number: Option<u8> = None;
    let mut kept: Option<Rest> = None;
    let mut directions = Vec::new();
    let mut fermata = None;
    for voice in &bar.voices {
        let mut onset = Beats::default();
        for event in &voice.events {
            if number.is_none_or(|lowest| voice.number < lowest)
                && let Event::Rest(rest) = event
            {
                number = Some(voice.number);
                kept = Some(rest.clone());
            }
            fermata = fermata.or(event.fermata());
            directions.extend(event.directions().iter().cloned().map(|mut direction| {
                direction.offset += onset;
                if direction.offset >= full {
                    direction.offset = Beats::default();
                }
                direction
            }));
            onset += event.whole_notes(old);
        }
    }
    let mut rest = kept.unwrap_or_else(|| Rest::new(Duration::Measure));
    rest.visible = true;
    rest.tuplet_start = false;
    rest.tuplet_stop = false;
    rest.position = None;
    rest.clef_change = None;
    rest.duration = Duration::Measure;
    rest.directions = directions;
    rest.fermata = fermata;

    let mut cuts: Vec<Beats> = bar
        .clef_changes(old)
        .into_iter()
        .map(|(at, _)| at)
        .filter(|&at| at > Beats::default() && at < full)
        .collect();
    let mut events = Vec::new();
    if cuts.is_empty() {
        events.push(Event::Rest(rest));
    } else {
        cuts.push(full);
        let mut from = Beats::default();
        for to in cuts {
            for duration in written_rests(time, from, to - from)? {
                let mut piece = if events.is_empty() {
                    rest.clone()
                } else {
                    Rest::new(Duration::Measure)
                };
                piece.duration = duration;
                events.push(Event::Rest(piece));
            }
            from = to;
        }
    }
    let mut quiet = bar.clone();
    quiet.voices = vec![Voice {
        number: number.unwrap_or(1),
        events,
    }];
    Some(quiet)
}

fn line(lines: &mut Vec<Line>, number: u8) -> &mut Vec<Item> {
    let at = lines
        .iter()
        .position(|line| line.number == number)
        .unwrap_or_else(|| {
            lines.push(Line {
                number,
                items: Vec::new(),
            });
            lines.len() - 1
        });
    &mut lines[at].items
}

/// The voices of one staff over the run, `run` holding each old bar and its
/// metre, and the voice that takes the silence nothing else is written for. A
/// whole-bar rest is given the length it has now, since it would take the new
/// bar's.
fn lay(run: &[(&Measure, &TimeSignature)], grid: &Grid) -> (Vec<Line>, u8) {
    let spare = run
        .iter()
        .flat_map(|(bar, _)| &bar.voices)
        .map(|voice| voice.number)
        .min()
        .unwrap_or(1);
    let silence = |bar, at, length| Item {
        bar,
        at,
        length,
        event: Event::Rest(Rest::new(Duration::Measure)),
    };
    let mut lines = Vec::new();
    for (bar, &(measure, time)) in run.iter().enumerate().skip(grid.kept) {
        let (start, length) = (grid.starts[bar], grid.lengths[bar]);
        // A bar with nothing written is silence too, which needs a rest once it
        // shares a bar with music.
        if measure.voices.iter().all(|voice| voice.events.is_empty()) {
            line(&mut lines, spare).push(silence(bar, start, length));
        }
        // Where the voice that goes furthest stops, and its number.
        let mut reached: Option<(Beats, u8)> = None;
        for voice in &measure.voices {
            let whole = is_whole_rest(voice.events.iter());
            let mut at = start;
            for event in &voice.events {
                let length = if whole {
                    length
                } else {
                    event.whole_notes(time)
                };
                line(&mut lines, voice.number).push(Item {
                    bar,
                    at,
                    length,
                    event: event.clone(),
                });
                at += length;
            }
            if !voice.events.is_empty() && reached.is_none_or(|(far, _)| at > far) {
                reached = Some((at, voice.number));
            }
        }
        // What fills a bar out to its barline. A bar in free time lasts as long
        // as the longest of any staff, so a staff that stops sooner has rests
        // from there.
        let (end, number) = match reached {
            Some(reached) if *time == TimeSignature::Free => reached,
            _ => (start + length, spare),
        };
        let next = grid.starts[bar + 1];
        if next > end {
            line(&mut lines, number).push(silence(bar, end, next - end));
        }
    }
    (lines, spare)
}

/// Makes one note of the chords of a voice that are tied over old barlines,
/// with the pieces such a note was written as inside a bar, where a value writes
/// them at their new place. The first keeps its ids, and `joined` takes those
/// of the others.
fn join(
    lines: &mut [Line],
    source: &Source,
    grid: &Grid,
    ends: &Ends,
    joined: &mut HashMap<Id, Id>,
) {
    for line in lines {
        // The first and last item of each run to join, and what writes it.
        let mut runs = Vec::new();
        let items = &line.items;
        let mut first = 0;
        while first < items.len() {
            let mut found = None;
            let mut last = first;
            while let Some(next) = items.get(last + 1)
                && !grid.crosses(items[first].at, next.at + next.length)
                && continues(&items[last], next, source, ends)
                // A slur within the run would be left on one chord.
                && !named(ends, next.event.id()).iter().any(|&(kind, _, other)| {
                    kind == SpannerKind::Slur
                        && items[first..=last].iter().any(|item| item.event.id() == other)
                })
            {
                last += 1;
                if let Some(value) = joined_value(items, first..last + 1, source, grid, ends) {
                    found = Some((first, last, value));
                }
            }
            first = found.map_or(first, |(_, last, _)| last) + 1;
            runs.extend(found);
        }
        if runs.is_empty() {
            continue;
        }

        let mut runs = runs.into_iter().peekable();
        let mut kept: Vec<Item> = Vec::with_capacity(line.items.len());
        // The notes of the last item taken into the one kept.
        let mut before: Vec<Id> = Vec::new();
        for (index, item) in std::mem::take(&mut line.items).into_iter().enumerate() {
            let Some(&(_, last, value)) = runs.peek().filter(|&&(first, ..)| first < index) else {
                if let Event::Chord(chord) = &item.event {
                    before = chord.notes.iter().map(|note| note.id).collect();
                }
                kept.push(item);
                continue;
            };
            let held = kept.last_mut().expect("the first of the run is kept");
            held.length += item.length;
            let (Event::Chord(head), Event::Chord(tail)) = (&mut held.event, item.event) else {
                unreachable!("only chords are tied")
            };
            joined.insert(tail.id, head.id);
            for note in &mut before {
                for &(_, _, to) in named(ends, *note)
                    .iter()
                    .filter(|&&(kind, starts, _)| kind == SpannerKind::Tie && starts)
                {
                    joined.insert(to, *joined.get(note).unwrap_or(note));
                    *note = to;
                }
            }
            if index == last {
                head.duration = value;
                head.fermata = tail.fermata;
                let ending = tail.articulations.into_iter();
                head.articulations
                    .extend(ending.filter(|mark| mark.ends_the_note()));
                runs.next();
            }
        }
        line.items = kept;
    }
}

/// Whether `next` only holds `held` on: every note tied to its like, and
/// nothing said where they meet that one note would lose.
pub(super) fn continues(held: &Item, next: &Item, source: &Source, ends: &Ends) -> bool {
    let (Event::Chord(first), Event::Chord(later)) = (&held.event, &next.event) else {
        return false;
    };
    if held.at + held.length != next.at
        || is_tuplet_member(&held.event)
        || is_tuplet_member(&next.event)
        || first.tremolo.is_some()
        || first.fermata.is_some()
        || first.articulations.iter().any(|mark| mark.ends_the_note())
        || first.notes.len() != later.notes.len()
    {
        return false;
    }
    // A clef stated by the bar, or changed to by any voice, at a barline
    // between them.
    let (bar, time) = (&source.old[next.bar], &source.times[next.bar]);
    let clef = held.bar != next.bar
        && (bar.attributes.clef.is_some()
            || bar
                .clef_changes(time)
                .first()
                .is_some_and(|&(at, _)| at == Beats::default()));
    // A line over chords that stops at the first or starts at the next one.
    let line = |id: Id, start: bool| {
        named(ends, id).iter().any(|&(kind, starts, _)| {
            starts == start
                && matches!(
                    kind,
                    SpannerKind::OctaveLine { .. } | SpannerKind::TrillLine
                )
        })
    };
    if clef || line(first.id, false) || line(later.id, true) {
        return false;
    }

    // The notes of `next` in the order of those tied into them.
    let mut order = Vec::with_capacity(first.notes.len());
    for note in &first.notes {
        let mut out = named(ends, note.id)
            .iter()
            .filter(|&&(_, starts, _)| starts);
        let (Some(&(SpannerKind::Tie, _, to)), None) = (out.next(), out.next()) else {
            return false;
        };
        let Some(at) = later.notes.iter().position(|note| note.id == to) else {
            return false;
        };
        let into = named(ends, to).iter().filter(|&&(_, starts, _)| !starts);
        if into.count() != 1 || order.contains(&at) {
            return false;
        }
        order.push(at);
    }

    // `next` has to be what `pieces` would have made of the first, but for
    // what it moves to the end of a note.
    let spelled = [first.duration, later.duration]
        .map(|duration| (0, Beats::default(), duration))
        .to_vec();
    // Only compared, which ignores ids, so none are used up.
    let mut unnamed = Mint(std::iter::repeat(Id::UNASSIGNED));
    let split = pieces(&held.event, spelled, &mut unnamed).pop();
    let mut own = later.clone();
    own.notes = order.iter().map(|&at| later.notes[at].clone()).collect();
    own.fermata = None;
    own.articulations.retain(|mark| !mark.ends_the_note());
    own.beams.clear();
    // Asked of the beam the piece stood under, which the joined note leaves.
    own.flat_beam = first.flat_beam;
    matches!(split, Some((.., Event::Chord(plain))) if plain == own)
}

/// The one value that writes the tied items `run` where they now stand.
fn joined_value(
    items: &[Item],
    run: Range<usize>,
    source: &Source,
    grid: &Grid,
    ends: &Ends,
) -> Option<Duration> {
    let (head, tail) = (&items[run.start], &items[run.end - 1]);
    // A tie inside an old bar, with no barline tie beside it, is as written.
    if head.bar == tail.bar {
        return None;
    }
    // Whether the pieces of the run in one old bar are what writing their sum
    // there gives, as where a division cut a note and spelled its share.
    let written = |share: &[Item]| {
        let position = share[0].at - grid.starts[share[0].bar];
        let length = share.iter().map(|item| item.length).sum();
        chord_spelling(position, length, &source.times[share[0].bar]).is_some_and(|spelled| {
            spelled
                .into_iter()
                .eq(share.iter().map(|item| item.event.duration()))
        })
    };
    let shares = || items[run.clone()].chunk_by(|a, b| a.bar == b.bar);
    // Other ties inside an old bar stay.
    if !shares().all(|share| share.len() == 1 || written(share)) {
        return None;
    }
    let bar = grid.bar_of(head.at);
    let position = head.at - grid.edges[bar];
    let length = tail.at + tail.length - head.at;
    if let Some([value]) = chord_spelling(position, length, &grid.time).as_deref() {
        return Some(*value);
    }

    // A note may be written off that grid, such as a dotted half from the
    // second beat. It is put back only where the run is what cutting such a
    // note leaves, so that other ties do not turn into unusual values.
    let value = filled_value(length, &grid.time)?;
    let Duration::Written {
        value: undotted, ..
    } = value
    else {
        return None;
    };
    let placed = match compound_beat(&grid.time) {
        Some(beat) => (position / beat).is_integer() && (length / beat).is_integer(),
        None => (position / (undotted.whole_notes() / Beats::from_integer(2))).is_integer(),
    };
    // No tie runs on to another note of the same bar.
    let tied = |item: &Item, start: bool| {
        matches!(&item.event, Event::Chord(chord) if chord.notes.iter().any(|note| {
            named(ends, note.id)
                .iter()
                .any(|&(kind, starts, _)| kind == SpannerKind::Tie && starts == start)
        }))
    };
    let more = position > Beats::default() && tied(head, false)
        || position + length < grid.length(bar) && tied(tail, true);
    (placed && !more && shares().all(written)).then_some(value)
}

/// The first of the old bars `run` of a staff with a tuplet or a tremolo pair
/// that a new barline would cut.
fn cut_block(source: &Source, grid: &Grid, run: Range<usize>) -> Option<usize> {
    let bars = source.old.iter().zip(&source.times).enumerate();
    for (bar, (measure, time)) in bars.take(run.end).skip(run.start) {
        for voice in &measure.voices {
            let mut at = grid.starts[bar];
            let mut begun = at;
            for (index, event) in voice.events.iter().enumerate() {
                let end = at + event.whole_notes(time);
                if is_tuplet_member(event) {
                    if index == 0
                        || !is_tuplet_member(&voice.events[index - 1])
                        || parts_blocks(voice, index)
                    {
                        begun = at;
                    }
                    if grid.crosses(begun, end) {
                        return Some(bar);
                    }
                }
                at = end;
            }
        }
    }
    None
}

/// Writes the voices of a staff into the new bars, splitting what crosses a
/// barline. A gap in a voice is filled with spacers, so that what follows it
/// keeps its moment; nothing is written after its last event. The directions
/// come back apart, to be placed by their own moments.
fn cut(
    lines: Vec<Line>,
    grid: &Grid,
    numbers: &[u32],
    mint: &mut Mint<impl Iterator<Item = Id>>,
    splits: &mut Splits,
) -> Result<(Vec<Vec<Held>>, Vec<Carried>), BarRefusal> {
    let mut bars: Vec<Vec<Held>> = (0..grid.bars()).map(|_| Vec::new()).collect();
    let mut carried = Vec::new();
    for Line { number, items } in lines {
        for Item {
            bar,
            at,
            length,
            mut event,
        } in items
        {
            let refused = BarRefusal::Crosses {
                number: numbers[bar],
            };
            let directions = std::mem::take(event.directions_mut());
            // Placed again from the old bars, each at its moment.
            *event.clef_change_mut() = None;
            if let Event::Chord(chord) = &mut event {
                chord.beams.clear();
            }

            let end = at + length;
            let mut shares = Vec::new();
            let mut from = at;
            loop {
                let into = grid.bar_of(from);
                let to = if into + 1 < grid.bars() {
                    end.min(grid.edges[into + 1])
                } else {
                    end
                };
                shares.push((into, from - grid.edges[into], to - from));
                from = to;
                if from >= end {
                    break;
                }
            }

            // A whole-bar rest is spelled for where it lands.
            let spelled = if shares.len() == 1 && event.duration() != Duration::Measure {
                vec![(shares[0].0, shares[0].1, event.duration())]
            } else {
                if is_tuplet_member(&event) {
                    return Err(refused);
                }
                let mut spelled = Vec::new();
                for (into, mut position, share) in shares {
                    let durations = match &event {
                        Event::Rest(_) if position == Beats::default() && share == grid.full => {
                            Some(vec![Duration::Measure])
                        }
                        Event::Rest(rest) if rest.fermata.is_none() && directions.is_empty() => {
                            written_rests(&grid.time, position, share)
                        }
                        _ => chord_spelling(position, share, &grid.time),
                    };
                    for duration in durations.ok_or(refused)? {
                        spelled.push((into, position, duration));
                        position += duration.whole_notes(&grid.time);
                    }
                }
                spelled
            };
            // An imported metre of no beats leaves a rest no time to fill.
            if spelled.is_empty() {
                return Err(refused);
            }
            let mut written = pieces(&event, spelled, mint);
            for (.., piece) in &mut written {
                mint.adopt(piece);
            }

            if written.len() > 1
                && let (Event::Chord(first), Some((.., Event::Chord(last)))) =
                    (&event, written.last())
            {
                splits.last.insert(first.id, last.id);
                for (note, ending) in first.notes.iter().zip(&last.notes) {
                    splits.last.insert(note.id, ending.id);
                }
                for pair in written.windows(2) {
                    if let [(.., Event::Chord(before)), (.., Event::Chord(after))] = pair {
                        splits.ties.extend(
                            before
                                .notes
                                .iter()
                                .zip(&after.notes)
                                .map(|(from, to)| (from.id, to.id)),
                        );
                    }
                }
            }
            if !directions.is_empty() {
                carried.push(Carried {
                    at,
                    from: grid.starts[bar],
                    to: grid.starts[bar] + grid.lengths[bar],
                    pieces: written.iter().map(|(.., piece)| piece.id()).collect(),
                    directions,
                });
            }

            for (into, position, piece) in written {
                let held = &mut bars[into];
                let index = held
                    .iter()
                    .position(|voice| voice.number == number)
                    .unwrap_or_else(|| {
                        held.push(Held {
                            number,
                            events: Vec::new(),
                        });
                        held.len() - 1
                    });
                let voice = &mut held[index];
                let mut reached = voice.end(&grid.time);
                if position > reached {
                    let gap = written_rests(&grid.time, reached, position - reached);
                    for duration in gap.ok_or(refused)? {
                        let mut rest = Event::Rest(Rest::spacer(duration));
                        mint.adopt(&mut rest);
                        let length = rest.whole_notes(&grid.time);
                        voice.events.push((reached, rest));
                        reached += length;
                    }
                }
                voice.events.push((position, piece));
            }
        }
    }
    Ok((bars, carried))
}

/// Writes the clefs of a staff back, each at the moment it took effect: at a
/// barline as the bar's own, and inside one on the first event from there on.
/// Answers the one that now takes effect after the last new bar.
fn place_clefs(
    source: &Source,
    grid: &Grid,
    bars: &mut [Vec<Held>],
    clefs: &mut [Option<Clef>],
) -> Option<Clef> {
    let mut changes: Vec<(Beats, Clef)> = Vec::new();
    for (bar, (measure, time)) in source.old.iter().zip(&source.times).enumerate() {
        let start = grid.starts[bar];
        let length = grid.lengths[bar];
        changes.extend(measure.attributes.clef.map(|clef| (start, clef)));
        changes.extend(
            measure
                .clef_changes(time)
                .into_iter()
                .map(|(at, clef)| (start + at.min(length), clef)),
        );
    }
    // A change on the first note overrides the bar's own clef.
    changes.dedup_by(|later, kept| {
        let same = later.0 == kept.0;
        if same {
            *kept = *later;
        }
        same
    });

    let mut running = source.entering.clef;
    let mut past = None;
    for (at, clef) in changes {
        // The pickup keeps what is written in it.
        if at < grid.edges[grid.kept] {
            running = clef;
            continue;
        }
        let bar = grid.bar_of(at);
        let position = at - grid.edges[bar];
        if at >= grid.edges[grid.bars()] {
            past = Some(clef);
        } else if position == Beats::default() {
            clefs[bar] = Some(clef);
        } else if clef != running {
            // One that restates what runs into it would draw inside the bar.
            let event = bars[bar]
                .iter_mut()
                .filter_map(|voice| voice.events.iter_mut().find(|(here, _)| *here >= position))
                .min_by_key(|(here, event)| (*here, !matches!(event, Event::Chord(_))));
            match event {
                Some((_, event)) => *event.clef_change_mut() = Some(clef),
                None if bar + 1 < clefs.len() => clefs[bar + 1] = Some(clef),
                None => past = Some(clef),
            }
        }
        running = clef;
    }
    past
}

/// Puts each direction on the piece that holds its moment, or where its old
/// event no longer reaches that bar, on what stands there now.
fn place_directions(mut carried: Vec<Carried>, grid: &Grid, bars: &mut [Vec<Held>]) {
    if carried.is_empty() {
        return;
    }
    // Hairpin ends are paired in the order they are read.
    carried.sort_by_key(|carried| carried.at);
    let places: HashMap<Id, (usize, usize, usize)> = bars
        .iter()
        .enumerate()
        .flat_map(|(bar, held)| {
            held.iter().enumerate().flat_map(move |(voice, held)| {
                held.events
                    .iter()
                    .enumerate()
                    .map(move |(index, (_, event))| (event.id(), (bar, voice, index)))
            })
        })
        .collect();
    let span = |bars: &[Vec<Held>], (bar, voice, index): (usize, usize, usize)| {
        let (at, event) = &bars[bar][voice].events[index];
        let start = grid.edges[bar] + *at;
        (start, start + event.whole_notes(&grid.time))
    };

    for carried in carried {
        let pieces: Vec<_> = carried.pieces.iter().map(|id| places[id]).collect();
        let (first, last) = (pieces[0], pieces[pieces.len() - 1]);
        let number = bars[first.0][first.1].number;
        for mut direction in carried.directions {
            let written = carried.at + direction.offset;
            // Playback reads one written before its bar at the barline, so it
            // stays as written only where that barline still is.
            let ahead = written < carried.from
                && carried.at == carried.from
                && carried.at == grid.edges[first.0];
            let moment = if ahead {
                written
            } else {
                written.max(carried.from)
            };
            let (start, _) = span(bars, first);
            let (_, end) = span(bars, last);
            let barline = grid.edges[last.0 + 1];
            let closes = matches!(
                direction.kind,
                DirectionKind::HairpinStop { .. }
                    | DirectionKind::DashesStop { .. }
                    | DirectionKind::BracketStop { .. }
                    | DirectionKind::PedalUp
            );
            let holding = pieces.iter().copied().find(|&piece| {
                let (from, to) = span(bars, piece);
                from <= moment && moment < to
            });
            let target = if ahead {
                first
            } else if let Some(piece) = holding {
                piece
            } else if moment < start && moment >= grid.edges[first.0] {
                first
            } else if moment >= end
                && (moment < barline
                    || last.0 + 1 == grid.bars()
                    || moment == barline && (moment == carried.to || closes))
            {
                last
            } else {
                let bar = grid.bar_of(moment);
                (0..bars[bar].len())
                    .flat_map(|voice| {
                        (0..bars[bar][voice].events.len()).map(move |index| (bar, voice, index))
                    })
                    .min_by_key(|&place| {
                        let (from, to) = span(bars, place);
                        (
                            !(from <= moment && moment < to),
                            from > moment,
                            bars[bar][place.1].number != number,
                            if from > moment {
                                from - moment
                            } else {
                                moment - from
                            },
                        )
                    })
                    .unwrap_or(first)
            };
            direction.offset = moment - span(bars, target).0;
            let (bar, voice, index) = target;
            bars[bar][voice].events[index]
                .1
                .directions_mut()
                .push(direction);
        }
    }
}

/// Writes the silence of one staff's new bar: a voice of spacers that say
/// nothing goes, and in a full bar a voice of plain rests is one whole-bar
/// rest. A short bar keeps written rests, since playback would give a lone
/// whole-bar rest the full metre.
fn settle(
    held: &mut Vec<Held>,
    grid: &Grid,
    bar: usize,
    spare: u8,
    mint: &mut Mint<impl Iterator<Item = Id>>,
) -> Option<()> {
    let length = grid.length(bar);
    let idle = |voice: &Held| {
        voice.events.iter().all(|(_, event)| {
            is_spacer(event) && is_absorbable(event) && event.directions().is_empty()
        })
    };
    // The staff keeps one voice, whose rests then show.
    let mut shown = None;
    if held.iter().all(idle) {
        shown = held.iter().map(|voice| voice.number).min();
        held.retain(|voice| Some(voice.number) == shown);
        for (_, event) in held.iter_mut().flat_map(|voice| &mut voice.events) {
            if let Event::Rest(rest) = event {
                rest.visible = true;
            }
        }
    } else {
        held.retain(|voice| !idle(voice));
    }

    if held.is_empty() {
        // Every written value fits a bar from its start.
        let durations = if length == grid.full {
            vec![Duration::Measure]
        } else {
            written_rests(&grid.time, Beats::default(), length)?
        };
        let mut at = Beats::default();
        let events = durations
            .into_iter()
            .map(|duration| {
                let mut rest = Event::Rest(Rest::new(duration));
                mint.adopt(&mut rest);
                let here = at;
                at += rest.whole_notes(&grid.time);
                (here, rest)
            })
            .collect();
        held.push(Held {
            number: spare,
            events,
        });
    }

    if length != grid.full {
        return Some(());
    }
    let alone = held.len() == 1;
    for voice in held.iter_mut() {
        if !voice.events.iter().all(|(_, event)| is_absorbable(event)) {
            continue;
        }
        let Some((_, Event::Rest(first))) = voice.events.first() else {
            continue;
        };
        let mut whole = first.clone();
        whole.duration = Duration::Measure;
        whole.visible = shown == Some(voice.number)
            || alone
            || voice.events.iter().any(|(_, event)| !is_spacer(event));
        if voice.events.len() > 1 {
            whole.position = None;
        }
        whole.directions = voice
            .events
            .iter()
            .flat_map(|(at, event)| rehomed(event.directions().to_vec(), *at, Beats::default()))
            .collect();
        voice.events = vec![(Beats::default(), Event::Rest(whole))];
    }
    Some(())
}

/// The new bars of one staff. Each stretch hands what stands at its left edge
/// to its first bar and what stands at its right edge to its last.
fn assemble(
    source: &Source,
    grid: &Grid,
    bars: Vec<Vec<Held>>,
    clefs: Vec<Option<Clef>>,
    silent: bool,
    mint: &mut Mint<impl Iterator<Item = Id>>,
) -> Vec<Measure> {
    let old = source.old;
    let mut new: Vec<Measure> = bars
        .into_iter()
        .zip(clefs)
        .enumerate()
        .map(|(bar, (mut held, clef))| {
            // Stems and rests are placed by the order of the voices, which so
            // far is the one they first came up in.
            held.sort_by_key(|voice| voice.number);
            // Numbers count on, but for bars that stay one for one. A first bar
            // that was a pickup before it was free is none now, and counts as 1.
            let first = if source.times[0] == TimeSignature::Free {
                old[0].number.max(1)
            } else {
                old[0].number
            };
            let number = if silent {
                old[bar].number
            } else {
                first.saturating_add(bar as u32)
            };
            let mut measure = Measure::new(number);
            measure.id = old.get(bar).map_or_else(|| mint.id(), |old| old.id);
            measure.voices = held
                .into_iter()
                .map(|voice| Voice {
                    number: voice.number,
                    events: voice.events.into_iter().map(|(_, event)| event).collect(),
                })
                .collect();
            let (from, to) = (grid.edges[bar], grid.edges[bar + 1]);
            measure.attributes.clef = clef;
            measure.attributes.key_hidden = old[grid.old_at(from)].attributes.key_hidden;
            if silent {
                measure.attributes.time = old[bar].attributes.time.clone();
                measure.attributes.time_hidden = old[bar].attributes.time_hidden;
            }
            let under = grid.old_at(from)..grid.starts[..old.len()].partition_point(|&at| at < to);
            measure.hidden_in_source = old[under.clone()].iter().all(|old| old.hidden_in_source);
            // Where they differ the new bar has none, which shows the notes.
            measure.style = old[under]
                .iter()
                .map(|old| old.style)
                .reduce(|one, other| one.filter(|_| one == other))
                .flatten();
            measure
        })
        .collect();

    for (from, into) in &grid.stretches {
        let (opening, closing) = (&old[from.start], &old[from.end - 1]);
        let first = &mut new[into.start];
        first.left_barline = opening.left_barline;
        first.ending_start = opening.ending_start.clone();
        first.attributes.key = opening.attributes.key.clone();
        first.attributes.key_hidden = opening.attributes.key_hidden;
        first.attributes.switch = opening.attributes.switch.clone();
        let last = &mut new[into.end - 1];
        last.right_barline = closing.right_barline;
        last.ending_stop = closing.ending_stop;
        last.repeat_times = closing.repeat_times;
    }
    if grid.kept > 0 {
        new[0].voices = old[0].voices.clone();
        new[0].attributes.clef = old[0].attributes.clef;
    }
    // The first bar keeps what says whether the metre there is drawn.
    new[0].attributes.time = old[0].attributes.time.clone();
    new[0].attributes.time_hidden = old[0].attributes.time_hidden;

    // A break or a change of size goes to the first new bar at or after it.
    // A `Never` goes, as the bars it held together are others now.
    for (held, &at) in old.iter().zip(&grid.starts) {
        let bar = grid.edges[..grid.bars()].partition_point(|&edge| edge < at);
        if let Some(measure) = new.get_mut(bar) {
            measure.system_break = stronger(measure.system_break, held.system_break);
            measure.part_break = stronger(measure.part_break, held.part_break);
            measure.staff_size = held.staff_size.or(measure.staff_size);
        }
    }
    if let Some(last) = new.last_mut() {
        last.closing_clef = old.last().and_then(|bar| bar.closing_clef);
    }
    new
}
