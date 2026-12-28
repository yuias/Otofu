use otofu_model::{
    Barline, Beats, Chord, Direction, DirectionKind, Duration, EndingStop, Event, Lyric,
    LyricAlign, Measure, NoteValue, Part, Pitch, Placement, Rest, Score, Staff, Step, Syllabic,
    Voice,
};
use otofu_playback::{PPQ, Pedal, Performance, perform, played_order};

/// A bar of four quarter notes.
const BAR: u64 = 4 * PPQ;
/// What a change waits between its release and taking the pedal again.
const RETAKE: u64 = 30;

fn down() -> DirectionKind {
    DirectionKind::PedalDown { line: false }
}

fn line() -> DirectionKind {
    DirectionKind::PedalDown { line: true }
}

fn up() -> DirectionKind {
    DirectionKind::PedalUp
}

fn change() -> DirectionKind {
    DirectionKind::PedalChange
}

fn direction(kind: DirectionKind, offset: Beats) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    }
}

fn quarter() -> Duration {
    Duration::new(NoteValue::Quarter)
}

fn note() -> Event {
    Event::Chord(Chord::single(Pitch::new(Step::C, 0, 4), quarter()))
}

/// Four quarter notes, each mark on the event (0 to 3) it is given with.
fn bar(marks: Vec<(usize, Direction)>) -> Measure {
    let mut events = vec![note(), note(), note(), note()];
    for (event, mark) in marks {
        events[event].directions_mut().push(mark);
    }
    let mut measure = Measure::default();
    let mut voice = Voice::new(1);
    voice.events = events;
    measure.voices.push(voice);
    measure
}

/// A bar whose marks are on the beats they are written for, `(beat, kind)`.
fn marked(marks: Vec<(usize, DirectionKind)>) -> Measure {
    bar(marks
        .into_iter()
        .map(|(beat, kind)| (beat, direction(kind, Beats::default())))
        .collect())
}

fn plain() -> Measure {
    marked(vec![])
}

fn score_of(parts: Vec<Vec<Vec<Measure>>>) -> Score {
    let mut score = Score {
        parts: parts
            .into_iter()
            .map(|staves| Part {
                staves: staves.into_iter().map(Staff::new).collect(),
                ..Part::default()
            })
            .collect(),
        ..Score::default()
    };
    score.assign_ids();
    score
}

fn one_staff(measures: Vec<Measure>) -> Score {
    score_of(vec![vec![measures]])
}

fn play(score: &Score) -> Performance {
    perform(score, &played_order(score))
}

/// The pedals as `(part, start, end)`.
fn pedals(performance: &Performance) -> Vec<(usize, u64, u64)> {
    performance
        .pedals
        .iter()
        .map(|pedal| (pedal.seat, pedal.start, pedal.end))
        .collect()
}

fn heard(score: &Score) -> Vec<(u64, u64)> {
    pedals(&play(score))
        .into_iter()
        .map(|(_, start, end)| (start, end))
        .collect()
}

#[test]
fn pedal_goes_down_and_up() {
    let score = one_staff(vec![marked(vec![(1, down()), (3, up())])]);
    assert_eq!(heard(&score), [(PPQ, 3 * PPQ)]);
}

#[test]
fn pedal_without_marks_is_none() {
    assert!(play(&one_staff(vec![plain(), plain()])).pedals.is_empty());
    assert!(play(&Score::default()).pedals.is_empty());
}

#[test]
fn pedal_change_is_up_then_down_a_little_later() {
    let score = one_staff(vec![marked(vec![
        (0, down()),
        (1, change()),
        (2, change()),
        (3, up()),
    ])]);
    assert_eq!(
        heard(&score),
        [
            (0, PPQ),
            (PPQ + RETAKE, 2 * PPQ),
            (2 * PPQ + RETAKE, 3 * PPQ)
        ]
    );
}

#[test]
fn pedal_change_that_comes_with_the_up_or_the_down_or_late_says_nothing_more() {
    // At the moment of the up there is nothing left to take again, and at the
    // moment of the down it would be a pedal that is up before it was down.
    let score = one_staff(vec![marked(vec![
        (0, down()),
        (0, change()),
        (2, change()),
        (2, up()),
    ])]);
    assert_eq!(heard(&score), [(0, 2 * PPQ)]);

    // The pedal that is taken again goes up at once when the up is under 30
    // ticks after the change.
    let mut near = marked(vec![(0, down()), (1, change())]);
    near.voices[0].events[1]
        .directions_mut()
        .push(direction(up(), Beats::new(10, 4 * PPQ as i64)));
    assert_eq!(heard(&one_staff(vec![near])), [(0, PPQ)]);
}

#[test]
fn pedal_change_or_up_with_nothing_down_says_nothing() {
    let score = one_staff(vec![marked(vec![(0, change()), (1, up()), (2, up())])]);
    assert!(play(&score).pedals.is_empty());
}

#[test]
fn pedal_down_while_down_comes_up_first() {
    let score = one_staff(vec![marked(vec![
        (0, down()),
        (2, line()),
        (3, down()),
        (3, up()),
    ])]);
    // The pedal that goes down while down is the end of the one before it, and
    // the two touch.
    assert_eq!(heard(&score), [(0, 2 * PPQ), (2 * PPQ, 3 * PPQ)]);
}

#[test]
fn pedal_sign_and_line_written_together_are_one_pedal() {
    let score = one_staff(vec![marked(vec![
        (0, down()),
        (0, line()),
        (2, up()),
        (2, up()),
    ])]);
    assert_eq!(heard(&score), [(0, 2 * PPQ)]);
}

#[test]
fn pedal_never_released_lasts_to_the_end_of_the_score() {
    let score = one_staff(vec![marked(vec![(2, down())]), plain(), plain()]);
    assert_eq!(heard(&score), [(2 * PPQ, 3 * BAR)]);
}

#[test]
fn pedal_goes_on_over_barlines() {
    let score = one_staff(vec![
        marked(vec![(2, down())]),
        plain(),
        marked(vec![(1, up())]),
        plain(),
    ]);
    // One pedal: it does not come up at each barline.
    assert_eq!(heard(&score), [(2 * PPQ, 2 * BAR + PPQ)]);
}

#[test]
fn pedal_up_and_down_at_a_barline_is_a_new_pedal() {
    let score = one_staff(vec![
        marked(vec![(0, down())]),
        marked(vec![(0, down()), (2, up())]),
    ]);
    assert_eq!(heard(&score), [(0, BAR), (BAR, BAR + 2 * PPQ)]);
}

#[test]
fn pedal_on_either_staff_of_a_part_is_the_pedal_of_the_part() {
    let score = score_of(vec![vec![
        vec![plain()],
        vec![marked(vec![(1, down()), (3, up())])],
    ]]);
    assert_eq!(pedals(&play(&score)), [(0, PPQ, 3 * PPQ)]);

    // The same pedal on both staves is one; overlapping ones join; ones that
    // only touch stay two.
    let both = score_of(vec![vec![
        vec![marked(vec![(0, down()), (2, up())])],
        vec![marked(vec![(0, down()), (2, up())])],
    ]]);
    assert_eq!(pedals(&play(&both)), [(0, 0, 2 * PPQ)]);
    let overlap = score_of(vec![vec![
        vec![marked(vec![(0, down()), (2, up())])],
        vec![marked(vec![(1, down()), (3, up())])],
    ]]);
    assert_eq!(pedals(&play(&overlap)), [(0, 0, 3 * PPQ)]);
    let touch = score_of(vec![vec![
        vec![marked(vec![(0, down()), (2, up())])],
        vec![marked(vec![(2, down()), (3, up())])],
    ]]);
    assert_eq!(
        pedals(&play(&touch)),
        [(0, 0, 2 * PPQ), (0, 2 * PPQ, 3 * PPQ)]
    );
}

#[test]
fn pedal_belongs_to_its_part() {
    let score = score_of(vec![
        vec![vec![marked(vec![(2, down()), (3, up())])]],
        vec![vec![plain()]],
        vec![vec![marked(vec![(0, down()), (1, up())])]],
    ]);
    assert_eq!(pedals(&play(&score)), [(2, 0, PPQ), (0, 2 * PPQ, 3 * PPQ)]);
}

#[test]
fn pedal_marks_with_offsets_stand_where_they_are_written() {
    let eighth = Beats::new(1, 8);
    // Half a beat after the event, and half a beat before another.
    let measure = bar(vec![
        (1, direction(down(), eighth)),
        (3, direction(up(), -eighth)),
    ]);
    assert_eq!(
        heard(&one_staff(vec![measure])),
        [(PPQ + PPQ / 2, 3 * PPQ - PPQ / 2)]
    );

    // A mark written before the bar's first event belongs to the bar, and one
    // past its end to the bar after.
    let early = bar(vec![(0, direction(down(), -eighth))]);
    let late = bar(vec![(3, direction(up(), Beats::new(1, 2)))]);
    assert_eq!(
        heard(&one_staff(vec![early, plain(), late, plain()])),
        [(0, 3 * BAR + PPQ)]
    );
    let late = bar(vec![
        (0, direction(down(), Beats::default())),
        (3, direction(up(), Beats::new(1, 2))),
    ]);
    assert_eq!(heard(&one_staff(vec![late, plain()])), [(0, BAR + PPQ)]);
}

#[test]
fn pedal_marks_of_the_two_sides_pair_apart() {
    let placed = |kind, placement| Direction {
        placement: Some(placement),
        ..direction(kind, Beats::default())
    };
    let measure = bar(vec![
        (0, placed(down(), Placement::Below)),
        (1, placed(up(), Placement::Above)),
        (2, placed(up(), Placement::Below)),
    ]);
    // The up above has nothing above to end.
    assert_eq!(heard(&one_staff(vec![measure])), [(0, 2 * PPQ)]);

    // A sung staff takes a pedal that asks for no side above, as it is drawn,
    // so a down and an up that ask for none still meet.
    let mut sung = marked(vec![(0, down()), (2, up())]);
    let Event::Chord(chord) = &mut sung.voices[0].events[0] else {
        unreachable!("the bar holds only chords");
    };
    chord.lyrics.push(Lyric {
        number: 1,
        text: "la".into(),
        syllabic: Syllabic::Single,
        extend: false,
        align: LyricAlign::Center,
    });
    assert_eq!(heard(&one_staff(vec![sung])), [(0, 2 * PPQ)]);
}

#[test]
fn pedal_across_a_repeat_goes_back_to_what_the_score_says() {
    // Bars 1 and 2 are played twice. The pedal goes down on the third beat of
    // bar 1 and comes up in bar 3.
    let build = |first: Vec<(usize, DirectionKind)>| {
        let mut measures = vec![plain(), marked(first), plain(), marked(vec![(0, up())])];
        measures[1].left_barline = Some(Barline::RepeatStart);
        measures[2].right_barline = Barline::RepeatEnd;
        one_staff(measures)
    };
    let score = build(vec![(2, down())]);
    assert_eq!(played_order(&score), [0, 1, 2, 1, 2, 3]);
    // The second time through bar 1 the pedal is up until its third beat
    // again, though it was down at the end of bar 2.
    assert_eq!(
        heard(&score),
        [(BAR + 2 * PPQ, 3 * BAR), (3 * BAR + 2 * PPQ, 5 * BAR),]
    );

    // Down from before the repeat to after it: down at each bar's start, and
    // not let up where the music goes back.
    let mut measures = vec![
        marked(vec![(0, down())]),
        plain(),
        plain(),
        marked(vec![(0, up())]),
    ];
    measures[1].left_barline = Some(Barline::RepeatStart);
    measures[2].right_barline = Barline::RepeatEnd;
    assert_eq!(heard(&one_staff(measures)), [(0, 5 * BAR)]);
}

#[test]
fn pedal_across_the_endings_of_a_repeat_is_up_where_the_music_goes_back() {
    // Down on the third beat of bar 0, up at bar 3; the first ending is bar 1
    // and the second bar 2, so the order is 0, 1, 0, 2, 3.
    let mut measures = vec![
        marked(vec![(2, down())]),
        plain(),
        plain(),
        marked(vec![(0, up())]),
    ];
    measures[0].left_barline = Some(Barline::RepeatStart);
    measures[1].ending_start = Some(vec![1]);
    measures[1].right_barline = Barline::RepeatEnd;
    measures[1].ending_stop = Some(EndingStop::Hooked);
    measures[2].ending_start = Some(vec![2]);
    measures[2].ending_stop = Some(EndingStop::Open);
    let score = one_staff(measures);
    assert_eq!(played_order(&score), [0, 1, 0, 2, 3]);
    // Down through the first ending, up where bar 0 starts again, down at its
    // third beat again and through the second ending.
    assert_eq!(
        heard(&score),
        [(2 * PPQ, 2 * BAR), (2 * BAR + 2 * PPQ, 4 * BAR)]
    );
}

#[test]
fn pedal_starting_in_the_middle_is_down_where_the_score_has_it_down() {
    let score = one_staff(vec![
        marked(vec![(2, down())]),
        plain(),
        marked(vec![(1, up())]),
        plain(),
    ]);
    // From bar 1: down at the start. From bar 2 it comes up on the second beat.
    assert_eq!(pedals(&perform(&score, &[1, 2, 3])), [(0, 0, BAR + PPQ)]);
    assert_eq!(pedals(&perform(&score, &[2, 3])), [(0, 0, PPQ)]);
    // Before the pedal, and after it.
    assert_eq!(pedals(&perform(&score, &[0])), [(0, 2 * PPQ, BAR)]);
    assert!(perform(&score, &[3]).pedals.is_empty());
}

#[test]
fn pedal_in_any_order_of_bars_is_down_only_where_written() {
    let score = one_staff(vec![
        marked(vec![(0, down())]),
        plain(),
        marked(vec![(0, up())]),
        plain(),
    ]);
    // Bars 0 and 1 are down; going on to bar 3, which is up, lets it up at the
    // end of bar 1 instead of carrying it to a bar that has none.
    assert_eq!(pedals(&perform(&score, &[0, 1, 3])), [(0, 0, 2 * BAR)]);
    // Back to bar 0 from bar 1: it goes down there at its first beat, so the
    // pedal changes at the jump.
    assert_eq!(
        pedals(&perform(&score, &[0, 1, 0, 1])),
        [(0, 0, 2 * BAR), (0, 2 * BAR, 4 * BAR)]
    );
    // Bar 1 is down because the pedal went down before it; bar 0 goes down at
    // its first beat, so the pedal changes between them.
    assert_eq!(
        pedals(&perform(&score, &[1, 0])),
        [(0, 0, BAR), (0, BAR, 2 * BAR)]
    );
    // Without a mark at the start of the bar it goes to, a pedal that is down
    // goes on: bar 1 is down from before it.
    assert_eq!(pedals(&perform(&score, &[0, 1, 1])), [(0, 0, 3 * BAR)]);
    // A bar played that the pedal does not reach.
    assert_eq!(pedals(&perform(&score, &[3, 0])), [(0, BAR, 2 * BAR)]);
}

#[test]
fn pedal_does_not_change_a_notes_length() {
    let with = one_staff(vec![marked(vec![(0, down()), (3, up())])]);
    let without = one_staff(vec![plain()]);
    assert_eq!(play(&with).notes, play(&without).notes);
}

#[test]
fn pedal_on_a_rest_counts() {
    let mut measure = bar(vec![]);
    measure.voices[0].events[1] = Event::Rest(Rest::new(quarter()));
    measure.voices[0].events[1]
        .directions_mut()
        .push(direction(down(), Beats::default()));
    assert_eq!(
        play(&one_staff(vec![measure])).pedals,
        [Pedal {
            seat: 0,
            start: PPQ,
            end: BAR
        }]
    );
}
