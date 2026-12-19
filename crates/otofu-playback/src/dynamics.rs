use std::collections::{HashMap, VecDeque};

use otofu_model::{Beats, DirectionKind, Event, Hairpin, Score, Staff, TimeSignature};

use crate::Tick;
use crate::order::ticks;

/// The velocity of a note under no mark.
pub(crate) const DEFAULT: u8 = 80;

/// How far a hairpin goes when no dynamic follows it.
const HAIRPIN_SPAN: i16 = 16;

/// What a dynamic mark asks for. Both parts are optional: "mf" sets a level,
/// "sfz" only touches its own chord, "fp" does both.
#[derive(Clone, Copy)]
struct Mark {
    /// The level that holds from the mark on.
    level: Option<u8>,
    attack: Option<Attack>,
}

/// What the chords that start at a mark's moment get.
#[derive(Clone, Copy)]
enum Attack {
    /// This velocity, whatever the level is.
    Set(u8),
    /// At least this velocity.
    Raise(u8),
}

/// A hairpin, between two ticks counted from the start of the score.
struct Ramp {
    from: Tick,
    to: Tick,
    shape: Hairpin,
}

/// What one staff says, in ticks counted from the start of the score.
#[derive(Default)]
struct Read {
    marks: Vec<(Tick, Mark)>,
    ramps: Vec<Ramp>,
    /// Where a chord that sounds starts, sorted.
    chords: Vec<Tick>,
}

/// A change of level; it holds until the next one.
struct Step {
    at: Tick,
    change: Change,
}

enum Change {
    Level(u8),
    /// A straight line from `from` at `at` to `to` at `end`; `to` holds after.
    Ramp {
        end: Tick,
        from: u8,
        to: u8,
    },
}

/// The velocity of the chords of one staff, wherever they start.
#[derive(Default)]
struct Levels {
    steps: Vec<Step>,
    /// One at most for each tick, sorted.
    attacks: Vec<(Tick, Attack)>,
}

/// The velocity of every chord of a score, as the marks say it in written
/// order. A played bar looks it up by its measure, so a repeat, a start in the
/// middle and a selection of bars all sound what stands there.
pub(crate) struct Dynamics {
    /// Where each measure starts, as written.
    pub(crate) starts: Vec<Tick>,
    levels: Vec<Vec<Levels>>,
}

pub(crate) fn dynamics(score: &Score, lengths: &[Tick]) -> Dynamics {
    let starts: Vec<Tick> = lengths
        .iter()
        .scan(0, |at: &mut Tick, length| {
            let start = *at;
            *at = at.saturating_add(*length);
            Some(start)
        })
        .collect();
    let levels = score
        .parts
        .iter()
        .map(|part| {
            let read: Vec<Read> = part
                .staves
                .iter()
                .map(|staff| read(staff, &starts))
                .collect();
            share(read)
        })
        .collect();
    Dynamics { starts, levels }
}

impl Dynamics {
    /// The velocity of the chord of a staff that starts `tick` into `measure`.
    /// A grace note takes the level of its chord, without the chord's accent.
    pub(crate) fn velocity(
        &self,
        part: usize,
        staff: usize,
        measure: usize,
        tick: Tick,
        grace: bool,
    ) -> u8 {
        let Some(levels) = self.levels.get(part).and_then(|part| part.get(staff)) else {
            return DEFAULT;
        };
        let at = self.starts[measure].saturating_add(tick);
        let level = level_at(&levels.steps, at);
        let attack = levels
            .attacks
            .binary_search_by_key(&at, |&(tick, _)| tick)
            .ok()
            .filter(|_| !grace)
            .map(|found| levels.attacks[found].1);
        match attack {
            Some(Attack::Set(velocity)) => velocity,
            Some(Attack::Raise(velocity)) => level.max(velocity),
            None => level,
        }
    }
}

/// Reads the marks, the hairpins and the chords of a staff.
fn read(staff: &Staff, starts: &[Tick]) -> Read {
    let mut read = Read::default();
    // Collected in the order of the measures, voices and events, which is the
    // order the engraver pairs the ends of a hairpin in.
    let mut ends: Vec<(u8, Tick, Option<Hairpin>)> = Vec::new();
    let mut time = TimeSignature::new(4, 4);
    for (index, measure) in staff.measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        let Some(&start) = starts.get(index) else {
            continue;
        };
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                let end = onset + event.whole_notes(&time);
                if let Event::Chord(chord) = event
                    && (!chord.cue || chord.cue_sounds)
                    && ticks(onset) < ticks(end)
                {
                    read.chords.push(start.saturating_add(ticks(onset)));
                }
                for direction in event.directions() {
                    // A mark may lie past its bar, and then it belongs there.
                    let at = start.saturating_add(ticks(onset + direction.offset));
                    match &direction.kind {
                        DirectionKind::Dynamic(text) => {
                            read.marks.extend(mark_of(text).map(|mark| (at, mark)));
                        }
                        DirectionKind::HairpinStart { number, shape } => {
                            ends.push((*number, at, Some(*shape)));
                        }
                        DirectionKind::HairpinStop { number } => ends.push((*number, at, None)),
                        _ => {}
                    }
                }
                onset = end;
            }
        }
    }
    read.chords.sort_unstable();
    read.chords.dedup();

    // Each start takes the first stop of its number after it that no start
    // before took. A stop with no start and a start with no stop are nothing.
    let mut open: HashMap<u8, VecDeque<(Tick, Hairpin)>> = HashMap::new();
    for (number, at, shape) in ends {
        match shape {
            Some(shape) => open.entry(number).or_default().push_back((at, shape)),
            None => {
                let start = open.get_mut(&number).and_then(VecDeque::pop_front);
                if let Some((from, shape)) = start.filter(|&(from, _)| from < at) {
                    read.ramps.push(Ramp {
                        from,
                        to: at,
                        shape,
                    });
                }
            }
        }
    }
    read.ramps.sort_by_key(|ramp| ramp.from);
    read
}

/// The mark a dynamic text spells, or `None` for text that is not one: "cresc."
/// and "simile" have no level of their own. The first word that is a mark
/// counts, so "sub. p", "subito p" and "più f" are p, p and f; case is ignored.
fn mark_of(text: &str) -> Option<Mark> {
    let text = text.to_lowercase();
    text.split(|ch: char| !ch.is_alphabetic()).find_map(word)
}

fn word(word: &str) -> Option<Mark> {
    let level = |level| Mark {
        level: Some(level),
        attack: None,
    };
    let accent = |raise| Mark {
        level: None,
        attack: Some(Attack::Raise(raise)),
    };
    let after = |level, attack| Mark {
        level: Some(level),
        attack: Some(attack),
    };
    Some(match word {
        "mp" => level(64),
        "mf" => level(80),
        "sf" | "sfz" | "sffz" | "rf" | "rfz" | "fz" => accent(112),
        "fp" => after(50, Attack::Set(96)),
        "sfp" | "sfzp" => after(50, Attack::Raise(112)),
        "sfpp" => after(36, Attack::Raise(112)),
        // Any run of p or of f, up to the six that are printed.
        _ if word.chars().all(|ch| ch == 'p') && !word.is_empty() => level(match word.len() {
            1 => 50,
            2 => 36,
            3 => 24,
            _ => 16,
        }),
        _ if word.chars().all(|ch| ch == 'f') && !word.is_empty() => level(match word.len() {
            1 => 96,
            2 => 112,
            3 => 120,
            _ => 127,
        }),
        _ => return None,
    })
}

/// Settles what each staff of a part plays at. A mark on a staff counts on the
/// part's other staves that have no such mark at that moment, as a piano's
/// dynamic is written once between the hands; a hairpin likewise on those that
/// have none under it.
fn share(read: Vec<Read>) -> Vec<Levels> {
    // The marks of all staves by moment, then staff, then written order.
    let mut all: Vec<(Tick, usize, Mark)> = read
        .iter()
        .enumerate()
        .flat_map(|(staff, read)| read.marks.iter().map(move |&(at, mark)| (at, staff, mark)))
        .collect();
    all.sort_by_key(|&(at, staff, _)| (at, staff));
    let moments: Vec<&[(Tick, usize, Mark)]> = all.chunk_by(|a, b| a.0 == b.0).collect();

    (0..read.len())
        .map(|staff| {
            let mut levels: Vec<(Tick, u8)> = Vec::new();
            let mut attacks: Vec<(Tick, Attack)> = Vec::new();
            for moment in &moments {
                let at = moment[0].0;
                levels.extend(pick(moment, staff, |mark| mark.level).map(|level| (at, level)));
                attacks.extend(pick(moment, staff, |mark| mark.attack).map(|attack| (at, attack)));
            }

            let own = &read[staff].ramps;
            // The most any own hairpin up to each one reaches, to find out
            // whether another's hairpin lies under one of them.
            let mut reach = Vec::with_capacity(own.len());
            let mut furthest = 0;
            for ramp in own {
                furthest = furthest.max(ramp.to);
                reach.push(furthest);
            }
            let covered = |other: &Ramp| {
                let before = own.partition_point(|ramp| ramp.from < other.to);
                before > 0 && reach[before - 1] > other.from
            };
            let mut ramps: Vec<&Ramp> = own.iter().collect();
            for (other, read) in read.iter().enumerate() {
                if other != staff {
                    ramps.extend(read.ramps.iter().filter(|ramp| !covered(ramp)));
                }
            }
            ramps.sort_by_key(|ramp| ramp.from);

            Levels {
                steps: steps(&levels, &ramps, &read[staff].chords),
                attacks,
            }
        })
        .collect()
}

/// What a staff takes from the marks at one moment: its own if it has any,
/// else those of the first staff that has.
fn pick<T>(
    moment: &[(Tick, usize, Mark)],
    staff: usize,
    get: impl Fn(&Mark) -> Option<T>,
) -> Option<T> {
    let owner = if moment.iter().any(|found| found.1 == staff) {
        staff
    } else {
        moment[0].1
    };
    moment
        .iter()
        .filter(|found| found.1 == owner)
        .find_map(|found| get(&found.2))
}

/// The changes of level of one staff, from its level marks and its hairpins.
///
/// A hairpin goes from the level at its start to the next level mark at or
/// after its stop, if that mark lies the way the hairpin goes and no chord
/// of the staff sounds between the stop and the mark. Otherwise it goes 16 up
/// or down. The level it reaches holds until the next mark. A mark inside a
/// hairpin cuts it short.
fn steps(levels: &[(Tick, u8)], ramps: &[&Ramp], chords: &[Tick]) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::with_capacity(levels.len() + ramps.len());
    let (mut next_level, mut next_ramp) = (0, 0);
    loop {
        let level = levels.get(next_level);
        let ramp = ramps.get(next_ramp);
        // A mark at the start of a hairpin is where the hairpin starts from.
        if let Some(&(at, level)) =
            level.filter(|found| ramp.is_none_or(|ramp| found.0 <= ramp.from))
        {
            steps.push(Step {
                at,
                change: Change::Level(level),
            });
            next_level += 1;
            continue;
        }
        let Some(ramp) = ramp else {
            break;
        };
        next_ramp += 1;

        let from = level_at(&steps, ramp.from);
        let rising = ramp.shape == Hairpin::Crescendo;
        let named = levels
            .get(levels.partition_point(|&(at, _)| at < ramp.to))
            .filter(|&&(at, level)| {
                let next_chord = chords.get(chords.partition_point(|&chord| chord <= ramp.to));
                (level > from) == rising
                    && level != from
                    && next_chord.is_none_or(|&chord| chord >= at)
            })
            .map(|&(_, level)| level);
        let to = named.unwrap_or_else(|| {
            let span = if rising { HAIRPIN_SPAN } else { -HAIRPIN_SPAN };
            clamp(i16::from(from) + span)
        });
        steps.push(Step {
            at: ramp.from,
            change: Change::Ramp {
                end: ramp.to,
                from,
                to,
            },
        });
    }
    steps
}

/// The level at a tick: the last change before it, or the default.
fn level_at(steps: &[Step], at: Tick) -> u8 {
    let Some(found) = steps.partition_point(|step| step.at <= at).checked_sub(1) else {
        return DEFAULT;
    };
    let step = &steps[found];
    match step.change {
        Change::Level(level) => level,
        Change::Ramp { end, from, to } if at < end => {
            let done = (at - step.at) as f64 / (end - step.at) as f64;
            clamp(
                (f64::from(from) + f64::from(i16::from(to) - i16::from(from)) * done).round()
                    as i16,
            )
        }
        Change::Ramp { to, .. } => to,
    }
}

fn clamp(velocity: i16) -> u8 {
    velocity.clamp(1, 127) as u8
}
