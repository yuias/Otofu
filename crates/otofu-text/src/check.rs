//! What is wrong with the music of a score that is structurally sound, or
//! worth a second look.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::Range as Span;

use otofu_model::{
    Accidental, Barline, Beats, Clef, ClefShape, DirectionKind, Duration, Event, Hairpin, Id, Key,
    Lyric, Measure, NotePlacement, NoteheadShape, Pitch, Placement, QuarterForm, Score, Spanner,
    SpannerKind, Staff, Syllabic, TimeSignature, Transpose, TupletRatio, Voice,
};

use crate::finding::{Finding, Outside};
use crate::form::{named_sign, signed_name};
use crate::range::Range;
use crate::{build, place, show};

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
    let short = lengths(&score, &bars, &mut findings);
    tuplets(&score, &bars, &mut findings);
    ties(&score, &notes, &short, &mut findings);
    lines(&score, &bars, &mut findings);
    words(&score, &bars, &mut findings);
    signs(&mut score, &notes, &mut findings);
    ranges(&score, &notes, &mut findings);
    empty_parts(&score, &mut findings);
    findings.sort_by_key(|finding| finding.position.unwrap_or(usize::MAX));
    findings
}

/// The bars of `score` that are too long or too short, those the source hid or
/// gathered into one rest among them, which an edit can write into.
pub(crate) fn bar_lengths(score: &Score) -> Vec<Finding> {
    let mut score = score.clone();
    score.assign_ids();
    for measure in score
        .parts
        .iter_mut()
        .flat_map(|part| &mut part.staves)
        .flat_map(|staff| &mut staff.measures)
    {
        measure.hidden_in_source = false;
        measure.multiple_rest = None;
    }
    let bars = Bars::read(&score);
    let mut findings = Vec::new();
    lengths(&score, &bars, &mut findings);
    findings.retain(|finding| finding.code != "voice-short");
    findings
}

/// How many places of a finding said once for the file are named.
const PLACES_NAMED: usize = 3;

/// The lines that say `findings` of `score` to a reader: one each, but one for
/// all that have one cause, so that hundreds of them do not hide the rest.
pub fn report(score: &Score, findings: &[Finding]) -> Vec<String> {
    let of = |code: &str| -> Vec<&Finding> {
        findings
            .iter()
            .filter(|finding| finding.code == code)
            .collect()
    };
    let voices = of("voice-short");
    let signs = of("sign-missing");
    let outside = of("range");
    let no_signs = signs.len() > 1 && !has_a_sign(score);

    let mut lines = Vec::new();
    let (mut voices_said, mut signs_said) = (false, false);
    let mut ranges_said = HashSet::new();
    for finding in findings {
        match finding.code {
            "range" => {
                // A part that changes its instrument has a range for each.
                let of = |finding: &Finding| finding.outside.as_ref().map(|note| note.of.clone());
                let alike: Vec<&Finding> = outside
                    .iter()
                    .copied()
                    .filter(|other| other.part == finding.part && of(other) == of(finding))
                    .collect();
                if alike.len() == 1 {
                    lines.push(finding.to_string());
                } else if ranges_said.insert((&finding.part, of(finding))) {
                    lines.push(outside_line(&alike));
                }
            }
            "voice-short" if voices.len() > 1 => {
                if !std::mem::replace(&mut voices_said, true) {
                    let places: Vec<String> = voices
                        .iter()
                        .take(PLACES_NAMED)
                        .map(|voice| voice.place())
                        .collect();
                    let more = match voices.len() > PLACES_NAMED {
                        true => " \u{2026}",
                        false => "",
                    };
                    lines.push(format!(
                        "hint voice-short: {} further voices stop before their bar ends{}: {}{more}",
                        voices.len(),
                        assumed_metre(score),
                        places.join(", ")
                    ));
                }
            }
            "sign-missing" if no_signs => {
                if !std::mem::replace(&mut signs_said, true) {
                    // Every note lacks its sign, so none is to be rewritten.
                    let first = finding.to_string();
                    let first = first
                        .split_once(SO_IT_READS)
                        .map_or(first.as_str(), |(what, _)| what);
                    lines.push(format!(
                        "error sign-missing: the file gives no signs; {} notes need one, the \
                         first: {}",
                        signs.len(),
                        first.trim_start_matches("error sign-missing: ")
                    ));
                }
            }
            _ => lines.push(finding.to_string()),
        }
    }
    lines
}

/// One line for the notes of a part outside its range: how many, how far they
/// go, and where the first is.
fn outside_line(findings: &[&Finding]) -> String {
    let notes: Vec<&Outside> = findings
        .iter()
        .filter_map(|finding| finding.outside.as_ref())
        .collect();
    let lowest = notes
        .iter()
        .filter(|note| note.below)
        .min_by_key(|n| n.midi);
    let highest = notes
        .iter()
        .filter(|note| !note.below)
        .max_by_key(|n| n.midi);
    let (side, far) = match (lowest, highest) {
        (Some(low), Some(high)) => (
            "outside",
            format!("the lowest {}, the highest {}", low.pitch, high.pitch),
        ),
        (Some(low), None) => ("below", format!("the lowest {}", low.pitch)),
        (None, Some(high)) => ("above", format!("the highest {}", high.pitch)),
        (None, None) => ("outside", String::new()),
    };
    let first = findings[0];
    let beat = first
        .beat
        .as_ref()
        .map_or(String::new(), |beat| format!(", beat {beat}"));
    format!(
        "hint range: {}: {} notes are {side} the range of {}, {far}; the first: {}{beat}",
        first.part.as_deref().unwrap_or_default(),
        findings.len(),
        notes.first().map_or("", |note| note.of.as_str()),
        first.place()
    )
}

/// Whether any note of the score has a sign printed.
fn has_a_sign(score: &Score) -> bool {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .any(|event| match event {
            Event::Chord(chord) => {
                let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
                graces
                    .chain(&chord.notes)
                    .any(|note| note.accidental.is_some())
            }
            Event::Rest(_) => false,
        })
}

/// What is added to a length that is measured by a metre the file never states.
fn assumed_metre(score: &Score) -> &'static str {
    let stated = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .any(states_metre);
    match stated {
        true => "",
        false => " (the file states no metre; 4/4 assumed)",
    }
}

fn states_metre(measure: &Measure) -> bool {
    measure.attributes.time.is_some()
}

/// Whether `length` is longer than `other` by a 256th note or more. Less is
/// the rounding of a source that counts in ticks no tuplet divides into.
fn over(length: Beats, other: Beats) -> bool {
    length - other >= Beats::new(1, 256)
}

fn same(length: Beats, other: Beats) -> bool {
    !over(length, other) && !over(other, length)
}

/// A length or an onset with the rounding of its source taken out, so that it
/// is not written as `839/840`.
fn rounded(length: Beats) -> Beats {
    match *length.denom() > 256 {
        true => Beats::new((length * 256).round().to_integer(), 256),
        false => length,
    }
}

/// The beat an onset falls on, as a finding gives it.
fn beat_at(onset: Beats, time: &TimeSignature) -> String {
    place::beat(rounded(onset).max(Beats::from_integer(0)), time)
}

/// The events of a voice, each with when it starts and ends in its bar.
fn timed<'a>(
    voice: &'a Voice,
    time: &'a TimeSignature,
) -> impl Iterator<Item = (Beats, Beats, &'a Event)> {
    voice
        .events
        .iter()
        .scan(Beats::from_integer(0), move |end, event| {
            let onset = *end;
            *end += event.whole_notes(time);
            Some((onset, *end, event))
        })
}

/// Whether anything of an event is on the page.
fn prints(event: &Event) -> bool {
    match event {
        Event::Chord(chord) => chord.notes.iter().any(|note| note.visible),
        Event::Rest(rest) => rest.visible,
    }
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

/// A voice by part, staff and bar, counted from 0, and by the number its source
/// gives it.
type VoiceAt = (usize, usize, usize, u8);

/// `bar-long`, `bar-short` and `voice-short`. Answers the voices said to stop
/// short.
fn lengths(score: &Score, bars: &Bars, findings: &mut Vec<Finding>) -> HashSet<VoiceAt> {
    let gathered: Vec<Vec<Vec<bool>>> = score
        .parts
        .iter()
        .map(|part| part.staves.iter().map(gathered).collect())
        .collect();
    let first_stated: Vec<Vec<Option<usize>>> = score
        .parts
        .iter()
        .map(|part| {
            let first = |staff: &Staff| staff.measures.iter().position(states_metre);
            part.staves.iter().map(first).collect()
        })
        .collect();
    let assumed = assumed_metre(score);
    let mut stopped = HashSet::new();
    for index in 0..score.measure_count() {
        if under_a_metre_of_its_own(score, index) {
            continue;
        }
        // Staves that are short, to be reported unless the whole bar is.
        let mut short = Vec::new();
        let mut short_voices = Vec::new();
        let mut alike: Vec<Beats> = Vec::new();
        for (part, held) in score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let Some(measure) = held.measures.get(index) else {
                    continue;
                };
                let time = &bars.metres[part][staff][index];
                // Before the first metre a staff states, what comes later does
                // not say how long the bar is.
                if !time.is_printed() || first_stated[part][staff].is_some_and(|at| index < at) {
                    continue;
                }
                let metre = time.measure_length();
                let voices: Vec<(&Voice, Beats)> = measure
                    .voices
                    .iter()
                    .filter(|voice| !voice.events.is_empty())
                    .map(|voice| (voice, rounded(voice.length(time))))
                    .collect();
                for &(voice, length) in &voices {
                    if over(length, metre) && !overflows_small(voice, time) {
                        let mut finding = Finding::error(
                            "bar-long",
                            format!(
                                "{} written, {} needed{assumed}; {} too many",
                                beats(length, time),
                                mixed(metre, time),
                                beats(length - metre, time),
                            ),
                        )
                        .at_bar(score, index)
                        .on_staff(score, part, staff);
                        finding.voice = Some(place::voice_number(held, voice.number));
                        finding.beat = Some(place::beat(metre, time));
                        findings.push(finding);
                    }
                }

                let Some(&(longest_voice, longest)) =
                    voices.iter().max_by_key(|&&(_, length)| length)
                else {
                    continue;
                };
                if measure.hidden_in_source || gathered[part][staff][index] && !has_chord(measure) {
                    continue;
                }
                alike.extend(written_length(measure, time).map(rounded));
                let stop = |voice: &Voice, length, whole_staff| Stop {
                    part,
                    staff,
                    bar: index,
                    voice: voice.number,
                    length,
                    whole_staff,
                };
                if over(metre, longest) {
                    if !goes_on_elsewhere(score, bars, &stop(longest_voice, longest, true)) {
                        short.push(
                            short_finding("bar-short", longest, time, assumed)
                                .at_bar(score, index)
                                .on_staff(score, part, staff),
                        );
                        let numbers = voices.iter().map(|(voice, _)| voice.number);
                        short_voices.extend(numbers.map(|number| (part, staff, index, number)));
                    }
                    continue;
                }
                for &(voice, length) in &voices {
                    if over(metre, length)
                        && voice.events.iter().any(prints)
                        && !goes_on_elsewhere(score, bars, &stop(voice, length, false))
                    {
                        let mut finding = short_finding("voice-short", length, time, assumed)
                            .at_bar(score, index)
                            .on_staff(score, part, staff);
                        finding.voice = Some(place::voice_number(held, voice.number));
                        findings.push(finding);
                        stopped.insert((part, staff, index, voice.number));
                    }
                }
            }
        }
        let short_alike = alike.windows(2).all(|pair| pair[0] == pair[1]);
        if !(short_alike
            && (split_without_barline(score, bars, index) || may_be_short(score, index)))
        {
            findings.append(&mut short);
            stopped.extend(short_voices);
        }
    }
    stopped
}

/// Whether every staff states an unprinted metre at this bar and another at the
/// next, which gives the bar a length of its own, as in a chart of bells.
fn under_a_metre_of_its_own(score: &Score, index: usize) -> bool {
    let mut staves = score.parts.iter().flat_map(|part| &part.staves).peekable();
    staves.peek().is_some()
        && staves.all(|staff| {
            staff
                .measures
                .get(index)
                .is_some_and(|measure| states_metre(measure) && measure.attributes.time_hidden)
                && staff.measures.get(index + 1).is_some_and(states_metre)
        })
}

/// Whether all of a voice that goes past its metre is unprinted or cue-sized,
/// as a cadenza is written out.
fn overflows_small(voice: &Voice, time: &TimeSignature) -> bool {
    let metre = time.measure_length();
    timed(voice, time).all(|(from, to, event)| {
        let cue = match event {
            Event::Chord(chord) => chord.cue,
            Event::Rest(rest) => rest.cue,
        };
        !over(to, metre) || !prints(event) || cue && !over(metre, from)
    })
}

/// Whether the bar at `index` and one beside it are one bar of the metre,
/// parted with no barline drawn.
fn split_without_barline(score: &Score, bars: &Bars, index: usize) -> bool {
    let unbarred = |at: usize| {
        score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .filter_map(|staff| staff.measures.get(at))
            .all(|measure| measure.right_barline == Barline::None)
    };
    let Some(time) = bars
        .metres
        .iter()
        .flatten()
        .find_map(|staff| staff.get(index))
    else {
        return false;
    };
    let one_bar = |first: usize| {
        let length = |at| bar_length(score, &bars.metres, at);
        unbarred(first) && same(length(first) + length(first + 1), time.measure_length())
    };
    index + 1 < score.measure_count() && one_bar(index) || index > 0 && one_bar(index - 1)
}

/// A voice, or the longest of a staff, that stops `length` into a bar.
struct Stop {
    part: usize,
    staff: usize,
    bar: usize,
    /// As the source numbers it.
    voice: u8,
    length: Beats,
    whole_staff: bool,
}

/// Whether another staff goes on from where the voice stops to the barline, as
/// where the music crosses from one hand to the other, so that the page lacks
/// nothing.
fn goes_on_elsewhere(score: &Score, bars: &Bars, stop: &Stop) -> bool {
    crosses_over(score, bars, stop) || taken_over(score, bars, stop)
}

/// Whether chords of another staff of the part, drawn on this one, go on to the
/// barline without a gap.
fn crosses_over(score: &Score, bars: &Bars, stop: &Stop) -> bool {
    let part = &score.parts[stop.part];
    let mut spans = Vec::new();
    for (staff, held) in part.staves.iter().enumerate() {
        let Some(measure) = held.measures.get(stop.bar) else {
            continue;
        };
        let time = &bars.metres[stop.part][staff][stop.bar];
        for voice in &measure.voices {
            for (from, to, event) in timed(voice, time) {
                if let Event::Chord(chord) = event
                    && staff != stop.staff
                    && drawn_on(staff, chord.staff_shift, part.staves.len()) == stop.staff
                {
                    spans.push((from, to));
                }
            }
        }
    }
    spans.sort();
    let mut reached = stop.length;
    for (from, to) in spans {
        if !over(from, reached) {
            reached = reached.max(to);
        }
    }
    let metre = bars.metres[stop.part][stop.staff][stop.bar].measure_length();
    !over(metre, reached)
}

/// Whether a voice of another staff is printed from where this one stops to the
/// barline, after something unprinted that ends just there, or anywhere before
/// for a voice of the same number.
fn taken_over(score: &Score, bars: &Bars, stop: &Stop) -> bool {
    let metre = bars.metres[stop.part][stop.staff][stop.bar].measure_length();
    // Another part only for a whole staff in a score of two, which is how the
    // two hands of a beginner's piece are written.
    let two_hands = stop.whole_staff && score.parts.len() == 2;
    score.parts.iter().enumerate().any(|(part, held)| {
        (part == stop.part || two_hands)
            && held.staves.iter().enumerate().any(|(staff, held)| {
                let Some(measure) = held.measures.get(stop.bar) else {
                    return false;
                };
                let time = &bars.metres[part][staff][stop.bar];
                (part, staff) != (stop.part, stop.staff)
                    && measure.voices.iter().any(|voice| {
                        let same_voice = part == stop.part && voice.number == stop.voice;
                        let (mut entered, mut printed) = (false, true);
                        let mut end = Beats::from_integer(0);
                        for (from, to, event) in timed(voice, time) {
                            end = to;
                            if prints(event) {
                                continue;
                            }
                            entered |=
                                same(to, stop.length) || same_voice && !over(to, stop.length);
                            printed &= over(stop.length, from);
                        }
                        entered && printed && !over(metre, end)
                    })
            })
    })
}

/// The staff, counted within a part of `staves`, that a chord of the one at
/// `home` moved by `shift` is drawn on.
fn drawn_on(home: usize, shift: i8, staves: usize) -> usize {
    home.checked_add_signed(shift.into())
        .filter(|&staff| staff < staves)
        .unwrap_or(home)
}

/// A voice that stops `length` into its bar: an error where it is the longest
/// of its staff, and a hint where another voice there fills the bar.
fn short_finding(
    code: &'static str,
    length: Beats,
    time: &TimeSignature,
    assumed: &str,
) -> Finding {
    let metre = time.measure_length();
    let beat = place::beat(length, time);
    let written = format!(
        "{} written, {} needed{assumed}",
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
                    let mut unstopped = Vec::new();
                    for event in &voice.events {
                        let (start, stop) = match event {
                            Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop),
                            Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop),
                        };
                        // One that starts inside another says that the
                        // other lacks its stop.
                        if start {
                            unstopped.extend(open.replace(onset));
                        }
                        if stop {
                            open = None;
                        }
                        onset += event.whole_notes(time);
                    }
                    unstopped.extend(open);
                    for at in unstopped {
                        let mut finding = Finding::error(
                            "tuplet-open",
                            "a tuplet starts and does not stop in its bar",
                        )
                        .at_bar(score, index)
                        .on_staff(score, part, staff);
                        finding.voice = Some(place::voice_number(held, voice.number));
                        finding.beat = Some(beat_at(at, time));
                        findings.push(finding);
                    }
                }
            }
        }
    }
}

/// The groups of a voice, as `show` writes them, that `tuplet-open` is about
/// and whose notes make the equal parts a tuplet has.
pub(crate) fn open_groups(events: &[Event]) -> Vec<(Span<usize>, TupletRatio)> {
    show::tuplets(events)
        .into_iter()
        .filter_map(|(range, ratio)| {
            let ratio = ratio?;
            let (starts, stops, _) = show::starts_and_stops(&events[range.start]);
            let stopped = stops
                || events[range.start + 1..]
                    .iter()
                    .map(show::starts_and_stops)
                    .take_while(|&(starts, ..)| !starts)
                    .any(|(_, stops, _)| stops);
            let whole = build::equal_parts(written(&events[range.clone()], ratio), ratio);
            (starts && !stopped && whole).then_some((range, ratio))
        })
        .collect()
}

/// The values written for the events of a tuplet, added up.
fn written(events: &[Event], ratio: TupletRatio) -> Beats {
    let sounding: Beats = events
        .iter()
        .map(|event| event.whole_notes(&TimeSignature::Free))
        .sum();
    sounding * Beats::new(ratio.actual.into(), ratio.normal.max(1).into())
}

/// Whether a group could as well be two: a shorter run from its start makes
/// equal parts too, none shorter than its shortest note.
fn may_be_two(events: &[Event], ratio: TupletRatio) -> bool {
    let shortest = events
        .iter()
        .map(|event| written(std::slice::from_ref(event), ratio))
        .min()
        .unwrap_or_default();
    (2..events.len()).any(|count| {
        let written = written(&events[..count], ratio);
        build::equal_parts(written, ratio) && written / i64::from(ratio.actual.max(1)) >= shortest
    })
}

pub(crate) fn close(event: &mut Event) {
    match event {
        Event::Chord(chord) => chord.tuplet_stop = true,
        Event::Rest(rest) => rest.tuplet_stop = true,
    }
}

/// Stops each tuplet that lacks its stop where the values of its notes leave no
/// doubt about where it ends, and says where.
pub fn close_tuplets(score: &mut Score) -> Vec<String> {
    let bars = Bars::read(score);
    let mut found = Vec::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            for (bar, measure) in held.measures.iter().enumerate() {
                for voice in &measure.voices {
                    for (range, ratio) in open_groups(&voice.events) {
                        if may_be_two(&voice.events[range.clone()], ratio) {
                            continue;
                        }
                        let onset = voice.events[..range.start]
                            .iter()
                            .map(|event| event.whole_notes(&bars.metres[part][staff][bar]))
                            .sum();
                        let mut finding = Finding::hint("tuplet-open", "")
                            .at_bar(score, bar)
                            .on_staff(score, part, staff);
                        finding.voice = Some(place::voice_number(held, voice.number));
                        let said = format!(
                            "{}, beat {}: the open tuplet now stops after {} notes",
                            finding.place(),
                            beat_at(onset, &bars.metres[part][staff][bar]),
                            range.len()
                        );
                        found.push(((part, staff, bar, voice.number), range.end - 1, said));
                    }
                }
            }
        }
    }
    found
        .into_iter()
        .map(|((part, staff, bar, number), last, said)| {
            let measure = &mut score.parts[part].staves[staff].measures[bar];
            if let Some(voice) = measure.voices.iter_mut().find(|v| v.number == number) {
                close(&mut voice.events[last]);
            }
            said
        })
        .collect()
}

/// Where a note is and when it sounds.
struct NoteAt {
    part: usize,
    /// The staff whose voice holds it.
    staff: usize,
    /// The staff it is printed on.
    drawn: usize,
    bar: usize,
    /// As the source numbers it.
    voice: u8,
    beat: String,
    /// From the start of the score. A grace note takes no time, so both are
    /// the onset of its chord.
    start: Beats,
    end: Beats,
    placement: NotePlacement,
    /// The sign its token names, where it is a quarter tone.
    sign_named: Option<Accidental>,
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
    let form = score.quarter_form(QuarterForm::default());
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            let staves = score.parts[part].staves.len();
            for (bar, measure) in held.measures.iter().enumerate() {
                let time = &bars.metres[part][staff][bar];
                for voice in &measure.voices {
                    let mut onset = Beats::from_integer(0);
                    for event in &voice.events {
                        let length = event.whole_notes(time);
                        if let Event::Chord(chord) = event {
                            let start = bars.starts[bar] + onset;
                            let drawn = drawn_on(staff, chord.staff_shift, staves);
                            let graces = chord.graces.iter().flat_map(|grace| {
                                let drawn = drawn_on(drawn, grace.staff_shift, staves);
                                grace.notes.iter().map(move |note| (note, start, drawn))
                            });
                            let chord =
                                chord.notes.iter().map(|note| (note, start + length, drawn));
                            for (note, end, drawn) in graces.chain(chord) {
                                notes.insert(
                                    note.id,
                                    NoteAt {
                                        part,
                                        staff,
                                        drawn,
                                        bar,
                                        voice: voice.number,
                                        beat: beat_at(onset, time),
                                        start,
                                        end,
                                        placement: note.placement,
                                        sign_named: note.pitch().and_then(|pitch| {
                                            named_sign(pitch, note.accidental, form)
                                        }),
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

fn note_name(note: &NoteAt) -> String {
    match note.placement.pitch() {
        Some(pitch) => signed_name(pitch, note.sign_named),
        None => "a drum".to_string(),
    }
}

/// What a note sounds, so that G sharp tied to A flat is one note. A drum is
/// told by where it stands.
pub(crate) fn same_sound(one: NotePlacement, other: NotePlacement) -> bool {
    match (one.pitch(), other.pitch()) {
        (Some(one), Some(other)) => one.quarters() == other.quarters(),
        _ => match (one, other) {
            (
                NotePlacement::Unpitched {
                    display: one,
                    sound: a,
                },
                NotePlacement::Unpitched {
                    display: other,
                    sound: b,
                },
            ) => one == other && (a.is_none() || b.is_none() || a == b),
            _ => one == other,
        },
    }
}

/// `tie-pitch` and `tie-gap`. A gap in a voice already said to stop short in
/// that bar is left to what says so.
fn ties(
    score: &Score,
    notes: &HashMap<Id, NoteAt>,
    stopped: &HashSet<VoiceAt>,
    findings: &mut Vec<Finding>,
) {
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
            let message = format!("a tie joins {} to {}", note_name(from), note_name(to));
            findings.push(from.finding(Finding::error("tie-pitch", message), score));
        }
        if !same(from.end, to.start)
            && !stopped.contains(&(from.part, from.staff, from.bar, from.voice))
        {
            let message = format!(
                "the tie on {} goes to a note that does not follow at once",
                note_name(from)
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
        Accidental::QuarterSharp => "quarter sharp",
        Accidental::ThreeQuarterSharp => "three-quarter sharp",
        Accidental::QuarterFlat => "quarter flat",
        Accidental::ThreeQuarterFlat => "three-quarter flat",
        Accidental::NaturalUp => "natural with an up arrow",
        Accidental::NaturalDown => "natural with a down arrow",
        Accidental::SharpUp => "sharp with an up arrow",
        Accidental::SharpDown => "sharp with a down arrow",
        Accidental::FlatUp => "flat with an up arrow",
        Accidental::FlatDown => "flat with a down arrow",
    }
}

/// What `sign-missing` says between what is wrong and what to write.
const SO_IT_READS: &str = ", so it reads as";

/// `sign-missing`. Only the first such note on a line of a bar is found, since
/// its pitch holds from there on for those after it.
fn signs(score: &mut Score, notes: &HashMap<Id, NoteAt>, findings: &mut Vec<Finding>) {
    let mut wrong = BTreeMap::new();
    let form = score.quarter_form(QuarterForm::default());
    score.read_signs_against(QuarterForm::default(), |note, needed, in_force| {
        let Some(pitch) = note.pitch() else { return };
        // A quarter tone is named by the sign it needs, else one of the
        // score's form.
        let name = |pitch: Pitch, sign: Option<Accidental>| {
            let sign = sign.or_else(|| Accidental::of_quarters(pitch.alter_quarters, form));
            signed_name(pitch, sign)
        };
        let message = match (note.accidental, needed) {
            _ if !note.visible => return,
            // What was lost may be the sign, or the sharp or flat of a note
            // that the pitch no longer says, so both ways out are told.
            (None, Some(needed)) if in_force != pitch.alter_quarters => {
                let read = name(
                    Pitch {
                        alter_quarters: in_force,
                        ..pitch
                    },
                    None,
                );
                let name = name(pitch, Some(needed));
                let sign = sign_name(needed);
                format!(
                    "{name} is printed without a {sign}{SO_IT_READS} {read}: write {read} if that \
                     is meant, or {name}= to print the {sign}"
                )
            }
            (None, Some(needed)) => format!(
                "{} is printed without the {} it needs",
                name(pitch, Some(needed)),
                sign_name(needed)
            ),
            (Some(printed), _) if printed.quarters() != pitch.alter_quarters => {
                format!(
                    "{} is printed with a {}, which it does not sound",
                    name(pitch, None),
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
    found.sort_by_key(|(at, _)| (at.bar, at.part, at.drawn, at.start));
    findings.extend(found.into_iter().map(|(at, message)| {
        let mut finding = at.finding(Finding::error("sign-missing", message), score);
        if at.drawn != at.staff {
            // It is printed here, and is to be put right where it is written.
            let home = finding.voice_line().unwrap_or_default();
            finding.staff = Some(at.drawn + 1);
            finding.voice = None;
            finding.message.push_str(&format!(" (a note of {home})"));
        }
        finding
    }));
}

/// `range`. Heads other than the usual one stand for something else than the
/// pitch they are on, as the diamond of a harmonic does, and a cue note is
/// another instrument's.
fn ranges(score: &Score, notes: &HashMap<Id, NoteAt>, findings: &mut Vec<Finding>) {
    for (part, held) in score.parts.iter().enumerate() {
        let ranges = Range::of(score, part);
        if ranges.is_empty() {
            continue;
        }
        let transposes = held.transposes();
        let form = score.quarter_form(QuarterForm::default());
        for staff in &held.staves {
            let mut clef = Clef::TREBLE;
            for (bar, (measure, &transpose)) in staff.measures.iter().zip(&transposes).enumerate() {
                let range = ranges.iter().find(|(bars, _)| bars.contains(&bar));
                let transposed = transpose.is_some_and(|by| {
                    (i32::from(by.chromatic) + 12 * i32::from(by.octave_change)).abs() >= 12
                });
                clef = measure.attributes.clef.unwrap_or(clef);
                for voice in &measure.voices {
                    for event in &voice.events {
                        clef = event.clef_change().unwrap_or(clef);
                        let Event::Chord(chord) = event else {
                            continue;
                        };
                        if chord.cue
                            || measure.hidden_in_source
                            || clef.shape == ClefShape::Percussion
                        {
                            continue;
                        }
                        let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
                        for note in graces.chain(&chord.notes) {
                            let Some(written) = note.pitch() else {
                                continue;
                            };
                            if !note.visible || note.head != NoteheadShape::Normal {
                                continue;
                            }
                            let midi =
                                Transpose::sounding_quarters(transpose, written).div_euclid(2);
                            let stated = transposed || clef.octave_change != 0;
                            let Some((_, range)) = range else {
                                continue;
                            };
                            let (Some(below), Some(at)) =
                                (range.misses(midi, stated), notes.get(&note.id))
                            else {
                                continue;
                            };
                            let sounding = transpose
                                .map_or(written, |by| written.transposed(by, &Key::default()));
                            let named = named_sign(sounding, at.sign_named, form);
                            let pitch = signed_name(sounding, named);
                            let side = if below { "below" } else { "above" };
                            let of = range.said();
                            let message = match midi == written.midi_number() {
                                true => format!("{pitch} is {side} the range of {of}"),
                                false => format!(
                                    "the written {} sounds {pitch}, {side} the range of {of}",
                                    signed_name(written, at.sign_named)
                                ),
                            };
                            let mut finding = at.finding(Finding::hint("range", message), score);
                            finding.outside = Some(Outside {
                                midi,
                                pitch,
                                below,
                                of,
                            });
                            findings.push(finding);
                        }
                    }
                }
            }
        }
    }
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
    beat: String,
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
                                beat: beat_at(onset + direction.offset, time),
                                turn,
                            });
                        }
                        onset += event.whole_notes(time);
                    }
                }
            }
            for (line, marks) in marks {
                for (bar, beat, message) in unpaired(line, marks) {
                    let mut finding = Finding::hint("line-open", message)
                        .at_bar(score, bar)
                        .on_staff(score, part, staff);
                    finding.beat = Some(beat);
                    findings.push(finding);
                }
            }
        }
    }
}

/// The marks of a line left without a partner, each with its bar and beat and
/// what to say of it. A pedal put down again while down is the same pedal going
/// on.
fn unpaired(line: Line, mut marks: Vec<LineMark>) -> Vec<(usize, String, String)> {
    let pedal = matches!(line, Line::Pedal { .. });
    let unopened = match pedal {
        true => "the pedal is released without being put down",
        false => "a hairpin ends without a start",
    };
    marks.sort_by_key(|mark| mark.at);
    let mut found = Vec::new();
    let said = |mark: &LineMark, message: &str| (mark.bar, mark.beat.clone(), message.to_string());
    let mut open: Vec<(&LineMark, Option<Hairpin>)> = Vec::new();
    // How often the pedal was put down while down, each of which may be let up
    // on its own.
    let mut again = 0;
    for moment in marks.chunk_by(|one, other| one.at == other.at) {
        let mut closes = VecDeque::new();
        for mark in moment {
            match mark.turn {
                Turn::Close => closes.push_back(mark),
                Turn::Change if open.is_empty() => found.push(said(mark, unopened)),
                Turn::Change | Turn::Open(_) => {}
            }
        }
        // What was open closes before anything opens at the same moment, and
        // what is left over closes what opened there. The latest opened closes
        // first, so that what stays open is what lacks its end.
        let before = closes.len().min(open.len());
        closes.drain(..before);
        open.truncate(open.len() - before);
        let released_again = closes.len().min(again);
        closes.drain(..released_again);
        again -= released_again;
        for mark in moment {
            if let Turn::Open(shape) = mark.turn {
                if pedal && !open.is_empty() {
                    again += 1;
                } else {
                    again = 0;
                    open.push((mark, shape));
                }
            }
        }
        for mark in closes {
            if open.pop().is_none() {
                found.push(said(mark, unopened));
            }
        }
    }
    found.extend(open.into_iter().map(|(mark, shape)| {
        let message = match shape {
            Some(Hairpin::Crescendo) => "a crescendo never ends",
            Some(Hairpin::Diminuendo) => "a diminuendo never ends",
            None => "the pedal is never released",
        };
        said(mark, message)
    }));
    found
}

/// A syllable of a verse on a staff.
#[derive(Clone)]
struct Syllable<'a> {
    /// From the start of the score.
    at: Beats,
    bar: usize,
    voice: u8,
    beat: String,
    lyric: &'a Lyric,
    /// Whether its voice has gone unprinted since, as where the tune goes over
    /// to another staff and takes the rest of the word with it.
    handed_over: bool,
}

impl Syllable<'_> {
    /// Whether it ends in a hyphen.
    fn goes_on(&self) -> bool {
        matches!(self.lyric.syllabic, Syllabic::Begin | Syllabic::Middle)
    }
}

/// `word-open`: a hyphen after the last syllable of a verse, or before the
/// start of another word.
fn words(score: &Score, bars: &Bars, findings: &mut Vec<Finding>) {
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            let open = |syllable: &Syllable, follows: &str| {
                let message = format!(
                    "\"{}\" of verse {} ends in a hyphen and {follows}",
                    syllable.lyric.text, syllable.lyric.number
                );
                let mut finding = Finding::hint("word-open", message)
                    .at_bar(score, syllable.bar)
                    .on_staff(score, part, staff);
                finding.voice = Some(place::voice_number(held, syllable.voice));
                finding.beat = Some(syllable.beat.clone());
                finding
            };
            // The last of each verse, on the staff and in each of its voices.
            let mut last: BTreeMap<u8, Syllable> = BTreeMap::new();
            let mut sung: BTreeMap<(u8, u8), Syllable> = BTreeMap::new();
            for (bar, measure) in held.measures.iter().enumerate() {
                let time = &bars.metres[part][staff][bar];
                for voice in &measure.voices {
                    for (onset, _, event) in timed(voice, time) {
                        let Event::Chord(chord) = event else {
                            if !prints(event) {
                                let of_voice =
                                    sung.range_mut((voice.number, 0)..=(voice.number, u8::MAX));
                                of_voice.for_each(|(_, syllable)| syllable.handed_over = true);
                            }
                            continue;
                        };
                        let at = bars.starts[bar] + onset;
                        for lyric in &chord.lyrics {
                            let syllable = Syllable {
                                at,
                                bar,
                                voice: voice.number,
                                beat: beat_at(onset, time),
                                lyric,
                                handed_over: false,
                            };
                            if let Some(before) =
                                sung.insert((voice.number, lyric.number), syllable.clone())
                                && before.goes_on()
                                && matches!(lyric.syllabic, Syllabic::Begin | Syllabic::Single)
                                && !before.handed_over
                            {
                                findings.push(open(&before, "a new word follows"));
                            }
                            if last.get(&lyric.number).is_none_or(|then| at >= then.at) {
                                last.insert(lyric.number, syllable);
                            }
                        }
                    }
                }
            }
            findings.extend(
                last.values()
                    .filter(|syllable| syllable.goes_on())
                    .map(|syllable| open(syllable, "no syllable follows")),
            );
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
