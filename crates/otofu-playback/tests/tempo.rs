use otofu_model::{
    Barline, Beats, Chord, Direction, DirectionKind, Duration, EndingStop, Event, Measure,
    NoteValue, Part, Pitch, Rest, Score, Staff, Step, Voice,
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
