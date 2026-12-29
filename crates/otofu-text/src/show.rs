//! A score in the text form, with what the form cannot say named in a comment
//! under its bar.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use otofu_model::score::{is_dynamic_name, is_for_the_score, is_position, is_tempo_words};
use otofu_model::{
    Arpeggio, Barline, Beats, Break, Chord, Clef, ClefShape, Direction, DirectionKind, Duration,
    Event, Family, FermataShape, GroupSymbol, Id, Instrument, Key, Measure, Note, NoteValue,
    NoteheadShape, Part, Placement, Score, SpannerKind, Staff, Syllabic, TimeSignature, Transpose,
    TupletNumber, TupletRatio, Voice,
};
pub(crate) use otofu_session::parts::{first_clef, key_reference};
use otofu_session::parts::{metres, played, playing, state_at};

use crate::build;
use crate::check::same_sound;
use crate::drums;
use crate::form::{
    self, BarRef, Body, Field, Head, ItemValue, Length, LineKind, Mark, Statement, SwitchSpec,
};
use crate::place;

/// `bars` of `score` as text, after the header. Of the parts only those in
/// `parts` are written, or all where it is empty.
pub fn show(score: &Score, bars: Range<usize>, parts: &[Id]) -> String {
    script(score, bars, parts).to_string()
}

/// As [`show`], before it is written out.
pub fn script(score: &Score, bars: Range<usize>, parts: &[Id]) -> form::Script {
    // Curves name notes by id, which a score built by hand may not have.
    let mut score = score.clone();
    score.assign_ids();

    // Signs that are printed though nothing asks for them.
    let mut unneeded = HashSet::new();
    score.read_signs(|note, needed| {
        if needed.is_none() && note.accidental.is_some() {
            unneeded.insert(note.id);
        }
    });

    let told = told(&score);
    let shown: Vec<usize> = (0..score.parts.len())
        .filter(|&part| parts.is_empty() || parts.contains(&score.parts[part].id))
        .collect();
    let ids = place::part_ids(&score);
    let mut names = Names::default();
    let analyses: Vec<Analysis> = score
        .parts
        .iter()
        .enumerate()
        .map(|(index, part)| Analysis::read(&score, index, part, &mut names))
        .collect();

    let mut writer = Writer {
        score: &score,
        ids,
        shown,
        told,
        unneeded,
        analyses,
        names,
        lines: Vec::new(),
    };
    writer.header();
    writer.bars(bars);
    form::Script {
        lines: writer
            .lines
            .into_iter()
            .map(|statement| form::Line {
                number: 0,
                statement,
            })
            .collect(),
    }
}

/// By part, the instrument that `instrument=` has to say: the one the part holds
/// where what the script says of it otherwise reads as something else.
fn told(score: &Score) -> Vec<Option<Instrument>> {
    if score.parts.iter().all(|part| part.instrument.is_none()) {
        return vec![None; score.parts.len()];
    }
    let mut unsaid = score.clone();
    for part in &mut unsaid.parts {
        part.instrument = None;
        // The form has no printed forms, so no script reads them back.
        part.name_display = None;
    }
    score
        .parts
        .iter()
        .enumerate()
        .map(|(at, part)| {
            part.instrument.filter(|&held| {
                held.row().family != Family::Staves && played(&unsaid, at) != Some(held)
            })
        })
        .collect()
}

/// What the form cannot say, by bar, part, staff and voice. A part of
/// [`WHOLE_BAR`] is for what concerns no staff.
#[derive(Default)]
struct Names(BTreeMap<(usize, usize, usize, u8), Vec<&'static str>>);

const WHOLE_BAR: usize = usize::MAX;

impl Names {
    fn add(&mut self, bar: usize, part: usize, staff: usize, voice: u8, what: &'static str) {
        let held = self.0.entry((bar, part, staff, voice)).or_default();
        if !held.contains(&what) {
            held.push(what);
        }
    }

    fn bar(&mut self, bar: usize, what: &'static str) {
        self.add(bar, WHOLE_BAR, 0, 1, what);
    }
}

/// What `show` writes on one bar line, and the key and metre it has said last
/// by then.
#[derive(Default)]
pub(crate) struct BarLine {
    pub(crate) items: Vec<form::Item>,
    pub(crate) key: Option<ItemValue>,
    pub(crate) time: Option<ItemValue>,
}

/// The bar line at `index` alone, for a caller that asks after each change: the
/// text of the whole score costs far more. Every note of `score` has an id.
pub(crate) fn bar_line(score: &Score, index: usize) -> BarLine {
    let mut writer = Writer {
        score,
        ids: place::part_ids(score),
        shown: Vec::new(),
        told: Vec::new(),
        unneeded: HashSet::new(),
        // A bar line asks for the metres alone.
        analyses: score
            .parts
            .iter()
            .map(|part| Analysis {
                metres: part.staves.iter().map(metres).collect(),
                voices: Vec::new(),
                extras: HashMap::new(),
                refused: HashMap::new(),
                tied: HashSet::new(),
                reached: HashSet::new(),
            })
            .collect(),
        names: Names::default(),
        lines: Vec::new(),
    };
    let mut now = InForce {
        key: Key::default(),
        time: TimeSignature::new(4, 4),
        clefs: Vec::new(),
        ending: None,
        held: HashSet::new(),
    };
    let mut keys = Keys::new(score);
    let mut line = BarLine::default();
    // The bars before are gone through for what they leave in force.
    for at in 0..=index {
        let (_, items) = writer.items(at, &mut now, &mut keys);
        for item in &items {
            match item.value {
                ItemValue::Key(_) => line.key = Some(item.value.clone()),
                ItemValue::Time(_) => line.time = Some(item.value.clone()),
                _ => {}
            }
        }
        line.items = items;
    }
    line
}

/// The main note or rest of an event, after its grace notes.
const MAIN: usize = usize::MAX;

/// A grace note, chord or rest of a part. The order of two in one voice is the
/// order they are played in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Spot {
    staff: usize,
    bar: usize,
    /// As the source numbers it.
    voice: u8,
    event: usize,
    /// The index of the grace note, or [`MAIN`].
    grace: usize,
}

/// A spot in the order its voice is played.
struct Played<'a> {
    spot: Spot,
    /// None for a rest.
    notes: &'a [Note],
    /// Whether the text has tokens for its pitches.
    written: bool,
}

/// The marks of a spot that are not read off the event itself.
#[derive(Default)]
struct Extra {
    slur_ends: usize,
    slur_starts: usize,
    line_ends: Vec<Mark>,
    line_starts: Vec<Mark>,
    /// Words and dynamics hung on another event that stand at this one.
    moved: Vec<Mark>,
}

/// An event of a bar and when it sounds in it.
#[derive(Clone, Copy)]
struct Timed {
    spot: Spot,
    onset: Beats,
    end: Beats,
}

/// Of the events, the one that starts nearest to `moment`: the earlier of two
/// that are as near, and the one in `voice` of two that start together.
fn nearest(events: &[Timed], voice: u8, moment: Beats) -> Option<Timed> {
    events
        .iter()
        .min_by_key(|event| {
            (
                distance(event.onset, moment),
                event.onset,
                event.spot.voice != voice,
                event.spot.voice,
            )
        })
        .copied()
}

fn distance(a: Beats, b: Beats) -> Beats {
    if a > b { a - b } else { b - a }
}

/// How far from a note a mark may stand and still be that note's. A source
/// places words and dynamics freely, to draw them clear of one another.
fn nudge() -> Beats {
    Beats::new(1, 16)
}

/// `moment` as a beat can say it: the start of the nearest note a hair away,
/// else the nearest ninety-sixth, which has the halves and the triplets.
pub(crate) fn tidy(moment: Beats, onsets: impl Iterator<Item = Beats>) -> Beats {
    let hair = Beats::new(1, 64);
    onsets
        .filter(|&onset| distance(onset, moment) <= hair)
        // Two may be a hair away where the notes are as short as that.
        .min_by_key(|&onset| (distance(onset, moment), onset))
        .unwrap_or_else(|| (moment * 96).round() / 96)
}

/// [`tidy`] for a bar item. A sign in words may stand at the end of its bar,
/// which is no note's start and may be a hair after the last.
pub(crate) fn tidy_item(
    value: &ItemValue,
    moment: Beats,
    onsets: impl Iterator<Item = Beats>,
    end: Beats,
) -> Beats {
    let at_the_end = matches!(value, ItemValue::Sign(Some(sign)) if sign.words().is_some());
    tidy(moment, onsets.chain(at_the_end.then_some(end)))
}

/// What of a part has to be worked out before its bars are written.
struct Analysis {
    /// By staff and bar.
    metres: Vec<Vec<TimeSignature>>,
    /// The number the text gives each voice, by staff and source number.
    voices: Vec<HashMap<u8, u8>>,
    extras: HashMap<Spot, Extra>,
    /// Why an event has no token of its own, by the spot of its main note.
    refused: HashMap<Spot, &'static str>,
    /// The notes with a tie the text writes, and those such a tie leads to.
    tied: HashSet<Id>,
    reached: HashSet<Id>,
}

fn timed(staff: usize, bar: usize, measure: &Measure, time: &TimeSignature) -> Vec<Timed> {
    let mut events = Vec::new();
    for voice in &measure.voices {
        let mut onset = Beats::from_integer(0);
        for (event, held) in voice.events.iter().enumerate() {
            let end = onset + held.whole_notes(time);
            events.push(Timed {
                spot: Spot {
                    staff,
                    bar,
                    voice: voice.number,
                    event,
                    grace: MAIN,
                },
                onset,
                end,
            });
            onset = end;
        }
    }
    events
}

impl Analysis {
    fn read(score: &Score, part: usize, held: &Part, names: &mut Names) -> Self {
        let metres: Vec<Vec<TimeSignature>> = held.staves.iter().map(metres).collect();
        let voices = held
            .staves
            .iter()
            .map(|staff| {
                let numbers: BTreeSet<u8> = staff
                    .measures
                    .iter()
                    .flat_map(|measure| &measure.voices)
                    .map(|voice| voice.number)
                    .collect();
                numbers
                    .into_iter()
                    .map(|number| (number, place::voice_number(staff, number)))
                    .collect()
            })
            .collect();
        let mut analysis = Self {
            metres,
            voices,
            extras: HashMap::new(),
            refused: refusals(score, part, held),
            tied: HashSet::new(),
            reached: HashSet::new(),
        };
        analysis.curves(part, held, names);
        for (staff, held) in held.staves.iter().enumerate() {
            analysis.lines(part, staff, held, names);
        }
        analysis
    }

    fn name(&self, names: &mut Names, part: usize, spot: Spot, what: &'static str) {
        let voice = self.voices[spot.staff][&spot.voice];
        names.add(spot.bar, part, spot.staff, voice, what);
    }

    /// Ties, slurs, octave lines and the curves the form has no mark for.
    fn curves(&mut self, part: usize, held: &Part, names: &mut Names) {
        // The spots of each voice in order, and where each id is.
        let mut order: HashMap<(usize, u8), Vec<Played>> = HashMap::new();
        let mut places: HashMap<Id, (Spot, Option<usize>)> = HashMap::new();
        for (staff, held) in held.staves.iter().enumerate() {
            for (bar, measure) in held.measures.iter().enumerate() {
                for voice in &measure.voices {
                    let line = order.entry((staff, voice.number)).or_default();
                    for (event, held) in voice.events.iter().enumerate() {
                        let spot = |grace| Spot {
                            staff,
                            bar,
                            voice: voice.number,
                            event,
                            grace,
                        };
                        let written = !self.refused.contains_key(&spot(MAIN));
                        match held {
                            Event::Chord(chord) => {
                                for (index, grace) in chord.graces.iter().enumerate() {
                                    let at = spot(index);
                                    places.insert(grace.id, (at, None));
                                    for (note, held) in grace.notes.iter().enumerate() {
                                        places.insert(held.id, (at, Some(note)));
                                    }
                                    line.push(Played {
                                        spot: at,
                                        notes: &grace.notes,
                                        written,
                                    });
                                }
                                let at = spot(MAIN);
                                places.insert(chord.id, (at, None));
                                for (note, held) in chord.notes.iter().enumerate() {
                                    places.insert(held.id, (at, Some(note)));
                                }
                                line.push(Played {
                                    spot: at,
                                    notes: &chord.notes,
                                    written,
                                });
                            }
                            Event::Rest(rest) => {
                                places.insert(rest.id, (spot(MAIN), None));
                                line.push(Played {
                                    spot: spot(MAIN),
                                    notes: &[],
                                    written,
                                });
                            }
                        }
                    }
                }
            }
        }
        let index_of: HashMap<Spot, usize> = order
            .values()
            .flat_map(|line| {
                line.iter()
                    .enumerate()
                    .map(|(index, held)| (held.spot, index))
            })
            .collect();

        // The grace notes of an event without a token are not written, so
        // nothing can end on one.
        let lost = |spot: Spot| {
            spot.grace != MAIN && !order[&(spot.staff, spot.voice)][index_of[&spot]].written
        };

        let mut slurs: BTreeMap<(usize, u8), Vec<(Spot, Spot)>> = BTreeMap::new();
        let mut octaves = Vec::new();
        for spanner in &held.spanners {
            // An end that names nothing is a fault of structure.
            let (Some(&(from, from_note)), Some(&(to, to_note))) =
                (places.get(&spanner.from), places.get(&spanner.to))
            else {
                continue;
            };
            let same_voice = (from.staff, from.voice) == (to.staff, to.voice);
            match spanner.kind {
                SpannerKind::Tie => {
                    let line = &order[&(from.staff, from.voice)];
                    let at = index_of[&from];
                    let (Some(from_note), Some(to_note)) = (from_note, to_note) else {
                        continue;
                    };
                    let end = &order[&(to.staff, to.voice)][index_of[&to]];
                    let pitch = drums::tone(&line[at].notes[from_note]);
                    // One between two sounds is wrong, and written where it
                    // stands so that the line can leave it out.
                    let wrong = same_voice
                        && line[at].written
                        && end.written
                        && line.get(at + 1).is_some_and(|next| next.spot == to)
                        && !same_sound(
                            line[at].notes[from_note].placement,
                            end.notes[to_note].placement,
                        );
                    let refusal = if wrong {
                        self.tied.insert(spanner.from);
                        continue;
                    } else if !line[at].written || !end.written {
                        Some("a tie on a note without a token")
                    } else if !same_voice {
                        Some("a tie between voices")
                    } else if pitch != drums::tone(&end.notes[to_note]) {
                        Some("a tie to another pitch")
                    } else {
                        let next = line[at + 1..]
                            .iter()
                            .find(|next| next.notes.iter().any(|note| drums::tone(note) == pitch));
                        (next.map(|next| next.spot) != Some(to))
                            .then_some("a tie that skips a note")
                    };
                    match refusal {
                        Some(what) => self.name(names, part, from, what),
                        None => {
                            self.tied.insert(spanner.from);
                            self.reached.insert(spanner.to);
                        }
                    }
                }
                SpannerKind::Slur => {
                    if lost(from) || lost(to) {
                        self.name(names, part, from, "a slur on a grace note without a token");
                    } else if !same_voice {
                        self.name(names, part, from, "a slur between voices");
                    } else if from >= to {
                        self.name(names, part, from, "a slur on one note");
                    } else {
                        slurs
                            .entry((from.staff, from.voice))
                            .or_default()
                            .push((from, to));
                    }
                }
                SpannerKind::OctaveLine { octaves: by } => {
                    let line = LineKind::Octave(by);
                    if line.name().is_none() {
                        self.name(names, part, from, "an octave line of another size");
                    } else if from.staff != to.staff || (to.bar, to.event) < (from.bar, from.event)
                    {
                        self.name(names, part, from, "an octave line across staves");
                    } else {
                        octaves.push((line, from, to));
                    }
                }
                SpannerKind::Glissando { .. } => self.name(names, part, from, "a glissando"),
                SpannerKind::TrillLine => self.name(names, part, from, "a trill line"),
            }
        }

        for held in slurs.values_mut() {
            // Outermost first among those that start together.
            held.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
            let mut open: Vec<Spot> = Vec::new();
            for &(from, to) in held.iter() {
                open.retain(|&end| end > from);
                if open.last().is_some_and(|&end| end < to) {
                    self.name(names, part, from, "crossing slurs");
                    continue;
                }
                open.push(to);
                self.extras.entry(from).or_default().slur_starts += 1;
                self.extras.entry(to).or_default().slur_ends += 1;
            }
        }

        // Across the voices of a staff, since that is how the text pairs them.
        octaves.sort_by_key(|&(line, from, to)| (line, from.staff, from.bar, from.event, to.bar));
        for (line, from, to) in octaves {
            self.extras
                .entry(from)
                .or_default()
                .line_starts
                .push(Mark::Start(line));
            let end = Mark::End { line, after: false };
            let extra = self.extras.entry(to).or_default();
            match from == to {
                true => extra.line_starts.push(end),
                false => extra.line_ends.push(end),
            }
        }
    }

    /// Hairpins and pedals, which are pairs of directions, and the words and
    /// dynamics that stand at another event than the one holding them.
    fn lines(&mut self, part: usize, staff: usize, held: &Staff, names: &mut Names) {
        let sung = held
            .measures
            .iter()
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .any(|event| matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty()));
        let bars: Vec<Vec<Timed>> = held
            .measures
            .iter()
            .enumerate()
            .map(|(bar, measure)| timed(staff, bar, measure, &self.metres[staff][bar]))
            .collect();
        let mut ends: BTreeMap<(bool, u8), Vec<End>> = BTreeMap::new();
        for (bar, events) in bars.iter().enumerate() {
            for at in events {
                let Some(voice) = held.measures[bar]
                    .voices
                    .iter()
                    .find(|voice| voice.number == at.spot.voice)
                else {
                    continue;
                };
                let directions = voice.events[at.spot.event].directions();
                for (index, direction) in directions.iter().enumerate() {
                    let moment = at.onset + direction.offset;
                    let below = direction
                        .placement
                        .map_or(!sung, |side| side == Placement::Below);
                    let pedal = (true, u8::from(below));
                    let (key, turn) = match direction.kind {
                        DirectionKind::HairpinStart { number, shape } => {
                            let line = match shape {
                                otofu_model::Hairpin::Crescendo => LineKind::Cresc,
                                otofu_model::Hairpin::Diminuendo => LineKind::Dim,
                            };
                            ((false, number), Turn::Open(line))
                        }
                        DirectionKind::HairpinStop { number } => ((false, number), Turn::Close),
                        DirectionKind::PedalDown { .. } => (pedal, Turn::Open(LineKind::Pedal)),
                        DirectionKind::PedalUp => (pedal, Turn::Close),
                        DirectionKind::PedalChange => (pedal, Turn::Change),
                        _ => {
                            if moment != at.onset
                                && let Some(mark) = voice_mark(directions, index)
                            {
                                let there = nearest(events, at.spot.voice, moment)
                                    .filter(|there| distance(there.onset, moment) <= nudge());
                                match (mark, there) {
                                    (Ok(mark), Some(there)) => {
                                        self.extras.entry(there.spot).or_default().moved.push(mark);
                                    }
                                    (Ok(mark), None) => {
                                        let ends = events.iter().all(|event| event.end <= moment);
                                        let what = match mark {
                                            Mark::Dynamic(_) if ends => {
                                                "a dynamic at the end of the bar"
                                            }
                                            _ if ends => "words at the end of the bar",
                                            _ => "a mark between notes",
                                        };
                                        self.name(names, part, at.spot, what);
                                    }
                                    (Err(what), _) => self.name(names, part, at.spot, what),
                                }
                            }
                            continue;
                        }
                    };
                    ends.entry(key).or_default().push(End {
                        bar,
                        moment,
                        turn,
                        spot: at.spot,
                    });
                }
            }
        }

        let mut pairs = Vec::new();
        for ((pedal, _), mut ends) in ends {
            ends.sort_by_key(|end| (end.bar, end.moment));
            let mut open: Vec<(End, LineKind)> = Vec::new();
            for moment in ends.chunk_by(|a, b| (a.bar, a.moment) == (b.bar, b.moment)) {
                let mut closes: Vec<End> = Vec::new();
                for &end in moment {
                    match end.turn {
                        Turn::Close => closes.push(end),
                        Turn::Change if open.is_empty() => {
                            self.name(names, part, end.spot, "a line with one end");
                        }
                        Turn::Change => {
                            match nearest(&bars[end.bar], end.spot.voice, end.moment)
                                .filter(|there| distance(there.onset, end.moment) <= nudge())
                            {
                                Some(there) => self
                                    .extras
                                    .entry(there.spot)
                                    .or_default()
                                    .line_ends
                                    .push(Mark::PedalChange),
                                None => self.name(names, part, end.spot, "a mark between notes"),
                            }
                        }
                        Turn::Open(_) => {}
                    }
                }
                // What was open closes before anything opens at the same
                // moment, and what is left over closes what opened there.
                let before = closes.len().min(open.len());
                for (stop, (start, line)) in closes.drain(..before).zip(open.drain(..before)) {
                    pairs.push((line, start, stop));
                }
                for &end in moment {
                    let Turn::Open(line) = end.turn else {
                        continue;
                    };
                    if pedal && !open.is_empty() {
                        self.name(names, part, end.spot, "a pedal put down again");
                        continue;
                    }
                    open.push((end, line));
                }
                for stop in closes {
                    match open.is_empty() {
                        true => self.name(names, part, stop.spot, "a line with one end"),
                        false => {
                            let (start, line) = open.remove(0);
                            pairs.push((line, start, stop));
                        }
                    }
                }
            }
            for (start, _) in open {
                self.name(names, part, start.spot, "a line with one end");
            }
        }

        pairs.sort_by_key(|&(line, start, stop)| {
            (
                line,
                (start.bar, start.moment),
                std::cmp::Reverse((stop.bar, stop.moment)),
            )
        });
        let mut reached: Vec<(LineKind, usize, Beats)> = Vec::new();
        for (line, start, stop) in pairs {
            reached.retain(|&(held, bar, moment)| {
                held == line && (bar, moment) > (start.bar, start.moment)
            });
            // The text closes the line of a kind that opened last.
            if reached
                .last()
                .is_some_and(|&(_, bar, moment)| (bar, moment) < (stop.bar, stop.moment))
            {
                self.name(names, part, start.spot, "overlapping lines");
                continue;
            }
            if (stop.bar, stop.moment) <= (start.bar, start.moment) {
                self.name(names, part, start.spot, "a line of no length");
                continue;
            }
            // A line that swells and fades under one long note of its voice has
            // no notes of its own to run between, unless its ends fall on notes
            // all the same: a long note of another voice says nothing of that.
            let on_notes = bars[start.bar]
                .iter()
                .any(|note| note.spot.voice == start.spot.voice && note.onset == start.moment)
                && bars[stop.bar].iter().any(|note| {
                    note.spot.voice == stop.spot.voice
                        && (note.onset == stop.moment || note.end == stop.moment)
                });
            let within = !on_notes
                && start.bar == stop.bar
                && bars[start.bar].iter().any(|note| {
                    note.spot.voice == start.spot.voice
                        && note.onset <= start.moment
                        && stop.moment <= note.end
                        && (stop.moment - start.moment) * 4 < (note.end - note.onset) * 3
                });
            if within {
                self.name(names, part, start.spot, "a line within one note");
                continue;
            }
            // A source draws these from and to anywhere; the text runs them
            // between the notes nearest to their ends.
            let Some(from) = nearest(&bars[start.bar], start.spot.voice, start.moment) else {
                self.name(names, part, start.spot, "a line between notes");
                continue;
            };
            let events = &bars[stop.bar];
            let later = |point: Beats| stop.bar > from.spot.bar || point > from.onset;
            let starts = events.iter().map(|event| (event.onset, false, *event));
            let ends = events
                .iter()
                .filter(|end| events.iter().all(|event| event.onset != end.end))
                .map(|event| (event.end, true, *event));
            let to = starts
                .chain(ends)
                .filter(|&(point, ..)| later(point))
                .min_by_key(|&(point, _, event)| {
                    (
                        distance(point, stop.moment),
                        point,
                        event.spot.voice != stop.spot.voice,
                        event.spot.voice,
                    )
                });
            let Some((_, after, to)) = to else {
                self.name(names, part, start.spot, "a line between notes");
                continue;
            };
            // Where the line's first note ends it, naming that note alone says
            // so; any other note is ended after.
            let after = after && from.spot != to.spot;
            reached.push((line, stop.bar, stop.moment));
            self.extras
                .entry(from.spot)
                .or_default()
                .line_starts
                .push(Mark::Start(line));
            let end = Mark::End { line, after };
            let extra = self.extras.entry(to.spot).or_default();
            match from.spot == to.spot {
                true => extra.line_starts.push(end),
                false => extra.line_ends.push(end),
            }
        }
    }
}

/// An end of a hairpin or a pedal.
#[derive(Clone, Copy)]
struct End {
    bar: usize,
    /// In its bar.
    moment: Beats,
    turn: Turn,
    spot: Spot,
}

#[derive(Clone, Copy)]
enum Turn {
    Open(LineKind),
    Close,
    Change,
}

/// The mark a direction of one staff is on a note, what stops it from being
/// one, or `None` where it is not for a note at all.
pub(crate) fn voice_mark(
    directions: &[Direction],
    index: usize,
) -> Option<Result<Mark, &'static str>> {
    match &directions[index].kind {
        DirectionKind::Dynamic(name) => Some(match is_dynamic_name(name) {
            true => Ok(Mark::Dynamic(name.clone())),
            false => Err("a dynamic of another name"),
        }),
        DirectionKind::Words {
            text, italic, bold, ..
        } => {
            if sign_of(&directions[index].kind).is_some() || is_for_the_score(directions, index) {
                return None;
            }
            Some(match (italic, bold) {
                (true, false) => Ok(Mark::Text(text.clone())),
                (false, false) => Ok(Mark::Tech(text.clone())),
                (false, true) if is_position(text) => Ok(Mark::Tech(text.clone())),
                _ => Err("words in another style"),
            })
        }
        DirectionKind::DashesStart { .. } => Some(Err("dashes")),
        DirectionKind::BracketStart { .. } => Some(Err("a line bracket")),
        _ => None,
    }
}

/// The repeat sign a direction is, as the editors make them.
fn sign_of(kind: &DirectionKind) -> Option<form::Sign> {
    match kind {
        DirectionKind::Segno => Some(form::Sign::Segno),
        DirectionKind::Coda => Some(form::Sign::Coda),
        DirectionKind::Words {
            text, bold: true, ..
        } => form::Sign::ALL.into_iter().find(|sign| {
            sign.words()
                .is_some_and(|words| text.trim().eq_ignore_ascii_case(words))
        }),
        _ => None,
    }
}

/// The bar item a direction is, and its offset from its event.
pub(crate) fn score_item(directions: &[Direction], index: usize) -> Option<(ItemValue, Beats)> {
    let direction = &directions[index];
    if let Some(sign) = sign_of(&direction.kind) {
        return Some((ItemValue::Sign(Some(sign)), direction.offset));
    }
    let value = match &direction.kind {
        DirectionKind::Words { text, .. } if is_for_the_score(directions, index) => {
            match is_tempo_words(directions, index) {
                true => ItemValue::Tempo(Some(text.clone())),
                false => ItemValue::TempoChange(Some(text.clone())),
            }
        }
        DirectionKind::Rehearsal { text, .. } => ItemValue::Rehearsal(Some(text.clone())),
        DirectionKind::Metronome {
            beat,
            dots,
            per_minute,
            ..
        } => {
            // The mark stands with the words written before it, wherever its
            // own offset puts its playback.
            let offset = index
                .checked_sub(1)
                .filter(|&before| is_tempo_words(directions, before))
                .map_or(direction.offset, |before| directions[before].offset);
            let mark = form::Metronome {
                beat: *beat,
                dots: *dots,
                per_minute: per_minute.clone(),
            };
            return Some((ItemValue::Metronome(Some(mark)), offset));
        }
        _ => return None,
    };
    Some((value, direction.offset))
}

/// The value and dots that last `length`, where one does.
fn value_of(length: Beats) -> Option<Length> {
    NoteValue::ALL.into_iter().skip(1).find_map(|value| {
        (0..=2u8)
            .find(|&dots| Duration::dotted(value, dots).whole_notes(&TimeSignature::Free) == length)
            .map(|dots| Length::Value { value, dots })
    })
}

/// What an event says it lasts, leaving its tuplet aside.
fn length_of(duration: Duration) -> Length {
    match duration {
        Duration::Measure => Length::Bar,
        Duration::Exact(length) => value_of(length).unwrap_or(Length::Exact(length)),
        Duration::Written { value, dots, .. } => match form::value_name(value) {
            Some(_) => Length::Value { value, dots },
            None => Length::Exact(Duration::dotted(value, dots).whole_notes(&TimeSignature::Free)),
        },
    }
}

/// The events of a part that have no token of their own, each with why.
fn refusals(score: &Score, part: usize, held: &Part) -> HashMap<Spot, &'static str> {
    let mut refused = HashMap::new();
    for (staff, held) in held.staves.iter().enumerate() {
        let mut clef = Clef::TREBLE;
        for (bar, measure) in held.measures.iter().enumerate() {
            clef = measure.attributes.clef.unwrap_or(clef);
            for voice in &measure.voices {
                for (event, held) in voice.events.iter().enumerate() {
                    clef = held.clef_change().unwrap_or(clef);
                    let percussion = clef.shape == ClefShape::Percussion;
                    if let Some(why) = unwritable(score, part, percussion, held) {
                        let spot = Spot {
                            staff,
                            bar,
                            voice: voice.number,
                            event,
                            grace: MAIN,
                        };
                        refused.insert(spot, why);
                    }
                }
            }
            clef = measure.closing_clef.unwrap_or(clef);
        }
    }
    refused
}

/// Why an event has no token of its own. A rest always has one, so that what
/// is written `x` takes a syllable as any note does. A drum has a name only on
/// a percussion staff.
fn unwritable(score: &Score, part: usize, percussion: bool, event: &Event) -> Option<&'static str> {
    let Event::Chord(chord) = event else {
        return None;
    };
    if matches!(length_of(event.duration()), Length::Exact(_) | Length::Bar) {
        return Some("a length without a written value");
    }
    if chord
        .graces
        .iter()
        .any(|grace| form::value_name(grace.value).is_none())
    {
        return Some("a length without a written value");
    }
    let notes = chord.graces.iter().flat_map(|grace| &grace.notes);
    for note in notes.chain(&chord.notes) {
        match note.pitch() {
            None if !percussion || drums::written(score, part, note).is_none() => {
                return Some("drum notes");
            }
            Some(pitch) if !matches!(pitch.alter_quarters, -4 | -2 | 0 | 2 | 4) => {
                return Some("quarter tones");
            }
            None | Some(_) => {}
        }
    }
    None
}

pub(crate) fn starts_and_stops(event: &Event) -> (bool, bool, TupletNumber) {
    match event {
        Event::Chord(chord) => (
            chord.tuplet_start,
            chord.tuplet_stop,
            chord.tuplet_style.number,
        ),
        Event::Rest(rest) => (
            rest.tuplet_start,
            rest.tuplet_stop,
            rest.tuplet_style.number,
        ),
    }
}

/// The events of a voice cut into those of one tuplet and those of none.
pub(crate) fn tuplets(events: &[Event]) -> Vec<(Range<usize>, Option<TupletRatio>)> {
    let mut groups = Vec::new();
    let mut at = 0;
    while at < events.len() {
        let Some(ratio) = events[at].duration().tuplet() else {
            groups.push((at..at + 1, None));
            at += 1;
            continue;
        };
        let (opened, ..) = starts_and_stops(&events[at]);
        let mut end = at;
        let mut written = Beats::from_integer(0);
        loop {
            let event = &events[end];
            written += event.whole_notes(&TimeSignature::Free)
                * Beats::new(ratio.actual.into(), ratio.normal.max(1).into());
            end += 1;
            let (_, stops, _) = starts_and_stops(event);
            let goes_on = events.get(end).is_some_and(|next| {
                next.duration().tuplet() == Some(ratio) && !starts_and_stops(next).0
            });
            // Members no start opens, as some imports have them, make a group
            // as soon as they add up to a whole one.
            let unit = written / i64::from(ratio.actual.max(1));
            let complete = *unit.numer() == 1 && (*unit.denom() as u64).is_power_of_two();
            if stops || !goes_on || !opened && complete {
                break;
            }
        }
        groups.push((at..end, Some(ratio)));
        at = end;
    }
    groups
}

/// Writes `length` unless the note or rest before it on the line had it.
fn carried(before: &mut Option<Length>, length: Length) -> Option<Length> {
    if *before == Some(length) {
        return None;
    }
    // A value carries; a whole bar or a fraction has to be said each time.
    *before = matches!(length, Length::Value { .. }).then_some(length);
    Some(length)
}

struct Writer<'a> {
    score: &'a Score,
    ids: Vec<String>,
    /// Indices of the parts to write.
    shown: Vec<usize>,
    /// See [`told`].
    told: Vec<Option<Instrument>>,
    /// Notes whose printed sign nothing asks for.
    unneeded: HashSet<Id>,
    analyses: Vec<Analysis>,
    names: Names,
    lines: Vec<Statement>,
}

/// What holds at the start of the bar being written.
struct InForce {
    /// The concert key.
    key: Key,
    time: TimeSignature,
    /// By part and staff.
    clefs: Vec<Vec<Clef>>,
    /// The numbers of the ending whose bracket is open.
    ending: Option<Vec<u8>>,
    /// Whether the last syllable of a verse is held, by part, staff, voice and
    /// verse.
    held: HashSet<(usize, usize, u8, u8)>,
}

impl Writer<'_> {
    fn staff_ref(&self, part: usize, staff: usize) -> form::StaffRef {
        form::StaffRef {
            part: self.ids[part].clone(),
            staff: (self.score.parts[part].staves.len() > 1).then_some(staff + 1),
        }
    }

    fn header(&mut self) {
        let info = &self.score.info;
        for (field, value) in [
            (Field::Title, &info.title),
            (Field::Subtitle, &info.subtitle),
            (Field::Composer, &info.composer),
            (Field::Arranger, &info.arranger),
            (Field::Lyricist, &info.lyricist),
            (Field::Copyright, &info.copyright),
        ] {
            if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
                self.lines.push(Statement::Header {
                    field,
                    value: Some(value.clone()),
                });
            }
        }

        for &index in &self.shown {
            let part = &self.score.parts[index];
            let mut unsaid = Vec::new();
            let clefs: Vec<Clef> = part.staves.iter().map(first_clef).collect();
            if clefs.iter().any(|&clef| form::clef_name(clef).is_none()) {
                unsaid.push("a clef of another kind");
            }
            let told = self.told.get(index).copied().flatten();
            let mut items = vec![form::PartItem::Clefs(clefs)];
            let short = part.abbreviation.clone().filter(|short| !short.is_empty());
            // `instrument=` fills in what a line leaves out, so a line with it
            // says too what the part lacks.
            if let Some(short) = short.or_else(|| told.map(|_| String::new())) {
                items.push(form::PartItem::Short(short));
            }
            let mut interval = None;
            if let Some(transpose) = part.transpose {
                interval = form::Interval::of(transpose);
                if interval.is_none() && transpose != Default::default() {
                    unsaid.push("a transposition");
                }
            }
            let transposes = told.is_some_and(|held| held.row().transpose.is_some());
            let interval = interval.or_else(|| transposes.then_some(form::Interval::UNISON));
            items.extend(interval.map(form::PartItem::Sounds));
            items.extend(told.map(form::PartItem::Instrument));
            self.lines.push(Statement::Part {
                id: self.ids[index].clone(),
                part: Some(form::PartSpec {
                    name: part
                        .name
                        .clone()
                        .filter(|name| !name.is_empty())
                        .or_else(|| told.map(|_| String::new())),
                    items,
                }),
            });
            if !unsaid.is_empty() {
                self.lines.push(Statement::Comment(format!(
                    "{} also has: {}",
                    self.ids[index],
                    unsaid.join(", ")
                )));
            }
        }

        for group in &self.score.groups {
            if group.symbol == GroupSymbol::None
                || group.is_empty()
                || !(group.first..group.end).all(|part| self.shown.contains(&part))
            {
                continue;
            }
            self.lines.push(Statement::Group {
                symbol: group.symbol,
                first: self.ids[group.first].clone(),
                last: self.ids[group.end - 1].clone(),
                name: group.name.clone().filter(|name| !name.is_empty()),
            });
        }
    }

    fn bars(&mut self, range: Range<usize>) {
        let score = self.score;
        let refs: Vec<BarRef> = place::bar_refs(score);
        let mut now = InForce {
            key: Key::default(),
            time: TimeSignature::new(4, 4),
            clefs: score
                .parts
                .iter()
                .map(|part| part.staves.iter().map(first_clef).collect())
                .collect(),
            ending: None,
            held: HashSet::new(),
        };
        let mut keys = Keys::new(score);
        // The bars before the range are gone through too, for what they leave
        // in force.
        for (index, &bar) in refs.iter().enumerate().take(range.end) {
            let shown = index >= range.start;
            if shown && index == range.start && index > 0 {
                self.in_force(&now);
            }
            let start = self.lines.len();
            let (short, items) = self.items(index, &mut now, &mut keys);
            if shown {
                self.lines.push(Statement::Bar { bar, short, items });
            }
            for part in self.shown.clone() {
                let switch = switch_line(score, part, index).flatten();
                let named = switch.as_ref().and_then(|switch| switch.instrument);
                if let Some(switch) = switch {
                    self.lines.push(Statement::Instrument {
                        part: self.ids[part].clone(),
                        switch: Some(switch),
                    });
                }
                for staff in 0..score.parts[part].staves.len() {
                    // The reader puts in the instrument's clef by itself.
                    let given = named.and_then(|named| named.row().clefs.get(staff).copied());
                    self.staff(part, staff, index, given, &mut now);
                }
            }
            if shown {
                self.comments(index);
            } else {
                self.lines.truncate(start);
            }
        }
    }

    /// The key, metre and clefs before the first bar written.
    fn in_force(&mut self, now: &InForce) {
        let key = match now.key.fifths() {
            Some(fifths) => format!(
                " {}",
                form::Item {
                    beat: Beats::from_integer(1),
                    value: ItemValue::Key(fifths),
                }
            ),
            None => String::new(),
        };
        let mut text = format!("in force:{key} time={}", form::metre(&now.time));
        for &part in &self.shown {
            for (staff, &clef) in now.clefs[part].iter().enumerate() {
                if let Some(name) = form::clef_name(clef) {
                    text.push_str(&format!(" {}={name}", self.staff_ref(part, staff)));
                }
            }
        }
        self.lines.push(Statement::Comment(text));
    }

    fn comments(&mut self, bar: usize) {
        for (&(_, part, staff, voice), what) in
            self.names.0.range((bar, 0, 0, 0)..(bar + 1, 0, 0, 0))
        {
            let place = match part {
                WHOLE_BAR => "the bar".to_string(),
                _ if !self.shown.contains(&part) => continue,
                _ => {
                    let mut place = self.staff_ref(part, staff).to_string();
                    if voice > 1 {
                        place.push_str(&format!("v{voice}"));
                    }
                    place
                }
            };
            self.lines.push(Statement::Comment(format!(
                "{place} also has: {}",
                what.join(", ")
            )));
        }
    }

    /// The items of the bar line at `index`, and whether the bar is short.
    fn items(
        &mut self,
        index: usize,
        now: &mut InForce,
        keys: &mut Keys,
    ) -> (bool, Vec<form::Item>) {
        let score = self.score;
        let one = Beats::from_integer(1);
        let item = |value| form::Item { beat: one, value };
        let mut items = Vec::new();

        // The key and metre as the reference staff and the top staff have
        // them; a staff that reads otherwise is named.
        let (concert, restated) = keys.bar(score, index, &mut self.names);
        let custom = matches!(concert, Key::Custom(_));
        if index == 0 || concert != now.key {
            match concert.fifths() {
                Some(fifths) => items.push(item(ItemValue::Key(fifths))),
                None => self.names.bar(index, "a custom key"),
            }
        } else if custom && restated {
            self.names.bar(index, "a custom key");
        }
        now.key = concert;

        // Every staff of a part states the change, so it is named once.
        for part in 0..score.parts.len() {
            if switch_line(score, part, index) == Some(None) {
                self.names.add(index, part, 0, 1, "a change of instrument");
            }
        }

        let top = score
            .parts
            .first()
            .and_then(|part| part.staves.first())
            .and_then(|staff| staff.measures.get(index));
        let time = self.analyses.first().and_then(|analysis| {
            analysis
                .metres
                .first()
                .and_then(|metres| metres.get(index))
                .cloned()
        });
        if let Some(time) = &time {
            if index == 0 || *time != now.time {
                items.push(item(ItemValue::Time(time.clone())));
            }
            now.time = time.clone();
        }

        let mut marks: Vec<form::Item> = Vec::new();
        let events: Vec<Timed> = score
            .parts
            .iter()
            .enumerate()
            .flat_map(|(part, held)| {
                held.staves
                    .iter()
                    .enumerate()
                    .filter_map(move |(staff, held)| {
                        held.measures
                            .get(index)
                            .map(|measure| (part, staff, measure))
                    })
            })
            .flat_map(|(part, staff, measure)| {
                timed(
                    staff,
                    index,
                    measure,
                    &self.analyses[part].metres[staff][index],
                )
            })
            .collect();
        let end = events
            .iter()
            .map(|event| event.end)
            .max()
            .unwrap_or_default();
        let mut longest = Beats::from_integer(0);
        // The score's break, as the engraver reads it: any staff counts, and a
        // page before a system.
        let (mut page, mut system) = (false, false);
        for (part, held) in score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let Some(measure) = held.measures.get(index) else {
                    continue;
                };
                let metre = &self.analyses[part].metres[staff][index];
                if *metre != now.time {
                    self.names.add(index, part, staff, 1, "a metre of its own");
                }
                page |= measure.system_break == Some(Break::Page) || measure.page_size().is_some();
                system |= measure.system_break == Some(Break::System);
                // Said once for the system, on its second bar.
                let kept = |at: usize| {
                    let held = held.measures.get(at);
                    held.is_some_and(|held| held.system_break == Some(Break::Never))
                };
                if kept(index) && !index.checked_sub(1).is_some_and(kept) {
                    self.names.bar(index, "a kept system");
                }
                if measure.part_break.is_some() {
                    self.names.bar(index, "a part's own break");
                }
                if measure.multiple_rest.is_some() {
                    self.names.bar(index, "a multi-bar rest");
                }
                if top.is_some_and(|top| top.right_barline != measure.right_barline) {
                    self.names.add(index, part, staff, 1, "barlines of its own");
                }
                for voice in &measure.voices {
                    let whole = voice
                        .events
                        .iter()
                        .all(|event| event.duration() == Duration::Measure);
                    if !whole {
                        longest = longest.max(voice.length(metre));
                    }
                    let mut onset = Beats::from_integer(0);
                    for event in &voice.events {
                        let directions = event.directions();
                        for at in 0..directions.len() {
                            if let Some((value, offset)) = score_item(directions, at) {
                                let moment = tidy_item(
                                    &value,
                                    onset + offset,
                                    events.iter().map(|event| event.onset),
                                    end,
                                );
                                let beat = moment * i64::from(metre.beat_type().max(1)) + one;
                                let mark = form::Item { beat, value };
                                if !marks.contains(&mark) {
                                    marks.push(mark);
                                }
                            }
                        }
                        onset += event.whole_notes(metre);
                    }
                }
            }
        }
        marks.sort_by_key(|mark| {
            let rank = match mark.value {
                ItemValue::Tempo(_) => 0,
                ItemValue::Metronome(_) => 1,
                ItemValue::TempoChange(_) => 2,
                ItemValue::Rehearsal(_) => 3,
                _ => 4,
            };
            (rank, mark.beat)
        });
        let signs = marks
            .iter()
            .position(|mark| matches!(mark.value, ItemValue::Sign(_)))
            .unwrap_or(marks.len());
        let signs = marks.split_off(signs);
        items.append(&mut marks);

        if let Some(top) = top {
            let opens = top.left_barline == Some(Barline::RepeatStart);
            let closes = top.right_barline == Barline::RepeatEnd;
            let repeat = match (opens, closes) {
                (true, true) => Some(form::Repeat::Both),
                (true, false) => Some(form::Repeat::Start),
                (false, true) => Some(form::Repeat::End),
                (false, false) => None,
            };
            if let Some(repeat) = repeat {
                items.push(item(ItemValue::Repeat(Some(repeat))));
            }
            if let Some(times) = top.repeat_times {
                items.push(item(ItemValue::Times(Some(times))));
            }

            if let Some(numbers) = &top.ending_start {
                now.ending = Some(numbers.clone()).filter(|numbers| !numbers.is_empty());
            }
            if let Some(numbers) = &now.ending {
                items.push(item(ItemValue::Ending(Some(numbers.clone()))));
            }
            // A bracket nothing closes covers the bar it opens on.
            let closed = score.parts[0].staves[0]
                .measures
                .iter()
                .skip(index)
                .enumerate()
                .find_map(|(after, measure)| match () {
                    () if measure.ending_stop.is_some() => Some(true),
                    () if after > 0 && measure.ending_start.is_some() => Some(false),
                    () => None,
                });
            if top.ending_stop.is_some() || closed != Some(true) {
                now.ending = None;
            }

            let barline = match top.right_barline {
                Barline::Double | Barline::Final => Some(top.right_barline),
                Barline::Regular => {
                    (index + 1 == score.measure_count()).then_some(Barline::Regular)
                }
                Barline::RepeatEnd => None,
                Barline::None | Barline::RepeatStart => {
                    self.names.bar(index, "an invisible barline");
                    None
                }
            };
            if let Some(barline) = barline {
                items.push(item(ItemValue::Barline(Some(barline))));
            }
            if !matches!(
                top.left_barline,
                None | Some(Barline::Regular | Barline::RepeatStart)
            ) {
                self.names.bar(index, "a barline at its start");
            }
        }
        items.extend(signs);
        // A system always starts on the first bar, and the size it may carry
        // is the opening page's.
        let held = match () {
            () if index == 0 => None,
            () if page => Some(Break::Page),
            () => system.then_some(Break::System),
        };
        if let Some(held) = held {
            items.push(item(ItemValue::Break(Some(held))));
        }

        let short = now.time.is_printed()
            && longest > Beats::from_integer(0)
            && longest < now.time.measure_length();
        (short, items)
    }

    /// The lines of one staff in the bar at `index`: each voice with its words,
    /// then the chord names. `given` is the clef a change of instrument there
    /// brings unasked.
    fn staff(
        &mut self,
        part: usize,
        staff: usize,
        index: usize,
        given: Option<Clef>,
        now: &mut InForce,
    ) {
        let score = self.score;
        let Some(measure) = score.parts[part].staves[staff].measures.get(index) else {
            return;
        };
        let time = self.analyses[part].metres[staff][index].clone();
        let staff_ref = self.staff_ref(part, staff);

        let changes = measure.clef_changes(&time);
        let start = match changes.first() {
            Some(&(onset, clef)) if onset == Beats::from_integer(0) => clef,
            _ => measure.attributes.clef.unwrap_or(now.clefs[part][staff]),
        };
        let known = given.unwrap_or(now.clefs[part][staff]);
        let mut leading = (index > 0 && start != known).then_some(start);
        if leading.is_some_and(|clef| form::clef_name(clef).is_none()) {
            self.names
                .add(index, part, staff, 1, "a clef of another kind");
            leading = None;
        }
        let end = changes.last().map_or(start, |&(_, clef)| clef);
        now.clefs[part][staff] = measure.closing_clef.unwrap_or(end);

        let mut voices: Vec<(u8, &Voice)> = measure
            .voices
            .iter()
            .filter(|voice| !voice.events.is_empty())
            .map(|voice| (self.analyses[part].voices[staff][&voice.number], voice))
            .collect();
        voices.sort_by_key(|&(number, _)| number);
        if voices.is_empty()
            && let Some(clef) = leading
        {
            self.lines.push(Statement::Voice {
                staff: staff_ref.clone(),
                voice: 1,
                events: vec![form::Token::Clef(clef)],
            });
        }

        // The clef changes within the bar that the first line writes.
        let mut written = Vec::new();
        for (line, &(number, voice)) in voices.iter().enumerate() {
            let mut tokens = Vec::new();
            if line == 0 {
                tokens.extend(leading.map(form::Token::Clef));
            }
            let mut clef = start;
            let mut onset = Beats::from_integer(0);
            let mut before = None;
            for (range, ratio) in tuplets(&voice.events) {
                let mut group = Vec::new();
                if let Some(first) = ratio.map(|_| &voice.events[range.start]) {
                    let (opened, _, number_style) = starts_and_stops(first);
                    if !opened || number_style == TupletNumber::Hidden {
                        self.names.add(
                            index,
                            part,
                            staff,
                            number,
                            "a tuplet without number or bracket",
                        );
                    }
                }
                for at in range {
                    let event = &voice.events[at];
                    if let Some(change) = event.clef_change()
                        && onset > Beats::from_integer(0)
                    {
                        if line > 0 {
                            if !written.contains(&(onset, change)) {
                                self.names.add(index, part, staff, number, "a mid-bar clef");
                            }
                        } else if change != clef {
                            match form::clef_name(change) {
                                Some(_) => {
                                    group.push(form::Token::Clef(change));
                                    written.push((onset, change));
                                }
                                None => self.names.add(
                                    index,
                                    part,
                                    staff,
                                    number,
                                    "a clef of another kind",
                                ),
                            }
                            clef = change;
                        }
                    }
                    let spot = Spot {
                        staff,
                        bar: index,
                        voice: voice.number,
                        event: at,
                        grace: MAIN,
                    };
                    let token = self.token(part, number, spot, voice, &mut before);
                    group.push(form::Token::Event(token));
                    onset += event.whole_notes(&time);
                }
                match ratio {
                    Some(ratio) => tokens.push(form::Token::Tuplet {
                        ratio,
                        events: group,
                    }),
                    None => tokens.append(&mut group),
                }
            }
            self.lines.push(Statement::Voice {
                staff: staff_ref.clone(),
                voice: number,
                events: tokens,
            });
            self.lyrics(part, staff, index, number, voice, now);
        }

        let mut chords: Vec<form::ChordName> = Vec::new();
        let onsets: Vec<Beats> = timed(staff, index, measure, &time)
            .iter()
            .map(|event| event.onset)
            .collect();
        for voice in &measure.voices {
            let mut onset = Beats::from_integer(0);
            for event in &voice.events {
                for direction in event.directions() {
                    if let DirectionKind::Harmony(harmony) = &direction.kind {
                        let moment = tidy(onset + direction.offset, onsets.iter().copied());
                        chords.push(form::ChordName {
                            name: harmony.typed(),
                            beat: moment * i64::from(time.beat_type().max(1)) + 1,
                        });
                    }
                }
                onset += event.whole_notes(&time);
            }
        }
        chords.sort_by_key(|chord| chord.beat);
        if !chords.is_empty() {
            self.lines.push(Statement::Chords {
                staff: staff_ref,
                chords,
            });
        }
    }

    /// The token of the event at `spot`.
    fn token(
        &mut self,
        part: usize,
        number: u8,
        spot: Spot,
        voice: &Voice,
        before: &mut Option<Length>,
    ) -> form::Event {
        let score = self.score;
        let staves = score.parts[part].staves.len();
        let event = &voice.events[spot.event];
        let mut unsaid: Vec<&'static str> = Vec::new();
        let at = Spot {
            grace: MAIN,
            ..spot
        };
        let refusal = self.analyses[part].refused.get(&at).copied();
        unsaid.extend(refusal);

        let extra = self.analyses[part].extras.get(&spot);
        let tied = &self.analyses[part].tied;
        let staff_mark = |shift: i8| {
            let drawn = spot.staff as isize + isize::from(shift);
            (shift != 0 && (0..staves as isize).contains(&drawn))
                .then(|| Mark::Staff(drawn as usize + 1))
        };

        let mut graces: Vec<form::GraceGroup> = Vec::new();
        let mut marks = Vec::new();
        let mut heads = Vec::new();
        if let Event::Chord(chord) = event
            && refusal.is_none()
        {
            let mut grace_before = None;
            for (index, grace) in chord.graces.iter().enumerate() {
                let at = Spot {
                    grace: index,
                    ..spot
                };
                let extra = self.analyses[part].extras.get(&at);
                let mut heads = self.heads(part, &grace.notes, tied, &mut unsaid);
                let mut marks = Vec::new();
                curve_marks(&mut marks, &mut heads, extra);
                marks.extend(staff_mark(grace.staff_shift));
                let length = Length::Value {
                    value: grace.value,
                    dots: 0,
                };
                // A new brace states its value again.
                if graces.last().is_none_or(|group| group.slash != grace.slash) {
                    graces.push(form::GraceGroup {
                        slash: grace.slash,
                        notes: Vec::new(),
                    });
                    grace_before = None;
                }
                let note = form::Event {
                    graces: Vec::new(),
                    body: Body::Notes(heads),
                    length: carried(&mut grace_before, length),
                    marks,
                };
                if let Some(group) = graces.last_mut() {
                    group.notes.push(note);
                }
            }
            heads = self.heads(part, &chord.notes, tied, &mut unsaid);
        }

        curve_marks(&mut marks, &mut heads, extra);
        if let Some(extra) = extra {
            marks.extend(extra.line_ends.iter().cloned());
        }
        let directions = event.directions();
        for (index, direction) in directions.iter().enumerate() {
            // Those that stand elsewhere were seen to with the lines.
            if direction.offset != Beats::from_integer(0) {
                continue;
            }
            match voice_mark(directions, index) {
                Some(Ok(mark)) => marks.push(mark),
                Some(Err(what)) => unsaid.push(what),
                None => {}
            }
        }
        if let Some(extra) = extra {
            marks.extend(extra.moved.iter().cloned());
        }

        let fermata = event.fermata();
        let body = match event {
            Event::Chord(chord) => {
                articulation_marks(&mut marks, chord, &mut unsaid);
                if fermata.is_some_and(|fermata| fermata.shape == FermataShape::Normal) {
                    marks.push(Mark::Fermata);
                }
                match chord.arpeggio {
                    Some(Arpeggio::Rolled { direction: None }) => marks.push(Mark::Arpeggio),
                    Some(_) => unsaid.push("an arpeggio with an arrow or bracket"),
                    None => {}
                }
                match chord.tremolo {
                    _ if voice.tremolo_pair_of(spot.event).is_some() => {
                        unsaid.push("a two-note tremolo");
                    }
                    Some(tremolo) => marks.push(Mark::Tremolo(tremolo.strokes)),
                    None => {}
                }
                if chord.cue {
                    unsaid.push("cue notes");
                }
                if chord.notes.iter().any(|note| !note.visible) {
                    unsaid.push("hidden notes");
                }
                match refusal {
                    Some(_) => Body::Unwritable,
                    None => Body::Notes(heads),
                }
            }
            Event::Rest(rest) => {
                if fermata.is_some_and(|fermata| fermata.shape == FermataShape::Normal) {
                    marks.push(Mark::Fermata);
                }
                if rest.cue {
                    unsaid.push("cue notes");
                }
                match rest.visible {
                    true => Body::Rest,
                    false => Body::Space,
                }
            }
        };
        if fermata.is_some_and(|fermata| fermata.shape != FermataShape::Normal) {
            unsaid.push("a fermata of another shape");
        }
        if let Some(extra) = extra {
            marks.extend(extra.line_starts.iter().cloned());
        }
        if let Event::Chord(chord) = event {
            fingering(&mut marks, chord, &mut unsaid);
            marks.extend(staff_mark(chord.staff_shift));
        }

        for what in unsaid {
            self.names.add(spot.bar, part, spot.staff, number, what);
        }
        let length = length_of(event.duration());
        let said = carried(before, length);
        form::Event {
            graces,
            // `x` says nothing of the event but how long it lasts.
            length: match body {
                Body::Unwritable => Some(length),
                _ => said,
            },
            body,
            marks,
        }
    }

    /// The heads of a chord from the lowest up.
    fn heads(
        &self,
        part: usize,
        notes: &[Note],
        tied: &HashSet<Id>,
        unsaid: &mut Vec<&'static str>,
    ) -> Vec<Head> {
        let mut heads: Vec<Head> = notes
            .iter()
            .filter_map(|note| {
                let (pitch, drum) = match note.pitch() {
                    Some(pitch) => (pitch, None),
                    None => {
                        let head = drums::head(drums::written(self.score, part, note)?);
                        (head.pitch, head.drum)
                    }
                };
                // A drum's name says its head.
                if drum.is_none() && note.head != NoteheadShape::Normal || note.filled.is_some() {
                    unsaid.push("noteheads of another shape");
                }
                let sign = match note.accidental {
                    _ if drum.is_some() => form::SignMark::Needed,
                    Some(_) if note.accidental_parentheses => form::SignMark::Bracketed,
                    Some(_) if self.unneeded.contains(&note.id) => form::SignMark::Printed,
                    _ => form::SignMark::Needed,
                };
                Some(Head {
                    pitch,
                    drum,
                    sign,
                    tie: tied.contains(&note.id),
                })
            })
            .collect();
        heads.sort_by_key(|head| drums::order((head.pitch, head.drum)));
        heads
    }

    /// The word lines of one voice in one bar.
    fn lyrics(
        &mut self,
        part: usize,
        staff: usize,
        index: usize,
        number: u8,
        voice: &Voice,
        now: &mut InForce,
    ) {
        let reached = &self.analyses[part].reached;
        // A note struck again takes a syllable; one a tie leads to does not.
        let struck = |chord: &Chord| !chord.notes.iter().all(|note| reached.contains(&note.id));
        let mut verses: BTreeSet<u8> = now
            .held
            .iter()
            .filter(|key| (key.0, key.1, key.2) == (part, staff, number))
            .map(|key| key.3)
            .collect();
        for event in &voice.events {
            let Event::Chord(chord) = event else { continue };
            if !struck(chord) {
                if !chord.lyrics.is_empty() {
                    self.names
                        .add(index, part, staff, number, "words on a tied note");
                }
                continue;
            }
            for (at, lyric) in chord.lyrics.iter().enumerate() {
                verses.insert(lyric.number);
                if chord.lyrics[..at]
                    .iter()
                    .any(|other| other.number == lyric.number)
                {
                    self.names
                        .add(index, part, staff, number, "two syllables of one verse");
                }
            }
        }
        for verse in verses {
            let key = (part, staff, number, verse);
            let mut syllables = Vec::new();
            for event in &voice.events {
                let chord = match event {
                    Event::Chord(chord) => chord,
                    // A syllable is not held across a rest.
                    Event::Rest(_) => {
                        now.held.remove(&key);
                        continue;
                    }
                };
                if !struck(chord) {
                    continue;
                }
                let lyric = chord.lyrics.iter().find(|lyric| lyric.number == verse);
                syllables.push(match lyric {
                    Some(lyric) => {
                        if lyric.extend {
                            now.held.insert(key);
                        } else {
                            now.held.remove(&key);
                        }
                        form::Syllable::Text {
                            text: lyric.text.clone(),
                            hyphen: matches!(lyric.syllabic, Syllabic::Begin | Syllabic::Middle),
                        }
                    }
                    None if now.held.contains(&key) => form::Syllable::Held,
                    None => form::Syllable::Nothing,
                });
            }
            if syllables
                .iter()
                .any(|syllable| *syllable != form::Syllable::Nothing)
            {
                self.lines.push(Statement::Lyrics {
                    staff: self.staff_ref(part, staff),
                    voice: number,
                    verse,
                    syllables,
                });
            }
        }
    }
}

/// The ties and slurs of a note or chord, which come before its other marks.
fn curve_marks(marks: &mut Vec<Mark>, heads: &mut [Head], extra: Option<&Extra>) {
    // A tie of every head is one mark after the chord.
    if !heads.is_empty() && heads.iter().all(|head| head.tie) {
        heads.iter_mut().for_each(|head| head.tie = false);
        marks.push(Mark::Tie);
    }
    if let Some(extra) = extra {
        marks.extend(std::iter::repeat_n(Mark::SlurEnd, extra.slur_ends));
        marks.extend(std::iter::repeat_n(Mark::SlurStart, extra.slur_starts));
    }
}

fn articulation_marks(marks: &mut Vec<Mark>, chord: &Chord, unsaid: &mut Vec<&'static str>) {
    for &articulation in &chord.articulations {
        match form::ARTICULATIONS
            .iter()
            .any(|(_, named)| *named == articulation)
        {
            true => marks.push(Mark::Articulation(articulation)),
            false => unsaid.push("a breath mark of another shape"),
        }
    }
    let Some(ornament) = chord.ornament else {
        return;
    };
    if ornament.accidental_above.is_some() || ornament.accidental_below.is_some() {
        unsaid.push("an ornament with a sign");
    } else if form::ORNAMENTS
        .iter()
        .any(|(_, named)| *named == ornament.kind)
    {
        marks.push(Mark::Ornament(ornament.kind));
    } else {
        unsaid.push("a delayed or slashed turn");
    }
}

fn fingering(marks: &mut Vec<Mark>, chord: &Chord, unsaid: &mut Vec<&'static str>) {
    let mut notes: Vec<&Note> = chord.notes.iter().collect();
    notes.sort_by_key(|note| drums::order(drums::tone(note)));
    let mut fingers: Vec<String> = notes
        .iter()
        .map(|note| {
            note.fingering
                .as_ref()
                .map_or_else(String::new, |finger| finger.text.clone())
        })
        .collect();
    while fingers.last().is_some_and(String::is_empty) {
        fingers.pop();
    }
    if fingers.is_empty() {
        return;
    }
    let plain = |finger: &String| finger.chars().all(|c| c.is_alphanumeric() || c == '-');
    match fingers.iter().all(plain) {
        true => marks.push(Mark::Finger(fingers)),
        false => unsaid.push("a fingering of other text"),
    }
}

/// The `instrument:` line for the change the part makes at the bar `index`:
/// `None` where it makes none, `Some(None)` where no line states it, which
/// leaves a comment to name it.
fn switch_line(score: &Score, part: usize, index: usize) -> Option<Option<SwitchSpec>> {
    let held = &score.parts[part];
    let measure = held.staves.first()?.measures.get(index)?;
    let switch = measure.attributes.switch.as_ref()?;
    // A faulty file may state one on the first bar, which takes no line.
    let Some(before) = index.checked_sub(1) else {
        return Some(None);
    };
    let mut spec = SwitchSpec {
        instrument: switch.instrument,
        ..SwitchSpec::default()
    };
    let drums = held
        .staves
        .iter()
        .any(|staff| first_clef(staff).shape == ClefShape::Percussion);
    let unnamed = switch
        .instrument
        .is_some_and(|named| !form::instruments().any(|listed| listed == named));
    if drums || unnamed || build::names_drums(&spec) {
        return Some(None);
    }

    let heard = playing(score, part, before);
    let default = build::switch_said(score, part, &state_at(held, before), heard, &spec);
    if switch.instrument.is_none()
        || Transpose::between(switch.transpose, default.transpose).is_some()
    {
        let interval = switch.transpose.and_then(form::Interval::of);
        // Some transpositions have no interval, and concert pitch is +P1.
        if interval.is_none() && Transpose::between(switch.transpose, None).is_some() {
            return Some(None);
        }
        spec.sounds = Some(interval.unwrap_or(form::Interval::UNISON));
    }
    if switch.short != default.short {
        spec.short = Some(switch.short.clone());
    }
    Some(Some(spec))
}

/// The concert key of each bar, as one staff of one part tells it.
pub(crate) fn concert_keys(score: &Score, (part, staff): (usize, usize)) -> Vec<Key> {
    let held = &score.parts[part];
    let mut written = Key::default();
    let mut before: Option<(Option<Transpose>, Key, Key)> = None;
    held.staves[staff]
        .measures
        .iter()
        .zip(held.transposes())
        .map(|(measure, by)| {
            if let Some(stated) = &measure.attributes.key {
                written = stated.clone();
            }
            let told = by.map_or_else(|| written.clone(), |by| by.concert_key(&written));
            let concert = match &before {
                // What a change of instrument has settled stays until the key
                // or the instrument changes.
                Some((was_by, was_written, concert))
                    if *was_by == by && *was_written == written =>
                {
                    concert.clone()
                }
                // Another instrument may write the key as its enharmonic twin,
                // which is no change of it.
                Some((was_by, _, concert))
                    if *was_by != by
                        && told.fifths().zip(concert.fifths()).is_some_and(
                            |(told, concert)| (told - concert).rem_euclid(12) == 0,
                        ) =>
                {
                    concert.clone()
                }
                _ => told,
            };
            before = Some((by, written.clone(), concert.clone()));
            concert
        })
        .collect()
}

/// The keys of every staff, as the bars are gone through.
struct Keys {
    /// The written key in force, by part and staff.
    written: Vec<Vec<Key>>,
    /// As [`concert_keys`] has them, by the staff [`key_reference`] chooses.
    concert: Vec<Key>,
    /// By part and bar.
    transposes: Vec<Vec<Option<Transpose>>>,
    /// The reference staff, where there is one.
    reference: Option<(usize, usize)>,
    pitched: Vec<Vec<bool>>,
}

impl Keys {
    fn new(score: &Score) -> Self {
        let pitched: Vec<Vec<bool>> = score
            .parts
            .iter()
            .map(|part| {
                part.staves
                    .iter()
                    .map(|staff| first_clef(staff).shape != ClefShape::Percussion)
                    .collect()
            })
            .collect();
        let reference = key_reference(score);
        Self {
            written: score
                .parts
                .iter()
                .map(|part| vec![Key::default(); part.staves.len()])
                .collect(),
            concert: reference.map_or_else(Vec::new, |at| concert_keys(score, at)),
            transposes: score.parts.iter().map(Part::transposes).collect(),
            reference,
            pitched,
        }
    }

    /// The concert key of the bar at `index`, and whether the reference staff
    /// states one there.
    fn bar(&mut self, score: &Score, index: usize, names: &mut Names) -> (Key, bool) {
        let mut stated = Vec::new();
        for (part, held) in score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let key = held
                    .measures
                    .get(index)
                    .and_then(|measure| measure.attributes.key.as_ref());
                if let Some(key) = key {
                    self.written[part][staff] = key.clone();
                    stated.push((part, staff));
                }
            }
        }
        let Some((part, staff)) = self.reference else {
            return (Key::default(), false);
        };
        let concert_at = |at: usize| self.concert.get(at).or_else(|| self.concert.last());
        let concert = concert_at(index).cloned().unwrap_or_default();
        let restated = stated.contains(&(part, staff));
        // Also where another transposition of the reference brings it, with no
        // key stated.
        let moved = concert_at(index) != concert_at(index.saturating_sub(1));
        for (part, held) in score.parts.iter().enumerate() {
            let transposes = &self.transposes[part];
            let by_at = |at: usize| transposes.get(at).or(transposes.last()).copied().flatten();
            let written = match by_at(index) {
                Some(by) => by.written_key(&concert),
                None => concert.clone(),
            };
            let switched = by_at(index) != by_at(index.saturating_sub(1));
            for staff in 0..held.staves.len() {
                let changed =
                    index == 0 || restated || moved || switched || stated.contains(&(part, staff));
                if changed && self.pitched[part][staff] && self.written[part][staff] != written {
                    names.add(index, part, staff, 1, "a key signature of its own");
                }
            }
        }
        (concert, restated)
    }
}
