use otofu_model::{
    Barline, Beats, Chord, Duration, EndingStop, Event, Measure, NoteValue, Part, Pitch, Rest,
    Score, Staff, Step, TimeSignature, Voice,
};
use otofu_playback::{PPQ, bar_lengths, played_order};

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
