//! Marks over the staff that are entered from a menu: rehearsal marks and
//! repeat signs, with the types for staff text and tempo marks.

use crate::hairpins::Rewritten;
use crate::{BarAt, BarRange, Session, filled_value};
use otofu_engrave::layout::{Attached, Source};
use otofu_model::{
    Beats, Command, Direction, DirectionAlign, DirectionKind, Enclosure, Event, Id, Located,
    NoteValue, TimeSignature,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Finale's categories for text on a staff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextKind {
    Expressive,
    Technique,
    TempoAlteration,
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

fn is_rehearsal(kind: &DirectionKind) -> bool {
    matches!(kind, DirectionKind::Rehearsal { .. })
}

fn is_repeat_sign(kind: &DirectionKind) -> bool {
    RepeatSign::ALL.iter().any(|sign| sign.is(kind))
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
struct Sounding<'a> {
    voice: u8,
    onset: Beats,
    end: Beats,
    event: &'a Event,
}

/// Where a mark over the staff goes.
struct MarkPlace {
    part: usize,
    staff: usize,
    measure: usize,
    /// The moment of a mark held alone, which is its own place.
    alone: Option<Beats>,
}

impl Session {
    /// What the menu ticks and the dialogs open with for `held`. `None` where
    /// no chord, rest or mark of one is held.
    pub fn place_marks(&self, held: &[Source]) -> Option<PlaceMarks> {
        // Each tick is read where `mark_set` would look.
        let place = self.mark_place(held, is_rehearsal)?;
        let (events, _) = self.sounding(place.part, place.staff, place.measure)?;
        let number =
            self.score.parts[place.part].staves[place.staff].measures[place.measure].number;
        let moment = place.alone.unwrap_or_default();
        let rehearsal = events
            .iter()
            .flat_map(|sounding| {
                sounding
                    .event
                    .directions()
                    .iter()
                    .map(move |direction| (sounding.onset + direction.offset, &direction.kind))
            })
            .find_map(|(at, kind)| match kind {
                DirectionKind::Rehearsal { text, enclosure } if at == moment => {
                    style_of(text, number, *enclosure)
                }
                _ => None,
            });
        let place = self.mark_place(held, is_repeat_sign)?;
        let (events, time) = self.sounding(place.part, place.staff, place.measure)?;
        let repeats = RepeatSign::ALL
            .into_iter()
            .filter(|sign| {
                events
                    .iter()
                    .flat_map(|sounding| sounding.event.directions())
                    .any(|direction| sign.is(&direction.kind))
            })
            .collect();
        let beat = filled_value(time.beat_length(), &time);
        Some(PlaceMarks {
            text: StaffText {
                text: String::new(),
                kind: TextKind::Expressive,
            },
            tempo: TempoText {
                text: String::new(),
                beat: beat
                    .and_then(|beat| beat.value())
                    .unwrap_or(NoteValue::Quarter),
                dots: beat.map_or(0, |beat| beat.dots()),
                per_minute: String::new(),
                parentheses: false,
            },
            rehearsal,
            repeats,
            metronome: matches!(
                self.held_alone(held),
                Some((DirectionKind::Metronome { .. }, _))
            ),
        })
    }

    /// What `change` to the marks at `held` takes. `None` where nothing would
    /// change.
    pub fn mark_set(&self, held: &[Source], change: &MarkChange) -> Option<Vec<Command>> {
        let own = match change {
            MarkChange::Text(_) | MarkChange::Tempo(_) => return None,
            MarkChange::Rehearsal(_) => is_rehearsal,
            MarkChange::Repeat(_) => is_repeat_sign,
        };
        let place = self.mark_place(held, own)?;
        let (events, time) = self.sounding(place.part, place.staff, place.measure)?;
        let measure = &self.score.parts[place.part].staves[place.staff].measures[place.measure];
        let directions = || {
            events.iter().flat_map(|sounding| {
                sounding
                    .event
                    .directions()
                    .iter()
                    .enumerate()
                    .map(move |(index, direction)| (sounding, index, direction))
            })
        };
        let mut rewritten = Rewritten::new();
        let (moment, added) = match *change {
            MarkChange::Text(_) | MarkChange::Tempo(_) => return None,
            MarkChange::Rehearsal(chosen) => {
                let moment = place.alone.unwrap_or_default();
                let position = (place.measure, moment);
                let standing: HashSet<(Id, usize)> = directions()
                    .filter(|(sounding, _, direction)| {
                        matches!(direction.kind, DirectionKind::Rehearsal { .. })
                            && sounding.onset + direction.offset == moment
                    })
                    .map(|(sounding, index, _)| (sounding.event.id(), index))
                    .collect();
                let mut marks = self.rehearsals();
                let here: Vec<usize> = (0..marks.len())
                    .filter(|&at| marks[at].on.iter().any(|on| standing.contains(on)))
                    .collect();
                let earlier = marks
                    .iter()
                    .enumerate()
                    .rfind(|(at, mark)| {
                        !here.contains(at)
                            && (mark.bar, mark.at) < position
                            && mark.style == Some(chosen)
                    })
                    .map(|(_, mark)| mark);
                let text = match chosen {
                    RehearsalStyle::Measure => measure.number.to_string(),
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
                self.write_rehearsals(&marks, &mut rewritten);
                let added = here
                    .is_empty()
                    .then_some((DirectionKind::Rehearsal { text, enclosure }, None));
                (moment, added)
            }
            MarkChange::Repeat(sign) => {
                let words = sign.words();
                // Also with a sign held: "Fine" ends the bar whatever stands at
                // its start.
                let moment = if words.is_some() {
                    measure.length(&time)
                } else {
                    Beats::default()
                };
                let mut stands = false;
                for (sounding, index, direction) in directions() {
                    if sign.is(&direction.kind) {
                        stands = true;
                        self.slots(&mut rewritten, sounding.event.id())[index] = None;
                    }
                }
                let added = (!stands).then(|| match words {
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
                });
                (moment, added)
            }
        };

        if let Some((kind, align)) = added {
            // The event starting there, else the one sounding, else the last
            // to start before.
            let host = events.iter().min_by_key(|sounding| {
                let (class, away) = if sounding.onset == moment {
                    (0, Beats::default())
                } else if sounding.onset < moment && moment < sounding.end {
                    (1, Beats::default())
                } else if sounding.onset < moment {
                    (2, moment - sounding.onset)
                } else {
                    (3, sounding.onset - moment)
                };
                (class, away, sounding.voice)
            })?;
            self.slots(&mut rewritten, host.event.id())
                .push(Some(Direction {
                    kind,
                    placement: None,
                    source_height: None,
                    offset: moment - host.onset,
                    shift: 0,
                    align,
                }));
        }

        let commands: Vec<Command> = set_directions(rewritten).collect();
        (!commands.is_empty()).then_some(commands)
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
    fn sounding(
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
    fn mark_place(&self, held: &[Source], own: fn(&DirectionKind) -> bool) -> Option<MarkPlace> {
        self.held_alone(held)
            .filter(|(kind, _)| own(kind))
            .map(|(_, place)| place)
            .or_else(|| self.held_place(held))
    }

    /// The direction that is all `held` names, and where it stands.
    fn held_alone(&self, held: &[Source]) -> Option<(&DirectionKind, MarkPlace)> {
        let [source] = held else {
            return None;
        };
        let (Attached::Direction, index) = source.attachment()? else {
            return None;
        };
        let (Located::Chord(at) | Located::Rest(at)) = self.score.locate(source.id)? else {
            return None;
        };
        let direction = self.score.event(at)?.directions().get(index)?;
        let place = MarkPlace {
            part: at.part,
            staff: at.staff,
            measure: at.measure,
            alone: Some(self.onset_of(at)? + direction.offset),
        };
        Some((&direction.kind, place))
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
            alone: None,
        })
    }
}
