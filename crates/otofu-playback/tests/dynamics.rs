use otofu_model::{
    Barline, Beats, Chord, Clef, Direction, DirectionKind, Duration, Event, Grace, Hairpin,
    Measure, NotePlacement, NoteValue, Part, Pitch, Rest, Score, Spanner, SpannerKind, Staff, Step,
    Voice,
};
use otofu_playback::{Key, PPQ, Performance, perform, played_order};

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

fn dynamic(text: &str) -> DirectionKind {
    DirectionKind::Dynamic(text.into())
}

fn start(number: u8, shape: Hairpin) -> DirectionKind {
    DirectionKind::HairpinStart { number, shape }
}

fn stop(number: u8) -> DirectionKind {
    DirectionKind::HairpinStop { number }
}

fn quarter() -> Duration {
    Duration::new(NoteValue::Quarter)
}

fn note() -> Event {
    Event::Chord(Chord::single(Pitch::new(Step::C, 0, 4), quarter()))
}

fn rest() -> Event {
    Event::Rest(Rest::new(quarter()))
}

/// Four quarter notes, each with the directions written on it.
fn quarters(marks: Vec<(usize, DirectionKind)>) -> Vec<Event> {
    with(vec![note(), note(), note(), note()], marks)
}

fn with(mut events: Vec<Event>, marks: Vec<(usize, DirectionKind)>) -> Vec<Event> {
    for (event, kind) in marks {
        events[event]
            .directions_mut()
            .push(direction(kind, Beats::default()));
    }
    events
}

fn bar(voices: Vec<Vec<Event>>) -> Measure {
    let mut measure = Measure::default();
    for (index, events) in voices.into_iter().enumerate() {
        let mut voice = Voice::new(index as u8 + 1);
        voice.events = events;
        measure.voices.push(voice);
    }
    measure
}

/// A bar of four quarter notes with marks.
fn marked(marks: Vec<(usize, DirectionKind)>) -> Measure {
    bar(vec![quarters(marks)])
}

fn plain() -> Measure {
    marked(vec![])
}

/// One part with a staff for each list of measures.
fn staves(staves: Vec<Vec<Measure>>) -> Score {
    let mut score = Score {
        parts: vec![Part {
            staves: staves.into_iter().map(Staff::new).collect(),
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

fn one_staff(measures: Vec<Measure>) -> Score {
    staves(vec![measures])
}

fn play(score: &Score) -> Performance {
    perform(score, &played_order(score))
}

/// The velocities of the notes of one staff of the first part, by start.
fn velocities(performance: &Performance, staff: usize) -> Vec<u8> {
    performance
        .notes
        .iter()
        .filter(|note| note.seat == 0 && note.staff == staff)
        .map(|note| note.velocity)
        .collect()
}

fn heard(score: &Score) -> Vec<u8> {
    velocities(&play(score), 0)
}

#[test]
fn a_score_without_marks_plays_at_80() {
    assert_eq!(heard(&one_staff(vec![plain(), plain()])), [80; 8]);
}

#[test]
fn the_marks_have_their_levels() {
    let table = [
        ("pppp", 16),
        ("ppp", 24),
        ("pp", 36),
        ("p", 50),
        ("mp", 64),
        ("mf", 80),
        ("f", 96),
        ("ff", 112),
        ("fff", 120),
        ("ffff", 127),
        // Printed up to six, and nothing is louder or softer than the end.
        ("pppppp", 16),
        ("ffffff", 127),
    ];
    for (text, level) in table {
        let score = one_staff(vec![marked(vec![(1, dynamic(text))])]);
        assert_eq!(heard(&score), [80, level, level, level], "{text}");
    }
}

#[test]
fn text_around_a_mark_is_ignored_and_other_text_changes_nothing() {
    let table = [
        ("MF", 80),
        ("Sfz", 112),
        ("p dolce", 50),
        ("sub. p", 50),
        ("subito p", 50),
        ("più f", 96),
        ("piu f", 96),
        ("mp<", 64),
        ("(f)", 96),
    ];
    for (text, level) in table {
        let score = one_staff(vec![plain(), marked(vec![(0, dynamic(text))])]);
        assert_eq!(heard(&score)[4], level, "{text}");
    }
    for text in ["cresc.", "dim.", "simile", "dolce", "", "n", "pf", "sempre"] {
        let score = one_staff(vec![
            marked(vec![(0, dynamic("f"))]),
            marked(vec![(0, dynamic(text))]),
        ]);
        assert_eq!(heard(&score), [96; 8], "{text:?}");
    }
}

#[test]
fn accents_raise_only_their_own_chord() {
    for text in ["sf", "sfz", "sffz", "rf", "rfz", "fz"] {
        let score = one_staff(vec![marked(vec![(0, dynamic("mp")), (2, dynamic(text))])]);
        assert_eq!(heard(&score), [64, 64, 112, 64], "{text}");
    }
    // Under a louder level it does not make the chord softer.
    let score = one_staff(vec![marked(vec![(0, dynamic("fff")), (2, dynamic("sfz"))])]);
    assert_eq!(heard(&score), [120; 4]);
    // The level is untouched for the bars after it.
    let score = one_staff(vec![
        marked(vec![(0, dynamic("p")), (3, dynamic("sfz"))]),
        plain(),
    ]);
    assert_eq!(heard(&score), [50, 50, 50, 112, 50, 50, 50, 50]);
}

#[test]
fn fp_is_forte_for_its_chord_and_piano_after() {
    let score = one_staff(vec![
        marked(vec![(0, dynamic("ff")), (1, dynamic("fp"))]),
        plain(),
    ]);
    assert_eq!(heard(&score), [112, 96, 50, 50, 50, 50, 50, 50]);
    let table = [("sfp", 112, 50), ("sfzp", 112, 50), ("sfpp", 112, 36)];
    for (text, chord, after) in table {
        let score = one_staff(vec![marked(vec![(1, dynamic(text))])]);
        assert_eq!(heard(&score), [80, chord, after, after], "{text}");
    }
}

#[test]
fn a_mark_with_an_accent_and_a_level_at_one_moment_gives_both() {
    let score = one_staff(vec![marked(vec![(1, dynamic("p")), (1, dynamic("sfz"))])]);
    assert_eq!(heard(&score), [80, 112, 50, 50]);
}

#[test]
fn a_piano_mark_on_one_staff_counts_on_the_other() {
    let score = staves(vec![vec![marked(vec![(0, dynamic("p"))])], vec![plain()]]);
    let performance = play(&score);
    assert_eq!(velocities(&performance, 0), [50; 4]);
    assert_eq!(velocities(&performance, 1), [50; 4]);
}

#[test]
fn each_hand_with_a_mark_of_its_own_keeps_it() {
    let score = staves(vec![
        vec![marked(vec![(0, dynamic("p")), (2, dynamic("mf"))])],
        vec![marked(vec![(0, dynamic("f"))])],
    ]);
    let performance = play(&score);
    assert_eq!(velocities(&performance, 0), [50, 50, 80, 80]);
    // The upper staff's mark at beat 3 reaches the staff that has none there.
    assert_eq!(velocities(&performance, 1), [96, 96, 80, 80]);
}

#[test]
fn a_staff_with_a_mark_of_its_own_at_a_moment_takes_nothing_from_the_other() {
    let score = staves(vec![
        vec![marked(vec![(1, dynamic("sfz"))])],
        vec![marked(vec![(1, dynamic("p"))])],
    ]);
    let performance = play(&score);
    assert_eq!(velocities(&performance, 0), [80, 112, 80, 80]);
    assert_eq!(velocities(&performance, 1), [80, 50, 50, 50]);
}

#[test]
fn an_accent_raises_the_chords_starting_with_it_on_every_staff_that_takes_it() {
    let score = staves(vec![
        vec![bar(vec![
            quarters(vec![(1, dynamic("sfz"))]),
            quarters(vec![]),
        ])],
        vec![plain()],
    ]);
    let performance = play(&score);
    // The second voice's chord and the other staff's, but not the next ones.
    assert_eq!(
        velocities(&performance, 0),
        [80, 80, 112, 112, 80, 80, 80, 80]
    );
    assert_eq!(velocities(&performance, 1), [80, 112, 80, 80]);
}

#[test]
fn another_part_is_not_touched_and_the_first_staff_wins_at_a_moment() {
    let mut score = staves(vec![
        vec![marked(vec![(0, dynamic("p"))])],
        vec![marked(vec![(0, dynamic("ff"))])],
        vec![plain()],
    ]);
    score.parts.push(Part {
        staves: vec![Staff::new(vec![plain()])],
        ..Part::default()
    });
    score.assign_ids();
    let performance = play(&score);
    assert_eq!(velocities(&performance, 0)[..4], [50; 4]);
    assert_eq!(velocities(&performance, 1)[..4], [112; 4]);
    assert_eq!(velocities(&performance, 2)[..4], [50; 4]);
    let other: Vec<u8> = performance
        .notes
        .iter()
        .filter(|note| note.seat == 1)
        .map(|note| note.velocity)
        .collect();
    assert_eq!(other, [80; 4]);
}

#[test]
fn a_mark_counts_from_a_rest_a_later_voice_and_an_offset() {
    // On a rest.
    let score = one_staff(vec![bar(vec![with(
        vec![rest(), note(), note(), note()],
        vec![(0, dynamic("p"))],
    )])]);
    assert_eq!(heard(&score), [50; 3]);

    // In the second voice, which holds the later part of the bar.
    let score = one_staff(vec![bar(vec![
        quarters(vec![]),
        with(
            vec![
                Event::Rest(Rest::new(Duration::new(NoteValue::Half))),
                note(),
                note(),
            ],
            vec![(1, dynamic("f"))],
        ),
    ])]);
    let performance = play(&score);
    let by_start: Vec<(u64, u8)> = performance
        .notes
        .iter()
        .map(|note| (note.start / PPQ, note.velocity))
        .collect();
    assert_eq!(
        by_start,
        [(0, 80), (1, 80), (2, 96), (2, 96), (3, 96), (3, 96)]
    );
}

/// A mark offset by `by` whole notes from the event it is written on.
fn offset(measure: &mut Measure, event: usize, kind: DirectionKind, by: Beats) {
    measure.voices[0].events[event]
        .directions_mut()
        .push(direction(kind, by));
}

#[test]
fn an_offset_moves_the_mark_also_past_its_bar() {
    let mut first = plain();
    offset(&mut first, 0, dynamic("p"), Beats::new(1, 4));
    assert_eq!(
        heard(&one_staff(vec![first, plain()])),
        [80, 50, 50, 50, 50, 50, 50, 50]
    );

    // Written on the last beat, it falls in the next bar, which is where it
    // takes effect; before it nothing changes.
    let mut first = plain();
    offset(&mut first, 3, dynamic("f"), Beats::new(1, 4));
    assert_eq!(
        heard(&one_staff(vec![first, plain()])),
        [80, 80, 80, 80, 96, 96, 96, 96]
    );
    // Even two bars on.
    let mut first = plain();
    offset(&mut first, 3, dynamic("f"), Beats::new(5, 4));
    assert_eq!(
        heard(&one_staff(vec![first, plain(), plain()])),
        [80, 80, 80, 80, 80, 80, 80, 80, 96, 96, 96, 96]
    );
    // A mark written before the bar's start is at its start.
    let mut first = plain();
    offset(&mut first, 1, dynamic("f"), Beats::new(-1, 1));
    assert_eq!(heard(&one_staff(vec![first])), [96; 4]);
}

#[test]
fn two_marks_at_one_moment_on_one_staff_give_the_first() {
    let score = one_staff(vec![marked(vec![(0, dynamic("p")), (0, dynamic("f"))])]);
    assert_eq!(heard(&score), [50; 4]);
    // Of two voices, the first voice's.
    let score = one_staff(vec![bar(vec![
        quarters(vec![(0, dynamic("mp"))]),
        quarters(vec![(0, dynamic("ff"))]),
    ])]);
    assert_eq!(heard(&score), [64; 8]);
}

/// Bars 0 to 2 with the marks of bars 1; bar 1 closes a repeat of bars 0 and 1.
fn repeated() -> Score {
    let mut closing = marked(vec![(0, dynamic("f"))]);
    closing.right_barline = Barline::RepeatEnd;
    one_staff(vec![plain(), closing, plain()])
}

#[test]
fn a_repeat_goes_back_to_what_stands_there() {
    let score = repeated();
    assert_eq!(played_order(&score), [0, 1, 0, 1, 2]);
    // The second pass of bar 0 is as written, not as the end of the first.
    assert_eq!(
        heard(&score),
        [[80; 4], [96; 4], [80; 4], [96; 4], [96; 4],].concat()
    );
}

#[test]
fn playing_from_the_middle_or_some_bars_sounds_as_after_playing_up_to_there() {
    let score = repeated();
    let order = |bars: &[usize]| velocities(&perform(&score, bars), 0);
    assert_eq!(order(&[2]), [96; 4]);
    assert_eq!(order(&[0]), [80; 4]);
    assert_eq!(order(&[2, 0]), [[96; 4], [80; 4]].concat());
}

#[test]
fn a_hairpin_goes_to_the_mark_at_its_stop() {
    let score = one_staff(vec![
        marked(vec![(0, dynamic("p")), (0, start(1, Hairpin::Crescendo))]),
        marked(vec![(0, stop(1)), (0, dynamic("f"))]),
    ]);
    // A straight line from p to f over the bar, then f.
    assert_eq!(heard(&score), [50, 62, 73, 85, 96, 96, 96, 96]);

    let score = one_staff(vec![
        marked(vec![(0, dynamic("f")), (0, start(1, Hairpin::Diminuendo))]),
        marked(vec![(0, stop(1)), (0, dynamic("pp"))]),
    ]);
    assert_eq!(heard(&score), [96, 81, 66, 51, 36, 36, 36, 36]);
}

#[test]
fn a_hairpin_without_a_mark_goes_16_further_and_stays() {
    let up = one_staff(vec![
        marked(vec![(0, start(1, Hairpin::Crescendo))]),
        marked(vec![(0, stop(1))]),
    ]);
    assert_eq!(heard(&up), [80, 84, 88, 92, 96, 96, 96, 96]);
    let down = one_staff(vec![
        marked(vec![(0, dynamic("mf")), (0, start(1, Hairpin::Diminuendo))]),
        marked(vec![(0, stop(1))]),
    ]);
    assert_eq!(heard(&down), [80, 76, 72, 68, 64, 64, 64, 64]);
}

#[test]
fn a_hairpin_stays_within_1_to_127() {
    let down = one_staff(vec![
        marked(vec![
            (0, dynamic("pppp")),
            (0, start(1, Hairpin::Diminuendo)),
        ]),
        marked(vec![(0, stop(1))]),
    ]);
    let sounded = heard(&down);
    assert_eq!(sounded[0], 16);
    assert_eq!((sounded[4], sounded[7]), (1, 1));
    assert!(sounded.iter().all(|&velocity| velocity >= 1));
    let up = one_staff(vec![
        marked(vec![
            (0, dynamic("ffff")),
            (0, start(1, Hairpin::Crescendo)),
        ]),
        marked(vec![(0, stop(1))]),
    ]);
    assert_eq!(heard(&up), [127; 8]);
}

#[test]
fn a_hairpin_over_a_barline_is_one_line() {
    let score = one_staff(vec![
        marked(vec![(0, dynamic("mp")), (2, start(1, Hairpin::Crescendo))]),
        marked(vec![(2, stop(1)), (2, dynamic("ff"))]),
    ]);
    // 64 to 112 over four beats, from the third beat of the first bar.
    assert_eq!(heard(&score), [64, 64, 64, 76, 88, 100, 112, 112]);
    // Playing only the second bar sounds the same as after the first.
    assert_eq!(velocities(&perform(&score, &[1]), 0), [88, 100, 112, 112]);
}

#[test]
fn a_hairpin_needs_its_stop_and_a_stop_its_start() {
    let alone = one_staff(vec![
        marked(vec![(1, start(1, Hairpin::Crescendo))]),
        plain(),
    ]);
    assert_eq!(heard(&alone), [80; 8]);
    let stray = one_staff(vec![marked(vec![(1, stop(1))]), plain()]);
    assert_eq!(heard(&stray), [80; 8]);
    // Starts and stops of another number are not each other's.
    let other = one_staff(vec![marked(vec![
        (0, start(1, Hairpin::Crescendo)),
        (2, stop(2)),
    ])]);
    assert_eq!(heard(&other), [80; 4]);
    // A stop before its start (as written) is nothing, and so is an empty one.
    let backwards = one_staff(vec![marked(vec![
        (2, start(1, Hairpin::Crescendo)),
        (2, stop(1)),
    ])]);
    assert_eq!(heard(&backwards), [80; 4]);
}

#[test]
fn a_start_takes_the_first_stop_of_its_number() {
    // The second start opens while the first is open and has no stop.
    let score = one_staff(vec![marked(vec![
        (0, start(1, Hairpin::Crescendo)),
        (1, start(1, Hairpin::Diminuendo)),
        (3, stop(1)),
    ])]);
    assert_eq!(heard(&score), [80, 85, 91, 96]);
    // A hairpin that opens inside another takes over where it starts.
    let score = one_staff(vec![marked(vec![
        (0, start(1, Hairpin::Crescendo)),
        (1, start(2, Hairpin::Crescendo)),
        (2, stop(2)),
        (3, stop(1)),
    ])]);
    assert_eq!(heard(&score), [80, 85, 101, 101]);
}

#[test]
fn two_hairpins_in_a_row_go_on_from_where_the_first_ended() {
    let score = one_staff(vec![
        marked(vec![
            (0, start(1, Hairpin::Crescendo)),
            (2, stop(1)),
            (2, start(1, Hairpin::Diminuendo)),
        ]),
        marked(vec![(0, stop(1))]),
    ]);
    assert_eq!(heard(&score), [80, 88, 96, 88, 80, 80, 80, 80]);
    // With marks: p < f > p.
    let score = one_staff(vec![
        marked(vec![
            (0, dynamic("p")),
            (0, start(1, Hairpin::Crescendo)),
            (2, stop(1)),
            (2, dynamic("f")),
            (2, start(1, Hairpin::Diminuendo)),
        ]),
        marked(vec![(0, stop(1)), (0, dynamic("p"))]),
    ]);
    assert_eq!(heard(&score), [50, 73, 96, 73, 50, 50, 50, 50]);
}

#[test]
fn a_mark_after_the_stop_is_the_target_only_right_after_it() {
    let bars = |mark_at: usize| {
        one_staff(vec![
            marked(vec![(0, dynamic("mp")), (0, start(1, Hairpin::Crescendo))]),
            marked(vec![(0, stop(1)), (mark_at, dynamic("ff"))]),
        ])
    };
    // At the stop, and at the next chord after it: ff, which the line ends on.
    assert_eq!(heard(&bars(0))[..5], [64, 76, 88, 100, 112]);
    assert_eq!(heard(&bars(1))[..6], [64, 76, 88, 100, 112, 112]);
    // After a chord that sounds in between it is not: 16 up, and ff later.
    assert_eq!(heard(&bars(2))[..8], [64, 68, 72, 76, 80, 80, 112, 112]);
}

#[test]
fn a_mark_after_rests_is_still_right_after() {
    let rests = bar(vec![vec![Event::Rest(Rest::new(Duration::Measure))]]);
    let mut closing = rests.clone();
    closing.voices[0].events[0]
        .directions_mut()
        .push(direction(stop(1), Beats::default()));
    let score = one_staff(vec![
        marked(vec![(0, dynamic("mp")), (0, start(1, Hairpin::Crescendo))]),
        closing,
        rests,
        marked(vec![(0, dynamic("ff"))]),
    ]);
    // The hairpin runs over the bar it is written in, to the next mark.
    assert_eq!(heard(&score), [64, 76, 88, 100, 112, 112, 112, 112]);
}

#[test]
fn a_mark_against_the_hairpin_is_not_its_target() {
    let score = one_staff(vec![
        marked(vec![(0, dynamic("f")), (0, start(1, Hairpin::Crescendo))]),
        marked(vec![(0, stop(1)), (0, dynamic("p"))]),
    ]);
    assert_eq!(heard(&score), [96, 100, 104, 108, 50, 50, 50, 50]);
}

#[test]
fn a_mark_inside_a_hairpin_cuts_it_short() {
    let score = one_staff(vec![
        marked(vec![(0, start(1, Hairpin::Crescendo)), (2, dynamic("p"))]),
        marked(vec![(0, stop(1))]),
    ]);
    assert_eq!(heard(&score), [80, 84, 50, 50, 50, 50, 50, 50]);
}

#[test]
fn a_hairpin_into_a_repeat_is_read_as_written() {
    // Bar 0 opens the hairpin, bar 1 starts the repeat and closes it, bar 2
    // ends the repeat: [0, 1, 2, 1, 2].
    let mut middle = marked(vec![(2, stop(1))]);
    middle.left_barline = Some(Barline::RepeatStart);
    let mut end = plain();
    end.right_barline = Barline::RepeatEnd;
    let score = one_staff(vec![
        marked(vec![(2, start(1, Hairpin::Crescendo))]),
        middle,
        end,
    ]);
    assert_eq!(played_order(&score), [0, 1, 2, 1, 2]);
    // Bar 1 is the same both times, and bar 2 follows the hairpin's end.
    let (opening, closing, last) = ([80u8, 80, 80, 84], [88u8, 92, 96, 96], [96u8; 4]);
    assert_eq!(
        heard(&score),
        [opening, closing, last, closing, last].concat()
    );
}

#[test]
fn a_hairpin_on_one_staff_goes_on_the_other_unless_it_has_its_own() {
    let score = staves(vec![
        vec![marked(vec![
            (0, start(1, Hairpin::Crescendo)),
            (3, stop(1)),
        ])],
        vec![plain()],
    ]);
    let performance = play(&score);
    assert_eq!(velocities(&performance, 0), [80, 85, 91, 96]);
    assert_eq!(velocities(&performance, 1), [80, 85, 91, 96]);

    let score = staves(vec![
        vec![marked(vec![
            (0, start(1, Hairpin::Crescendo)),
            (3, stop(1)),
        ])],
        vec![marked(vec![
            (0, start(1, Hairpin::Diminuendo)),
            (3, stop(1)),
        ])],
    ]);
    let performance = play(&score);
    assert_eq!(velocities(&performance, 0), [80, 85, 91, 96]);
    assert_eq!(velocities(&performance, 1), [80, 75, 69, 64]);
}

#[test]
fn a_tied_note_has_the_velocity_of_its_first_note() {
    let mut score = one_staff(vec![
        marked(vec![(0, dynamic("p")), (3, start(1, Hairpin::Crescendo))]),
        marked(vec![(1, stop(1)), (1, dynamic("ff"))]),
    ]);
    let id = |measure: usize, event: usize| {
        let Event::Chord(chord) =
            &score.parts[0].staves[0].measures[measure].voices[0].events[event]
        else {
            unreachable!();
        };
        chord.notes[0].id
    };
    let (from, to) = (id(0, 3), id(1, 0));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    let performance = play(&score);
    // The second note is not marked, so it ends at 95 % of its length.
    assert_eq!(performance.notes[3].length, PPQ + PPQ * 95 / 100);
    // The line goes from p at the fourth beat to ff a quarter into the next
    // bar; the held note keeps the start of it.
    assert_eq!(performance.notes[3].velocity, 50);
    assert_eq!(performance.notes[4].velocity, 112);
}

#[test]
fn grace_notes_take_the_level_of_their_chord_and_not_its_accent() {
    let mut ornamented = Chord::single(Pitch::new(Step::C, 0, 5), quarter());
    ornamented.graces = vec![Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth)];
    let mut events = vec![note(), Event::Chord(ornamented), note(), note()];
    events = with(events, vec![(0, dynamic("mp")), (1, dynamic("sfz"))]);
    let score = one_staff(vec![bar(vec![events])]);
    let performance = play(&score);
    let heard: Vec<(Key, u8)> = performance
        .notes
        .iter()
        .map(|note| (note.key, note.velocity))
        .collect();
    assert_eq!(
        heard,
        [
            (Key::Pitch(60), 64),
            (Key::Pitch(74), 64),
            (Key::Pitch(72), 112),
            (Key::Pitch(60), 64),
            (Key::Pitch(60), 64),
        ]
    );

    // On a hairpin the grace is at the line where its chord starts.
    let mut ornamented = Chord::single(Pitch::new(Step::C, 0, 5), quarter());
    ornamented.graces = vec![Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth)];
    let events = with(
        vec![note(), Event::Chord(ornamented), note(), note()],
        vec![(0, start(1, Hairpin::Crescendo)), (3, stop(1))],
    );
    let performance = play(&one_staff(vec![bar(vec![events])]));
    let heard: Vec<u8> = performance.notes.iter().map(|note| note.velocity).collect();
    assert_eq!(heard, [80, 85, 85, 91, 96]);
}

#[test]
fn drums_follow_the_dynamics() {
    let mut drum = Chord::single(Pitch::new(Step::C, 0, 4), quarter());
    drum.notes[0].placement = NotePlacement::Unpitched {
        display: Some((Step::C, 5)),
        sound: None,
    };
    let events = with(
        vec![Event::Chord(drum.clone()), Event::Chord(drum)],
        vec![(1, dynamic("ff"))],
    );
    let mut measure = bar(vec![events]);
    measure.attributes.clef = Some(Clef::PERCUSSION);
    let performance = play(&one_staff(vec![measure]));
    let heard: Vec<(Key, u8)> = performance
        .notes
        .iter()
        .map(|note| (note.key, note.velocity))
        .collect();
    assert_eq!(heard, [(Key::Drum(38), 80), (Key::Drum(38), 112)]);
}

#[test]
fn marks_in_bars_nobody_plays_still_count() {
    let score = one_staff(vec![
        marked(vec![(0, dynamic("pp"))]),
        marked(vec![(0, dynamic("ff"))]),
        plain(),
    ]);
    assert_eq!(velocities(&perform(&score, &[2]), 0), [112; 4]);
}
