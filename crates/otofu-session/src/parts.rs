//! The parts of a score, changed on a copy of it. An edit is planned here, by
//! the editors and by the text form, and [`between`] makes of the two scores the
//! one command that carries it out.
//!
//! What the score says over all its parts is read from the top staff, so it goes
//! where the top goes.

pub mod rules;

use std::collections::{HashMap, HashSet};

use otofu_model::score::{host_rank, is_for_the_score, is_sign_words, is_tempo_words};
use otofu_model::{
    Accidental, Barline, Beats, Clef, ClefShape, Command, Direction, DirectionKind, Duration,
    Event, Id, Instrument, Key, Measure, MeasureAttributes, NotePlacement, Part, PartGroup, Rest,
    Score, Staff, TimeSignature, Transpose, Voice,
};

/// A part and staff, counted from 0.
type StaffAt = (usize, usize);

/// The bars, counted from 0, whose tempo, rehearsal mark or sign found no note
/// or rest to stand on, and is gone.
pub type Homeless = Vec<usize>;

/// A part to be put in.
#[derive(Debug, Clone)]
pub struct NewPart {
    /// [`Instrument::TrebleStaff`] and [`Instrument::BassStaff`] are choices
    /// only, which the part does not hold.
    pub instrument: Option<Instrument>,
    /// Where empty, the first of `P1`, `P2` and so on that no part has.
    pub source_id: String,
    pub name: Option<String>,
    pub short: Option<String>,
    /// One for each staff, from the top.
    pub clefs: Vec<Clef>,
    pub transpose: Option<Transpose>,
}

/// What putting a part in came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutIn {
    /// The bars, counted from 0, in which the new part rests for less than the
    /// metre, as the others do.
    pub short: Vec<usize>,
    pub homeless: Homeless,
}

/// Why the parts were left as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartRefusal {
    /// A score keeps one part at least.
    LastPart,
    /// A part with notes does not change to or from drums.
    Drums,
    /// There is no such part.
    Gone,
}

/// Puts a part of rests in at the place `at`, which may be past the last. Every
/// thing in it has an id when this answers.
///
/// `faulty` holds the bars, counted from 0, whose shortness is a mistake: a
/// whole-bar rest stands in them, which claims no length for it.
pub fn put_in(score: &mut Score, at: usize, part: NewPart, faulty: &HashSet<usize>) -> PutIn {
    let at = at.min(score.parts.len());
    let top = top_part(score);
    let (staves, short) = top.map_or_else(Default::default, |top| {
        resting(score, top, &part.clefs, part.transpose, faulty)
    });
    let source_id = match part.source_id.is_empty() {
        false => part.source_id,
        true => (1..)
            .map(|number| format!("P{number}"))
            .find(|free| score.parts.iter().all(|held| held.source_id != *free))
            .expect("there are more numbers than parts"),
    };
    let held = Part {
        id: score.unminted().next().expect("ids do not run out"),
        source_id,
        name: part.name,
        abbreviation: part.short,
        transpose: part.transpose,
        instrument: part.instrument.filter(|instrument| {
            !matches!(instrument, Instrument::TrebleStaff | Instrument::BassStaff)
        }),
        staves,
        ..Part::default()
    };
    for group in &mut score.groups {
        // Only one that has parts on both sides takes the new part in.
        if at <= group.first {
            group.first += 1;
            group.end += 1;
        } else if at < group.end {
            group.end += 1;
        }
    }
    let heads = !held.staves.is_empty() && top.is_some_and(|top| at <= top);
    score.parts.insert(at, held);
    let homeless = match top {
        Some(top) if heads => rehome(score, (top + 1, 0), (at, 0), &[], false),
        _ => Vec::new(),
    };
    score.assign_ids();
    PutIn { short, homeless }
}

/// Takes the part at `at` out. A group it leaves with one part goes.
pub fn take_out(score: &mut Score, at: usize) -> Result<Homeless, PartRefusal> {
    if at >= score.parts.len() {
        return Err(PartRefusal::Gone);
    }
    let kept = score
        .parts
        .iter()
        .enumerate()
        .find(|(index, part)| *index != at && !part.staves.is_empty());
    let Some((kept, _)) = kept else {
        return Err(PartRefusal::LastPart);
    };
    let top = top_part(score);
    let to = (kept, 0);
    // What another staff says already is not said twice.
    let others: Vec<StaffAt> = match top == Some(at) {
        true => vec![to],
        false => (0..score.parts.len())
            .filter(|&part| part != at)
            .flat_map(|part| (0..score.parts[part].staves.len()).map(move |staff| (part, staff)))
            .collect(),
    };
    let mut homeless = Vec::new();
    for staff in 0..score.parts[at].staves.len() {
        homeless.extend(rehome(score, (at, staff), to, &others, false));
    }
    if top == Some(at) {
        hand_bar_lines(score, (at, 0), to);
    }
    score.groups.retain_mut(|group| without(group, at));
    score.parts.remove(at);
    Ok(homeless)
}

/// Moves the part at `from` so that it stands at `to`. It leaves the groups it
/// is moved out of, and joins those that have parts on both sides of its new
/// place. Where another part comes to head the score, that one takes what stood
/// over the score and it does not say itself.
///
/// # Panics
///
/// Where `from` or `to` is no place of a part.
pub fn move_to(score: &mut Score, from: usize, to: usize) -> Homeless {
    assert!(to < score.parts.len(), "no place {to} for a part");
    if from == to {
        return Vec::new();
    }
    let top = top_part(score);
    score.groups.retain_mut(|group| {
        // Within its group the part changes nothing of which parts are in it.
        if group.contains(from) && group.contains(to) {
            return true;
        }
        // A group of one part is that part's own.
        if group.len() == 1 && group.first == from {
            (group.first, group.end) = (to, to + 1);
            return true;
        }
        if !without(group, from) {
            return false;
        }
        if to <= group.first {
            group.first += 1;
            group.end += 1;
        } else if to < group.end {
            group.end += 1;
        }
        true
    });
    let part = score.parts.remove(from);
    score.parts.insert(to, part);

    let (Some(was), Some(now)) = (top, top_part(score)) else {
        return Vec::new();
    };
    // Where the part that headed the score stands now.
    let was = if was == from {
        to
    } else {
        let left = was - usize::from(from < was);
        left + usize::from(to <= left)
    };
    if was == now {
        return Vec::new();
    }
    // Only the top staff is read for what stands over the score: what the
    // part has on a staff below stays with its music.
    let homeless = rehome(score, (was, 0), (now, 0), &[(now, 0)], true);
    hand_bar_lines(score, (was, 0), (now, 0));
    homeless
}

/// The command that makes `before` into `after`. Parts are compared by id and
/// content, the ids inside them included.
pub fn between(before: &Score, after: &Score) -> Command {
    let held: HashMap<Id, &Part> = before.parts.iter().map(|part| (part.id, part)).collect();
    let parts = after
        .parts
        .iter()
        // Equality of the model passes over ids, which the written form has.
        .filter(|part| {
            held.get(&part.id)
                .is_none_or(|was| format!("{was:?}") != format!("{part:?}"))
        })
        .cloned()
        .collect();
    Command::SetParts {
        order: after.parts.iter().map(|part| part.id).collect(),
        parts,
        groups: after.groups.clone(),
    }
}

/// The part whose first staff is the top of the score.
fn top_part(score: &Score) -> Option<usize> {
    score.parts.iter().position(|part| !part.staves.is_empty())
}

/// Shrinks or moves `group` for the part at `at` leaving its place, and says
/// whether it stays.
fn without(group: &mut PartGroup, at: usize) -> bool {
    let size = group.len();
    if at < group.first {
        group.first -= 1;
        group.end -= 1;
    } else if at < group.end {
        group.end -= 1;
    }
    // A group with no symbol only carries a name for its parts.
    let left = group.len();
    left > 1 || left == 1 && (size == 1 || group.symbol == otofu_model::GroupSymbol::None)
}

/// What some files write on the top staff alone goes to the staff `to`, where
/// that has none.
fn hand_bar_lines(score: &mut Score, from: StaffAt, to: StaffAt) {
    let from = score.parts[from.0].staves[from.1].measures.clone();
    for (held, from) in score.parts[to.0].staves[to.1].measures.iter_mut().zip(from) {
        held.left_barline = held.left_barline.or(from.left_barline);
        if held.right_barline == Barline::Regular {
            held.right_barline = from.right_barline;
        }
        held.ending_start = held.ending_start.take().or(from.ending_start);
        held.ending_stop = held.ending_stop.or(from.ending_stop);
        held.repeat_times = held.repeat_times.or(from.repeat_times);
        held.source_break = held.source_break.or(from.source_break);
        held.staff_size = held.staff_size.or(from.staff_size);
        if held.attributes.time.is_none() {
            held.attributes.time = from.attributes.time;
            held.attributes.time_hidden = from.attributes.time_hidden;
        }
    }
}

/// The metre of each bar of a staff.
pub fn metres(staff: &Staff) -> Vec<TimeSignature> {
    let mut time = TimeSignature::new(4, 4);
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            time.clone()
        })
        .collect()
}

/// The moment each event of a voice starts at.
pub fn onsets(events: &[Event], time: &TimeSignature) -> Vec<Beats> {
    let mut onset = Beats::from_integer(0);
    events
        .iter()
        .map(|event| {
            let at = onset;
            onset += event.whole_notes(time);
            at
        })
        .collect()
}

/// The voice of `measure` that says how long it is, one that rests the whole
/// bar saying nothing of it.
pub fn longest(measure: &Measure, time: &TimeSignature) -> Option<(u8, Beats)> {
    measure
        .voices
        .iter()
        .filter(|voice| {
            !voice
                .events
                .iter()
                .all(|event| event.duration() == Duration::Measure)
        })
        .map(|voice| (voice.number, voice.length(time)))
        .max_by_key(|&(_, length)| length)
}

/// The clef at the start of a staff.
pub fn first_clef(staff: &Staff) -> Clef {
    let Some(measure) = staff.measures.first() else {
        return Clef::TREBLE;
    };
    let time = metres(staff).swap_remove(0);
    match measure.clef_changes(&time).first() {
        Some(&(onset, clef)) if onset == Beats::from_integer(0) => clef,
        _ => measure.attributes.clef.unwrap_or(Clef::TREBLE),
    }
}

/// The staff the concert key is read from: a pitched one that sounds as
/// written where there is one.
pub fn key_reference(score: &Score) -> Option<(usize, usize)> {
    let staves = || {
        score.parts.iter().enumerate().flat_map(|(part, held)| {
            held.staves
                .iter()
                .enumerate()
                .filter(|(_, staff)| !percussion(first_clef(staff)))
                .map(move |(staff, _)| (part, staff))
        })
    };
    let plain = |&(part, _): &StaffAt| {
        score.parts[part]
            .transpose
            .is_none_or(|by| by.chromatic % 12 == 0)
    };
    staves().find(plain).or_else(|| staves().next())
}

fn percussion(clef: Clef) -> bool {
    clef.shape == ClefShape::Percussion
}

/// The staves of a part that comes in, and the bars in which they are short of
/// their metre. What stands on the bar lines is as the top staff of `top` has
/// it, the key is as the part reads it, and every bar rests.
fn resting(
    score: &Score,
    top: usize,
    clefs: &[Clef],
    transpose: Option<Transpose>,
    faulty: &HashSet<usize>,
) -> (Vec<Staff>, Vec<usize>) {
    let staves: Vec<(&Staff, Vec<TimeSignature>)> = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .map(|staff| (staff, metres(staff)))
        .collect();
    let head = &score.parts[top].staves[0];
    let head_times = metres(head);
    let reference = key_reference(score);
    let written_of = |key: &Key| transpose.map_or_else(|| key.clone(), |by| by.written_key(key));
    let concert_of = |part: usize, key: &Key| {
        let by = score.parts[part].transpose;
        by.map_or_else(|| key.clone(), |by| by.concert_key(key))
    };
    let mut concert =
        reference.map_or_else(Key::default, |(part, _)| concert_of(part, &Key::default()));
    let mut built: Vec<Staff> = clefs.iter().map(|_| Staff::new(Vec::new())).collect();
    let mut short = Vec::new();
    for index in 0..score.measure_count() {
        let Some((from, time)) = std::iter::once((head, &head_times))
            .chain(staves.iter().map(|(staff, times)| (*staff, times)))
            .find_map(|(staff, times)| Some((staff.measures.get(index)?, times.get(index)?)))
        else {
            continue;
        };
        let held = reference.and_then(|(part, staff)| {
            let measure = score.parts[part].staves[staff].measures.get(index)?;
            Some((part, &measure.attributes))
        });
        let stated = held.and_then(|(part, held)| Some((part, held.key.as_ref()?)));
        if let Some((part, key)) = stated {
            concert = concert_of(part, key);
        }
        let key = written_of(&concert);
        let key = (stated.is_some() || index == 0 && key != Key::default()).then_some(key);

        let metre = time.measure_length();
        let played = staves
            .iter()
            .filter_map(|(staff, times)| longest(staff.measures.get(index)?, times.get(index)?))
            .map(|(_, length)| length)
            .max();
        let length = match played {
            Some(length)
                if !faulty.contains(&index)
                    && time.is_printed()
                    && length < metre
                    && length > Beats::from_integer(0) =>
            {
                short.push(index);
                length
            }
            _ => metre,
        };
        let rests = if length == metre {
            vec![Duration::Measure]
        } else {
            // The rests of a pickup lead up to the bar line.
            let start = match index {
                0 => metre - length,
                _ => Beats::from_integer(0),
            };
            time.rests(start, length)
        };

        for (staff, &clef) in built.iter_mut().zip(clefs) {
            let mut voice = Voice::new(1);
            voice.events = rests
                .iter()
                .map(|&duration| Event::Rest(Rest::new(duration)))
                .collect();
            staff.measures.push(Measure {
                number: from.number,
                attributes: MeasureAttributes {
                    clef: (index == 0).then_some(clef),
                    key: key.clone().filter(|_| !percussion(clef)),
                    time: from.attributes.time.clone(),
                    key_hidden: held.is_some_and(|(_, held)| held.key_hidden),
                    time_hidden: from.attributes.time_hidden,
                },
                voices: vec![voice],
                left_barline: from.left_barline,
                right_barline: from.right_barline,
                ending_start: from.ending_start.clone(),
                ending_stop: from.ending_stop,
                multiple_rest: from.multiple_rest,
                repeat_times: from.repeat_times,
                source_break: from.source_break,
                staff_size: from.staff_size,
                ..Measure::default()
            });
        }
    }
    (built, short)
}

/// Whether a direction stands over the score rather than over its staff. The
/// words of a sign are bold, and are taken in whatever else they are.
fn over_the_score(directions: &[Direction], index: usize) -> bool {
    is_for_the_score(directions, index)
        || matches!(&directions[index].kind,
            DirectionKind::Words { text, bold: true, .. } if is_sign_words(text))
}

/// The directions of a measure that stand over the score, each with its moment
/// and the voice, event and place in the list that hold it.
fn over_of(measure: &Measure, time: &TimeSignature) -> Vec<(Beats, [usize; 3])> {
    let mut found = Vec::new();
    for (voice, held) in measure.voices.iter().enumerate() {
        for (event, (held, onset)) in held
            .events
            .iter()
            .zip(onsets(&held.events, time))
            .enumerate()
        {
            let directions = held.directions();
            for (index, direction) in directions.iter().enumerate() {
                if !over_the_score(directions, index) {
                    continue;
                }
                // A metronome mark stands with the words written before it,
                // wherever its own offset puts its playback.
                let offset = match direction.kind {
                    DirectionKind::Metronome { .. } => index
                        .checked_sub(1)
                        .filter(|&before| is_tempo_words(directions, before))
                        .map_or(direction.offset, |before| directions[before].offset),
                    _ => direction.offset,
                };
                found.push((onset + offset, [voice, event, index]));
            }
        }
    }
    found
}

/// Whether two marks say the same, however each is set.
fn says(one: &DirectionKind, other: &DirectionKind) -> bool {
    use DirectionKind::{Coda, Metronome, Rehearsal, Segno, Words};
    match (one, other) {
        (Words { text, .. }, Words { text: other, .. }) => {
            text.trim().to_lowercase() == other.trim().to_lowercase()
        }
        (Rehearsal { text, .. }, Rehearsal { text: other, .. }) => text == other,
        (
            Metronome {
                beat,
                dots,
                per_minute,
                ..
            },
            Metronome {
                beat: other_beat,
                dots: other_dots,
                per_minute: other_per_minute,
                ..
            },
        ) => (beat, dots, per_minute) == (other_beat, other_dots, other_per_minute),
        (Segno, Segno) | (Coda, Coda) => true,
        _ => false,
    }
}

/// Moves what stands over the score from the staff `from` to `to`. What one of
/// the staves `seen` says at the same moment is not said again: it goes with
/// `from`, or stays there where `stays` says the staff does.
fn rehome(
    score: &mut Score,
    from: StaffAt,
    to: StaffAt,
    seen: &[StaffAt],
    stays: bool,
) -> Homeless {
    let staff = |(part, staff): StaffAt| &score.parts[part].staves[staff];
    let times = metres(staff(from));
    let to_times = metres(staff(to));
    let seen: Vec<(&Staff, Vec<TimeSignature>)> = seen
        .iter()
        .map(|&at| (staff(at), metres(staff(at))))
        .collect();
    let said: Vec<Vec<(DirectionKind, Beats)>> = (0..times.len())
        .map(|bar| {
            seen.iter()
                .filter_map(|(staff, times)| Some((staff.measures.get(bar)?, times.get(bar)?)))
                .flat_map(|(measure, time)| {
                    over_of(measure, time)
                        .into_iter()
                        .map(|(moment, [voice, event, index])| {
                            let held = &measure.voices[voice].events[event];
                            (held.directions()[index].kind.clone(), moment)
                        })
                })
                .collect()
        })
        .collect();

    let mut homeless = Vec::new();
    for (bar, time) in times.iter().enumerate() {
        let found = over_of(&score.parts[from.0].staves[from.1].measures[bar], time);
        if found.is_empty() {
            continue;
        }
        // From the back, so that the places before stay as they were found.
        let mut taken = Vec::new();
        for (moment, [voice, event, index]) in found.into_iter().rev() {
            let measure = &mut score.parts[from.0].staves[from.1].measures[bar];
            let onset = onsets(&measure.voices[voice].events, time)[event];
            let held = &mut measure.voices[voice].events[event];
            let kind = &held.directions()[index].kind;
            let twice = said[bar]
                .iter()
                .any(|(said, then)| *then == moment && says(said, kind));
            if twice && stays {
                continue;
            }
            // The words of a metronome mark, where they stay behind because
            // the other staff says them already.
            let directions = held.directions();
            let left = (stays && matches!(kind, DirectionKind::Metronome { .. }))
                .then(|| index.checked_sub(1))
                .flatten()
                .filter(|&before| is_tempo_words(directions, before))
                .map(|before| &directions[before].kind)
                .filter(|words| {
                    said[bar]
                        .iter()
                        .any(|(said, then)| *then == moment && says(said, words))
                })
                .cloned();
            let direction = held.directions_mut().remove(index);
            if !twice {
                // A metronome mark has its own moment of playback, which is
                // not where it stands.
                taken.push((moment, onset + direction.offset, direction, left));
            }
        }
        if taken.is_empty() {
            continue;
        }
        let Some(measure) = score.parts[to.0].staves[to.1].measures.get_mut(bar) else {
            homeless.push(bar);
            continue;
        };
        let mut placed: HashMap<(usize, usize), usize> = HashMap::new();
        for (moment, own, mut direction, left) in taken.into_iter().rev() {
            let host = measure
                .voices
                .iter()
                .enumerate()
                .flat_map(|(voice, held)| {
                    let starts = onsets(&held.events, &to_times[bar]);
                    let ends =
                        held.events.iter().zip(&starts).map(|(event, &start)| {
                            (start, start + event.whole_notes(&to_times[bar]))
                        });
                    ends.enumerate()
                        .map(|(event, (start, end))| {
                            let rank = host_rank(start, end, held.number, moment);
                            (rank, voice, event, start)
                        })
                        .collect::<Vec<_>>()
                })
                .min_by_key(|&(rank, ..)| rank);
            let Some((_, voice, event, onset)) = host else {
                homeless.push(bar);
                continue;
            };
            direction.offset = own - onset;
            let held = measure.voices[voice].events[event].directions_mut();
            // A rehearsal mark goes last, which stacks it outside the note's
            // own; the rest go before them, as in a new score.
            if matches!(direction.kind, DirectionKind::Rehearsal { .. }) {
                held.push(direction);
            } else {
                // A metronome mark goes right after the words of its tempo:
                // those moved with it, or the same ones already there.
                let beside = left.and_then(|words| {
                    held.iter().position(|direction| {
                        says(&direction.kind, &words) && onset + direction.offset == moment
                    })
                });
                let count = placed.entry((voice, event)).or_default();
                let at = beside.map_or(*count, |words| words + 1).min(held.len());
                held.insert(at, direction);
                if at <= *count {
                    *count += 1;
                }
            }
        }
    }
    homeless
}

/// The concert key of each bar as the other parts have it, from a staff that
/// does not transpose where there is one.
fn concert_keys(score: &Score, but: usize) -> Vec<Option<Key>> {
    let staves = || {
        score
            .parts
            .iter()
            .enumerate()
            .filter(|&(part, _)| part != but)
            .flat_map(|(_, part)| part.staves.iter().map(move |staff| (part, staff)))
            .filter(|(_, staff)| !percussion(first_clef(staff)))
    };
    let plain = |part: &Part| part.transpose.is_none_or(|by| by.chromatic % 12 == 0);
    let Some((part, staff)) = staves()
        .find(|&(part, _)| plain(part))
        .or_else(|| staves().next())
    else {
        return Vec::new();
    };
    let mut written = Key::default();
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(key) = &measure.attributes.key {
                written = key.clone();
            }
            Some(
                part.transpose
                    .map_or_else(|| written.clone(), |by| by.concert_key(&written)),
            )
        })
        .collect()
}

/// Puts the part at `at` in the transposition `new` and writes its notes, chord
/// names and keys so that it sounds as it did.
pub fn retranspose(score: &mut Score, at: usize, new: Option<Transpose>) {
    let ids: HashSet<Id> = score.parts[at]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(Event::ids)
        .collect();
    let mut courtesy = HashSet::new();
    score.read_signs(|note, needed| {
        if ids.contains(&note.id) && needed.is_none() && note.accidental.is_some() {
            courtesy.insert(note.id);
        }
    });

    let others = concert_keys(score, at);
    let part = &mut score.parts[at];
    let old = part.transpose;
    part.transpose = new;
    for staff in &mut part.staves {
        if percussion(first_clef(staff)) {
            continue;
        }
        let mut written = Key::default();
        for (index, measure) in staff.measures.iter_mut().enumerate() {
            let stated = measure.attributes.key.clone();
            if let Some(key) = &stated {
                written = key.clone();
            }
            let mut concert = old.map_or_else(|| written.clone(), |by| by.concert_key(&written));
            // A part's own key may be the enharmonic of the score's, which the
            // score's then stands for.
            if let Some(Some(score_key)) = others.get(index)
                && let (Some(own), Some(said)) = (concert.fifths(), score_key.fifths())
                && (own - said).rem_euclid(12) == 0
            {
                concert = score_key.clone();
            }
            let key = new.map_or_else(|| concert.clone(), |by| by.written_key(&concert));
            if stated.is_some() || index == 0 && key != Key::default() {
                measure.attributes.key = Some(key.clone());
            }
            let Some(mut by) = Transpose::between(old, new) else {
                continue;
            };
            // Where the new key is the enharmonic of the interval's, the notes
            // are spelled as that key has them.
            if let (Some(from), Some(to)) = (written.fifths(), key.fifths()) {
                let steps = (7 * i32::from(by.chromatic) - i32::from(to) + i32::from(from)) / 12;
                by.diatonic = i8::try_from(steps).unwrap_or(by.diatonic);
            }
            for event in measure
                .voices
                .iter_mut()
                .flat_map(|voice| &mut voice.events)
            {
                for direction in event.directions_mut() {
                    if let DirectionKind::Harmony(harmony) = &mut direction.kind {
                        *harmony = harmony.transposed(by);
                    }
                }
                let Event::Chord(chord) = event else {
                    continue;
                };
                let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
                for note in graces.chain(&mut chord.notes) {
                    if let NotePlacement::Pitched(pitch) = &mut note.placement {
                        *pitch = pitch.transposed(by, &key);
                    }
                }
            }
        }
    }

    score.read_signs(|note, needed| {
        if !ids.contains(&note.id) {
            return;
        }
        let kept = note
            .pitch()
            .filter(|pitch| courtesy.contains(&note.id) && pitch.alter_quarters % 2 == 0)
            .and_then(|pitch| Accidental::from_alter(pitch.alter_quarters / 2));
        // Brackets mark a reminder, which a sign that is needed is not.
        note.accidental_parentheses &= needed.is_none() && kept.is_some();
        note.accidental = needed.or(kept);
    });
}
