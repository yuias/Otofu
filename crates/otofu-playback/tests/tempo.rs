use otofu_model::{
    Articulation, Barline, Beats, CaesuraShape, Chord, Direction, DirectionKind, Duration,
    Enclosure, EndingStop, Event, Fermata, FermataShape, LineEnd, Measure, NoteValue, Part, Pitch,
    Rest, Score, Spanner, SpannerKind, Staff, Step, TimeSignature, Voice,
};
use otofu_playback::{PPQ, Performance, Tempo, Tick, perform, played_order};

const QUARTER: Tick = PPQ;
const BAR: Tick = 4 * PPQ;

fn mark_of(beat: NoteValue, dots: u8, text: &str, offset: Beats) -> Direction {
    Direction {
        kind: DirectionKind::Metronome {
            beat,
            dots,
            per_minute: text.into(),
            parentheses: false,
        },
        placement: None,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    }
}

/// A quarter-note mark, written in front of its event.
fn mark(text: &str) -> Direction {
    mark_of(NoteValue::Quarter, 0, text, Beats::default())
}

/// A bar of four quarter notes with the directions at the given events.
fn bar(directions: Vec<(usize, Direction)>) -> Measure {
    let mut voice = Voice::new(1);
    for _ in 0..4 {
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Quarter),
        )));
    }
    for (event, direction) in directions {
        voice.events[event].directions_mut().push(direction);
    }
    let mut measure = Measure::default();
    measure.voices.push(voice);
    measure
}

fn score(parts: Vec<Vec<Measure>>) -> Score {
    let mut score = Score {
        parts: parts
            .into_iter()
            .map(|measures| Part {
                staves: vec![Staff::new(measures)],
                ..Part::default()
            })
            .collect(),
        ..Score::default()
    };
    score.assign_ids();
    score
}

fn one_part(measures: Vec<Measure>) -> Score {
    score(vec![measures])
}

/// Every performance keeps the tempo map's form, whatever the score.
fn checked(performance: Performance) -> Performance {
    let tempos = &performance.tempos;
    assert_eq!(tempos.first().map(|tempo| tempo.at), Some(0));
    for pair in tempos.windows(2) {
        assert!(pair[0].at < pair[1].at, "ticks rise: {tempos:?}");
        assert_ne!(
            pair[0].quarters_per_minute, pair[1].quarters_per_minute,
            "no repeated tempo: {tempos:?}"
        );
    }
    performance
}

fn play(score: &Score) -> Performance {
    checked(perform(score, &played_order(score)))
}

fn tempos(performance: &Performance) -> Vec<(Tick, f64)> {
    performance
        .tempos
        .iter()
        .map(|tempo| (tempo.at, tempo.quarters_per_minute))
        .collect()
}

fn tempo_at(performance: &Performance, at: Tick) -> f64 {
    performance
        .tempos
        .iter()
        .rev()
        .find(|tempo| tempo.at <= at)
        .map(|tempo| tempo.quarters_per_minute)
        .expect("the first tempo is at 0")
}

/// The tempo of a bar after a bar of 90, which stays when the mark is ignored.
fn after_ninety(direction: Direction) -> f64 {
    let score = one_part(vec![bar(vec![(0, mark("90"))]), bar(vec![(0, direction)])]);
    tempo_at(&play(&score), BAR)
}

#[test]
fn no_mark_gives_120() {
    let performance = play(&one_part(vec![bar(vec![]), bar(vec![])]));
    assert_eq!(
        performance.tempos,
        [Tempo {
            at: 0,
            quarters_per_minute: 120.0
        }]
    );
}

#[test]
fn quarter_dotted_quarter_and_half_beats_are_counted_in_quarters() {
    for (beat, dots, text, expected) in [
        (NoteValue::Quarter, 0, "100", 100.0),
        (NoteValue::Quarter, 1, "80", 120.0),
        (NoteValue::Half, 0, "50", 100.0),
        (NoteValue::Half, 1, "40", 120.0),
        (NoteValue::Eighth, 0, "200", 100.0),
        (NoteValue::Eighth, 1, "200", 150.0),
        (NoteValue::Quarter, 2, "80", 140.0),
    ] {
        let score = one_part(vec![bar(vec![(
            0,
            mark_of(beat, dots, text, Beats::default()),
        )])]);
        assert_eq!(
            tempos(&play(&score)),
            [(0, expected)],
            "{beat:?} with {dots} dots = {text}"
        );
    }
}

#[test]
fn the_first_number_of_the_text_is_the_rate() {
    for (text, expected) in [
        ("120", 120.0),
        ("c. 100", 100.0),
        ("ca.100", 100.0),
        ("c.100", 100.0),
        ("100-132", 100.0),
        ("100 - 132", 100.0),
        ("= 96", 96.0),
        (" 96 ", 96.0),
        ("92.5", 92.5),
        ("92.5.3", 92.5),
        ("100.", 100.0),
        ("\u{ff11}\u{ff10}\u{ff10}", 100.0),
        ("about 70 or 80", 70.0),
    ] {
        assert_eq!(
            tempos(&play(&one_part(vec![bar(vec![(0, mark(text))])]))),
            [(0, expected)],
            "{text:?}"
        );
    }
}

#[test]
fn text_without_a_number_or_out_of_range_leaves_the_tempo_alone() {
    for text in [
        "",
        "   ",
        "fast",
        "c. ",
        ".4",
        "4",
        "1001",
        "0",
        &"9".repeat(400),
    ] {
        assert_eq!(after_ninety(mark(text)), 90.0, "{text:?}");
    }
    // The range is of quarter notes per minute, after the beat is applied.
    assert_eq!(
        after_ninety(mark_of(NoteValue::Half, 0, "600", Beats::default())),
        90.0
    );
    assert_eq!(
        after_ninety(mark_of(NoteValue::Eighth, 0, "8", Beats::default())),
        90.0
    );
    assert_eq!(after_ninety(mark("5")), 5.0);
    assert_eq!(after_ninety(mark("1000")), 1000.0);
}

#[test]
fn an_ignored_mark_at_the_start_leaves_the_default() {
    let score = one_part(vec![bar(vec![(0, mark("fast"))])]);
    assert_eq!(tempos(&play(&score)), [(0, 120.0)]);
}

#[test]
fn a_mark_sounds_where_it_stands_in_the_bar() {
    let score = one_part(vec![
        bar(vec![(2, mark("90"))]),
        bar(vec![(1, mark("100"))]),
    ]);
    assert_eq!(
        tempos(&play(&score)),
        [(0, 120.0), (2 * QUARTER, 90.0), (BAR + QUARTER, 100.0)]
    );
}

#[test]
fn a_mark_on_a_rest_sounds() {
    let mut measure = bar(vec![]);
    let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
    rest.directions.push(mark("90"));
    measure.voices[0].events[1] = Event::Rest(rest);
    assert_eq!(
        tempos(&play(&one_part(vec![measure]))),
        [(0, 120.0), (QUARTER, 90.0)]
    );
}

#[test]
fn a_mark_at_the_very_start_is_one_entry() {
    let score = one_part(vec![bar(vec![(0, mark("96"))])]);
    assert_eq!(tempos(&play(&score)), [(0, 96.0)]);
}

#[test]
fn an_equal_mark_adds_nothing() {
    let score = one_part(vec![
        bar(vec![(0, mark("96"))]),
        bar(vec![(0, mark("96")), (2, mark("96"))]),
        bar(vec![(1, mark("120"))]),
    ]);
    assert_eq!(
        tempos(&play(&score)),
        [(0, 96.0), (2 * BAR + QUARTER, 120.0)]
    );
}

#[test]
fn the_same_mark_in_two_parts_is_one_change() {
    let part = || vec![bar(vec![]), bar(vec![(0, mark("90"))])];
    assert_eq!(
        tempos(&play(&score(vec![part(), part()]))),
        [(0, 120.0), (BAR, 90.0)]
    );
}

#[test]
fn marks_that_disagree_at_one_moment_follow_the_first_part() {
    let part = |text| vec![bar(vec![(1, mark(text))]), bar(vec![])];
    for (parts, expected) in [(("90", "100"), 90.0), (("100", "90"), 100.0)] {
        let performance = play(&score(vec![part(parts.0), part(parts.1)]));
        assert_eq!(
            tempos(&performance),
            [(0, 120.0), (QUARTER, expected)],
            "{parts:?}"
        );
        // The bar after it carries the same one.
        assert_eq!(tempo_at(&performance, BAR), expected);
    }
    // Within a staff, the first voice is first.
    let mut measure = bar(vec![(0, mark("90"))]);
    let mut second = bar(vec![(0, mark("100"))]).voices.remove(0);
    second.number = 2;
    measure.voices.push(second);
    assert_eq!(tempos(&play(&one_part(vec![measure]))), [(0, 90.0)]);
}

#[test]
fn marks_at_different_moments_in_different_parts_are_all_kept() {
    let score = score(vec![
        vec![bar(vec![(1, mark("90"))])],
        vec![bar(vec![(3, mark("100"))])],
    ]);
    assert_eq!(
        tempos(&play(&score)),
        [(0, 120.0), (QUARTER, 90.0), (3 * QUARTER, 100.0)]
    );
}

#[test]
fn an_offset_moves_the_mark_inside_its_bar() {
    let eighth = Beats::new(1, 8);
    let score = one_part(vec![
        bar(vec![(1, mark_of(NoteValue::Quarter, 0, "90", eighth))]),
        // Before the bar's start, so at the start.
        bar(vec![(0, mark_of(NoteValue::Quarter, 0, "100", -eighth))]),
        // Before its event, but inside the bar.
        bar(vec![(2, mark_of(NoteValue::Quarter, 0, "110", -eighth))]),
    ]);
    assert_eq!(
        tempos(&play(&score)),
        [
            (0, 120.0),
            (QUARTER + QUARTER / 2, 90.0),
            (BAR, 100.0),
            (2 * BAR + 2 * QUARTER - QUARTER / 2, 110.0),
        ]
    );
}

#[test]
fn a_mark_past_its_bar_applies_from_the_next_written_bar() {
    let past = Beats::new(1, 2);
    let score = one_part(vec![
        bar(vec![(3, mark_of(NoteValue::Quarter, 0, "90", past))]),
        bar(vec![]),
        bar(vec![]),
    ]);
    // Never at a tick of its own bar, which is where another bar may start.
    assert_eq!(
        tempos(&checked(perform(&score, &[0, 0, 1]))),
        [(0, 120.0), (2 * BAR, 90.0)]
    );
    assert_eq!(tempos(&checked(perform(&score, &[0, 0]))), [(0, 120.0)]);
    assert_eq!(
        tempos(&checked(perform(&score, &[2]))),
        [(0, 90.0)],
        "starting later is as if the bars before had played"
    );
}

#[test]
fn a_mark_on_a_hidden_staff_or_in_a_later_voice_counts() {
    let mut hidden = bar(vec![(1, mark("90"))]);
    hidden.hidden_in_source = true;
    let mut later = bar(vec![]);
    later.voices.push({
        let mut voice = bar(vec![(2, mark("100"))]).voices.remove(0);
        voice.number = 2;
        voice
    });
    let part = Part {
        staves: vec![
            Staff::new(vec![bar(vec![]), later]),
            Staff::new(vec![hidden, bar(vec![])]),
        ],
        ..Part::default()
    };
    let mut score = Score {
        parts: vec![part],
        ..Score::default()
    };
    score.assign_ids();
    assert_eq!(
        tempos(&play(&score)),
        [(0, 120.0), (QUARTER, 90.0), (BAR + 2 * QUARTER, 100.0)]
    );
}

/// Bars 1 and 2 repeat as [0, 1, 2, 1, 2, 3]; the mark is in bar 2.
fn repeated(first_mark: Vec<(usize, Direction)>) -> Score {
    let mut one = bar(vec![]);
    one.left_barline = Some(Barline::RepeatStart);
    let mut two = bar(first_mark);
    two.right_barline = Barline::RepeatEnd;
    one_part(vec![bar(vec![]), one, two, bar(vec![])])
}

#[test]
fn a_mark_in_a_repeat_gives_the_old_tempo_back_on_the_second_pass() {
    let score = repeated(vec![(2, mark("90"))]);
    let performance = play(&score);
    assert_eq!(
        performance
            .bars
            .iter()
            .map(|bar| bar.measure)
            .collect::<Vec<_>>(),
        [0, 1, 2, 1, 2, 3]
    );
    assert_eq!(
        tempos(&performance),
        [
            (0, 120.0),
            (2 * BAR + 2 * QUARTER, 90.0),
            (3 * BAR, 120.0),
            (4 * BAR + 2 * QUARTER, 90.0),
        ],
        "the bar after the repeat starts at 90 as it was left, so adds nothing"
    );
}

#[test]
fn a_mark_before_a_repeat_is_the_tempo_of_every_pass() {
    let score = {
        let mut score = repeated(vec![]);
        score.parts[0].staves[0].measures[0].voices[0].events[0]
            .directions_mut()
            .push(mark("90"));
        score
    };
    assert_eq!(tempos(&play(&score)), [(0, 90.0)]);
}

#[test]
fn a_mark_only_in_the_first_ending_carries_on_in_written_order() {
    // [0, 1, 0, 2]: bar 1 is the first ending and bar 2 the second.
    let mut opening = bar(vec![]);
    opening.left_barline = Some(Barline::RepeatStart);
    let mut one = bar(vec![(1, mark("90"))]);
    one.ending_start = Some(vec![1]);
    one.ending_stop = Some(EndingStop::Hooked);
    one.right_barline = Barline::RepeatEnd;
    let mut two = bar(vec![]);
    two.ending_start = Some(vec![2]);
    two.ending_stop = Some(EndingStop::Open);
    let score = one_part(vec![opening, one, two]);
    let performance = play(&score);
    assert_eq!(
        performance
            .bars
            .iter()
            .map(|bar| bar.measure)
            .collect::<Vec<_>>(),
        [0, 1, 0, 2]
    );
    assert_eq!(
        tempos(&performance),
        [
            (0, 120.0),
            (BAR + QUARTER, 90.0),
            (2 * BAR, 120.0),
            (3 * BAR, 90.0)
        ],
        "the second ending follows the first in the score, so it has the mark's tempo"
    );
}

#[test]
fn a_mark_in_a_bar_that_is_not_played_still_counts_for_the_next() {
    let score = one_part(vec![bar(vec![]), bar(vec![(0, mark("90"))]), bar(vec![])]);
    assert_eq!(
        tempos(&checked(perform(&score, &[0, 2]))),
        [(0, 120.0), (BAR, 90.0)]
    );
}

#[test]
fn starting_in_the_middle_sounds_as_after_playing_up_to_there() {
    let mut scores = vec![one_part(vec![
        bar(vec![(0, mark("100"))]),
        bar(vec![(2, mark("90"))]),
        bar(vec![]),
        bar(vec![(1, mark("fast"))]),
        bar(vec![(3, mark("140"))]),
        bar(vec![]),
    ])];
    scores.push(repeated(vec![(2, mark("90"))]));
    for score in scores {
        let order = played_order(&score);
        let whole = checked(perform(&score, &order));
        for from in 0..order.len() {
            let part = checked(perform(&score, &order[from..]));
            // Each bar of the part starts at the tempo the whole has there.
            for (index, bar) in part.bars.iter().enumerate() {
                assert_eq!(
                    tempo_at(&part, bar.start),
                    tempo_at(&whole, whole.bars[from + index].start),
                    "bar {} of the order, started from {from}",
                    from + index
                );
            }
            // The tail of the written tempos is the same too.
            let skipped = whole.bars[from].start;
            let expected: Vec<_> = whole
                .tempos
                .iter()
                .filter(|tempo| tempo.at > skipped)
                .map(|tempo| (tempo.at - skipped, tempo.quarters_per_minute))
                .collect();
            let got: Vec<_> = tempos(&part).into_iter().skip(1).collect();
            assert_eq!(got, expected, "started from {from}");
            assert_eq!(
                part.tempos[0].quarters_per_minute,
                tempo_at(&whole, skipped)
            );
        }
    }
}

#[test]
fn a_selected_run_starts_at_the_tempo_written_before_it() {
    let score = one_part(vec![
        bar(vec![(0, mark("100"))]),
        bar(vec![(2, mark("90"))]),
        bar(vec![]),
        bar(vec![]),
    ]);
    assert_eq!(tempos(&checked(perform(&score, &[2, 3]))), [(0, 90.0)]);
    assert_eq!(
        tempos(&checked(perform(&score, &[1, 0]))),
        [(0, 100.0), (2 * QUARTER, 90.0), (BAR, 100.0),]
    );
}

#[test]
fn nothing_played_has_the_default_tempo() {
    let score = one_part(vec![bar(vec![(0, mark("90"))])]);
    assert_eq!(tempos(&checked(perform(&score, &[]))), [(0, 120.0)]);
    assert_eq!(tempos(&checked(perform(&score, &[7]))), [(0, 120.0)]);
}

fn words(text: &str) -> Direction {
    direction(DirectionKind::Words {
        text: text.into(),
        italic: false,
        bold: false,
        size: None,
    })
}

fn direction(kind: DirectionKind) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }
}

fn dashes_start(number: u8) -> Direction {
    direction(DirectionKind::DashesStart { number })
}

fn dashes_stop(number: u8) -> Direction {
    direction(DirectionKind::DashesStop { number })
}

#[test]
fn a_line_bracket_ends_a_slowing_where_dashes_over_the_same_notes_do() {
    // Both cover the first two quarters.
    let played = |start: DirectionKind, mut stop: Direction, offset: Beats| {
        stop.offset = offset;
        let rit = bar(vec![(0, words("rit.")), (0, direction(start)), (1, stop)]);
        tempos(&play(&one_part(vec![rit])))
    };
    let start = DirectionKind::BracketStart {
        number: 1,
        end: LineEnd::None,
        dashed: false,
    };
    let stop = direction(DirectionKind::BracketStop {
        number: 1,
        end: LineEnd::Down,
    });
    assert_eq!(
        played(start, stop, Beats::default()),
        played(
            DirectionKind::DashesStart { number: 1 },
            dashes_stop(1),
            Beats::new(1, 4)
        ),
    );
}

/// A bar of chords of the given values, in a metre of `time` if one is given.
fn bar_of(values: &[NoteValue], time: Option<TimeSignature>) -> Measure {
    let mut voice = Voice::new(1);
    for &value in values {
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(value),
        )));
    }
    let mut measure = Measure::default();
    measure.attributes.time = time;
    measure.voices.push(voice);
    measure
}

fn held(shape: FermataShape) -> Option<Fermata> {
    Some(Fermata {
        shape,
        placement: None,
    })
}

/// A bar of four quarter notes with a fermata on one event.
fn fermata_bar(event: usize, shape: FermataShape) -> Measure {
    let mut measure = bar(vec![]);
    *measure.voices[0].events[event].fermata_mut() = held(shape);
    measure
}

/// The tempos of one played bar: at its start, then inside it, in ticks from
/// its start.
fn bar_points(performance: &Performance, index: usize) -> Vec<(Tick, f64)> {
    let bar = &performance.bars[index];
    let mut points = vec![(0, tempo_at(performance, bar.start))];
    points.extend(
        performance
            .tempos
            .iter()
            .filter(|tempo| tempo.at > bar.start && tempo.at < bar.start + bar.length)
            .map(|tempo| (tempo.at - bar.start, tempo.quarters_per_minute)),
    );
    points
}

fn assert_close(got: &[(Tick, f64)], expected: &[(Tick, f64)]) {
    assert_eq!(got.len(), expected.len(), "{got:?} against {expected:?}");
    for (got, expected) in got.iter().zip(expected) {
        assert_eq!(got.0, expected.0, "{got:?} against {expected:?}");
        assert!(
            (got.1 - expected.1).abs() < 1e-9,
            "{got:?} against {expected:?}"
        );
    }
}

/// The tempo of a bar written after one at 90, which stays when the words say
/// nothing about it.
fn after_ninety_words(text: &str) -> f64 {
    let score = one_part(vec![
        bar(vec![(0, mark("90"))]),
        bar(vec![(0, words(text))]),
    ]);
    tempo_at(&play(&score), BAR)
}

#[test]
fn hold_by_fermata_shape() {
    for (shape, expected) in [
        (FermataShape::VeryShort, 96.0),
        (FermataShape::Short, 80.0),
        (FermataShape::Normal, 60.0),
        (FermataShape::Long, 40.0),
        (FermataShape::VeryLong, 30.0),
    ] {
        let score = one_part(vec![fermata_bar(1, shape), bar(vec![])]);
        let performance = play(&score);
        assert_eq!(
            tempos(&performance),
            [(0, 120.0), (QUARTER, expected), (2 * QUARTER, 120.0)],
            "{shape:?}"
        );
        // Only the tempo bends: the bars and the notes keep their ticks.
        assert_eq!(performance.length, 2 * BAR);
        assert_eq!(performance.bars[1].start, BAR);
        assert_eq!(performance.notes.len(), 8);
        assert_eq!(performance.notes[1].start, QUARTER);
    }
}

#[test]
fn hold_on_every_staff_is_one_hold() {
    let part = || vec![fermata_bar(2, FermataShape::Normal)];
    let expected = [(0, 120.0), (2 * QUARTER, 60.0), (3 * QUARTER, 120.0)];
    assert_eq!(
        tempos(&play(&score(vec![part(), part(), part()]))),
        expected
    );

    // Two staves of one part.
    let mut two = Part {
        staves: vec![Staff::new(part()), Staff::new(part())],
        ..Part::default()
    };
    two.staves[1].measures[0].hidden_in_source = true;
    let mut staves = Score {
        parts: vec![two],
        ..Score::default()
    };
    staves.assign_ids();
    assert_eq!(tempos(&play(&staves)), expected);

    // Of several at one moment the shortest event decides how long it lasts,
    // and its mark how much: a half note under a long fermata in one part
    // and a quarter under a short one in another.
    let long_half = {
        let mut measure = bar_of(&[NoteValue::Half, NoteValue::Half], None);
        *measure.voices[0].events[0].fermata_mut() = held(FermataShape::Long);
        measure
    };
    for parts in [
        vec![
            vec![long_half.clone()],
            vec![fermata_bar(0, FermataShape::Short)],
        ],
        vec![
            vec![fermata_bar(0, FermataShape::Short)],
            vec![long_half.clone()],
        ],
    ] {
        assert_eq!(tempos(&play(&score(parts))), [(0, 80.0), (QUARTER, 120.0)]);
    }
    // The same length: the first part's mark.
    let parts = vec![
        vec![fermata_bar(0, FermataShape::Long)],
        vec![fermata_bar(0, FermataShape::Short)],
    ];
    assert_eq!(tempos(&play(&score(parts))), [(0, 40.0), (QUARTER, 120.0)]);
}

#[test]
fn hold_on_a_rest() {
    let mut measure = bar(vec![]);
    let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
    rest.fermata = held(FermataShape::Normal);
    measure.voices[0].events[1] = Event::Rest(rest);
    assert_eq!(
        tempos(&play(&one_part(vec![measure, bar(vec![])]))),
        [(0, 120.0), (QUARTER, 60.0), (2 * QUARTER, 120.0)]
    );

    // A rest for the whole measure holds all of it, and no more than it.
    let mut whole = Measure::default();
    let mut rest = Rest::new(Duration::Measure);
    rest.fermata = held(FermataShape::Long);
    whole.voices.push({
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(rest));
        voice
    });
    assert_eq!(
        tempos(&play(&one_part(vec![whole, bar(vec![])]))),
        [(0, 40.0), (BAR, 120.0)]
    );

    // Beside a pickup, a rest for the whole measure outlasts the bar, which
    // the hold does not.
    let mut rest_bar = Measure::default();
    let mut rest = Rest::new(Duration::Measure);
    rest.fermata = held(FermataShape::Normal);
    rest_bar.voices.push({
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(rest));
        voice
    });
    let pickup = bar_of(&[NoteValue::Quarter], None);
    let score = score(vec![vec![pickup, bar(vec![])], vec![rest_bar, bar(vec![])]]);
    let performance = play(&score);
    assert_eq!(performance.bars[1].start, QUARTER);
    assert_eq!(tempos(&performance), [(0, 60.0), (QUARTER, 120.0)]);
}

#[test]
fn hold_at_a_tempo_change() {
    // A mark at the moment of the fermata is held at its own tempo.
    let mut measure = fermata_bar(1, FermataShape::Normal);
    measure.voices[0].events[1]
        .directions_mut()
        .push(mark("90"));
    assert_eq!(
        tempos(&play(&one_part(vec![measure, bar(vec![])]))),
        [(0, 120.0), (QUARTER, 45.0), (2 * QUARTER, 90.0)]
    );

    // A mark inside the hold changes what is held, and the end of the hold
    // puts back the tempo that holds there.
    let mut measure = bar_of(&[NoteValue::Half, NoteValue::Half], None);
    *measure.voices[0].events[0].fermata_mut() = held(FermataShape::Normal);
    let mut inside = mark("90");
    inside.offset = Beats::new(1, 4);
    measure.voices[0].events[0].directions_mut().push(inside);
    assert_eq!(
        tempos(&play(&one_part(vec![measure, bar(vec![])]))),
        [(0, 60.0), (QUARTER, 45.0), (2 * QUARTER, 90.0)]
    );

    // A mark after the hold, and one at its very end.
    let mut measure = bar(vec![(2, mark("90"))]);
    *measure.voices[0].events[1].fermata_mut() = held(FermataShape::Normal);
    assert_eq!(
        tempos(&play(&one_part(vec![measure]))),
        [(0, 120.0), (QUARTER, 60.0), (2 * QUARTER, 90.0)]
    );
}

#[test]
fn hold_at_a_caesura() {
    let caesura = |measure: &mut Measure, event: usize| {
        let Event::Chord(chord) = &mut measure.voices[0].events[event] else {
            panic!("a chord");
        };
        chord
            .articulations
            .push(Articulation::Caesura(CaesuraShape::Normal));
    };
    // The last eighth of the event, at a third of the tempo.
    let mut measure = bar(vec![]);
    caesura(&mut measure, 1);
    assert_eq!(
        tempos(&play(&one_part(vec![measure, bar(vec![])]))),
        [
            (0, 120.0),
            (QUARTER + QUARTER / 2, 40.0),
            (2 * QUARTER, 120.0)
        ]
    );

    // At the end of a bar the next bar starts at the tempo that holds there.
    let mut measure = bar(vec![]);
    caesura(&mut measure, 3);
    let performance = play(&one_part(vec![measure, bar(vec![(0, mark("90"))])]));
    assert_eq!(
        tempos(&performance),
        [(0, 120.0), (3 * QUARTER + QUARTER / 2, 40.0), (BAR, 90.0)]
    );

    // An event shorter than an eighth is all of it.
    let mut measure = bar_of(
        &[
            NoteValue::Half,
            NoteValue::Quarter,
            NoteValue::Eighth,
            NoteValue::Sixteenth,
            NoteValue::Sixteenth,
        ],
        None,
    );
    caesura(&mut measure, 3);
    assert_eq!(
        tempos(&play(&one_part(vec![measure]))),
        [
            (0, 120.0),
            (3 * QUARTER + QUARTER / 2, 40.0),
            (3 * QUARTER + 3 * QUARTER / 4, 120.0)
        ]
    );

    // On the same event as a fermata the larger divisor counts, once.
    let mut measure = fermata_bar(1, FermataShape::Normal);
    caesura(&mut measure, 1);
    assert_eq!(
        tempos(&play(&one_part(vec![measure]))),
        [
            (0, 120.0),
            (QUARTER, 60.0),
            (QUARTER + QUARTER / 2, 40.0),
            (2 * QUARTER, 120.0)
        ]
    );
}

#[test]
fn hold_in_a_bar_played_twice_holds_each_time() {
    let mut one = fermata_bar(1, FermataShape::Normal);
    one.left_barline = Some(Barline::RepeatStart);
    one.right_barline = Barline::RepeatEnd;
    let performance = play(&one_part(vec![one, bar(vec![])]));
    assert_eq!(
        tempos(&performance),
        [
            (0, 120.0),
            (QUARTER, 60.0),
            (2 * QUARTER, 120.0),
            (BAR + QUARTER, 60.0),
            (BAR + 2 * QUARTER, 120.0)
        ]
    );
}

#[test]
fn hold_on_the_last_note_and_on_a_tied_note() {
    let performance = play(&one_part(vec![fermata_bar(3, FermataShape::VeryLong)]));
    assert_eq!(tempos(&performance), [(0, 120.0), (3 * QUARTER, 30.0)]);
    assert_eq!(performance.length, BAR);

    // The tie is one longer note; the hold is the written event's.
    let mut score = one_part(vec![fermata_bar(3, FermataShape::Normal), bar(vec![])]);
    let note = |score: &Score, measure: usize, event: usize| match &score.parts[0].staves[0]
        .measures[measure]
        .voices[0]
        .events[event]
    {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("a chord"),
    };
    let (from, to) = (note(&score, 0, 3), note(&score, 1, 0));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    let performance = play(&score);
    assert_eq!(performance.notes[3].length, QUARTER + QUARTER * 95 / 100);
    assert_eq!(
        tempos(&performance),
        [(0, 120.0), (3 * QUARTER, 60.0), (BAR, 120.0)]
    );
}

#[test]
fn hold_that_overlap_counts_once_with_the_largest_divisor() {
    // A whole note under a fermata, and a quarter inside it under a long one.
    let mut whole = bar_of(&[NoteValue::Whole], None);
    *whole.voices[0].events[0].fermata_mut() = held(FermataShape::Normal);
    let inner = fermata_bar(1, FermataShape::Long);
    assert_eq!(
        tempos(&play(&score(vec![vec![whole], vec![inner]]))),
        [(0, 60.0), (QUARTER, 40.0), (2 * QUARTER, 60.0)]
    );
}

#[test]
fn hold_that_ends_with_a_shorter_one_is_the_shorter() {
    // A whole note under a fermata, and the last quarter of another part under
    // one: only the quarter is held, in the shape of its own fermata.
    let mut whole = bar_of(&[NoteValue::Whole], None);
    *whole.voices[0].events[0].fermata_mut() = held(FermataShape::Long);
    let performance = play(&score(vec![
        vec![whole.clone()],
        vec![fermata_bar(3, FermataShape::Normal)],
    ]));
    assert_eq!(tempos(&performance), [(0, 120.0), (3 * QUARTER, 60.0)]);
    // The same either way round.
    let performance = play(&score(vec![
        vec![fermata_bar(3, FermataShape::Normal)],
        vec![whole],
    ]));
    assert_eq!(tempos(&performance), [(0, 120.0), (3 * QUARTER, 60.0)]);
}

#[test]
fn hold_stays_in_range() {
    let score = one_part(vec![{
        let mut measure = fermata_bar(1, FermataShape::VeryLong);
        measure.voices[0].events[0].directions_mut().push(mark("6"));
        measure
    }]);
    assert_eq!(
        tempos(&play(&score)),
        [(0, 6.0), (QUARTER, 5.0), (2 * QUARTER, 6.0)],
        "5 is the lowest there is"
    );
}

#[test]
fn words_set_the_tempo() {
    let in_bar = |time: Option<TimeSignature>, values: &[NoteValue], text: &str| {
        let mut measure = bar_of(values, time);
        measure.voices[0].events[0]
            .directions_mut()
            .push(words(text));
        tempos(&play(&one_part(vec![measure])))
    };
    let four = [NoteValue::Quarter; 4];
    assert_eq!(in_bar(None, &four, "Allegro"), [(0, 132.0)]);
    // The beat of 6/8 is a dotted quarter, of 2/2 a half, of 5/8 an eighth.
    assert_eq!(
        in_bar(
            Some(TimeSignature::new(6, 8)),
            &[NoteValue::Eighth; 6],
            "Allegro"
        ),
        [(0, 198.0)]
    );
    assert_eq!(
        in_bar(
            Some(TimeSignature::new(2, 2)),
            &[NoteValue::Half; 2],
            "Allegro"
        ),
        [(0, 264.0)]
    );
    assert_eq!(
        in_bar(
            Some(TimeSignature::new(5, 8)),
            &[NoteValue::Eighth; 5],
            "Allegro"
        ),
        [(0, 66.0)]
    );
    // Free time counts quarters.
    assert_eq!(
        in_bar(Some(TimeSignature::Free), &four, "Allegro"),
        [(0, 132.0)]
    );
    // A result out of range is no tempo: 40 sixty-fourths are 2.5 quarters.
    assert_eq!(
        in_bar(
            Some(TimeSignature::new(4, 64)),
            &[NoteValue::SixtyFourth; 4],
            "Grave"
        ),
        [(0, 120.0)]
    );

    for (text, expected) in [
        ("Grave", 40.0),
        ("largo", 50.0),
        ("LENTO", 54.0),
        ("Larghetto", 62.0),
        ("Adagio", 70.0),
        ("Andante", 80.0),
        ("Andantino", 88.0),
        ("Moderato", 108.0),
        ("Allegretto", 114.0),
        ("Allegro", 132.0),
        ("Vivace", 164.0),
        ("Presto", 184.0),
        ("Prestissimo", 200.0),
        ("Molto allegro", 132.0),
        ("Molto allegro ma non troppo", 132.0),
        ("Allegro, ma non troppo.", 132.0),
        ("Andante con moto", 80.0),
        ("Allegretto vivace", 114.0),
        ("Allegro vivace", 132.0),
        ("Vivace allegro", 132.0),
        ("Presto agitato", 184.0),
        ("Moderato grazioso", 108.0),
        ("Andante maestoso", 80.0),
    ] {
        assert_eq!(after_ninety_words(text), expected, "{text:?}");
    }
    // Words that only contain a tempo word, expression, jumps, tempo words
    // the table does not have, and plain text.
    for text in [
        "dolce",
        "",
        "largamente",
        "allegrissimo",
        "gravemente",
        "con moto",
        "molto espressivo",
        "Waltz tempo",
        "March Tempo",
        "In tempo",
        "Tempo di valse",
        "Tempo 1",
        "meno mosso",
        "più mosso",
        "Slowly",
        "Slower",
        "Swing",
        "Swing eighths!",
        "Fine",
        "D.C. al Fine",
        "D.S.",
        "To Coda",
        "Finale",
        "Christ",
        "Joy to the World",
        "Allegro(",
        "1",
        "164",
        "Ped.",
    ] {
        // "Allegro(" keeps its word: the parenthesis is no letter.
        let expected = if text == "Allegro(" { 132.0 } else { 90.0 };
        assert_eq!(after_ninety_words(text), expected, "{text:?}");
    }
    // A rehearsal mark is no tempo word.
    let score = one_part(vec![
        bar(vec![(0, mark("90"))]),
        bar(vec![(
            0,
            direction(DirectionKind::Rehearsal {
                text: "Allegro".into(),
                enclosure: Enclosure::Rectangle,
            }),
        )]),
    ]);
    assert_eq!(tempo_at(&play(&score), BAR), 90.0);
}

#[test]
fn words_give_way_to_a_number() {
    // At the same moment, in the same event, in another event of the voice
    // that lands there, and in another part, before or after.
    let at_one =
        |directions: Vec<(usize, Direction)>| tempos(&play(&one_part(vec![bar(directions)])));
    assert_eq!(
        at_one(vec![(0, words("Allegro")), (0, mark("90"))]),
        [(0, 90.0)]
    );
    assert_eq!(
        at_one(vec![(0, mark("90")), (0, words("Allegro"))]),
        [(0, 90.0)]
    );
    for first in [false, true] {
        let (a, b) = (
            vec![bar(vec![(0, words("Allegro"))])],
            vec![bar(vec![(0, mark("90"))])],
        );
        let parts = if first { vec![a, b] } else { vec![b, a] };
        assert_eq!(tempos(&play(&score(parts))), [(0, 90.0)]);
    }
    // A mark that says nothing does not stand in the way of the word.
    assert_eq!(
        at_one(vec![(0, words("Allegro")), (0, mark("fast"))]),
        [(0, 132.0)]
    );
    // At another moment each holds.
    assert_eq!(
        at_one(vec![(0, words("Allegro")), (2, mark("90"))]),
        [(0, 132.0), (2 * QUARTER, 90.0)]
    );
    assert_eq!(
        at_one(vec![(0, mark("90")), (2, words("Allegro"))]),
        [(0, 90.0), (2 * QUARTER, 132.0)]
    );
    // A rit. gives way as well.
    assert_eq!(
        tempos(&play(&one_part(vec![
            bar(vec![(0, mark("100")), (0, words("rit."))]),
            bar(vec![]),
        ]))),
        [(0, 100.0)]
    );
    // The same word in every part is one change; a different one at the same
    // moment follows the first part.
    let part = |text| vec![bar(vec![]), bar(vec![(0, words(text))])];
    assert_eq!(
        tempos(&play(&score(vec![
            part("Allegro"),
            part("Allegro"),
            part("Allegro")
        ]))),
        [(0, 120.0), (BAR, 132.0)]
    );
    assert_eq!(
        tempos(&play(&score(vec![part("Andante"), part("Presto")]))),
        [(0, 120.0), (BAR, 80.0)]
    );
}

#[test]
fn words_rit_until_a_tempo() {
    // 120, slowing from the second bar to 90 by the fourth, where the
    // original tempo comes back.
    let score = one_part(vec![
        bar(vec![(0, mark("120"))]),
        bar(vec![(0, words("rit."))]),
        bar(vec![]),
        bar(vec![(0, words("a tempo"))]),
        bar(vec![]),
    ]);
    let steps: Vec<(Tick, f64)> = (0..16)
        .map(|step| {
            (
                BAR + step * QUARTER / 2,
                120.0 - 30.0 * (step + 1) as f64 / 16.0,
            )
        })
        .collect();
    let mut expected = vec![(0, 120.0)];
    expected.extend(steps);
    expected.push((3 * BAR, 120.0));
    let performance = play(&score);
    assert_close(&tempos(&performance), &expected);
    assert_eq!(performance.length, 5 * BAR);

    // The other words of the table, written in front of the same tick.
    for (text, factor) in [
        ("rit.", 0.75),
        ("ritard.", 0.75),
        ("rall.", 0.75),
        ("allargando", 0.75),
        ("poco rit.", 0.75),
        ("rit. e dim.", 0.75),
        ("molto rit.", 0.75),
        ("accel.", 1.33),
        ("stringendo", 1.33),
        ("Poco a poco accel.", 1.33),
        ("rit. al Adagio", 0.75),
        ("Ritardando", 0.75),
        ("ritenuto", 0.75),
        ("rallentando", 0.75),
        ("accelerando", 1.33),
    ] {
        let score = one_part(vec![
            bar(vec![(0, mark("100"))]),
            bar(vec![(0, words(text))]),
            bar(vec![(0, words("a tempo"))]),
        ]);
        let performance = play(&score);
        let last = performance
            .tempos
            .iter()
            .rev()
            .find(|tempo| tempo.at < 2 * BAR)
            .expect("steps");
        assert!(
            (last.quarters_per_minute - 100.0 * factor).abs() < 1e-9,
            "{text:?}: {:?}",
            performance.tempos
        );
        assert_eq!(tempo_at(&performance, 2 * BAR), 100.0, "{text:?}");
    }

    // Words that only contain one are not one, and these ask for none, or for
    // one in a single pass.
    for text in [
        "no rit.",
        "senza rit.",
        "rit. last time",
        "rit. 2nd time",
        "rite",
        "Tarit",
        "accelerating",
        "crit.",
    ] {
        assert_eq!(after_ninety_words(text), 90.0, "{text:?}");
    }

    // "a tempo" with no change before it, or after a mark that set the tempo
    // since, has nothing to go back to.
    let tempo_after = |bars: Vec<Measure>| tempos(&play(&one_part(bars)));
    assert_eq!(
        tempo_after(vec![bar(vec![(0, words("a tempo"))])]),
        [(0, 120.0)]
    );
    assert_eq!(
        tempo_after(vec![
            bar(vec![(0, mark("100"))]),
            bar(vec![(0, words("a tempo"))]),
        ]),
        [(0, 100.0)]
    );
    let slowed = tempo_after(vec![
        bar(vec![(0, mark("100")), (2, words("rit."))]),
        bar(vec![(0, mark("90"))]),
        bar(vec![(0, words("a tempo"))]),
    ]);
    assert_eq!(slowed.last(), Some(&(BAR, 90.0)));
    assert_eq!(after_ninety_words("Waltz tempo"), 90.0);

    // "Tempo I" and "Tempo primo" are the first tempo of the score, which
    // is the default when no tempo was set.
    for text in ["Tempo I", "Tempo primo", "tempo I.", "Tempo I (Allegro)"] {
        let score = one_part(vec![
            bar(vec![(0, mark("100"))]),
            bar(vec![(0, mark("60"))]),
            bar(vec![(0, words(text))]),
        ]);
        assert_eq!(tempo_at(&play(&score), 2 * BAR), 100.0, "{text:?}");
    }
    let score = one_part(vec![bar(vec![]), bar(vec![(0, words("Tempo I"))])]);
    assert_eq!(tempos(&play(&score)), [(0, 120.0)]);
    let score = one_part(vec![
        bar(vec![(0, words("Allegro"))]),
        bar(vec![(0, words("Andante"))]),
        bar(vec![(0, words("Tempo primo"))]),
    ]);
    assert_eq!(
        tempos(&play(&score)),
        [(0, 132.0), (BAR, 80.0), (2 * BAR, 132.0)]
    );

    // A change that comes to its end goes back to the tempo before it, so a
    // second one does not add to the first.
    let score = one_part(vec![
        bar(vec![(0, mark("100")), (3, words("rit."))]),
        bar(vec![]),
        bar(vec![]),
        bar(vec![]),
        bar(vec![]),
        bar(vec![]),
        bar(vec![(0, words("rit. molto"))]),
        bar(vec![]),
        bar(vec![(0, words("a tempo"))]),
    ]);
    let performance = play(&score);
    assert_eq!(tempo_at(&performance, 4 * BAR - 1), 75.0);
    assert_eq!(tempo_at(&performance, 4 * BAR), 100.0, "back by itself");
    assert_eq!(
        tempo_at(&performance, 8 * BAR - 1),
        75.0,
        "no slower than the first"
    );
    assert_eq!(tempo_at(&performance, 8 * BAR), 100.0);
}

#[test]
fn words_rit_with_dashes_and_at_the_end() {
    let bars = |inside: Vec<(usize, Vec<(usize, Direction)>)>, count: usize| {
        let mut bars: Vec<Measure> = (0..count).map(|_| bar(vec![])).collect();
        bars[0] = bar(vec![(0, mark("100"))]);
        for (index, directions) in inside {
            bars[index] = bar(directions);
        }
        one_part(bars)
    };
    // The last step of the change, after which the tempo comes back.
    let last_step = |performance: &Performance| {
        let [.., step, back] = &performance.tempos[..] else {
            panic!("a step and the way back");
        };
        assert_eq!(back.quarters_per_minute, 100.0);
        assert_eq!(back.at, step.at + QUARTER / 2);
        (step.at, step.quarters_per_minute)
    };

    // The dashes end the change: two bars of 16 steps, then the tempo is back.
    let score = bars(
        vec![
            (1, vec![(0, words("rit.")), (0, dashes_start(1))]),
            (3, vec![(0, dashes_stop(1))]),
        ],
        8,
    );
    let performance = play(&score);
    assert_eq!(performance.tempos.len(), 1 + 16 + 1);
    assert_eq!(performance.tempos[1].at, BAR);
    let (at, tempo) = last_step(&performance);
    assert_eq!(at, 3 * BAR - QUARTER / 2);
    assert!((tempo - 75.0).abs() < 1e-9);

    // Without dashes it ends after four bars of the one it is written in.
    let score = bars(vec![(1, vec![(0, words("rit."))])], 8);
    let performance = play(&score);
    assert_eq!(performance.tempos.len(), 1 + 32 + 1);
    let (at, tempo) = last_step(&performance);
    assert_eq!(at, 5 * BAR - QUARTER / 2);
    assert!((tempo - 75.0).abs() < 1e-9);

    // A long line of dashes does not make the change longer, nor the map.
    let score = bars(
        vec![
            (1, vec![(0, words("rit.")), (0, dashes_start(1))]),
            (18, vec![(0, dashes_stop(1))]),
        ],
        20,
    );
    assert_eq!(play(&score).tempos.len(), 1 + 32 + 1);

    // Dashes of another number, dashes with words that are no change,
    // dashes that start elsewhere and dashes that stop first end nothing.
    for (start, stop) in [
        (
            vec![(0, words("rit.")), (0, dashes_start(1))],
            dashes_stop(2),
        ),
        (
            vec![(0, words("rit.")), (1, dashes_start(1))],
            dashes_stop(1),
        ),
        (
            vec![(0, dashes_start(1)), (0, words("rit."))],
            dashes_stop(1),
        ),
    ] {
        let score = bars(vec![(1, start), (3, vec![(0, stop)])], 8);
        assert_eq!(play(&score).tempos.len(), 1 + 32 + 1);
    }
    let score = bars(
        vec![
            (1, vec![(0, words("cresc.")), (0, dashes_start(1))]),
            (3, vec![(0, dashes_stop(1))]),
        ],
        8,
    );
    assert_eq!(play(&score).tempos.len(), 1);
    let score = bars(
        vec![
            (3, vec![(0, dashes_stop(1))]),
            (4, vec![(0, words("rit.")), (0, dashes_start(1))]),
        ],
        8,
    );
    assert_eq!(play(&score).tempos.len(), 1 + 32);

    // At the end of the piece: what is left of the last bar.
    let score = bars(vec![(1, vec![(2, words("rit."))])], 2);
    let performance = play(&score);
    assert_close(
        &tempos(&performance),
        &[
            (0, 100.0),
            (BAR + 2 * QUARTER, 93.75),
            (BAR + 5 * QUARTER / 2, 87.5),
            (BAR + 3 * QUARTER, 81.25),
            (BAR + 7 * QUARTER / 2, 75.0),
        ],
    );
    // On the last tick of the piece there is nothing left to slow.
    let mut last = bar(vec![]);
    last.voices[0].events[3].directions_mut().push({
        let mut late = words("rit.");
        late.offset = Beats::new(1, 4);
        late
    });
    let score = one_part(vec![bar(vec![(0, mark("100"))]), last]);
    assert_eq!(tempos(&play(&score)), [(0, 100.0)]);

    // Into a repeat: the bar a repeat goes back to has the tempo written
    // there, and the change goes on in the bars written after the repeat.
    let mut start = bar(vec![(0, mark("100"))]);
    start.left_barline = Some(Barline::RepeatStart);
    let mut end = bar(vec![(2, words("rit."))]);
    end.right_barline = Barline::RepeatEnd;
    let score = one_part(vec![start, end, bar(vec![]), bar(vec![])]);
    let performance = play(&score);
    assert_eq!(
        performance
            .bars
            .iter()
            .map(|bar| bar.measure)
            .collect::<Vec<_>>(),
        [0, 1, 0, 1, 2, 3]
    );
    assert_eq!(tempo_at(&performance, 2 * BAR), 100.0);
    assert!(tempo_at(&performance, 4 * BAR) < 100.0);
    assert!(tempo_at(&performance, 5 * BAR) < tempo_at(&performance, 4 * BAR));
    // Each pass has the same steps in its bar.
    assert_eq!(bar_points(&performance, 1), bar_points(&performance, 3));
}

#[test]
fn words_accel_to_a_new_mark() {
    // The change reaches 133 by the mark, which then sets its own tempo.
    let parts = one_part(vec![
        bar(vec![(0, mark("100"))]),
        bar(vec![(0, words("accel."))]),
        bar(vec![(0, mark("140"))]),
        bar(vec![]),
    ]);
    let performance = play(&parts);
    assert_eq!(performance.tempos.len(), 1 + 8 + 1);
    let before = performance.tempos[8];
    assert_eq!(before.at, 2 * BAR - QUARTER / 2);
    assert!((before.quarters_per_minute - 133.0).abs() < 1e-9);
    assert_eq!(tempo_at(&performance, 2 * BAR), 140.0);
    assert_eq!(tempo_at(&performance, 4 * BAR - 1), 140.0);

    // A word that sets a tempo ends it as well; another change in the same
    // direction, such as another part's, adds nothing; an opposite one cuts it.
    let parts = one_part(vec![
        bar(vec![(0, mark("100"))]),
        bar(vec![(0, words("accel."))]),
        bar(vec![(0, words("Allegro"))]),
    ]);
    assert_eq!(tempo_at(&play(&parts), 2 * BAR), 132.0);
    let part = |at: usize| {
        vec![
            bar(vec![(0, mark("100"))]),
            bar(vec![(at, words("rit."))]),
            bar(vec![]),
            bar(vec![]),
            bar(vec![]),
            bar(vec![]),
        ]
    };
    let one = play(&one_part(part(0)));
    let more = play(&score(vec![part(0), part(2), part(3)]));
    assert_eq!(one.tempos, more.tempos);
    assert_eq!(one.tempos.len(), 1 + 32 + 1);
    let cut = play(&one_part(vec![
        bar(vec![(0, mark("100"))]),
        bar(vec![(0, words("rit."))]),
        bar(vec![(0, words("accel."))]),
        bar(vec![]),
        bar(vec![]),
        bar(vec![]),
        bar(vec![]),
    ]));
    // Slowed to 75 by the second bar's end, then up to 99.75 four bars on.
    assert_eq!(tempo_at(&cut, 2 * BAR - 1), 75.0);
    assert!((tempo_at(&cut, 6 * BAR) - 99.75).abs() < 1e-9);
}

#[test]
fn words_stay_in_range() {
    let slow = play(&one_part(vec![
        bar(vec![(0, mark("6"))]),
        bar(vec![(0, words("rit."))]),
        bar(vec![]),
    ]));
    assert!(
        slow.tempos
            .iter()
            .all(|tempo| tempo.quarters_per_minute >= 5.0)
    );
    assert_eq!(tempo_at(&slow, 3 * BAR - 1), 5.0);
    let fast = play(&one_part(vec![
        bar(vec![(0, mark("900"))]),
        bar(vec![(0, words("accel."))]),
        bar(vec![]),
    ]));
    assert!(
        fast.tempos
            .iter()
            .all(|tempo| tempo.quarters_per_minute <= 1000.0)
    );
    assert_eq!(tempo_at(&fast, 3 * BAR - 1), 1000.0);
}

#[test]
fn words_and_holds_sound_the_same_from_every_bar() {
    // A change with dashes across a fermata, a mark inside another change,
    // a caesura, "a tempo" and a repeat with a change and a fermata in it.
    let mut one = bar(vec![(0, mark("100"))]);
    one.left_barline = Some(Barline::RepeatStart);
    let mut two = bar(vec![(1, words("rit.")), (1, dashes_start(1))]);
    *two.voices[0].events[2].fermata_mut() = held(FermataShape::Long);
    two.right_barline = Barline::RepeatEnd;
    let mut four = bar(vec![(0, dashes_stop(1))]);
    if let Event::Chord(chord) = &mut four.voices[0].events[3] {
        chord
            .articulations
            .push(Articulation::Caesura(CaesuraShape::Normal));
    }
    let scores = [
        one_part(vec![
            bar(vec![]),
            one,
            two,
            bar(vec![]),
            four,
            bar(vec![(2, mark("90"))]),
            bar(vec![(0, words("accel."))]),
            bar(vec![(1, words("a tempo"))]),
            fermata_bar(3, FermataShape::Normal),
        ]),
        one_part(vec![
            bar(vec![(0, words("Allegro")), (2, words("rit."))]),
            bar(vec![]),
            fermata_bar(0, FermataShape::Short),
            bar(vec![(0, words("a tempo"))]),
        ]),
    ];
    for score in scores {
        let order = played_order(&score);
        let whole = play(&score);
        for from in 0..order.len() {
            let part = checked(perform(&score, &order[from..]));
            for index in 0..part.bars.len() {
                assert_eq!(
                    bar_points(&part, index),
                    bar_points(&whole, from + index),
                    "bar {} of the order, started from {from}",
                    from + index
                );
            }
        }
        // Selected bars, in any order and with gaps, are the same.
        let count = score.measure_count();
        for pick in [vec![2, 3], vec![3, 1, 4], vec![count - 1, 0]] {
            let picked = checked(perform(&score, &pick));
            for (index, bar) in picked.bars.iter().enumerate() {
                let written = play(&score);
                let there = written
                    .bars
                    .iter()
                    .position(|other| other.measure == bar.measure)
                    .expect("played");
                assert_eq!(
                    bar_points(&picked, index),
                    bar_points(&written, there),
                    "{pick:?}"
                );
            }
        }
    }
}

#[test]
fn hold_inside_a_gradual_change() {
    // The change goes on in written time while the hold lasts, and the end of
    // the hold puts back the tempo of the change there.
    let change = |with_hold: bool| {
        let mut slowing = bar(vec![(0, words("rit."))]);
        if with_hold {
            *slowing.voices[0].events[1].fermata_mut() = held(FermataShape::Normal);
        }
        play(&one_part(vec![
            bar(vec![(0, mark("100"))]),
            slowing,
            bar(vec![]),
        ]))
    };
    let (plain, bent) = (change(false), change(true));
    let (from, to) = (BAR + QUARTER, BAR + 2 * QUARTER);
    let mut ticks: Vec<Tick> = plain.tempos.iter().map(|tempo| tempo.at).collect();
    ticks.extend([from, to]);
    for at in ticks {
        let divisor = if (from..to).contains(&at) { 2.0 } else { 1.0 };
        assert!(
            (tempo_at(&bent, at) * divisor - tempo_at(&plain, at)).abs() < 1e-9,
            "at {at}: {:?}",
            bent.tempos
        );
    }
    assert!(tempo_at(&bent, from) < 100.0 / 2.0);
}

#[test]
fn words_and_holds_make_a_map_that_grows_with_the_score() {
    // A "rit." and a fermata in each of 2000 bars, each change running the
    // four bars it may and one after another.
    let bars: Vec<Measure> = (0..2000)
        .map(|index| {
            let mut measure = fermata_bar(1, FermataShape::Normal);
            if index % 4 == 0 {
                measure.voices[0].events[0]
                    .directions_mut()
                    .push(if index == 0 {
                        mark("100")
                    } else {
                        words("rit.")
                    });
            } else if index % 4 == 3 {
                measure.voices[0].events[0]
                    .directions_mut()
                    .push(words("a tempo"));
            }
            measure
        })
        .collect();
    let performance = play(&one_part(bars));
    // At most the 32 steps of a change, the hold's two edges, and a point for
    // each of the other holds, in each bar.
    assert!(
        performance.tempos.len() < 2000 * 36,
        "{}",
        performance.tempos.len()
    );
    assert!(performance.tempos.len() > 2000 * 3);
}
