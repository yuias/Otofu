//! Lyrics and chord names typed along the notes, and what writing or taking
//! out a syllable does to those beside it.

use super::curves::{following, places, preceding};
use super::hairpins::Rewritten;
use super::marks::{Sounding, host, plain_mark, set_directions, standing_at};
use super::{BarAt, BarRange, Session, highest};
use otofu_drawlist::TextAlign;
use otofu_engrave::layout::{Attached, MarkKind, MarkRole, Source};
use otofu_engrave::metrics::Metrics;
use otofu_engrave::place;
use otofu_engrave::{bounds, chord_name_line, verse_line};
use otofu_model::{
    Beats, Chord, Command, Direction, DirectionKind, Event, EventAt, Harmony, Id, Located, Lyric,
    LyricAlign, Measure, SpannerKind, Syllabic, TimeSignature,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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
    /// Set where the text went past the last place: how many pieces with text
    /// had none left. The field then stays at the last place, holding what is
    /// written there with the cursor at its end, so that what is typed next
    /// neither replaces it nor goes astray.
    pub left_over: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypeRefusal {
    NotAChordName,
}

/// What ends typing.
fn ended(commands: Vec<Command>) -> Typed {
    Typed {
        commands,
        to: None,
        text: None,
        left_over: None,
    }
}

/// A text to paste into a lyrics field: each run of spaces, line ends, hyphens
/// and underscores becomes one hyphen where it starts with one, else one space.
///
/// `replaces_all` says that the field is empty or all of its text selected.
/// Separators in front are then dropped, since they would skip a note and take
/// its syllable off.
pub fn lyric_paste(text: &str, replaces_all: bool) -> String {
    let mut pasted = String::new();
    let mut run = None;
    for c in text.chars() {
        let hyphen = is_hyphen(c);
        // The no-break spaces belong to a syllable.
        let space = c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}');
        if hyphen || space || c == '_' {
            run.get_or_insert(if hyphen { '-' } else { ' ' });
        } else {
            let before = run.take();
            if !(replaces_all && pasted.is_empty()) {
                pasted.extend(before);
            }
            pasted.push(c);
        }
    }
    if !(replaces_all && pasted.is_empty()) {
        pasted.extend(run);
    }
    pasted
}

/// A text to paste into a chord name field: each run of spaces and line ends
/// becomes one space. Hyphens stay, being part of a name. Where it replaces
/// all, as in [`lyric_paste`], the space in front is dropped.
pub fn chord_name_paste(text: &str, replaces_all: bool) -> String {
    let mut pasted = String::new();
    for c in text.chars() {
        if !c.is_whitespace() {
            pasted.push(c);
        } else if !(pasted.ends_with(' ') || replaces_all && pasted.is_empty()) {
            pasted.push(' ');
        }
    }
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

/// A place for a chord name on a staff: a bar and a moment in it.
type Moment = (usize, Beats);

/// The notes a tie leads from and to.
type Ties = HashSet<(Id, Id)>;

/// The lyric lists a batch changes, by chord, as it will leave them. A chord
/// not in here keeps the score's.
pub(super) type LyricLists = BTreeMap<Id, Vec<Lyric>>;

impl Session {
    /// Where typing starts with `held` selected, or `None` where nothing held
    /// takes the line: lyrics want a chord, chord names a chord or a rest.
    pub fn type_start(&self, held: &[Source], line: TypeLine) -> Option<TypePlace> {
        let places = places(&self.score);
        if line == TypeLine::ChordNames {
            return self.chord_start(held, &places);
        }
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
        if role == MarkRole::ChordSymbol {
            let (at, moment) = self.named(source)?;
            let bar = BarAt {
                part: at.part,
                staff: at.staff,
                measure: at.measure,
            };
            return Some(self.chord_place(bar, moment));
        }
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
        let (chord, verse) = match *at {
            TypePlace::Syllable { chord, verse } => (chord, verse),
            TypePlace::ChordName { measure, onset } => return self.chord_spot(measure, onset),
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
    /// is the field's text at the last call, or as the session set it. For
    /// [`Leave::Join`] it is instead the text the field was given at this place,
    /// however it has been edited since: that tells whether what is written
    /// here was opened, and so goes along. A field that came here with the rest
    /// of a text that was cut has opened nothing, and `was` is then empty.
    ///
    /// Typing has ended where `at` names nothing any more.
    pub fn typed(
        &self,
        at: &TypePlace,
        was: &str,
        text: &str,
        leave: Leave,
    ) -> Result<Typed, TypeRefusal> {
        let (chord, verse) = match *at {
            TypePlace::Syllable { chord, verse } => (chord, verse),
            TypePlace::ChordName { measure, onset } => {
                return self.typed_name(measure, onset, was, text, leave);
            }
        };
        let Some(Located::Chord(place)) = self.score.locate(chord) else {
            return Ok(ended(Vec::new()));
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
                    left_over: None,
                });
            };
            // By its beginning, since a field that has taken a text along once
            // holds more than what is written on the note it is at.
            let opened = match self.score.event(place) {
                Some(Event::Chord(held)) => held.lyrics.iter().position(|lyric| {
                    lyric.number == verse
                        && (was == lyric.text
                            || !lyric.text.is_empty() && was.starts_with(&lyric.text))
                }),
                _ => None,
            };
            if let Some(index) = opened {
                self.remove_syllable(&mut lists, chord, index);
            } else if let Some(lyrics) = self.lyrics_in(&mut lists, before.chord)
                && let Some(index) = lyrics
                    .iter()
                    .position(|lyric| lyric.number == verse && goes_on(lyric.syllabic))
            {
                // With nothing taken off here, a hyphen on the note gone back
                // to would be left leading nowhere.
                self.end_word(&mut lists, Some((before.chord, index)), before.chord, verse);
            }
            let joined = self.written_in(&lists, before.chord, verse) + text;
            return Ok(Typed {
                commands: self.set_lyrics(lists).collect(),
                to: Some(TypePlace::Syllable {
                    chord: before.chord,
                    verse,
                }),
                text: Some(joined),
                left_over: None,
            });
        }

        let text = after_selected(TypeLine::Lyrics, was, text);
        let (pieces, last) = cut(TypeLine::Lyrics, was, &text);

        let ran_out = |lists: LyricLists, last: Stop, left_over: usize| Typed {
            commands: self.set_lyrics(lists).collect(),
            to: (leave != Leave::End).then_some(TypePlace::Syllable {
                chord: last.chord,
                verse,
            }),
            text: None,
            left_over: Some(left_over),
        };
        let mut reached = here;
        let mut at_stop = Some(here);
        for (nth, &(piece, after)) in pieces.iter().enumerate() {
            let Some(stop) = at_stop else {
                let unused = pieces[nth..].iter().map(|&(piece, _)| piece).chain([last]);
                let left_over = unused.filter(|piece| !piece.is_empty()).count();
                return Ok(ran_out(lists, reached, left_over));
            };
            // An empty piece further on is a Space typed over what is there.
            let piece = if nth > 0 && piece.is_empty() {
                Cow::Owned(self.written_in(&lists, stop.chord, verse))
            } else {
                Cow::Borrowed(piece)
            };
            self.put_syllable(&mut lists, &ties, stop.chord, verse, &piece, Some(after));
            reached = stop;
            at_stop = next(stop);
        }
        let Some(stop) = at_stop else {
            let left_over = usize::from(!last.is_empty());
            return Ok(ran_out(lists, reached, left_over));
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
                left_over: None,
            });
        }
        if !shows_written {
            self.put_syllable(&mut lists, &ties, stop.chord, verse, last, None);
        }
        let found = match leave {
            Leave::End => return Ok(ended(self.set_lyrics(lists).collect())),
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
            left_over: None,
        })
    }

    /// The earliest held chord or rest, the top staff's where several start
    /// together; else the earliest held chord name.
    fn chord_start(&self, held: &[Source], places: &HashMap<Id, EventAt>) -> Option<TypePlace> {
        let mut names: Vec<(EventAt, Beats)> = Vec::new();
        let mut ids = Vec::new();
        for &source in held {
            match self.named(source) {
                Some(name) => names.push(name),
                None => ids.push(source.id),
            }
        }
        let holds = self.held(&ids);
        let mut events: Vec<EventAt> = holds
            .chords
            .iter()
            .chain(&holds.rests)
            .filter_map(|id| places.get(id).copied())
            .collect();
        let mut drawn = HashMap::new();
        events.retain(|at| {
            drawn
                .entry((at.part, at.staff))
                .or_insert_with(|| self.drawn_bars(at.part, at.staff))
                .contains(&at.measure)
        });
        // Onsets are worked out in the first held bar alone.
        let first = events.iter().map(|at| at.measure).min();
        let earliest = events
            .into_iter()
            .filter(|at| Some(at.measure) == first)
            .filter_map(|at| Some((at, self.onset_of(at)?)))
            .min_by_key(|&(at, onset)| (onset, at.part, at.staff));
        let (at, moment) = earliest.or_else(|| {
            names
                .into_iter()
                .min_by_key(|&(at, moment)| (at.measure, moment, at.part, at.staff))
        })?;
        let bar = BarAt {
            part: at.part,
            staff: at.staff,
            measure: at.measure,
        };
        Some(self.chord_place(bar, moment))
    }

    /// The event holding the chord name `source` names, and the moment the
    /// name stands at.
    fn named(&self, source: Source) -> Option<(EventAt, Beats)> {
        let (Attached::Direction, index) = source.attachment()? else {
            return None;
        };
        let (Located::Chord(at) | Located::Rest(at)) = self.score.locate(source.id)? else {
            return None;
        };
        let direction = self.score.event(at)?.directions().get(index)?;
        matches!(direction.kind, DirectionKind::Harmony(_))
            .then_some((at, self.onset_of(at)? + direction.offset))
    }

    fn chord_place(&self, bar: BarAt, onset: Beats) -> TypePlace {
        TypePlace::ChordName {
            measure: self.score.parts[bar.part].staves[bar.staff].measures[bar.measure].id,
            onset,
        }
    }

    fn chord_spot(&self, measure: Id, onset: Beats) -> Option<TypeSpot> {
        let Some(Located::Measure {
            part,
            staff,
            measure,
        }) = self.score.locate(measure)
        else {
            return None;
        };
        let mut drawn = self
            .covered(&BarRange::one(BarAt {
                part,
                staff,
                measure,
            }))
            .into_iter();
        let (Some(found), None) = (drawn.next(), drawn.next()) else {
            return None;
        };
        // A later bar of a gathered rest has no place of its own.
        if found.measure.index != measure {
            return None;
        }
        let (events, _) = self.sounding(part, staff, measure)?;
        let owner = match host(&events, onset)?.event {
            Event::Chord(chord) => highest(chord).id,
            Event::Rest(rest) => rest.id,
        };
        let there = name_at(&events, onset);
        let source =
            there.map(|(event, index, _)| Source::attached(event.id(), Attached::Direction, index));
        // The first text of a name is its root's, at the name's left edge.
        let root = found.staff.marks.iter().find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::ChordSymbol && mark.source == source => {
                Some(text)
            }
            _ => None,
        });
        let (x, baseline, size, family, ink) = match root {
            Some(text) => (
                text.position.x,
                text.position.y,
                text.size,
                text.family.clone(),
                source,
            ),
            None => {
                let metrics = Metrics::new(&self.font, self.text.as_ref());
                // A gathered rest stretches its columns over all its bars.
                let length = found.measure.length * Beats::from_integer(found.span.len() as i64);
                let x = place::x_at(found.measure, onset, length);
                let on_top = self.layout.pages[found.page]
                    .systems
                    .iter()
                    .filter_map(|system| system.staves.first())
                    .any(|top| std::ptr::eq(top, found.staff));
                let own = (!on_top).then_some(x);
                let line = chord_name_line(found.staff, own, &metrics);
                (x, line.baseline, line.size, line.family, None)
            }
        };
        Some(TypeSpot {
            page: found.page,
            x,
            baseline,
            size,
            align: TextAlign::Start,
            family,
            text: there.map_or_else(String::new, |(_, _, name)| name.typed()),
            ink,
            owner,
        })
    }

    /// [`Session::typed`] for the chord name at `onset` of the bar `measure`.
    fn typed_name(
        &self,
        measure: Id,
        onset: Beats,
        was: &str,
        text: &str,
        leave: Leave,
    ) -> Result<Typed, TypeRefusal> {
        let Some(Located::Measure {
            part,
            staff,
            measure: bar,
        }) = self.score.locate(measure)
        else {
            return Ok(ended(Vec::new()));
        };
        let bar_at = |measure| BarAt {
            part,
            staff,
            measure,
        };
        // A chord name has no verse, and none is taken back to the place before.
        if matches!(leave, Leave::Join | Leave::VerseDown | Leave::VerseUp) {
            return Ok(Typed {
                commands: Vec::new(),
                to: Some(TypePlace::ChordName { measure, onset }),
                text: Some(text.to_owned()),
                left_over: None,
            });
        }

        let text = after_selected(TypeLine::ChordNames, was, text);
        let written = self
            .sounding(part, staff, bar)
            .and_then(|(events, _)| name_at(&events, onset).map(|(_, _, name)| name.typed()));
        // Only a name already written may hold spaces that stay, as an imported
        // "C(add 9)" does. Any other in the field stands behind a refused piece
        // and still has to cut once that is put right.
        let kept = match written {
            Some(name) if name.contains(is_space) => was,
            _ => "",
        };
        let (pieces, last) = cut(TypeLine::ChordNames, kept, &text);

        let stops = self.chord_stops(part, staff);
        let next = |from: Moment| stops.iter().copied().find(|&stop| stop > from);
        let mut rewritten = Rewritten::new();
        // What went before a refused piece is applied, and the field stays at
        // that piece with the text from it on.
        let refused = |rewritten: Rewritten, (measure, onset): Moment, piece: &str| Typed {
            commands: set_directions(rewritten).collect(),
            to: Some(self.chord_place(bar_at(measure), onset)),
            text: Some(text[piece.as_ptr().addr() - text.as_ptr().addr()..].to_owned()),
            left_over: None,
        };

        let ran_out = |rewritten: Rewritten, last: Moment, left_over: usize| Typed {
            commands: set_directions(rewritten).collect(),
            to: (leave != Leave::End).then(|| self.chord_place(bar_at(last.0), last.1)),
            text: None,
            left_over: Some(left_over),
        };
        let mut reached = (bar, onset);
        let mut at_stop = Some(reached);
        for (nth, &(piece, _)) in pieces.iter().enumerate() {
            let Some((measure, moment)) = at_stop else {
                let unused = pieces[nth..].iter().map(|&(piece, _)| piece).chain([last]);
                let left_over = unused.filter(|piece| !piece.is_empty()).count();
                return Ok(ran_out(rewritten, reached, left_over));
            };
            // An empty piece further on is a Space typed over what is there.
            if (nth == 0 || !piece.is_empty())
                && let Err(refusal) = self.put_name(&mut rewritten, bar_at(measure), moment, piece)
            {
                return if nth == 0 {
                    Err(refusal)
                } else {
                    Ok(refused(rewritten, (measure, moment), piece))
                };
            }
            reached = (measure, moment);
            at_stop = next(reached);
        }
        let Some(stop) = at_stop else {
            let left_over = usize::from(!last.is_empty());
            return Ok(ran_out(rewritten, reached, left_over));
        };

        // After a cut that ends the text the field shows what is written.
        let shows_written = !pieces.is_empty() && last.is_empty();
        if leave == Leave::Stay {
            return Ok(Typed {
                commands: set_directions(rewritten).collect(),
                to: Some(self.chord_place(bar_at(stop.0), stop.1)),
                text: (!shows_written).then(|| last.to_owned()),
                left_over: None,
            });
        }
        if !shows_written
            && let Err(refusal) = self.put_name(&mut rewritten, bar_at(stop.0), stop.1, last)
        {
            return if pieces.is_empty() {
                Err(refusal)
            } else {
                Ok(refused(rewritten, stop, last))
            };
        }
        let found = match leave {
            Leave::End => return Ok(ended(set_directions(rewritten).collect())),
            Leave::Next => next(stop),
            Leave::Previous => stops.iter().copied().rfind(|&to| to < stop),
            Leave::NextBar => stops.iter().copied().find(|to| to.0 > stop.0),
            Leave::PreviousBar => stops
                .iter()
                .rfind(|to| to.0 < stop.0)
                .and_then(|last| stops.iter().copied().find(|to| to.0 == last.0)),
            _ => None,
        };
        // Where there is nowhere to go, the field stays.
        let (measure, onset) = found.unwrap_or(stop);
        Ok(Typed {
            commands: set_directions(rewritten).collect(),
            to: Some(self.chord_place(bar_at(measure), onset)),
            text: None,
            left_over: None,
        })
    }

    /// Writes `text` as the chord name at `moment` of a bar. A blank one takes
    /// the name there off.
    fn put_name(
        &self,
        rewritten: &mut Rewritten,
        bar: BarAt,
        moment: Beats,
        text: &str,
    ) -> Result<(), TypeRefusal> {
        let Some((events, _)) = self.sounding(bar.part, bar.staff, bar.measure) else {
            return Ok(());
        };
        let there = name_at(&events, moment);
        if text.trim().is_empty() {
            if let Some((event, index, _)) = there {
                self.slots(rewritten, event.id())[index] = None;
            }
            return Ok(());
        }
        // Told by the text, since an imported name may hold more than it says.
        if there.is_some_and(|(_, _, name)| name.typed() == text) {
            return Ok(());
        }
        let harmony = Harmony::parse(text).ok_or(TypeRefusal::NotAChordName)?;
        match there {
            Some((event, index, name)) => {
                if *name != harmony
                    && let Some(direction) = &mut self.slots(rewritten, event.id())[index]
                {
                    direction.kind = DirectionKind::Harmony(harmony);
                }
            }
            None => {
                if let Some(found) = host(&events, moment) {
                    let offset = moment - found.onset;
                    // Last in the list, so that no words are parted from the
                    // metronome mark or the line that follows them.
                    self.slots(rewritten, found.event.id())
                        .push(Some(Direction {
                            offset,
                            ..plain_mark(DirectionKind::Harmony(harmony))
                        }));
                }
            }
        }
        Ok(())
    }

    /// Where chord names are typed on a staff: where an event of any voice
    /// starts, each beat of the metre, and where a name stands.
    fn chord_stops(&self, part: usize, staff: usize) -> Vec<Moment> {
        let drawn = self.drawn_bars(part, staff);
        let mut time = TimeSignature::new(4, 4);
        let mut stops = Vec::new();
        let measures = &self.score.parts[part].staves[staff].measures;
        for (bar, measure) in measures.iter().enumerate() {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            // A bar without an event has nothing to hang a name on.
            if !drawn.contains(&bar) || measure.voices.iter().all(|voice| voice.events.is_empty()) {
                continue;
            }
            let mut moments = BTreeSet::new();
            for voice in &measure.voices {
                let mut onset = Beats::default();
                for event in &voice.events {
                    moments.insert(onset);
                    moments.extend(
                        event
                            .directions()
                            .iter()
                            .filter(|held| matches!(held.kind, DirectionKind::Harmony(_)))
                            .map(|held| onset + held.offset),
                    );
                    onset += event.whole_notes(&time);
                }
            }
            if time != TimeSignature::Free {
                let length = measure.length(&time);
                let beat = time.beat_length();
                moments.extend(
                    std::iter::successors(Some(Beats::default()), |&at| Some(at + beat))
                        .take_while(|&at| at < length),
                );
            }
            stops.extend(moments.into_iter().map(|moment| (bar, moment)));
        }
        stops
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
                    lyrics[index].extend |= held;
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
            // A hyphen follows now, in place of the line.
            lyrics[index].extend &= !runs_on;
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
        if !joined {
            self.end_word(lists, before, chord, verse);
        }
    }

    /// Ends the word at `last`, a syllable given as its chord and its place in
    /// that chord's list, and has the next syllable after `from` start one.
    fn end_word(&self, lists: &mut LyricLists, last: Option<(Id, usize)>, from: Id, verse: u8) {
        if let Some((chord, index)) = last
            && let Some(lyrics) = self.lyrics_in(lists, chord)
        {
            let continues = matches!(lyrics[index].syllabic, Syllabic::Middle | Syllabic::End);
            lyrics[index].syllabic = syllabic(continues, false);
        }
        if let Some((chord, index)) = self.syllable_beside(lists, from, verse, true)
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

/// The first chord name standing at `moment` in any voice, with its event and
/// its place in that event's list.
fn name_at<'a>(events: &[Sounding<'a>], moment: Beats) -> Option<(&'a Event, usize, &'a Harmony)> {
    standing_at(events, moment).find_map(|(event, index)| match &event.directions()[index].kind {
        DirectionKind::Harmony(harmony) => Some((event, index, harmony)),
        _ => None,
    })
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
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\u{3000}')
}

fn is_separator(c: char) -> bool {
    is_space(c) || is_hyphen(c)
}

/// Whether `c` cuts a text of `line`: a hyphen is part of a chord name.
fn cuts(line: TypeLine, c: char) -> bool {
    match line {
        TypeLine::Lyrics => is_separator(c),
        TypeLine::ChordNames => is_space(c),
    }
}

/// The field's text, with separators typed over the selected `was` put after
/// it. Several can come at once where a front end is slow.
fn after_selected<'a>(line: TypeLine, was: &str, text: &'a str) -> Cow<'a, str> {
    if !was.is_empty() && !text.is_empty() && text.chars().all(|c| cuts(line, c)) {
        format!("{was}{text}").into()
    } else {
        text.into()
    }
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
fn cut<'a>(line: TypeLine, was: &str, text: &'a str) -> (Vec<(&'a str, Break)>, &'a str) {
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
    // Japanese is cut only inside what was inserted and at its edges, so that
    // deleting in a joined syllable leaves it joined.
    let end = text.len() - tail;
    let inserted = head < end;

    let mut pieces = Vec::new();
    let mut start = 0;
    let mut before = None;
    for (at, c) in text.char_indices() {
        if cuts(line, c) && at >= head && at < end {
            let after = if is_hyphen(c) {
                Break::Hyphen
            } else {
                Break::Space
            };
            pieces.push((&text[start..at], after));
            start = at + c.len_utf8();
        } else if line == TypeLine::Lyrics
            && at > start
            && inserted
            && (head..=end).contains(&at)
            && before.is_some_and(|b| japanese_break(b, c))
        {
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
