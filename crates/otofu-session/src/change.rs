//! Changes of what stands on the bars a [`BarRange`] chooses: barlines,
//! repeat signs, endings, clefs, keys, metres, a pickup and system and page
//! breaks. Barlines, repeats, endings, metres and a pickup reach every staff of
//! the score, as the other commands on bars do; a key every staff but a
//! percussion one; a clef or a slash style the selected staves alone; a break every staff in the
//! score view, and in a part view the part's own breaks on its staves; moving
//! bars between systems or holding them on one writes those breaks too, as
//! planned in `breaks`. A sign at the left of staves and its barlines go on the
//! parts from the first selected to the last, and a return to the automatic
//! brackets on the whole score. The range stays selected, but for a metre that
//! divides the music again.
//!
//! A clef, key or metre holds over several selected bars, or from a single one
//! up to where the music next changes it. A clef can also be chosen at a note,
//! and holds from there up to the next change.

use super::bars::stronger;
use super::breaks::Wanted;
use super::insert::written_rests;
use super::keys::{notes_of, sign_context};
use super::parts::{between, playing, rules};
use super::{
    BarEdit, BarRange, BarRefusal, EventAt, InForce, Located, Session, View, filled_value, rehomed,
};
use otofu_model::{
    Accidental, BarStaff, BarStyle, Barline, Beats, Break, Clef, ClefShape, Command, Duration,
    EndingStop, Event, Family, GroupSymbol, Id, Instrument, Key, Measure, MeasureAttributes,
    NoteValue, PartGroup, QuarterForm, Rest, Staff, TimeSignature, Transpose, Voice,
    write_bar_accidentals,
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// A change of what stands on the selected bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BarChange {
    /// `Regular`, `Double` or `Final`, at the right of the last bar.
    Barline(Barline),
    /// Repeats the selected bars, or takes their repeat off.
    Repeat,
    /// How many times the repeat closing on the last bar is played.
    Times(u8),
    /// Makes the selected bars the first ending, which closes the repeat, or
    /// takes their bracket off.
    FirstEnding,
    /// Makes the selected bars the ending after the one before them, which then
    /// closes the repeat, or takes their bracket off.
    NextEnding,
    /// The clef from the first selected bar, on the selected staves.
    Clef(Clef),
    /// The key from the first selected bar, as fifths written on the top
    /// selected staff.
    Key(i8),
    /// Makes the first bar as short as this value with its dots, on every
    /// staff, or with `None` a full bar again.
    Pickup(Option<(NoteValue, u8)>),
    /// Starts a system at the first selected bar, or takes that break off.
    SystemBreak,
    /// As `SystemBreak`, for a page.
    PageBreak,
    /// Takes every break off the selected bars.
    ClearBreaks,
    /// Moves the bars from their system's start to the last selected one onto
    /// the system before.
    Previous,
    /// Moves the bars from the first selected one to their system's end onto
    /// the system after.
    Next,
    /// Holds the selected bars on a system of their own, or takes that off.
    OneSystem,
    /// Holds every so many bars from the first selected one on a system of
    /// their own.
    PerSystem(u8),
    /// Prints the selected bars of the selected staves in this style, or takes
    /// it off where all of them have it.
    Slashes(BarStyle),
    /// Puts this sign at the left of the staves of the parts from the first
    /// selected to the last, or takes it off where their group has it. `None`
    /// changes nothing.
    StaffBracket(GroupSymbol),
    /// Runs the barlines of the group over those parts from its first staff to
    /// its last, or stops them doing so.
    BarlinesThrough,
    /// Makes the brackets of the whole score anew, as the rule does.
    AutoBrackets,
}

/// What the page menu ticks for the brackets of two or more selected parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffBracket {
    /// The sign of the group over exactly those parts; `None` where there is
    /// no such group.
    pub symbol: Option<GroupSymbol>,
    /// Whether barlines run through that group; `None` also where a larger one
    /// with barlines joins the staves already.
    pub through: Option<bool>,
    /// Whether [`BarChange::AutoBrackets`] would change nothing.
    pub automatic: bool,
}

/// What the page menu ticks for selected bars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarMarks {
    pub barline: Barline,
    pub repeat: bool,
    pub first_ending: bool,
    pub next_ending: bool,
    /// The number [`BarChange::NextEnding`] gives the bars, or the one they
    /// have where they are such an ending; 2 where it is refused.
    pub next_number: u8,
    /// The numbers of the one ending all the bars lie under.
    pub ending: Option<Vec<u8>>,
    /// `None` where the last bar closes no repeat, or closes it in an ending.
    pub times: Option<u8>,
    /// At the first bar; `None` where the selected staves differ.
    pub clef: Option<Clef>,
    /// Whether a selected staff takes a clef: not a percussion staff.
    pub takes_clef: bool,
    /// At the first bar, of the staff a key is chosen for; `None` where every
    /// staff is percussion.
    pub key: Option<Key>,
    /// At the first bar.
    pub time: TimeSignature,
    /// Whether one bar is selected and it is the first of the score.
    pub takes_pickup: bool,
    /// What the first bar is as long as where it is shorter than its metre and
    /// can take a pickup; `None` also where one value cannot write that.
    pub pickup: Option<(NoteValue, u8)>,
    /// Whether the first bar starts a system by a break, not by a page's.
    pub system_break: bool,
    /// Whether the first bar starts a page.
    pub page_break: bool,
    /// Whether the first bar can hold a break: not the first of the score.
    pub takes_break: bool,
    /// Whether [`BarChange::ClearBreaks`] would change anything.
    pub clears_breaks: bool,
    /// Whether the system of the last bar has one before it.
    pub takes_previous: bool,
    /// Whether the first bar is past the start of its system, and a system
    /// follows that one.
    pub takes_next: bool,
    /// Whether the selected bars are held on a system of their own.
    pub one_system: bool,
    /// What plays the part of the top selected staff at the first bar.
    pub instrument: Option<Instrument>,
    /// Whether that part takes a change of instrument: not one of drums.
    pub takes_instrument: bool,
    /// The style all the selected bars of the selected staves have.
    pub style: Option<BarStyle>,
    /// `None` where the selected staves are of fewer than two parts.
    pub staff_bracket: Option<StaffBracket>,
}

/// Reads "1, 2" or "1-3": 1 to 99, sorted, each once; full-width digits too.
/// `None` where there is no number or anything else stands there.
///
/// Commas, `、`, spaces and full stops part numbers; `-`, `–` and `〜` between
/// two make a run.
pub fn read_ending_numbers(text: &str) -> Option<Vec<u8>> {
    let mut numbers = BTreeSet::new();
    let mut digits: Option<u32> = None;
    // The number just read, which a dash may follow, and the one a dash did.
    let (mut last, mut from) = (None, None);
    // The space after the text ends its last number.
    for c in text.chars().chain([' ']) {
        let digit = match c {
            '0'..='9' => c.to_digit(10),
            '０'..='９' => Some(u32::from(c) - u32::from('０')),
            _ => None,
        };
        if let Some(digit) = digit {
            digits = Some(digits.unwrap_or(0).saturating_mul(10).saturating_add(digit));
            continue;
        }
        if let Some(number) = digits.take() {
            let number = u8::try_from(number)
                .ok()
                .filter(|number| (1..=99).contains(number))?;
            let start: Option<u8> = from.take();
            if start.is_some_and(|start| start > number) {
                return None;
            }
            numbers.extend(start.unwrap_or(number)..=number);
            // A run does not go on into another.
            last = start.is_none().then_some(number);
        }
        match c {
            // With the full-width forms, and the long vowel mark a Japanese
            // keyboard types on its hyphen key.
            '-' | '–' | '〜' | '－' | '～' | '−' | 'ー' => from = Some(last.take()?),
            ',' | '，' | '、' if from.is_none() => last = None,
            // A full stop can belong to the number before, as in "1.-3.".
            '.' | '．' | '。' => {}
            _ if c.is_whitespace() => {}
            _ => return None,
        }
    }
    (from.is_none() && !numbers.is_empty()).then(|| numbers.into_iter().collect())
}

/// The group the page menu speaks of for `parts`: of those over exactly them,
/// the first with a sign, else the first.
fn group_over(groups: &[PartGroup], parts: &Range<usize>) -> Option<usize> {
    let mut over = (0..groups.len())
        .filter(|&at| groups[at].first == parts.start && groups[at].end == parts.end);
    let first = over.clone().next();
    over.find(|&at| groups[at].symbol != GroupSymbol::None)
        .or(first)
}

/// One ending of the score as playback reads it, any staff counting.
struct Ending<'a> {
    start: usize,
    /// Its last bar: the first to stop an ending or close a repeat, or else the
    /// one before the next ending.
    end: usize,
    /// Where its bracket stops, which can lie past a repeat sign inside it.
    stop: Option<usize>,
    numbers: &'a [u8],
}

impl Session {
    /// Makes `change` to the bars `range` covers: on every staff of the score,
    /// but for a clef and a slash style, which go on the selected staves, a key, which
    /// percussion staves do not take, and breaks, which in a part view are
    /// that part's alone; brackets as the module says. No commands where the
    /// bars already are that way or cannot take it. A later ending with none
    /// before it is refused, and so are a pickup shorter than the notes of the
    /// first bar and bars that do not fit on the system they are to share.
    pub fn change_bars(&self, range: &BarRange, change: BarChange) -> Result<BarEdit, BarRefusal> {
        let span = self.span(range).ok_or(BarRefusal::Gone)?;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;
        let marks = self.marks_of(range, &span);
        let (a, b) = (span.start, span.end);
        let staves = || self.score.parts.iter().flat_map(|part| &part.staves);
        // What a bar at `at` closes with once it has no repeat sign.
        let plain = |at: usize| {
            if at + 1 == len {
                Barline::Final
            } else {
                Barline::Regular
            }
        };
        let endings = self.endings(len);
        let overlaps = |ending: &Ending| ending.start < b && ending.end >= a;
        // The endings this change takes off, the one it writes, and the bar
        // where an ending may go on following one that goes.
        let mut gone = vec![false; endings.len()];
        let mut added = Vec::new();
        let mut stays = None;
        let mut commands = Vec::new();
        // The measure indices a new sign now stands before, which a declared
        // rest cannot run over.
        let mut cuts = Vec::new();

        match change {
            BarChange::Barline(style @ (Barline::Regular | Barline::Double | Barline::Final)) => {
                for staff in staves() {
                    let bar = &staff.measures[b - 1];
                    if bar.right_barline != style {
                        set_right(&mut commands, bar, style);
                    }
                }
                // An ending whose repeat goes would keep the next from being
                // played.
                if self.closes_repeat(b - 1) {
                    for (gone, ending) in gone.iter_mut().zip(&endings) {
                        *gone = ending.end == b - 1 && ending.numbers.contains(&1)
                            || ending.start == b && !ending.numbers.contains(&1);
                    }
                }
                if style != Barline::Regular && !commands.is_empty() {
                    cuts.push(b);
                }
            }
            BarChange::Barline(_) => {}
            BarChange::Repeat if marks.repeat => {
                // A later ending right after the range belongs to the repeat
                // too, even without a first one inside it.
                for (gone, ending) in gone.iter_mut().zip(&endings) {
                    *gone = span.contains(&ending.start)
                        || ending.start == b && !ending.numbers.contains(&1);
                }
                for staff in staves() {
                    let first = &staff.measures[a];
                    if first.left_barline == Some(Barline::RepeatStart) {
                        commands.push(Command::SetLeftBarline {
                            measure: first.id,
                            barline: None,
                        });
                    }
                    let last = &staff.measures[b - 1];
                    if last.right_barline == Barline::RepeatEnd {
                        set_right(&mut commands, last, plain(b - 1));
                    }
                }
            }
            BarChange::Repeat => {
                // Only a first ending closing on the last bar still fits.
                for (gone, ending) in gone.iter_mut().zip(&endings) {
                    let fits = ending.start >= a
                        && ending.end == b - 1
                        && ending.numbers.contains(&1)
                        && (ending.stop == Some(b - 1) || self.closes_repeat(b - 1));
                    *gone = overlaps(ending) && !fits;
                }
                for staff in staves() {
                    for (at, bar) in (a..b).zip(&staff.measures[a..b]) {
                        if at > a && bar.left_barline == Some(Barline::RepeatStart) {
                            commands.push(Command::SetLeftBarline {
                                measure: bar.id,
                                barline: None,
                            });
                        }
                        if at + 1 < b && bar.right_barline == Barline::RepeatEnd {
                            set_right(&mut commands, bar, Barline::Regular);
                        }
                    }
                    // A repeat from the start of the score needs no sign there.
                    let first = &staff.measures[a];
                    if a > 0 && first.left_barline != Some(Barline::RepeatStart) {
                        commands.push(Command::SetLeftBarline {
                            measure: first.id,
                            barline: Some(Barline::RepeatStart),
                        });
                    }
                    let last = &staff.measures[b - 1];
                    if last.right_barline != Barline::RepeatEnd {
                        set_right(&mut commands, last, Barline::RepeatEnd);
                    }
                }
                cuts.extend([a, b]);
            }
            BarChange::FirstEnding | BarChange::NextEnding => {
                let first = change == BarChange::FirstEnding;
                let on = if first {
                    marks.first_ending
                } else {
                    marks.next_ending
                };
                if !on {
                    let bracket = if first {
                        stays = Some(b);
                        (span.clone(), vec![1], EndingStop::Hooked)
                    } else {
                        let before = self
                            .before_next(&endings, a)
                            .ok_or(BarRefusal::NoFirstEnding)?;
                        let number = number_after(&endings, before);
                        let nth = endings.partition_point(|ending| ending.start < before.start);
                        // Playback would never reach the new one otherwise.
                        // With it, a pass also follows every earlier one,
                        // whose numbers need not stand in order.
                        for (at, ending) in endings
                            .iter()
                            .enumerate()
                            .take(nth + 1)
                            .skip(group_of(&endings, nth).start)
                        {
                            if at < nth && !repeats(ending.numbers, number)
                                || self.closes_repeat(ending.end)
                            {
                                continue;
                            }
                            for staff in staves() {
                                let bar = &staff.measures[ending.end];
                                set_right(&mut commands, bar, Barline::RepeatEnd);
                            }
                            added.push((
                                ending.start..ending.end + 1,
                                ending.numbers.to_vec(),
                                EndingStop::Hooked,
                            ));
                        }
                        (span.clone(), vec![number], EndingStop::Open)
                    };
                    added.push(bracket);
                    for staff in staves() {
                        for (at, bar) in (a..b).zip(&staff.measures[a..b]) {
                            // Going back into the ending would skip it.
                            if first && bar.left_barline == Some(Barline::RepeatStart) {
                                commands.push(Command::SetLeftBarline {
                                    measure: bar.id,
                                    barline: None,
                                });
                            }
                            let closing = first && at + 1 == b;
                            if closing && bar.right_barline != Barline::RepeatEnd {
                                set_right(&mut commands, bar, Barline::RepeatEnd);
                            } else if closing && bar.repeat_times.is_some() {
                                // The endings say how often from here on.
                                commands.push(Command::SetRepeatTimes {
                                    measure: bar.id,
                                    times: None,
                                });
                            } else if !closing && bar.right_barline == Barline::RepeatEnd {
                                set_right(&mut commands, bar, plain(at));
                            }
                        }
                    }
                    cuts.extend([a, b]);
                } else if !first
                    && self.closes_repeat(b - 1)
                    // Not the sign of a repeat that starts inside the bracket.
                    && !staves().any(|staff| {
                        staff.measures[a + 1..b]
                            .iter()
                            .any(|bar| bar.left_barline == Some(Barline::RepeatStart))
                    })
                {
                    // The sign sent the music back out of this ending.
                    for staff in staves() {
                        set_right(&mut commands, &staff.measures[b - 1], plain(b - 1));
                    }
                }
                for (gone, ending) in gone.iter_mut().zip(&endings) {
                    *gone = overlaps(ending);
                }
            }
            BarChange::Times(times) => {
                if marks.times.is_some_and(|now| now != times) {
                    // Twice is what a repeat plays unless told otherwise.
                    let stored = (times != 2).then_some(times);
                    for staff in staves() {
                        let bar = &staff.measures[b - 1];
                        if bar.repeat_times != stored {
                            commands.push(Command::SetRepeatTimes {
                                measure: bar.id,
                                times: stored,
                            });
                        }
                    }
                }
            }
            BarChange::Clef(clef) if clef.shape != ClefShape::Percussion => {
                self.write_clef(range, &span, len, clef, &mut commands, &mut cuts);
            }
            // A percussion staff's notes sound as drums, so its clef is not one
            // to choose.
            BarChange::Clef(_) => {}
            BarChange::Key(fifths @ -7..=7) => {
                let key = Key::Fifths(fifths);
                self.write_key(range, &span, len, &key, &mut commands, &mut cuts);
            }
            BarChange::Key(_) => {}
            BarChange::Pickup(pickup) => {
                if marks.takes_pickup {
                    let written = self.write_pickup(pickup)?;
                    commands = self.bars_with_lines(written, &HashMap::new());
                }
                return Ok(BarEdit {
                    commands,
                    select: Some(*range),
                });
            }
            BarChange::SystemBreak | BarChange::PageBreak => {
                if marks.takes_break {
                    let (kind, on) = if change == BarChange::SystemBreak {
                        (Break::System, marks.system_break)
                    } else {
                        (Break::Page, marks.page_break)
                    };
                    return Ok(BarEdit {
                        commands: self.write_breaks(a..a + 1, (!on).then_some(kind)),
                        select: Some(*range),
                    });
                }
            }
            BarChange::ClearBreaks => {
                return Ok(BarEdit {
                    commands: self.write_breaks(span, None),
                    select: Some(*range),
                });
            }
            BarChange::Previous => {
                return Ok(BarEdit {
                    commands: self.move_back(&span)?,
                    select: Some(*range),
                });
            }
            BarChange::Next => {
                return Ok(BarEdit {
                    commands: self.move_on(&span),
                    select: Some(*range),
                });
            }
            BarChange::OneSystem => {
                let commands = if marks.one_system {
                    self.release(&span)
                } else {
                    self.group(std::slice::from_ref(&span))?
                };
                return Ok(BarEdit {
                    commands,
                    select: Some(*range),
                });
            }
            BarChange::PerSystem(count) => {
                return Ok(BarEdit {
                    commands: self.per_system(&span, count)?,
                    select: Some(*range),
                });
            }
            BarChange::Slashes(style) => {
                let style = (marks.style != Some(style)).then_some(style);
                for (part, staff) in self.rows(range) {
                    for bar in &self.score.parts[part].staves[staff].measures[a..b] {
                        if bar.style != style {
                            commands.push(Command::SetBarStyle {
                                measure: bar.id,
                                style,
                            });
                        }
                    }
                }
                // A gathered rest would otherwise run into or out of the bars.
                cuts.extend([a, b]);
            }
            BarChange::StaffBracket(_) | BarChange::BarlinesThrough | BarChange::AutoBrackets => {
                return Ok(BarEdit {
                    commands: self.write_groups(range, change, marks.staff_bracket),
                    select: Some(*range),
                });
            }
        }
        // An ending left following one that goes would never be played.
        for next in 1..endings.len() {
            let start = endings[next].start;
            if gone[next - 1] && start == endings[next - 1].end + 1 && stays != Some(start) {
                gone[next] = true;
            }
        }
        // Where the last endings of a group go, the highest number of what
        // stays can be lower, and an ending that held it need repeat no longer.
        for (nth, (pair, lost)) in endings.windows(2).zip(gone.windows(2)).enumerate() {
            let [ending, next] = pair else { continue };
            let follows = ending.end + 1 == next.start;
            let replaced = added.iter().any(|(bars, ..)| bars.start == next.start);
            if lost != [false, true] || !follows || replaced {
                continue;
            }
            let highest = highest_up_to(&endings, nth);
            for at in group_of(&endings, nth).start..=nth {
                let ending = &endings[at];
                if gone[at]
                    // One with words for numbers keeps its sign, unless the
                    // ending it led to goes.
                    || at < nth && ending.numbers.is_empty()
                    || repeats(ending.numbers, highest)
                    || !self.closes_repeat(ending.end)
                {
                    continue;
                }
                // Before `b` a new barline is there already.
                if !(matches!(change, BarChange::Barline(_)) && ending.end + 1 == b) {
                    for staff in staves() {
                        set_right(
                            &mut commands,
                            &staff.measures[ending.end],
                            plain(ending.end),
                        );
                    }
                }
                added.push((
                    ending.start..ending.end + 1,
                    ending.numbers.to_vec(),
                    EndingStop::Open,
                ));
            }
        }
        let gone: Vec<&Ending> = endings
            .iter()
            .zip(gone)
            .filter_map(|(ending, gone)| gone.then_some(ending))
            .collect();
        // The repeat sign closing an ending that goes goes with it. Before `b`
        // the change writes the signs itself.
        for ending in &gone {
            let at = ending.end;
            // Not the sign of a later section, which an ending that is never
            // closed runs into.
            let later = staves().any(|staff| {
                staff.measures[ending.start + 1..=at]
                    .iter()
                    .any(|bar| bar.left_barline == Some(Barline::RepeatStart))
            });
            if at < b || later {
                continue;
            }
            for staff in staves() {
                let bar = &staff.measures[at];
                if bar.right_barline == Barline::RepeatEnd {
                    set_right(&mut commands, bar, plain(at));
                }
            }
        }
        commands.extend(self.write_endings(&gone, &added));
        commands.extend(self.split_rests(&cuts));

        Ok(BarEdit {
            commands,
            select: Some(*range),
        })
    }

    /// Holds `time` over the bars of `range`, or from its one bar up to the
    /// next change of metre, on every staff, and divides their music into bars
    /// of its length. The metre is set as given, groups and symbol included,
    /// so that the same beats can be grouped anew. No commands where the bars
    /// already have it.
    ///
    /// Free time as `time` divides nothing, and bars that leave it are always
    /// divided. Refused where the music cannot be divided by the metre.
    pub fn change_metre(
        &self,
        range: &BarRange,
        time: &TimeSignature,
    ) -> Result<BarEdit, BarRefusal> {
        let span = self.span(range).ok_or(BarRefusal::Gone)?;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;
        // What the front ends send is read by `read_groups`; other callers
        // could name a metre that no note values make.
        let beats: usize = time.groups().iter().map(|&group| usize::from(group)).sum();
        if *time != TimeSignature::Free
            && (time.groups().contains(&0)
                || !(1..=64).contains(&beats)
                || !time.beat_type().is_power_of_two())
        {
            return Ok(BarEdit {
                commands: Vec::new(),
                select: Some(*range),
            });
        }
        let mut edit = self.change_time(range, &span, len, time.clone())?;
        edit.commands = self.bars_with_lines(edit.commands, &HashMap::new());
        Ok(edit)
    }

    /// Holds `key` over the bars of `range` as [`BarChange::Key`] does a usual
    /// one, `key` being what the staff it is chosen for is to write. A custom
    /// signature the bars already have, in any order, stays as it is. No
    /// commands where the bars already have the key.
    pub fn change_key(&self, range: &BarRange, key: &Key) -> Result<BarEdit, BarRefusal> {
        let span = self.span(range).ok_or(BarRefusal::Gone)?;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;
        let held = self
            .key_staff(range, span.start)
            .and_then(|(part, staff)| Some(self.in_force(part, staff, span.start)?.key));
        // A file may draw as its own signs what typed reads as a usual key,
        // which is not to take the signature off bars that have these signs.
        let key = match &held {
            Some(held @ Key::Custom(_)) if held.same_alterations(key) => held,
            _ => key,
        };
        let mut commands = Vec::new();
        let mut cuts = Vec::new();
        if key.fifths().is_none_or(|fifths| (-7..=7).contains(&fifths)) {
            self.write_key(range, &span, len, key, &mut commands, &mut cuts);
        }
        commands.extend(self.split_rests(&cuts));
        Ok(BarEdit {
            commands,
            select: Some(*range),
        })
    }

    /// Gives the ending all the bars of `range` lie under `numbers`, and
    /// writes the repeat signs that follow from the numbers of its group. Later
    /// endings of the group are numbered again where a number would otherwise
    /// be double or missing. No commands where no one ending covers the bars or
    /// it has these numbers already.
    ///
    /// Refused where `numbers` holds one an earlier ending of the group has, or
    /// would leave the first of the group without 1.
    pub fn number_ending(&self, range: &BarRange, numbers: &[u8]) -> Result<BarEdit, BarRefusal> {
        let span = self.span(range).ok_or(BarRefusal::Gone)?;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;
        let mut edit = BarEdit {
            commands: Vec::new(),
            select: Some(*range),
        };
        let endings = self.endings(len);
        let Some(nth) = ending_over(&endings, &span) else {
            return Ok(edit);
        };
        let sorted = |numbers: &[u8]| Vec::from_iter(BTreeSet::from_iter(numbers.iter().copied()));
        let wanted = sorted(numbers);
        if wanted == sorted(endings[nth].numbers) {
            return Ok(edit);
        }

        let group = group_of(&endings, nth);
        let mut given: Vec<Vec<u8>> = endings[group.clone()]
            .iter()
            .map(|ending| sorted(ending.numbers))
            .collect();
        let own = nth - group.start;
        let mut taken: BTreeSet<u8> = given[..own].iter().flatten().copied().collect();
        if wanted.is_empty()
            || wanted
                .iter()
                .any(|number| !(1..=99).contains(number) || taken.contains(number))
            || own == 0 && !wanted.contains(&1)
        {
            return Err(BarRefusal::EndingNumbers);
        }
        taken.extend(&wanted);
        given[own] = wanted;

        let mut held = given.concat();
        held.sort_unstable();
        if !held.iter().copied().eq((1..=u8::MAX).take(held.len())) {
            for later in &mut given[own + 1..] {
                let free: Vec<u8> = (1..=99)
                    .filter(|number| !taken.contains(number))
                    .take(later.len())
                    .collect();
                if free.len() < later.len() {
                    return Err(BarRefusal::EndingNumbers);
                }
                taken.extend(&free);
                *later = free;
            }
        }
        let highest = given.iter().flatten().copied().max().unwrap_or(1);

        let staves = || self.score.parts.iter().flat_map(|part| &part.staves);
        // Every bracket of the group is written whole on every staff, since a
        // file can have them on some alone, and a start without its stop runs
        // on. `open` holds those that nothing stops.
        let mut added = Vec::new();
        let mut open = Vec::new();
        let mut cuts = Vec::new();
        for (ending, numbers) in endings[group].iter().zip(given) {
            let end = ending.end;
            // How the bracket stops, where its sign changes.
            let mut changed = None;
            // A sign past the start of a later section is that one's, which an
            // ending that is never closed runs into.
            let later = staves().any(|staff| {
                staff.measures[ending.start + 1..=end]
                    .iter()
                    .any(|bar| bar.left_barline == Some(Barline::RepeatStart))
            });
            // An ending with words for numbers keeps its signs.
            if !numbers.is_empty() && !later {
                let closes = repeats(&numbers, highest);
                let closed = self.closes_repeat(end);
                // A repeat sign inside the bracket is not the one it closes
                // with.
                let inside = ending.stop.is_some_and(|stop| stop > end);
                if closes && !closed {
                    for staff in staves() {
                        set_right(&mut edit.commands, &staff.measures[end], Barline::RepeatEnd);
                    }
                    changed = Some(EndingStop::Hooked);
                    cuts.push(end + 1);
                } else if closed && !closes && !inside {
                    let plain = if end + 1 == len {
                        Barline::Final
                    } else {
                        Barline::Regular
                    };
                    for staff in staves() {
                        let bar = &staff.measures[end];
                        if bar.right_barline == Barline::RepeatEnd {
                            set_right(&mut edit.commands, bar, plain);
                        }
                    }
                    changed = Some(EndingStop::Open);
                }
                // The numbers say how often the repeat plays.
                if closes && closed {
                    edit.commands.extend(
                        staves()
                            .map(|staff| &staff.measures[end])
                            .filter(|bar| bar.repeat_times.is_some())
                            .map(|bar| Command::SetRepeatTimes {
                                measure: bar.id,
                                times: None,
                            }),
                    );
                }
            }
            let stop = changed.or_else(|| {
                let at = ending.stop?;
                staves().find_map(|staff| staff.measures[at].ending_stop)
            });
            match stop {
                Some(stop) => {
                    let last = ending.stop.unwrap_or(end);
                    added.push((ending.start..last + 1, numbers, stop));
                }
                None => open.push((ending.start, numbers)),
            }
        }
        edit.commands.extend(self.write_endings(&[], &added));
        for (at, numbers) in open {
            for staff in staves() {
                let bar = &staff.measures[at];
                if bar.ending_start.as_ref() != Some(&numbers) {
                    edit.commands.push(Command::SetEnding {
                        measure: bar.id,
                        start: Some(numbers.clone()),
                        stop: bar.ending_stop,
                    });
                }
            }
        }
        edit.commands.extend(self.split_rests(&cuts));
        Ok(edit)
    }

    /// From the first part `range` takes staves of to the last, those not
    /// shown between them included; `None` where it takes one part only.
    fn bracketed_parts(&self, range: &BarRange) -> Option<Range<usize>> {
        let rows = self.rows(range);
        let (first, last) = (rows.first()?.0, rows.last()?.0);
        (first < last).then_some(first..last + 1)
    }

    /// The one command that makes `change` to the brackets, where `offered`
    /// has it for the parts of `range`.
    fn write_groups(
        &self,
        range: &BarRange,
        change: BarChange,
        offered: Option<StaffBracket>,
    ) -> Vec<Command> {
        let Some((offered, parts)) = offered.zip(self.bracketed_parts(range)) else {
            return Vec::new();
        };
        let held = group_over(&self.score.groups, &parts);
        let mut after = self.score.clone();
        match change {
            BarChange::StaffBracket(symbol) if symbol != GroupSymbol::None => {
                if let Some(at) = held
                    && after.groups[at].symbol == symbol
                {
                    after.groups.remove(at);
                } else {
                    match held {
                        Some(at) => after.groups[at].symbol = symbol,
                        None => {
                            let voices = parts.clone().all(|at| {
                                rules::instrument_of(&self.score, at).is_some_and(|instrument| {
                                    instrument.row().family == Family::Voices
                                })
                            });
                            after.groups.push(PartGroup {
                                first: parts.start,
                                end: parts.end,
                                symbol,
                                barline: symbol != GroupSymbol::Line && !voices,
                                ..PartGroup::default()
                            });
                        }
                    }
                    // The page would draw two signs that cross in one place.
                    after.groups.retain(|group| {
                        let (first, end) = (group.first, group.end);
                        let crosses = first < parts.start && parts.start < end && end < parts.end
                            || parts.start < first && first < parts.end && parts.end < end;
                        group.symbol == GroupSymbol::None || !crosses
                    });
                }
                after
                    .groups
                    .sort_by_key(|group| (group.first, Reverse(group.end)));
            }
            BarChange::BarlinesThrough => {
                let Some(at) = held.filter(|_| offered.through.is_some()) else {
                    return Vec::new();
                };
                after.groups[at].barline = !after.groups[at].barline;
            }
            BarChange::AutoBrackets => {
                let Some(groups) = rules::reset(&self.score) else {
                    return Vec::new();
                };
                after.groups = groups;
            }
            _ => return Vec::new(),
        }
        after.assign_ids();
        vec![between(&self.score, &after)]
    }

    /// What applies to the bars `range` covers, or `None` where the pages draw
    /// none of it or the staves differ in length.
    pub fn bar_marks(&self, range: &BarRange) -> Option<BarMarks> {
        let span = self.span(range)?;
        self.even_len()?;
        Some(self.marks_of(range, &span))
    }

    /// Barlines, repeats, endings and the metre are read from the top staff
    /// shown, as the engraver reads endings and repeat counts; the clef and key
    /// from the selected staves. `range` must be drawn and `span` within every
    /// staff.
    fn marks_of(&self, range: &BarRange, span: &Range<usize>) -> BarMarks {
        let (part, staff) = self.rows(&BarRange {
            stack: true,
            ..*range
        })[0];
        let measures = &self.score.parts[part].staves[staff].measures;
        let (first, last) = (&measures[span.start], &measures[span.end - 1]);
        let closes = last.right_barline == Barline::RepeatEnd;
        // The numbers of the endings say how often a repeat with them plays.
        let endings = self.endings(measures.len());
        let in_ending = closes
            && endings
                .iter()
                .any(|ending| (ending.start..=ending.end).contains(&(span.end - 1)));
        // A sign inside means another section repeats, not these bars as one.
        let split = measures[span.clone()].windows(2).any(|pair| {
            pair[0].right_barline == Barline::RepeatEnd
                || pair[1].left_barline == Some(Barline::RepeatStart)
        });
        // The numbers of the one bracket that runs over exactly these bars.
        let bracket = first.ending_start.as_ref().filter(|_| {
            let bars = &measures[span.clone()];
            last.ending_stop.is_some()
                && bars[..bars.len() - 1]
                    .iter()
                    .all(|bar| bar.ending_stop.is_none())
                && bars[1..].iter().all(|bar| bar.ending_start.is_none())
        });
        let next = bracket
            .filter(|numbers| !numbers.contains(&1))
            .and_then(|numbers| numbers.iter().copied().min());
        let metre = (*span == (0..1)).then(|| self.first_metre()).flatten();
        let opening = self.break_at(span.start);
        let starts = self.system_starts();
        // The systems of the first and the last selected bar.
        let first_line = starts.iter().rposition(|&at| at <= span.start);
        let last_line = starts.iter().rposition(|&at| at < span.end);
        let top = self.rows(range).first().map(|&(part, _)| part);
        let mut styles = self.rows(range).into_iter().flat_map(|(part, staff)| {
            let bars = &self.score.parts[part].staves[staff].measures[span.clone()];
            bars.iter().map(|bar| bar.style)
        });
        let style = styles
            .next()
            .flatten()
            .filter(|&first| styles.all(|style| style == Some(first)));
        let staff_bracket = self.bracketed_parts(range).map(|parts| {
            let groups = &self.score.groups;
            let held = group_over(groups, &parts).map(|at| &groups[at]);
            // Barlines through a larger group join these staves already.
            let joined = groups.iter().any(|group| {
                group.barline
                    && group.first <= parts.start
                    && group.end >= parts.end
                    && group.len() > parts.len()
            });
            StaffBracket {
                symbol: held.map(|group| group.symbol),
                through: held.filter(|_| !joined).map(|group| group.barline),
                automatic: rules::reset(&self.score).is_none(),
            }
        });
        BarMarks {
            staff_bracket,
            style,
            ending: ending_over(&endings, span).map(|nth| endings[nth].numbers.to_vec()),
            instrument: top.and_then(|part| playing(&self.score, part, span.start)),
            takes_instrument: top.is_some(),
            takes_previous: last_line.is_some_and(|nth| nth > 0),
            takes_next: first_line
                .is_some_and(|nth| starts[nth] != span.start && nth + 1 < starts.len()),
            // Not between two page breaks alone, where nothing could be taken off.
            one_system: self.stands_apart(span) && !self.release(span).is_empty(),
            system_break: opening == Some(Break::System),
            page_break: opening == Some(Break::Page),
            takes_break: span.start > 0,
            clears_breaks: !self.write_breaks(span.clone(), None).is_empty(),
            takes_pickup: metre.is_some(),
            pickup: metre.and_then(|metre| {
                let length = self.bar_end(0);
                let value = filled_value(length, &TimeSignature::new(4, 4));
                match value.filter(|_| length < metre)? {
                    Duration::Written { value, dots, .. } => Some((value, dots)),
                    _ => None,
                }
            }),
            barline: last.right_barline,
            repeat: closes
                && !split
                && (span.start == 0 || first.left_barline == Some(Barline::RepeatStart)),
            first_ending: bracket.is_some_and(|numbers| numbers.contains(&1)),
            next_ending: next.is_some(),
            next_number: next.unwrap_or_else(|| {
                self.before_next(&endings, span.start)
                    .map_or(2, |before| number_after(&endings, before))
            }),
            times: (closes && !in_ending).then(|| last.repeat_times.unwrap_or(2)),
            clef: self.shared_clef(range, span.start),
            takes_clef: !self.pitched_rows(range, span).is_empty(),
            key: self
                .key_staff(range, span.start)
                .and_then(|(part, staff)| Some(self.in_force(part, staff, span.start)?.key)),
            time: self
                .in_force(part, staff, span.start)
                .map_or_else(|| TimeSignature::new(4, 4), |force| force.time),
        }
    }

    /// The staves whose breaks the shown view writes and reads: in the score
    /// view every one, also of a part its list leaves out.
    pub(super) fn break_staves(&self) -> impl Iterator<Item = &Staff> {
        self.score
            .parts
            .iter()
            .filter(move |part| match self.view {
                View::Score => true,
                View::Part(id) => part.id == id,
            })
            .flat_map(|part| &part.staves)
    }

    /// The field of `bar` the shown view keeps its break in.
    pub(super) fn break_field(&self, bar: &Measure) -> Option<Break> {
        match self.view {
            View::Score => bar.system_break,
            View::Part(_) => bar.part_break,
        }
    }

    /// The staff size that starts a page at the measure `at` in the shown view:
    /// the first one in the range the engraver takes, in score order. Only the
    /// score view reads sizes.
    pub(super) fn size_at(&self, at: usize) -> Option<u16> {
        if self.view != View::Score {
            return None;
        }
        self.break_staves()
            .find_map(|staff| staff.measures.get(at)?.page_size())
    }

    /// The break the measure `at` starts with in the shown view, any staff
    /// counting and a page before a system, as the engraver reads it.
    pub(super) fn break_at(&self, at: usize) -> Option<Break> {
        if self.size_at(at).is_some() {
            return Some(Break::Page);
        }
        self.break_staves()
            .filter_map(|staff| staff.measures.get(at))
            .map(|bar| self.break_field(bar))
            .fold(None, stronger)
    }

    /// What makes the shown view hold what `plan` says of each measure it
    /// names, which must be within every staff.
    pub(super) fn write_layouts(&self, plan: &BTreeMap<usize, Wanted>) -> Vec<Command> {
        let mut commands = Vec::new();
        for staff in self.break_staves() {
            for (&at, wanted) in plan {
                let bar = &staff.measures[at];
                let (system_break, part_break, staff_size) = match self.view {
                    View::Score => (
                        wanted.kind,
                        bar.part_break,
                        wanted.size.unwrap_or(bar.staff_size),
                    ),
                    View::Part(_) => (bar.system_break, wanted.kind, bar.staff_size),
                };
                if (system_break, part_break, staff_size)
                    != (bar.system_break, bar.part_break, bar.staff_size)
                {
                    commands.push(Command::SetMeasureLayout {
                        measure: bar.id,
                        system_break,
                        part_break,
                        staff_size,
                    });
                }
            }
        }
        commands
    }

    /// What makes the shown view's break of each measure of `span` read `kind`.
    /// In the score view a staff size goes too, since it would still start a
    /// page, but for the first bar's, which is the opening page's.
    fn write_breaks(&self, span: Range<usize>, kind: Option<Break>) -> Vec<Command> {
        let plan = span
            .map(|at| {
                let size = (at > 0).then_some(None);
                (at, Wanted { kind, size })
            })
            .collect();
        self.write_layouts(&plan)
    }

    /// The shortest metre of the first bar on any staff, which a pickup has to
    /// be shorter than; `None` where a staff is in free time.
    fn first_metre(&self) -> Option<Beats> {
        let mut shortest: Option<Beats> = None;
        for (part, held) in self.score.parts.iter().enumerate() {
            for staff in 0..held.staves.len() {
                let time = self.in_force(part, staff, 0)?.time;
                if matches!(time, TimeSignature::Free) {
                    return None;
                }
                let length = time.measure_length();
                shortest = Some(shortest.map_or(length, |held| held.min(length)));
            }
        }
        shortest
    }

    /// What makes the first bar as long as `pickup` on every staff, numbered 0
    /// with the bars after it counted on from there, or with `None` a full bar
    /// numbered 1 again. Silent voices are written anew; where there are notes
    /// the bar only grows, by rests before them.
    fn write_pickup(&self, pickup: Option<(NoteValue, u8)>) -> Result<Vec<Command>, BarRefusal> {
        let Some(metre) = self.first_metre() else {
            return Ok(Vec::new());
        };
        let short = match pickup {
            Some((value, dots)) => {
                let length = Duration::dotted(value, dots).whole_notes(&TimeSignature::new(4, 4));
                if length >= metre {
                    return Ok(Vec::new());
                }
                Some(length)
            }
            None => None,
        };
        let numbers: Vec<u32> = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .next()
            .map_or_else(Vec::new, |staff| {
                staff.measures.iter().map(|bar| bar.number).collect()
            });
        let current = self.bar_end(0);
        // A full bar that was never a pickup stays as it is written.
        if short.is_none() && current >= metre && numbers[0] != 0 {
            return Ok(Vec::new());
        }
        let noted = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures[0].voices)
            .flat_map(|voice| &voice.events)
            .any(|event| matches!(event, Event::Chord(_)));
        if noted && short.is_some_and(|length| length < current) {
            return Err(BarRefusal::HasNotes);
        }

        let mut commands = Vec::new();
        for (part, held) in self.score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let bar = &held.measures[0];
                let Some(InForce { time, .. }) = self.in_force(part, staff, 0) else {
                    continue;
                };
                let full = time.measure_length();
                let length = short.unwrap_or(full);
                let mut voices = bar.voices.clone();
                if voices.is_empty() {
                    voices.push(Voice::new(1));
                }
                for voice in &mut voices {
                    let sounds = voice
                        .events
                        .iter()
                        .any(|event| matches!(event, Event::Chord(_)));
                    // Spelled as the end of a full bar, where a pickup's beats
                    // stand.
                    let spelled = if sounds {
                        if length <= current {
                            continue;
                        }
                        written_rests(&time, full - length, length - current)
                    } else if short.is_none() {
                        Some(vec![Duration::Measure])
                    } else {
                        written_rests(&time, full - length, length)
                    };
                    // A tuplet can leave a gap that no written rest fills.
                    let Some(spelled) = spelled else {
                        return Ok(Vec::new());
                    };
                    let mut rests: Vec<Rest> = spelled.into_iter().map(Rest::new).collect();
                    if sounds {
                        let before = rests.into_iter().map(Event::Rest);
                        voice.events.splice(0..0, before);
                        continue;
                    }
                    if voice.events.len() == rests.len()
                        && voice
                            .events
                            .iter()
                            .zip(&rests)
                            .all(|(event, rest)| event.duration() == rest.duration)
                    {
                        continue;
                    }

                    // What the old rests carried goes on the first new one, a
                    // mark keeping its moment where the bar still has it.
                    let mut onset = Beats::default();
                    let mut directions = Vec::new();
                    for event in &voice.events {
                        let carried = event.directions().to_vec();
                        directions.extend(rehomed(carried, onset, Beats::default()));
                        onset += event.whole_notes(&time);
                    }
                    for direction in &mut directions {
                        if direction.offset >= length {
                            direction.offset = Beats::default();
                        }
                    }
                    let hidden = !voice.events.is_empty()
                        && voice
                            .events
                            .iter()
                            .all(|event| matches!(event, Event::Rest(rest) if !rest.visible));
                    for (rest, old) in rests.iter_mut().zip(&voice.events) {
                        // Curves and lines stay on a rest that keeps its id.
                        rest.id = old.id();
                    }
                    for rest in &mut rests {
                        rest.visible = !hidden;
                    }
                    if let Some(first) = rests.first_mut() {
                        first.directions = directions;
                        first.clef_change = voice.events.iter().rev().find_map(Event::clef_change);
                        first.fermata = voice.events.iter().find_map(Event::fermata);
                    }
                    voice.events = rests.into_iter().map(Event::Rest).collect();
                }
                if voices != bar.voices {
                    let kept: HashSet<Id> = voices
                        .iter()
                        .flat_map(|voice| &voice.events)
                        .flat_map(Event::ids)
                        .collect();
                    let gone: HashSet<Id> = bar
                        .voices
                        .iter()
                        .flat_map(|voice| &voice.events)
                        .flat_map(Event::ids)
                        .filter(|id| !kept.contains(id))
                        .collect();
                    commands.extend(
                        self.score.parts[part]
                            .spanners
                            .iter()
                            .filter(|line| gone.contains(&line.from) || gone.contains(&line.to))
                            .map(|line| Command::RemoveSpanner { id: line.id }),
                    );
                    commands.push(Command::SetVoices {
                        measure: bar.id,
                        voices,
                    });
                }
            }
        }
        // A declared rest cannot begin on a bar of written rests.
        if short.is_some() {
            commands.extend(self.split_rests(&[1]));
            commands.extend(
                self.score
                    .parts
                    .iter()
                    .flat_map(|part| &part.staves)
                    .filter(|staff| staff.measures[0].multiple_rest.is_some())
                    .map(|staff| Command::SetMultipleRest {
                        measure: staff.measures[0].id,
                        count: None,
                    }),
            );
        }

        let number = u32::from(short.is_none());
        if numbers[0] != number {
            commands.extend(
                self.score
                    .parts
                    .iter()
                    .flat_map(|part| &part.staves)
                    .map(|staff| Command::SetMeasureNumber {
                        measure: staff.measures[0].id,
                        number,
                    }),
            );
            // The bars after follow on, unless the source counts anew right
            // there, and up to where it next does.
            if numbers.get(1).is_some_and(|&next| next >= numbers[0]) {
                let by = i64::from(number) + 1 - i64::from(numbers[1]);
                let stop = (2..numbers.len())
                    .find(|&bar| numbers[bar] < numbers[bar - 1])
                    .unwrap_or(numbers.len());
                if by != 0
                    && let Ok(by) = i32::try_from(by)
                {
                    commands.push(Command::ShiftMeasureNumbers {
                        from: 1,
                        to: stop,
                        by,
                    });
                }
            }
        }
        Ok(commands)
    }

    /// The staff a key is chosen for: the first selected one that takes a key,
    /// or else the first of the score. A percussion staff takes none.
    fn key_staff(&self, range: &BarRange, at: usize) -> Option<(usize, usize)> {
        // Staves take a key where they take a clef.
        let selected = self.clef_rows(range, at).first().map(|&(row, _)| row);
        selected.or_else(|| self.key_rows(at).first().copied())
    }

    /// Every staff of the score that takes a key at the measure `at`, shown or
    /// not.
    fn key_rows(&self, at: usize) -> Vec<(usize, usize)> {
        self.score
            .parts
            .iter()
            .enumerate()
            .flat_map(|(part, held)| (0..held.staves.len()).map(move |staff| (part, staff)))
            .filter(|&(part, staff)| {
                self.clef_at(part, staff, at, Beats::default())
                    .is_some_and(|clef| clef.shape != ClefShape::Percussion)
            })
            .collect()
    }

    /// The selected staves that take a clef, each with the one it has at the
    /// start of the measure `at`. A percussion staff takes none.
    fn clef_rows(&self, range: &BarRange, at: usize) -> Vec<((usize, usize), Clef)> {
        self.rows(range)
            .into_iter()
            .filter_map(|(part, staff)| {
                let clef = self.clef_at(part, staff, at, Beats::default())?;
                (clef.shape != ClefShape::Percussion).then_some(((part, staff), clef))
            })
            .collect()
    }

    /// The selected staves that have a bar of `span` with no drums in it. The
    /// bars that read drums keep their clefs.
    fn pitched_rows(&self, range: &BarRange, span: &Range<usize>) -> Vec<(usize, usize)> {
        let mut rows = self.rows(range);
        rows.retain(|&(part, staff)| {
            let drums = self.score.parts[part].staves[staff].bars_reading_drums();
            span.clone().any(|bar| drums.get(bar) == Some(&false))
        });
        rows
    }

    /// The clef every selected staff that takes one has at the measure `at`.
    fn shared_clef(&self, range: &BarRange, at: usize) -> Option<Clef> {
        let rows = self.clef_rows(range, at);
        let (_, first) = *rows.first()?;
        rows.iter().all(|&(_, clef)| clef == first).then_some(first)
    }

    /// Writes what makes `clef` hold over the bars of `span`, or from its one
    /// bar up to the next clef change, which can lie inside a bar. `cuts`
    /// takes the measures a clef is newly written in.
    fn write_clef(
        &self,
        range: &BarRange,
        span: &Range<usize>,
        len: usize,
        clef: Clef,
        commands: &mut Vec<Command>,
        cuts: &mut Vec<usize>,
    ) {
        let a = span.start;
        let rows = self.pitched_rows(range, span);
        // What each staff has in force after the first bar, which a later bar
        // has to differ from to change it.
        let running: Vec<_> = rows
            .iter()
            .filter_map(|&(part, staff)| self.entering(part, staff, a + 1))
            .collect();
        let (end, onset) = range_end(span, len, |at| {
            rows.iter()
                .zip(&running)
                .filter_map(|(&(part, staff), force)| {
                    let bar = &self.score.parts[part].staves[staff].measures[at];
                    if bar
                        .attributes
                        .clef
                        .is_some_and(|stated| stated != force.clef)
                    {
                        return Some(Beats::default());
                    }
                    bar.clef_changes(&force.time)
                        .into_iter()
                        .find(|&(_, change)| change != force.clef)
                        .map(|(onset, _)| onset)
                })
                .min()
        });

        let mut written = BTreeSet::new();
        for &(part, staff) in &rows {
            let (Some(before), Some(after)) = (
                self.entering(part, staff, a),
                self.entering(part, staff, end),
            ) else {
                continue;
            };
            // The bar after the end too, which an end inside a bar can reach.
            let held = &self.score.parts[part].staves[staff].measures[a..len.min(end + 2)];
            let mut bars = held.to_vec();
            let over = end - a;
            for event in bars[..over]
                .iter_mut()
                .flat_map(|bar| &mut bar.voices)
                .flat_map(|voice| &mut voice.events)
            {
                *event.clef_change_mut() = None;
            }
            let opening = (a > 0).then_some(&before.clef);
            let field: ClefField = |attributes| &mut attributes.clef;
            if onset == Beats::default() {
                let changes = bars
                    .get(over)
                    .map_or_else(Vec::new, |bar| bar.clef_changes(&after.time));
                // A change on the bar's first note already says what it reads.
                let own = changes.first().is_some_and(|&(at, _)| at == onset);
                let restated = (!own).then_some(&after.clef);
                restate(&mut bars, over, &clef, opening, restated, field);
                // A change to the clef that now runs into it says nothing.
                if let Some(next) = bars.get_mut(over)
                    && next.attributes.clef.is_none()
                    && let Some(&(at, first)) = changes.first()
                    && first == clef
                {
                    let time = next.attributes.time.clone().unwrap_or(after.time);
                    clear_clef_changes(next, &time, at);
                }
            } else {
                restate(&mut bars[..over], over, &clef, opening, None, field);
                end_clef(&mut bars[over..], after, onset, clef);
            }

            // Bars that read drums stay as they are, since a clef written over
            // them would turn their notes, and the bar that follows one states
            // the chosen clef again.
            let drums = self.score.parts[part].staves[staff].bars_reading_drums();
            for (nth, bar) in bars.iter_mut().enumerate().take(over) {
                let at = a + nth;
                if drums[at] {
                    *bar = held[nth].clone();
                } else if nth > 0 && drums[at - 1] {
                    bar.attributes.clef = Some(clef);
                }
            }
            let beside = |at: usize| drums.get(at) == Some(&true);
            if over > 0
                && (beside(end) || beside(end - 1))
                && let Some(bar) = bars.get_mut(over)
            {
                bar.attributes.clef = held[over].attributes.clef;
            }

            clef_commands(held, &bars, a, before, commands, &mut written);
        }
        cuts.extend(written);
    }

    /// The clef in force where a note, chord, grace or rest stands, for a menu
    /// to tick, or `None` where [`Session::change_clef_at`] offers none there.
    pub fn clef_there(&self, id: Id) -> Option<Clef> {
        self.clef_spot(id).map(|(.., clef)| clef)
    }

    /// Writes what makes `clef` hold from a note, chord, grace or rest up to
    /// the next clef change of its staff, inside a bar or at a barline. The
    /// clef in force just before it takes off the change there. `None` where
    /// [`Session::clef_there`] is `clef` already or answers nothing.
    pub fn change_clef_at(&self, id: Id, clef: Clef) -> Option<Vec<Command>> {
        let (at, onset, was) = self.clef_spot(id)?;
        if clef.shape == ClefShape::Percussion || clef == was {
            return None;
        }
        let measures = &self.score.parts[at.part].staves[at.staff].measures;
        let entering = self.entering(at.part, at.staff, at.measure)?;
        let zero = Beats::default();
        let mut time = entering.time.clone();
        // The bars from the note's up to the one where the next change stands,
        // as they will be.
        let mut bars = Vec::new();
        for (index, held) in measures.iter().enumerate().skip(at.measure) {
            if let Some(stated) = &held.attributes.time {
                time = stated.clone();
            }
            let mut statements = held.clef_changes(&time);
            let mut bar = held.clone();
            if index == at.measure {
                // At the barline the bar's own clef is the note's, not one
                // before it.
                let start = held
                    .attributes
                    .clef
                    .filter(|_| onset > zero)
                    .unwrap_or(entering.clef);
                let before = statements
                    .iter()
                    .rev()
                    .find(|&&(here, _)| here < onset)
                    .map_or(start, |&(_, clef)| clef);
                let stated = (clef != before).then_some(clef);
                clear_clef_changes(&mut bar, &time, onset);
                if onset == zero {
                    // The first bar of the score states its own.
                    bar.attributes.clef = if index == 0 { Some(clef) } else { stated };
                } else {
                    *bar.voices[at.voice].events[at.event].clef_change_mut() = stated;
                }
                statements.retain(|&(here, _)| here > onset);
            } else if let Some(own) = held.attributes.clef
                && statements.first().is_none_or(|&(here, _)| here != zero)
            {
                statements.insert(0, (zero, own));
            }
            // A statement of the old clef would end the new one while saying
            // nothing. The first of another ends it, and goes if the new clef
            // says it already.
            let mut ended = false;
            for (here, stated) in statements {
                ended = stated != was;
                if !ended || stated == clef {
                    clear_clef_changes(&mut bar, &time, here);
                    if here == zero {
                        bar.attributes.clef = None;
                    }
                }
                if ended {
                    break;
                }
            }
            bars.push(bar);
            if ended {
                break;
            }
        }
        let mut commands = Vec::new();
        let mut written = BTreeSet::new();
        clef_commands(
            &measures[at.measure..at.measure + bars.len()],
            &bars,
            at.measure,
            entering,
            &mut commands,
            &mut written,
        );
        commands.extend(self.split_rests(&written.into_iter().collect::<Vec<_>>()));
        Some(commands)
    }

    /// The event a clef chosen at `id` is written on, how far into its measure
    /// that starts, and the clef in force there. A grace stands at its chord,
    /// whose clef change is drawn in front of it. `None` on a percussion staff
    /// and for what is drawn on another staff than its voice's: it reads that
    /// staff's clef, while a change written on it is its own staff's.
    fn clef_spot(&self, id: Id) -> Option<(EventAt, Beats, Clef)> {
        let (at, grace) = match self.score.locate(id)? {
            Located::Chord(at) | Located::Rest(at) | Located::Note { event: at, .. } => (at, None),
            Located::Grace { event, grace } | Located::GraceNote { event, grace, .. } => {
                (event, Some(grace))
            }
            _ => return None,
        };
        if let Event::Chord(chord) = self.score.event(at)? {
            let staves = self.score.parts[at.part].staves.len();
            // A shift that leaves the part is drawn as none.
            let moves = |shift: i8| {
                shift != 0
                    && at
                        .staff
                        .checked_add_signed(shift.into())
                        .is_some_and(|to| to < staves)
            };
            let own = grace.and_then(|grace| chord.graces.get(grace));
            if moves(chord.staff_shift) || own.is_some_and(|grace| moves(grace.staff_shift)) {
                return None;
            }
        }
        let onset = self.onset_of(at)?;
        let clef = self.clef_at(at.part, at.staff, at.measure, onset)?;
        (clef.shape != ClefShape::Percussion).then_some((at, onset, clef))
    }

    /// Writes what makes the key `chosen`, as the staff it is chosen for
    /// writes it in the first bar of `span`, hold over those bars, or from its
    /// one bar up to the next key change. What sounds there is one concert key,
    /// which each bar states as its instrument writes it. Every pitch stays, so
    /// the signs are written again. `cuts` takes the measures a key is newly
    /// written in.
    fn write_key(
        &self,
        range: &BarRange,
        span: &Range<usize>,
        len: usize,
        chosen: &Key,
        commands: &mut Vec<Command>,
        cuts: &mut Vec<usize>,
    ) {
        let a = span.start;
        let Some((reference, _)) = self.key_staff(range, a) else {
            return;
        };
        // Every staff that is pitched from here on, with the bars it is of
        // drums in and the first from here that it is not.
        let rows: Vec<((usize, usize), Vec<bool>, usize)> = self
            .score
            .parts
            .iter()
            .enumerate()
            .flat_map(|(part, held)| {
                held.staves
                    .iter()
                    .enumerate()
                    .filter_map(move |(staff, held)| {
                        let drums = held.drum_bars();
                        let first = (a..drums.len()).find(|&at| !drums[at])?;
                        Some(((part, staff), drums, first))
                    })
            })
            .collect();
        // What each bar of each part transposes by.
        let transposes: Vec<Vec<Transpose>> = self
            .score
            .parts
            .iter()
            .map(|part| {
                let all = part.transposes().into_iter();
                all.map(Option::unwrap_or_default).collect()
            })
            .collect();
        // Only the distance within the octave moves a key.
        let class = |part: usize, at: usize| transposes[part][at].chromatic.rem_euclid(12);
        let concert = transposes[reference][a].concert_key(chosen);
        // As for a clef: what each staff has in force after the first bar.
        let running: Vec<_> = rows
            .iter()
            .filter_map(|&((part, staff), _, first)| Some(self.in_force(part, staff, first)?.key))
            .collect();
        let (end, _) = range_end(span, len, |at| {
            rows.iter()
                .zip(&running)
                .any(|(&((part, staff), ref drums, first), force)| {
                    let bar = &self.score.parts[part].staves[staff].measures[at];
                    // The open key of a bar of drums is no change of key.
                    let stated = bar.attributes.key.as_ref().filter(|_| !drums[at]);
                    stated.is_some_and(|stated| {
                        if class(part, at) == class(part, first) {
                            return !stated.same_as(force);
                        }
                        // Another instrument writes the same key otherwise,
                        // which is no change of it.
                        let now = transposes[part][at].concert_key(stated);
                        let was = transposes[part][first].concert_key(force);
                        match (now.fifths(), was.fifths()) {
                            (Some(now), Some(was)) => (now - was).rem_euclid(12) != 0,
                            _ => !now.same_as(&was),
                        }
                    })
                })
                .then_some(Beats::default())
        });

        // The bars the change can reach, on every staff, as they will stand.
        let mut bars: Vec<Vec<Vec<Measure>>> = self
            .score
            .parts
            .iter()
            .map(|part| {
                part.staves
                    .iter()
                    .map(|staff| staff.measures[a..len.min(end + 1)].to_vec())
                    .collect()
            })
            .collect();
        let mut changed = BTreeSet::new();
        let mut written = BTreeSet::new();
        // The key of each bar of each staff that gets one, as it will stand.
        let mut keys: HashMap<(usize, usize), Vec<Key>> = HashMap::new();
        for &((part, staff), ref drums, _) in &rows {
            let Some(before) = self.entering(part, staff, a) else {
                continue;
            };
            // A bar that transposes as the reference did gets the chosen key
            // itself, which going through the concert key could turn into its
            // enharmonic twin.
            let mut wanted: Vec<Key> = (a..end)
                .map(|at| {
                    if drums[at] {
                        Key::default()
                    } else if class(part, at) == class(reference, a) {
                        chosen.clone()
                    } else {
                        transposes[part][at].written_key(&concert)
                    }
                })
                .collect();
            // A custom signature that a bar has already keeps the order its
            // signs are drawn in.
            let mut running = before.key.clone();
            let old = &self.score.parts[part].staves[staff].measures[a..];
            for (wanted, bar) in wanted.iter_mut().zip(old) {
                if let Some(key) = &bar.attributes.key {
                    running = key.clone();
                }
                if running.same_as(wanted) {
                    *wanted = running.clone();
                }
            }
            // The bar after the range keeps the key it had.
            if end < len {
                let Some(had) = self.in_force(part, staff, end) else {
                    continue;
                };
                wanted.push(had.key);
            }
            let new = &mut bars[part][staff];
            state_keys(new, (a > 0).then_some(&before.key), &wanted);
            // A run of drums states its open key at its head, whatever leads
            // into it now, and the bar after it its own, even where that is
            // the open one.
            for ((at, new), key) in (a..).zip(new.iter_mut()).zip(&wanted) {
                if drums[at] && (at == 0 || !drums[at - 1]) {
                    new.attributes.key = Some(Key::default());
                    new.attributes.key_hidden = true;
                } else if !drums[at] && at > 0 && drums[at - 1] {
                    new.attributes.key = Some(key.clone());
                }
            }

            let (_, measures) = sign_context(&self.score, part, staff);
            let mut new_key = before.key;
            for (at, ((old, _, _), new)) in (a..).zip(measures.skip(a).zip(new)) {
                if let Some(stated) = &new.attributes.key {
                    new_key = stated.clone();
                }
                if new.attributes.key != old.attributes.key {
                    new.attributes.key_hidden = drums[at] && new.attributes.key.is_some();
                    if new.attributes.key.is_some() {
                        written.insert(at);
                    }
                }
                keys.entry((part, staff)).or_default().push(new_key.clone());
            }
        }

        // The signs are written a part at a time, since a chord drawn on
        // another staff is read by that staff's key and notes.
        let form = self.quarter_form();
        for part in rows
            .iter()
            .map(|&((part, _), ..)| part)
            .collect::<BTreeSet<_>>()
        {
            let tied = self.score.parts[part].tied_to();
            let held: Vec<Vec<_>> = (0..bars[part].len())
                .map(|staff| {
                    let (_, measures) = sign_context(&self.score, part, staff);
                    measures.skip(a).take(bars[part][staff].len()).collect()
                })
                .collect();
            for nth in 0..held.first().map_or(0, Vec::len) {
                let new_keys: Vec<&Key> = held
                    .iter()
                    .enumerate()
                    .map(|(staff, old)| {
                        keys.get(&(part, staff))
                            .map_or(&old[nth].1, |keys| &keys[nth])
                    })
                    .collect();
                if held
                    .iter()
                    .zip(&new_keys)
                    .all(|(old, &new)| old[nth].1 == *new)
                {
                    continue;
                }
                let before = needed(
                    held.iter()
                        .map(|old| (old[nth].0, &old[nth].1, &old[nth].2)),
                    &tied,
                    form,
                );
                let now = needed(
                    bars[part]
                        .iter()
                        .zip(&held)
                        .zip(&new_keys)
                        .map(|((new, old), &key)| (&new[nth], key, &old[nth].2)),
                    &tied,
                    form,
                );
                for ((new, old), &key) in bars[part].iter_mut().zip(&held).zip(&new_keys) {
                    let new = &mut new[nth];
                    if old[nth].1 != *key
                        || notes_of(new).any(|note| before.get(&note.id) != now.get(&note.id))
                    {
                        resign(new, &before, &now);
                    }
                    if new != old[nth].0 {
                        changed.insert(nth);
                    }
                }
            }
        }
        for &((part, staff), ..) in &rows {
            let old = &self.score.parts[part].staves[staff].measures[a..];
            changed.extend(
                (0..)
                    .zip(old.iter().zip(&bars[part][staff]))
                    .filter(|(_, (old, new))| old != new)
                    .map(|(nth, _)| nth),
            );
        }

        let (Some(&first), Some(&last)) = (changed.first(), changed.last()) else {
            return;
        };
        for staff in bars.iter_mut().flatten() {
            staff.truncate(last + 1);
            staff.drain(..first);
        }
        // One command for the run, since one for each bar or note would walk the
        // score each time.
        commands.push(Command::ReplaceMeasures {
            at: a + first,
            removed: last + 1 - first,
            measures: bars,
            spanners: self
                .score
                .parts
                .iter()
                .map(|part| part.spanners.clone())
                .collect(),
        });
        cuts.extend(written);
    }

    /// The endings of the score in order, `len` being its measures.
    fn endings(&self, len: usize) -> Vec<Ending<'_>> {
        let staves = || self.score.parts.iter().flat_map(|part| &part.staves);
        let starts: Vec<(usize, &[u8])> = (0..len)
            .filter_map(|at| {
                let numbers =
                    staves().find_map(|staff| staff.measures[at].ending_start.as_deref())?;
                Some((at, numbers))
            })
            .collect();
        starts
            .iter()
            .enumerate()
            .map(|(nth, &(start, numbers))| {
                let limit = starts.get(nth + 1).map_or(len, |next| next.0) - 1;
                let stops =
                    |at: usize| staves().any(|staff| staff.measures[at].ending_stop.is_some());
                Ending {
                    start,
                    end: (start..=limit)
                        .find(|&at| stops(at) || self.closes_repeat(at))
                        .unwrap_or(limit),
                    stop: (start..=limit).find(|&at| stops(at)),
                    numbers,
                }
            })
            .collect()
    }

    /// The ending that one starting at the measure `at` would follow: it closes
    /// a repeat, or is itself a later ending that can come to.
    fn before_next<'a>(&self, endings: &'a [Ending<'a>], at: usize) -> Option<&'a Ending<'a>> {
        let nth = endings.iter().position(|ending| ending.end + 1 == at)?;
        let ending = &endings[nth];
        let later = !ending.numbers.contains(&1)
            && nth > 0
            && endings[nth - 1].end + 1 == ending.start
            && self.closes_repeat(endings[nth - 1].end);
        (later || self.closes_repeat(ending.end)).then_some(ending)
    }

    /// Whether a repeat closes on the measure at `at` on any staff.
    fn closes_repeat(&self, at: usize) -> bool {
        self.score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .any(|staff| staff.measures[at].right_barline == Barline::RepeatEnd)
    }

    /// Takes the marks of the `gone` endings off every staff and writes the
    /// `added` ones: their bars, numbers and how they stop.
    fn write_endings(
        &self,
        gone: &[&Ending],
        added: &[(Range<usize>, Vec<u8>, EndingStop)],
    ) -> Vec<Command> {
        let mut commands = Vec::new();
        for staff in self.score.parts.iter().flat_map(|part| &part.staves) {
            for (at, bar) in staff.measures.iter().enumerate() {
                let mut start = bar.ending_start.clone();
                let mut stop = bar.ending_stop;
                if gone.iter().any(|ending| ending.start == at) {
                    start = None;
                }
                if gone.iter().any(|ending| ending.stop == Some(at)) {
                    stop = None;
                }
                if let Some((span, numbers, kind)) =
                    added.iter().find(|(span, ..)| span.contains(&at))
                {
                    start = (at == span.start).then(|| numbers.clone());
                    stop = (at + 1 == span.end).then_some(*kind);
                }
                // One command for both, since it writes the two together.
                if start != bar.ending_start || stop != bar.ending_stop {
                    commands.push(Command::SetEnding {
                        measure: bar.id,
                        start,
                        stop,
                    });
                }
            }
        }
        commands
    }

    /// Splits in two each declared rest that runs over one of the measure
    /// indices `at`, given in ascending order.
    pub fn split_rests(&self, at: &[usize]) -> Vec<Command> {
        let staves = self.score.parts.iter().flat_map(|part| &part.staves);
        split_rests_in(staves, at)
    }
}

/// [`Session::split_rests`] for the rests of `staves` alone.
pub(crate) fn split_rests_in<'a>(
    staves: impl Iterator<Item = &'a Staff>,
    at: &[usize],
) -> Vec<Command> {
    let mut commands = Vec::new();
    for staff in staves {
        for (start, bar) in staff.measures.iter().enumerate() {
            let Some(count) = bar.multiple_rest else {
                continue;
            };
            let end = start + count as usize;
            let mut edges = vec![start];
            edges.extend(
                at.iter()
                    .copied()
                    .filter(|&cut| start < cut && cut < end && cut < staff.measures.len()),
            );
            if edges.len() == 1 {
                continue;
            }
            edges.push(end);
            // A piece of one bar keeps its count, since an empty measure is
            // silence only under one.
            commands.extend(edges.windows(2).map(|piece| Command::SetMultipleRest {
                measure: staff.measures[piece[0]].id,
                count: Some((piece[1] - piece[0]) as u32),
            }));
        }
    }
    commands
}

/// Writes the commands that make one staff's bars `held`, the first of them the
/// measure `at` inheriting `entering`, state their clefs as `new` does. A rest
/// loses its stated position where the clef it is read through changes.
/// `written` takes the measures a clef is newly written in.
fn clef_commands(
    held: &[Measure],
    new: &[Measure],
    at: usize,
    entering: InForce,
    commands: &mut Vec<Command>,
    written: &mut BTreeSet<usize>,
) {
    let (mut old_clef, mut new_clef) = (entering.clef, entering.clef);
    let mut time = entering.time;
    for (at, (old, new)) in (at..).zip(held.iter().zip(new)) {
        if let Some(stated) = &old.attributes.time {
            time = stated.clone();
        }
        if old.attributes != new.attributes {
            commands.push(Command::SetAttributes {
                measure: old.id,
                attributes: new.attributes.clone(),
            });
            if new.attributes.clef.is_some() && new.attributes.clef != old.attributes.clef {
                written.insert(at);
            }
        }
        let old_start = old.attributes.clef.unwrap_or(old_clef);
        let new_start = new.attributes.clef.unwrap_or(new_clef);
        let (old_changes, new_changes) = (old.clef_changes(&time), new.clef_changes(&time));
        for (old_voice, new_voice) in old.voices.iter().zip(&new.voices) {
            let mut onset = Beats::default();
            for (was, is) in old_voice.events.iter().zip(&new_voice.events) {
                if was.clef_change() != is.clef_change() {
                    commands.push(Command::SetClefChange {
                        event: was.id(),
                        clef: is.clef_change(),
                    });
                    if is.clef_change().is_some() {
                        written.insert(at);
                    }
                }
                // The source gave the height as a pitch, which another clef
                // would put somewhere else on the staff.
                if let Event::Rest(rest) = was
                    && rest.position.is_some()
                    && clef_from(old_start, &old_changes, onset)
                        != clef_from(new_start, &new_changes, onset)
                {
                    commands.push(Command::SetRestPosition {
                        rest: rest.id,
                        position: None,
                    });
                }
                onset += was.whole_notes(&time);
            }
        }
        old_clef = old_changes.last().map_or(old_start, |&(_, clef)| clef);
        new_clef = new_changes.last().map_or(new_start, |&(_, clef)| clef);
    }
}

/// The attribute [`restate`] writes for a clef.
type ClefField = fn(&mut MeasureAttributes) -> &mut Option<Clef>;

/// Where a clef, key or metre chosen for `span` stops holding: at its end, or
/// for a single bar at the first later change on any staff concerned, or else
/// at the end of the score. `change` answers how far into a measure that change
/// lies, or `None` where no staff changes there.
pub(super) fn range_end(
    span: &Range<usize>,
    len: usize,
    change: impl Fn(usize) -> Option<Beats>,
) -> (usize, Beats) {
    if span.len() > 1 {
        return (span.end, Beats::default());
    }
    (span.end..len)
        .find_map(|at| Some((at, change(at)?)))
        .unwrap_or((len, Beats::default()))
}

/// Rewrites what one staff's `bars` state, in one of their attributes, so that
/// `value` holds over the first `over` of them. The first states it unless
/// `before` is it already, and the others nothing. The bar after them, where
/// `bars` has one, states `after` if it states nothing of its own, and nothing
/// that `value` already says. `before` is `None` on the first bar of the score,
/// which states its own, and `after` where the next bar needs no statement.
pub(super) fn restate<T: Clone + PartialEq>(
    bars: &mut [Measure],
    over: usize,
    value: &T,
    before: Option<&T>,
    after: Option<&T>,
    field: fn(&mut MeasureAttributes) -> &mut Option<T>,
) {
    for (at, bar) in bars.iter_mut().take(over).enumerate() {
        *field(&mut bar.attributes) = (at == 0 && before != Some(value)).then(|| value.clone());
    }
    if let Some(next) = bars.get_mut(over) {
        let stated = field(&mut next.attributes);
        match stated {
            Some(own) if own == value => *stated = None,
            Some(_) => {}
            None => *stated = after.filter(|&after| after != value).cloned(),
        }
    }
}

/// Rewrites the key statements of one staff's `bars` so that each reads in its
/// key of `wanted`. A bar states its key where that differs from the one wanted
/// in the bar before, which for the first is `before`: `None` on the first bar
/// of the score, which states its own.
pub(super) fn state_keys(bars: &mut [Measure], before: Option<&Key>, wanted: &[Key]) {
    let mut running = before;
    for (bar, key) in bars.iter_mut().zip(wanted) {
        bar.attributes.key = (running != Some(key)).then(|| key.clone());
        running = Some(key);
    }
}

/// The measures of one bar of a part, top first, each with the key and metre in
/// force on its staff, as the signs of a bar are read.
pub(super) fn bar_staves<'a>(
    measures: &'a mut [Measure],
    force: impl IntoIterator<Item = (&'a Key, &'a TimeSignature)>,
) -> Vec<BarStaff<'a>> {
    measures
        .iter_mut()
        .zip(force)
        .enumerate()
        .map(|(staff, (measure, (key, time)))| BarStaff {
            staff,
            measure,
            key,
            time,
        })
        .collect()
}

/// What each note of one bar of a part needs printed, its staves given top
/// first with the key and metre in force on each.
pub(super) fn needed<'a>(
    staves: impl IntoIterator<Item = (&'a Measure, &'a Key, &'a TimeSignature)>,
    tied: &HashSet<Id>,
    form: QuarterForm,
) -> HashMap<Id, Option<Accidental>> {
    let (mut signed, force): (Vec<Measure>, Vec<_>) = staves
        .into_iter()
        .map(|(measure, key, time)| (measure.clone(), (key, time)))
        .unzip();
    write_bar_accidentals(&mut bar_staves(&mut signed, force), tied, form);
    signed
        .iter()
        .flat_map(notes_of)
        .map(|note| (note.id, note.accidental))
        .collect()
}

/// Writes the signs of a bar whose key or barlines changed, `before` holding
/// what each of its notes needed in the old bars and `now` what it needs in the
/// new. A note gets the sign it needs now. One that needs none keeps what is
/// printed, as a courtesy, unless it needed one before.
pub(super) fn resign(
    measure: &mut Measure,
    before: &HashMap<Id, Option<Accidental>>,
    now: &HashMap<Id, Option<Accidental>>,
) {
    for event in measure
        .voices
        .iter_mut()
        .flat_map(|voice| &mut voice.events)
    {
        let Event::Chord(chord) = event else {
            continue;
        };
        let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
        for note in graces.chain(&mut chord.notes) {
            let was = before.get(&note.id).copied().flatten();
            let is = now.get(&note.id).copied().flatten();
            // Parentheses mark a reminder, which a sign that is now needed or
            // gone is not.
            if was.is_some() != is.is_some() {
                note.accidental_parentheses = false;
            }
            if was.is_some() || is.is_some() {
                note.accidental = is;
            }
        }
    }
}

/// Ends `clef` at `onset` inside the first of `bars`, past which the staff
/// reads as it did; `entering` is what the bar inherited. A staff with no
/// change of its own at that moment has one written on the first event from
/// there on, or on the next bar where nothing starts that late.
fn end_clef(bars: &mut [Measure], entering: InForce, onset: Beats, clef: Clef) {
    let Some((bar, later)) = bars.split_first_mut() else {
        return;
    };
    let time = bar.attributes.time.clone().unwrap_or(entering.time);
    let start = bar.attributes.clef.unwrap_or(entering.clef);
    let was = clef_from(start, &bar.clef_changes(&time), onset);
    // What the bar states before that moment is inside the range.
    bar.attributes.clef = None;
    let mut next: Option<(Beats, usize, usize)> = None;
    for (voice, held) in bar.voices.iter_mut().enumerate() {
        let mut at = Beats::default();
        for (index, event) in held.events.iter_mut().enumerate() {
            if at < onset {
                *event.clef_change_mut() = None;
            } else if next.is_none_or(|(first, ..)| at < first) {
                next = Some((at, voice, index));
            }
            at += event.whole_notes(&time);
        }
    }
    let Some((at, voice, index)) = next else {
        // No note reads a clef between that moment and the barline.
        if let Some(following) = later.first() {
            let own = following
                .clef_changes(&time)
                .first()
                .is_some_and(|&(at, _)| at == Beats::default());
            let after = (!own).then_some(&was);
            let field: ClefField = |attributes| &mut attributes.clef;
            restate(later, 0, &clef, None, after, field);
        }
        return;
    };
    match bar.clef_changes(&time).iter().find(|(held, _)| *held == at) {
        // One that becomes what already runs into it says nothing.
        Some(&(_, stated)) if stated == clef => clear_clef_changes(bar, &time, at),
        Some(_) => {}
        None if was != clef => *bar.voices[voice].events[index].clef_change_mut() = Some(was),
        None => {}
    }
}

/// Takes the clef change off every event of `bar` that starts at `onset`.
fn clear_clef_changes(bar: &mut Measure, time: &TimeSignature, onset: Beats) {
    for voice in &mut bar.voices {
        let mut at = Beats::default();
        for event in &mut voice.events {
            if at == onset {
                *event.clef_change_mut() = None;
            }
            at += event.whole_notes(time);
        }
    }
}

/// The clef at `onset` of a bar that starts in `start` and holds `changes`.
pub(super) fn clef_from(start: Clef, changes: &[(Beats, Clef)], onset: Beats) -> Clef {
    changes
        .iter()
        .rev()
        .find(|(at, _)| *at <= onset)
        .map_or(start, |&(_, clef)| clef)
}

/// The indices of the group `endings[nth]` is in: a run of endings each
/// starting right after the one before, as playback reads them.
fn group_of(endings: &[Ending], nth: usize) -> Range<usize> {
    let follows = |next: usize| endings[next - 1].end + 1 == endings[next].start;
    let start = (1..=nth).rev().find(|&at| !follows(at)).unwrap_or(0);
    let end = (nth + 1..endings.len())
        .find(|&at| !follows(at))
        .unwrap_or(endings.len());
    start..end
}

/// The ending all the bars of `span` lie under.
fn ending_over(endings: &[Ending], span: &Range<usize>) -> Option<usize> {
    endings.iter().position(|ending| {
        ending.start <= span.start && span.end <= ending.stop.unwrap_or(ending.end) + 1
    })
}

/// The highest number of the group of `endings[nth]`, from its first ending to
/// that one; 1 where none of them has a number.
fn highest_up_to(endings: &[Ending], nth: usize) -> u8 {
    endings[group_of(endings, nth).start..=nth]
        .iter()
        .flat_map(|ending| ending.numbers)
        .copied()
        .max()
        .unwrap_or(1)
}

/// The number of the ending that comes after `ending`.
fn number_after(endings: &[Ending], ending: &Ending) -> u8 {
    let nth = endings.partition_point(|held| held.start < ending.start);
    highest_up_to(endings, nth).saturating_add(1)
}

/// Whether an ending of `numbers` goes back to the start of its repeat,
/// `highest` being the highest number of its group: it is played first, or a
/// pass after its own follows.
fn repeats(numbers: &[u8], highest: u8) -> bool {
    numbers.contains(&1) || numbers.iter().min().is_some_and(|&lowest| lowest < highest)
}

/// Writes the barline at the right of `bar`. A count of times says nothing once
/// the repeat it belongs to has gone, so it goes too.
fn set_right(commands: &mut Vec<Command>, bar: &Measure, barline: Barline) {
    commands.push(Command::SetRightBarline {
        measure: bar.id,
        barline,
    });
    if bar.right_barline == Barline::RepeatEnd && bar.repeat_times.is_some() {
        commands.push(Command::SetRepeatTimes {
            measure: bar.id,
            times: None,
        });
    }
}
