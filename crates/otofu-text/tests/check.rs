//! One score for each thing `check` finds, and for each short bar it rightly
//! says nothing about.

use otofu_model::{
    Barline, Beats, Chord, Clef, Direction, DirectionKind, Duration, Event, Hairpin, Lyric,
    LyricAlign, Measure, NoteValue, Part, Pitch, Rest, Score, Spanner, SpannerKind, Staff, Step,
    Syllabic, TimeSignature, TupletRatio, Voice,
};
use otofu_text::{Finding, Severity, check, place};

fn chord(step: Step, alter: i8, value: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(step, alter, 4),
        Duration::new(value),
    ))
}

fn quarter(step: Step) -> Event {
    chord(step, 0, NoteValue::Quarter)
}

fn quarters(count: usize) -> Vec<Event> {
    (0..count).map(|_| quarter(Step::C)).collect()
}

fn voice(number: u8, events: Vec<Event>) -> Voice {
    Voice { number, events }
}

fn measure(events: Vec<Event>) -> Measure {
    Measure {
        voices: vec![voice(1, events)],
        ..Measure::default()
    }
}

/// A full bar of four-four.
fn full() -> Measure {
    measure(quarters(4))
}

fn staff(mut measures: Vec<Measure>) -> Staff {
    for (index, measure) in measures.iter_mut().enumerate() {
        measure.number = index as u32 + 1;
    }
    Staff::new(measures)
}

/// A score of these parts, each a list of staves, with its ids handed out so
/// that a test can name notes.
fn score(parts: Vec<Vec<Staff>>) -> Score {
    let mut score = Score::new();
    for (index, staves) in parts.into_iter().enumerate() {
        score.parts.push(Part {
            source_id: format!("P{}", index + 1),
            staves,
            ..Part::default()
        });
    }
    score.assign_ids();
    score
}

fn one_staff(measures: Vec<Measure>) -> Score {
    score(vec![vec![staff(measures)]])
}

fn chord_at(score: &mut Score, bar: usize, event: usize) -> &mut Chord {
    match &mut score.parts[0].staves[0].measures[bar].voices[0].events[event] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn tie(score: &mut Score, from: (usize, usize), to: (usize, usize)) {
    let from = chord_at(score, from.0, from.1).notes[0].id;
    let to = chord_at(score, to.0, to.1).notes[0].id;
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
}

fn lines(findings: &[Finding]) -> Vec<String> {
    findings.iter().map(Finding::to_string).collect()
}

fn nothing(score: &Score) {
    assert_eq!(lines(&check(score)), Vec::<String>::new());
}

/// The one finding there is, which has to be of this code.
fn only(score: &Score, code: &str) -> Finding {
    let findings = check(score);
    assert_eq!(findings.len(), 1, "{:?}", lines(&findings));
    assert_eq!(findings[0].code, code, "{}", findings[0]);
    findings[0].clone()
}

#[test]
fn finds_bar_long() {
    let found = only(
        &one_staff(vec![full(), measure(quarters(5)), full()]),
        "bar-long",
    );
    assert_eq!(found.severity, Severity::Error);
    assert_eq!(
        found.to_string(),
        "error bar-long: bar 2 P1.1: 5 beats written, 4 needed; 1 beat too many"
    );
}

#[test]
fn finds_bar_short() {
    let upper = staff(vec![full(), measure(quarters(2)), full()]);
    let lower = staff(vec![full(), full(), full()]);
    let found = only(&score(vec![vec![upper, lower]]), "bar-short");
    assert_eq!(found.severity, Severity::Error);
    assert_eq!(
        found.to_string(),
        "error bar-short: bar 2 P1.1: 2 beats written, 4 needed; 2 beats are missing from beat 3"
    );
}

#[test]
fn finds_a_short_bar_on_a_single_staff() {
    let mut events = quarters(3);
    events.push(chord(Step::C, 0, NoteValue::Eighth));
    let found = only(
        &one_staff(vec![full(), measure(events), full()]),
        "bar-short",
    );
    assert_eq!((found.bar, found.position), (Some(2), Some(2)));
    assert_eq!(found.beat.as_deref(), Some("4.5"));
    assert_eq!(
        found.message,
        "3 1/2 beats written, 4 needed; 1/2 beat is missing from beat 4.5"
    );
}

#[test]
fn finds_voice_short() {
    // A lower staff whose voices a source numbers 5 and 6.
    let mut bar = full();
    bar.voices[0].number = 5;
    let mut two = bar.clone();
    two.voices.push(voice(6, quarters(1)));
    let found = only(
        &score(vec![vec![
            staff(vec![full(), full(), full()]),
            staff(vec![bar.clone(), two, bar]),
        ]]),
        "voice-short",
    );
    assert_eq!(found.severity, Severity::Hint);
    assert_eq!(
        found.to_string(),
        "hint voice-short: bar 2 P1.2v2: 1 beat written, 4 needed; the voice stops at beat 2"
    );
}

#[test]
fn finds_tie_pitch() {
    let events = vec![
        quarter(Step::C),
        quarter(Step::D),
        chord(Step::G, 1, NoteValue::Quarter),
        chord(Step::A, -1, NoteValue::Quarter),
    ];
    let mut score = one_staff(vec![measure(events)]);
    chord_at(&mut score, 0, 2).notes[0].accidental = Some(otofu_model::Accidental::Sharp);
    chord_at(&mut score, 0, 3).notes[0].accidental = Some(otofu_model::Accidental::Flat);
    tie(&mut score, (0, 0), (0, 1));
    // G sharp and A flat are one note written two ways.
    tie(&mut score, (0, 2), (0, 3));
    let found = only(&score, "tie-pitch");
    assert_eq!(found.severity, Severity::Error);
    assert_eq!(
        found.to_string(),
        "error tie-pitch: bar 1 P1.1, beat 1: a tie joins C4 to D4"
    );
}

#[test]
fn finds_tie_gap() {
    // The first bar is a pickup, so the note after it follows at once although
    // the bar stops short of its metre.
    let mut score = one_staff(vec![measure(quarters(1)), full(), full(), full()]);
    tie(&mut score, (0, 0), (1, 0));
    tie(&mut score, (1, 3), (2, 0));
    nothing(&score);

    tie(&mut score, (2, 3), (3, 1));
    let found = only(&score, "tie-gap");
    assert_eq!(found.severity, Severity::Hint);
    assert_eq!(
        (found.bar, found.beat.as_deref()),
        (Some(3), Some("4")),
        "{found}"
    );
}

#[test]
fn finds_tuplet_open() {
    let triplet = || {
        let duration = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
        Event::Chord(Chord::single(Pitch::new(Step::C, 0, 4), duration))
    };
    let bar = |start: bool, stop: bool| {
        let mut events = quarters(3);
        events.extend([triplet(), triplet(), triplet()]);
        if let Event::Chord(chord) = &mut events[3] {
            chord.tuplet_start = start;
        }
        if let Event::Chord(chord) = &mut events[5] {
            chord.tuplet_stop = stop;
        }
        measure(events)
    };
    // The third bar has members with no start at all, as some imports do.
    let found = only(
        &one_staff(vec![bar(true, true), bar(true, false), bar(false, true)]),
        "tuplet-open",
    );
    assert_eq!(found.severity, Severity::Error);
    assert_eq!((found.bar, found.beat.as_deref()), (Some(2), Some("4")));
}

#[test]
fn finds_sign_missing() {
    let sharp = || chord(Step::F, 1, NoteValue::Quarter);
    let bar = || measure(vec![sharp(), sharp(), quarter(Step::C), quarter(Step::C)]);
    // The second F sharp of the bar is read from the first.
    let found = only(&one_staff(vec![full(), bar(), full()]), "sign-missing");
    assert_eq!(found.severity, Severity::Error);
    assert_eq!(
        found.to_string(),
        "error sign-missing: bar 2 P1.1, beat 1: F#4 is printed without the sharp it needs"
    );

    let mut hidden = one_staff(vec![bar()]);
    for event in 0..2 {
        chord_at(&mut hidden, 0, event).notes[0].visible = false;
    }
    nothing(&hidden);

    let mut drums = bar();
    drums.attributes.clef = Some(Clef::PERCUSSION);
    nothing(&one_staff(vec![drums]));

    let mut wrong = one_staff(vec![full()]);
    chord_at(&mut wrong, 0, 0).notes[0].accidental = Some(otofu_model::Accidental::Sharp);
    assert_eq!(
        only(&wrong, "sign-missing").message,
        "C4 is printed with a sharp, which it does not sound"
    );
}

#[test]
fn finds_line_open() {
    let marked = |score: &mut Score, bar: usize, event: usize, kind: DirectionKind| {
        chord_at(score, bar, event).directions.push(Direction {
            kind,
            placement: None,
            source_height: None,
            offset: Beats::default(),
            shift: 0,
            align: None,
        });
    };
    let start = DirectionKind::HairpinStart {
        number: 1,
        shape: Hairpin::Crescendo,
    };
    let stop = DirectionKind::HairpinStop { number: 1 };

    let mut score = one_staff(vec![full(), full(), full()]);
    // One hairpin ends where the next of its number starts.
    marked(&mut score, 0, 0, start.clone());
    marked(&mut score, 0, 2, stop.clone());
    marked(&mut score, 0, 2, start.clone());
    marked(&mut score, 0, 3, stop.clone());
    marked(&mut score, 1, 0, DirectionKind::PedalDown { line: false });
    marked(&mut score, 1, 2, DirectionKind::PedalChange);
    marked(&mut score, 1, 3, DirectionKind::PedalUp);
    nothing(&score);

    marked(&mut score, 1, 0, stop);
    marked(&mut score, 2, 0, start);
    marked(&mut score, 2, 1, DirectionKind::PedalDown { line: false });
    let findings = check(&score);
    assert!(
        findings
            .iter()
            .all(|found| found.severity == Severity::Hint)
    );
    assert_eq!(
        lines(&findings),
        [
            "hint line-open: bar 2 P1.1: a hairpin ends without a start",
            "hint line-open: bar 3 P1.1: a crescendo never ends",
            "hint line-open: bar 3 P1.1: the pedal is never released",
        ]
    );
}

#[test]
fn finds_word_open() {
    let syllable = |score: &mut Score, event: usize, text: &str, syllabic| {
        chord_at(score, 0, event).lyrics.push(Lyric {
            number: 1,
            text: text.into(),
            syllabic,
            extend: false,
            align: LyricAlign::default(),
        });
    };
    let mut score = one_staff(vec![full()]);
    syllable(&mut score, 0, "twin", Syllabic::Begin);
    syllable(&mut score, 1, "kle", Syllabic::End);
    nothing(&score);

    syllable(&mut score, 2, "lit", Syllabic::Begin);
    let found = only(&score, "word-open");
    assert_eq!(found.severity, Severity::Hint);
    assert_eq!(
        found.to_string(),
        "hint word-open: bar 1 P1.1, beat 3: \"lit\" of verse 1 ends in a hyphen and no syllable \
         follows"
    );
}

#[test]
fn finds_empty_part() {
    let resting = || measure(vec![Event::Rest(Rest::new(Duration::Measure))]);
    let found = only(
        &score(vec![
            vec![staff(vec![full(), full()])],
            vec![staff(vec![resting(), resting()])],
        ]),
        "empty-part",
    );
    assert_eq!(found.severity, Severity::Hint);
    assert_eq!(found.position, None);
    assert_eq!(
        found.to_string(),
        "hint empty-part: P2: the part has nothing but rests"
    );
}

#[test]
fn passes_over_pickup() {
    let upper = staff(vec![measure(quarters(1)), full(), measure(quarters(3))]);
    let resting = measure(vec![Event::Rest(Rest::new(Duration::Measure))]);
    let lower = staff(vec![resting, full(), measure(quarters(3))]);
    nothing(&score(vec![vec![upper, lower]]));

    // Staves short by different amounts are not a pickup.
    let upper = staff(vec![measure(quarters(1)), full()]);
    let lower = staff(vec![measure(quarters(2)), full()]);
    assert_eq!(check(&score(vec![vec![upper, lower]])).len(), 2);
}

#[test]
fn passes_over_free_metre() {
    let mut first = measure(quarters(2));
    first.attributes.time = Some(TimeSignature::Free);
    nothing(&one_staff(vec![
        first,
        measure(quarters(7)),
        measure(quarters(1)),
    ]));
}

#[test]
fn passes_over_bar_split_at_a_repeat() {
    let bars = || {
        vec![
            full(),
            measure(quarters(3)),
            measure(quarters(1)),
            full(),
            full(),
        ]
    };
    assert_eq!(check(&one_staff(bars())).len(), 2);

    let mut split = bars();
    split[1].right_barline = Barline::RepeatEnd;
    nothing(&one_staff(split));

    let mut split = bars();
    split[2].left_barline = Some(Barline::RepeatStart);
    nothing(&one_staff(split));
}

#[test]
fn passes_over_multi_bar_rest() {
    let short = || measure(vec![Event::Rest(Rest::new(Duration::new(NoteValue::Half)))]);
    let bars = || vec![full(), short(), short(), full()];
    assert_eq!(check(&one_staff(bars())).len(), 2);

    let mut declared = bars();
    declared[1].multiple_rest = Some(2);
    nothing(&one_staff(declared));
}

#[test]
fn passes_over_hidden_staff() {
    let scored = |hidden_in_source| {
        let mut short = measure(quarters(2));
        short.hidden_in_source = hidden_in_source;
        score(vec![vec![
            staff(vec![full(), full(), full()]),
            staff(vec![full(), short, full()]),
        ]])
    };
    assert_eq!(check(&scored(false)).len(), 1);
    nothing(&scored(true));
}

#[test]
fn bars_by_number_and_by_position() {
    // A pickup, then two bars numbered 3.
    let mut score = score(vec![vec![
        staff(vec![full(), full(), full(), full(), full()]),
        staff(vec![full(), full(), full(), full(), full()]),
    ]]);
    for staff in &mut score.parts[0].staves {
        for (measure, number) in staff.measures.iter_mut().zip([0, 1, 3, 3, 4]) {
            measure.number = number;
        }
    }

    assert_eq!(place::bars(&score, "0"), Ok(0..1));
    assert_eq!(place::bars(&score, "0-1"), Ok(0..2));
    assert_eq!(place::bars(&score, "1-"), Ok(1..5));
    assert_eq!(place::bars(&score, "#3-4"), Ok(2..5));
    assert_eq!(place::bars(&score, "all"), Ok(0..5));

    let refused = |text| place::bars(&score, text).unwrap_err().to_string();
    assert_eq!(
        refused("3"),
        "error bar-repeated: 2 bars are numbered 3; say which: #3, #4"
    );
    assert_eq!(
        refused("9"),
        "error bar-unknown: there is no bar 9; the last is 4"
    );
    assert_eq!(
        refused("#6"),
        "error bar-unknown: there is no bar #6; the score has 5 bars"
    );
    assert_eq!(
        refused("4-1"),
        "error bar-range: the bars 4-1 run backwards"
    );
    assert!(refused("two").starts_with("error bar-range:"));

    assert_eq!(place::staff(&score, "P1.2"), Ok((0, 1)));
    assert!(place::staff(&score, "P1").is_err());
    assert!(place::staff(&score, "P2.1").is_err());

    // A finding names a bar by its position where its number is not its own.
    let named = |index| {
        Finding::error("structure", "x")
            .at_bar(&score, index)
            .to_string()
    };
    assert_eq!(named(1), "error structure: bar 1: x");
    assert_eq!(named(2), "error structure: bar #3: x");
}
