use super::blocks::Block;
use super::score::{events_of, metres, onsets, source_voice};
use super::voices::Orphaned;
use super::{Editing, StaffAt};
use crate::build::At;
use crate::drums::{self, Tone};
use crate::finding::Finding;
use crate::form::Syllable;
use crate::place;
use otofu_model::{Beats, Event, Id, Lyric, LyricAlign, Score, SpannerKind, Syllabic};
use std::collections::{HashMap, HashSet};

/// A note of one voice of a staff, in the order they are sung.
#[derive(Clone, Copy)]
struct Sung {
    bar: usize,
    voice: usize,
    event: usize,
}

/// The chords and rests of the voice `number` of a staff, rests as `None`.
fn sung(score: &Score, (part, staff): StaffAt, number: u8) -> Vec<(usize, Option<Sung>)> {
    let mut sung = Vec::new();
    for (bar, measure) in score.parts[part].staves[staff].measures.iter().enumerate() {
        for (voice, held) in measure.voices.iter().enumerate() {
            if held.number != number {
                continue;
            }
            for (event, held) in held.events.iter().enumerate() {
                let at = matches!(held, Event::Chord(_)).then_some(Sung { bar, voice, event });
                sung.push((bar, at));
            }
        }
    }
    sung
}

fn lyrics_at(score: &mut Score, (part, staff): StaffAt, at: Sung) -> &mut Vec<Lyric> {
    match &mut score.parts[part].staves[staff].measures[at.bar].voices[at.voice].events[at.event] {
        Event::Chord(chord) => &mut chord.lyrics,
        Event::Rest(_) => unreachable!("only chords are sung"),
    }
}

/// The notes a tie of the text leads to.
fn tied_into(score: &Score, part: usize) -> HashSet<Id> {
    let pitches: HashMap<Id, Tone> = score.parts[part]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            graces.chain(&chord.notes)
        })
        .map(|note| (note.id, drums::tone(note)))
        .collect();
    score.parts[part]
        .spanners
        .iter()
        .filter(|spanner| {
            spanner.kind == SpannerKind::Tie
                && pitches.get(&spanner.from) == pitches.get(&spanner.to)
        })
        .map(|spanner| spanner.to)
        .collect()
}

/// Whether each chord of the voice in the bar is struck, in order.
fn struck(score: &Score, staff: StaffAt, bar: usize, number: u8) -> Vec<(Beats, bool)> {
    let reached = tied_into(score, staff.0);
    let time = metres(&score.parts[staff.0].staves[staff.1])[bar].clone();
    let measure = &score.parts[staff.0].staves[staff.1].measures[bar];
    let events = events_of(measure, number);
    events
        .iter()
        .zip(onsets(events, &time))
        .filter_map(|(event, onset)| match event {
            Event::Chord(chord) => Some((
                onset,
                !chord.notes.iter().all(|note| reached.contains(&note.id)),
            )),
            Event::Rest(_) => None,
        })
        .collect()
}

fn goes_on(syllabic: Syllabic) -> bool {
    matches!(syllabic, Syllabic::Begin | Syllabic::Middle)
}

fn syllabic(before: bool, after: bool) -> Syllabic {
    match (before, after) {
        (false, false) => Syllabic::Single,
        (false, true) => Syllabic::Begin,
        (true, true) => Syllabic::Middle,
        (true, false) => Syllabic::End,
    }
}

impl Editing {
    /// Gives the syllables of events that are gone to what now stands at their
    /// onsets, unless the script gives the verse again.
    pub(super) fn carry_lyrics(&mut self, blocks: &[Block]) {
        for orphaned in std::mem::take(&mut self.orphaned) {
            let Orphaned {
                bar,
                staff,
                number,
                onset,
                lyrics,
            } = orphaned;
            let given: HashSet<u8> = blocks
                .iter()
                .filter(|block| block.bar == bar)
                .flat_map(|block| &block.lyrics)
                .filter(|(at, ..)| {
                    (at.part, at.staff) == staff
                        && source_voice(&self.before, staff, at.voice) == number
                })
                .map(|&(_, verse, ..)| verse)
                .collect();
            let time = self.time(staff, bar);
            let measure = &mut self.next.parts[staff.0].staves[staff.1].measures[bar];
            let chord = measure
                .voices
                .iter_mut()
                .find(|voice| voice.number == number)
                .and_then(|voice| {
                    let at = onsets(&voice.events, &time)
                        .iter()
                        .position(|&held| held == onset)?;
                    match &mut voice.events[at] {
                        Event::Chord(chord) => Some(chord),
                        Event::Rest(_) => None,
                    }
                });
            match chord {
                Some(chord) => chord.lyrics = lyrics,
                None => {
                    for lyric in lyrics.iter().filter(|lyric| !given.contains(&lyric.number)) {
                        let what = format!("the syllable \"{}\"", lyric.text);
                        let voice = place::voice_number(
                            &self.before.parts[staff.0].staves[staff.1],
                            number,
                        );
                        self.lose(bar, Some(staff), Some(voice), &what);
                    }
                }
            }
        }
    }

    /// The word lines of the script.
    pub(super) fn lyrics(&mut self, blocks: &[Block]) {
        let mut lines: Vec<(usize, At, u8, &[Syllable], usize)> = blocks
            .iter()
            .flat_map(|block| {
                block
                    .lyrics
                    .iter()
                    .map(|&(at, verse, syllables, line)| (block.bar, at, verse, syllables, line))
            })
            .collect();
        lines.sort_by_key(|line| line.0);
        for (bar, at, verse, syllables, line) in lines {
            let staff = (at.part, at.staff);
            if !self.reaches(staff, bar) {
                let finding = Finding::error("bar-unknown", "this staff has no such bar");
                self.fail(finding, bar, staff, at.voice, line);
                continue;
            }
            let number = source_voice(&self.before, staff, at.voice);
            let shown = self.written.bars[bar].lyrics.get(&(staff, at.voice, verse));
            let now = struck(&self.next, staff, bar, number);
            let notes = now.iter().filter(|held| held.1).count();
            let fits = syllables.is_empty() || syllables.len() == notes;
            let same = match shown {
                Some(shown) => shown == syllables,
                None => fits && syllables.iter().all(|held| *held == Syllable::Nothing),
            };
            if same && now == struck(&self.before, staff, bar, number) {
                continue;
            }
            if !fits {
                let count = |count: usize, one: &str| match count {
                    1 => format!("1 {one}"),
                    _ => format!("{count} {one}s"),
                };
                let message = format!(
                    "{} for {}: _ holds the syllable before, * is none; rests and notes a tie \
                     leads to take none",
                    count(syllables.len(), "syllable"),
                    count(notes, "note")
                );
                let finding = Finding::error("lyrics-count", message);
                self.fail(finding, bar, staff, at.voice, line);
                continue;
            }
            let next_held = self
                .written
                .bars
                .get(bar + 1)
                .and_then(|next| next.lyrics.get(&(staff, at.voice, verse)))
                .is_some_and(|next| next.first() == Some(&Syllable::Held));
            let shown = shown.cloned().unwrap_or_default();
            if !self.set_verse(staff, bar, number, verse, &shown, syllables, next_held) {
                let finding = Finding::error(
                    "lyrics-held",
                    "_ holds the syllable before, and there is none; * is no syllable",
                );
                self.fail(finding, bar, staff, at.voice, line);
            }
        }
    }

    /// Puts a verse's syllables of one bar on its struck notes, `shown` being
    /// those it had, and sets right the syllables on either side. A syllable
    /// that reads as before stays as it is, since a source says more of one
    /// than the words do. False where `_` has nothing to hold.
    #[allow(clippy::too_many_arguments)]
    fn set_verse(
        &mut self,
        staff: StaffAt,
        bar: usize,
        number: u8,
        verse: u8,
        shown: &[Syllable],
        syllables: &[Syllable],
        next_held: bool,
    ) -> bool {
        let line = sung(&self.next, staff, number);
        let now = struck(&self.next, staff, bar, number);
        let mut found = true;
        // Whether `_` came after the syllable on the note at each onset.
        let followed = |syllables: &[Syllable], at: usize| match syllables.get(at + 1) {
            Some(next) => *next == Syllable::Held,
            None => next_held,
        };
        let was_followed: HashMap<Beats, bool> = struck(&self.before, staff, bar, number)
            .into_iter()
            .filter(|held| held.1)
            .enumerate()
            .map(|(at, (onset, _))| (onset, followed(shown, at)))
            .collect();

        let of_verse = |score: &mut Score, at: Sung| {
            lyrics_at(score, staff, at)
                .iter()
                .find(|lyric| lyric.number == verse)
                .cloned()
        };
        let extend = |score: &mut Score, at: Sung, extend: bool| {
            if let Some(lyric) = lyrics_at(score, staff, at)
                .iter_mut()
                .find(|lyric| lyric.number == verse)
            {
                lyric.extend = extend;
            }
        };

        // The last syllable before the bar, and the one `_` would hold, which
        // a rest ends.
        let mut before: Option<Sung> = None;
        let mut held: Option<Sung> = None;
        for &(_, at) in line.iter().filter(|&&(of, _)| of < bar) {
            let Some(at) = at else {
                held = None;
                continue;
            };
            if of_verse(&mut self.next, at).is_some() {
                (before, held) = (Some(at), Some(at));
            }
        }
        let carried = before
            .and_then(|at| of_verse(&mut self.next, at))
            .is_some_and(|lyric| goes_on(lyric.syllabic));
        let mut hyphen = carried;
        // The hyphen the bar ended with before.
        let mut was_hyphen = carried;
        if shown.first() == Some(&Syllable::Held)
            && syllables.first() != Some(&Syllable::Held)
            && let Some(at) = held
        {
            extend(&mut self.next, at, false);
        }

        let mut chords = now.iter();
        let mut index = 0;
        for &(_, at) in line.iter().filter(|&&(of, _)| of == bar) {
            let Some(at) = at else {
                held = None;
                continue;
            };
            let Some(&(onset, struck)) = chords.next() else {
                break;
            };
            let old = of_verse(&mut self.next, at);
            let starts_with = was_hyphen;
            if let Some(old) = &old {
                was_hyphen = goes_on(old.syllabic);
            }
            // A tied note keeps what it had unless the verse goes.
            if !struck && !syllables.is_empty() {
                hyphen = old.map_or(hyphen, |old| goes_on(old.syllabic));
                continue;
            }
            let syllable = syllables.get(index);
            let holds_on = followed(syllables, index);
            index += 1;
            let lyrics = lyrics_at(&mut self.next, staff, at);
            let place = lyrics.iter().position(|lyric| lyric.number == verse);
            match syllable {
                Some(Syllable::Text { text, hyphen: on }) => {
                    let same = old
                        .as_ref()
                        .is_some_and(|old| old.text == *text && goes_on(old.syllabic) == *on);
                    let lyric = Lyric {
                        number: verse,
                        text: text.clone(),
                        syllabic: match &old {
                            Some(old) if same && starts_with == hyphen => old.syllabic,
                            _ => syllabic(hyphen, *on),
                        },
                        extend: old.as_ref().is_some_and(|old| {
                            same && was_followed.get(&onset) == Some(&holds_on) && old.extend
                        }),
                        align: old.map_or_else(LyricAlign::default, |old| old.align),
                    };
                    match place {
                        Some(place) => lyrics[place] = lyric,
                        None => {
                            let at = lyrics
                                .iter()
                                .position(|held| held.number > verse)
                                .unwrap_or(lyrics.len());
                            lyrics.insert(at, lyric);
                        }
                    }
                    hyphen = *on;
                    held = Some(at);
                }
                other => {
                    lyrics.retain(|lyric| lyric.number != verse);
                    if other == Some(&Syllable::Held) {
                        match held {
                            Some(at) => extend(&mut self.next, at, true),
                            None => found = false,
                        }
                    } else {
                        held = None;
                    }
                }
            }
        }
        if next_held && let Some(at) = held {
            extend(&mut self.next, at, true);
        }

        let after = line
            .iter()
            .filter(|&&(of, _)| of > bar)
            .filter_map(|&(_, at)| at)
            .find(|&at| of_verse(&mut self.next, at).is_some());
        if hyphen != was_hyphen
            && let Some(at) = after
            && let Some(lyric) = lyrics_at(&mut self.next, staff, at)
                .iter_mut()
                .find(|lyric| lyric.number == verse)
        {
            lyric.syllabic = syllabic(hyphen, goes_on(lyric.syllabic));
        }
        found
    }
}
