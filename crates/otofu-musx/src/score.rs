//! The score's skeleton: parts, staves, staff groups, measures, metres, keys
//! and clefs. Music comes later; every measure starts as one full-measure
//! rest, which is what Finale draws where a staff has nothing.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use otofu_model::{
    BarStyle, Barline, Beats, Clef, ClefShape, Duration, EndingStop, Event, GroupSymbol, Key,
    Measure, Part, PartGroup, Rest, Score, Staff, TimeSignature, TimeSymbol, Transpose, Voice,
};

use crate::MusxError;
use crate::enigma::{Element, Enigma};
use crate::instruments;
use crate::text;

/// Where a Finale staff lives in the model.
#[derive(Debug, Default)]
pub(crate) struct StaffMap {
    /// Finale staff number -> its place. Only the staves the score lists:
    /// the studio-view staff and any other staff are never in it.
    pub(crate) staves: HashMap<i32, StaffAddr>,
}

#[derive(Debug)]
pub(crate) struct StaffAddr {
    pub(crate) part: usize,
    pub(crate) staff: usize,
    /// One per measure: how this staff reads Finale's stored degrees there.
    pub(crate) spelling: Vec<Spelling>,
    /// One per measure: the clefs the measure changes to part-way through,
    /// as (EDU from the measure's start, clef).
    pub(crate) clef_changes: Vec<Vec<(i32, Clef)>>,
    /// The percussion map the staff reads its notes with, as the `cmper` of its
    /// `percussionNoteInfo` records. `None` on a pitched staff, and on one
    /// in percussion notation that names no map.
    pub(crate) drum_map: Option<i32>,
}

/// Finale stores pitch as degrees of the concert key. This is what turns them
/// into the staff's written pitch in one measure.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Spelling {
    /// The written tonic's letter (C = 0 ... B = 6), counted up from middle C
    /// and not reduced: a staff that transposes by more than an octave moves
    /// it past 7, which is what carries the octave.
    pub(crate) tonic: i32,
    /// The key the staff is written in.
    pub(crate) fifths: i8,
}

/// A staff's key-signature transposition, concert to written.
#[derive(Debug, Default, Clone, Copy)]
struct Transposition {
    /// Diatonic steps, written above concert when positive.
    interval: i32,
    /// Sharps added to the concert key.
    adjust: i32,
    /// Finale does not respell a key that would reach seven or more sharps or flats.
    keep_key: bool,
    /// The staff states a clef of its own for the written part.
    set_to_clef: bool,
}

impl Transposition {
    fn of(staff_spec: &Element) -> Self {
        let Some(transposition) = staff_spec.child("transposition") else {
            return Self::default();
        };
        let keysig = transposition.child("keysig");
        Self {
            interval: keysig
                .and_then(|keysig| keysig.small("interval"))
                .unwrap_or(0),
            adjust: keysig
                .and_then(|keysig| keysig.small("adjust"))
                .unwrap_or(0),
            keep_key: transposition.flag("noKeyOpt"),
            set_to_clef: transposition.flag("setToClef"),
        }
    }

    /// The written key for a concert key, and how many letters its tonic moves
    /// when the key had to be respelled.
    fn written_key(self, concert_fifths: i32) -> (i32, i32) {
        let written = concert_fifths + self.adjust;
        // A staff that does not transpose is written as the score states.
        if self.keep_key || (self.interval == 0 && self.adjust == 0) {
            (written, 0)
        } else if written >= 7 {
            // Sharps become flats and the tonic moves up a letter (G sharp to A flat).
            (written - 12, 1)
        } else if written <= -7 {
            (written + 12, -1)
        } else {
            (written, 0)
        }
    }

    /// Written to sounding, as the model keeps it.
    fn transpose(self) -> Option<Transpose> {
        // Semitones from concert to written. The product is exact for every
        // pair a transposing instrument gives.
        let semitones = 7 * self.adjust + 12 * (self.interval - 4 * self.adjust) / 7;
        let transpose = Transpose {
            chromatic: -(semitones % 12) as i8,
            diatonic: -(self.interval % 7) as i8,
            octave_change: -(semitones / 12) as i8,
        };
        (transpose != Transpose::default()).then_some(transpose)
    }
}

/// What every staff shares in one measure.
struct MeasureFacts {
    number: u32,
    time: TimeSignature,
    /// The concert key's place on the circle of fifths.
    fifths: i32,
    minor: bool,
    /// `showKey` says `ignoreKey`; `showTime` says `ignoreTime`, or `deltaTime`
    /// on a metre that is the one already in force.
    key_hidden: bool,
    time_hidden: bool,
    left_barline: Option<Barline>,
    right_barline: Barline,
    repeat_times: Option<u8>,
    ending_start: Option<Vec<u8>>,
    ending_stop: Option<EndingStop>,
    multiple_rest: Option<u32>,
}

/// What a staff style prints in slashes. Each end is a bar and a position in it.
struct Styled {
    from: (i32, i32),
    to: (i32, i32),
    style: BarStyle,
}

/// Builds the parts, staves, groups and measures. Returns [`MusxError::Empty`]
/// where there is no staff or no measure to build.
pub(crate) fn skeleton(enigma: &Enigma) -> Result<(Score, StaffMap), MusxError> {
    // The score's own staff list is the scroll view's (cmper 0).
    let staves: Vec<(i32, &Element)> = enigma
        .others_of("instUsed")
        .filter(|((cmper, _), _)| *cmper == 0)
        .filter_map(|(_, record)| record.small("inst"))
        .filter_map(|staff| Some((staff, enigma.other("staffSpec", staff, 0)?)))
        .collect();
    let measure_specs: Vec<(i32, &Element)> = enigma
        .others_of("measSpec")
        .filter(|((cmper, _), _)| *cmper > 0)
        .map(|((cmper, _), record)| (*cmper, record))
        .collect();
    if staves.is_empty() || measure_specs.is_empty() {
        return Err(MusxError::Empty);
    }

    let mut facts: Vec<MeasureFacts> = Vec::new();
    for &(cmper, spec) in &measure_specs {
        let time = metre(enigma, spec)
            .or_else(|| facts.last().map(|previous| previous.time.clone()))
            .unwrap_or_else(|| TimeSignature::new(4, 4));
        let (fifths, minor) = concert_key(spec);
        // `deltaTime` shows the metre only where it changes. Taken from the
        // reading of the name, not from a document or a file.
        let time_hidden = match spec.text_of("showTime") {
            Some("ignoreTime") => true,
            Some("deltaTime") => facts.last().is_some_and(|previous| previous.time == time),
            _ => false,
        };
        let backward_repeat = spec.flag("bacRepBar");
        facts.push(MeasureFacts {
            number: cmper as u32,
            time,
            fifths,
            minor,
            key_hidden: spec.text_of("showKey") == Some("ignoreKey"),
            time_hidden,
            left_barline: spec.flag("forRepBar").then_some(Barline::RepeatStart),
            // A measure without a barline has none drawn, as Finale's enum defaults.
            right_barline: if backward_repeat {
                Barline::RepeatEnd
            } else {
                match spec.text_of("barline") {
                    Some("double") => Barline::Double,
                    Some("final") => Barline::Final,
                    None => Barline::None,
                    Some(_) => Barline::Regular,
                }
            },
            // Without a trigger the repeat always jumps and `actuate` is no count.
            repeat_times: enigma
                .other("repeatBack", cmper, 0)
                .filter(|record| backward_repeat && record.text_of("trigger") == Some("untilPass"))
                .and_then(|record| u8::try_from(record.small("actuate")?).ok()),
            ending_start: None,
            ending_stop: None,
            // `nextMeas` is the measure after the run.
            multiple_rest: enigma
                .other("mmRest", cmper, 0)
                .and_then(|record| record.small("nextMeas"))
                .filter(|next| *next > cmper)
                .map(|next| (next - cmper) as u32),
        });
    }

    // An ending opens on the measure that holds its record and closes on the
    // last measure it covers: before the next ending, or one measure when the
    // record says to take no jump.
    let ending_starts: Vec<i32> = enigma
        .others_of("repeatEndingStart")
        .map(|((cmper, _), _)| *cmper)
        .collect();
    for (&(cmper, _), record) in enigma.others_of("repeatEndingStart") {
        let numbers: Vec<u8> = enigma
            .other("repeatPassList", cmper, 0)
            .into_iter()
            .flat_map(|list| list.children_named("act"))
            .filter_map(|act| u8::try_from(act.value()?).ok())
            .collect();
        let Some(first) = facts.iter().position(|fact| fact.number == cmper as u32) else {
            continue;
        };
        if numbers.is_empty() {
            continue;
        }
        facts[first].ending_start = Some(numbers);

        let action = record.text_of("action");
        let last = if action.is_none() {
            ending_starts
                .iter()
                .find(|&&next| next > cmper)
                .map_or(facts[facts.len() - 1].number as i32, |next| next - 1)
        } else {
            cmper
        };
        // A bracket that ends with a line closes the bar off, and one that
        // takes no jump is a last ending. Any other is hooked.
        let stop =
            if record.small("endLine").is_some_and(|line| line < 0) || action != Some("noJump") {
                EndingStop::Hooked
            } else {
                EndingStop::Open
            };
        if let Some(closing) = facts.iter_mut().find(|fact| fact.number == last as u32) {
            closing.ending_stop = Some(stop);
        }
    }

    // A multi-staff instrument is one part; any other staff is a part of its own.
    // Each member maps to its instrument's cmper and all its members.
    let mut instruments: HashMap<i32, (i32, Vec<i32>)> = HashMap::new();
    for (&(group, _), record) in enigma.others_of("multiStaffInstGroup") {
        let members: Vec<i32> = ["staffNum1", "staffNum2", "staffNum3"]
            .into_iter()
            .filter_map(|name| record.small(name))
            .collect();
        for &member in &members {
            instruments.insert(member, (group, members.clone()));
        }
    }
    let mut placed: HashSet<i32> = HashSet::new();
    let mut part_staves: Vec<Vec<(i32, &Element)>> = Vec::new();
    for &(cmper, _) in &staves {
        if placed.contains(&cmper) {
            continue;
        }
        let members: Vec<(i32, &Element)> = match instruments.get(&cmper) {
            Some((_, group)) => group
                .iter()
                .filter_map(|member| staves.iter().copied().find(|(staff, _)| staff == member))
                .collect(),
            None => staves
                .iter()
                .copied()
                .filter(|(staff, _)| *staff == cmper)
                .collect(),
        };
        placed.extend(members.iter().map(|(staff, _)| *staff));
        part_staves.push(members);
    }

    let clefs = clef_table(&enigma.options);
    let first_measure = measure_specs[0].0;
    let mut score = Score::new();
    let mut staff_map = StaffMap::default();
    for (part_index, members) in part_staves.iter().enumerate() {
        let mut part = Part {
            source_id: members[0].0.to_string(),
            ..Part::default()
        };
        // A multi-staff instrument is named by the staff group it points to,
        // any other part by its staff.
        let group = (members.len() > 1)
            .then(|| instruments.get(&members[0].0))
            .flatten()
            .and_then(|(group, _)| enigma.other("multiStaffGroupID", *group, 0))
            .and_then(|record| record.small("staffGroupID"))
            .and_then(|id| enigma.detail("staffGroup", (0, id, 0)));
        let (full, abbreviated, hidden) = if members.len() > 1 {
            group.map_or((None, None, false), |group| {
                (
                    group.small("fullID"),
                    group.small("abbrvID"),
                    group.flag("hideName"),
                )
            })
        } else {
            (
                members[0].1.small("fullName"),
                members[0].1.small("abbrvName"),
                members[0].1.flag("hideStfNameInScore"),
            )
        };
        part.name = full.and_then(|block| text::block_text(enigma, block));
        part.abbreviation = abbreviated.and_then(|block| text::block_text(enigma, block));
        part.print_name = !hidden;
        part.print_abbreviation = !hidden;
        // Staves of one part that name different ids say nothing certain.
        let uuid = members[0].1.text_of("instUuid");
        part.instrument = uuid
            .filter(|_| {
                members
                    .iter()
                    .all(|(_, spec)| spec.text_of("instUuid") == uuid)
            })
            .and_then(instruments::of);
        for (staff_index, &(cmper, spec)) in members.iter().enumerate() {
            let transposition = Transposition::of(spec);
            if staff_index == 0 {
                part.transpose = transposition.transpose();
            }

            let percussion = spec.text_of("notationStyle") == Some("percussion");
            let drum_map = percussion
                .then(|| enigma.other("drumStaff", cmper, 0)?.small("whichDrumLib"))
                .flatten()
                .filter(|map| *map != 0);
            let first_clef = if percussion {
                Clef::PERCUSSION
            } else {
                let clef_id = if transposition.set_to_clef {
                    spec.small("transposedClef").unwrap_or(0)
                } else {
                    enigma
                        .detail("gfhold", (cmper, first_measure, 0))
                        .and_then(|gfhold| clef_at_barline(enigma, gfhold))
                        .or_else(|| spec.small("defaultClef"))
                        .unwrap_or(0)
                };
                clefs.get(&clef_id).copied().unwrap_or(Clef::TREBLE)
            };
            // These staves read in one clef throughout: a percussion staff's,
            // and the written clef of a transposing staff, whatever the
            // concert staff changes to.
            let fixed_clef = percussion || transposition.set_to_clef;
            let mut clef_in_force = first_clef;

            // Only layer 1's counts: the model restyles a bar's first voice.
            let styled: Vec<Styled> = enigma
                .others_of("staffStyleAssign")
                .filter(|((staff, _), _)| *staff == cmper)
                .filter_map(|(_, assign)| {
                    let style = enigma.other("staffStyle", assign.small("style")?, 0)?;
                    // A style changes only what its mask names.
                    style.child("mask")?.child("altNotation")?;
                    if style.small("altLayer").unwrap_or(0) != 0 {
                        return None;
                    }
                    let bar_style = match style.text_of("altNotation")? {
                        "slashBeats" => BarStyle::Slashes,
                        "rhythmic" => BarStyle::Rhythm,
                        _ => return None,
                    };
                    Some(Styled {
                        from: (
                            assign.small("startMeas")?,
                            assign.small("startEdu").unwrap_or(0),
                        ),
                        to: (
                            assign.small("endMeas")?,
                            assign.small("endEdu").unwrap_or(i32::MAX),
                        ),
                        style: bar_style,
                    })
                })
                .collect();

            let mut measures = Vec::with_capacity(facts.len());
            let mut spelling = Vec::with_capacity(facts.len());
            let mut clef_changes = Vec::with_capacity(facts.len());
            let mut previous_key: Option<Key> = None;
            for (index, fact) in facts.iter().enumerate() {
                let (written, letter_shift) = transposition.written_key(fact.fifths);
                let key = Key::Fifths(written as i8);
                let concert_tonic =
                    (4 * fact.fifths - if fact.minor { 2 } else { 0 }).rem_euclid(7);
                spelling.push(Spelling {
                    tonic: concert_tonic + transposition.interval + letter_shift,
                    fifths: written as i8,
                });

                let gfhold = enigma.detail("gfhold", (cmper, fact.number as i32, 0));
                let mut measure = Measure::new(fact.number);
                // A measure that states no clef keeps the one in force.
                if index > 0
                    && !fixed_clef
                    && let Some(clef) = gfhold
                        .and_then(|gfhold| clef_at_barline(enigma, gfhold))
                        .map(|id| clefs.get(&id).copied().unwrap_or(Clef::TREBLE))
                    && clef != clef_in_force
                {
                    measure.attributes.clef = Some(clef);
                    clef_in_force = clef;
                }
                if index == 0 {
                    measure.attributes.clef = Some(first_clef);
                }
                // Changes part-way through the measure; a clef that is already
                // in force is no change.
                let mut changes = Vec::new();
                if !fixed_clef
                    && let Some(list) = gfhold.and_then(|gfhold| gfhold.small("clefListID"))
                {
                    for (_, record) in enigma
                        .others_of("clefEnum")
                        .filter(|((cmper, inci), _)| *cmper == list && *inci >= 1)
                    {
                        let (Some(id), Some(position)) =
                            (record.small("clef"), record.small("xEduPos"))
                        else {
                            continue;
                        };
                        let clef = clefs.get(&id).copied().unwrap_or(Clef::TREBLE);
                        if clef != clef_in_force {
                            changes.push((position, clef));
                            clef_in_force = clef;
                        }
                    }
                }
                clef_changes.push(changes);
                measure.left_barline = fact.left_barline;
                measure.right_barline = fact.right_barline;
                measure.repeat_times = fact.repeat_times;
                measure.ending_start = fact.ending_start.clone();
                measure.ending_stop = fact.ending_stop;
                measure.multiple_rest = fact.multiple_rest;
                // A bar has one style. Rhythm over part of a bar takes all of
                // it, but slashes do not: they would hide the notes beside them.
                let number = fact.number as i32;
                let length = fact.time.measure_length() * Beats::from_integer(4096);
                measure.style = styled
                    .iter()
                    .filter(|styled| {
                        let ((first, start), (last, end)) = (styled.from, styled.to);
                        let whole = (first < number || start <= 0)
                            && (last > number || Beats::from_integer(i64::from(end) + 1) >= length);
                        (first..=last).contains(&number)
                            && (whole || styled.style == BarStyle::Rhythm)
                    })
                    .map(|styled| styled.style)
                    .max_by_key(|style| *style == BarStyle::Rhythm);
                measure.attributes.time =
                    (index == 0 || facts[index - 1].time != fact.time).then(|| fact.time.clone());
                measure.attributes.key_hidden = fact.key_hidden || spec.flag("hideKeySigs");
                measure.attributes.time_hidden = fact.time_hidden || spec.flag("hideTimeSigs");
                // Finale reads a staff with a percussion map in C whatever the
                // key, so it has no signature to print.
                if drum_map.is_none() && previous_key.as_ref() != Some(&key) {
                    measure.attributes.key = Some(key.clone());
                    previous_key = Some(key);
                }
                measure.voices = vec![Voice {
                    number: 1,
                    events: vec![Event::Rest(Rest::new(Duration::Measure))],
                }];
                measures.push(measure);
            }

            staff_map.staves.insert(
                cmper,
                StaffAddr {
                    part: part_index,
                    staff: staff_index,
                    spelling,
                    clef_changes,
                    drum_map,
                },
            );
            part.staves.push(Staff::new(measures));
        }
        score.parts.push(part);
    }

    for (_, group) in enigma
        .details_of("staffGroup")
        .filter(|((cmper1, _, _), _)| *cmper1 == 0)
    {
        let (Some(first), Some(last)) = (
            group
                .small("startInst")
                .and_then(|staff| staff_map.staves.get(&staff)),
            group
                .small("endInst")
                .and_then(|staff| staff_map.staves.get(&staff)),
        ) else {
            continue;
        };
        // The engraver braces any part of two or more staves by itself, so a
        // group over exactly one multi-staff instrument would draw a second brace.
        let staves_of_part = score.parts[first.part].staves.len();
        if first.part == last.part
            && staves_of_part > 1
            && first.staff == 0
            && last.staff == staves_of_part - 1
        {
            continue;
        }
        let symbol = match group
            .child("bracket")
            .and_then(|bracket| bracket.small("id"))
        {
            Some(3) => GroupSymbol::Brace,
            Some(2 | 6 | 8) => GroupSymbol::Bracket,
            Some(1) => GroupSymbol::Line,
            _ => GroupSymbol::None,
        };
        // A group has no flag for a hidden name, so a hidden name is not kept.
        let hidden = group.flag("hideName");
        let name = |id: &str| {
            group
                .small(id)
                .filter(|_| !hidden)
                .and_then(|block| text::block_text(enigma, block))
        };
        score.groups.push(PartGroup {
            first: first.part,
            end: last.part + 1,
            symbol,
            name: name("fullID"),
            abbreviation: name("abbrvID"),
            barline: group.text_of("groupBarlineStyle") == Some("group"),
            ..PartGroup::default()
        });
    }
    // Outermost first where groups nest.
    score
        .groups
        .sort_by_key(|group| (group.first, Reverse(group.end)));

    Ok((score, staff_map))
}

/// The clef id a measure's `gfhold` states at its barline: its own, or the
/// first record of its clef list.
fn clef_at_barline(enigma: &Enigma, gfhold: &Element) -> Option<i32> {
    gfhold.small("clefID").or_else(|| {
        enigma
            .other("clefEnum", gfhold.small("clefListID")?, 0)?
            .small("clef")
    })
}

/// The printed metre of a measure, or `None` where the measure keeps the
/// previous one.
fn metre(enigma: &Enigma, spec: &Element) -> Option<TimeSignature> {
    let display = spec.flag("useDisplayTimesig");
    // A composite or altered-denominator metre is the printed one only while
    // the measure does not state a display metre of its own.
    if !display && spec.flag("altDenTsig") {
        return None;
    }
    let (beats, divbeat) = if display {
        (spec.small("dispBeats")?, spec.small("dispDivbeat")?)
    } else {
        (spec.small("beats")?, spec.small("divbeat")?)
    };
    if beats <= 0 || divbeat <= 0 {
        return None;
    }
    // A beat is `divbeat` EDU, 1024 to the quarter. A dotted beat counts in
    // threes: two dotted quarters are 6/8, one dotted half is 3/4.
    let dotted = divbeat % 3 == 0;
    let beat_type = u8::try_from(if dotted { 12288 } else { 4096 } / divbeat)
        .ok()
        .filter(|beat_type| *beat_type > 0)?;
    let groups: Vec<u8> = if !display && spec.flag("altNumTsig") {
        // `beats` names a list of the numerator's addends.
        enigma
            .other("timeUpper", beats, 0)?
            .children_named("tudata")
            .filter_map(|data| u8::try_from(data.small("integer")?).ok())
            .collect()
    } else {
        vec![u8::try_from(if dotted { beats * 3 } else { beats }).ok()?]
    };
    if groups.is_empty() {
        return None;
    }
    let symbol = match (groups.as_slice(), beat_type) {
        _ if !spec.flag("abbrvTime") => TimeSymbol::Numeric,
        ([4], 4) => TimeSymbol::Common,
        ([2], 2) => TimeSymbol::Cut,
        _ => TimeSymbol::Numeric,
    };
    Some(TimeSignature::grouped(groups, beat_type).with_symbol(symbol))
}

/// A measure's concert key: its place on the circle of fifths, and whether
/// it is minor. An absent signature is C major.
fn concert_key(spec: &Element) -> (i32, bool) {
    let key = spec
        .child("keySig")
        .and_then(|key_sig| key_sig.small("key"))
        .unwrap_or(0);
    // A key with bits 0xC000 set names its own accidentals; reading it as C
    // major is the nearest thing to it that is not wrong about every step.
    if key & 0xC000 != 0 {
        return (0, false);
    }
    // The high byte is the mode and the low byte a signed count of sharps.
    (i32::from(key as u8 as i8), (key >> 8) & 0xFF == 1)
}

/// `options/clefOptions`: clef index -> clef. A clef with no glyph or one
/// drawn as a shape (tablature) is left out, and its staff reads in treble.
fn clef_table(options: &Element) -> HashMap<i32, Clef> {
    let Some(clef_options) = options.child("clefOptions") else {
        return HashMap::new();
    };
    clef_options
        .children_named("clefDef")
        .filter_map(|def| {
            let index = def.attr("index")?.trim().parse().ok()?;
            if def.flag("isShape") || def.child("clefChar").is_none() {
                return None;
            }
            // `adjust` is the staff step of middle C and `clefYDisp` that of
            // the clef's reference line, both counted down from the top line.
            // Their difference, modulo a seventh, is the letter the clef names.
            let adjust = def.small("adjust").unwrap_or(0);
            let reference = def.small("clefYDisp").unwrap_or(0);
            let shape = match (reference - adjust).rem_euclid(7) {
                0 => ClefShape::C,
                3 => ClefShape::F,
                4 => ClefShape::G,
                6 => return Some((index, Clef::PERCUSSION)),
                _ => return None,
            };
            let line = u8::try_from((reference + 8).div_euclid(2) + 1)
                .ok()
                .filter(|line| (1..=5).contains(line))?;
            let clef = Clef {
                shape,
                line,
                octave_change: 0,
            };
            // The bottom line is the staff step 20 - adjust counted up from C0,
            // so what the shape and line do not account for is whole octaves.
            let octaves = (20 - adjust - clef.bottom_line_position()) / 7;
            Some((
                index,
                Clef {
                    octave_change: octaves as i8,
                    ..clef
                },
            ))
        })
        .collect()
}
