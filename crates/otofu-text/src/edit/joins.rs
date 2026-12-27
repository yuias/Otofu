use super::directions::{find_direction, take_direction};
use super::score::{from_lowest, lowest_voice, pitches};
use super::shown::Shown;
use super::tokens::flatten;
use super::voices::Change;
use super::{Editing, StaffAt};
use crate::build::{self, At, Element, Spot};
use crate::drums::Tone;
use crate::finding::Finding;
use crate::form::{Head, LineKind, Mark};
use crate::place;
use otofu_model::{
    Beats, Direction, DirectionKind, Event, Id, Score, Spanner, SpannerKind, TimeSignature,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// What `show` writes of the curves and lines of one note or rest.
struct Noted {
    number: u8,
    bar: usize,
    voice: usize,
    event: usize,
    grace: Option<usize>,
    onset: Beats,
    length: Beats,
    line: Option<usize>,
    pitches: Vec<Tone>,
    around: build::Around,
    lines: Vec<Mark>,
}

fn around(heads: &[Head], marks: &[Mark]) -> build::Around {
    let count = |wanted: Mark| marks.iter().filter(|mark| **mark == wanted).count();
    build::Around {
        tied: heads.iter().map(|head| head.tie).collect(),
        signs: Vec::new(),
        slur_ends: count(Mark::SlurEnd),
        slur_starts: count(Mark::SlurStart),
    }
}

/// The notes and rests of a staff of `score` with what reaches from each, the
/// voices of `changes` as their new lines have it and the rest as `show` does.
fn noted(
    score: &Score,
    written: &[Shown],
    times: &[TimeSignature],
    staff: StaffAt,
    changes: &[Change],
) -> Vec<Noted> {
    let measures = &score.parts[staff.0].staves[staff.1].measures;
    let lowest = lowest_voice(&score.parts[staff.0].staves[staff.1]);
    let mut noted = Vec::new();
    for (bar, measure) in measures.iter().enumerate() {
        for (voice, held) in measure.voices.iter().enumerate() {
            let change = changes.iter().find(|change| {
                (change.staff, change.bar, change.number) == (staff, bar, held.number)
            });
            let shown;
            let flats = match change {
                Some(change) => &change.new,
                None => {
                    let number = held.number.saturating_sub(lowest).saturating_add(1);
                    let tokens = written
                        .get(bar)
                        .and_then(|bar| bar.voices.get(&(staff, number)));
                    shown = flatten(tokens.map_or(&[], Vec::as_slice)).0;
                    &shown
                }
            };
            let line = change.map(|change| change.line);
            let mut onset = Beats::default();
            for (event, held_event) in held.events.iter().enumerate() {
                let flat = flats.get(event);
                let length = held_event.whole_notes(&times[bar]);
                let mut push = |grace, pitches, around, lines| {
                    noted.push(Noted {
                        number: held.number,
                        bar,
                        voice,
                        event,
                        grace,
                        onset,
                        length,
                        line,
                        pitches,
                        around,
                        lines,
                    });
                };
                if let Event::Chord(chord) = held_event {
                    for (index, grace) in chord.graces.iter().enumerate() {
                        let flat = flat.and_then(|flat| flat.graces.get(index));
                        let around = flat
                            .map_or_else(Default::default, |flat| around(&flat.heads, &flat.marks));
                        push(Some(index), pitches(&grace.notes), around, Vec::new());
                    }
                }
                let held_pitches = match held_event {
                    Event::Chord(chord) => pitches(&chord.notes),
                    Event::Rest(_) => Vec::new(),
                };
                let around =
                    flat.map_or_else(Default::default, |flat| around(&flat.heads, &flat.marks));
                let lines = flat.map_or_else(Vec::new, |flat| {
                    let mut lines: Vec<Mark> = flat
                        .marks
                        .iter()
                        .filter(|mark| {
                            matches!(mark, Mark::Start(_) | Mark::End { .. } | Mark::PedalChange)
                        })
                        .cloned()
                        .collect();
                    // Ends before the change of pedal, and starts after it, as
                    // `show` writes them.
                    lines.sort_by_key(|mark| match mark {
                        Mark::End { .. } => 0,
                        Mark::PedalChange => 1,
                        _ => 2,
                    });
                    // A line of one note opens before it closes.
                    let opens: Vec<LineKind> = lines
                        .iter()
                        .filter_map(|mark| match mark {
                            Mark::Start(line) => Some(*line),
                            _ => None,
                        })
                        .collect();
                    lines.sort_by_key(|mark| {
                        matches!(mark, Mark::End { line, .. } if opens.contains(line)).then_some(3)
                    });
                    lines
                });
                push(None, held_pitches, around, lines);
                onset += length;
            }
        }
    }
    noted
}

/// What the marks of a staff join.
struct Paired {
    /// Ties and slurs, by the ids of their ends, with where the ends are.
    curves: Vec<Curve>,
    joined: Vec<build::Joined>,
    changes: Vec<(Spot, (usize, Beats), usize)>,
    errors: Vec<build::Error>,
}

/// A curve between two things of a score.
#[derive(Clone, Copy)]
struct Curve {
    kind: SpannerKind,
    from: Id,
    to: Id,
    /// Where its ends are: bar, voice, onset and grace.
    starts: Place,
    ends: Place,
}

type Place = (usize, u8, Beats, Option<usize>);

fn id_at(score: &Score, spot: Spot) -> Id {
    let event = &score.parts[spot.part].staves[spot.staff].measures[spot.bar].voices[spot.voice]
        .events[spot.event];
    match (event, spot.grace, spot.note) {
        (Event::Chord(chord), Some(grace), Some(note)) => {
            let notes = &chord.graces[grace].notes;
            notes[from_lowest(notes)[note]].id
        }
        (Event::Chord(chord), Some(grace), None) => chord.graces[grace].id,
        (Event::Chord(chord), None, Some(note)) => chord.notes[from_lowest(&chord.notes)[note]].id,
        (event, ..) => event.id(),
    }
}

fn pair(score: &Score, staff: StaffAt, noted: &[Noted]) -> Paired {
    let (part, held) = staff;
    let mut voices: BTreeMap<u8, Vec<Element>> = BTreeMap::new();
    for note in noted {
        voices.entry(note.number).or_default().push(Element {
            bar: note.bar,
            voice: note.voice,
            event: note.event,
            grace: note.grace,
            onset: note.onset,
            length: note.length,
            line: note.line,
            pitches: note.pitches.clone(),
            around: Some(&note.around),
            lines: &note.lines,
        });
    }
    let mut curves = Vec::new();
    let mut errors = Vec::new();
    let mut reached = HashSet::new();
    for (&voice, elements) in &voices {
        let at = At {
            part,
            staff: held,
            voice,
        };
        let error = |code, message, reach, element: &Element| build::Error {
            code,
            message,
            at,
            bar: element.bar,
            onset: element.onset,
            line: element.line,
            reach,
        };
        build::ties(at, elements, &mut curves, &mut reached, &mut errors, &error);
        build::slurs(at, elements, &mut curves, &mut errors, &error);
    }
    let lines = build::lines(part, held, &voices, &mut errors);

    let place = |spot: Spot| {
        let voice =
            &score.parts[spot.part].staves[spot.staff].measures[spot.bar].voices[spot.voice];
        let element = voices[&voice.number]
            .iter()
            .find(|element| {
                (element.bar, element.event, element.grace) == (spot.bar, spot.event, spot.grace)
            })
            .expect("a spot is that of an element");
        (spot.bar, voice.number, element.onset, spot.grace)
    };
    let curve = |kind, from: Spot, to: Spot| Curve {
        kind,
        from: id_at(score, from),
        to: id_at(score, to),
        starts: place(from),
        ends: place(to),
    };
    let mut paired: Vec<Curve> = curves
        .into_iter()
        .map(|held| curve(held.kind, held.from, held.to))
        .collect();
    let mut joined = Vec::new();
    for held in lines.joined {
        match held.line {
            LineKind::Octave(octaves) => paired.push(curve(
                SpannerKind::OctaveLine { octaves },
                held.from,
                held.to,
            )),
            _ => joined.push(held),
        }
    }
    Paired {
        curves: paired,
        joined,
        changes: lines.changes,
        errors,
    }
}

pub(super) fn kind_name(kind: SpannerKind) -> &'static str {
    match kind {
        SpannerKind::Tie => "tie",
        SpannerKind::Slur => "slur",
        SpannerKind::OctaveLine { .. } => "octave line",
        SpannerKind::Glissando { .. } => "glissando",
        SpannerKind::TrillLine => "trill line",
    }
}

/// The ids of a part's events and grace notes, and of their notes, each with
/// the event that holds it.
pub(super) fn holders(part: &otofu_model::Part) -> HashMap<Id, (Id, usize, usize, u8)> {
    let mut holders = HashMap::new();
    for (staff, held) in part.staves.iter().enumerate() {
        for (bar, measure) in held.measures.iter().enumerate() {
            for voice in &measure.voices {
                for event in &voice.events {
                    let mut put = |id, holder| {
                        holders.insert(id, (holder, staff, bar, voice.number));
                    };
                    match event {
                        Event::Chord(chord) => {
                            put(chord.id, chord.id);
                            chord.notes.iter().for_each(|note| put(note.id, chord.id));
                            for grace in &chord.graces {
                                put(grace.id, grace.id);
                                grace.notes.iter().for_each(|note| put(note.id, grace.id));
                            }
                        }
                        Event::Rest(rest) => put(rest.id, rest.id),
                    }
                }
            }
        }
    }
    holders
}

impl Editing {
    /// Ties, slurs, octave lines, hairpins and pedals of the staves the changes
    /// are on: what the lines join now and did not before is added, and what
    /// they join no longer is taken out.
    pub(super) fn joins(&mut self, changes: &[Change]) {
        let staves: BTreeSet<StaffAt> = changes.iter().map(|change| change.staff).collect();
        let parts: BTreeSet<usize> = staves.iter().map(|&(part, _)| part).collect();
        for part in parts {
            let mut old_curves = Vec::new();
            let mut new_curves = Vec::new();
            for &staff in staves.iter().filter(|staff| staff.0 == part) {
                let times = self.metres[part][staff.1].clone();
                let old = noted(&self.before, &self.written.bars, &times, staff, &[]);
                let old = pair(&self.before, staff, &old);
                let new = noted(&self.next, &self.written.bars, &times, staff, changes);
                let new = pair(&self.next, staff, &new);
                self.errors(staff, changes, &old.errors, &new.errors);
                self.directions(staff, changes, &old, &new);
                old_curves.extend(old.curves);
                new_curves.extend(new.curves);
            }
            self.curves(part, &staves, changes, &old_curves, new_curves);
        }
    }

    /// Says what a line leaves open.
    fn errors(
        &mut self,
        staff: StaffAt,
        changes: &[Change],
        old: &[build::Error],
        new: &[build::Error],
    ) {
        for error in new {
            let held = old.iter().any(|held| {
                (held.code, held.at.voice, held.bar, held.onset)
                    == (error.code, error.at.voice, error.bar, error.onset)
            });
            // What is left open on a bar no line wrote is what a line took
            // away, and is lost rather than at fault.
            let change = changes.iter().find(|change| {
                (change.staff, change.bar, change.number) == (staff, error.bar, error.at.voice)
            });
            let (false, Some(change)) = (held, change) else {
                continue;
            };
            let mut finding = Finding::error(error.code, error.message.clone());
            finding.beat = Some(place::beat(error.onset, &self.time(staff, error.bar)));
            self.fail(finding, error.bar, staff, change.voice, change.line);
        }
    }

    fn curves(
        &mut self,
        part: usize,
        staves: &BTreeSet<StaffAt>,
        changes: &[Change],
        old: &[Curve],
        new: Vec<Curve>,
    ) {
        let was = holders(&self.before.parts[part]);
        let is = holders(&self.next.parts[part]);
        let same_kind = |a: SpannerKind, b: SpannerKind| {
            std::mem::discriminant(&a) == std::mem::discriminant(&b)
        };
        let key = |curve: &Curve| (curve.from, curve.to);
        let changed = |staff: usize, bar: usize, number: u8| {
            changes.iter().any(|change| {
                (change.staff, change.bar, change.number) == ((part, staff), bar, number)
            })
        };
        // The new curves that nothing holds yet.
        let mut free: Vec<bool> = new
            .iter()
            .map(|curve| {
                !old.iter()
                    .any(|held| key(held) == key(curve) && held.kind == curve.kind)
            })
            .collect();

        let spanners = self.before.parts[part].spanners.clone();
        let mut kept = Vec::new();
        for mut spanner in spanners {
            let ends = (was.get(&spanner.from), was.get(&spanner.to));
            let (Some(&from), Some(&to)) = ends else {
                kept.push(spanner);
                continue;
            };
            if !staves.contains(&(part, from.1)) && !staves.contains(&(part, to.1)) {
                kept.push(spanner);
                continue;
            }
            let normal = match spanner.kind {
                SpannerKind::Tie => (spanner.from, spanner.to),
                _ => (from.0, to.0),
            };
            let survives = is.contains_key(&spanner.from) && is.contains_key(&spanner.to);
            let shown = old
                .iter()
                .find(|held| same_kind(held.kind, spanner.kind) && key(held) == normal);
            let Some(shown) = shown else {
                // The form cannot write it, so it stays with its notes.
                if survives {
                    kept.push(spanner);
                } else {
                    let name = kind_name(spanner.kind);
                    let article = if name.starts_with('o') { "an" } else { "a" };
                    let what = format!("{article} {name}");
                    self.lose(from.2, Some((part, from.1)), None, &what);
                }
                continue;
            };
            if new
                .iter()
                .any(|held| same_kind(held.kind, spanner.kind) && key(held) == normal)
            {
                kept.push(spanner);
                continue;
            }
            // The same curve with an end that moved, or whose note is new.
            let candidates = |wanted: &dyn Fn(&Curve) -> bool| {
                (0..new.len()).find(|&at| {
                    free[at] && same_kind(new[at].kind, spanner.kind) && wanted(&new[at])
                })
            };
            let found = candidates(&|held| (held.starts, held.ends) == (shown.starts, shown.ends))
                .or_else(|| candidates(&|held| held.from == normal.0 || held.to == normal.1));
            match found {
                Some(at) => {
                    free[at] = false;
                    spanner.kind = new[at].kind;
                    spanner.from = new[at].from;
                    spanner.to = new[at].to;
                    kept.push(spanner);
                }
                // Both ends on lines that were written again: the lines say it
                // is gone.
                None => {
                    if !(changed(from.1, from.2, from.3) && changed(to.1, to.2, to.3)) {
                        let number = place::number(&self.before, from.2).unwrap_or_default();
                        let what = format!("the {} from bar {number}", kind_name(spanner.kind));
                        self.lose(to.2, Some((part, to.1)), None, &what);
                    }
                }
            }
        }
        for (curve, free) in new.iter().zip(free) {
            if free {
                let mut spanner = Spanner::new(curve.kind, curve.from, curve.to);
                spanner.id = self.mint();
                kept.push(spanner);
            }
        }
        self.next.parts[part].spanners = kept;
    }

    /// The directions of hairpins and pedals.
    fn directions(&mut self, staff: StaffAt, changes: &[Change], old: &Paired, new: &Paired) {
        let (part, held) = staff;
        let same = |a: &build::Joined, b: &build::Joined| {
            (a.line, a.starts, a.ends) == (b.line, b.starts, b.ends)
        };
        // Whether the note at `spot` is one of a voice with new rhythm.
        let reset = |score: &Score, spot: Spot| {
            let measure = &score.parts[part].staves[held].measures[spot.bar];
            let number = measure.voices[spot.voice].number;
            changes.iter().any(|change| {
                (change.staff, change.bar, change.number) == (staff, spot.bar, number)
                    && change.rhythm
            })
        };
        let written = |bar: usize| {
            changes
                .iter()
                .any(|change| change.staff == staff && change.bar == bar)
        };
        let start_of = |line: LineKind| {
            move |kind: &DirectionKind| match kind {
                DirectionKind::HairpinStart { shape, .. } => {
                    line == match shape {
                        otofu_model::Hairpin::Crescendo => LineKind::Cresc,
                        otofu_model::Hairpin::Diminuendo => LineKind::Dim,
                    }
                }
                DirectionKind::PedalDown { .. } => line == LineKind::Pedal,
                _ => false,
            }
        };

        // Those to hang, with where. Each end is seen to on its own, so that
        // the one that stays is not touched.
        let mut hung: Vec<(Spot, Beats, Direction)> = Vec::new();
        let mut partners = vec![false; new.joined.len()];
        for joined in &old.joined {
            let kept = new.joined.iter().find(|held| same(held, joined));
            // Otherwise the same line with one of its ends elsewhere.
            let partner = kept.is_none().then(|| {
                (0..new.joined.len()).find(|&at| {
                    let held = &new.joined[at];
                    !partners[at]
                        && held.line == joined.line
                        && (held.starts == joined.starts || held.ends == joined.ends)
                        && !old.joined.iter().any(|was| same(was, held))
                })
            });
            let partner = partner.flatten();
            if let Some(at) = partner {
                partners[at] = true;
            }
            let now = kept.or_else(|| partner.map(|at| &new.joined[at]));
            let (from, to) = (joined.starts, joined.ends);
            let start_stays = now.is_some_and(|now| now.starts == from);
            let stop_stays = now.is_some_and(|now| now.ends == to);
            // An end that stays is hung again where its note is new.
            let start_moves = !start_stays || now.is_some_and(|now| reset(&self.next, now.from));
            let stop_moves = !stop_stays || now.is_some_and(|now| reset(&self.next, now.to));
            if !start_moves && !stop_moves {
                continue;
            }

            let time = self.time(staff, from.0);
            let measure = &mut self.next.parts[part].staves[held].measures[from.0];
            let number = find_direction(measure, &time, from.1, start_of(joined.line)).and_then(
                |(voice, event, index)| match measure.voices[voice].events[event].directions()
                    [index]
                    .kind
                {
                    DirectionKind::HairpinStart { number, .. } => Some(number),
                    _ => None,
                },
            );
            let start = start_moves
                .then(|| take_direction(measure, &time, from.1, start_of(joined.line)))
                .flatten();
            let time = self.time(staff, to.0);
            let measure = &mut self.next.parts[part].staves[held].measures[to.0];
            let stop = stop_moves
                .then(|| {
                    take_direction(measure, &time, to.1, |kind| match kind {
                        DirectionKind::HairpinStop { number: held } => Some(*held) == number,
                        DirectionKind::PedalUp => joined.line == LineKind::Pedal,
                        _ => false,
                    })
                })
                .flatten();

            let Some(now) = now else {
                if !(written(from.0) && written(to.0)) {
                    let number = place::number(&self.before, from.0).unwrap_or_default();
                    let name = match joined.line {
                        LineKind::Cresc => "crescendo",
                        LineKind::Dim => "diminuendo",
                        _ => "pedal",
                    };
                    self.lose(
                        to.0,
                        Some(staff),
                        None,
                        &format!("the {name} from bar {number}"),
                    );
                }
                continue;
            };
            let (mut new_start, mut new_stop) = build::line_ends(now);
            if let (
                Some(number),
                DirectionKind::HairpinStart { number: first, .. },
                DirectionKind::HairpinStop { number: last },
            ) = (number, &mut new_start.kind, &mut new_stop.kind)
            {
                (*first, *last) = (number, number);
            }
            if start_moves {
                let direction = start.filter(|_| start_stays).unwrap_or(new_start);
                hung.push((now.from, Beats::default(), direction));
            }
            if stop_moves {
                let direction = stop.filter(|_| stop_stays).unwrap_or(new_stop);
                hung.push((now.to, now.offset, direction));
            }
        }
        for (at, joined) in new.joined.iter().enumerate() {
            if partners[at] || old.joined.iter().any(|held| same(held, joined)) {
                continue;
            }
            let (mut start, mut stop) = build::line_ends(joined);
            let used: HashSet<u8> = self.next.parts[part].staves[held].measures
                [joined.starts.0..=joined.ends.0]
                .iter()
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
                .flat_map(Event::directions)
                .filter_map(|direction| match direction.kind {
                    DirectionKind::HairpinStart { number, .. } => Some(number),
                    _ => None,
                })
                .collect();
            let free = (1..=u8::MAX).find(|number| !used.contains(number));
            for direction in [&mut start, &mut stop] {
                match &mut direction.kind {
                    DirectionKind::HairpinStart { number, .. }
                    | DirectionKind::HairpinStop { number } => *number = free.unwrap_or(1),
                    _ => {}
                }
            }
            hung.push((joined.from, Beats::default(), start));
            hung.push((joined.to, joined.offset, stop));
        }
        for &(spot, at, _) in &old.changes {
            let kept = new.changes.iter().any(|held| held.1 == at);
            if !kept {
                let time = self.time(staff, at.0);
                let measure = &mut self.next.parts[spot.part].staves[spot.staff].measures[at.0];
                take_direction(measure, &time, at.1, |kind| {
                    *kind == DirectionKind::PedalChange
                });
            }
        }
        for &(spot, at, _) in &new.changes {
            if !old.changes.iter().any(|held| held.1 == at) {
                let change = build::direction(DirectionKind::PedalChange);
                hung.push((spot, Beats::default(), change));
            }
        }
        for (spot, offset, direction) in hung {
            let measure = &mut self.next.parts[spot.part].staves[spot.staff].measures[spot.bar];
            measure.voices[spot.voice].events[spot.event]
                .directions_mut()
                .push(Direction {
                    offset,
                    ..direction
                });
        }
    }
}
