//! Syllables, and what taking one out does to those beside it.

use super::Session;
use otofu_model::{Command, Event, Id, Located, Lyric, Measure, Syllabic};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

/// The lyric lists a batch changes, by chord, as it will leave them. A chord
/// not in here keeps the score's.
pub(super) type LyricLists = BTreeMap<Id, Vec<Lyric>>;

impl Session {
    /// Takes the syllable at `index` of the chord's list out of `lists`. A
    /// hyphen stays across the gap only where one stood on both sides of it.
    pub(super) fn remove_syllable(&self, lists: &mut LyricLists, chord: Id, index: usize) {
        let Some(lyrics) = self.lyrics_in(lists, chord) else {
            return;
        };
        if index >= lyrics.len() {
            return;
        }
        let removed = lyrics.remove(index);
        let verse = removed.number;

        let before = self.syllable_beside(lists, chord, verse, false);
        let joined = goes_on(removed.syllabic)
            && before.is_some_and(|(chord, index)| {
                self.lyrics_in(lists, chord)
                    .is_some_and(|lyrics| goes_on(lyrics[index].syllabic))
            });
        if joined {
            return;
        }
        if let Some((chord, index)) = before
            && let Some(lyrics) = self.lyrics_in(lists, chord)
        {
            let continues = matches!(lyrics[index].syllabic, Syllabic::Middle | Syllabic::End);
            lyrics[index].syllabic = syllabic(continues, false);
        }
        if let Some((chord, index)) = self.syllable_beside(lists, chord, verse, true)
            && let Some(lyrics) = self.lyrics_in(lists, chord)
        {
            lyrics[index].syllabic = syllabic(false, goes_on(lyrics[index].syllabic));
        }
    }

    /// One `SetLyrics` for each chord of `lists` that differs from the score.
    pub(super) fn set_lyrics(&self, lists: LyricLists) -> impl Iterator<Item = Command> {
        lists.into_iter().filter_map(|(id, lyrics)| {
            let Event::Chord(chord) = self.event_of(id)? else {
                return None;
            };
            (chord.lyrics != lyrics).then_some(Command::SetLyrics { chord: id, lyrics })
        })
    }

    fn lyrics_in<'a>(&self, lists: &'a mut LyricLists, chord: Id) -> Option<&'a mut Vec<Lyric>> {
        match lists.entry(chord) {
            Entry::Occupied(held) => Some(held.into_mut()),
            Entry::Vacant(free) => match self.event_of(chord)? {
                Event::Chord(chord) => Some(free.insert(chord.lyrics.clone())),
                Event::Rest(_) => None,
            },
        }
    }

    /// The nearest syllable of `verse` after `chord`, or before it, in its
    /// voice, as the chord that holds it and its place in that chord's list.
    fn syllable_beside(
        &self,
        lists: &LyricLists,
        chord: Id,
        verse: u8,
        after: bool,
    ) -> Option<(Id, usize)> {
        let Some(Located::Chord(at)) = self.score.locate(chord) else {
            return None;
        };
        let measures = &self.score.parts[at.part].staves[at.staff].measures;
        let own = &measures[at.measure].voices[at.voice];
        let number = own.number;
        let holds = |event: &Event| {
            let Event::Chord(chord) = event else {
                return None;
            };
            let lyrics = lists.get(&chord.id).unwrap_or(&chord.lyrics);
            let index = lyrics.iter().position(|lyric| lyric.number == verse)?;
            Some((chord.id, index))
        };
        if after {
            own.events[at.event + 1..]
                .iter()
                .chain(
                    measures[at.measure + 1..]
                        .iter()
                        .flat_map(|measure| voice_events(measure, number)),
                )
                .find_map(holds)
        } else {
            own.events[..at.event]
                .iter()
                .rev()
                .chain(
                    measures[..at.measure]
                        .iter()
                        .rev()
                        .flat_map(|measure| voice_events(measure, number).iter().rev()),
                )
                .find_map(holds)
        }
    }
}

/// By number, since a voice's place in the list differs from bar to bar.
fn voice_events(measure: &Measure, number: u8) -> &[Event] {
    measure
        .voices
        .iter()
        .find(|voice| voice.number == number)
        .map_or(&[], |voice| &voice.events)
}

/// Whether a hyphen follows the syllable.
fn goes_on(syllabic: Syllabic) -> bool {
    matches!(syllabic, Syllabic::Begin | Syllabic::Middle)
}

fn syllabic(continues: bool, goes_on: bool) -> Syllabic {
    match (continues, goes_on) {
        (false, false) => Syllabic::Single,
        (false, true) => Syllabic::Begin,
        (true, true) => Syllabic::Middle,
        (true, false) => Syllabic::End,
    }
}
