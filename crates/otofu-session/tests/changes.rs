//! Changes of what stands on selected bars: what each writes on every staff and
//! takes back.

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Barline, Chord, Duration, EndingStop, Event, Measure, NoteValue, Part, Pitch, Score, Staff,
    Step, Voice,
};
use otofu_playback::played_order;
use otofu_session::{BarAt, BarChange, BarEdit, BarMarks, BarRange, BarRefusal, Session};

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
    let edit = session
        .change_bars(&range(first, last), change)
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
