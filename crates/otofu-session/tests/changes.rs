//! Changes of what stands on selected bars: what each writes on the staves it
//! reaches and takes back.

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, BarStyle, Barline, Beats, Chord, Clef, ClefShape, Duration, EndingStop, Event,
    Grace, GroupSymbol, Id, Instrument, InstrumentSwitch, Key, Measure, NameLanguage, Note,
    NotePlacement, NoteValue, Part, PartGroup, Pitch, Rest, Score, Spanner, SpannerKind, Staff,
    Step, TimeSignature, Transpose, Voice,
};
use otofu_playback::{perform, played_order};
use otofu_session::parts::rules;
use otofu_session::{
    BarAt, BarChange, BarEdit, BarMarks, BarRange, BarRefusal, PartEdit, Session, StaffBracket,
    View, read_ending_numbers,
};
use std::collections::HashSet;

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
    open(piece(staves), font)
}

/// The score of [`opened`], for a fixture that has more to write on it.
fn piece(staves: [Vec<Measure>; 2]) -> Score {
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
    score
}

fn open(score: Score, font: SmuflFont) -> Session {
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
        next_ending: false,
        next_number: 2,
        ending: None,
        times: None,
        clef: Some(Clef::TREBLE),
        takes_clef: true,
        key: Some(Key::C_MAJOR),
        time: TimeSignature::new(4, 4),
        takes_pickup: false,
        pickup: None,
        system_break: false,
        page_break: false,
        takes_break: true,
        clears_breaks: false,
        takes_previous: false,
        takes_next: false,
        one_system: false,
        instrument: None,
        takes_instrument: true,
        style: None,
        staff_bracket: None,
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
        next_ending: false,
        next_number: 2,
        ending: None,
        times: Some(2),
        clef: Some(Clef::TREBLE),
        takes_clef: true,
        key: Some(Key::C_MAJOR),
        time: TimeSignature::new(4, 4),
        takes_pickup: false,
        pickup: None,
        system_break: false,
        page_break: false,
        takes_break: true,
        clears_breaks: false,
        takes_previous: false,
        takes_next: false,
        one_system: false,
        instrument: None,
        takes_instrument: true,
        style: None,
        staff_bracket: None,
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
fn ending_takes_the_place_of_a_count() {
    let mut session = opened([numbered(6), numbered(6)], font_or_skip!());
    change(&mut session, 0, 3, BarChange::Repeat);
    change(&mut session, 0, 3, BarChange::Times(3));

    change(&mut session, 2, 3, BarChange::FirstEnding);
    for part in 0..2 {
        assert_eq!(signs(&session, part), (vec![], vec![3], vec![]));
    }
    assert_eq!(session.bar_marks(&range(2, 3)).expect("drawn").times, None);
    let edit = change(&mut session, 2, 3, BarChange::Times(3));
    assert_eq!(edit.commands, []);

    // A repeat after the endings takes a count again.
    change(&mut session, 4, 5, BarChange::Repeat);
    let marks = session.bar_marks(&range(4, 5)).expect("drawn");
    assert_eq!(marks.times, Some(2));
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
    change(&mut session, 4, 4, BarChange::NextEnding);
    written(&session);
    let first = session.bar_marks(&range(3, 3)).expect("drawn");
    assert!(first.first_ending && !first.next_ending);
    let second = session.bar_marks(&range(4, 4)).expect("drawn");
    assert!(second.next_ending && !second.first_ending);
    let both = session.bar_marks(&range(3, 4)).expect("drawn");
    assert!(!both.first_ending && !both.next_ending);
    undone(&mut session, 2, &before);

    // The repeat first, over the bars up to the first ending.
    change(&mut session, 0, 3, BarChange::Repeat);
    change(&mut session, 3, 3, BarChange::FirstEnding);
    change(&mut session, 4, 4, BarChange::NextEnding);
    written(&session);
    undone(&mut session, 3, &before);

    // The repeat first, over both endings: its sign gives way to the second.
    change(&mut session, 0, 4, BarChange::Repeat);
    change(&mut session, 3, 3, BarChange::FirstEnding);
    change(&mut session, 4, 4, BarChange::NextEnding);
    written(&session);
    undone(&mut session, 3, &before);
}

#[test]
fn a_third_ending_makes_the_second_repeat() {
    let mut session = opened([finished(6), finished(6)], font_or_skip!());
    let next = |session: &Session, bar| {
        let marks = session.bar_marks(&range(bar, bar)).expect("drawn");
        (marks.next_ending, marks.next_number)
    };
    let hooked = |bar, number| (bar, Some(vec![number]), Some(EndingStop::Hooked));

    change(&mut session, 2, 2, BarChange::FirstEnding);
    assert_eq!(next(&session, 3), (false, 2));
    change(&mut session, 3, 3, BarChange::NextEnding);
    let two = json(&session);
    assert_eq!(next(&session, 3), (true, 2));
    assert_eq!(next(&session, 4), (false, 3));
    // A bar away from the endings, where one would be refused.
    assert_eq!(next(&session, 5), (false, 2));

    change(&mut session, 4, 4, BarChange::NextEnding);
    let three = json(&session);
    for part in 0..2 {
        assert_eq!(
            brackets(&session, part),
            [hooked(2, 1), hooked(3, 2), bracket(4, 3)]
        );
        assert_eq!(signs(&session, part), (vec![], vec![2, 3], vec![]));
    }
    assert_eq!(next(&session, 4), (true, 3));
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 0, 1, 3, 0, 1, 4, 5]
    );
    undone(&mut session, 1, &two);

    // Off again, or under a repeat of its own, it leaves the second as the last.
    session.redo().expect("there is a step to redo");
    change(&mut session, 4, 4, BarChange::NextEnding);
    assert_eq!(json(&session), two);
    undone(&mut session, 1, &three);
    change(&mut session, 4, 4, BarChange::Repeat);
    for part in 0..2 {
        assert_eq!(brackets(&session, part), [bracket(2, 1), bracket(3, 2)]);
        assert_eq!(signs(&session, part), (vec![4], vec![2, 4], vec![]));
    }
    undone(&mut session, 1, &three);

    // A barline in place of the second's repeat does too.
    change(&mut session, 3, 3, BarChange::Barline(Barline::Double));
    for part in 0..2 {
        assert_eq!(brackets(&session, part), [bracket(2, 1), bracket(3, 2)]);
        assert_eq!(bars(&session, part)[3].right_barline, Barline::Double);
    }
    undone(&mut session, 1, &three);

    // Without the second the third goes, and so does the sign between them.
    change(&mut session, 3, 3, BarChange::NextEnding);
    for part in 0..2 {
        assert_eq!(brackets(&session, part), [bracket(2, 1)]);
        assert_eq!(signs(&session, part), (vec![], vec![2], vec![]));
    }
    undone(&mut session, 1, &three);
}

/// Six bars with endings on the third bar and the ones after it, numbered
/// from 1, the last without a repeat.
fn with_endings(count: usize, font: SmuflFont) -> Session {
    let mut session = opened([finished(6), finished(6)], font);
    change(&mut session, 2, 2, BarChange::FirstEnding);
    for bar in 3..2 + count {
        change(&mut session, bar, bar, BarChange::NextEnding);
    }
    session
}

/// Gives the ending over `bar` `numbers`, as a front end does.
fn number(session: &mut Session, bar: usize, numbers: &[u8]) {
    let edit = session
        .number_ending(&range(bar, bar), numbers)
        .expect("the numbers can be given");
    assert_eq!(edit.select, Some(range(bar, bar)));
    if !edit.commands.is_empty() {
        session.apply(edit.commands).expect("the batch applies");
    }
}

/// The numbers over the bars from the third on, and the bars that close a
/// repeat, which every part has alike.
fn numbered_as(session: &Session) -> (Vec<Vec<u8>>, Vec<usize>) {
    let (starts, ends, times) = signs(session, 0);
    assert_eq!((starts, times), (vec![], vec![]));
    assert_eq!(brackets(session, 0), brackets(session, 1));
    assert_eq!(signs(session, 0), signs(session, 1));
    let mut numbers = Vec::new();
    for (at, held, stop) in brackets(session, 0) {
        assert_eq!(at, 2 + numbers.len());
        // A bracket is hooked where its repeat sends the music back.
        let hooked = ends.contains(&at);
        let wanted = match hooked {
            true => EndingStop::Hooked,
            false => EndingStop::Open,
        };
        assert_eq!(stop, Some(wanted), "bar {at}");
        numbers.push(held.expect("an ending starts on each"));
    }
    (numbers, ends)
}

#[test]
fn ending_numbers_move_the_later_ones() {
    let mut session = with_endings(3, font_or_skip!());
    let first = json(&session);
    let first_order = [0, 1, 2, 0, 1, 3, 0, 1, 4, 5];
    assert_eq!(played_order(session.score()), first_order);

    number(&mut session, 2, &[1, 2]);
    let moved = json(&session);
    assert_eq!(
        numbered_as(&session),
        (vec![vec![1, 2], vec![3], vec![4]], vec![2, 3])
    );
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 0, 1, 2, 0, 1, 3, 0, 1, 4, 5]
    );
    // The next number follows the highest of the group.
    let marks = session.bar_marks(&range(5, 5)).expect("drawn");
    assert_eq!((marks.next_number, marks.ending), (5, None));
    let marks = session.bar_marks(&range(2, 2)).expect("drawn");
    assert_eq!((marks.first_ending, marks.ending), (true, Some(vec![1, 2])));
    let marks = session.bar_marks(&range(3, 3)).expect("drawn");
    assert_eq!((marks.next_ending, marks.next_number), (true, 3));

    number(&mut session, 2, &[1]);
    assert_eq!(
        numbered_as(&session),
        (vec![vec![1], vec![2], vec![3]], vec![2, 3])
    );
    assert_eq!(json(&session), first);
    assert_eq!(played_order(session.score()), first_order);
    undone(&mut session, 1, &moved);
    undone(&mut session, 1, &first);

    // Where no number is then double or missing, the later ones stay.
    let mut session = with_endings(2, font_or_skip!());
    number(&mut session, 2, &[1, 3]);
    assert_eq!(
        numbered_as(&session),
        (vec![vec![1, 3], vec![2]], vec![2, 3])
    );
    // And the one that then lacks a number after it goes on from the highest,
    // not from the ending before.
    let marks = session.bar_marks(&range(4, 4)).expect("drawn");
    assert_eq!(marks.next_number, 4);
    change(&mut session, 4, 4, BarChange::NextEnding);
    assert_eq!(
        brackets(&session, 0)[2],
        (4, Some(vec![4]), Some(EndingStop::Open))
    );
}

#[test]
fn ending_numbers_play_in_order() {
    let mut session = with_endings(2, font_or_skip!());
    let before = json(&session);
    number(&mut session, 2, &[1, 2]);
    assert_eq!(numbered_as(&session), (vec![vec![1, 2], vec![3]], vec![2]));
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 0, 1, 2, 0, 1, 3, 4, 5]
    );
    undone(&mut session, 1, &before);

    number(&mut session, 3, &[2, 3]);
    assert_eq!(
        numbered_as(&session),
        (vec![vec![1], vec![2, 3]], vec![2, 3])
    );
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 0, 1, 3, 0, 1, 3, 4, 5]
    );
    undone(&mut session, 1, &before);

    number(&mut session, 2, &[1, 3]);
    let passing = json(&session);
    number(&mut session, 3, &[2, 4]);
    assert_eq!(
        numbered_as(&session),
        (vec![vec![1, 3], vec![2, 4]], vec![2, 3])
    );
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 0, 1, 3, 0, 1, 2, 0, 1, 3, 4, 5]
    );
    undone(&mut session, 1, &passing);
    undone(&mut session, 1, &before);
}

#[test]
fn ending_numbers_are_refused_where_they_clash() {
    let session = with_endings(2, font_or_skip!());
    let before = json(&session);
    let refused = |session: &Session, bar, numbers: &[u8]| {
        assert_eq!(
            session.number_ending(&range(bar, bar), numbers),
            Err(BarRefusal::EndingNumbers),
            "{numbers:?} on bar {bar}"
        );
    };
    // A number the first ending has.
    refused(&session, 3, &[1]);
    refused(&session, 3, &[1, 3]);
    // The first of a group is played first.
    refused(&session, 2, &[2]);
    refused(&session, 2, &[]);
    // Numbers that cannot be read from text either.
    refused(&session, 2, &[0, 1]);
    refused(&session, 2, &[1, 100]);
    // No number is left for the second.
    let all: Vec<u8> = (1..=99).collect();
    refused(&session, 2, &all);

    // The numbers it has, a bar under no ending and bars under two.
    for bars in [(2, 2), (4, 4), (2, 3)] {
        let edit = session
            .number_ending(&range(bars.0, bars.1), &[1])
            .expect("nothing to refuse");
        assert_eq!(edit.commands, [], "{bars:?}");
    }
    assert_eq!(session.bar_marks(&range(2, 3)).expect("drawn").ending, None);
    assert_eq!(json(&session), before);

    // One ending over several bars, some of them selected.
    let mut session = opened([finished(6), finished(6)], font_or_skip!());
    change(&mut session, 2, 3, BarChange::FirstEnding);
    let marks = session.bar_marks(&range(3, 3)).expect("drawn");
    assert_eq!(marks.ending, Some(vec![1]));
    assert_eq!(session.bar_marks(&range(3, 4)).expect("drawn").ending, None);
    number(&mut session, 3, &[1, 2]);
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 3, 0, 1, 2, 3, 4, 5]
    );
}

#[test]
fn ending_numbers_are_read_from_text() {
    for (text, numbers) in [
        ("1", vec![1]),
        ("1, 2", vec![1, 2]),
        ("1,2.", vec![1, 2]),
        ("1-3", vec![1, 2, 3]),
        ("1.2.", vec![1, 2]),
        ("1 - 3, 5", vec![1, 2, 3, 5]),
        ("1.-3.", vec![1, 2, 3]),
        ("1–2", vec![1, 2]),
        ("1〜2", vec![1, 2]),
        ("１、２", vec![1, 2]),
        ("１，２．３。", vec![1, 2, 3]),
        ("１ー３", vec![1, 2, 3]),
        ("１－２", vec![1, 2]),
        ("１～２", vec![1, 2]),
        ("１−２", vec![1, 2]),
        ("\u{3000}1\u{3000}2 ", vec![1, 2]),
        ("3 1 2 1", vec![1, 2, 3]),
        ("2-2", vec![2]),
        ("98-99", vec![98, 99]),
        ("007", vec![7]),
    ] {
        assert_eq!(read_ending_numbers(text), Some(numbers), "{text:?}");
    }
    for text in [
        "",
        " ",
        ",",
        ".",
        "0",
        "100",
        "99999999999",
        "1a",
        "last",
        "1st",
        "-1",
        "1-",
        "1--3",
        "1-2-3",
        "3-1",
        "1,-3",
        "1-,3",
        "1/2",
        "1:2",
        "1;2",
        "0-2",
    ] {
        assert_eq!(read_ending_numbers(text), None, "{text:?}");
    }
}

#[test]
fn ending_numbers_taken_off_leave_no_sign() {
    // A later ending that closed the repeat, with nothing after it.
    let mut session = with_endings(2, font_or_skip!());
    let before = json(&session);
    change(&mut session, 3, 3, BarChange::NextEnding);
    let first_alone = json(&session);
    undone(&mut session, 1, &before);
    number(&mut session, 3, &[2, 3]);
    let numbered = json(&session);
    change(&mut session, 3, 3, BarChange::NextEnding);
    assert_eq!(json(&session), first_alone);
    undone(&mut session, 1, &numbered);

    // The one before is the last again, and closes the repeat only if its own
    // numbers ask for it.
    let mut session = with_endings(3, font_or_skip!());
    number(&mut session, 3, &[2, 3]);
    let three = json(&session);
    assert_eq!(
        numbered_as(&session),
        (vec![vec![1], vec![2, 3], vec![4]], vec![2, 3])
    );
    change(&mut session, 4, 4, BarChange::NextEnding);
    assert_eq!(
        brackets(&session, 0),
        [
            (2, Some(vec![1]), Some(EndingStop::Hooked)),
            (3, Some(vec![2, 3]), Some(EndingStop::Hooked)),
        ]
    );
    assert_eq!(signs(&session, 0), (vec![], vec![2, 3], vec![]));
    undone(&mut session, 1, &three);

    // With one number it is the last again, and needs none.
    number(&mut session, 3, &[2]);
    let plain = json(&session);
    change(&mut session, 4, 4, BarChange::NextEnding);
    assert_eq!(numbered_as(&session), (vec![vec![1], vec![2]], vec![2]));
    undone(&mut session, 1, &plain);

    // Numbers out of order: a further ending gives the highest a pass after it,
    // and taking it off takes that sign back.
    let mut session = with_endings(3, font_or_skip!());
    number(&mut session, 3, &[3]);
    let out_of_order = json(&session);
    assert_eq!(
        numbered_as(&session),
        (vec![vec![1], vec![3], vec![2]], vec![2, 4])
    );
    change(&mut session, 5, 5, BarChange::NextEnding);
    assert_eq!(
        numbered_as(&session),
        (vec![vec![1], vec![3], vec![2], vec![4]], vec![2, 3, 4])
    );
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 0, 1, 4, 0, 1, 3, 0, 1, 5]
    );
    change(&mut session, 5, 5, BarChange::NextEnding);
    assert_eq!(json(&session), out_of_order);

    // A barline in place of the first's repeat takes the group off.
    change(&mut session, 2, 2, BarChange::Barline(Barline::Double));
    for part in 0..2 {
        assert_eq!(brackets(&session, part), []);
    }
}

#[test]
fn ending_numbers_keep_what_a_file_has_beside_them() {
    // A gap, a count of times, a last ending that is hooked, and one with words
    // for numbers whose repeat is its own.
    let file = || {
        let mut measures = finished(7);
        let ending = |measure: &mut Measure, numbers: &[u8], stop| {
            measure.ending_start = Some(numbers.to_vec());
            measure.ending_stop = Some(stop);
        };
        ending(&mut measures[2], &[1], EndingStop::Hooked);
        measures[2].right_barline = Barline::RepeatEnd;
        measures[2].repeat_times = Some(5);
        ending(&mut measures[3], &[], EndingStop::Hooked);
        measures[3].right_barline = Barline::RepeatEnd;
        ending(&mut measures[4], &[3], EndingStop::Hooked);
        measures
    };
    let mut session = opened([file(), file()], font_or_skip!());
    let before = json(&session);
    number(&mut session, 2, &[1, 2]);
    for part in 0..2 {
        assert_eq!(
            brackets(&session, part),
            [
                (2, Some(vec![1, 2]), Some(EndingStop::Hooked)),
                (3, Some(vec![]), Some(EndingStop::Hooked)),
                (4, Some(vec![3]), Some(EndingStop::Hooked)),
            ]
        );
        // The count goes, since the numbers count.
        assert_eq!(signs(&session, part), (vec![], vec![2, 3], vec![]));
    }
    undone(&mut session, 1, &before);

    // A first ending that nothing closes, before a section of its own: the
    // sign there is that section's.
    let unclosed = || {
        let mut measures = finished(7);
        measures[1].ending_start = Some(vec![1]);
        measures[3].left_barline = Some(Barline::RepeatStart);
        measures[4].right_barline = Barline::RepeatEnd;
        measures
    };
    let mut session = opened([unclosed(), unclosed()], font_or_skip!());
    number(&mut session, 1, &[1, 2]);
    assert_eq!(signs(&session, 0), (vec![3], vec![4], vec![]));
    assert_eq!(
        brackets(&session, 0),
        [(1, Some(vec![1, 2]), None::<EndingStop>)]
    );

    // An ending of the group that a file leaves without a sign gets one, as
    // its numbers ask, and so does the last bar for one nothing closes.
    let unsigned = || {
        let mut measures = finished(6);
        for at in [1, 2] {
            measures[at].ending_start = Some(vec![at as u8]);
            measures[at].ending_stop = Some(EndingStop::Open);
        }
        measures[4].ending_start = Some(vec![1]);
        measures
    };
    let mut session = opened([unsigned(), unsigned()], font_or_skip!());
    number(&mut session, 2, &[3]);
    assert_eq!(signs(&session, 0), (vec![], vec![1], vec![]));
    assert_eq!(bars(&session, 0)[5].right_barline, Barline::Final);
    number(&mut session, 4, &[1, 2]);
    assert_eq!(signs(&session, 0), (vec![], vec![1, 5], vec![]));

    // A repeat sign inside a bracket stays where the ending does not repeat.
    let inside = || {
        let mut measures = finished(7);
        measures[2].ending_start = Some(vec![1]);
        measures[2].ending_stop = Some(EndingStop::Hooked);
        measures[2].right_barline = Barline::RepeatEnd;
        measures[3].ending_start = Some(vec![2]);
        measures[4].right_barline = Barline::RepeatEnd;
        measures[5].ending_stop = Some(EndingStop::Open);
        measures
    };
    let mut session = opened([inside(), inside()], font_or_skip!());
    let before = json(&session);
    number(&mut session, 5, &[3]);
    assert_eq!(signs(&session, 0), (vec![], vec![2, 4], vec![]));
    assert_eq!(
        brackets(&session, 0),
        [
            (2, Some(vec![1]), Some(EndingStop::Hooked)),
            (3, Some(vec![3]), None),
            (5, None, Some(EndingStop::Open)),
        ]
    );
    undone(&mut session, 1, &before);
}

#[test]
fn ending_numbers_give_every_staff_the_bracket() {
    // A file with its endings written on the first part alone.
    let marked = || {
        let mut measures = finished(6);
        measures[2].ending_start = Some(vec![1]);
        measures[2].ending_stop = Some(EndingStop::Hooked);
        measures[2].right_barline = Barline::RepeatEnd;
        measures[3].ending_start = Some(vec![2]);
        measures[4].ending_stop = Some(EndingStop::Open);
        measures
    };
    let mut bare = finished(6);
    bare[2].right_barline = Barline::RepeatEnd;
    let mut session = opened([marked(), bare], font_or_skip!());
    let before = json(&session);
    let second = session.score().parts[1].id;
    session.set_view(View::Part(second)).expect("a part");
    let lower = lower(2, 2);
    assert_eq!(
        session.bar_marks(&lower).expect("drawn").ending,
        Some(vec![1])
    );

    let edit = session.number_ending(&lower, &[1, 2]).expect("numbered");
    session.apply(edit.commands).expect("the batch applies");
    let whole = [
        (2, Some(vec![1, 2]), Some(EndingStop::Hooked)),
        (3, Some(vec![3]), None),
        (4, None, Some(EndingStop::Open)),
    ];
    for part in 0..2 {
        assert_eq!(brackets(&session, part), whole, "part {part}");
    }
    assert_eq!(
        played_order(session.score()),
        [0, 1, 2, 0, 1, 2, 0, 1, 3, 4, 5]
    );
    undone(&mut session, 1, &before);
}

#[test]
fn ending_again_takes_it_off() {
    let mut session = opened([finished(6), finished(6)], font_or_skip!());
    let before = json(&session);

    change(&mut session, 3, 3, BarChange::FirstEnding);
    let first = json(&session);
    change(&mut session, 4, 4, BarChange::NextEnding);
    let both = json(&session);

    // The second goes alone, and the first stays.
    change(&mut session, 4, 4, BarChange::NextEnding);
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
            session.change_bars(&range(bar, bar), BarChange::NextEnding),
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
    change(&mut session, 2, 3, BarChange::NextEnding);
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
    change(&mut session, 4, 4, BarChange::NextEnding);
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
    change(&mut session, 4, 4, BarChange::NextEnding);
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
    change(&mut session, 4, 4, BarChange::NextEnding);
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
    change(&mut session, 4, 4, BarChange::NextEnding);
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

/// The id of the event at `event` of a voice of the upper part's bar `bar`.
fn event_in(session: &Session, bar: usize, voice: usize, event: usize) -> Id {
    bars(session, 0)[bar].voices[voice].events[event].id()
}

/// The clef at every event of the upper part, bar by bar and voice by voice.
fn clefs_there(session: &Session) -> Vec<Option<Clef>> {
    bars(session, 0)
        .iter()
        .flat_map(|bar| &bar.voices)
        .flat_map(|voice| &voice.events)
        .map(|event| session.clef_there(event.id()))
        .collect()
}

fn change_at(session: &mut Session, id: Id, clef: Clef) {
    let commands = session.change_clef_at(id, clef).expect("changes something");
    session.apply(commands).expect("fits the score");
}

#[test]
fn note_clef_starts_at_the_note() {
    let written = || {
        let mut measures = trebled(5);
        measures[1] = halves(2, None);
        // Says what already runs on, which would end a clef written before it.
        measures[2].attributes.clef = Some(Clef::TREBLE);
        measures[3] = halves(4, Some(Clef::ALTO));
        measures
    };
    let resting = || {
        let mut measures: Vec<Measure> = (1..=5).map(Measure::new).collect();
        measures[0].multiple_rest = Some(5);
        measures
    };
    let mut session = opened([written(), resting()], font_or_skip!());
    let before = json(&session);
    let half = Beats::new(1, 2);
    let note = event_in(&session, 1, 0, 1);
    let (t, b, a) = (Some(Clef::TREBLE), Some(Clef::BASS), Some(Clef::ALTO));
    assert_eq!(clefs_there(&session), [t, t, t, t, t, a, a]);

    change_at(&mut session, note, Clef::BASS);
    assert_eq!(clefs_there(&session), [t, t, b, b, b, a, a]);
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE)]);
    assert_eq!(
        inside(&session, 0),
        [(1, half, Clef::BASS), (3, half, Clef::ALTO)]
    );
    // The declared rest ends where a clef is written.
    let declared: Vec<_> = bars(&session, 1)
        .iter()
        .map(|bar| bar.multiple_rest)
        .collect();
    assert_eq!(declared, [Some(1), Some(4), None, None, None]);
    assert_eq!(session.change_clef_at(note, Clef::BASS), None);
    undone(&mut session, 1, &before);

    // The next change says nothing once the new clef is its clef.
    change_at(&mut session, note, Clef::ALTO);
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE)]);
    assert_eq!(inside(&session, 0), [(1, half, Clef::ALTO)]);
    undone(&mut session, 1, &before);

    // The run ends at a change later in the same bar, or at a barline, and
    // rest heights are dropped only inside it.
    let rested = |count: usize| {
        let mut voice = Voice::new(1);
        for _ in 0..count {
            let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
            rest.position = Some((Step::D, 5));
            voice.events.push(Event::Rest(rest));
        }
        voice
    };
    let written = || {
        let mut measures = trebled(4);
        measures[1].voices = vec![rested(4)];
        *measures[1].voices[0].events[3].clef_change_mut() = Some(Clef::ALTO);
        measures[3].attributes.clef = Some(Clef::TREBLE);
        measures
    };
    let placed = |session: &Session| -> Vec<bool> {
        bars(session, 0)[1].voices[0]
            .events
            .iter()
            .map(|event| matches!(event, Event::Rest(rest) if rest.position.is_some()))
            .collect()
    };
    let mut session = opened([written(), trebled(4)], font_or_skip!());
    let before = json(&session);
    let rest = event_in(&session, 1, 0, 1);
    change_at(&mut session, rest, Clef::BASS);
    assert_eq!(placed(&session), [true, false, false, true]);
    assert_eq!(
        inside(&session, 0),
        [
            (1, Beats::new(1, 4), Clef::BASS),
            (1, Beats::new(3, 4), Clef::ALTO)
        ]
    );
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (3, Clef::TREBLE)]);
    undone(&mut session, 1, &before);

    let last = event_in(&session, 1, 0, 3);
    change_at(&mut session, last, Clef::BASS);
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (3, Clef::TREBLE)]);
    assert_eq!(inside(&session, 0), [(1, Beats::new(3, 4), Clef::BASS)]);
    assert_eq!(placed(&session), [true, true, true, false]);
    undone(&mut session, 1, &before);

    // Another voice's change at that moment goes.
    let written = || {
        let mut measures = trebled(3);
        measures[1] = halves(2, Some(Clef::ALTO));
        measures[1].voices.push(two_halves(2, Some(TENOR)));
        measures
    };
    let mut session = opened([written(), trebled(3)], font_or_skip!());
    let before = json(&session);
    let second = event_in(&session, 1, 1, 1);
    assert_eq!(session.clef_there(second), a);
    change_at(&mut session, second, Clef::BASS);
    assert_eq!(inside(&session, 0), [(1, half, Clef::BASS)]);
    let changed: Vec<_> = bars(&session, 0)[1]
        .voices
        .iter()
        .map(|voice| voice.events[1].clef_change())
        .collect();
    assert_eq!(changed, [None, b]);
    undone(&mut session, 1, &before);
}

#[test]
fn note_clef_at_the_barline_is_the_bars_own() {
    let written = || {
        let mut measures = trebled(5);
        // A source can put the bar's clef on its first notes instead.
        measures[2] = halves(3, Some(TENOR));
        measures[2].voices.push(two_halves(2, None));
        for voice in &mut measures[2].voices {
            *voice.events[0].clef_change_mut() = Some(Clef::ALTO);
        }
        measures[4].attributes.clef = Some(Clef::BASS);
        measures
    };
    let mut session = opened([written(), trebled(5)], font_or_skip!());
    let before = json(&session);
    let half = Beats::new(1, 2);

    // By the note rather than its chord.
    let Event::Chord(chord) = &bars(&session, 0)[2].voices[1].events[0] else {
        panic!("a chord")
    };
    let note = chord.notes[0].id;
    assert_eq!(session.clef_there(note), Some(Clef::ALTO));
    change_at(&mut session, note, Clef::BASS);
    assert_eq!(
        stated(&session, 0),
        [(0, Clef::TREBLE), (2, Clef::BASS), (4, Clef::BASS)]
    );
    // It ends at the change later in the bar.
    assert_eq!(inside(&session, 0), [(2, half, TENOR)]);
    undone(&mut session, 1, &before);

    // The first bar of the score, and a run that ends at the next barline's
    // statement, which says nothing where the new clef does.
    let first = event_in(&session, 0, 0, 0);
    change_at(&mut session, first, Clef::BASS);
    assert_eq!(stated(&session, 0), [(0, Clef::BASS), (4, Clef::BASS)]);
    assert_eq!(
        inside(&session, 0),
        [(2, Beats::default(), Clef::ALTO), (2, half, TENOR)]
    );
    undone(&mut session, 1, &before);
    let fourth = event_in(&session, 3, 0, 0);
    change_at(&mut session, fourth, Clef::BASS);
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE), (3, Clef::BASS)]);
    undone(&mut session, 1, &before);
    assert_eq!(stated(&session, 1), [(0, Clef::TREBLE)]);
}

#[test]
fn note_clef_as_before_goes() {
    let written = || {
        let mut measures = trebled(5);
        measures[1] = halves(2, None);
        measures[3] = halves(4, None);
        measures
    };
    let mut session = opened([written(), trebled(5)], font_or_skip!());
    let before = json(&session);
    let (inner, barline) = (event_in(&session, 1, 0, 1), event_in(&session, 3, 0, 0));

    for note in [inner, barline] {
        assert_eq!(session.change_clef_at(note, Clef::TREBLE), None);
        change_at(&mut session, note, Clef::BASS);
        change_at(&mut session, note, Clef::TREBLE);
        assert_eq!(json(&session), before);
    }
    undone(&mut session, 4, &before);

    // The change after then says nothing new, and goes too.
    let written = || {
        let mut measures = trebled(5);
        measures[1] = halves(2, Some(Clef::BASS));
        measures[3].attributes.clef = Some(Clef::TREBLE);
        measures
    };
    let mut session = opened([written(), trebled(5)], font_or_skip!());
    let before = json(&session);
    let note = event_in(&session, 1, 0, 1);
    change_at(&mut session, note, Clef::TREBLE);
    assert_eq!(stated(&session, 0), [(0, Clef::TREBLE)]);
    assert_eq!(inside(&session, 0), []);
    undone(&mut session, 1, &before);
}

#[test]
fn note_clef_needs_a_staff_of_its_own() {
    let mut score = piece([trebled(2), numbered(2)]);
    score.parts[1].staves[0].measures[0].attributes.clef = Some(Clef::PERCUSSION);
    // One part of two staves, so that a chord and a grace can be drawn on the
    // other one.
    let lower = score.parts.pop().expect("two parts").staves;
    score.parts[0].staves.extend(lower);
    let held = &mut score.parts[0].staves[0].measures;
    for bar in held.iter_mut() {
        let Event::Chord(chord) = &mut bar.voices[0].events[0] else {
            panic!("a chord")
        };
        chord
            .graces
            .push(Grace::single(Pitch::new(Step::D, 0, 4), NoteValue::Eighth));
    }
    let Event::Chord(chord) = &mut held[1].voices[0].events[0] else {
        panic!("a chord")
    };
    chord.staff_shift = 1;
    score.assign_ids();
    let mut session = open(score, font_or_skip!());
    let grace = |session: &Session, bar: usize| {
        let Event::Chord(chord) = &bars(session, 0)[bar].voices[0].events[0] else {
            panic!("a chord")
        };
        (chord.graces[0].id, chord.graces[0].notes[0].id)
    };
    let drum = session.score().parts[0].staves[1].measures[0].voices[0].events[0].id();
    let shifted = event_in(&session, 1, 0, 0);
    for id in [drum, shifted, grace(&session, 1).0] {
        assert_eq!(session.clef_there(id), None);
        assert_eq!(session.change_clef_at(id, Clef::BASS), None);
    }
    let first = event_in(&session, 0, 0, 0);
    assert_eq!(session.change_clef_at(first, Clef::PERCUSSION), None);

    // A grace stands where its chord does.
    let before = json(&session);
    let (group, note) = grace(&session, 0);
    for id in [group, note] {
        assert_eq!(session.clef_there(id), Some(Clef::TREBLE));
        change_at(&mut session, id, Clef::BASS);
        assert_eq!(session.clef_there(first), Some(Clef::BASS));
        undone(&mut session, 1, &before);
    }
}

const F_SHARP: (Step, i8) = (Step::F, 1);
const F: (Step, i8) = (Step::F, 0);
const G: (Step, i8) = (Step::G, 0);
const C: (Step, i8) = (Step::C, 0);

const SHARP: Option<Accidental> = Some(Accidental::Sharp);
const NATURAL: Option<Accidental> = Some(Accidental::Natural);

/// As a B flat clarinet transposes.
const B_FLAT: Transpose = Transpose {
    chromatic: -2,
    diatonic: -1,
    octave_change: 0,
};

fn pitch((step, alter): (Step, i8)) -> Pitch {
    Pitch::new(step, alter, 4)
}

/// A bar of quarter notes, one for each step and alteration.
fn quarters(number: u32, pitches: &[(Step, i8)]) -> Measure {
    let mut measure = Measure::new(number);
    let mut voice = Voice::new(1);
    voice.events.extend(pitches.iter().map(|&note| {
        Event::Chord(Chord::single(
            pitch(note),
            Duration::new(NoteValue::Quarter),
        ))
    }));
    measure.voices.push(voice);
    measure
}

/// The chord at `event` of the first voice of a bar.
fn chord_at(measure: &mut Measure, event: usize) -> &mut Chord {
    match &mut measure.voices[0].events[event] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

/// Ties the last note of the bar at `from` in the top part to the first of the
/// next.
fn tie(score: &mut Score, from: usize) {
    let measures = &score.parts[0].staves[0].measures;
    let note = |at: usize, last: bool| {
        let events = &measures[at].voices[0].events;
        let event = if last { events.last() } else { events.first() };
        match event {
            Some(Event::Chord(chord)) => chord.notes[0].id,
            _ => panic!("expected a chord"),
        }
    };
    let curve = Spanner::new(SpannerKind::Tie, note(from, true), note(from + 1, false));
    score.parts[0].spanners.push(curve);
    score.assign_ids();
}

/// Prints the signs that the keys, notes and ties of `score` call for, and no
/// others.
fn write_signs(score: &mut Score) {
    for part in &mut score.parts {
        let tied: HashSet<Id> = part
            .spanners
            .iter()
            .filter(|spanner| spanner.kind == SpannerKind::Tie)
            .map(|spanner| spanner.to)
            .collect();
        for staff in &mut part.staves {
            staff.write_accidentals(&tied);
        }
    }
}

/// Every note of the bars of `part`, graces first, voice by voice.
fn notes(session: &Session, part: usize) -> Vec<Vec<&Note>> {
    bars(session, part)
        .iter()
        .map(|bar| {
            bar.voices
                .iter()
                .flat_map(|voice| &voice.events)
                .filter_map(|event| match event {
                    Event::Chord(chord) => Some(chord),
                    Event::Rest(_) => None,
                })
                .flat_map(|chord| {
                    let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
                    graces.chain(&chord.notes)
                })
                .collect()
        })
        .collect()
}

/// The sign printed on each note of each bar of `part`.
fn printed(session: &Session, part: usize) -> Vec<Vec<Option<Accidental>>> {
    notes(session, part)
        .iter()
        .map(|bar| bar.iter().map(|note| note.accidental).collect())
        .collect()
}

/// The bars of `part` that state a key.
fn keys(session: &Session, part: usize) -> Vec<(usize, Key)> {
    bars(session, part)
        .iter()
        .enumerate()
        .filter_map(|(at, bar)| Some((at, bar.attributes.key.clone()?)))
        .collect()
}

/// The keys `stated` as fifths, by bar.
fn fifths(stated: &[(usize, i8)]) -> Vec<(usize, Key)> {
    stated
        .iter()
        .map(|&(at, fifths)| (at, Key::Fifths(fifths)))
        .collect()
}

/// Whether every printed sign is one the notes call for, with none missing.
fn signs_are_as_needed(session: &Session) -> bool {
    let mut written = session.score().clone();
    write_signs(&mut written);
    written == *session.score()
}

/// A flute and a B flat clarinet line with two voices, a grace, a tie over a
/// barline and notes spelled far from the key.
fn chromatic() -> Score {
    let mut top = vec![
        quarters(1, &[F_SHARP, F, (Step::B, -1), (Step::B, 0)]),
        quarters(2, &[C, F_SHARP, (Step::E, 0), F_SHARP]),
        quarters(3, &[G, F, G, F_SHARP]),
        quarters(4, &[F_SHARP, F_SHARP, F, (Step::G, 1)]),
        quarters(
            5,
            &[(Step::F, 2), (Step::D, -1), (Step::B, 1), (Step::C, -1)],
        ),
    ];
    let mut second = two_halves(2, None);
    for (event, note) in second.events.iter_mut().zip([(Step::E, -1), F_SHARP]) {
        if let Event::Chord(chord) = event {
            chord.notes[0].placement = NotePlacement::Pitched(pitch(note));
        }
    }
    top[1].voices.push(second);
    let grace = Grace::single(pitch((Step::C, 1)), NoteValue::Eighth);
    chord_at(&mut top[1], 0).graces.push(grace);

    let mut below = vec![
        quarters(1, &[(Step::C, 1), C, F_SHARP, F]),
        quarters(2, &[G, (Step::G, 1), (Step::B, -1), C]),
        quarters(3, &[(Step::C, 1), (Step::C, 1), F_SHARP, F]),
        quarters(4, &[C, F, (Step::E, -1), (Step::E, 0)]),
        quarters(5, &[(Step::C, 1), F_SHARP, G, C]),
    ];
    below[0].attributes.key = Some(Key::Fifths(2));

    let mut score = piece([top, below]);
    score.parts[1].transpose = Some(B_FLAT);
    tie(&mut score, 2);
    write_signs(&mut score);
    score
}

#[test]
fn key_keeps_the_sound() {
    let mut session = open(chromatic(), font_or_skip!());
    let before = json(&session);
    let heard = |session: &Session| perform(session.score(), &played_order(session.score()));
    let pitches = |session: &Session| -> Vec<Option<Pitch>> {
        (0..2)
            .flat_map(|part| notes(session, part))
            .flatten()
            .map(Note::pitch)
            .collect()
    };
    let (sound, spelled) = (heard(&session), pitches(&session));

    for key in -7..=7 {
        for (first, last) in [(0, 0), (1, 1), (2, 2), (1, 2), (3, 4)] {
            let case = format!("{key} over {first}..={last}");
            let edit = change(&mut session, first, last, BarChange::Key(key));
            let marks = session.bar_marks(&range(first, last)).expect("drawn");
            assert_eq!(marks.key, Some(Key::Fifths(key)), "{case}");
            assert_eq!(heard(&session), sound, "{case}");
            assert_eq!(pitches(&session), spelled, "{case}");
            assert!(signs_are_as_needed(&session), "{case}");
            if !edit.commands.is_empty() {
                assert_eq!(edit.commands.len(), 1, "{case}");
                undone(&mut session, 1, &before);
            }
        }
    }
}

#[test]
fn key_rewrites_signs_and_keeps_courtesy_ones() {
    let mut top = vec![
        quarters(1, &[F_SHARP, F, G, C]),
        quarters(2, &[F, G, G, G]),
        quarters(3, &[F_SHARP, F_SHARP, C, C]),
    ];
    top[0].attributes.key = Some(Key::C_MAJOR);
    let mut score = piece([top, numbered(3)]);
    write_signs(&mut score);
    // Reminders: on a note no key here alters, and on two that one does.
    let measures = &mut score.parts[0].staves[0].measures;
    for (bar, event, parentheses) in [(0, 2, false), (0, 3, true), (1, 0, true)] {
        let note = &mut chord_at(&mut measures[bar], event).notes[0];
        note.accidental = NATURAL;
        note.accidental_parentheses = parentheses;
    }
    let mut session = open(score, font_or_skip!());
    let before = json(&session);
    let bracketed = |session: &Session| -> Vec<(usize, usize)> {
        notes(session, 0)
            .iter()
            .enumerate()
            .flat_map(|(bar, held)| {
                held.iter()
                    .enumerate()
                    .filter(|(_, note)| note.accidental_parentheses)
                    .map(move |(at, _)| (bar, at))
            })
            .collect()
    };

    change(&mut session, 0, 0, BarChange::Key(1));
    assert_eq!(
        printed(&session, 0),
        [
            [None, NATURAL, NATURAL, NATURAL],
            [NATURAL, None, None, None],
            [None, None, None, None],
        ]
    );
    // A sign that is needed now is no reminder any more.
    assert_eq!(bracketed(&session), [(0, 3)]);
    undone(&mut session, 1, &before);

    // C is sharp in D major, so its natural has to be there.
    change(&mut session, 0, 0, BarChange::Key(2));
    assert_eq!(
        printed(&session, 0),
        [
            [None, NATURAL, NATURAL, NATURAL],
            [NATURAL, None, None, None],
            [None, None, NATURAL, None],
        ]
    );
    assert_eq!(bracketed(&session), []);
    undone(&mut session, 1, &before);

    // A note tied over a barline prints nothing, and what is struck after it
    // says what it is where the bar does not.
    let tied = || {
        let top = (1..=4)
            .map(|number| quarters(number, &[F_SHARP, F_SHARP, G, F_SHARP]))
            .collect();
        let mut score = piece([top, numbered(4)]);
        tie(&mut score, 0);
        tie(&mut score, 2);
        write_signs(&mut score);
        score
    };
    let mut session = open(tied(), font_or_skip!());
    let before = json(&session);
    let was = printed(&session, 0);
    assert_eq!(was[1], [None, SHARP, None, None]);
    assert_eq!(was[3], [None, SHARP, None, None]);
    change(&mut session, 1, 2, BarChange::Key(1));
    let now = printed(&session, 0);
    assert_eq!(now[1], [None; 4]);
    assert_eq!(now[2], [None; 4]);
    // The bars outside the range keep theirs, tied into or not.
    assert_eq!([&now[0], &now[3]], [&was[0], &was[3]]);
    assert!(signs_are_as_needed(&session));
    undone(&mut session, 1, &before);
}

#[test]
fn key_of_a_clarinet_sounds_the_same() {
    let scored = || {
        let mut flute = vec![quarters(1, &[F_SHARP, F, G, C])];
        flute.push(quarters(2, &[C, G, F, F_SHARP]));
        flute[0].attributes.key = Some(Key::C_MAJOR);
        let mut clarinet = flute.clone();
        clarinet[0].attributes.key = Some(Key::Fifths(2));
        let mut score = piece([flute, clarinet]);
        // A tenor saxophone written a ninth above where it sounds moves a key
        // as the clarinet does.
        let mut saxophone = score.parts[1].clone();
        saxophone.transpose = Some(Transpose {
            chromatic: -14,
            diatonic: -8,
            octave_change: 0,
        });
        saxophone.id = Id::UNASSIGNED;
        saxophone.staves[0].id = Id::UNASSIGNED;
        for measure in &mut saxophone.staves[0].measures {
            measure.id = Id::UNASSIGNED;
            for event in measure
                .voices
                .iter_mut()
                .flat_map(|voice| &mut voice.events)
            {
                if let Event::Chord(chord) = event {
                    chord.id = Id::UNASSIGNED;
                    chord.notes[0].id = Id::UNASSIGNED;
                }
            }
        }
        score.parts.push(saxophone);
        score.parts[1].transpose = Some(B_FLAT);
        score.assign_ids();
        write_signs(&mut score);
        score
    };
    let mut session = open(scored(), font_or_skip!());
    let before = json(&session);
    let heard = |session: &Session| perform(session.score(), &played_order(session.score()));
    let sound = heard(&session);
    let stated = |session: &Session| [0, 1, 2].map(|part| keys(session, part));
    let marked = |session: &Session, range| session.bar_marks(&range).expect("drawn").key;
    assert_eq!(marked(&session, range(0, 0)), Some(Key::C_MAJOR));
    assert_eq!(marked(&session, lower(0, 0)), Some(Key::Fifths(2)));

    // Chosen on the flute, then on the clarinet: each as that staff writes it.
    for (chosen_on, key, written) in [
        (range(0, 0), 1, [1, 3, 3]),
        (lower(0, 0), 3, [1, 3, 3]),
        // Seven flats stay seven flats on the parts that transpose alike.
        (lower(0, 0), -7, [3, -7, -7]),
    ] {
        change_on(&mut session, &chosen_on, BarChange::Key(key));
        assert_eq!(
            stated(&session),
            written.map(|key| fifths(&[(0, key)])),
            "{key}"
        );
        assert_eq!(marked(&session, chosen_on), Some(Key::Fifths(key)));
        assert_eq!(heard(&session), sound, "{key}");
        assert!(signs_are_as_needed(&session), "{key}");
        undone(&mut session, 1, &before);
    }
}

#[test]
fn key_skips_percussion() {
    let drums = || {
        let mut measures = numbered(3);
        measures[0].attributes.clef = Some(Clef::PERCUSSION);
        for measure in &mut measures {
            chord_at(measure, 0).notes[0].placement = NotePlacement::Unpitched {
                display: Some((Step::C, 5)),
                sound: Some(38),
            };
        }
        measures
    };
    let mut session = opened([drums(), trebled(3)], font_or_skip!());
    let before = json(&session);
    let top =
        |session: &Session| serde_json::to_string(&session.score().parts[0]).expect("writable");
    let untouched = top(&session);
    let marked = |session: &Session, range| session.bar_marks(&range).expect("drawn").key;
    // The drums alone selected, the key is read from the first staff that has
    // one.
    assert_eq!(marked(&session, range(1, 1)), Some(Key::C_MAJOR));

    for chosen_on in [range(1, 1), both(1, 1), lower(1, 1)] {
        change_on(&mut session, &chosen_on, BarChange::Key(-3));
        assert_eq!(keys(&session, 1), fifths(&[(1, -3)]));
        assert_eq!(top(&session), untouched);
        assert_eq!(marked(&session, range(1, 1)), Some(Key::Fifths(-3)));
        undone(&mut session, 1, &before);
    }

    let mut session = opened([drums(), drums()], font_or_skip!());
    assert_eq!(marked(&session, both(0, 2)), None);
    let edit = change_on(&mut session, &both(0, 2), BarChange::Key(2));
    assert_eq!(edit.commands, []);
}

#[test]
fn key_over_two_bars_comes_back_after() {
    let sharps = || {
        (1..=5)
            .map(|number| quarters(number, &[F_SHARP, C, G, G]))
            .collect::<Vec<_>>()
    };
    let mut resting: Vec<Measure> = (1..=5).map(Measure::new).collect();
    resting[0].multiple_rest = Some(5);
    let mut score = piece([sharps(), resting]);
    write_signs(&mut score);
    let mut session = open(score, font_or_skip!());
    let before = json(&session);

    let edit = change(&mut session, 1, 2, BarChange::Key(2));
    assert_eq!(edit.select, Some(range(1, 2)));
    for part in 0..2 {
        assert_eq!(keys(&session, part), fifths(&[(1, 2), (3, 0)]));
    }
    assert_eq!(
        printed(&session, 0),
        [
            [SHARP, None, None, None],
            [None, NATURAL, None, None],
            [None, NATURAL, None, None],
            [SHARP, None, None, None],
            [SHARP, None, None, None],
        ]
    );
    // The declared rest ends where a key is written.
    let declared: Vec<_> = bars(&session, 1)
        .iter()
        .map(|bar| bar.multiple_rest)
        .collect();
    assert_eq!(declared, [Some(1), Some(2), None, Some(2), None]);
    undone(&mut session, 1, &before);

    // A signature of its own accidentals before the range comes back after
    // it, and one stated after it stays. What is written or cleared is shown.
    let own = Key::Custom(vec![(Step::F, Accidental::Sharp)]);
    let other = Key::Custom(vec![(Step::C, Accidental::Sharp)]);
    let custom = |inside: Option<Key>, after: Option<Key>| {
        let mut measures = sharps();
        measures[0].attributes.key = Some(own.clone());
        measures[2].attributes.key = inside;
        measures[2].attributes.key_hidden = true;
        measures[3].attributes.key = after;
        measures[3].attributes.key_hidden = true;
        measures
    };
    let flat = Some(Key::Fifths(-1));
    for (inside, after, restated) in [
        (flat.clone(), None, Key::Fifths(-1)),
        (flat, Some(other.clone()), other.clone()),
        (None, None, own.clone()),
    ] {
        let written = || custom(inside.clone(), after.clone());
        let mut score = piece([written(), written()]);
        write_signs(&mut score);
        let mut session = open(score, font_or_skip!());
        let before = json(&session);
        change(&mut session, 1, 2, BarChange::Key(2));
        assert_eq!(
            keys(&session, 0),
            [(0, own.clone()), (1, Key::Fifths(2)), (3, restated)]
        );
        // The bar after keeps a key it stated as it was, hidden or not.
        let hidden: Vec<_> = bars(&session, 0)
            .iter()
            .map(|bar| bar.attributes.key_hidden)
            .collect();
        let kept = inside.is_none();
        assert_eq!(hidden, [false, false, kept, after.is_some(), false]);
        assert!(signs_are_as_needed(&session));
        undone(&mut session, 1, &before);
    }
}

#[test]
fn a_custom_key_is_written_as_each_instrument_reads_it() {
    let mut drums = numbered(3);
    drums[0].attributes.clef = Some(Clef::PERCUSSION);
    let mut score = piece([numbered(3), numbered(3)]);
    score.parts[1].transpose = Some(B_FLAT);
    score.parts.push(Part {
        source_id: "P3".into(),
        staves: vec![Staff::new(drums)],
        ..Part::default()
    });
    score.assign_ids();
    let mut session = open(score, font_or_skip!());
    let before = json(&session);

    let concert = Key::read("Bb F#").expect("typed signs");
    let edit = session
        .change_key(&range(1, 1), &concert)
        .expect("the bars take it");
    session.apply(edit.commands).expect("applies");

    let stated = |part| {
        let keys = keys(&session, part).into_iter();
        keys.filter(|(at, _)| *at > 0).collect::<Vec<_>>()
    };
    let written = Key::read("F# G#").expect("typed signs");
    // From one bar, up to the next change of key, which there is none of.
    assert_eq!(stated(0), [(1, concert)]);
    assert_eq!(stated(1), [(1, written)]);
    assert_eq!(stated(2), []);
    assert!(signs_are_as_needed(&session));
    undone(&mut session, 1, &before);
}

#[test]
fn a_custom_key_the_bars_have_changes_nothing() {
    let own = Key::Custom(vec![(Step::F, Accidental::Sharp)]);
    let mut measures = numbered(3);
    measures[0].attributes.key = Some(own.clone());
    let mut score = piece([measures, numbered(3)]);
    score.parts[1].staves[0].measures[0].attributes.key = Some(own.clone());
    let session = open(score, font_or_skip!());
    // Typed, these signs read as G major, which is not what stands there.
    for key in [Key::read("F#").expect("typed signs"), own] {
        let edit = session
            .change_key(&range(1, 1), &key)
            .expect("the bars take it");
        assert_eq!(edit.commands, [], "{key:?}");
    }
}

#[test]
fn key_as_before_takes_the_change_off() {
    let written = || {
        let mut measures: Vec<Measure> = (1..=6)
            .map(|number| quarters(number, &[F_SHARP, C, F, G]))
            .collect();
        measures[0].attributes.key = Some(Key::C_MAJOR);
        measures
    };
    let mut score = piece([written(), written()]);
    write_signs(&mut score);
    let mut session = open(score, font_or_skip!());
    let before = json(&session);
    let nothing = |session: &mut Session, first, last, key| {
        let edit = change(session, first, last, BarChange::Key(key));
        assert_eq!(edit.commands, [], "{key}");
        assert_eq!(edit.select, Some(range(first, last)));
    };
    nothing(&mut session, 2, 2, 0);
    nothing(&mut session, 1, 3, 0);
    // No key signature has that many.
    nothing(&mut session, 2, 2, 8);
    nothing(&mut session, 2, 2, -8);

    change(&mut session, 2, 2, BarChange::Key(2));
    nothing(&mut session, 2, 2, 2);
    change(&mut session, 2, 2, BarChange::Key(0));
    assert_eq!(json(&session), before);
    change(&mut session, 1, 2, BarChange::Key(-4));
    change(&mut session, 1, 2, BarChange::Key(0));
    assert_eq!(json(&session), before);
    undone(&mut session, 4, &before);

    // A key stated again is no change; the run goes on to the next other key,
    // on whichever staff that is.
    let restated = || {
        let mut measures = written();
        measures[2].attributes.key = Some(Key::C_MAJOR);
        measures
    };
    let changing = || {
        let mut measures = written();
        measures[4].attributes.key = Some(Key::Fifths(-1));
        measures
    };
    let mut score = piece([restated(), changing()]);
    write_signs(&mut score);
    let mut session = open(score, font_or_skip!());
    let before = json(&session);
    change(&mut session, 1, 1, BarChange::Key(2));
    assert_eq!(keys(&session, 0), fifths(&[(0, 0), (1, 2), (4, 0)]));
    assert_eq!(keys(&session, 1), fifths(&[(0, 0), (1, 2), (4, -1)]));
    assert!(signs_are_as_needed(&session));
    undone(&mut session, 1, &before);

    // The key of the next change joins up with it.
    change(&mut session, 3, 3, BarChange::Key(-1));
    assert_eq!(keys(&session, 1), fifths(&[(0, 0), (3, -1)]));
    undone(&mut session, 1, &before);

    // A signature of its own accidentals stated again is no change either.
    let own = Key::Custom(vec![(Step::F, Accidental::Sharp)]);
    let other = Key::Custom(vec![(Step::C, Accidental::Sharp)]);
    let custom = || {
        let mut measures = written();
        measures[0].attributes.key = Some(own.clone());
        measures[2].attributes.key = Some(own.clone());
        measures[4].attributes.key = Some(other.clone());
        measures
    };
    let mut score = piece([custom(), custom()]);
    write_signs(&mut score);
    let mut session = open(score, font_or_skip!());
    let before = json(&session);
    change(&mut session, 1, 1, BarChange::Key(2));
    assert_eq!(
        keys(&session, 0),
        [(0, own.clone()), (1, Key::Fifths(2)), (4, other)]
    );
    assert!(signs_are_as_needed(&session));
    undone(&mut session, 1, &before);

    // The first bar of the score states its key even where it is the usual
    // one.
    let mut session = opened([numbered(3), numbered(3)], font_or_skip!());
    let before = json(&session);
    change(&mut session, 0, 0, BarChange::Key(0));
    assert_eq!(keys(&session, 0), fifths(&[(0, 0)]));
    undone(&mut session, 1, &before);
}

#[test]
fn key_undoes_exactly() {
    let mut score = chromatic();
    let measures = &mut score.parts[0].staves[0].measures;
    measures[0].attributes.key_hidden = true;
    measures[2].attributes.key = Some(Key::Custom(vec![(Step::F, Accidental::Sharp)]));
    let note = &mut chord_at(&mut measures[4], 0).notes[0];
    note.accidental_parentheses = true;
    let mut session = open(score, font_or_skip!());
    let mut steps = vec![json(&session)];

    for (first, last, key) in [(0, 0, 3), (1, 3, -2), (4, 4, 6), (0, 4, 1)] {
        change(&mut session, first, last, BarChange::Key(key));
        steps.push(json(&session));
    }
    for expected in steps.iter().rev().skip(1) {
        session.undo().expect("there is a step to undo");
        assert_eq!(&json(&session), expected);
    }
    for expected in &steps[1..] {
        session.redo().expect("there is a step to redo");
        assert_eq!(&json(&session), expected);
    }
}

/// Eight bars of a flute that takes a B flat clarinet in the third and comes
/// back in the sixth, beside a part that stays. Each states the concert key of
/// C as its instrument writes it.
fn switched() -> Score {
    let played = || -> Vec<Measure> {
        (1..=8)
            .map(|number| quarters(number, &[F_SHARP, F, G, C]))
            .collect()
    };
    let mut score = piece([played(), played()]);
    let flute = &mut score.parts[0].staves[0].measures;
    flute[0].attributes.key = Some(Key::C_MAJOR);
    flute[2].attributes.switch = Some(InstrumentSwitch {
        transpose: Some(B_FLAT),
        ..InstrumentSwitch::default()
    });
    flute[2].attributes.key = Some(Key::Fifths(2));
    flute[5].attributes.switch = Some(InstrumentSwitch::default());
    flute[5].attributes.key = Some(Key::C_MAJOR);
    score.parts[1].staves[0].measures[0].attributes.key = Some(Key::C_MAJOR);
    write_signs(&mut score);
    score
}

/// Writes the key of `fifths` on the bar at `at` of the top staff of `part`.
fn state_key(score: &mut Score, part: usize, at: usize, fifths: i8) {
    score.parts[part].staves[0].measures[at].attributes.key = Some(Key::Fifths(fifths));
}

/// The bars of `part` that state a key, with its fifths.
fn stated_keys(session: &Session, part: usize) -> Vec<(usize, i8)> {
    bars(session, part)
        .iter()
        .enumerate()
        .filter_map(|(at, bar)| Some((at, bar.attributes.key.as_ref()?.fifths()?)))
        .collect()
}

/// The concert key of each bar of `part`, counted round the circle of fifths so
/// that enharmonic keys are one.
fn sounding_keys(session: &Session, part: usize) -> Vec<i8> {
    let mut written = Key::C_MAJOR;
    bars(session, part)
        .iter()
        .zip(session.score().parts[part].transposes())
        .map(|(bar, by)| {
            if let Some(key) = &bar.attributes.key {
                written = key.clone();
            }
            let concert = by.unwrap_or_default().concert_key(&written);
            concert.fifths().expect("no custom key here").rem_euclid(12)
        })
        .collect()
}

#[test]
fn key_over_a_switch_is_written_for_each_side() {
    let mut session = open(switched(), font_or_skip!());
    let before = json(&session);

    change(&mut session, 0, 6, BarChange::Key(2));

    assert_eq!(stated_keys(&session, 0), [(0, 2), (2, 4), (5, 2), (7, 0)]);
    assert_eq!(stated_keys(&session, 1), [(0, 2), (7, 0)]);
    for part in 0..2 {
        assert_eq!(sounding_keys(&session, part), [2, 2, 2, 2, 2, 2, 2, 0]);
    }
    undone(&mut session, 1, &before);

    // Chosen on the clarinet, whose other bars take it as it is: by way of the
    // concert key its six flats would come back as six sharps.
    change(&mut session, 3, 5, BarChange::Key(-6));

    assert_eq!(
        stated_keys(&session, 0),
        [(0, 0), (2, 2), (3, -6), (5, 4), (6, 0)]
    );
    assert_eq!(stated_keys(&session, 1), [(0, 0), (3, 4), (6, 0)]);
    for part in 0..2 {
        assert_eq!(sounding_keys(&session, part), [0, 0, 0, 4, 4, 4, 0, 0]);
    }
    undone(&mut session, 1, &before);
}

#[test]
fn key_over_a_switch_does_not_end_there() {
    let font = font_or_skip!();
    let mut session = open(switched(), font);

    change(&mut session, 1, 1, BarChange::Key(2));

    assert_eq!(stated_keys(&session, 0), [(0, 0), (1, 2), (2, 4), (5, 2)]);
    assert_eq!(stated_keys(&session, 1), [(0, 0), (1, 2)]);
    for part in 0..2 {
        assert_eq!(sounding_keys(&session, part), [0, 2, 2, 2, 2, 2, 2, 2]);
    }

    // The clarinet writing C where the flute did is another key, and ends it.
    let mut score = switched();
    state_key(&mut score, 0, 4, 0);
    state_key(&mut score, 0, 5, -2);
    let mut session = open(score, font_or_skip!());

    change(&mut session, 1, 1, BarChange::Key(2));

    assert_eq!(
        stated_keys(&session, 0),
        [(0, 0), (1, 2), (2, 4), (4, 0), (5, -2)]
    );
    assert_eq!(sounding_keys(&session, 0), [0, 2, 2, 2, 10, 10, 10, 10]);
}

#[test]
fn key_over_a_switch_as_before_takes_it_off() {
    // A concert F from the fourth bar, inside the clarinet's.
    let mut score = switched();
    state_key(&mut score, 0, 3, 1);
    state_key(&mut score, 0, 5, -1);
    state_key(&mut score, 1, 3, -1);
    let mut session = open(score, font_or_skip!());
    let before = json(&session);

    // C as the clarinet writes it.
    change(&mut session, 3, 3, BarChange::Key(2));

    assert_eq!(stated_keys(&session, 0), [(0, 0), (2, 2), (5, 0)]);
    assert_eq!(stated_keys(&session, 1), [(0, 0)]);
    for part in 0..2 {
        assert_eq!(sounding_keys(&session, part), [0; 8]);
    }
    undone(&mut session, 1, &before);
}

#[test]
fn key_over_a_switch_keeps_the_sound() {
    let mut session = open(switched(), font_or_skip!());
    let before = json(&session);
    let heard = |session: &Session| perform(session.score(), &played_order(session.score()));
    let sound = heard(&session);

    for key in -7..=7 {
        for (first, last) in [(0, 0), (1, 3), (2, 2), (3, 6), (5, 5)] {
            let case = format!("{key} over {first}..={last}");
            // What the chosen key sounds, on the instrument of the first bar.
            let by = session.score().parts[0].transpose_at(first);
            let concert = by.unwrap_or_default().concert_key(&Key::Fifths(key));
            let concert = concert.fifths().expect("fifths stay fifths").rem_euclid(12);
            let end = if first == last { 8 } else { last + 1 };
            let expected: Vec<i8> = (0..8)
                .map(|at| {
                    if (first..end).contains(&at) {
                        concert
                    } else {
                        0
                    }
                })
                .collect();

            let edit = change(&mut session, first, last, BarChange::Key(key));

            assert_eq!(heard(&session), sound, "{case}");
            for part in 0..2 {
                assert_eq!(sounding_keys(&session, part), expected, "{case}");
            }
            assert!(signs_are_as_needed(&session), "{case}");
            if !edit.commands.is_empty() {
                undone(&mut session, 1, &before);
            }
        }
    }
}

#[test]
fn a_slash_style_goes_on_the_selected_staff_and_comes_off_again() {
    let mut session = opened([numbered(2), numbered(2)], font_or_skip!());
    let styles = |session: &Session| [0, 1].map(|part| bars(session, part)[0].style);
    let slashes = BarChange::Slashes(BarStyle::Slashes);

    change(&mut session, 0, 0, slashes);
    assert_eq!(styles(&session), [Some(BarStyle::Slashes), None]);
    let marks = session.bar_marks(&range(0, 0)).expect("the bar is drawn");
    assert_eq!(marks.style, Some(BarStyle::Slashes));
    let set = json(&session);

    change(&mut session, 0, 0, slashes);
    assert_eq!(styles(&session), [None, None]);
    undone(&mut session, 1, &set);
}

/// A string quartet, bracketed as the rule does it: all four, and inside that
/// the violins.
fn quartet(font: SmuflFont) -> Session {
    let parts = [
        Instrument::Violin,
        Instrument::Violin,
        Instrument::Viola,
        Instrument::Cello,
    ];
    let mut score = Score {
        parts: parts
            .into_iter()
            .map(|instrument| Part {
                instrument: Some(instrument),
                staves: vec![Staff::new(numbered(1))],
                ..Part::default()
            })
            .collect(),
        ..Score::default()
    };
    score.groups = rules::brackets(&score);
    score.assign_ids();
    open(score, font)
}

/// The one bar of the parts `first..=last`.
fn over_parts(first: usize, last: usize) -> BarRange {
    let bar = |part| BarAt {
        part,
        staff: 0,
        measure: 0,
    };
    BarRange {
        from: bar(first),
        to: bar(last),
        stack: false,
    }
}

fn group(first: usize, end: usize, symbol: GroupSymbol, barline: bool) -> PartGroup {
    PartGroup {
        first,
        end,
        symbol,
        barline,
        ..PartGroup::default()
    }
}

#[test]
fn a_brace_added_by_hand_stays_until_undone() {
    let mut session = quartet(font_or_skip!());
    let before = json(&session);
    let mut wanted = session.score().groups.clone();
    wanted.push(group(2, 4, GroupSymbol::Brace, true));
    let brace = BarChange::StaffBracket(GroupSymbol::Brace);
    let edit = change_on(&mut session, &over_parts(2, 3), brace);
    assert_eq!(edit.select, Some(over_parts(2, 3)));
    assert_eq!(session.score().groups, wanted);
    session.undo().expect("one step undoes it");
    assert_eq!(json(&session), before);
}

#[test]
fn a_bracket_inside_a_larger_one_leaves_it() {
    let mut session = quartet(font_or_skip!());
    let mut wanted = session.score().groups.clone();
    wanted.push(group(2, 4, GroupSymbol::Bracket, true));
    let bracket = BarChange::StaffBracket(GroupSymbol::Bracket);
    change_on(&mut session, &over_parts(2, 3), bracket);
    assert_eq!(session.score().groups, wanted);
}

#[test]
fn a_bracket_that_crosses_another_takes_its_place() {
    let mut session = quartet(font_or_skip!());
    let four = session.score().groups[0].clone();
    let bracket = BarChange::StaffBracket(GroupSymbol::Bracket);
    change_on(&mut session, &over_parts(1, 2), bracket);
    assert_eq!(
        session.score().groups,
        [four, group(1, 3, GroupSymbol::Bracket, true)]
    );
}

#[test]
fn another_sign_keeps_name_and_barlines_and_the_same_one_takes_the_group_off() {
    let ruled = quartet(font_or_skip!());
    let mut score = ruled.score().clone();
    score.groups[1].name = Some("Violins".into());
    score.groups[1].barline = false;
    let mut wanted = score.groups.clone();
    let mut session = open(score, ruled.into_font());
    let brace = BarChange::StaffBracket(GroupSymbol::Brace);
    change_on(&mut session, &over_parts(0, 1), brace);
    wanted[1].symbol = GroupSymbol::Brace;
    assert_eq!(session.score().groups, wanted);
    change_on(&mut session, &over_parts(0, 1), brace);
    assert_eq!(session.score().groups, wanted[..1]);
}

#[test]
fn barlines_are_switched_off_but_not_offered_inside_a_group_that_has_them() {
    let mut session = quartet(font_or_skip!());
    let offered = |session: &Session, last| {
        let marks = session.bar_marks(&over_parts(0, last)).expect("drawn");
        marks.staff_bracket.expect("two parts or more")
    };
    let violins = StaffBracket {
        symbol: Some(GroupSymbol::Bracket),
        through: None,
        automatic: true,
    };
    assert_eq!(offered(&session, 1), violins);
    change_on(&mut session, &over_parts(0, 3), BarChange::BarlinesThrough);
    assert!(!session.score().groups[0].barline);
    assert_eq!(offered(&session, 3).through, Some(false));
    assert_eq!(offered(&session, 1).through, Some(true));
}

#[test]
fn reset_brackets_follow_the_rule_again() {
    let mut session = quartet(font_or_skip!());
    let brace = BarChange::StaffBracket(GroupSymbol::Brace);
    change_on(&mut session, &over_parts(2, 3), brace);
    change_on(&mut session, &over_parts(0, 3), BarChange::AutoBrackets);
    assert_eq!(session.score().groups, rules::brackets(session.score()));
    let add = PartEdit::Add {
        instrument: Instrument::Cello,
        below: None,
    };
    session
        .edit_parts(&add, NameLanguage::English)
        .expect("the part is added");
    assert_eq!(session.score().groups, rules::brackets(session.score()));
}
