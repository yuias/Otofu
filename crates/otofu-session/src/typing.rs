//! Lyrics typed along the notes, and what writing or taking out a syllable
//! does to those beside it.

use super::curves::{following, places, preceding};
use super::{Session, highest};
use otofu_drawlist::TextAlign;
use otofu_engrave::layout::{Attached, MarkKind, MarkRole, Source};
use otofu_engrave::metrics::Metrics;
use otofu_engrave::{bounds, verse_line};
use otofu_model::{
    Beats, Chord, Command, Event, EventAt, Id, Located, Lyric, LyricAlign, Measure, SpannerKind,
    Syllabic,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypeLine {
    Lyrics,
    ChordNames,
}

/// Where the field stands. Ids, so that it outlives the edits made on the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypePlace {
    Syllable {
        chord: Id,
        verse: u8,
    },
    /// `measure` is a bar of one staff, `onset` a moment in it.
    ChordName {
        measure: Id,
        onset: Beats,
    },
}

/// How to draw the field, in the page's staff spaces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeSpot {
    pub page: usize,
    pub x: f32,
    pub baseline: f32,
    /// Cap height.
    pub size: f32,
    pub align: TextAlign,
    /// Ahead of the document's text fonts, as in `TextMark::family`.
    pub family: Option<String>,
    /// What is written there; empty where nothing is.
    pub text: String,
    /// The ink the field covers.
    pub ink: Option<Source>,
    /// The note or rest to select when typing ends.
    pub owner: Id,
}

/// How the field is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Leave {
    /// Not at all: the text has changed.
    Stay,
    Next,
    Previous,
    NextBar,
    PreviousBar,
    VerseDown,
    VerseUp,
    /// Back to the place before, taking the text along.
    Join,
    End,
}

/// What a change of the field, or leaving it, takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Typed {
    pub commands: Vec<Command>,
    /// `None`: typing has ended.
    pub to: Option<TypePlace>,
    /// What the field holds there, the cursor at its end. `None`: what is
    /// written there, selected whole.
    pub text: Option<String>,
    /// Pieces of a text that had no note left.
    pub left_over: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypeRefusal {
    NotAChordName,
}

/// A text to paste into a lyrics field: each run of spaces, line ends, hyphens
/// and underscores becomes one hyphen where it starts with one, else one space.
pub fn lyric_paste(text: &str) -> String {
    let mut pasted = String::new();
    let mut run = None;
    for c in text.chars() {
        let hyphen = is_hyphen(c);
        // The no-break spaces belong to a syllable.
        let space = c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}');
        if hyphen || space || c == '_' {
            run.get_or_insert(if hyphen { '-' } else { ' ' });
        } else {
            pasted.extend(run.take());
            pasted.push(c);
        }
    }
    pasted.extend(run);
    pasted
}

/// What stands after a piece of a cut text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Break {
    /// The word ends.
    Space,
    /// The word goes on.
    Hyphen,
}

/// A chord a verse is typed over, with its bar and its place in the voice.
#[derive(Debug, Clone, Copy)]
struct Stop {
    measure: usize,
    event: usize,
    chord: Id,
}

impl Stop {
    fn order(&self) -> (usize, usize) {
        (self.measure, self.event)
    }
}

/// The notes a tie leads from and to.
type Ties = HashSet<(Id, Id)>;

/// The lyric lists a batch changes, by chord, as it will leave them. A chord
/// not in here keeps the score's.
pub(super) type LyricLists = BTreeMap<Id, Vec<Lyric>>;

impl Session {
    /// Where typing starts with `held` selected, or `None` where no chord is
    /// held. Chord names are not typed yet.
    pub fn type_start(&self, held: &[Source], line: TypeLine) -> Option<TypePlace> {
        if line == TypeLine::ChordNames {
            return None;
        }
        let places = places(&self.score);
        let order = |at: EventAt| {
            let measures = &self.score.parts[at.part].staves[at.staff].measures;
            let number = measures[at.measure].voices[at.voice].number;
            (at.part, at.staff, number, at.measure, at.event)
        };
        let (syllables, others): (Vec<&Source>, Vec<&Source>) = held
            .iter()
            .partition(|source| matches!(source.attachment(), Some((Attached::Lyric, _))));

        let ids: Vec<Id> = others.iter().map(|source| source.id).collect();
        let mut chords: Vec<EventAt> = self
            .held(&ids)
            .chords
            .into_iter()
            .filter_map(|id| places.get(&id).copied())
            .collect();
        chords.sort_unstable_by_key(|&at| order(at));
        // Sorted first, since a selection of bars holds many and each look at
        // what is drawn goes through the pages.
        let first = chords.into_iter().find(|&at| {
            matches!(self.score.event(at), Some(Event::Chord(chord)) if !chord.is_hidden())
                && self.drawn_bars(at.part, at.staff).contains(&at.measure)
        });
        if let Some(mut at) = first {
            let ties = self.ties();
            while self.passed_over(at, 1, &ties)
                && let Some(before) = preceding(&self.score, at)
            {
                at = before;
            }
            return Some(TypePlace::Syllable {
                chord: self.score.event(at)?.id(),
                verse: 1,
            });
        }

        syllables
            .into_iter()
            .filter_map(|&source| {
                let place = self.type_at(source, MarkRole::Lyric)?;
                let TypePlace::Syllable { verse, .. } = place else {
                    return None;
                };
                Some(((order(*places.get(&source.id)?), verse), place))
            })
            .min_by_key(|&(order, _)| order)
            .map(|(_, place)| place)
    }

    /// The place of the text a double-click lands on.
    pub fn type_at(&self, source: Source, role: MarkRole) -> Option<TypePlace> {
        let (Attached::Lyric, index) = source.attachment()? else {
            return None;
        };
        let Event::Chord(chord) = self.event_of(source.id)? else {
            return None;
        };
        (role == MarkRole::Lyric).then_some(TypePlace::Syllable {
            chord: chord.id,
            verse: chord.lyrics.get(index)?.number,
        })
    }

    /// Where the field stands on the pages as they are now. `None` where the
    /// place is not drawn.
    pub fn type_spot(&self, at: &TypePlace) -> Option<TypeSpot> {
        let TypePlace::Syllable { chord, verse } = *at else {
            return None;
        };
        let Some(Located::Chord(place)) = self.score.locate(chord) else {
            return None;
        };
        let Some(Event::Chord(held)) = self.score.event(place) else {
            return None;
        };
        let mut drawn = self
            .layout
            .pages
            .iter()
            .enumerate()
            .flat_map(|(page, sheet)| sheet.systems.iter().map(move |system| (page, system)))
            .flat_map(|(page, system)| system.staves.iter().map(move |staff| (page, system, staff)))
            .filter(|(_, _, staff)| {
                (staff.part, staff.staff) == (place.part, place.staff)
                    && staff
                        .measures
                        .iter()
                        .any(|measure| measure.index == place.measure)
            });
        let (Some((page, system, staff)), None) = (drawn.next(), drawn.next()) else {
            return None;
        };

        let metrics = Metrics::new(&self.font, self.text.as_ref());
        let lyric = held.lyrics.iter().position(|lyric| lyric.number == verse);
        let source = lyric.map(|index| Source::attached(chord, Attached::Lyric, index));
        // The letters, set from their left edge: the hyphen and the line after
        // a syllable carry its source too.
        let letters = staff.marks.iter().find_map(|mark| match &mark.kind {
            MarkKind::Text(text)
                if text.role == MarkRole::Lyric
                    && text.align == TextAlign::Start
                    && mark.source == source =>
            {
                Some((text, bounds(mark, &metrics)))
            }
            _ => None,
        });
        // The field grows as it is typed in, so it is anchored as the syllable
        // is: by its middle, or the edge the source justified it to.
        let align = match lyric.map_or(LyricAlign::Center, |index| held.lyrics[index].align) {
            LyricAlign::Left => TextAlign::Start,
            LyricAlign::Center => TextAlign::Center,
            LyricAlign::Right => TextAlign::End,
        };
        let spot = |x, baseline, size, family, ink| TypeSpot {
            page,
            x,
            baseline,
            size,
            align,
            family,
            text: lyric.map_or_else(String::new, |index| held.lyrics[index].text.clone()),
            ink,
            owner: highest(held).id,
        };

        if let Some((text, ink)) = letters {
            let x = match align {
                TextAlign::Start => ink.left,
                TextAlign::Center => (ink.left + ink.right) * 0.5,
                TextAlign::End => ink.right,
            };
            return Some(spot(
                x,
                text.position.y,
                text.size,
                text.family.clone(),
                source,
            ));
        }
        // Over all staves, since the chord may be drawn on another than its own.
        let notes: Vec<Source> = held.notes.iter().map(|note| Source::new(note.id)).collect();
        let (_, centre) = system
            .staves
            .iter()
            .flat_map(|drawn| &drawn.measures)
            .flat_map(|measure| {
                measure.marks.iter().filter_map(|mark| match &mark.kind {
                    MarkKind::Glyph(head)
                        if head.role == MarkRole::Notehead
                            && mark.source.is_some_and(|source| notes.contains(&source)) =>
                    {
                        let left = head.position.x;
                        // A head moved aside for a second stands off the column
                        // the syllable is set by.
                        let off = measure
                            .columns
                            .iter()
                            .map(|column| (column.x - left).abs())
                            .fold(f32::MAX, f32::min);
                        Some((off, left + metrics.width(head.glyph) * head.scale * 0.5))
                    }
                    _ => None,
                })
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let line = verse_line(
            staff,
            verse,
            |source| {
                let (Attached::Lyric, index) = source.attachment()? else {
                    return None;
                };
                let Event::Chord(chord) = self.event_of(source.id)? else {
                    return None;
                };
                Some(chord.lyrics.get(index)?.number)
            },
            &self.engraved,
            &metrics,
        );
        Some(spot(centre, line.baseline, line.size, line.family, None))
    }

    /// What the field's `text` at `at` takes, and where the field goes. `was`
    /// is the field's text at the last call, or as the session set it.
    ///
    /// Typing has ended where `at` names nothing any more.
    pub fn typed(
        &self,
        at: &TypePlace,
        was: &str,
        text: &str,
        leave: Leave,
    ) -> Result<Typed, TypeRefusal> {
        let ended = |commands, left_over| Typed {
            commands,
            to: None,
            text: None,
            left_over,
        };
        let TypePlace::Syllable { chord, verse } = *at else {
            return Ok(ended(Vec::new(), 0));
        };
        let Some(Located::Chord(place)) = self.score.locate(chord) else {
            return Ok(ended(Vec::new(), 0));
        };
        let ties = self.ties();
        let stops = self.stops(place, verse, &ties);
        let next = |from: Stop| {
            stops
                .iter()
                .find(|stop| stop.order() > from.order())
                .copied()
        };
        let previous = |from: Stop| {
            stops
                .iter()
                .rfind(|stop| stop.order() < from.order())
                .copied()
        };
        // Not one of `stops` where it is a tied note with nothing of the verse.
        let here = Stop {
            measure: place.measure,
            event: place.event,
            chord,
        };
        let mut lists = LyricLists::new();

        if leave == Leave::Join {
            let Some(before) = previous(here) else {
                return Ok(Typed {
                    commands: Vec::new(),
                    to: Some(*at),
                    text: Some(text.to_owned()),
                    left_over: 0,
                });
            };
            if let Some(Event::Chord(held)) = self.score.event(place) {
                // By its beginning, since a field that has taken a text along
                // once holds more than what is written on the note it is at.
                let opened = held.lyrics.iter().position(|lyric| {
                    lyric.number == verse
                        && (was == lyric.text
                            || !lyric.text.is_empty() && was.starts_with(&lyric.text))
                });
                if let Some(index) = opened {
                    self.remove_syllable(&mut lists, chord, index);
                }
            }
            let joined = self.written_in(&lists, before.chord, verse) + text;
            return Ok(Typed {
                commands: self.set_lyrics(lists).collect(),
                to: Some(TypePlace::Syllable {
                    chord: before.chord,
                    verse,
                }),
                text: Some(joined),
                left_over: 0,
            });
        }

        // A separator typed over the selected text goes after it.
        let mut chars = text.chars();
        let text: Cow<str> = match (chars.next(), chars.next()) {
            (Some(c), None) if is_separator(c) && !was.is_empty() => format!("{was}{c}").into(),
            _ => text.into(),
        };
        let (pieces, last) = cut(was, &text);

        let mut at_stop = Some(here);
        for (nth, &(piece, after)) in pieces.iter().enumerate() {
            let Some(stop) = at_stop else {
                let unused = pieces[nth..].iter().map(|&(piece, _)| piece).chain([last]);
                let left_over = unused.filter(|piece| !piece.is_empty()).count();
                return Ok(ended(self.set_lyrics(lists).collect(), left_over));
            };
            // An empty piece further on is a Space typed over what is there.
            let piece = if nth > 0 && piece.is_empty() {
                Cow::Owned(self.written_in(&lists, stop.chord, verse))
            } else {
                Cow::Borrowed(piece)
            };
            self.put_syllable(&mut lists, &ties, stop.chord, verse, &piece, Some(after));
            at_stop = next(stop);
        }
        let Some(stop) = at_stop else {
            let left_over = usize::from(!last.is_empty());
            return Ok(ended(self.set_lyrics(lists).collect(), left_over));
        };

        // After a cut that ends the text the field shows what is written.
        let shows_written = !pieces.is_empty() && last.is_empty();
        if leave == Leave::Stay {
            return Ok(Typed {
                commands: self.set_lyrics(lists).collect(),
                to: Some(TypePlace::Syllable {
                    chord: stop.chord,
                    verse,
                }),
                text: (!shows_written).then(|| last.to_owned()),
                left_over: 0,
            });
        }
        if !shows_written {
            self.put_syllable(&mut lists, &ties, stop.chord, verse, last, None);
        }
        let found = match leave {
            Leave::End => return Ok(ended(self.set_lyrics(lists).collect(), 0)),
            Leave::Next => next(stop),
            Leave::Previous => previous(stop),
            Leave::NextBar => stops.iter().find(|to| to.measure > stop.measure).copied(),
            Leave::PreviousBar => stops
                .iter()
                .rfind(|to| to.measure < stop.measure)
                .and_then(|last| stops.iter().find(|to| to.measure == last.measure))
                .copied(),
            _ => None,
        };
        let verse = match leave {
            Leave::VerseDown if verse <= self.highest_verse(&lists, place.part, place.staff) => {
                verse.saturating_add(1)
            }
            Leave::VerseUp => verse.saturating_sub(1).max(1),
            _ => verse,
        };
        Ok(Typed {
            commands: self.set_lyrics(lists).collect(),
            // Where there is nowhere to go, the field stays.
            to: Some(TypePlace::Syllable {
                chord: found.unwrap_or(stop).chord,
                verse,
            }),
            text: None,
            left_over: 0,
        })
    }

    /// Writes `text` as the syllable of `verse` on `chord`, as it is left with
    /// `after` behind it; `None` where nothing says whether the word goes on.
    fn put_syllable(
        &self,
        lists: &mut LyricLists,
        ties: &Ties,
        chord: Id,
        verse: u8,
        text: &str,
        after: Option<Break>,
    ) {
        let Some(lyrics) = self.lyrics_in(lists, chord) else {
            return;
        };
        let index = lyrics.iter().position(|lyric| lyric.number == verse);
        let had = index.map(|index| lyrics[index].clone());
        let unchanged = had.as_ref().is_some_and(|had| had.text == text);

        if text.is_empty() && !unchanged {
            if let Some(index) = index {
                self.remove_syllable(lists, chord, index);
            }
            if after == Some(Break::Space) {
                self.hold_before(lists, chord, verse);
            }
            return;
        }
        if unchanged && after != Some(Break::Hyphen) {
            return;
        }

        let runs_on = match after {
            Some(after) => after == Break::Hyphen,
            None => had.as_ref().is_some_and(|had| goes_on(had.syllabic)),
        };
        let before = self.syllable_beside(lists, chord, verse, false);
        let next = self.syllable_beside(lists, chord, verse, true);
        let continues = before.is_some_and(|(chord, index)| {
            self.lyrics_in(lists, chord)
                .is_some_and(|lyrics| goes_on(lyrics[index].syllabic))
        });
        let held = !unchanged && !runs_on && self.tied_onwards(chord, ties);

        let Some(lyrics) = self.lyrics_in(lists, chord) else {
            return;
        };
        let index = match index {
            Some(index) => {
                if !unchanged {
                    lyrics[index].text = text.to_owned();
                    lyrics[index].extend = !runs_on && (lyrics[index].extend || held);
                }
                index
            }
            None => {
                let index = lyrics
                    .iter()
                    .position(|lyric| lyric.number > verse)
                    .unwrap_or(lyrics.len());
                lyrics.insert(
                    index,
                    Lyric {
                        number: verse,
                        text: text.to_owned(),
                        syllabic: Syllabic::Single,
                        extend: held,
                        align: LyricAlign::Center,
                    },
                );
                // The line of a held syllable directly before would run into
                // this one, unless it is there for a tie.
                if let Some((held_chord, at)) = before
                    && !self
                        .between(held_chord, chord)
                        .any(|event| matches!(event, Some(Event::Chord(_))))
                    && !self.tied_over(held_chord, chord, ties)
                    && let Some(lyrics) = self.lyrics_in(lists, held_chord)
                {
                    lyrics[at].extend = false;
                }
                index
            }
        };
        if let Some(lyrics) = self.lyrics_in(lists, chord) {
            lyrics[index].syllabic = syllabic(continues, runs_on);
        }
        if let Some((chord, index)) = next
            && let Some(lyrics) = self.lyrics_in(lists, chord)
        {
            lyrics[index].syllabic = syllabic(runs_on, goes_on(lyrics[index].syllabic));
        }
    }

    /// Draws the line of the syllable before `chord` as held up to it.
    fn hold_before(&self, lists: &mut LyricLists, chord: Id, verse: u8) {
        let Some((before, index)) = self.syllable_beside(lists, chord, verse, false) else {
            return;
        };
        if self
            .between(before, chord)
            .any(|event| !matches!(event, Some(Event::Chord(_))))
        {
            return;
        }
        if let Some(lyrics) = self.lyrics_in(lists, before) {
            let lyric = &mut lyrics[index];
            // A blank syllable is there to end a line, not to start one.
            if !goes_on(lyric.syllabic) && !lyric.text.trim().is_empty() {
                lyric.extend = true;
            }
        }
    }

    /// The events between two chords of one voice, `None` for a bar without
    /// that voice.
    fn between(&self, from: Id, to: Id) -> impl Iterator<Item = Option<&Event>> {
        let mut events = Vec::new();
        if let (Some(Located::Chord(from)), Some(Located::Chord(to))) =
            (self.score.locate(from), self.score.locate(to))
        {
            let measures = &self.score.parts[from.part].staves[from.staff].measures;
            let number = measures[from.measure].voices[from.voice].number;
            for (index, measure) in measures
                .iter()
                .enumerate()
                .take(to.measure + 1)
                .skip(from.measure)
            {
                let voice = voice_events(measure, number);
                if voice.is_empty() {
                    events.push(None);
                    continue;
                }
                let start = if index == from.measure {
                    from.event + 1
                } else {
                    0
                };
                let end = if index == to.measure {
                    to.event
                } else {
                    voice.len()
                };
                events.extend(voice[start..end].iter().map(Some));
            }
        }
        events.into_iter()
    }

    fn ties(&self) -> Ties {
        self.curves()
            .filter(|curve| curve.kind == SpannerKind::Tie)
            .map(|tie| (tie.from, tie.to))
            .collect()
    }

    /// Whether every note of `to` is tied to from `from`.
    fn tied_over(&self, from: Id, to: Id, ties: &Ties) -> bool {
        match (self.event_of(from), self.event_of(to)) {
            (Some(Event::Chord(from)), Some(Event::Chord(to))) => tied(from, to, ties),
            _ => false,
        }
    }

    /// Whether `chord` is tied over to the event after it.
    fn tied_onwards(&self, chord: Id, ties: &Ties) -> bool {
        let Some(Located::Chord(at)) = self.score.locate(chord) else {
            return false;
        };
        following(&self.score, at)
            .and_then(|next| self.score.event(next))
            .is_some_and(|next| self.tied_over(chord, next.id(), ties))
    }

    /// Whether typing a verse goes past the chord at `at`: it only sounds on
    /// what is tied to it, and has no syllable of the verse.
    fn passed_over(&self, at: EventAt, verse: u8, ties: &Ties) -> bool {
        let Some(Event::Chord(chord)) = self.score.event(at) else {
            return false;
        };
        chord.lyrics.iter().all(|lyric| lyric.number != verse)
            && preceding(&self.score, at)
                .and_then(|before| self.score.event(before))
                .is_some_and(
                    |before| matches!(before, Event::Chord(before) if tied(before, chord, ties)),
                )
    }

    /// The chords a verse is typed over, in the voice of the one at `at`.
    fn stops(&self, at: EventAt, verse: u8, ties: &Ties) -> Vec<Stop> {
        let measures = &self.score.parts[at.part].staves[at.staff].measures;
        let number = measures[at.measure].voices[at.voice].number;
        let drawn = self.drawn_bars(at.part, at.staff);
        let mut stops = Vec::new();
        for (measure, held) in measures.iter().enumerate() {
            let Some(voice) = held.voices.iter().position(|voice| voice.number == number) else {
                continue;
            };
            if !drawn.contains(&measure) {
                continue;
            }
            for (event, held) in held.voices[voice].events.iter().enumerate() {
                let Event::Chord(chord) = held else {
                    continue;
                };
                let place = EventAt {
                    measure,
                    voice,
                    event,
                    ..at
                };
                if !chord.is_hidden() && !self.passed_over(place, verse, ties) {
                    stops.push(Stop {
                        measure,
                        event,
                        chord: chord.id,
                    });
                }
            }
        }
        stops
    }

    /// The bars of a staff the shown view draws.
    fn drawn_bars(&self, part: usize, staff: usize) -> HashSet<usize> {
        self.layout
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .flat_map(|system| &system.staves)
            .filter(|drawn| (drawn.part, drawn.staff) == (part, staff))
            .flat_map(|drawn| &drawn.measures)
            .map(|measure| measure.index)
            .collect()
    }

    /// The text of the syllable of `verse` on `chord`, empty where it has none.
    fn written_in(&self, lists: &LyricLists, chord: Id, verse: u8) -> String {
        let lyrics = lists.get(&chord).or_else(|| match self.event_of(chord)? {
            Event::Chord(chord) => Some(&chord.lyrics),
            Event::Rest(_) => None,
        });
        lyrics
            .into_iter()
            .flatten()
            .find(|lyric| lyric.number == verse)
            .map_or_else(String::new, |lyric| lyric.text.clone())
    }

    /// The highest verse sung on a staff, zero on one without lyrics.
    fn highest_verse(&self, lists: &LyricLists, part: usize, staff: usize) -> u8 {
        self.score.parts[part].staves[staff]
            .measures
            .iter()
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(lists.get(&chord.id).unwrap_or(&chord.lyrics)),
                Event::Rest(_) => None,
            })
            .flatten()
            .map(|lyric| lyric.number)
            .max()
            .unwrap_or(0)
    }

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

    /// What puts right the hyphens beside the chords that `commands` take out
    /// for good, as Delete does beside a syllable. It goes after them, so that
    /// a neighbour they push is back in by then.
    pub(super) fn mended_hyphens(&self, commands: &[Command]) -> Vec<Command> {
        let mut gone: HashSet<Id> = commands
            .iter()
            .filter_map(|command| match command {
                Command::RemoveEvent { id } => Some(*id),
                _ => None,
            })
            .collect();
        if gone.is_empty() {
            return Vec::new();
        }
        // Insert takes out what it pushes and puts it in again with its id and
        // syllables, past the last bar as part of a new one.
        for command in commands {
            match command {
                Command::InsertEvent { event, .. } => {
                    gone.remove(&event.id());
                }
                Command::InsertMeasure { measures, .. } => {
                    for event in measures
                        .iter()
                        .flatten()
                        .flat_map(|measure| &measure.voices)
                        .flat_map(|voice| &voice.events)
                    {
                        gone.remove(&event.id());
                    }
                }
                _ => {}
            }
        }
        // In one walk, since finding each by its id walks the score every time.
        let sung = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .filter_map(|event| match event {
                Event::Chord(chord) if gone.contains(&chord.id) => Some(chord),
                _ => None,
            });
        let mut lists = LyricLists::new();
        for chord in sung {
            // From the end, so that the places still to go stay good.
            for index in (0..chord.lyrics.len()).rev() {
                self.remove_syllable(&mut lists, chord.id, index);
            }
        }
        lists.retain(|id, _| !gone.contains(id));
        self.set_lyrics(lists).collect()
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

fn tied(from: &Chord, to: &Chord, ties: &Ties) -> bool {
    to.notes.iter().all(|to| {
        from.notes
            .iter()
            .any(|from| ties.contains(&(from.id, to.id)))
    })
}

fn is_hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{ff0d}')
}

/// The full-width space counts, since that is what the Space key gives with a
/// Japanese input method on.
fn is_separator(c: char) -> bool {
    matches!(c, ' ' | '\u{3000}') || is_hyphen(c)
}

/// Whether a Japanese text is cut between `before` and `c`: before each kana
/// or kanji but a small one, and before an opening bracket. Kana of half width
/// are not among them.
fn japanese_break(before: char, c: char) -> bool {
    let opens = |c| "([{（［｛〈《「『【〔〖〘〚｢〝｟".contains(c);
    let sounded = matches!(
        c,
        '\u{3041}'..='\u{3096}'
            | '\u{309d}'..='\u{309f}'
            | '\u{30a1}'..='\u{30fa}'
            | '\u{30fc}'..='\u{30ff}'
            | '\u{3005}'..='\u{3007}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{3ffff}'
    ) && !"ぁぃぅぇぉゃゅょゎァィゥェォャュョヮ".contains(c);
    // The no-break space and the dash are typed to keep a syllable together.
    // Between Latin letters a bracket is part of the word: "belov(e)d".
    let bracket = opens(c) && !(c.is_ascii() && before.is_ascii());
    (sounded || bracket)
        && !opens(before)
        && !is_separator(before)
        && !matches!(before, '\u{a0}' | '\u{2013}')
}

/// The pieces of the field's text that are done with, each with what ends it,
/// and the one the field goes on with.
fn cut<'a>(was: &str, text: &'a str) -> (Vec<(&'a str, Break)>, &'a str) {
    // Separators that were there already stay: an imported syllable may hold
    // some, and editing elsewhere in it must not take it apart.
    let head: usize = was
        .chars()
        .zip(text.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let tail: usize = was[head..]
        .chars()
        .rev()
        .zip(text[head..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    // Nor is what was in the field cut between its characters.
    let whole = if text.starts_with(was) { was.len() } else { 0 };

    let mut pieces = Vec::new();
    let mut start = 0;
    let mut before = None;
    for (at, c) in text.char_indices() {
        if is_separator(c) && at >= head && at < text.len() - tail {
            let after = if is_hyphen(c) {
                Break::Hyphen
            } else {
                Break::Space
            };
            pieces.push((&text[start..at], after));
            start = at + c.len_utf8();
        } else if at > start && at >= whole && before.is_some_and(|b| japanese_break(b, c)) {
            pieces.push((&text[start..at], Break::Space));
            start = at;
        }
        before = Some(c);
    }
    (pieces, &text[start..])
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
