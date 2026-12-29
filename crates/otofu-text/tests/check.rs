//! One score for each thing `check` finds, and for each short bar it rightly
//! says nothing about.

use otofu_model::{
    Accidental, Barline, Beats, Chord, Clef, Direction, DirectionKind, Duration, Event, Family,
    Hairpin, Instrument, InstrumentSwitch, Key, Lyric, LyricAlign, Measure, NoteValue,
    NoteheadShape, Part, Pitch, Rest, Score, Spanner, SpannerKind, Staff, Step, Syllabic,
    TimeSignature, Transpose, TupletRatio, Voice,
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
        "error bar-long: bar 2 P1.1: 5 beats written, 4 needed (the file states no metre; 4/4 assumed); 1 beat too many"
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
        "error bar-short: bar 2 P1.1: 2 beats written, 4 needed (the file states no metre; 4/4 assumed); 2 beats are missing from beat 3"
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
        "3 1/2 beats written, 4 needed (the file states no metre; 4/4 assumed); 1/2 beat is missing from beat 4.5"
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
        "hint voice-short: bar 2 P1.2v2: 1 beat written, 4 needed (the file states no metre; 4/4 assumed); the voice stops at beat 2"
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
        "error sign-missing: bar 2 P1.1, beat 1: F#4 is printed without a sharp, so it reads as \
         F4: write F4 if that is meant, or F#4= to print the sharp"
    );

    // What the key makes of the note may be what was meant.
    let mut key = full();
    key.attributes.key = Some(Key::Fifths(1));
    key.voices[0].events[0] = chord(Step::F, 0, NoteValue::Quarter);
    assert_eq!(
        only(&one_staff(vec![key]), "sign-missing").message,
        "F4 is printed without a natural, so it reads as F#4: write F#4 if that is meant, or F4= \
         to print the natural"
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
            "hint line-open: bar 2 P1.1, beat 1: a hairpin ends without a start",
            "hint line-open: bar 3 P1.1, beat 1: a crescendo never ends",
            "hint line-open: bar 3 P1.1, beat 2: the pedal is never released",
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

/// A rest that takes its time and is not printed.
fn gap(value: NoteValue) -> Event {
    Event::Rest(Rest::spacer(Duration::new(value)))
}

fn half() -> Event {
    chord(Step::C, 0, NoteValue::Half)
}

/// A half note of one staff drawn `shift` staves below it.
fn crossed(shift: i8) -> Event {
    let mut event = half();
    if let Event::Chord(chord) = &mut event {
        chord.staff_shift = shift;
    }
    event
}

fn stating(time: TimeSignature, events: Vec<Event>) -> Measure {
    let mut bar = measure(events);
    bar.attributes.time = Some(time);
    bar
}

/// Three bars of one piano, the second holding these voices.
fn piano(upper: Measure, lower: Measure) -> Score {
    score(vec![vec![
        staff(vec![full(), upper, full()]),
        staff(vec![full(), lower, full()]),
    ]])
}

fn codes(score: &Score) -> Vec<&'static str> {
    check(score).iter().map(|finding| finding.code).collect()
}

#[test]
fn passes_over_a_bar_that_crossed_chords_finish() {
    let upper = || measure(vec![half()]);
    let lower = measure(vec![quarter(Step::C), quarter(Step::C), crossed(-1)]);
    nothing(&piano(upper(), lower));

    // A quarter's gap before the barline is left.
    let mut last = quarters(2);
    let mut moved = quarter(Step::C);
    if let Event::Chord(chord) = &mut moved {
        chord.staff_shift = -1;
    }
    last.extend([moved, quarter(Step::C)]);
    assert_eq!(codes(&piano(upper(), measure(last))), ["bar-short"]);
}

#[test]
fn passes_over_a_voice_that_the_other_hand_takes_over() {
    let taken = || {
        let mut bar = measure(vec![gap(NoteValue::Half), half()]);
        bar.voices[0].number = 5;
        bar
    };
    nothing(&piano(measure(vec![half()]), taken()));

    let mut two = full();
    two.voices.push(voice(2, vec![half()]));
    nothing(&piano(two, taken()));

    // An unprinted rest that ends elsewhere says nothing of a voice of another
    // number.
    let mut early = measure(vec![
        gap(NoteValue::Quarter),
        quarter(Step::C),
        quarter(Step::C),
        quarter(Step::C),
    ]);
    early.voices[0].number = 5;
    assert_eq!(codes(&piano(measure(vec![half()]), early)), ["bar-short"]);
}

#[test]
fn passes_over_two_hands_written_as_two_parts() {
    let hand = |events| vec![staff(vec![full(), measure(events), full()])];
    let upper = || hand(vec![half()]);
    let lower = || hand(vec![gap(NoteValue::Half), half()]);
    nothing(&score(vec![upper(), lower()]));

    // Among more parts, that two meet like this says nothing.
    let third = hand(quarters(4));
    assert_eq!(codes(&score(vec![upper(), lower(), third])), ["bar-short"]);
}

#[test]
fn passes_over_bars_before_the_first_stated_metre() {
    let two_four = stating(TimeSignature::new(2, 4), quarters(2));
    nothing(&one_staff(vec![full(), measure(quarters(5)), two_four]));
}

#[test]
fn passes_over_a_cadenza_in_cue_notes() {
    let cued = |from: usize, events: Vec<Event>| {
        let mut bar = measure(events);
        for event in &mut bar.voices[0].events[from..] {
            if let Event::Chord(chord) = event {
                chord.cue = true;
            }
        }
        one_staff(vec![full(), bar, full()])
    };
    nothing(&cued(4, quarters(7)));

    let mut unprinted = quarters(4);
    unprinted.push(gap(NoteValue::Half));
    nothing(&one_staff(vec![full(), measure(unprinted), full()]));

    assert_eq!(codes(&cued(5, quarters(6))), ["bar-long"]);
    // A cue note that starts in the bar and runs past its end.
    let mut across = quarters(3);
    across.push(half());
    assert_eq!(codes(&cued(3, across)), ["bar-long"]);
}

#[test]
fn passes_over_a_bar_parted_with_no_barline() {
    let bars = || {
        vec![
            full(),
            measure(quarters(3)),
            measure(quarters(1)),
            full(),
            full(),
        ]
    };
    let mut parted = bars();
    parted[1].right_barline = Barline::None;
    nothing(&one_staff(parted));

    // Only the two halves of one bar.
    let mut more = bars();
    more[2] = measure(quarters(2));
    more[1].right_barline = Barline::None;
    assert_eq!(codes(&one_staff(more)), ["bar-short", "bar-short"]);
}

#[test]
fn passes_over_a_bar_under_an_unprinted_metre_of_its_own() {
    let mut chart = stating(TimeSignature::new(19, 4), quarters(2));
    chart.attributes.time_hidden = true;
    let after = stating(TimeSignature::new(4, 4), quarters(4));
    nothing(&one_staff(vec![full(), chart.clone(), after]));

    // A hidden metre that holds on measures its bars as any other does.
    assert!(codes(&one_staff(vec![full(), chart, full(), full()])).contains(&"bar-short"));
}

fn fis(shift: i8, sign: Option<Accidental>) -> Event {
    let mut chord = Chord::single(Pitch::new(Step::F, 1, 3), Duration::new(NoteValue::Quarter));
    chord.notes[0].accidental = sign;
    chord.staff_shift = shift;
    Event::Chord(chord)
}

fn quarter_rest() -> Event {
    Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)))
}

#[test]
fn passes_over_a_crossed_note_read_on_the_staff_it_is_drawn_on() {
    let upper = measure(vec![
        quarter_rest(),
        fis(1, None),
        quarter_rest(),
        quarter_rest(),
    ]);
    let mut lower = quarters(3);
    lower.insert(0, fis(0, Some(Accidental::Sharp)));
    nothing(&piano(upper, measure(lower)));
}

/// A quarter note on C4, `quarters` above it, with the sign given.
fn quarter_tone(quarters: i8, sign: Option<Accidental>) -> Event {
    let mut chord = Chord::single(
        Pitch::altered(Step::C, quarters, 4),
        Duration::new(NoteValue::Quarter),
    );
    chord.notes[0].accidental = sign;
    Event::Chord(chord)
}

#[test]
fn quarter_tone_without_its_sign_is_found() {
    let bare = measure(vec![
        quarter_tone(0, None),
        quarter_tone(1, None),
        quarter_tone(1, None),
        quarter_tone(1, Some(Accidental::QuarterSharp)),
    ]);
    assert_eq!(
        only(&one_staff(vec![bare]), "sign-missing").message,
        "Cq#4 is printed without a quarter sharp, so it reads as C4: write C4 if that is \
         meant, or Cq#4= to print the quarter sharp"
    );

    // And where the note would read as a quarter tone without its sign.
    let back = measure(vec![
        quarter_tone(1, Some(Accidental::QuarterSharp)),
        quarter_tone(0, None),
        quarter_tone(0, None),
        quarter_tone(0, None),
    ]);
    assert_eq!(
        only(&one_staff(vec![back]), "sign-missing").message,
        "C4 is printed without a natural, so it reads as Cq#4: write Cq#4 if that is meant, \
         or C4= to print the natural"
    );
}

#[test]
fn quarter_tone_with_another_sign_is_found() {
    let with = |sign| {
        let mut events = vec![quarter_tone(1, Some(sign))];
        events.extend((0..3).map(|_| quarter_tone(1, None)));
        one_staff(vec![measure(events)])
    };
    nothing(&with(Accidental::QuarterSharp));
    nothing(&with(Accidental::NaturalUp));
    nothing(&with(Accidental::SharpDown));
    assert_eq!(
        only(&with(Accidental::QuarterFlat), "sign-missing").message,
        "Cq#4 is printed with a quarter flat, which it does not sound"
    );
    assert_eq!(
        only(&with(Accidental::Sharp), "sign-missing").message,
        "Cq#4 is printed with a sharp, which it does not sound"
    );
}

#[test]
fn finds_sign_missing_on_the_staff_drawn_on() {
    let mut upper = measure(vec![
        fis(1, None),
        quarter_rest(),
        quarter_rest(),
        quarter_rest(),
    ]);
    // The same line of the upper staff, with its sign, says nothing here.
    upper.voices.push(voice(2, {
        let mut events = vec![fis(0, Some(Accidental::Sharp))];
        events.extend(quarters(3));
        events
    }));
    let found = only(&piano(upper, full()), "sign-missing");
    assert_eq!((found.staff, found.voice), (Some(2), None));
    assert_eq!(
        found.to_string(),
        "error sign-missing: bar 2 P1.2, beat 1: F#3 is printed without a sharp, so it reads as \
         F3: write F3 if that is meant, or F#3= to print the sharp (a note of P1.1)"
    );
}

#[test]
fn finds_tuplet_open_before_a_later_tuplet() {
    let triplet = |start, stop| {
        let duration = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), duration);
        (chord.tuplet_start, chord.tuplet_stop) = (start, stop);
        Event::Chord(chord)
    };
    let mut events = quarters(2);
    events.extend([
        triplet(true, false),
        triplet(false, false),
        triplet(false, false),
        triplet(true, false),
        triplet(false, false),
        triplet(false, true),
    ]);
    let found = only(
        &one_staff(vec![full(), measure(events), full()]),
        "tuplet-open",
    );
    assert_eq!(found.beat.as_deref(), Some("3"));
}

fn mark(score: &mut Score, bar: usize, event: usize, kind: DirectionKind) {
    chord_at(score, bar, event).directions.push(Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    });
}

#[test]
fn finds_line_open_at_the_hairpin_left_open() {
    let start = |shape| DirectionKind::HairpinStart { number: 1, shape };
    let mut score = one_staff(vec![full(), full(), full()]);
    mark(&mut score, 0, 1, start(Hairpin::Crescendo));
    mark(&mut score, 1, 0, start(Hairpin::Diminuendo));
    mark(&mut score, 1, 2, DirectionKind::HairpinStop { number: 1 });
    assert_eq!(
        only(&score, "line-open").to_string(),
        "hint line-open: bar 1 P1.1, beat 2: a crescendo never ends"
    );
}

#[test]
fn passes_over_a_pedal_put_down_twice_and_let_up_twice() {
    let down = DirectionKind::PedalDown { line: false };
    let mut score = one_staff(vec![full(), full(), full()]);
    mark(&mut score, 0, 0, down.clone());
    mark(&mut score, 0, 0, down.clone());
    mark(&mut score, 1, 0, DirectionKind::PedalUp);
    mark(&mut score, 1, 0, DirectionKind::PedalUp);
    nothing(&score);

    // The next time it is put down, what was not let up before is forgotten.
    let mut score = one_staff(vec![full(), full(), full()]);
    mark(&mut score, 0, 0, down.clone());
    mark(&mut score, 0, 1, down.clone());
    mark(&mut score, 0, 2, DirectionKind::PedalUp);
    mark(&mut score, 1, 0, down);
    mark(&mut score, 1, 1, DirectionKind::PedalUp);
    mark(&mut score, 2, 0, DirectionKind::PedalUp);
    assert_eq!(only(&score, "line-open").bar, Some(3));
}

fn sing(score: &mut Score, bar: usize, event: usize, text: &str, syllabic: Syllabic) {
    chord_at(score, bar, event).lyrics.push(Lyric {
        number: 1,
        text: text.into(),
        syllabic,
        extend: false,
        align: LyricAlign::default(),
    });
}

#[test]
fn finds_word_open_in_mid_song() {
    let mut score = one_staff(vec![full()]);
    sing(&mut score, 0, 0, "lit", Syllabic::Begin);
    sing(&mut score, 0, 1, "star", Syllabic::Single);
    assert_eq!(
        only(&score, "word-open").to_string(),
        "hint word-open: bar 1 P1.1, beat 1: \"lit\" of verse 1 ends in a hyphen and a new word \
         follows"
    );
}

#[test]
fn passes_over_a_word_that_the_other_hand_finishes() {
    let handed = measure(vec![
        quarter(Step::C),
        quarter(Step::C),
        gap(NoteValue::Half),
    ]);
    let other = measure(vec![gap(NoteValue::Half), half()]);
    let mut score = score(vec![
        vec![staff(vec![handed, full()])],
        vec![staff(vec![other, full()])],
    ]);
    sing(&mut score, 0, 1, "a", Syllabic::Begin);
    sing(&mut score, 1, 0, "e", Syllabic::Begin);
    sing(&mut score, 1, 1, "ven", Syllabic::End);
    nothing(&score);
}

#[test]
fn passes_over_a_tie_from_a_voice_said_to_stop_short() {
    let mut score = one_staff(vec![full(), measure(quarters(2)), full(), full()]);
    tie(&mut score, (1, 1), (2, 1));
    assert_eq!(codes(&score), ["bar-short"]);
}

#[test]
fn passes_over_an_unprinted_voice() {
    let mut bar = full();
    bar.voices.push(voice(2, vec![gap(NoteValue::Half)]));
    nothing(&one_staff(vec![full(), bar, full()]));
}

#[test]
fn passes_over_the_rounding_of_a_source() {
    let ticks = |count| {
        let mut events = quarters(3);
        events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::Exact(Beats::new(count, 3360)),
        )));
        one_staff(vec![full(), measure(events), full()])
    };
    nothing(&ticks(839));
    nothing(&ticks(841));
    assert_eq!(codes(&ticks(820)), ["bar-short"]);
}

#[test]
fn finds_bar_short_saying_that_no_metre_is_stated() {
    let found = only(
        &one_staff(vec![full(), measure(quarters(3)), full()]),
        "bar-short",
    );
    assert_eq!(
        found.message,
        "3 beats written, 4 needed (the file states no metre; 4/4 assumed); 1 beat is missing \
         from beat 4"
    );

    let mut stated = one_staff(vec![full(), measure(quarters(3)), full()]);
    stated.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::new(4, 4));
    assert_eq!(
        only(&stated, "bar-short").message,
        "3 beats written, 4 needed; 1 beat is missing from beat 4"
    );
}

#[test]
fn says_voice_short_once_for_the_file() {
    let short = || {
        let mut bar = full();
        bar.voices.push(voice(2, quarters(1)));
        bar
    };
    let first = stating(TimeSignature::new(4, 4), quarters(4));
    let score = one_staff(vec![first, short(), short(), short(), short(), full()]);
    let found = check(&score);
    assert_eq!(found.len(), 4);
    assert_eq!(
        check::report(&score, &found),
        [
            "hint voice-short: 4 further voices stop before their bar ends: bar 2 P1.1v2, bar 3 \
          P1.1v2, bar 4 P1.1v2 \u{2026}"
        ]
    );
}

#[test]
fn says_once_that_a_file_gives_no_signs() {
    let sharp = || chord(Step::F, 1, NoteValue::Quarter);
    let bar = || measure(vec![sharp(), sharp(), sharp(), sharp()]);
    let mut score = one_staff(vec![bar(), bar()]);
    let found = check(&score);
    assert_eq!(
        check::report(&score, &found),
        [
            "error sign-missing: the file gives no signs; 2 notes need one, the first: bar 1 P1.1, \
          beat 1: F#4 is printed without a sharp"
        ]
    );

    // With one sign printed, each is said for itself.
    chord_at(&mut score, 0, 0).notes[0].accidental = Some(Accidental::Sharp);
    assert_eq!(check(&score).len(), 1);
    let mut third = one_staff(vec![bar(), bar(), bar()]);
    chord_at(&mut third, 0, 0).notes[0].accidental = Some(Accidental::Sharp);
    assert_eq!(check::report(&third, &check(&third)).len(), 2);
}

/// A score of one part of that name, holding one bar with these notes.
fn named(name: &str, pitches: &[Pitch]) -> Score {
    let mut events: Vec<Event> = pitches
        .iter()
        .map(|&pitch| Event::Chord(Chord::single(pitch, Duration::new(NoteValue::Quarter))))
        .collect();
    while events.len() < 4 {
        events.push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    }
    let mut score = one_staff(vec![measure(events)]);
    score.parts[0].name = Some(name.to_string());
    score
}

fn natural(step: Step, octave: i8) -> Pitch {
    Pitch::new(step, 0, octave)
}

fn ranges(score: &Score) -> Vec<Finding> {
    let mut found = check(score);
    found.retain(|finding| finding.code == "range");
    found
}

/// Whether a part of that name is said to lack the note.
fn lacks(name: &str, pitch: Pitch) -> bool {
    !ranges(&named(name, &[pitch])).is_empty()
}

fn words(score: &mut Score, text: &str) {
    let kind = DirectionKind::Words {
        text: text.to_string(),
        italic: false,
        bold: false,
        size: None,
    };
    mark(score, 0, 0, kind);
}

#[test]
fn finds_range() {
    let score = named("Flute", &[natural(Step::G, 3)]);
    let found = only(&score, "range");
    assert_eq!(found.severity, Severity::Hint);
    assert_eq!(
        found.to_string(),
        "hint range: bar 1 P1.1, beat 1: G3 is below the range of Flute (B3 to D7)"
    );
    assert!(!lacks("Flute", natural(Step::B, 3)));
    assert!(!lacks("Flute", natural(Step::D, 7)));
    assert!(lacks("Flute", natural(Step::E, 7)));
}

#[test]
fn range_counts_the_sounding_pitch() {
    // A written E3 sounds D3, the lowest a clarinet in B flat has.
    let mut score = named("Clarinet in B\u{266d}", &[natural(Step::C, 3)]);
    score.parts[0].transpose = Some(Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    });
    assert_eq!(
        only(&score, "range").message,
        "the written C3 sounds Bb2, below the range of Clarinet in B\u{266d} (C#3 to Eb7)"
    );
    *chord_at(&mut score, 0, 0) =
        Chord::single(natural(Step::E, 3), Duration::new(NoteValue::Quarter));
    score.assign_ids();
    assert!(ranges(&score).is_empty());
}

#[test]
fn range_says_nothing_for_an_unknown_name() {
    let low = natural(Step::C, 1);
    for name in [
        "Melody",
        "",
        "Woodwind",
        "Strings",
        "Percussion",
        "Mallets",
        "Part 1\nC / B\u{266d}",
        // Instruments without a range that read much like one with.
        "Bass Flute",
        "Contrabass Clarinet",
        "Alto Clarinet",
        "Basset Horn",
        "Corno di bassetto",
        "Baritone Horn",
        "Wagner Tuba",
        "Viola da gamba",
        "Violoncello piccolo",
        "Piccolo Trumpet",
        "Oboe d'amore",
        "Electric Guitar",
        "Recorder",
        "Tenor Recorder",
        "A. Flute",
        "B. Cl.",
        // Keys the sources' ranges are not of.
        "Flute in G",
        "Trumpet in D",
        "E\u{266d} Cornet",
        "Horn in A",
        "Horn in E\u{266d}",
        "Clarinet (in D)",
        "Flute / Mallets",
        "バスフルート",
        "エレキギター",
    ] {
        assert!(!lacks(name, low), "{name:?}");
    }
}

#[test]
fn the_range_is_the_instruments() {
    let of = |name: &str, instrument, pitch| {
        let mut score = named(name, &[pitch]);
        score.parts[0].instrument = Some(instrument);
        ranges(&score)
    };
    assert_eq!(
        of("Melody", Instrument::Flute, natural(Step::G, 3))[0].message,
        "G3 is below the range of Flute (B3 to D7)"
    );
    assert!(of("Flute", Instrument::Tuba, natural(Step::G, 3)).is_empty());
    assert!(of("Flute", Instrument::Flugelhorn, natural(Step::C, 1)).is_empty());

    // Every instrument the words read have a range for is read by its English
    // name, and no other is.
    let without: Vec<Instrument> = Instrument::all()
        .iter()
        .filter(|row| row.family != Family::Staves)
        .filter(|row| {
            let mut score = named("", &[natural(Step::C, 0)]);
            score.parts[0].instrument = Some(row.instrument);
            sing(&mut score, 0, 0, "la", Syllabic::Single);
            ranges(&score).is_empty()
        })
        .map(|row| row.instrument)
        .collect();
    use Instrument::*;
    assert_eq!(
        without,
        [
            Flugelhorn,
            Percussion,
            DrumSet,
            Organ,
            ElectricPiano,
            Synthesizer,
            ElectricGuitar,
            Voice,
            MezzoSoprano,
            Baritone
        ]
    );
}

#[test]
fn range_reads_the_name() {
    let c1 = natural(Step::C, 1);
    for name in [
        "Flutes",
        "Flute 1",
        "2nd B\u{266d} Trumpet",
        "Horn in F",
        "Eb Alto Saxophone",
        "F Horn",
        "Trumpets in C",
        "clarinet in A",
        "B\u{266d} Bass Clarinet",
        "Clarinet (in A)",
        "Alto Flute in G",
        "Violino II",
        "Solo Cello (optional)",
        "Kleine Flöte",
        "ヴァイオリン",
        "第1ヴィオラ",
    ] {
        assert!(lacks(name, c1), "{name:?}");
    }
    // Where a name lists several instruments, or does not tell which of them
    // it means, the part may play what any of them has.
    assert!(!lacks("Flute/Piccolo", natural(Step::C, 4)));
    assert!(!lacks("Flute/Piccolo", natural(Step::C, 8)));
    assert!(lacks("Flute/Piccolo", natural(Step::A, 3)));
    assert!(!lacks("Clarinet (Bass Clarinet)", natural(Step::B, 1)));
    assert!(lacks("Clarinet", natural(Step::B, 1)));
    assert!(!lacks("Clarinet\nin B", natural(Step::A, 6)));
    assert!(!lacks("B Clarinet", natural(Step::B, 1)));
    assert!(!lacks("Trombone", natural(Step::F, 1)));
    assert!(lacks("Tenor Trombone", natural(Step::F, 1)));
    assert!(!lacks("Saxophone", natural(Step::D, 2)));
    assert!(lacks("Alto Sax", natural(Step::D, 2)));
    assert!(lacks("Contrabass", natural(Step::A, 0)));
    assert!(!lacks("C. Bassoon", natural(Step::B, 0)));
    // The source leaves the top of a guitar to the player.
    assert!(!lacks("Guitar", natural(Step::C, 7)));
    assert!(lacks("Guitar", natural(Step::D, 2)));
}

#[test]
fn range_of_a_voice_needs_lyrics() {
    let low = natural(Step::C, 1);
    for name in ["Soprano", "Alto", "Tenor", "Bass", "Soprano\nAlto"] {
        let mut score = named(name, &[low]);
        assert!(ranges(&score).is_empty(), "{name:?} may be no voice");
        sing(&mut score, 0, 0, "la", Syllabic::Single);
        assert_eq!(ranges(&score).len(), 1, "{name:?}");
    }
    let mut score = named("Tenor\nBass", &[natural(Step::C, 2)]);
    sing(&mut score, 0, 0, "la", Syllabic::Single);
    assert!(ranges(&score).is_empty(), "a bass has it");
    let mut score = named("Choir", &[low]);
    sing(&mut score, 0, 0, "la", Syllabic::Single);
    assert!(ranges(&score).is_empty());
}

#[test]
fn range_is_dropped_where_the_part_changes() {
    let low = natural(Step::G, 3);
    let hinted = |name: &str, text: &str| {
        let mut score = named(name, &[low]);
        words(&mut score, text);
        !ranges(&score).is_empty()
    };
    for text in [
        "take piccolo",
        "to Alto Flute",
        "Picc.",
        "muta in Sol",
        "Flauto contralto",
        "ピッコロに持ち替え",
        "Natural Harmonic",
    ] {
        assert!(!hinted("Flute", text), "{text:?}");
    }
    for text in [
        "dolce",
        "a tempo",
        "To Coda",
        "Flute 1",
        "cresc. poco a poco",
    ] {
        assert!(hinted("Flute", text), "{text:?}");
    }
    let mut drop = named("Guitar", &[natural(Step::D, 2)]);
    words(&mut drop, "Tuning D-A-D-G-B-D");
    assert!(ranges(&drop).is_empty());
}

#[test]
fn range_of_a_part_written_at_the_octave() {
    // Without a word of the octave, a double bass note may be meant to sound
    // where it is written or an octave under it.
    let written = natural(Step::E, 4);
    assert!(!lacks("Double Bass", written));
    assert!(lacks("Double Bass", natural(Step::E, 5)));
    let mut stated = named("Double Bass", &[written]);
    stated.parts[0].staves[0].measures[0].attributes.clef = Some(Clef {
        octave_change: -1,
        ..Clef::BASS
    });
    assert_eq!(ranges(&stated).len(), 1);
    let mut stated = named("Double Bass", &[natural(Step::E, 5)]);
    stated.parts[0].transpose = Some(Transpose {
        chromatic: 0,
        diatonic: 0,
        octave_change: -1,
    });
    assert_eq!(
        only(&stated, "range").message,
        "the written E5 sounds E4, above the range of Double Bass (B0 to C4)"
    );
    // The same for a piccolo, which sounds above what is written.
    assert!(!lacks("Piccolo", natural(Step::D, 4)));
    assert!(lacks("Piccolo", natural(Step::C, 4)));
}

#[test]
fn range_passes_over_notes_that_are_not_played_as_written() {
    let low = natural(Step::C, 1);
    let flute = || named("Flute", &[low]);
    assert_eq!(ranges(&flute()).len(), 1);

    let mut score = flute();
    chord_at(&mut score, 0, 0).notes[0].visible = false;
    assert!(ranges(&score).is_empty(), "hidden");

    let mut score = flute();
    chord_at(&mut score, 0, 0).cue = true;
    assert!(ranges(&score).is_empty(), "cue");

    let mut score = flute();
    chord_at(&mut score, 0, 0).notes[0].head = NoteheadShape::Diamond;
    assert!(ranges(&score).is_empty(), "harmonic");

    let mut score = flute();
    score.parts[0].staves[0].measures[0].attributes.clef = Some(Clef::PERCUSSION);
    assert!(ranges(&score).is_empty(), "percussion");

    // A note under an octave line is held as it sounds.
    let mut score = named("Flute", &[natural(Step::C, 7), natural(Step::D, 7)]);
    let from = chord_at(&mut score, 0, 0).id;
    let to = chord_at(&mut score, 0, 1).id;
    let kind = SpannerKind::OctaveLine { octaves: 1 };
    score.parts[0].spanners.push(Spanner::new(kind, from, to));
    assert!(ranges(&score).is_empty());
}

#[test]
fn range_is_one_line_a_part() {
    let notes = [
        natural(Step::G, 3),
        natural(Step::C, 5),
        natural(Step::F, 3),
    ];
    let mut score = named("Flute", &notes);
    let found = ranges(&score);
    assert_eq!(found.len(), 2, "each note is a finding of its own");
    assert_eq!(
        check::report(&score, &found),
        [
            "hint range: P1: 2 notes are below the range of Flute (B3 to D7), the lowest F3; the \
          first: bar 1 P1.1, beat 1"
        ]
    );

    *chord_at(&mut score, 0, 1) =
        Chord::single(natural(Step::G, 7), Duration::new(NoteValue::Quarter));
    score.assign_ids();
    assert_eq!(
        check::report(&score, &ranges(&score)),
        [
            "hint range: P1: 3 notes are outside the range of Flute (B3 to D7), the lowest F3, \
          the highest G7; the first: bar 1 P1.1, beat 1"
        ]
    );
}

#[test]
fn switch_range_is_its_instruments() {
    let bar = |pitches: [Pitch; 4]| {
        let chords = pitches.map(|pitch| Chord::single(pitch, Duration::new(NoteValue::Quarter)));
        measure(chords.map(Event::Chord).to_vec())
    };
    let (g3, c4, c5) = (
        natural(Step::G, 3),
        natural(Step::C, 4),
        natural(Step::C, 5),
    );
    let mut score = one_staff(vec![
        bar([g3, g3, c4, c5]),
        bar([c4, c4, c5, c5]),
        bar([c4, c4, c5, c5]),
        bar([g3, g3, g3, g3]),
    ]);
    score.parts[0].instrument = Some(Instrument::Flute);
    score.parts[0].name = Some("Melody".to_string());
    let switch = |instrument: Option<Instrument>, transpose| {
        Some(InstrumentSwitch {
            instrument,
            transpose,
            short: None,
        })
    };
    let piccolo = Instrument::Piccolo;
    let measures = &mut score.parts[0].staves[0].measures;
    measures[1].attributes.switch = switch(Some(piccolo), piccolo.row().transpose);
    measures[2].attributes.switch = switch(Some(Instrument::Flute), None);
    // Neither the switch nor the name says what this is, so nothing is said of
    // its range.
    measures[3].attributes.switch = switch(None, Instrument::ClarinetBFlat.row().transpose);
    words(&mut score, "to Picc.");

    assert_eq!(
        check::report(&score, &check(&score)),
        [
            "hint range: P1: 2 notes are below the range of Flute (B3 to D7), the lowest G3; \
             the first: bar 1 P1.1, beat 1",
            "hint range: P1: 2 notes are below the range of Piccolo (D5 to C8), the lowest C5; \
             the first: bar 2 P1.1, beat 1",
        ]
    );

    // Without a switch the words leave it open what plays.
    for measure in &mut score.parts[0].staves[0].measures {
        measure.attributes.switch = None;
    }
    assert!(ranges(&score).is_empty());
}
