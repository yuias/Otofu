//! Marks entered from a menu or a dialog: staff text, dynamics typed out,
//! tempo marks, rehearsal marks and repeat signs.
//!
//! A part view shows the marks of the whole score, so from there they are put
//! on the top staff of the score, and staff text for one player stays on the
//! part's own.

use crate::brackets::bare_line;
use crate::hairpins::Rewritten;
use crate::{BarAt, BarRange, Session, View, filled_value, is_dynamic};
use otofu_engrave::layout::{Attached, Source};
use otofu_model::score::{host_rank, is_tempo_words};
use otofu_model::{
    Beats, Command, Direction, DirectionAlign, DirectionKind, Enclosure, Event, Id, Located,
    Measure, NoteValue, Placement, TimeSignature,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashSet;

/// Finale's categories for text on a staff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextKind {
    Expressive,
    Technique,
    TempoAlteration,
    Dynamic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffText {
    pub text: String,
    pub kind: TextKind,
}

/// Without `text` there are no words, and without `per_minute` no metronome
/// mark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TempoText {
    pub text: String,
    pub beat: NoteValue,
    pub dots: u8,
    pub per_minute: String,
    pub parentheses: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RehearsalStyle {
    Letter,
    Number,
    Measure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepeatSign {
    Segno,
    Coda,
    ToCoda,
    Fine,
    DcAlFine,
    DcAlCoda,
    DsAlFine,
    DsAlCoda,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkChange {
    Text(StaffText),
    Tempo(TempoText),
    Rehearsal(RehearsalStyle),
    Repeat(RepeatSign),
}

/// What the dialogs open with and the menu ticks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceMarks {
    pub text: StaffText,
    pub tempo: TempoText,
    pub rehearsal: Option<RehearsalStyle>,
    pub repeats: Vec<RepeatSign>,
    /// The one thing held is a metronome mark, which a double-click opens in
    /// the dialog.
    pub metronome: bool,
    /// The same for a dynamic, which opens in the Text dialog.
    pub dynamic: bool,
}

impl RepeatSign {
    const ALL: [Self; 8] = [
        Self::Segno,
        Self::Coda,
        Self::ToCoda,
        Self::Fine,
        Self::DcAlFine,
        Self::DcAlCoda,
        Self::DsAlFine,
        Self::DsAlCoda,
    ];

    /// Finale's words for the sign, or `None` where it is drawn as a symbol.
    fn words(self) -> Option<&'static str> {
        match self {
            Self::Segno | Self::Coda => None,
            Self::ToCoda => Some("To Coda"),
            Self::Fine => Some("Fine"),
            Self::DcAlFine => Some("D.C. al Fine"),
            Self::DcAlCoda => Some("D.C. al Coda"),
            Self::DsAlFine => Some("D.S. al Fine"),
            Self::DsAlCoda => Some("D.S. al Coda"),
        }
    }

    fn is(self, kind: &DirectionKind) -> bool {
        match kind {
            DirectionKind::Segno => self == Self::Segno,
            DirectionKind::Coda => self == Self::Coda,
            DirectionKind::Words {
                text, bold: true, ..
            } => self
                .words()
                .is_some_and(|words| text.trim().eq_ignore_ascii_case(words)),
            _ => false,
        }
    }
}

fn is_rehearsal(directions: &[Direction], index: usize) -> bool {
    matches!(directions[index].kind, DirectionKind::Rehearsal { .. })
}

fn is_repeat_sign(directions: &[Direction], index: usize) -> bool {
    RepeatSign::ALL
        .iter()
        .any(|sign| sign.is(&directions[index].kind))
}

fn is_metronome(directions: &[Direction], index: usize) -> bool {
    matches!(directions[index].kind, DirectionKind::Metronome { .. })
}

/// Tempo words other than "Fine" and the like, which are as bold.
fn is_tempo(directions: &[Direction], index: usize) -> bool {
    is_tempo_words(directions, index) && !is_repeat_sign(directions, index)
}

/// The marks that are their own place for a tempo mark.
fn is_tempo_mark(directions: &[Direction], index: usize) -> bool {
    is_metronome(directions, index) || is_tempo(directions, index)
}

/// And for staff text. Tempo words are among them, though they are not
/// rewritten: the text is added where they stand.
fn is_text_mark(directions: &[Direction], index: usize) -> bool {
    is_metronome(directions, index)
        || matches!(directions[index].kind, DirectionKind::Words { .. })
            && !is_repeat_sign(directions, index)
}

/// The words or dynamic at `directions[index]` that a change of staff text
/// rewrites.
fn staff_words(directions: &[Direction], index: usize) -> Option<StaffText> {
    let direction = &directions[index];
    let (text, italic, bold) = match &direction.kind {
        DirectionKind::Words {
            text, italic, bold, ..
        } => (text, italic, bold),
        DirectionKind::Dynamic(text) => {
            return Some(StaffText {
                text: text.clone(),
                kind: TextKind::Dynamic,
            });
        }
        _ => return None,
    };
    if is_tempo_words(directions, index) || is_repeat_sign(directions, index) {
        return None;
    }
    let kind = if *italic && !bold && direction.placement == Some(Placement::Above) {
        TextKind::TempoAlteration
    } else if *italic {
        TextKind::Expressive
    } else {
        TextKind::Technique
    };
    Some(StaffText {
        text: text.clone(),
        kind,
    })
}

/// How `kind` is set, on a staff with lyrics or without: italic, and its side.
fn style_for(kind: TextKind, sung: bool) -> (bool, Option<Placement>) {
    match kind {
        // Under a sung staff are the lyrics.
        TextKind::Expressive => (true, (!sung).then_some(Placement::Below)),
        // A dynamic's side is the engraver's, as for one chosen from the menu.
        TextKind::Technique | TextKind::Dynamic => (false, None),
        TextKind::TempoAlteration => (true, Some(Placement::Above)),
    }
}

pub(super) fn plain_mark(kind: DirectionKind) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }
}

/// Stands alone each metronome mark of `left` whose words are among the `gone`
/// places of `had`: the engraver would otherwise set it after whatever words
/// are left, "dolce" as well.
pub(super) fn left_alone(
    had: &[Direction],
    gone: impl IntoIterator<Item = usize>,
    left: &mut [Direction],
) {
    let offsets: Vec<Beats> = gone
        .into_iter()
        .filter(|&index| index < had.len() && is_tempo(had, index))
        .map(|index| had[index].offset)
        .collect();
    for at in 0..left.len() {
        // Other bold words right before it are its words now.
        let keeps_words = at.checked_sub(1).is_some_and(|before| {
            left[before].offset == left[at].offset
                && matches!(
                    left[before].kind,
                    DirectionKind::Words {
                        bold: true,
                        italic: false,
                        ..
                    }
                )
                && !is_repeat_sign(left, before)
        });
        if is_metronome(left, at)
            && left[at].align.is_none()
            && offsets.contains(&left[at].offset)
            && !keeps_words
        {
            left[at].align = Some(DirectionAlign::Left);
        }
    }
}

/// The style a rehearsal mark reads as, in a bar printed as `number`.
fn style_of(text: &str, number: u32, enclosure: Enclosure) -> Option<RehearsalStyle> {
    let first = text.chars().next()?;
    if first.is_ascii_alphabetic() && text.chars().all(|c| c == first) {
        Some(RehearsalStyle::Letter)
    } else if text.bytes().all(|byte| byte.is_ascii_digit()) {
        // A circle is what sets a rehearsal number apart from a measure
        // number that happens to be the same.
        let measure = enclosure != Enclosure::Circle && number != 1 && text.parse() == Ok(number);
        Some(if measure {
            RehearsalStyle::Measure
        } else {
            RehearsalStyle::Number
        })
    } else {
        None
    }
}

/// The text after `text` in a run of `style`. Measure numbers follow their
/// bars instead.
fn successor(text: &str, style: RehearsalStyle) -> Option<String> {
    match style {
        // Past Z the letter doubles, as the importer assumes of Finale.
        RehearsalStyle::Letter => Some(match text.chars().next()? {
            'Z' => "A".repeat(text.len() + 1),
            'z' => "a".repeat(text.len() + 1),
            letter => char::from(letter as u8 + 1).to_string().repeat(text.len()),
        }),
        RehearsalStyle::Number => Some(text.parse::<u32>().ok()?.checked_add(1)?.to_string()),
        RehearsalStyle::Measure => None,
    }
}

/// One rehearsal mark of the score: the same text on any staves of one bar.
struct Rehearsal {
    bar: usize,
    at: Beats,
    style: Option<RehearsalStyle>,
    enclosure: Enclosure,
    text: String,
    was: String,
    /// Its enclosure is to be written along with its text.
    replaced: bool,
    gone: bool,
    /// The directions holding it: an event and a place in its list.
    on: Vec<(Id, usize)>,
}

/// Takes `marks[at]` out of its run: each mark that follows in order takes the
/// text of the one before it.
fn taken_off(marks: &mut [Rehearsal], at: usize) {
    marks[at].gone = true;
    let Some(style) = marks[at].style else {
        return;
    };
    let mut free = marks[at].text.clone();
    let mut expected = successor(&free, style);
    for mark in marks[at + 1..]
        .iter_mut()
        .filter(|mark| !mark.gone && mark.style == Some(style))
    {
        if expected.as_ref() != Some(&mark.text) {
            break;
        }
        expected = successor(&mark.text, style);
        free = std::mem::replace(&mut mark.text, free);
    }
}

/// Makes room for `text`, just put at `position`: the mark that had it takes
/// the next one, and so on while they follow in order.
fn moved_on(marks: &mut [Rehearsal], position: (usize, Beats), style: RehearsalStyle, text: &str) {
    let mut taken = text.to_owned();
    for mark in marks.iter_mut().filter(|mark| {
        !mark.gone
            && mark.style == Some(style)
            && (mark.bar, mark.at) > position
            // Another staff's copy of the mark just put.
            && !(mark.bar == position.0 && mark.text == text)
    }) {
        if mark.text != taken {
            break;
        }
        let Some(next) = successor(&taken, style) else {
            break;
        };
        mark.text.clone_from(&next);
        taken = next;
    }
}

/// One `SetDirections` for each event rewritten.
pub(super) fn set_directions(rewritten: Rewritten) -> impl Iterator<Item = Command> {
    rewritten
        .into_iter()
        .map(|(event, directions)| Command::SetDirections {
            event,
            directions: directions.into_iter().flatten().collect(),
        })
}

/// An event of a bar and where it sounds.
#[derive(Clone, Copy)]
pub(super) struct Sounding<'a> {
    pub(super) voice: u8,
    pub(super) onset: Beats,
    end: Beats,
    pub(super) event: &'a Event,
}

/// Where a mark over the staff goes.
#[derive(Clone, Copy)]
struct MarkPlace {
    part: usize,
    staff: usize,
    measure: usize,
    /// When the earliest held event starts, or where the mark held alone
    /// stands.
    moment: Beats,
    /// The moment of a mark held alone, which is its own place.
    alone: Option<Beats>,
    /// The mark held alone is one of its event's own, not one a part view
    /// repeats there.
    written: bool,
}

/// The direction that is all that is held, in its event's list as the view
/// shows it, and where it stands.
struct Alone<'a> {
    directions: Cow<'a, [Direction]>,
    index: usize,
    place: MarkPlace,
}

/// One bar, as a change to the marks of the whole score sees it.
struct ScoreBar<'a> {
    /// The staff new marks go on, as (part, staff): that of the place, or in a
    /// part view the topmost of the score with an event in the bar.
    staff: (usize, usize),
    measure: &'a Measure,
    time: TimeSignature,
    /// Where marks already there are looked for. In a part view those of the
    /// shown part come first, being drawn in place of the top staff's.
    events: Vec<Sounding<'a>>,
    /// How many of `events` are the shown part's, ahead of the top staff's.
    own: usize,
}

impl<'a> ScoreBar<'a> {
    /// The shown part's events, apart from any on the top staff.
    fn own(&self) -> &[Sounding<'a>] {
        &self.events[..self.own]
    }

    /// The events of the staff new marks go on.
    fn top(&self) -> &[Sounding<'a>] {
        &self.events[self.own..]
    }
}

/// The first of the events that starts at `moment`, else the one sounding
/// there, else the last to start before; lowest voice first.
pub(super) fn host<'a, 'b>(events: &'a [Sounding<'b>], moment: Beats) -> Option<&'a Sounding<'b>> {
    events
        .iter()
        .min_by_key(|sounding| host_rank(sounding.onset, sounding.end, sounding.voice, moment))
}

/// Every direction standing at `moment`, in any voice, with its event and its
/// place there.
pub(super) fn standing_at<'s, 'a>(
    events: &'s [Sounding<'a>],
    moment: Beats,
) -> impl Iterator<Item = (&'a Event, usize)> + use<'s, 'a> {
    events.iter().flat_map(move |sounding| {
        sounding
            .event
            .directions()
            .iter()
            .enumerate()
            .filter(move |(_, direction)| sounding.onset + direction.offset == moment)
            .map(|(index, _)| (sounding.event, index))
    })
}

/// The tempo mark standing at a moment: the first metronome mark and its own
/// words, else the first tempo words. All are places in one event's list.
struct Tempo<'a> {
    event: &'a Event,
    words: Option<usize>,
    metronome: Option<usize>,
}

fn tempo_at<'a>(events: &[Sounding<'a>], moment: Beats) -> Option<Tempo<'a>> {
    if let Some((event, metronome)) =
        standing_at(events, moment).find(|(event, index)| is_metronome(event.directions(), *index))
    {
        let directions = event.directions();
        let own = |index: usize| {
            is_tempo(directions, index) && directions[index].offset == directions[metronome].offset
        };
        // The engraver sets a metronome mark beside words that are not right
        // before it too, so those are looked for after.
        let words = metronome
            .checked_sub(1)
            .filter(|&before| own(before))
            .or_else(|| (0..directions.len()).find(|&index| own(index)));
        return Some(Tempo {
            event,
            words,
            metronome: Some(metronome),
        });
    }
    standing_at(events, moment)
        .find(|(event, index)| is_tempo(event.directions(), *index))
        .map(|(event, index)| Tempo {
            event,
            words: Some(index),
            metronome: None,
        })
}

impl Session {
    /// What the menu ticks and the dialogs open with for `held`. `None` where
    /// no chord, rest or mark of one is held.
    pub fn place_marks(&self, held: &[Source]) -> Option<PlaceMarks> {
        // Each tick is read where `mark_set` would look.
        let alone = self.held_alone(held);
        let place = self.mark_place(held, alone.as_ref(), is_rehearsal)?;
        let bar = self.over_the_score(&place)?;
        let moment = place.alone.unwrap_or_default();
        let rehearsal = standing_at(&bar.events, moment).find_map(|(event, index)| {
            match &event.directions()[index].kind {
                DirectionKind::Rehearsal { text, enclosure } => {
                    style_of(text, bar.measure.number, *enclosure)
                }
                _ => None,
            }
        });
        let place = self.mark_place(held, alone.as_ref(), is_repeat_sign)?;
        let bar = self.over_the_score(&place)?;
        let repeats = RepeatSign::ALL
            .into_iter()
            .filter(|sign| {
                bar.events
                    .iter()
                    .flat_map(|sounding| sounding.event.directions())
                    .any(|direction| sign.is(&direction.kind))
            })
            .collect();

        let text = alone
            .as_ref()
            .and_then(|alone| self.held_words(held, alone))
            .map_or(
                StaffText {
                    text: String::new(),
                    kind: TextKind::Expressive,
                },
                |(_, _, words, _)| words,
            );

        let place = self.mark_place(held, alone.as_ref(), is_tempo_mark)?;
        let bar = self.over_the_score(&place)?;
        let beat = filled_value(bar.time.beat_length(), &bar.time);
        let mut tempo = TempoText {
            text: String::new(),
            beat: beat
                .and_then(|beat| beat.value())
                .unwrap_or(NoteValue::Quarter),
            dots: beat.map_or(0, |beat| beat.dots()),
            per_minute: String::new(),
            parentheses: false,
        };
        if let Some(there) = self.tempo_there(&place, &bar) {
            let directions = there.event.directions();
            if let Some(DirectionKind::Words { text, .. }) =
                there.words.map(|at| &directions[at].kind)
            {
                tempo.text.clone_from(text);
            }
            if let Some(DirectionKind::Metronome {
                beat,
                dots,
                per_minute,
                parentheses,
            }) = there.metronome.map(|at| &directions[at].kind)
            {
                tempo.beat = *beat;
                tempo.dots = *dots;
                tempo.per_minute.clone_from(per_minute);
                tempo.parentheses = *parentheses;
            }
        }

        let alone_is = |kind: fn(&[Direction], usize) -> bool| {
            alone
                .as_ref()
                .is_some_and(|alone| kind(&alone.directions, alone.index))
        };
        Some(PlaceMarks {
            text,
            tempo,
            rehearsal,
            repeats,
            metronome: alone_is(is_metronome),
            dynamic: alone_is(|directions, index| is_dynamic(&directions[index])),
        })
    }

    /// What `change` to the marks at `held` takes. `None` where nothing would
    /// change.
    pub fn mark_set(&self, held: &[Source], change: &MarkChange) -> Option<Vec<Command>> {
        let mut rewritten = Rewritten::new();
        let alone = self.held_alone(held);
        let place = |own| self.mark_place(held, alone.as_ref(), own);
        match change {
            MarkChange::Text(text) => {
                let there = alone
                    .as_ref()
                    .and_then(|alone| self.held_words(held, alone));
                // A new dynamic stands where a chosen one would, and replaces
                // the one there.
                if there.is_none() && text.kind == TextKind::Dynamic {
                    let said = text.text.trim();
                    if said.is_empty() {
                        return None;
                    }
                    return self.dynamic_set(held, Some(said));
                }
                self.set_text(held, alone.as_ref(), there, text, &mut rewritten)?
            }
            MarkChange::Tempo(tempo) => {
                self.set_tempo(place(is_tempo_mark)?, tempo, &mut rewritten)?
            }
            MarkChange::Rehearsal(style) => {
                self.set_rehearsal(place(is_rehearsal)?, *style, &mut rewritten)?
            }
            MarkChange::Repeat(sign) => {
                self.set_repeat(place(is_repeat_sign)?, *sign, &mut rewritten)?
            }
        }
        let commands: Vec<Command> = set_directions(rewritten).collect();
        (!commands.is_empty()).then_some(commands)
    }

    fn set_text(
        &self,
        held: &[Source],
        alone: Option<&Alone<'_>>,
        there: Option<(Id, usize, StaffText, MarkPlace)>,
        change: &StaffText,
        rewritten: &mut Rewritten,
    ) -> Option<()> {
        let text = change.text.trim();
        if let Some((id, index, was, place)) = there {
            if text.is_empty() {
                self.slots(rewritten, id)[index] = None;
                return Some(());
            }
            let turned = change.kind != was.kind;
            if !turned && text == was.text.trim() {
                return Some(());
            }
            if turned && change.kind != TextKind::Dynamic {
                let (events, _) = self.sounding(place.part, place.staff, place.measure)?;
                self.part_from_words(&events, place.moment, rewritten);
            }
            let (slanted, placement) =
                style_for(change.kind, self.is_sung(place.part, place.staff));
            let direction = self.slots(rewritten, id)[index].as_mut()?;
            match &mut direction.kind {
                kind if change.kind == TextKind::Dynamic => {
                    *kind = DirectionKind::Dynamic(text.to_owned());
                }
                DirectionKind::Words {
                    text: said,
                    italic,
                    bold,
                    ..
                } => {
                    text.clone_into(said);
                    if turned {
                        (*italic, *bold) = (slanted, false);
                    }
                }
                kind => {
                    *kind = DirectionKind::Words {
                        text: text.to_owned(),
                        italic: slanted,
                        bold: false,
                        size: None,
                    };
                }
            }
            if turned {
                direction.placement = placement;
                // An imported height would keep it on the old side.
                direction.source_height = None;
            }
            return Some(());
        }
        if text.is_empty() {
            return Some(());
        }

        // The staff, event and moment of each new mark.
        let mut hosts = Vec::new();
        let own = alone.is_some_and(|alone| is_text_mark(&alone.directions, alone.index));
        if own || change.kind == TextKind::TempoAlteration {
            let mut place = self.mark_place(held, alone, is_text_mark)?;
            if change.kind == TextKind::TempoAlteration {
                (place.part, place.staff) = self.over_the_score(&place)?.staff;
            }
            let (events, _) = self.sounding(place.part, place.staff, place.measure)?;
            let found = host(&events, place.moment)?;
            let offset = place.moment - found.onset;
            hosts.push((place, found.event.id(), offset));
        } else {
            // Once in each part, on its top held staff.
            let ids: Vec<Id> = held.iter().map(|source| source.id).collect();
            for events in self.top_held(&ids) {
                let bar = events.keys().map(|&(_, at)| at.measure).min()?;
                let (moment, at, id) = events
                    .into_iter()
                    .filter(|&((_, at), _)| at.measure == bar)
                    .filter_map(|((voice, at), id)| Some(((self.onset_of(at)?, voice), at, id)))
                    .min_by_key(|&(order, ..)| order)
                    .map(|((moment, _), at, id)| (moment, at, id))?;
                let place = MarkPlace {
                    part: at.part,
                    staff: at.staff,
                    measure: at.measure,
                    moment,
                    alone: None,
                    written: false,
                };
                hosts.push((place, id, Beats::default()));
            }
        }
        if hosts.is_empty() {
            return None;
        }

        for (place, id, offset) in hosts {
            let (events, _) = self.sounding(place.part, place.staff, place.measure)?;
            self.part_from_words(&events, place.moment, rewritten);
            let (italic, placement) = style_for(change.kind, self.is_sung(place.part, place.staff));
            let words = Direction {
                placement,
                offset,
                ..plain_mark(DirectionKind::Words {
                    text: text.to_owned(),
                    italic,
                    bold: false,
                    size: None,
                })
            };
            match bare_line(&events, place.moment, id) {
                Some(line) => {
                    let staff = (place.part, place.staff);
                    self.open_with_words(staff, line, words, rewritten)?;
                }
                None => self.slots(rewritten, id).push(Some(words)),
            }
        }
        Some(())
    }

    /// Stands alone each metronome mark at `moment` that has no tempo words
    /// before it, so that the engraver does not set it after words put there.
    fn part_from_words(&self, events: &[Sounding<'_>], moment: Beats, rewritten: &mut Rewritten) {
        let mut worded = false;
        for (event, index) in standing_at(events, moment) {
            let directions = event.directions();
            if is_tempo(directions, index) {
                worded = true;
            } else if is_metronome(directions, index)
                && !worded
                && directions[index].align.is_none()
                && let Some(mark) = &mut self.slots(rewritten, event.id())[index]
            {
                mark.align = Some(DirectionAlign::Left);
            }
        }
    }

    /// Whether anything is sung on a staff, as the engraver reads it.
    pub(super) fn is_sung(&self, part: usize, staff: usize) -> bool {
        self.score.parts[part].staves[staff]
            .measures
            .iter()
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .any(|event| matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty()))
    }

    fn set_tempo(
        &self,
        place: MarkPlace,
        change: &TempoText,
        rewritten: &mut Rewritten,
    ) -> Option<()> {
        let bar = self.over_the_score(&place)?;
        let text = Some(change.text.trim()).filter(|text| !text.is_empty());
        let rate = Some(change.per_minute.trim()).filter(|rate| !rate.is_empty());
        let metronome = rate.map(|rate| DirectionKind::Metronome {
            beat: change.beat,
            dots: change.dots,
            per_minute: rate.to_owned(),
            parentheses: change.parentheses,
        });
        let there = self.tempo_there(&place, &bar);

        let (event, offset, words_at, metronome_at) = match &there {
            Some(there) => {
                let first = there.words.or(there.metronome)?;
                let offset = there.event.directions()[first].offset;
                (there.event, offset, there.words, there.metronome)
            }
            None => {
                let found = host(bar.top(), place.moment)?;
                (found.event, place.moment - found.onset, None, None)
            }
        };
        let had = event.directions();
        let mut list: Vec<Direction> = had.to_vec();

        // Each half that stays is rewritten where it is. Text that differs
        // only in the spaces around it is left as it was.
        if let (Some(at), Some(text)) = (words_at, text)
            && let DirectionKind::Words { text: said, .. } = &mut list[at].kind
            && said.trim() != text
        {
            text.clone_into(said);
        }
        if let (Some(at), Some(metronome)) = (metronome_at, &metronome) {
            let same = matches!(
                (&list[at].kind, metronome),
                (
                    DirectionKind::Metronome { beat, dots, per_minute, parentheses },
                    DirectionKind::Metronome {
                        beat: new_beat,
                        dots: new_dots,
                        per_minute: new_rate,
                        parentheses: new_parentheses,
                    },
                ) if beat == new_beat
                    && dots == new_dots
                    && per_minute.trim() == new_rate
                    && parentheses == new_parentheses
            );
            if !same {
                list[at].kind = metronome.clone();
            }
        }

        let added_words = text.filter(|_| words_at.is_none()).map(|text| {
            plain_mark(DirectionKind::Words {
                text: text.to_owned(),
                italic: false,
                bold: true,
                size: None,
            })
        });
        let added_metronome = metronome
            .clone()
            .filter(|_| metronome_at.is_none())
            .map(plain_mark);
        let turned =
            text.is_some() != words_at.is_some() || metronome.is_some() != metronome_at.is_some();

        // Where the halves end up, counted in the list before anything leaves.
        let outermost = had
            .iter()
            .position(|direction| matches!(direction.kind, DirectionKind::Rehearsal { .. }))
            .unwrap_or(had.len());
        let mut words = words_at;
        let mut mark = metronome_at;
        if let Some(added) = added_words {
            let at = mark.unwrap_or(outermost);
            let placement = mark.map(|mark| list[mark].placement);
            list.insert(
                at,
                Direction {
                    placement: placement.flatten(),
                    offset,
                    ..added
                },
            );
            words = Some(at);
            mark = mark.map(|mark| mark + 1);
        }
        if let Some(added) = added_metronome {
            let at = words.map_or(outermost, |words| words + 1);
            let placement = words.map(|words| list[words].placement);
            list.insert(
                at,
                Direction {
                    placement: placement.flatten(),
                    offset,
                    ..added
                },
            );
            mark = Some(at);
        }

        if turned && let (Some(_), Some(mark)) = (&metronome, mark) {
            let beside = words.filter(|_| text.is_some() && words == mark.checked_sub(1));
            if let Some(words) = beside {
                // What the engraver asks of both to set them side by side.
                if list[words].align != Some(DirectionAlign::Left) {
                    list[words].align = None;
                }
                list[mark].align = None;
                list[mark].shift = 0;
            } else {
                list[mark].align = Some(DirectionAlign::Left);
            }
        }

        let gone = [
            words.filter(|_| text.is_none()),
            mark.filter(|_| metronome.is_none()),
        ];
        let left = list
            .into_iter()
            .enumerate()
            .filter(|(index, _)| !gone.contains(&Some(*index)))
            .map(|(_, direction)| direction)
            .collect::<Vec<_>>();
        if left != had {
            *self.slots(rewritten, event.id()) = left.into_iter().map(Some).collect();
        }
        Some(())
    }

    fn set_rehearsal(
        &self,
        place: MarkPlace,
        chosen: RehearsalStyle,
        rewritten: &mut Rewritten,
    ) -> Option<()> {
        let bar = self.over_the_score(&place)?;
        let moment = place.alone.unwrap_or_default();
        let position = (place.measure, moment);
        let standing: HashSet<(Id, usize)> = standing_at(&bar.events, moment)
            .filter(|(event, index)| is_rehearsal(event.directions(), *index))
            .map(|(event, index)| (event.id(), index))
            .collect();
        let mut marks = self.rehearsals();
        let here: Vec<usize> = (0..marks.len())
            .filter(|&at| marks[at].on.iter().any(|on| standing.contains(on)))
            .collect();
        let earlier = marks
            .iter()
            .enumerate()
            .rfind(|(at, mark)| {
                !here.contains(at) && (mark.bar, mark.at) < position && mark.style == Some(chosen)
            })
            .map(|(_, mark)| mark);
        let text = match chosen {
            RehearsalStyle::Measure => bar.measure.number.to_string(),
            RehearsalStyle::Letter => earlier
                .and_then(|mark| successor(&mark.text, chosen))
                .unwrap_or_else(|| "A".to_owned()),
            RehearsalStyle::Number => earlier
                .and_then(|mark| successor(&mark.text, chosen))
                .unwrap_or_else(|| "1".to_owned()),
        };
        let enclosure = earlier.map_or(
            match chosen {
                RehearsalStyle::Number => Enclosure::Circle,
                _ => Enclosure::Rectangle,
            },
            |mark| mark.enclosure,
        );
        // Uncircled, a number that equals its bar's reads as a measure number.
        // Choosing again what put it there must still take it off.
        let same = |mark: &Rehearsal| mark.text == text && mark.enclosure == enclosure;
        let off = here
            .iter()
            .any(|&at| marks[at].style == Some(chosen) || same(&marks[at]));
        for &at in &here {
            if off && same(&marks[at]) {
                marks[at].style = Some(chosen);
            }
            taken_off(&mut marks, at);
            if !off {
                let mark = &mut marks[at];
                mark.gone = false;
                mark.replaced = true;
                mark.enclosure = enclosure;
                mark.text.clone_from(&text);
            }
        }
        if !off && chosen != RehearsalStyle::Measure {
            moved_on(&mut marks, position, chosen, &text);
        }
        self.write_rehearsals(&marks, rewritten);
        if here.is_empty() {
            let found = host(bar.top(), moment)?;
            self.slots(rewritten, found.event.id())
                .push(Some(Direction {
                    offset: moment - found.onset,
                    ..plain_mark(DirectionKind::Rehearsal { text, enclosure })
                }));
        }
        Some(())
    }

    fn set_repeat(
        &self,
        place: MarkPlace,
        sign: RepeatSign,
        rewritten: &mut Rewritten,
    ) -> Option<()> {
        let bar = self.over_the_score(&place)?;
        let mut stands = false;
        for sounding in &bar.events {
            for (index, direction) in sounding.event.directions().iter().enumerate() {
                if sign.is(&direction.kind) {
                    stands = true;
                    self.slots(rewritten, sounding.event.id())[index] = None;
                }
            }
        }
        if stands {
            return Some(());
        }
        let words = sign.words();
        // Also with a sign held: "Fine" ends the bar whatever stands at its
        // start.
        let moment = if words.is_some() {
            bar.measure.length(&bar.time)
        } else {
            Beats::default()
        };
        let (kind, align) = match words {
            Some(words) => (
                DirectionKind::Words {
                    text: words.to_owned(),
                    italic: false,
                    bold: true,
                    size: None,
                },
                // The words end at the barline.
                Some(DirectionAlign::Right),
            ),
            None if sign == RepeatSign::Segno => (DirectionKind::Segno, None),
            None => (DirectionKind::Coda, None),
        };
        let found = host(bar.top(), moment)?;
        self.slots(rewritten, found.event.id())
            .push(Some(Direction {
                offset: moment - found.onset,
                align,
                ..plain_mark(kind)
            }));
        Some(())
    }

    /// What taking off the directions `picked` does to the rehearsal marks:
    /// the other staves' copies of a picked mark go with it, and the marks
    /// that followed it move back.
    pub(super) fn rehearsals_erased(&self, picked: &HashSet<(Id, usize)>) -> Rewritten {
        let mut rewritten = Rewritten::new();
        let any = picked.iter().any(|&(event, index)| {
            self.event_of(event)
                .and_then(|event| event.directions().get(index))
                .is_some_and(|direction| matches!(direction.kind, DirectionKind::Rehearsal { .. }))
        });
        if any {
            let mut marks = self.rehearsals();
            // One at a time, so that a second is read as the first's moving
            // back left it.
            for at in 0..marks.len() {
                if marks[at].on.iter().any(|on| picked.contains(on)) {
                    taken_off(&mut marks, at);
                }
            }
            self.write_rehearsals(&marks, &mut rewritten);
        }
        rewritten
    }

    /// Every rehearsal mark, in the order the music reaches them.
    fn rehearsals(&self) -> Vec<Rehearsal> {
        let mut marks: Vec<Rehearsal> = Vec::new();
        for staff in self.score.parts.iter().flat_map(|part| &part.staves) {
            let mut time = TimeSignature::new(4, 4);
            for (bar, measure) in staff.measures.iter().enumerate() {
                if let Some(stated) = &measure.attributes.time {
                    time = stated.clone();
                }
                for voice in &measure.voices {
                    let mut onset = Beats::default();
                    for event in &voice.events {
                        for (index, direction) in event.directions().iter().enumerate() {
                            let DirectionKind::Rehearsal { text, enclosure } = &direction.kind
                            else {
                                continue;
                            };
                            let at = onset + direction.offset;
                            let on = (event.id(), index);
                            match marks
                                .iter_mut()
                                .find(|mark| mark.bar == bar && mark.text == *text)
                            {
                                Some(mark) => {
                                    mark.at = mark.at.min(at);
                                    mark.on.push(on);
                                }
                                None => marks.push(Rehearsal {
                                    bar,
                                    at,
                                    style: style_of(text, measure.number, *enclosure),
                                    enclosure: *enclosure,
                                    text: text.clone(),
                                    was: text.clone(),
                                    replaced: false,
                                    gone: false,
                                    on: vec![on],
                                }),
                            }
                        }
                        onset += event.whole_notes(&time);
                    }
                }
            }
        }
        marks.sort_by_key(|mark| (mark.bar, mark.at));
        marks
    }

    /// Puts what became of `marks` into the lists of the events holding them.
    fn write_rehearsals(&self, marks: &[Rehearsal], rewritten: &mut Rewritten) {
        for mark in marks {
            if !mark.gone && !mark.replaced && mark.text == mark.was {
                continue;
            }
            for &(event, index) in &mark.on {
                let slot = &mut self.slots(rewritten, event)[index];
                if mark.gone {
                    *slot = None;
                } else if let Some(Direction {
                    kind: DirectionKind::Rehearsal { text, enclosure },
                    ..
                }) = slot
                {
                    text.clone_from(&mark.text);
                    if mark.replaced {
                        *enclosure = mark.enclosure;
                    }
                }
            }
        }
    }

    /// The events of one bar of a staff, and the metre they are read under.
    pub(super) fn sounding(
        &self,
        part: usize,
        staff: usize,
        measure: usize,
    ) -> Option<(Vec<Sounding<'_>>, TimeSignature)> {
        let time = self.in_force(part, staff, measure)?.time;
        let held = self
            .score
            .parts
            .get(part)?
            .staves
            .get(staff)?
            .measures
            .get(measure)?;
        let mut events = Vec::new();
        for voice in &held.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                let end = onset + event.whole_notes(&time);
                events.push(Sounding {
                    voice: voice.number,
                    onset,
                    end,
                    event,
                });
                onset = end;
            }
        }
        Some((events, time))
    }

    /// Where a change goes. A mark held alone is its own place only for a
    /// change of its own kind, which `own` tells. Otherwise its event counts
    /// as held.
    fn mark_place(
        &self,
        held: &[Source],
        alone: Option<&Alone<'_>>,
        own: fn(&[Direction], usize) -> bool,
    ) -> Option<MarkPlace> {
        alone
            .filter(|alone| own(&alone.directions, alone.index))
            .map(|alone| alone.place)
            .or_else(|| self.held_place(held))
    }

    /// The bar of `place` for the marks of the whole score.
    fn over_the_score(&self, place: &MarkPlace) -> Option<ScoreBar<'_>> {
        let measure = place.measure;
        let (staff, shown) = match self.view {
            View::Score => ((place.part, place.staff), None),
            View::Part(id) => {
                let shown = self.score.parts.iter().position(|part| part.id == id)?;
                let top = self
                    .score
                    .parts
                    .iter()
                    .enumerate()
                    .flat_map(|(part, held)| {
                        let staves = held.staves.iter().enumerate();
                        staves.map(move |(staff, held)| ((part, staff), held))
                    })
                    .find(|(_, held)| {
                        held.measures.get(measure).is_some_and(|measure| {
                            measure.voices.iter().any(|voice| !voice.events.is_empty())
                        })
                    })?
                    .0;
                (top, Some(shown))
            }
        };
        let mut events = Vec::new();
        for held in shown
            .into_iter()
            .flat_map(|part| (0..self.score.parts[part].staves.len()).map(move |held| (part, held)))
            .filter(|&held| held != staff)
        {
            if let Some((held, _)) = self.sounding(held.0, held.1, measure) {
                events.extend(held);
            }
        }
        let own = events.len();
        let (top, time) = self.sounding(staff.0, staff.1, measure)?;
        events.extend(top);
        Some(ScoreBar {
            staff,
            measure: &self.score.parts[staff.0].staves[staff.1].measures[measure],
            time,
            events,
            own,
        })
    }

    /// The tempo mark that a change at `place` acts on, in `bar`.
    fn tempo_there<'a>(&'a self, place: &MarkPlace, bar: &ScoreBar<'a>) -> Option<Tempo<'a>> {
        if place.written {
            let (events, _) = self.sounding(place.part, place.staff, place.measure)?;
            return tempo_at(&events, place.moment);
        }
        // The part's own metronome mark is the one drawn. Its words alone give
        // way to the top staff's tempo, since a bold "Solo" reads as tempo
        // words too.
        let own = tempo_at(bar.own(), place.moment);
        if own.as_ref().is_some_and(|there| there.metronome.is_some()) {
            return own;
        }
        tempo_at(bar.top(), place.moment).or(own)
    }

    /// The direction that is all `held` names, and where it stands.
    fn held_alone(&self, held: &[Source]) -> Option<Alone<'_>> {
        let [source] = held else {
            return None;
        };
        let (Attached::Direction, index) = source.attachment()? else {
            return None;
        };
        let (Located::Chord(at) | Located::Rest(at)) = self.score.locate(source.id)? else {
            return None;
        };
        let mut directions = Cow::Borrowed(self.score.event(at)?.directions());
        let written = index < directions.len();
        // A mark a part view repeats is listed after the event's own.
        if !written && let View::Part(id) = self.view {
            let shown = self.score.with_shared_marks(id);
            directions = Cow::Owned(shown.event(at)?.directions().to_vec());
        }
        let moment = self.onset_of(at)? + directions.get(index)?.offset;
        let place = MarkPlace {
            part: at.part,
            staff: at.staff,
            measure: at.measure,
            moment,
            alone: Some(moment),
            written,
        };
        Some(Alone {
            directions,
            index,
            place,
        })
    }

    /// The staff words held alone, as the score holds them: their event and
    /// place in its list, and where they stand. Those a part view repeats are
    /// found on the top staff of the score, which they are repeated from.
    fn held_words(
        &self,
        held: &[Source],
        alone: &Alone<'_>,
    ) -> Option<(Id, usize, StaffText, MarkPlace)> {
        let words = staff_words(&alone.directions, alone.index)?;
        let mut place = alone.place;
        if place.written {
            return Some((held.first()?.id, alone.index, words, place));
        }
        let shown = &alone.directions[alone.index];
        let bar = self.over_the_score(&place)?;
        let (event, index) = standing_at(bar.top(), place.moment).find(|(event, index)| {
            let written = &event.directions()[*index];
            written.kind == shown.kind && written.placement == shown.placement
        })?;
        (place.part, place.staff) = bar.staff;
        Some((event.id(), index, words, place))
    }

    /// The first bar held, on the topmost staff drawn there that has something
    /// to hang a mark on.
    fn held_place(&self, held: &[Source]) -> Option<MarkPlace> {
        let ids: Vec<Id> = held.iter().map(|source| source.id).collect();
        let holds = self.held(&ids);
        let wanted: HashSet<Id> = holds.chords.into_iter().chain(holds.rests).collect();
        if wanted.is_empty() {
            return None;
        }
        let measure = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .filter_map(|staff| {
                staff.measures.iter().position(|measure| {
                    measure
                        .voices
                        .iter()
                        .flat_map(|voice| &voice.events)
                        .any(|event| wanted.contains(&event.id()))
                })
            })
            .min()?;
        // Over every staff, since the earliest held note may be on any.
        let moment = self
            .score
            .parts
            .iter()
            .enumerate()
            .flat_map(|(part, held)| (0..held.staves.len()).map(move |staff| (part, staff)))
            .filter_map(|(part, staff)| self.sounding(part, staff, measure))
            .flat_map(|(events, _)| {
                events
                    .into_iter()
                    .filter(|sounding| wanted.contains(&sounding.event.id()))
                    .map(|sounding| sounding.onset)
                    .collect::<Vec<_>>()
            })
            .min()?;
        // The topmost staff drawn there that has something to hang it on.
        let bar = BarAt {
            part: 0,
            staff: 0,
            measure,
        };
        let (part, staff) = self
            .covered(&BarRange {
                stack: true,
                ..BarRange::one(bar)
            })
            .into_iter()
            .map(|drawn| (drawn.staff.part, drawn.staff.staff))
            .filter(|&(part, staff)| {
                self.score.parts[part].staves[staff]
                    .measures
                    .get(measure)
                    .is_some_and(|measure| {
                        measure.voices.iter().any(|voice| !voice.events.is_empty())
                    })
            })
            .min()?;
        Some(MarkPlace {
            part,
            staff,
            measure,
            moment,
            alone: None,
            written: false,
        })
    }
}
