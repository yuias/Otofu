//! Where a part goes in the order of a score, which parts are bracketed
//! together and how equal instruments are numbered.
//!
//! The file holds no flag for it: what is exactly as the rule would make it
//! follows the rule, and anything else is left as it is. [`follows`] asks which
//! that is before an edit of the parts, and [`dressed`] makes those anew after
//! it. Both take the whole score, never the view of one part.

use std::collections::{HashMap, HashSet};

use otofu_model::instrument::{FULL_SCORE_PARTS, placed};
use otofu_model::{Family, GroupSymbol, Id, Instrument, NameLanguage, Part, PartGroup, Score};

/// The instrument the rule takes the part at `at` for: see
/// [`Score::played_instrument`].
pub fn instrument_of(score: &Score, at: usize) -> Option<Instrument> {
    score.played_instrument(at)
}

/// The language to name a part of `score` that plays `instrument` in: that of
/// the names of its instrument's parts, then that of all names, then `setting`.
/// Only names that are exactly the table's tell a language, and each narrows
/// what the one before leaves open. Short names tell nothing: most are the same
/// in two languages or more.
pub fn name_language(
    score: &Score,
    instrument: Option<Instrument>,
    setting: NameLanguage,
) -> NameLanguage {
    // The languages all of `names` that are the table's are of.
    fn shared<'a>(names: impl Iterator<Item = &'a str>) -> Vec<NameLanguage> {
        let mut shared = NameLanguage::ALL.to_vec();
        for name in names {
            let held: Vec<NameLanguage> = Instrument::all()
                .iter()
                .flat_map(|row| row.instrument.exact_names(name, false))
                .map(|(language, _)| language)
                .collect();
            if !held.is_empty() {
                shared.retain(|language| held.contains(language));
            }
        }
        shared
    }
    let beside = score
        .parts
        .iter()
        .enumerate()
        .filter(|&(at, _)| instrument.is_some() && instrument_of(score, at) == instrument);
    let mut open = NameLanguage::ALL.to_vec();
    for names in [
        shared(beside.filter_map(|(_, part)| part.name.as_deref())),
        shared(score.parts.iter().filter_map(|part| part.name.as_deref())),
    ] {
        // Names that share no language with what is open tell nothing.
        if open.iter().any(|language| names.contains(language)) {
            open.retain(|language| names.contains(language));
        }
    }
    match open.first() {
        Some(&first) if !open.contains(&setting) => first,
        _ => setting,
    }
}

/// The place a new part that plays `new` goes to, as
/// [`put_in`](super::put_in) takes it: see [`placed`]. Where the order says
/// nothing, below the part `below`, else last.
pub fn placed_in(score: &Score, new: Instrument, below: Option<Id>) -> usize {
    placed(&instruments(score), new).unwrap_or_else(|| {
        below
            .and_then(|below| score.parts.iter().position(|part| part.id == below))
            .map_or(score.parts.len(), |at| at + 1)
    })
}

/// The brackets the rule draws over the parts as they stand, without ids.
pub fn brackets(score: &Score) -> Vec<PartGroup> {
    let full = score.parts.len() >= FULL_SCORE_PARTS;
    // One bracket may stand over the parts of one section.
    let section = |instrument: &Option<Instrument>| {
        let instrument = (*instrument)?;
        match instrument.row().family {
            Family::Voices => Some(Family::Voices),
            Family::Keyboards | Family::Plucked | Family::Staves => None,
            _ if instrument == Instrument::DrumSet => None,
            // A small score brackets its winds, strings and percussion as one.
            _ if !full => Some(Family::Woodwinds),
            Family::Saxophones => Some(Family::Woodwinds),
            family => Some(family),
        }
    };
    let mut groups = Vec::new();
    let mut bracket = |first, end, barline| {
        groups.push(PartGroup {
            first,
            end,
            symbol: GroupSymbol::Bracket,
            barline,
            ..PartGroup::default()
        });
    };
    let mut first = 0;
    for run in instruments(score).chunk_by(|one, other| section(one) == section(other)) {
        if let Some(section) = section(&run[0])
            && run.len() > 1
        {
            let barline = section != Family::Voices;
            bracket(first, first + run.len(), barline);
            let mut at = first;
            for equal in run.chunk_by(PartialEq::eq) {
                if equal.len() > 1 && equal.len() < run.len() {
                    bracket(at, at + equal.len(), barline);
                }
                at += equal.len();
            }
        }
        first += run.len();
    }
    groups
}

/// What of a score is as the rule would make it, asked before an edit.
#[derive(Debug, Clone)]
pub struct Followed {
    /// The id of each group, with the ids of the parts it is over; `None` where
    /// the groups are not the rule's.
    brackets: Option<Vec<(Vec<Id>, Id)>>,
    /// The instruments whose names, and those whose short names, are not the
    /// rule's.
    own_names: HashSet<Instrument>,
    own_shorts: HashSet<Instrument>,
    /// The part of a score that has one.
    only: Option<Id>,
}

pub fn follows(score: &Score) -> Followed {
    let only = match score.parts.as_slice() {
        [part] => Some(part),
        _ => None,
    };
    let [own_names, own_shorts] = [false, true].map(|short| {
        players(score)
            .into_iter()
            .filter(|(instrument, places)| {
                // The one part of a score gets what it lacks when a second comes.
                if only.is_some_and(|part| {
                    let owed = || owed_short(part, *instrument, NameLanguage::English).is_some();
                    unnamed(part, short) || short && owed()
                }) {
                    return false;
                }
                // Not as the rule writes them where it writes none.
                let ruled = ruled(score, *instrument, places, short);
                ruled.is_none_or(|ruled| {
                    ruled.iter().zip(places).any(|(ruled, &at)| {
                        let part = &score.parts[at];
                        let held = if short {
                            &part.abbreviation
                        } else {
                            &part.name
                        };
                        held.as_ref() != Some(ruled)
                    })
                })
            })
            .map(|(instrument, _)| instrument)
            .collect()
    });
    let brackets = same(&score.groups, &brackets(score)).then(|| held(score));
    Followed {
        brackets,
        own_names,
        own_shorts,
        only: only.map(|part| part.id),
    }
}

/// Numbers, brackets and, where a second part has come, names the parts after
/// an edit of them, as far as `followed` has the score follow the rule. A part
/// that is new has the table's plain names when it comes. `language` is what
/// [`name_language`] answered before the edit. Every group has an id when this
/// answers.
pub fn dressed(score: &mut Score, followed: &Followed, language: NameLanguage) {
    if let Some(only) = followed.only
        && score.parts.len() > 1
        && let Some(at) = score.parts.iter().position(|part| part.id == only)
    {
        let known = instrument_of(score, at);
        let part = &mut score.parts[at];
        if !part.print_name {
            part.print_name = true;
            part.print_abbreviation = true;
        }
        if let Some(instrument) = known {
            if unnamed(part, false) {
                if unnamed(part, true) {
                    part.abbreviation = Some(instrument.row().short_name(language).to_owned());
                }
                part.name = Some(instrument.row().name(language).to_owned());
            } else if let Some(short) = owed_short(part, instrument, language) {
                part.abbreviation = Some(short.to_owned());
            }
        }
    }
    for (instrument, places) in players(score) {
        for (short, own) in [(false, &followed.own_names), (true, &followed.own_shorts)] {
            if own.contains(&instrument) {
                continue;
            }
            let Some(texts) = ruled(score, instrument, &places, short) else {
                continue;
            };
            for (&at, text) in places.iter().zip(texts) {
                let part = &mut score.parts[at];
                let held = if short {
                    &mut part.abbreviation
                } else {
                    &mut part.name
                };
                *held = Some(text);
            }
        }
    }
    if let Some(had) = &followed.brackets {
        let mut made = brackets(score);
        if !same(&score.groups, &made) {
            keep_ids(score, &mut made, had);
            score.groups = made;
        }
    }
    score.assign_ids();
}

/// The groups of `score` as the rule makes them, without its names but with its
/// groups of one part, which label the players of a staff and are no bracket.
/// `None` where that changes nothing.
pub(crate) fn reset(score: &Score) -> Option<Vec<PartGroup>> {
    let mut made = brackets(score);
    // Before the groups of one part come in, which keep their own ids.
    keep_ids(score, &mut made, &held(score));
    made.extend(
        score
            .groups
            .iter()
            .filter(|group| group.len() == 1)
            .cloned(),
    );
    (!same(&score.groups, &made)).then_some(made)
}

fn instruments(score: &Score) -> Vec<Option<Instrument>> {
    (0..score.parts.len())
        .map(|at| instrument_of(score, at))
        .collect()
}

/// The places of the parts of each instrument, from the top.
fn players(score: &Score) -> HashMap<Instrument, Vec<usize>> {
    let mut players: HashMap<Instrument, Vec<usize>> = HashMap::new();
    for (at, instrument) in instruments(score).into_iter().enumerate() {
        if let Some(instrument) = instrument {
            players.entry(instrument).or_default().push(at);
        }
    }
    players
}

/// Whether the part has no name in any form; with `short`, no name of either
/// kind.
fn unnamed(part: &Part, short: bool) -> bool {
    part.name.is_none()
        && part.name_display.is_none()
        && (!short || part.abbreviation.is_none() && part.abbreviation_display.is_none())
}

/// The short name the table has for a part that is called exactly by its name
/// of `instrument` and has none, in the language of that name; `language` where
/// the name is the same in several.
fn owed_short(part: &Part, instrument: Instrument, language: NameLanguage) -> Option<&'static str> {
    let without = part.abbreviation.is_none()
        && part.abbreviation_display.is_none()
        && part.name_display.is_none();
    let name = part.name.as_deref().filter(|_| without)?;
    let row = instrument.row();
    let mut spoken = NameLanguage::ALL
        .into_iter()
        .filter(|&held| row.name(held) == name);
    let first = spoken.next()?;
    let found = match row.name(language) == name {
        true => language,
        false => first,
    };
    Some(row.short_name(found))
}

/// The names of the parts at `places`, which are all those of `instrument`, as
/// the rule writes them; with `short`, their short names. Each stays in its own
/// language. `None` where one of them is not the table's, or is printed in a
/// form of its own.
fn ruled(
    score: &Score,
    instrument: Instrument,
    places: &[usize],
    short: bool,
) -> Option<Vec<String>> {
    places
        .iter()
        .enumerate()
        .map(|(index, &at)| {
            let part = &score.parts[at];
            let (text, printed) = if short {
                (&part.abbreviation, &part.abbreviation_display)
            } else {
                (&part.name, &part.name_display)
            };
            let text = text.as_deref().filter(|_| printed.is_none())?;
            let (_, name) = instrument.exact_names(text, short).next()?;
            Some(match places.len() {
                1 => name.to_owned(),
                _ => instrument.numbered(name, index + 1),
            })
        })
        .collect()
}

/// The ids of the parts a group is over.
fn over(score: &Score, group: &PartGroup) -> Vec<Id> {
    score.parts[group.first..group.end]
        .iter()
        .map(|part| part.id)
        .collect()
}

/// The id of each group, with the ids of the parts it is over.
fn held(score: &Score) -> Vec<(Vec<Id>, Id)> {
    score
        .groups
        .iter()
        .map(|group| (over(score, group), group.id))
        .collect()
}

/// Gives each of `made` the id `had` has for a group over the same parts.
fn keep_ids(score: &Score, made: &mut [PartGroup], had: &[(Vec<Id>, Id)]) {
    for group in made {
        let parts = over(score, group);
        if let Some(&(_, id)) = had.iter().find(|(held, _)| *held == parts) {
            group.id = id;
        }
    }
}

/// Whether two lists hold the same groups, their ids and sequence aside.
fn same(one: &[PartGroup], other: &[PartGroup]) -> bool {
    let sorted = |groups: &'_ [PartGroup]| {
        let mut groups = groups.to_vec();
        groups.sort_by_key(|group| (group.first, group.end));
        groups
    };
    sorted(one) == sorted(other)
}
