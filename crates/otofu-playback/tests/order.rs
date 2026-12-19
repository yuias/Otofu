use otofu_model::{
    Barline, Beats, Chord, Direction, DirectionKind, Duration, Enclosure, EndingStop, Event,
    Measure, NoteValue, Part, Pitch, Rest, Score, Staff, Step, TimeSignature, Voice,
};
use otofu_playback::{Moment, PPQ, bar_lengths, perform, played_order};

/// A bar with one voice resting for its whole length.
fn bar() -> Measure {
    let mut measure = Measure::default();
    let mut voice = Voice::new(1);
    voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
    measure.voices.push(voice);
    measure
}

fn bars(count: usize) -> Vec<Measure> {
    (0..count).map(|_| bar()).collect()
}

fn score(staves: Vec<Vec<Measure>>) -> Score {
    Score {
        parts: vec![Part {
            staves: staves.into_iter().map(Staff::new).collect(),
            ..Part::default()
        }],
        ..Score::default()
    }
}

fn single(measures: Vec<Measure>) -> Score {
    score(vec![measures])
}

fn starts(measure: &mut Measure) {
    measure.left_barline = Some(Barline::RepeatStart);
}

fn ends(measure: &mut Measure) {
    measure.right_barline = Barline::RepeatEnd;
}

fn ending(measure: &mut Measure, numbers: &[u8]) {
    measure.ending_start = Some(numbers.to_vec());
}

fn closes_ending(measure: &mut Measure, stop: EndingStop) {
    measure.ending_stop = Some(stop);
}

fn quarter() -> Event {
    Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 4),
        Duration::new(NoteValue::Quarter),
    ))
}

#[test]
fn no_repeats() {
    assert_eq!(played_order(&single(bars(4))), [0, 1, 2, 3]);
}

#[test]
fn an_empty_score_has_no_order() {
    assert_eq!(played_order(&Score::default()), Vec::<usize>::new());
}

#[test]
fn a_repeat_without_a_start_goes_back_to_the_beginning() {
    let mut measures = bars(4);
    ends(&mut measures[1]);
    assert_eq!(played_order(&single(measures)), [0, 1, 0, 1, 2, 3]);
}

#[test]
fn a_repeat_with_a_start_goes_back_to_it() {
    let mut measures = bars(4);
    starts(&mut measures[1]);
    ends(&mut measures[2]);
    assert_eq!(played_order(&single(measures)), [0, 1, 2, 1, 2, 3]);
}

#[test]
fn repeat_times_three_plays_the_section_three_times() {
    let mut measures = bars(3);
    starts(&mut measures[0]);
    ends(&mut measures[1]);
    measures[1].repeat_times = Some(3);
    assert_eq!(played_order(&single(measures)), [0, 1, 0, 1, 0, 1, 2]);
}

#[test]
fn endings_one_and_two() {
    let mut measures = bars(4);
    starts(&mut measures[0]);
    ending(&mut measures[1], &[1]);
    ends(&mut measures[1]);
    closes_ending(&mut measures[1], EndingStop::Hooked);
    ending(&mut measures[2], &[2]);
    closes_ending(&mut measures[2], EndingStop::Open);
    assert_eq!(played_order(&single(measures)), [0, 1, 0, 2, 3]);
}

#[test]
fn endings_of_several_bars_are_played_whole() {
    let mut measures = bars(6);
    starts(&mut measures[0]);
    ending(&mut measures[1], &[1]);
    ends(&mut measures[2]);
    ending(&mut measures[3], &[2]);
    assert_eq!(
        played_order(&single(measures)),
        [0, 1, 2, 0, 3, 4, 5],
        "the first ending ends at the repeat end, the second runs on to the score's end"
    );
}

#[test]
fn endings_one_and_two_then_three() {
    let mut measures = bars(4);
    starts(&mut measures[0]);
    ending(&mut measures[1], &[1, 2]);
    ends(&mut measures[1]);
    ending(&mut measures[2], &[3]);
    assert_eq!(played_order(&single(measures)), [0, 1, 0, 1, 0, 2, 3]);
}

#[test]
fn a_second_ending_that_also_repeats() {
    let mut measures = bars(4);
    starts(&mut measures[0]);
    ending(&mut measures[1], &[1]);
    ends(&mut measures[1]);
    ending(&mut measures[2], &[2]);
    ends(&mut measures[2]);
    assert_eq!(played_order(&single(measures.clone())), [0, 1, 0, 2, 3]);

    // A third pass leaves both endings out.
    measures[2].repeat_times = Some(3);
    assert_eq!(played_order(&single(measures)), [0, 1, 0, 2, 0, 3]);
}

#[test]
fn two_repeats_in_a_row() {
    let mut measures = bars(5);
    starts(&mut measures[0]);
    ends(&mut measures[1]);
    starts(&mut measures[2]);
    ends(&mut measures[3]);
    assert_eq!(
        played_order(&single(measures.clone())),
        [0, 1, 0, 1, 2, 3, 2, 3, 4]
    );

    // The second repeat goes back to where the first one ended.
    measures[2].left_barline = None;
    assert_eq!(played_order(&single(measures)), [0, 1, 0, 1, 2, 3, 2, 3, 4]);
}

#[test]
fn marks_on_the_first_staff_only() {
    let mut upper = bars(4);
    starts(&mut upper[1]);
    ending(&mut upper[2], &[1]);
    ends(&mut upper[2]);
    ending(&mut upper[3], &[2]);
    let expected = [0, 1, 2, 1, 3];
    assert_eq!(played_order(&score(vec![upper.clone(), bars(4)])), expected);
    assert_eq!(played_order(&score(vec![bars(4), upper])), expected);
}

#[test]
fn a_one_beat_pickup_is_one_beat_long() {
    let mut melody = bars(2);
    melody[0].attributes.time = Some(TimeSignature::new(4, 4));
    melody[0].voices[0].events = vec![quarter()];
    // The other staff rests the whole bar, which says nothing of its length.
    let mut accompaniment = bars(2);
    accompaniment[0].attributes.time = Some(TimeSignature::new(4, 4));
    for order in [
        score(vec![melody.clone(), accompaniment.clone()]),
        score(vec![accompaniment, melody]),
    ] {
        assert_eq!(bar_lengths(&order), [PPQ, 4 * PPQ]);
    }
}

#[test]
fn an_empty_bar_lasts_the_metre() {
    let mut measures = vec![Measure::default(), Measure::default()];
    measures[0].attributes.time = Some(TimeSignature::new(3, 4));
    assert_eq!(bar_lengths(&single(measures)), [3 * PPQ, 3 * PPQ]);
}

#[test]
fn a_metre_applies_until_the_next_one() {
    let mut measures = bars(3);
    measures[0].attributes.time = Some(TimeSignature::new(6, 8));
    measures[2].attributes.time = Some(TimeSignature::new(2, 4));
    assert_eq!(bar_lengths(&single(measures)), [3 * PPQ, 3 * PPQ, 2 * PPQ]);
}

#[test]
fn a_length_is_rounded_to_a_tick() {
    // A seventh of a whole note is 2194.29 ticks.
    let mut measures = bars(1);
    measures[0].voices[0].events = vec![Event::Rest(Rest::new(Duration::Exact(Beats::new(1, 7))))];
    assert_eq!(bar_lengths(&single(measures)), [2194]);
}

#[test]
fn a_bar_is_as_long_as_its_longest_voice() {
    let mut measures = bars(1);
    measures[0].voices = vec![
        Voice {
            number: 1,
            events: vec![quarter()],
        },
        Voice {
            number: 2,
            events: vec![quarter(), quarter()],
        },
    ];
    assert_eq!(bar_lengths(&single(measures)), [2 * PPQ]);
}

#[test]
fn malformed_marks_end_in_a_finite_order() {
    // An ending that is never closed runs to the end.
    let mut open = bars(3);
    starts(&mut open[0]);
    ending(&mut open[1], &[1]);
    assert_eq!(played_order(&single(open)), [0, 1, 2]);

    // Repeat ends with no start: each goes back to where the one before closed.
    let mut stray = bars(2);
    ends(&mut stray[0]);
    ends(&mut stray[1]);
    assert_eq!(played_order(&single(stray)), [0, 0, 1, 1]);

    // Zero and one times play the section once.
    for times in [0, 1] {
        let mut measures = bars(2);
        ends(&mut measures[0]);
        measures[0].repeat_times = Some(times);
        assert_eq!(played_order(&single(measures)), [0, 1]);
    }

    // The most a byte can say still stops.
    let mut many = bars(2);
    ends(&mut many[0]);
    many[0].repeat_times = Some(u8::MAX);
    assert_eq!(played_order(&single(many)).len(), 255 + 1);

    // An ending that names no pass is played whatever the pass.
    let mut nameless = bars(3);
    starts(&mut nameless[0]);
    ending(&mut nameless[1], &[]);
    ends(&mut nameless[1]);
    assert_eq!(played_order(&single(nameless)), [0, 1, 0, 1, 2]);

    // An ending that holds a pass the repeat never reaches is left out.
    let mut absent = bars(3);
    ending(&mut absent[1], &[3]);
    closes_ending(&mut absent[1], EndingStop::Open);
    assert_eq!(played_order(&single(absent)), [0, 2]);
}

#[test]
fn staves_of_different_lengths() {
    let short = bars(2);
    let mut long = bars(5);
    starts(&mut long[3]);
    ends(&mut long[4]);
    let score = score(vec![short, long]);
    assert_eq!(played_order(&score), [0, 1, 2, 3, 4, 3, 4]);
    assert_eq!(bar_lengths(&score), [4 * PPQ; 5]);
}

fn put(measure: &mut Measure, kind: DirectionKind, offset: Beats) {
    measure.voices[0].events[0]
        .directions_mut()
        .push(Direction {
            kind,
            placement: None,
            source_height: None,
            offset,
            shift: 0,
            align: None,
        });
}

/// Writes `text` in a bar, on its first event.
fn say(measure: &mut Measure, text: &str) {
    put(
        measure,
        DirectionKind::Words {
            text: text.into(),
            italic: false,
            bold: false,
            size: None,
        },
        Beats::default(),
    );
}

fn sign(measure: &mut Measure, kind: DirectionKind) {
    put(measure, kind, Beats::default());
}

fn order(measures: Vec<Measure>) -> Vec<usize> {
    played_order(&single(measures))
}

#[test]
fn jumps_da_capo() {
    let mut measures = bars(3);
    say(&mut measures[2], "D.C.");
    assert_eq!(order(measures), [0, 1, 2, 0, 1, 2]);
}

#[test]
fn jumps_da_capo_al_fine() {
    // The repeat before the Fine is played the first time and not the second.
    let mut measures = bars(5);
    starts(&mut measures[1]);
    ends(&mut measures[2]);
    say(&mut measures[3], "Fine");
    say(&mut measures[4], "D.C. al Fine");
    assert_eq!(order(measures), [0, 1, 2, 1, 2, 3, 4, 0, 1, 2, 3]);
}

#[test]
fn jumps_dal_segno_al_coda() {
    let build = |leave: &dyn Fn(&mut Measure), coda: &dyn Fn(&mut Measure)| {
        let mut measures = bars(8);
        sign(&mut measures[1], DirectionKind::Segno);
        leave(&mut measures[3]);
        say(&mut measures[5], "D.S. al Coda");
        coda(&mut measures[6]);
        order(measures)
    };
    let expected = [0, 1, 2, 3, 4, 5, 1, 2, 3, 6, 7];

    // "To Coda" as words, and the coda as a sign or as a word.
    let to_coda = |measure: &mut Measure| say(measure, "To Coda");
    let coda_sign = |measure: &mut Measure| sign(measure, DirectionKind::Coda);
    let coda_word = |measure: &mut Measure| say(measure, "Coda");
    assert_eq!(build(&to_coda, &coda_sign), expected);
    assert_eq!(build(&to_coda, &coda_word), expected);

    // The first of two coda signs leaves, and the last is the coda.
    assert_eq!(build(&coda_sign, &coda_sign), expected);

    // A sign beside the words of a "To Coda" is not a second coda.
    let both = |measure: &mut Measure| {
        say(measure, "To Coda \u{1D10C}");
        sign(measure, DirectionKind::Coda);
    };
    assert_eq!(build(&both, &coda_sign), expected);
}

#[test]
fn jumps_without_a_segno_do_nothing() {
    let mut measures = bars(3);
    say(&mut measures[1], "D.S.");
    assert_eq!(order(measures.clone()), [0, 1, 2]);

    // A segno after the words is not one to go back to.
    sign(&mut measures[2], DirectionKind::Segno);
    assert_eq!(order(measures), [0, 1, 2]);

    // The same with "al Coda", which then has no coda either.
    let mut measures = bars(3);
    say(&mut measures[1], "D.S. al Coda");
    sign(&mut measures[2], DirectionKind::Coda);
    assert_eq!(order(measures), [0, 1, 2]);
}

#[test]
fn jumps_dal_segno_goes_to_the_nearest_segno() {
    let mut measures = bars(6);
    sign(&mut measures[0], DirectionKind::Segno);
    sign(&mut measures[2], DirectionKind::Segno);
    say(&mut measures[4], "Dal Segno");
    assert_eq!(order(measures), [0, 1, 2, 3, 4, 2, 3, 4, 5]);
}

#[test]
fn jumps_words_are_read_whole() {
    // Each text in bar 2, with a segno in bar 0 to go back to.
    let jumps = |text: &str| {
        let mut measures = bars(3);
        sign(&mut measures[0], DirectionKind::Segno);
        say(&mut measures[2], text);
        order(measures) == [0, 1, 2, 0, 1, 2]
    };
    for text in [
        "D.C.",
        "DC",
        "dc",
        "D. C.",
        "d.c.",
        "Da Capo",
        "DA CAPO",
        "D.C. al Fine",
        "D.C. al Coda",
        "Da Capo al Fine",
        "D.C. al Fine senza repetizione",
        "D.S.",
        "DS",
        "D. S.",
        "Dal Segno",
        "dal segno al fine",
        "D.S. al Fine",
        "D.S. al Coda",
        "D.S. al \u{1D10C}",
        "D.S.\nal Coda",
    ] {
        assert!(jumps(text), "{text:?} jumps");
    }
    for text in [
        "",
        "Finale",
        "Fine",
        "fine tune the strings",
        "accel. molto al fine",
        "Capo 4th fret",
        "Washington D.C. Blues",
        "In D.C.",
        "al",
        "dal",
        "Da",
        "D",
        "Tuning D-A-D-G-B-D",
        "To Coda",
        "Segno",
        "Coda",
        "Coda 2",
        "dolce",
    ] {
        assert!(!jumps(text), "{text:?} does not jump");
    }

    // Only words jump: a rehearsal mark that reads "D.C." does not.
    let mut measures = bars(3);
    sign(&mut measures[0], DirectionKind::Segno);
    for text in ["D.C.", "D.S.", "Fine"] {
        put(
            &mut measures[1],
            DirectionKind::Rehearsal {
                text: text.into(),
                enclosure: Enclosure::None,
            },
            Beats::default(),
        );
    }
    assert_eq!(order(measures), [0, 1, 2]);
}

#[test]
fn jumps_fine_is_read_whole() {
    // "Fine" must end the piece, and no other text may.
    let ends_at_one = |text: &str| {
        let mut measures = bars(4);
        say(&mut measures[1], text);
        say(&mut measures[2], "D.C.");
        order(measures) == [0, 1, 2, 0, 1]
    };
    for text in ["Fine", "fine", "FINE", "Fine.", " Fine "] {
        assert!(ends_at_one(text), "{text:?} ends");
    }
    for text in [
        "Finale",
        "fine tune",
        "al fine",
        "accel. molto al fine",
        "D.C. al Fine",
        "Fine 1.",
        "To Coda",
    ] {
        assert!(!ends_at_one(text), "{text:?} does not end");
    }
}

#[test]
fn jumps_a_fine_without_a_jump_does_nothing() {
    let mut measures = bars(4);
    say(&mut measures[1], "Fine");
    assert_eq!(order(measures), [0, 1, 2, 3]);
}

#[test]
fn jumps_act_at_the_end_of_their_bar() {
    // Offsets before the bar, at its start, in it and past its end all
    // belong to the bar of the event that holds them.
    for offset in [
        Beats::new(-1, 4),
        Beats::default(),
        Beats::new(1, 2),
        Beats::new(1, 1),
        Beats::new(3, 1),
    ] {
        let mut measures = bars(4);
        put(
            &mut measures[2],
            DirectionKind::Words {
                text: "D.C. al Fine".into(),
                italic: false,
                bold: false,
                size: None,
            },
            offset,
        );
        put(
            &mut measures[1],
            DirectionKind::Words {
                text: "Fine".into(),
                italic: false,
                bold: false,
                size: None,
            },
            offset,
        );
        assert_eq!(order(measures), [0, 1, 2, 0, 1], "offset {offset}");
    }

    // A bar of one event: the words written before it or after it are the
    // same bar, so the bar is played.
    let mut measures = bars(3);
    say(&mut measures[0], "Fine");
    say(&mut measures[1], "D.C.");
    assert_eq!(order(measures), [0, 1, 0]);
}

#[test]
fn jumps_wait_for_the_last_pass_of_a_repeat() {
    // In the middle of a repeated section.
    let mut measures = bars(5);
    starts(&mut measures[1]);
    say(&mut measures[2], "D.C.");
    ends(&mut measures[3]);
    assert_eq!(
        order(measures),
        [0, 1, 2, 3, 1, 2, 0, 1, 2, 3, 4],
        "the repeat is not taken after the jump"
    );

    // At a repeat end: the repeat comes first.
    let mut measures = bars(3);
    starts(&mut measures[0]);
    ends(&mut measures[1]);
    say(&mut measures[1], "D.C.");
    assert_eq!(order(measures.clone()), [0, 1, 0, 1, 0, 1, 2]);

    // Played three times, it is taken after the third.
    measures[1].repeat_times = Some(3);
    assert_eq!(
        order(measures),
        [0, 1, 0, 1, 0, 1, 0, 1, 2],
        "the words wait for the third pass"
    );
}

#[test]
fn jumps_in_endings() {
    // In the second ending the first is left out when it is played again.
    let mut measures = bars(4);
    starts(&mut measures[0]);
    ending(&mut measures[1], &[1]);
    ends(&mut measures[1]);
    closes_ending(&mut measures[1], EndingStop::Hooked);
    ending(&mut measures[2], &[2]);
    closes_ending(&mut measures[2], EndingStop::Open);
    say(&mut measures[2], "D.C.");
    assert_eq!(order(measures.clone()), [0, 1, 0, 2, 0, 2, 3]);

    // A Fine there ends the piece after the ending.
    let mut fine = measures.clone();
    fine[2].voices[0].events[0].directions_mut().clear();
    say(&mut fine[2], "Fine");
    say(&mut fine[3], "D.C. al Fine");
    assert_eq!(order(fine), [0, 1, 0, 2, 3, 0, 2]);

    // Words in the first ending are played on the first pass only, and that
    // pass goes back.
    let mut first = bars(4);
    starts(&mut first[0]);
    ending(&mut first[1], &[1]);
    say(&mut first[1], "D.C.");
    ends(&mut first[1]);
    ending(&mut first[2], &[2]);
    closes_ending(&mut first[2], EndingStop::Open);
    assert_eq!(order(first), [0, 1, 0, 2, 3]);

    // A Fine in a first ending is not reached after the jump.
    let mut skipped = bars(5);
    starts(&mut skipped[0]);
    ending(&mut skipped[1], &[1]);
    say(&mut skipped[1], "Fine");
    ends(&mut skipped[1]);
    ending(&mut skipped[2], &[2]);
    closes_ending(&mut skipped[2], EndingStop::Open);
    say(&mut skipped[3], "D.C. al Fine");
    assert_eq!(order(skipped), [0, 1, 0, 2, 3, 0, 2, 3, 4]);
}

#[test]
fn jumps_play_the_last_ending_of_a_group() {
    let mut measures = bars(4);
    starts(&mut measures[0]);
    ending(&mut measures[1], &[1, 2]);
    ends(&mut measures[1]);
    ending(&mut measures[2], &[3]);
    say(&mut measures[3], "D.C.");
    assert_eq!(order(measures), [0, 1, 0, 1, 0, 2, 3, 0, 2, 3]);
}

#[test]
fn jumps_to_a_segno_inside_a_repeat() {
    let mut measures = bars(6);
    starts(&mut measures[1]);
    sign(&mut measures[2], DirectionKind::Segno);
    ends(&mut measures[3]);
    say(&mut measures[4], "D.S.");
    assert_eq!(
        order(measures),
        [0, 1, 2, 3, 1, 2, 3, 4, 2, 3, 4, 5],
        "the repeat is not taken the second time"
    );
}

#[test]
fn jumps_fine_inside_a_repeat() {
    let mut measures = bars(4);
    starts(&mut measures[0]);
    say(&mut measures[1], "Fine");
    ends(&mut measures[1]);
    say(&mut measures[3], "D.C. al Fine");
    assert_eq!(
        order(measures),
        [0, 1, 0, 1, 2, 3, 0, 1],
        "the Fine is passed over until a jump has been taken"
    );
}

#[test]
fn jumps_each_one_once() {
    let mut measures = bars(7);
    sign(&mut measures[1], DirectionKind::Segno);
    say(&mut measures[3], "D.S.");
    say(&mut measures[5], "D.C.");
    assert_eq!(
        order(measures),
        [0, 1, 2, 3, 1, 2, 3, 4, 5, 0, 1, 2, 3, 4, 5, 6]
    );
}

#[test]
fn jumps_in_several_staves_are_one() {
    let mut upper = bars(3);
    let mut lower = bars(3);
    say(&mut upper[1], "D.C. al Fine");
    say(&mut lower[1], "D.C. al Fine");
    say(&mut upper[0], "Fine");
    say(&mut lower[0], "Fine");
    assert_eq!(played_order(&score(vec![upper, lower])), [0, 1, 0]);

    // Another part holds the words of the same piece.
    let mut first = bars(3);
    let mut second = bars(3);
    say(&mut first[1], "D.C.");
    say(&mut second[1], "D.C.");
    let both = Score {
        parts: vec![
            Part {
                staves: vec![Staff::new(first)],
                ..Part::default()
            },
            Part {
                staves: vec![Staff::new(second)],
                ..Part::default()
            },
        ],
        ..Score::default()
    };
    assert_eq!(played_order(&both), [0, 1, 0, 1, 2]);

    // A mark on one staff is the score's.
    let mut marked = bars(3);
    say(&mut marked[1], "D.C.");
    assert_eq!(played_order(&score(vec![bars(3), marked])), [0, 1, 0, 1, 2]);
}

#[test]
fn jumps_a_coda_sign_beside_the_words_is_not_the_coda() {
    let mut measures = bars(3);
    sign(&mut measures[0], DirectionKind::Segno);
    sign(&mut measures[1], DirectionKind::Coda);
    say(&mut measures[1], "D.S. al Coda");
    assert_eq!(order(measures), [0, 1, 0, 1, 2]);
}

#[test]
fn jumps_al_coda_without_a_coda_goes_on_to_the_end() {
    let mut measures = bars(4);
    sign(&mut measures[0], DirectionKind::Segno);
    say(&mut measures[1], "D.S. al Coda");
    assert_eq!(order(measures.clone()), [0, 1, 0, 1, 2, 3]);

    // A "To Coda" with no coda after it does not leave either.
    say(&mut measures[2], "To Coda");
    assert_eq!(order(measures), [0, 1, 0, 1, 2, 3]);
}

#[test]
fn jumps_a_coda_before_the_segno_is_reached_by_playing_on() {
    let mut measures = bars(4);
    say(&mut measures[0], "To Coda");
    sign(&mut measures[1], DirectionKind::Segno);
    say(&mut measures[2], "D.S. al Coda");
    sign(&mut measures[3], DirectionKind::Coda);
    assert_eq!(order(measures), [0, 1, 2, 1, 2, 3]);
}

#[test]
fn jumps_a_coda_title_alone_changes_nothing() {
    let mut measures = bars(4);
    say(&mut measures[2], "Coda");
    sign(&mut measures[3], DirectionKind::Coda);
    assert_eq!(order(measures.clone()), [0, 1, 2, 3]);
    say(&mut measures[1], "To Coda");
    assert_eq!(order(measures), [0, 1, 2, 3]);
}

#[test]
fn jumps_leaving_for_the_coda_ends_the_walk_before_later_jumps() {
    // The coda runs to the end, so the "D.C." after the "To Coda" is never
    // reached.
    let mut measures = bars(9);
    sign(&mut measures[0], DirectionKind::Segno);
    say(&mut measures[2], "To Coda");
    say(&mut measures[4], "D.S. al Coda");
    say(&mut measures[6], "D.C. al Coda");
    sign(&mut measures[7], DirectionKind::Coda);
    assert_eq!(
        order(measures),
        [0, 1, 2, 3, 4, 0, 1, 2, 7, 8],
        "the coda is the last of the score"
    );
}

#[test]
fn jumps_play_a_bar_twice_like_a_repeat() {
    let mut measures = bars(3);
    say(&mut measures[1], "D.C.");
    let score = single(measures);
    let performance = perform(&score, &played_order(&score));
    let played: Vec<usize> = performance.bars.iter().map(|bar| bar.measure).collect();
    assert_eq!(played, [0, 1, 0, 1, 2]);

    // The first pass is where a start from a note in the bar begins.
    let moment = Moment {
        measure: 0,
        onset: Beats::default(),
    };
    assert_eq!(performance.tick_of(moment.clone(), 0), Some(0));
    assert_eq!(performance.tick_of(moment, 1), Some(2 * 4 * PPQ));
}

#[test]
fn jumps_end_for_any_marks() {
    // A small generator with a fixed seed, so a failure repeats.
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move |below: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % below
    };
    let texts = [
        "D.C.",
        "D.S.",
        "D.C. al Fine",
        "D.S. al Fine",
        "D.C. al Coda",
        "D.S. al Coda",
        "Fine",
        "To Coda",
        "Segno",
        "Coda",
        "rit.",
    ];
    let mut changed = 0;
    for _ in 0..3000 {
        let count = 1 + next(12) as usize;
        let mut full = Vec::new();
        let mut plain = Vec::new();
        let mut jumping = 0;
        for _ in 0..1 + next(2) {
            let mut repeats = bars(count);
            for measure in &mut repeats {
                if next(5) == 0 {
                    starts(measure);
                }
                if next(5) == 0 {
                    ends(measure);
                    if next(3) == 0 {
                        measure.repeat_times = Some(next(5) as u8);
                    }
                }
                if next(4) == 0 {
                    let numbers: Vec<u8> = (0..next(3)).map(|_| 1 + next(3) as u8).collect();
                    ending(measure, &numbers);
                }
                if next(6) == 0 {
                    closes_ending(measure, EndingStop::Open);
                }
            }
            let mut marked = repeats.clone();
            for measure in &mut marked {
                if next(2) == 0 {
                    let text = texts[next(texts.len() as u64) as usize];
                    say(measure, text);
                    jumping += usize::from(text.starts_with("D."));
                }
                if next(8) == 0 {
                    sign(measure, DirectionKind::Segno);
                }
                if next(8) == 0 {
                    sign(measure, DirectionKind::Coda);
                }
            }
            full.push(marked);
            plain.push(repeats);
        }
        let order = played_order(&score(full));
        let before = played_order(&score(plain));
        assert!(order.iter().all(|&measure| measure < count));
        // Up to the first jump the walk is the one without jumps, and each
        // jump adds at most one pass over the score.
        assert!(
            order.len() <= before.len() + (jumping + 1) * count,
            "{} bars from {} with {jumping} jumps of {count}",
            order.len(),
            before.len()
        );
        changed += usize::from(order != before);
    }
    assert!(changed > 500, "only {changed} of the scores jump");
}

#[test]
fn jumps_cost_follows_the_length() {
    let count = 50_000;
    let mut measures = bars(count);
    starts(&mut measures[10]);
    ends(&mut measures[20]);
    say(&mut measures[count - 1], "D.C.");
    let order = order(measures);
    assert_eq!(order.len(), 2 * count + 11);
}
