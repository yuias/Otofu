//! Changes of what stands on selected bars: what each writes on the staves it
//! reaches and takes back.

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Barline, Beats, Chord, Clef, ClefShape, Duration, EndingStop, Event, Measure, NoteValue, Part,
    Pitch, Rest, Score, Staff, Step, TimeSignature, Voice,
};
use otofu_playback::{perform, played_order};
use otofu_session::{BarAt, BarChange, BarEdit, BarMarks, BarRange, BarRefusal, Session, View};

fn font() -> Option<SmuflFont> {
    let assets = otofu_font::assets_dir()?;
    Some(SmuflFont::load_bravura(&assets).expect("assets are there but unreadable"))
}

macro_rules! font_or_skip {
    () => {
        match font() {
            Some(font) => font,
            None => {
                eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
                return;
            }
        }
    };
}

/// `count` bars numbered from 1, each a whole note.
fn numbered(count: u32) -> Vec<Measure> {
    (1..=count)
        .map(|number| {
            let mut measure = Measure::new(number);
            let mut voice = Voice::new(1);
            voice.events.push(Event::Chord(Chord::single(
                Pitch::new(Step::C, 0, 4),
                Duration::new(NoteValue::Whole),
            )));
            measure.voices.push(voice);
            measure
        })
        .collect()
}

/// Two parts of one staff each, so that a change that reaches one staff only
/// shows.
fn opened(staves: [Vec<Measure>; 2], font: SmuflFont) -> Session {
    let mut score = Score {
        parts: staves
            .into_iter()
            .enumerate()
            .map(|(at, measures)| Part {
                source_id: format!("P{}", at + 1),
                staves: vec![Staff::new(measures)],
                ..Part::default()
            })
            .collect(),
        ..Score::default()
    };
    score.assign_ids();
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

/// Bars `first..=last` of the top staff.
fn range(first: usize, last: usize) -> BarRange {
    let bar = |measure| BarAt {
        part: 0,
        staff: 0,
        measure,
    };
    BarRange {
        from: bar(first),
        to: bar(last),
        stack: false,
    }
}

/// Applies `change` to `first..=last` and answers what it made.
fn change(session: &mut Session, first: usize, last: usize, change: BarChange) -> BarEdit {
    change_on(session, &range(first, last), change)
}

/// As [`change`], on the staves `range` takes.
fn change_on(session: &mut Session, range: &BarRange, change: BarChange) -> BarEdit {
    let edit = session
        .change_bars(range, change)
        .expect("the bars are drawn");
    // As a front end does: an empty batch would still be a step to undo.
    if !edit.commands.is_empty() {
        session
            .apply(edit.commands.clone())
            .expect("the batch applies");
    }
    edit
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is writable")
}

fn bars(session: &Session, part: usize) -> &[Measure] {
    &session.score().parts[part].staves[0].measures
}

/// The bars of `part` with a repeat start, with a repeat end, and the count of
/// times each bar states.
fn signs(session: &Session, part: usize) -> (Vec<usize>, Vec<usize>, Vec<(usize, u8)>) {
    let measures = bars(session, part);
    let at = |holds: fn(&Measure) -> bool| {
        (0..measures.len())
            .filter(|&bar| holds(&measures[bar]))
            .collect::<Vec<_>>()
    };
    (
        at(|bar| bar.left_barline == Some(Barline::RepeatStart)),
        at(|bar| bar.right_barline == Barline::RepeatEnd),
        measures
            .iter()
            .enumerate()
            .filter_map(|(at, bar)| Some((at, bar.repeat_times?)))
            .collect(),
    )
}

#[test]
fn repeat_marks_every_staff_and_undoes() {
    let mut session = opened([numbered(4), numbered(4)], font_or_skip!());
    let before = json(&session);
    let off = BarMarks {
        barline: Barline::Regular,
        repeat: false,
        first_ending: false,
        second_ending: false,
        times: None,
        clef: Some(Clef::TREBLE),
        takes_clef: true,
    };
    assert_eq!(session.bar_marks(&range(1, 2)), Some(off));

    let edit = change(&mut session, 1, 2, BarChange::Repeat);
    assert_eq!(edit.select, Some(range(1, 2)));
    for part in 0..2 {
        assert_eq!(signs(&session, part), (vec![1], vec![2], vec![]));
    }
    let on = BarMarks {
        barline: Barline::RepeatEnd,
        repeat: true,
        first_ending: false,
        second_ending: false,
        times: Some(2),
        clef: Some(Clef::TREBLE),
        takes_clef: true,
    };
    assert_eq!(session.bar_marks(&range(1, 2)), Some(on));

    session.undo().expect("one step undoes it");
    assert_eq!(json(&session), before);
}

#[test]
fn repeat_from_bar_one_has_no_start_sign() {
    let mut session = opened([numbered(3), numbered(3)], font_or_skip!());
    change(&mut session, 0, 1, BarChange::Repeat);
    for part in 0..2 {
        assert_eq!(signs(&session, part), (vec![], vec![1], vec![]));
    }
    assert!(session.bar_marks(&range(0, 1)).expect("drawn").repeat);
}

#[test]
fn repeat_again_restores_the_final_barline() {
    let ending = || {
        let mut measures = numbered(4);
        measures[3].right_barline = Barline::Final;
        measures
    };
    let mut session = opened([ending(), ending()], font_or_skip!());
    let before = json(&session);

    change(&mut session, 2, 3, BarChange::Repeat);
    change(&mut session, 2, 3, BarChange::Times(3));
    for part in 0..2 {
        assert_eq!(signs(&session, part), (vec![2], vec![3], vec![(3, 3)]));
    }
    change(&mut session, 2, 3, BarChange::Repeat);
    assert_eq!(json(&session), before);

    // In the middle of the score a plain barline comes back.
    change(&mut session, 1, 1, BarChange::Repeat);
    change(&mut session, 1, 1, BarChange::Repeat);
    assert_eq!(json(&session), before);
}

#[test]
fn repeat_takes_off_signs_inside() {
    let signed = || {
        let mut measures = numbered(6);
        measures[0].right_barline = Barline::RepeatEnd;
        measures[2].right_barline = Barline::RepeatEnd;
        measures[2].repeat_times = Some(3);
        measures[3].left_barline = Some(Barline::RepeatStart);
        measures[5].left_barline = Some(Barline::RepeatStart);
        measures
    };
    let mut session = opened([signed(), signed()], font_or_skip!());
    let before = json(&session);

    change(&mut session, 1, 4, BarChange::Repeat);
    for part in 0..2 {
        // The signs outside the range stay.
        assert_eq!(signs(&session, part), (vec![1, 5], vec![0, 4], vec![]));
        assert_eq!(bars(&session, part)[2].right_barline, Barline::Regular);
    }

    session.undo().expect("one step undoes it");
    assert_eq!(json(&session), before);
}

#[test]
fn repeat_of_a_part_of_the_bars_grows_to_all_of_them() {
    let mut session = opened([numbered(5), numbered(5)], font_or_skip!());
    change(&mut session, 2, 3, BarChange::Repeat);
    assert!(!session.bar_marks(&range(0, 3)).expect("drawn").repeat);
    change(&mut session, 0, 3, BarChange::Repeat);
    for part in 0..2 {
        assert_eq!(signs(&session, part), (vec![], vec![3], vec![]));
    }
}

#[test]
fn repeat_is_played_as_often_as_asked() {
    let mut session = opened([numbered(4), numbered(4)], font_or_skip!());
    let played = |session: &Session| played_order(session.score());

    // Times says nothing where no repeat closes.
    let edit = change(&mut session, 1, 2, BarChange::Times(3));
    assert_eq!(edit.commands, []);
    assert_eq!(edit.select, Some(range(1, 2)));

    change(&mut session, 1, 2, BarChange::Repeat);
    assert_eq!(played(&session), [0, 1, 2, 1, 2, 3]);
    assert_eq!(change(&mut session, 1, 2, BarChange::Times(2)).commands, []);

    let twice = json(&session);
    change(&mut session, 1, 2, BarChange::Times(3));
    assert_eq!(played(&session), [0, 1, 2, 1, 2, 1, 2, 3]);
    assert_eq!(
        session.bar_marks(&range(1, 2)).expect("drawn").times,
        Some(3)
    );
    session.undo().expect("one step undoes it");
    assert_eq!(json(&session), twice);

    change(&mut session, 1, 2, BarChange::Times(3));
    change(&mut session, 1, 2, BarChange::Times(2));
    // Twice needs no count of its own.
    assert_eq!(json(&session), twice);
}

#[test]
fn barline_replaces_a_repeat_end() {
    let mut session = opened([numbered(4), numbered(4)], font_or_skip!());
    change(&mut session, 1, 2, BarChange::Repeat);
    change(&mut session, 1, 2, BarChange::Times(3));
    let before = json(&session);

    change(&mut session, 1, 2, BarChange::Barline(Barline::Double));
    for part in 0..2 {
        // The start sign stays.
        assert_eq!(signs(&session, part), (vec![1], vec![], vec![]));
        assert_eq!(bars(&session, part)[2].right_barline, Barline::Double);
    }
    // The barline it has already, and one that is no style, change nothing.
    for style in [Barline::Double, Barline::RepeatEnd, Barline::None] {
        let edit = change(&mut session, 1, 2, BarChange::Barline(style));
        assert_eq!(edit.commands, [], "{style:?}");
    }

    session.undo().expect("one step undoes it");
    assert_eq!(json(&session), before);
}

#[test]
fn barline_splits_a_declared_rest() {
    let mut resting: Vec<Measure> = (1..=4).map(Measure::new).collect();
    resting[0].multiple_rest = Some(4);
    let mut session = opened([numbered(4), resting], font_or_skip!());
    let before = json(&session);
    let declared = |session: &Session| -> Vec<Option<u32>> {
        bars(session, 1)
            .iter()
            .map(|bar| bar.multiple_rest)
            .collect()
    };

    change(&mut session, 1, 1, BarChange::Barline(Barline::Double));
    assert_eq!(declared(&session), [Some(2), None, Some(2), None]);
    session.undo().expect("one step undoes it");
    assert_eq!(json(&session), before);

    // A repeat sign at each end cuts the run twice.
    change(&mut session, 1, 1, BarChange::Repeat);
    assert_eq!(declared(&session), [Some(1), Some(1), Some(2), None]);
    session.undo().expect("one step undoes it");
    assert_eq!(json(&session), before);
}

/// The bars of `part` that open or stop an ending.
fn brackets(session: &Session, part: usize) -> Vec<(usize, Option<Vec<u8>>, Option<EndingStop>)> {
    bars(session, part)
        .iter()
        .enumerate()
        .filter(|(_, bar)| bar.ending_start.is_some() || bar.ending_stop.is_some())
        .map(|(at, bar)| (at, bar.ending_start.clone(), bar.ending_stop))
        .collect()
}

/// A one-bar ending as [`brackets`] reads it: the first hooked, a later one open.
fn bracket(at: usize, number: u8) -> (usize, Option<Vec<u8>>, Option<EndingStop>) {
    let stop = if number == 1 {
        EndingStop::Hooked
    } else {
        EndingStop::Open
    };
    (at, Some(vec![number]), Some(stop))
}

/// `count` bars, the last closed by a final barline.
fn finished(count: u32) -> Vec<Measure> {
    let mut measures = numbered(count);
    if let Some(last) = measures.last_mut() {
        last.right_barline = Barline::Final;
    }
    measures
}

/// Undoes `steps` steps and checks that the score reads as `before`.
fn undone(session: &mut Session, steps: usize, before: &str) {
    for _ in 0..steps {
        session.undo().expect("there is a step to undo");
    }
    assert_eq!(json(session), before);
}

#[test]
fn endings_one_and_two_play_in_order() {
    let mut session = opened([finished(5), finished(5)], font_or_skip!());
    let before = json(&session);
    let order = [0, 1, 2, 3, 0, 1, 2, 4];
    let written = |session: &Session| {
        for part in 0..2 {
            assert_eq!(brackets(session, part), [bracket(3, 1), bracket(4, 2)]);
            assert_eq!(signs(session, part), (vec![], vec![3], vec![]));
            // A second ending on the last bar leaves the piece ending there.
            assert_eq!(bars(session, part)[4].right_barline, Barline::Final);
        }
        assert_eq!(played_order(session.score()), order);
    };

    // The first ending alone writes the repeat.
    change(&mut session, 3, 3, BarChange::FirstEnding);
    change(&mut session, 4, 4, BarChange::SecondEnding);
    written(&session);
    let first = session.bar_marks(&range(3, 3)).expect("drawn");
    assert!(first.first_ending && !first.second_ending);
    let second = session.bar_marks(&range(4, 4)).expect("drawn");
    assert!(second.second_ending && !second.first_ending);
    let both = session.bar_marks(&range(3, 4)).expect("drawn");
    assert!(!both.first_ending && !both.second_ending);
    undone(&mut session, 2, &before);

    // The repeat first, over the bars up to the first ending.
    change(&mut session, 0, 3, BarChange::Repeat);
    change(&mut session, 3, 3, BarChange::FirstEnding);
    change(&mut session, 4, 4, BarChange::SecondEnding);
    written(&session);
    undone(&mut session, 3, &before);

    // The repeat first, over both endings: its sign gives way to the second.
    change(&mut session, 0, 4, BarChange::Repeat);
    change(&mut session, 3, 3, BarChange::FirstEnding);
    change(&mut session, 4, 4, BarChange::SecondEnding);
    written(&session);
    undone(&mut session, 3, &before);
}

#[test]
fn ending_again_takes_it_off() {
    let mut session = opened([finished(6), finished(6)], font_or_skip!());
    let before = json(&session);

    change(&mut session, 3, 3, BarChange::FirstEnding);
    let first = json(&session);
    change(&mut session, 4, 4, BarChange::SecondEnding);
    let both = json(&session);

    // The second goes alone, and the first stays.
    change(&mut session, 4, 4, BarChange::SecondEnding);
    assert_eq!(json(&session), first);
    undone(&mut session, 1, &both);

    // Without a first one a second is never played, so it goes as well. The
    // repeat stays.
    change(&mut session, 3, 3, BarChange::FirstEnding);
    for part in 0..2 {
        assert_eq!(brackets(&session, part), []);
        assert_eq!(signs(&session, part), (vec![], vec![3], vec![]));
    }
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 3, 0, 1, 2, 3, 4, 5]
    );
    undone(&mut session, 1, &both);
    undone(&mut session, 2, &before);
}

#[test]
fn ending_two_without_one_is_refused() {
    let mut session = opened([numbered(5), numbered(5)], font_or_skip!());
    let before = json(&session);
    let refused = |session: &Session, bar| {
        assert_eq!(
            session.change_bars(&range(bar, bar), BarChange::SecondEnding),
            Err(BarRefusal::NoFirstEnding)
        );
    };

    refused(&session, 0);
    refused(&session, 2);
    // A repeat without an ending before it.
    change(&mut session, 0, 1, BarChange::Repeat);
    refused(&session, 2);
    undone(&mut session, 1, &before);
    // An ending whose repeat sign a barline has replaced.
    change(&mut session, 1, 1, BarChange::FirstEnding);
    change(&mut session, 1, 1, BarChange::Barline(Barline::Double));
    refused(&session, 2);
    undone(&mut session, 2, &before);

    change(&mut session, 1, 1, BarChange::FirstEnding);
    change(&mut session, 2, 3, BarChange::SecondEnding);
    for part in 0..2 {
        assert_eq!(
            brackets(&session, part),
            [
                bracket(1, 1),
                (2, Some(vec![2]), None),
                (3, None, Some(EndingStop::Open)),
            ]
        );
    }
    undone(&mut session, 2, &before);
}

#[test]
fn ending_replaces_what_it_overlaps() {
    let mut session = opened([finished(6), finished(6)], font_or_skip!());
    let before = json(&session);
    let over = |session: &Session, expected: &[_], sign: usize| {
        for part in 0..2 {
            assert_eq!(brackets(session, part), expected);
            assert_eq!(signs(session, part), (vec![], vec![sign], vec![]));
        }
    };

    change(&mut session, 2, 3, BarChange::FirstEnding);
    change(&mut session, 4, 4, BarChange::SecondEnding);
    let both = json(&session);

    // Shortened at its start, it still runs into the second.
    change(&mut session, 3, 3, BarChange::FirstEnding);
    over(&session, &[bracket(3, 1), bracket(4, 2)], 3);
    undone(&mut session, 1, &both);

    // Shortened at its stop, the sign moves, and the second has nothing left to
    // follow.
    change(&mut session, 2, 2, BarChange::FirstEnding);
    over(&session, &[bracket(2, 1)], 2);
    assert_eq!(played_order(session.score()), [0, 1, 2, 0, 1, 3, 4, 5]);
    undone(&mut session, 1, &both);

    // Over the start of one and all of the other.
    change(&mut session, 3, 4, BarChange::FirstEnding);
    let over_both = [
        (3, Some(vec![1]), None),
        (4, None, Some(EndingStop::Hooked)),
    ];
    over(&session, &over_both, 4);
    undone(&mut session, 1, &both);
    undone(&mut session, 2, &before);

    // Over the stop of one.
    change(&mut session, 1, 2, BarChange::FirstEnding);
    let earlier = json(&session);
    change(&mut session, 2, 3, BarChange::FirstEnding);
    let later = [
        (2, Some(vec![1]), None),
        (3, None, Some(EndingStop::Hooked)),
    ];
    over(&session, &later, 3);
    undone(&mut session, 1, &earlier);
    undone(&mut session, 1, &before);

    // One that is never closed runs to the end of the score.
    let unclosed = || {
        let mut measures = finished(6);
        measures[1].ending_start = Some(vec![1]);
        measures
    };
    let mut session = opened([unclosed(), unclosed()], font_or_skip!());
    let before = json(&session);
    change(&mut session, 4, 4, BarChange::FirstEnding);
    over(&session, &[bracket(4, 1)], 4);
    undone(&mut session, 1, &before);
}

#[test]
fn ending_goes_with_its_repeat() {
    let mut session = opened([finished(5), finished(5)], font_or_skip!());
    let before = json(&session);
    change(&mut session, 3, 3, BarChange::FirstEnding);
    change(&mut session, 4, 4, BarChange::SecondEnding);
    let both = json(&session);

    // Taking the repeat off takes both endings, the one after it too.
    change(&mut session, 0, 3, BarChange::Repeat);
    assert_eq!(json(&session), before);
    undone(&mut session, 1, &both);

    // A repeat grown over the endings takes off the sign they need, so they go.
    change(&mut session, 0, 4, BarChange::Repeat);
    for part in 0..2 {
        assert_eq!(brackets(&session, part), []);
        assert_eq!(signs(&session, part), (vec![], vec![4], vec![]));
    }
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 3, 4, 0, 1, 2, 3, 4]
    );
    undone(&mut session, 1, &both);

    // A repeat over the second ending alone takes only that one.
    change(&mut session, 4, 4, BarChange::Repeat);
    for part in 0..2 {
        assert_eq!(brackets(&session, part), [bracket(3, 1)]);
        assert_eq!(signs(&session, part), (vec![4], vec![3, 4], vec![]));
    }
    assert_eq!(played_order(session.score()), [0, 1, 2, 3, 0, 1, 2, 4, 4]);
    undone(&mut session, 1, &both);

    // A start sign added before a first ending leaves both.
    change(&mut session, 2, 3, BarChange::Repeat);
    for part in 0..2 {
        assert_eq!(brackets(&session, part), [bracket(3, 1), bracket(4, 2)]);
        assert_eq!(signs(&session, part), (vec![2], vec![3], vec![]));
    }
    assert_eq!(played_order(session.score()), [0, 1, 2, 3, 2, 4]);
    undone(&mut session, 1, &both);
    undone(&mut session, 2, &before);
}

#[test]
fn ending_leaves_no_sign_that_plays_wrong() {
    let mut session = opened([finished(6), finished(6)], font_or_skip!());
    let before = json(&session);
    let left = |session: &Session, expected: (Vec<usize>, Vec<usize>, Vec<(usize, u8)>)| {
        for part in 0..2 {
            assert_eq!(brackets(session, part), []);
            assert_eq!(signs(session, part), expected);
        }
    };

    // A repeat that takes an ending off takes the sign closing it too.
    change(&mut session, 2, 3, BarChange::FirstEnding);
    change(&mut session, 4, 4, BarChange::SecondEnding);
    let both = json(&session);
    change(&mut session, 0, 2, BarChange::Repeat);
    left(&session, (vec![], vec![2], vec![]));
    undone(&mut session, 1, &both);

    // Without the repeat sign the second ending would never be played.
    change(&mut session, 3, 3, BarChange::Barline(Barline::Double));
    left(&session, (vec![], vec![], vec![]));
    assert_eq!(played_order(session.score()), [0, 1, 2, 3, 4, 5]);
    undone(&mut session, 1, &both);
    undone(&mut session, 2, &before);

    // A start sign inside the ending would go back into it.
    change(&mut session, 2, 3, BarChange::Repeat);
    let repeated = json(&session);
    change(&mut session, 1, 3, BarChange::FirstEnding);
    change(&mut session, 4, 4, BarChange::SecondEnding);
    assert_eq!(played_order(session.score()), [0, 1, 2, 3, 0, 4, 5]);
    undone(&mut session, 2, &repeated);
    undone(&mut session, 1, &before);
}

#[test]
fn ending_splits_a_declared_rest() {
    let mut resting: Vec<Measure> = (1..=4).map(Measure::new).collect();
    resting[0].multiple_rest = Some(4);
    let mut session = opened([numbered(4), resting], font_or_skip!());
    let before = json(&session);

    change(&mut session, 1, 2, BarChange::FirstEnding);
    let declared: Vec<_> = bars(&session, 1)
        .iter()
        .map(|bar| bar.multiple_rest)
        .collect();
    assert_eq!(declared, [Some(1), Some(2), None, Some(1)]);
    undone(&mut session, 1, &before);
}

const TENOR: Clef = Clef {
    shape: ClefShape::C,
    line: 4,
    octave_change: 0,
};
const TREBLE_8VB: Clef = Clef {
    octave_change: -1,
    ..Clef::TREBLE
};
const BASS_8VB: Clef = Clef {
    octave_change: -1,
    ..Clef::BASS
};

/// Bars `first..=last` of both staves.
fn both(first: usize, last: usize) -> BarRange {
    let mut range = range(first, last);
    range.to.part = 1;
    range
}

/// Bars `first..=last` of the lower staff alone.
fn lower(first: usize, last: usize) -> BarRange {
    let mut range = both(first, last);
    range.from.part = 1;
    range
}

/// `count` bars of whole notes, the first stating a treble clef.
fn trebled(count: u32) -> Vec<Measure> {
    let mut measures = numbered(count);
    measures[0].attributes.clef = Some(Clef::TREBLE);
    measures
}

/// A bar of two half notes, the second with `clef` in front of it.
fn halves(number: u32, clef: Option<Clef>) -> Measure {
    let mut measure = Measure::new(number);
    measure.voices.push(two_halves(1, clef));
    measure
}

fn two_halves(number: u8, clef: Option<Clef>) -> Voice {
    let half = || Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Half));
    let mut voice = Voice::new(number);
    voice.events.push(Event::Chord(half()));
    let mut second = half();
    second.clef_change = clef;
    voice.events.push(Event::Chord(second));
    voice
}

/// The bars of `part` that state a clef.
fn stated(session: &Session, part: usize) -> Vec<(usize, Clef)> {
    bars(session, part)
        .iter()
        .enumerate()
        .filter_map(|(at, bar)| Some((at, bar.attributes.clef?)))
        .collect()
}

/// The clef changes on the events of `part`, as bar, onset and clef.
fn inside(session: &Session, part: usize) -> Vec<(usize, Beats, Clef)> {
    let time = TimeSignature::new(4, 4);
    bars(session, part)
        .iter()
        .enumerate()
        .flat_map(|(at, bar)| {
            bar.clef_changes(&time)
                .into_iter()
                .map(move |(onset, clef)| (at, onset, clef))
        })
        .collect()
}

#[test]
fn clef_from_one_bar_runs_to_the_next_change() {
    let written = || {
        let mut measures = trebled(6);
        measures[4].attributes.clef = Some(Clef::ALTO);
        measures
    };
    let mut session = opened([written(), written()], font_or_skip!());
    let before = json(&session);
    let marked = |session: &Session, bar| session.bar_marks(&range(bar, bar)).expect("drawn").clef;

    let edit = change(&mut session, 1, 1, BarChange::Clef(Clef::BASS));
    assert_eq!(edit.select, Some(range(1, 1)));
    assert_eq!(
        stated(&session, 0),
        [(0, Clef::TREBLE), (1, Clef::BASS), (4, Clef::ALTO)]
    );
    assert_eq!(stated(&session, 1), [(0, Clef::TREBLE), (4, Clef::ALTO)]);
    assert_eq!(marked(&session, 3), Some(Clef::BASS));
    assert_eq!(marked(&session, 4), Some(Clef::ALTO));
    // The two staves differ.
    assert_eq!(session.bar_marks(&both(1, 1)).expect("drawn").clef, None);
    undone(&mut session, 1, &before);

    // The clef of the next change joins up with it.
    change(&mut session, 2, 2, BarChange::Clef(Clef::ALTO));
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (2, Clef::ALTO)]);
    undone(&mut session, 1, &before);

    // Two staves, the nearer change being the other's.
    let other = || {
        let mut measures = trebled(6);
        measures[3].attributes.clef = Some(Clef::ALTO);
        measures
    };
    let mut session = opened([written(), other()], font_or_skip!());
    let before = json(&session);
    change_on(&mut session, &both(1, 1), BarChange::Clef(Clef::BASS));
    assert_eq!(
        stated(&session, 0),
        [
            (0, Clef::TREBLE),
            (1, Clef::BASS),
            (3, Clef::TREBLE),
            (4, Clef::ALTO),
        ]
    );
    assert_eq!(
        stated(&session, 1),
        [(0, Clef::TREBLE), (1, Clef::BASS), (3, Clef::ALTO)]
    );
    undone(&mut session, 1, &before);

    // In a part view every staff shown is that part's.
    let part = session.score().parts[1].id;
    session.set_view(View::Part(part)).expect("a part");
    let mut all = lower(1, 1);
    all.stack = true;
    change_on(&mut session, &all, BarChange::Clef(Clef::BASS));
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (4, Clef::ALTO)]);
    assert_eq!(
        stated(&session, 1),
        [(0, Clef::TREBLE), (1, Clef::BASS), (3, Clef::ALTO)]
    );
    undone(&mut session, 1, &before);
}

#[test]
fn clef_from_one_bar_ends_at_a_change_inside_a_bar() {
    let written = || {
        let mut measures = trebled(5);
        measures[3] = halves(4, Some(Clef::ALTO));
        measures
    };
    // The lower staff has no change: its own clef comes back at the same
    // moment, on the note there or, with none, on the next bar.
    let halved = || {
        let mut measures = trebled(5);
        measures[3] = halves(4, None);
        measures
    };
    let half = Beats::new(1, 2);
    for (below, restated, changes) in [
        (halved(), vec![], vec![(3, half, Clef::TREBLE)]),
        (trebled(5), vec![(4, Clef::TREBLE)], vec![]),
    ] {
        let mut session = opened([written(), below], font_or_skip!());
        let before = json(&session);

        change(&mut session, 1, 1, BarChange::Clef(Clef::BASS));
        assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (1, Clef::BASS)]);
        assert_eq!(inside(&session, 0), [(3, half, Clef::ALTO)]);
        undone(&mut session, 1, &before);

        // The clef of that change needs no change there any more.
        change(&mut session, 1, 1, BarChange::Clef(Clef::ALTO));
        assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (1, Clef::ALTO)]);
        assert_eq!(inside(&session, 0), []);
        undone(&mut session, 1, &before);

        change_on(&mut session, &both(1, 1), BarChange::Clef(Clef::BASS));
        assert_eq!(inside(&session, 0), [(3, half, Clef::ALTO)]);
        let mut expected = vec![(0, Clef::TREBLE), (1, Clef::BASS)];
        expected.extend(restated);
        assert_eq!(stated(&session, 1), expected);
        assert_eq!(inside(&session, 1), changes);
        undone(&mut session, 1, &before);
    }
}

#[test]
fn clef_over_two_bars_comes_back_after() {
    let mut resting: Vec<Measure> = (1..=5).map(Measure::new).collect();
    resting[0].multiple_rest = Some(5);
    let mut session = opened([trebled(5), resting], font_or_skip!());
    let before = json(&session);

    change(&mut session, 1, 2, BarChange::Clef(Clef::BASS));
    assert_eq!(
        stated(&session, 0),
        [(0, Clef::TREBLE), (1, Clef::BASS), (3, Clef::TREBLE)]
    );
    // The declared rest ends where a clef is written.
    let declared: Vec<_> = bars(&session, 1)
        .iter()
        .map(|bar| bar.multiple_rest)
        .collect();
    assert_eq!(declared, [Some(1), Some(2), None, Some(2), None]);
    undone(&mut session, 1, &before);

    // The last change before the bar after is one on a note.
    let written = || {
        let mut measures = trebled(5);
        measures[2] = halves(3, Some(Clef::ALTO));
        measures
    };
    let mut session = opened([written(), written()], font_or_skip!());
    let before = json(&session);
    change(&mut session, 1, 2, BarChange::Clef(Clef::BASS));
    assert_eq!(
        stated(&session, 0),
        [(0, Clef::TREBLE), (1, Clef::BASS), (3, Clef::ALTO)]
    );
    assert_eq!(inside(&session, 0), []);
    undone(&mut session, 1, &before);

    // The bar after states its own, which stays unless the new clef says it.
    let written = || {
        let mut measures = trebled(5);
        measures[3].attributes.clef = Some(Clef::ALTO);
        measures
    };
    let mut session = opened([written(), written()], font_or_skip!());
    let before = json(&session);
    change(&mut session, 1, 2, BarChange::Clef(Clef::BASS));
    assert_eq!(
        stated(&session, 0),
        [(0, Clef::TREBLE), (1, Clef::BASS), (3, Clef::ALTO)]
    );
    undone(&mut session, 1, &before);
    change(&mut session, 1, 2, BarChange::Clef(Clef::ALTO));
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (1, Clef::ALTO)]);
    undone(&mut session, 1, &before);

    // It states its own on its first note, or changes later on.
    let noted = || {
        let mut measures = trebled(5);
        measures[3] = halves(4, None);
        *measures[3].voices[0].events[0].clef_change_mut() = Some(Clef::ALTO);
        measures
    };
    let later = || {
        let mut measures = trebled(5);
        measures[3] = halves(4, Some(Clef::ALTO));
        measures
    };
    let mut session = opened([noted(), later()], font_or_skip!());
    let before = json(&session);
    change_on(&mut session, &both(1, 2), BarChange::Clef(Clef::BASS));
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (1, Clef::BASS)]);
    assert_eq!(
        stated(&session, 1),
        [(0, Clef::TREBLE), (1, Clef::BASS), (3, Clef::TREBLE)]
    );
    assert_eq!(inside(&session, 1), [(3, Beats::new(1, 2), Clef::ALTO)]);
    undone(&mut session, 1, &before);
    change_on(&mut session, &both(1, 2), BarChange::Clef(Clef::ALTO));
    assert_eq!(inside(&session, 0), []);
    assert_eq!(inside(&session, 1), [(3, Beats::new(1, 2), Clef::ALTO)]);
    undone(&mut session, 1, &before);
}

#[test]
fn clef_as_before_takes_the_change_off() {
    let mut session = opened([trebled(5), trebled(5)], font_or_skip!());
    let before = json(&session);
    let nothing = |session: &mut Session, first, last, clef| {
        let edit = change(session, first, last, BarChange::Clef(clef));
        assert_eq!(edit.commands, []);
        assert_eq!(edit.select, Some(range(first, last)));
    };
    nothing(&mut session, 2, 2, Clef::TREBLE);
    nothing(&mut session, 1, 3, Clef::TREBLE);

    change(&mut session, 2, 2, BarChange::Clef(Clef::BASS));
    nothing(&mut session, 2, 2, Clef::BASS);
    change(&mut session, 2, 2, BarChange::Clef(Clef::TREBLE));
    assert_eq!(json(&session), before);

    change(&mut session, 1, 2, BarChange::Clef(Clef::BASS));
    change(&mut session, 1, 2, BarChange::Clef(Clef::TREBLE));
    assert_eq!(json(&session), before);
    undone(&mut session, 4, &before);

    // The first bar of the score states its clef even where it is the usual
    // one.
    let mut session = opened([numbered(3), numbered(3)], font_or_skip!());
    let before = json(&session);
    change(&mut session, 0, 0, BarChange::Clef(Clef::TREBLE));
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE)]);
    undone(&mut session, 1, &before);
}

#[test]
fn clef_keeps_every_pitch() {
    let written = |first: Clef| {
        let mut measures = numbered(4);
        measures[0].attributes.clef = Some(first);
        measures[2] = halves(3, None);
        measures
    };
    for clef in [
        Clef::TREBLE,
        Clef::BASS,
        Clef::ALTO,
        TENOR,
        TREBLE_8VB,
        BASS_8VB,
    ] {
        // One that differs from what stands there.
        let first = if clef == Clef::BASS {
            Clef::TREBLE
        } else {
            Clef::BASS
        };
        let mut session = opened([written(first), written(first)], font_or_skip!());
        let before = json(&session);
        let heard = |session: &Session| perform(session.score(), &played_order(session.score()));
        let pitches = |session: &Session| -> Vec<Pitch> {
            bars(session, 0)
                .iter()
                .flat_map(|bar| &bar.voices)
                .flat_map(|voice| &voice.events)
                .filter_map(|event| match event {
                    Event::Chord(chord) => chord.notes[0].pitch(),
                    Event::Rest(_) => None,
                })
                .collect()
        };
        let (sound, spelled) = (heard(&session), pitches(&session));
        let below = serde_json::to_string(&session.score().parts[1]).expect("writable");

        change(&mut session, 1, 2, BarChange::Clef(clef));
        assert_eq!(stated(&session, 0)[1], (1, clef), "{clef:?}");
        assert_eq!(heard(&session), sound, "{clef:?}");
        assert_eq!(pitches(&session), spelled, "{clef:?}");
        assert_eq!(
            serde_json::to_string(&session.score().parts[1]).expect("writable"),
            below
        );
        undone(&mut session, 1, &before);
    }
}

#[test]
fn clef_clears_changes_inside_bars() {
    let written = || {
        let mut measures = trebled(5);
        // Two voices change at one moment, the second unseen behind the first.
        measures[1] = halves(2, Some(Clef::BASS));
        measures[1].voices.push(two_halves(2, Some(Clef::ALTO)));
        measures[2] = halves(3, None);
        *measures[2].voices[0].events[0].clef_change_mut() = Some(TENOR);
        measures
    };
    let mut session = opened([written(), written()], font_or_skip!());
    let before = json(&session);
    let changes = |session: &Session, part| {
        bars(session, part)
            .iter()
            .flat_map(|bar| &bar.voices)
            .flat_map(|voice| &voice.events)
            .filter(|event| event.clef_change().is_some())
            .count()
    };

    change(&mut session, 1, 2, BarChange::Clef(BASS_8VB));
    assert_eq!(changes(&session, 0), 0);
    assert_eq!(changes(&session, 1), 3);
    assert_eq!(
        stated(&session, 0),
        [(0, Clef::TREBLE), (1, BASS_8VB), (3, TENOR)]
    );
    undone(&mut session, 1, &before);

    // One bar: the change inside it goes, and the next one ends the run.
    change(&mut session, 1, 1, BarChange::Clef(Clef::TREBLE));
    assert_eq!(changes(&session, 0), 1);
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE)]);
    assert_eq!(inside(&session, 0), [(2, Beats::default(), TENOR)]);
    undone(&mut session, 1, &before);
}

#[test]
fn clef_drops_source_rest_heights() {
    let resting = |number, value: NoteValue, count: usize| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        for _ in 0..count {
            let mut rest = Rest::new(Duration::new(value));
            rest.position = Some((Step::D, 5));
            voice.events.push(Event::Rest(rest));
        }
        measure.voices.push(voice);
        measure
    };
    let placed = |session: &Session, part| -> Vec<(usize, usize)> {
        bars(session, part)
            .iter()
            .enumerate()
            .map(|(at, bar)| {
                let count = bar
                    .voices
                    .iter()
                    .flat_map(|voice| &voice.events)
                    .filter(|event| matches!(event, Event::Rest(rest) if rest.position.is_some()))
                    .count();
                (at, count)
            })
            .collect()
    };
    let written = || {
        let mut measures: Vec<Measure> = (1..=5)
            .map(|number| resting(number, NoteValue::Half, 2))
            .collect();
        measures[0].attributes.clef = Some(Clef::TREBLE);
        measures
    };
    let mut session = opened([written(), written()], font_or_skip!());
    let before = json(&session);

    assert_eq!(
        change(&mut session, 1, 2, BarChange::Clef(Clef::TREBLE)).commands,
        []
    );
    change(&mut session, 1, 2, BarChange::Clef(Clef::BASS));
    assert_eq!(
        placed(&session, 0),
        [(0, 2), (1, 0), (2, 0), (3, 2), (4, 2)]
    );
    assert_eq!(
        placed(&session, 1),
        [(0, 2), (1, 2), (2, 2), (3, 2), (4, 2)]
    );
    undone(&mut session, 1, &before);

    // Up to a change inside a bar, the rests before it are read through the
    // new clef and those from it on as before.
    let ended = || {
        let mut measures = written();
        *measures[3].voices[0].events[1].clef_change_mut() = Some(Clef::ALTO);
        measures
    };
    let mut session = opened([ended(), written()], font_or_skip!());
    let before = json(&session);
    change(&mut session, 1, 1, BarChange::Clef(Clef::BASS));
    assert_eq!(
        placed(&session, 0),
        [(0, 2), (1, 0), (2, 0), (3, 1), (4, 2)]
    );
    undone(&mut session, 1, &before);
}

#[test]
fn clef_leaves_percussion_alone() {
    let drums = || {
        let mut measures = numbered(3);
        measures[0].attributes.clef = Some(Clef::PERCUSSION);
        measures
    };
    let mut session = opened([trebled(3), drums()], font_or_skip!());
    let before = json(&session);
    let marks = |session: &Session, range| {
        let marks = session.bar_marks(&range).expect("drawn");
        (marks.takes_clef, marks.clef)
    };
    assert_eq!(marks(&session, both(1, 2)), (true, Some(Clef::TREBLE)));
    assert_eq!(marks(&session, lower(1, 2)), (false, None));

    change_on(&mut session, &both(1, 1), BarChange::Clef(Clef::BASS));
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (1, Clef::BASS)]);
    assert_eq!(stated(&session, 1), [(0, Clef::PERCUSSION)]);
    undone(&mut session, 1, &before);

    let edit = change_on(&mut session, &lower(1, 2), BarChange::Clef(Clef::BASS));
    assert_eq!(edit.commands, []);
    // Nor is a percussion clef one to give a staff.
    let edit = change(&mut session, 1, 2, BarChange::Clef(Clef::PERCUSSION));
    assert_eq!(edit.commands, []);
}

#[test]
fn clef_taken_off_lets_a_part_gather_its_rests() {
    let resting = (1..=5)
        .map(|number| {
            let mut measure = Measure::new(number);
            let mut voice = Voice::new(1);
            voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
            measure.voices.push(voice);
            measure
        })
        .collect();
    let mut session = opened([numbered(5), resting], font_or_skip!());
    let part = session.score().parts[1].id;
    // The bar numbers the drawn bar at `bar` stands for.
    let drawn = |session: &Session, bar| {
        let held = session.bars_held(&lower(bar, bar)).expect("drawn");
        (held.first, held.last)
    };
    session.set_view(View::Part(part)).expect("a part");
    let before = json(&session);
    assert_eq!(drawn(&session, 0), (1, 5));

    // Set from the score, where each bar is drawn on its own.
    session.set_view(View::Score).expect("the score");
    change_on(&mut session, &lower(2, 2), BarChange::Clef(Clef::BASS));
    session.set_view(View::Part(part)).expect("a part");
    assert_eq!(drawn(&session, 0), (1, 2));
    assert_eq!(drawn(&session, 2), (3, 5));

    change_on(&mut session, &lower(2, 2), BarChange::Clef(Clef::TREBLE));
    assert_eq!(drawn(&session, 0), (1, 5));
    assert_eq!(stated(&session, 1), []);
    undone(&mut session, 2, &before);
}
