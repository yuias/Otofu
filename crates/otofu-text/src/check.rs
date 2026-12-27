//! What is wrong with the music of a score that is structurally sound, or
//! worth a second look.

use std::collections::{BTreeMap, HashMap, VecDeque};

use otofu_model::{
    Accidental, Barline, Beats, DirectionKind, Duration, Event, Hairpin, Id, Lyric, Measure,
    NotePlacement, Pitch, Placement, Score, Spanner, SpannerKind, Staff, Syllabic, TimeSignature,
};

use crate::finding::Finding;
use crate::place;

/// Checks the music of `score`. A finding about one bar says which; the order
/// is that of the bars, with what concerns a whole part last.
///
/// A score whose structure is broken is checked as far as its pieces can be
/// found.
pub fn check(score: &Score) -> Vec<Finding> {
    // Notes are found again by id, which a score built by hand may not have.
    let mut score = score.clone();
    score.assign_ids();

    let bars = Bars::read(&score);
    let notes = notes(&score, &bars);
    let mut findings = Vec::new();
    lengths(&score, &bars, &mut findings);
    tuplets(&score, &bars, &mut findings);
    ties(&score, &notes, &mut findings);
    lines(&score, &bars, &mut findings);
    words(&score, &bars, &mut findings);
    signs(&mut score, &notes, &mut findings);
    empty_parts(&score, &mut findings);
    findings.sort_by_key(|finding| finding.position.unwrap_or(usize::MAX));
    findings
}

/// What each bar of the score is measured by.
struct Bars {
    /// The metre in force, by part, staff and bar.
    metres: Vec<Vec<Vec<TimeSignature>>>,
    /// Where each bar starts, in whole notes from the start of the score.
    starts: Vec<Beats>,
}

impl Bars {
    fn read(score: &Score) -> Self {
        let metres: Vec<Vec<Vec<TimeSignature>>> = score
            .parts
            .iter()
            .map(|part| part.staves.iter().map(metres_of).collect())
            .collect();
        let mut starts = Vec::new();
        let mut at = Beats::from_integer(0);
        for index in 0..score.measure_count() {
            starts.push(at);
            at += bar_length(score, &metres, index);
        }
        Self { metres, starts }
    }
}

fn metres_of(staff: &Staff) -> Vec<TimeSignature> {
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

/// How long the bar at `index` is as written, which in a pickup or a split bar
/// is less than its metre. A bar overfilled by one voice counts as its metre,
/// so that the other voices still meet the bar after it.
fn bar_length(score: &Score, metres: &[Vec<Vec<TimeSignature>>], index: usize) -> Beats {
    let mut written = Beats::from_integer(0);
    let mut metre = None;
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            let Some(measure) = held.measures.get(index) else {
                continue;
            };
            let time = &metres[part][staff][index];
            metre.get_or_insert(time);
            written = written.max(written_length(measure, time).unwrap_or_default());
        }
    }
    let Some(time) = metre else {
        return written;
    };
    let zero = Beats::from_integer(0);
    match (written == zero, time.is_printed()) {
        (true, _) => time.measure_length(),
        (false, true) => written.min(time.measure_length()),
        (false, false) => written,
    }
}

/// The longest voice of a measure, leaving out those that only rest the whole
/// bar, whose length says nothing about it. `None` where no voice is left.
fn written_length(measure: &Measure, time: &TimeSignature) -> Option<Beats> {
    measure
        .voices
        .iter()
        .filter(|voice| {
            !voice.events.is_empty()
                && !voice
                    .events
                    .iter()
                    .all(|event| event.duration() == Duration::Measure)
        })
        .map(|voice| voice.length(time))
        .max()
}

fn has_chord(measure: &Measure) -> bool {
    measure
        .voices
        .iter()
        .flat_map(|voice| &voice.events)
        .any(|event| matches!(event, Event::Chord(_)))
}

/// The bars of a staff that a declared multi-bar rest stands for.
fn gathered(staff: &Staff) -> Vec<bool> {
    let mut until = 0;
    staff
        .measures
        .iter()
        .enumerate()
        .map(|(index, measure)| {
            if let Some(count) = measure.multiple_rest {
                until = until.max(index.saturating_add(count as usize));
            }
            index < until
        })
        .collect()
}

/// Whether the bar at `index` stands where music is rightly shorter than its
/// metre when all its staves are short alike: a pickup, the last bar, or a bar
/// beside a repeat sign, an ending or a double bar.
fn may_be_short(score: &Score, index: usize) -> bool {
    let section = |barline: Barline| {
        matches!(
            barline,
            Barline::Double | Barline::Final | Barline::RepeatStart | Barline::RepeatEnd
        )
    };
    let any = |at: Option<usize>, holds: &dyn Fn(&Measure) -> bool| {
        at.is_some_and(|at| {
            score
                .parts
                .iter()
                .flat_map(|part| &part.staves)
                .filter_map(|staff| staff.measures.get(at))
                .any(holds)
        })
    };
    let before = index.checked_sub(1);
    let here = Some(index);
    let after = Some(index + 1);
    index == 0
        || index + 1 == score.measure_count()
        || any(here, &|measure| {
            measure.left_barline.is_some_and(section)
                || section(measure.right_barline)
                || measure.ending_start.is_some()
                || measure.ending_stop.is_some()
        })
        || any(before, &|measure| {
            section(measure.right_barline) || measure.ending_stop.is_some()
        })
        || any(after, &|measure| {
            measure.left_barline.is_some_and(section) || measure.ending_start.is_some()
        })
}

/// A length counted in beats of the metre, as `2 1/2`.
fn mixed(length: Beats, time: &TimeSignature) -> String {
    let count = length * i64::from(time.beat_type().max(1));
    let (whole, rest) = (count.to_integer(), count.fract());
    let fraction = format!("{}/{}", rest.numer(), rest.denom());
    match (whole, *rest.numer()) {
        (_, 0) => whole.to_string(),
        (0, _) => fraction,
        _ => format!("{whole} {fraction}"),
    }
}

/// Whether a length is said in the singular: one beat or less.
fn one_beat(length: Beats, time: &TimeSignature) -> bool {
    length * i64::from(time.beat_type().max(1)) <= Beats::from_integer(1)
}

fn beats(length: Beats, time: &TimeSignature) -> String {
    let unit = match one_beat(length, time) {
        true => "beat",
        false => "beats",
    };
    format!("{} {unit}", mixed(length, time))
}

/// `bar-long`, `bar-short` and `voice-short`.
fn lengths(score: &Score, bars: &Bars, findings: &mut Vec<Finding>) {
    let gathered: Vec<Vec<Vec<bool>>> = score
        .parts
        .iter()
        .map(|part| part.staves.iter().map(gathered).collect())
        .collect();
    for index in 0..score.measure_count() {
        // Staves that are short, to be reported unless the whole bar is.
        let mut short = Vec::new();
        let mut alike: Vec<Beats> = Vec::new();
        for (part, held) in score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let Some(measure) = held.measures.get(index) else {
                    continue;
                };
                let time = &bars.metres[part][staff][index];
                if !time.is_printed() {
                    continue;
                }
                let metre = time.measure_length();
                let voices: Vec<(u8, Beats)> = measure
                    .voices
                    .iter()
                    .filter(|voice| !voice.events.is_empty())
                    .map(|voice| (voice.number, voice.length(time)))
                    .collect();
                for &(number, length) in &voices {
                    if length > metre {
                        let mut finding = Finding::error(
                            "bar-long",
                            format!(
                                "{} written, {} needed; {} too many",
                                beats(length, time),
                                mixed(metre, time),
                                beats(length - metre, time),
                            ),
                        )
                        .at_bar(score, index)
                        .on_staff(score, part, staff);
                        finding.voice = Some(place::voice_number(held, number));
                        finding.beat = Some(place::beat(metre, time));
                        findings.push(finding);
                    }
                }

                let Some(longest) = voices.iter().map(|&(_, length)| length).max() else {
                    continue;
                };
                if measure.hidden_in_source || gathered[part][staff][index] && !has_chord(measure) {
                    continue;
                }
                alike.extend(written_length(measure, time));
                if longest < metre {
                    short.push(
                        short_finding("bar-short", longest, time)
                            .at_bar(score, index)
                            .on_staff(score, part, staff),
                    );
                    continue;
                }
                for &(number, length) in &voices {
                    if length < metre {
                        let mut finding = short_finding("voice-short", length, time)
                            .at_bar(score, index)
                            .on_staff(score, part, staff);
                        finding.voice = Some(place::voice_number(held, number));
                        findings.push(finding);
                    }
                }
            }
        }
        let short_alike = alike.windows(2).all(|pair| pair[0] == pair[1]);
        if !(short_alike && may_be_short(score, index)) {
            findings.append(&mut short);
        }
    }
}

/// A voice that stops `length` into its bar: an error where it is the longest
/// of its staff, and a hint where another voice there fills the bar.
fn short_finding(code: &'static str, length: Beats, time: &TimeSignature) -> Finding {
    let metre = time.measure_length();
    let beat = place::beat(length, time);
    let written = format!(
        "{} written, {} needed",
        beats(length, time),
        mixed(metre, time)
    );
    let mut finding = match code {
        "bar-short" => {
            let missing = metre - length;
            let verb = match one_beat(missing, time) {
                true => "is",
                false => "are",
            };
            Finding::error(
                code,
                format!(
                    "{written}; {} {verb} missing from beat {beat}",
                    beats(missing, time)
                ),
            )
        }
        _ => Finding::hint(code, format!("{written}; the voice stops at beat {beat}")),
    };
    finding.beat = Some(beat);
    finding
}

/// `tuplet-open`. A member with no start before it, as some imports have them,
/// is passed over.
fn tuplets(score: &Score, bars: &Bars, findings: &mut Vec<Finding>) {
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            for (index, measure) in held.measures.iter().enumerate() {
                let time = &bars.metres[part][staff][index];
                for voice in &measure.voices {
                    let mut onset = Beats::from_integer(0);
                    let mut open = None;
                    for event in &voice.events {
                        let (start, stop) = match event {
                            Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop),
                            Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop),
                        };
                        if start {
                            open.get_or_insert(onset);
                        }
                        if stop {
                            open = None;
                        }
                        onset += event.whole_notes(time);
                    }
                    if let Some(at) = open {
                        let mut finding = Finding::error(
                            "tuplet-open",
                            "a tuplet starts and does not stop in its bar",
                        )
                        .at_bar(score, index)
                        .on_staff(score, part, staff);
                        finding.voice = Some(place::voice_number(held, voice.number));
                        finding.beat = Some(place::beat(at, time));
                        findings.push(finding);
                    }
                }
            }
        }
    }
}

/// Where a note is and when it sounds.
struct NoteAt {
    part: usize,
    staff: usize,
    bar: usize,
    /// As the source numbers it.
    voice: u8,
    beat: String,
    /// From the start of the score. A grace note takes no time, so both are
    /// the onset of its chord.
    start: Beats,
    end: Beats,
    placement: NotePlacement,
}

impl NoteAt {
    fn finding(&self, finding: Finding, score: &Score) -> Finding {
        let mut finding = finding
            .at_bar(score, self.bar)
            .on_staff(score, self.part, self.staff);
        let staff = &score.parts[self.part].staves[self.staff];
        finding.voice = Some(place::voice_number(staff, self.voice));
        finding.beat = Some(self.beat.clone());
        finding
    }
}

fn notes(score: &Score, bars: &Bars) -> HashMap<Id, NoteAt> {
    let mut notes = HashMap::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            for (bar, measure) in held.measures.iter().enumerate() {
                let time = &bars.metres[part][staff][bar];
                for voice in &measure.voices {
                    let mut onset = Beats::from_integer(0);
                    for event in &voice.events {
                        let length = event.whole_notes(time);
                        if let Event::Chord(chord) = event {
                            let start = bars.starts[bar] + onset;
                            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
                            let graces = graces.map(|note| (note, start));
                            let chord = chord.notes.iter().map(|note| (note, start + length));
                            for (note, end) in graces.chain(chord) {
                                notes.insert(
                                    note.id,
                                    NoteAt {
                                        part,
                                        staff,
                                        bar,
                                        voice: voice.number,
                                        beat: place::beat(onset, time),
                                        start,
                                        end,
                                        placement: note.placement,
                                    },
                                );
                            }
                        }
                        onset += length;
                    }
                }
            }
        }
    }
    notes
}

/// A pitch as the text form writes it: `F#4`, `Bb3`.
fn pitch_name(pitch: Pitch) -> String {
    let sign = match pitch.alter_quarters {
        -4 => "bb",
        -2 => "b",
        0 => "",
        2 => "#",
        4 => "##",
        _ => " (a quarter tone)",
    };
    format!("{}{sign}{}", pitch.step.as_str(), pitch.octave)
}

fn note_name(placement: NotePlacement) -> String {
    match placement.pitch() {
        Some(pitch) => pitch_name(pitch),
        None => "a drum".to_string(),
    }
}

/// What a note sounds, so that G sharp tied to A flat is one note. A drum is
/// told by where it stands.
fn same_sound(one: NotePlacement, other: NotePlacement) -> bool {
    let quarters = |pitch: Pitch| {
        let natural = Pitch::altered(pitch.step, 0, pitch.octave);
        2 * natural.midi_number() + i32::from(pitch.alter_quarters)
    };
    match (one.pitch(), other.pitch()) {
        (Some(one), Some(other)) => quarters(one) == quarters(other),
        _ => one == other,
    }
}

/// `tie-pitch` and `tie-gap`.
fn ties(score: &Score, notes: &HashMap<Id, NoteAt>, findings: &mut Vec<Finding>) {
    let ties = score
        .parts
        .iter()
        .flat_map(|part| &part.spanners)
        .filter(|spanner| spanner.kind == SpannerKind::Tie);
    for &Spanner { from, to, .. } in ties {
        // An end that names nothing is a fault of structure.
        let (Some(from), Some(to)) = (notes.get(&from), notes.get(&to)) else {
            continue;
        };
        if !same_sound(from.placement, to.placement) {
            let message = format!(
                "a tie joins {} to {}",
                note_name(from.placement),
                note_name(to.placement)
            );
            findings.push(from.finding(Finding::error("tie-pitch", message), score));
        }
        if from.end != to.start {
            let message = format!(
                "the tie on {} goes to a note that does not follow at once",
                note_name(from.placement)
            );
            findings.push(from.finding(Finding::hint("tie-gap", message), score));
        }
    }
}

fn sign_name(sign: Accidental) -> &'static str {
    match sign {
        Accidental::DoubleFlat => "double flat",
        Accidental::Flat => "flat",
        Accidental::Natural => "natural",
        Accidental::Sharp => "sharp",
        Accidental::DoubleSharp => "double sharp",
    }
}

/// `sign-missing`. Only the first such note on a line of a bar is found, since
/// its pitch holds from there on for those after it.
fn signs(score: &mut Score, notes: &HashMap<Id, NoteAt>, findings: &mut Vec<Finding>) {
    let mut wrong = BTreeMap::new();
    score.read_signs(|note, needed| {
        let Some(pitch) = note.pitch() else { return };
        let message = match (note.accidental, needed) {
            _ if !note.visible => return,
            (None, Some(needed)) => format!(
                "{} is printed without the {} it needs",
                pitch_name(pitch),
                sign_name(needed)
            ),
            // A quarter tone has no sign to be held to.
            (Some(printed), _)
                if pitch.alter_quarters % 2 == 0 && 2 * printed.alter() != pitch.alter_quarters =>
            {
                format!(
                    "{} is printed with a {}, which it does not sound",
                    pitch_name(pitch),
                    sign_name(printed)
                )
            }
            _ => return,
        };
        wrong.insert(note.id, message);
    });
    let mut found: Vec<(&NoteAt, String)> = wrong
        .into_iter()
        .filter_map(|(id, message)| Some((notes.get(&id)?, message)))
        .collect();
    found.sort_by_key(|(at, _)| (at.bar, at.part, at.staff, at.start));
    findings.extend(
        found
            .into_iter()
            .map(|(at, message)| at.finding(Finding::error("sign-missing", message), score)),
    );
}

/// A line that the marks of one staff open and close.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Line {
    Hairpin { number: u8 },
    Pedal { below: bool },
}

/// What a mark does to its line.
#[derive(Clone, Copy)]
enum Turn {
    /// A hairpin's start says which way it goes.
    Open(Option<Hairpin>),
    Close,
    /// A pedal let up and taken again.
    Change,
}

struct LineMark {
    /// From the start of the score.
    at: Beats,
    bar: usize,
    turn: Turn,
}

/// `line-open`. Hairpins pair by number and pedals by the side of the staff
/// they are on, each within a staff, as they are drawn and played.
fn lines(score: &Score, bars: &Bars, findings: &mut Vec<Finding>) {
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            // A pedal that asks for no side goes below the staff, above a sung
            // one.
            let sung = held
                .measures
                .iter()
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
                .any(|event| matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty()));
            let mut marks: BTreeMap<Line, Vec<LineMark>> = BTreeMap::new();
            for (bar, measure) in held.measures.iter().enumerate() {
                let time = &bars.metres[part][staff][bar];
                for voice in &measure.voices {
                    let mut onset = Beats::from_integer(0);
                    for event in &voice.events {
                        for direction in event.directions() {
                            let below = direction
                                .placement
                                .map_or(!sung, |placement| placement == Placement::Below);
                            let pedal = Line::Pedal { below };
                            let (line, turn) = match direction.kind {
                                DirectionKind::HairpinStart { number, shape } => {
                                    (Line::Hairpin { number }, Turn::Open(Some(shape)))
                                }
                                DirectionKind::HairpinStop { number } => {
                                    (Line::Hairpin { number }, Turn::Close)
                                }
                                DirectionKind::PedalDown { .. } => (pedal, Turn::Open(None)),
                                DirectionKind::PedalUp => (pedal, Turn::Close),
                                DirectionKind::PedalChange => (pedal, Turn::Change),
                                _ => continue,
                            };
                            marks.entry(line).or_default().push(LineMark {
                                at: bars.starts[bar] + onset + direction.offset,
                                bar,
                                turn,
                            });
                        }
                        onset += event.whole_notes(time);
                    }
                }
            }
            for (line, marks) in marks {
                for (bar, message) in unpaired(line, marks) {
                    findings.push(
                        Finding::hint("line-open", message)
                            .at_bar(score, bar)
                            .on_staff(score, part, staff),
                    );
                }
            }
        }
    }
}

/// The marks of a line left without a partner, each with its bar and what to
/// say of it. A pedal put down again while down is the same pedal going on.
fn unpaired(line: Line, mut marks: Vec<LineMark>) -> Vec<(usize, String)> {
    let pedal = matches!(line, Line::Pedal { .. });
    let unopened = match pedal {
        true => "the pedal is released without being put down",
        false => "a hairpin ends without a start",
    };
    marks.sort_by_key(|mark| mark.at);
    let mut found = Vec::new();
    let mut open: VecDeque<(usize, Option<Hairpin>)> = VecDeque::new();
    for moment in marks.chunk_by(|one, other| one.at == other.at) {
        let mut closes = VecDeque::new();
        for mark in moment {
            match mark.turn {
                Turn::Close => closes.push_back(mark.bar),
                Turn::Change if open.is_empty() => found.push((mark.bar, unopened.to_string())),
                Turn::Change | Turn::Open(_) => {}
            }
        }
        // What was open closes before anything opens at the same moment, and
        // what is left over closes what opened there.
        let before = closes.len().min(open.len());
        closes.drain(..before);
        open.drain(..before);
        for mark in moment {
            if let Turn::Open(shape) = mark.turn
                && !(pedal && !open.is_empty())
            {
                open.push_back((mark.bar, shape));
            }
        }
        for bar in closes {
            if open.pop_front().is_none() {
                found.push((bar, unopened.to_string()));
            }
        }
    }
    found.extend(open.into_iter().map(|(bar, shape)| {
        let message = match shape {
            Some(Hairpin::Crescendo) => "a crescendo never ends",
            Some(Hairpin::Diminuendo) => "a diminuendo never ends",
            None => "the pedal is never released",
        };
        (bar, message.to_string())
    }));
    found
}

/// The last syllable of a verse on a staff.
struct Syllable<'a> {
    /// From the start of the score.
    at: Beats,
    bar: usize,
    voice: u8,
    beat: String,
    lyric: &'a Lyric,
}

/// `word-open`. Only the last syllable of a verse can lack one after it.
fn words(score: &Score, bars: &Bars, findings: &mut Vec<Finding>) {
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            let mut last: BTreeMap<u8, Syllable> = BTreeMap::new();
            for (bar, measure) in held.measures.iter().enumerate() {
                let time = &bars.metres[part][staff][bar];
                for voice in &measure.voices {
                    let mut onset = Beats::from_integer(0);
                    for event in &voice.events {
                        if let Event::Chord(chord) = event {
                            let at = bars.starts[bar] + onset;
                            for lyric in &chord.lyrics {
                                if last.get(&lyric.number).is_none_or(|then| at >= then.at) {
                                    let syllable = Syllable {
                                        at,
                                        bar,
                                        voice: voice.number,
                                        beat: place::beat(onset, time),
                                        lyric,
                                    };
                                    last.insert(lyric.number, syllable);
                                }
                            }
                        }
                        onset += event.whole_notes(time);
                    }
                }
            }
            for (verse, syllable) in last {
                if !matches!(syllable.lyric.syllabic, Syllabic::Begin | Syllabic::Middle) {
                    continue;
                }
                let message = format!(
                    "\"{}\" of verse {verse} ends in a hyphen and no syllable follows",
                    syllable.lyric.text
                );
                let mut finding = Finding::hint("word-open", message)
                    .at_bar(score, syllable.bar)
                    .on_staff(score, part, staff);
                finding.voice = Some(place::voice_number(held, syllable.voice));
                finding.beat = Some(syllable.beat);
                findings.push(finding);
            }
        }
    }
}

/// `empty-part`.
fn empty_parts(score: &Score, findings: &mut Vec<Finding>) {
    for (part, held) in score.parts.iter().enumerate() {
        let sounds = held
            .staves
            .iter()
            .flat_map(|staff| &staff.measures)
            .any(has_chord);
        if !sounds {
            findings.push(
                Finding::hint("empty-part", "the part has nothing but rests").in_part(score, part),
            );
        }
    }
}
