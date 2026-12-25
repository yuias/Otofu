//! Commands on selected bars: what they apply and what they leave selected.

use otofu_document::Document;
use otofu_drawlist::Point;
use otofu_engrave::layout::{MarkKind, MarkRole};
use otofu_engrave::{EngraveOptions, SystemBreaks};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Barline, Chord, Clef, Duration, EndingStop, Event, Id, Key, Measure, Note,
    NoteValue, Part, Pitch, Score, SourceBreak, Spanner, SpannerKind, Staff, Step, TimeSignature,
    Voice,
};
use otofu_session::{BarAt, BarEdit, BarRange, BarRefusal, Session, View};
use std::collections::BTreeSet;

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

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

/// A bar holding one whole note in voice 1.
fn played(number: u32, step: Step) -> Measure {
    let mut measure = Measure::new(number);
    let mut voice = Voice::new(1);
    voice.events.push(Event::Chord(Chord::single(
        Pitch::new(step, 0, 4),
        Duration::new(NoteValue::Whole),
    )));
    measure.voices.push(voice);
    measure
}

/// `bars` as one staff each, every staff in a part of its own.
fn score_of(staves: Vec<Vec<Measure>>) -> Score {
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

/// `count` played bars numbered from 1.
fn numbered(count: u32) -> Vec<Measure> {
    (1..=count).map(|number| played(number, Step::C)).collect()
}

fn range(part: usize, first: usize, last: usize) -> BarRange {
    let bar = |measure| BarAt {
        part,
        staff: 0,
        measure,
    };
    BarRange {
        from: bar(first),
        to: bar(last),
        stack: false,
    }
}

fn numbers(score: &Score, part: usize) -> Vec<u32> {
    score.parts[part].staves[0]
        .measures
        .iter()
        .map(|bar| bar.number)
        .collect()
}

fn lengths(score: &Score) -> Vec<usize> {
    score
        .parts
        .iter()
        .map(|part| part.staves[0].measures.len())
        .collect()
}

/// Every id the score's measures and their events carry.
fn ids(score: &Score) -> Vec<Id> {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| {
            std::iter::once(measure.id).chain(
                measure
                    .voices
                    .iter()
                    .flat_map(|voice| &voice.events)
                    .flat_map(Event::ids),
            )
        })
        .collect()
}

fn applied(session: &mut Session, edit: &BarEdit) {
    session
        .apply(edit.commands.clone())
        .expect("the batch applies");
}

fn is_whole_bar_rest(measure: &Measure) -> bool {
    matches!(
        &measure.voices[..],
        [Voice { events, .. }] if matches!(
            &events[..],
            [Event::Rest(rest)] if rest.duration == Duration::Measure && rest.visible
        )
    )
}

#[test]
fn insert_after_adds_as_many_as_selected() {
    let font = font_or_skip!();
    let score = score_of(vec![numbered(6), numbered(6)]);
    let before = score.clone();
    let mut session = opened(score, font);

    let edit = session
        .insert_bars(&range(0, 1, 2), true)
        .expect("two bars are selected");
    applied(&mut session, &edit);

    let score = session.score();
    assert_eq!(lengths(score), [8, 8]);
    for part in 0..2 {
        let measures = &score.parts[part].staves[0].measures;
        assert!(measures[3..5].iter().all(is_whole_bar_rest), "part {part}");
        assert_eq!(numbers(score, part), (1..=8).collect::<Vec<_>>());
        // What was after the bars is what was there, moved along.
        assert!(
            measures[5..]
                .iter()
                .zip(&before.parts[part].staves[0].measures[3..])
                .all(|(now, then)| now.id == then.id)
        );
    }
    let all = ids(score);
    assert!(all.iter().all(|id| id.is_assigned()));
    assert_eq!(all.len(), all.iter().collect::<BTreeSet<_>>().len());

    let select = edit.select.expect("the new bars are selected");
    assert_eq!(select, range(0, 3, 4));
    let held = session.bars_held(&select).expect("the new bars are drawn");
    assert_eq!((held.first, held.last), (4, 5));
    assert_eq!(held.ids.len(), 2);

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn insert_before_the_first_bar_copies_its_attributes() {
    let font = font_or_skip!();
    let mut bars = numbered(3);
    bars[0].attributes.clef = Some(Clef::BASS);
    bars[0].attributes.key = Some(Key::C_MAJOR);
    bars[0].attributes.time = Some(TimeSignature::new(3, 4));
    bars[0].staff_size = Some(9000);
    let score = score_of(vec![bars]);
    let attributes = score.parts[0].staves[0].measures[0].attributes.clone();
    let before = score.clone();
    let mut session = opened(score, font);

    // The range runs backwards, which the selection keeps.
    let edit = session
        .insert_bars(&range(0, 1, 0), false)
        .expect("two bars are selected");
    applied(&mut session, &edit);

    let measures = &session.score().parts[0].staves[0].measures;
    assert_eq!(measures.len(), 5);
    assert!(measures[..2].iter().all(is_whole_bar_rest));
    assert_eq!(measures[0].attributes, attributes);
    assert_eq!(measures[1].attributes, Default::default());
    assert_eq!(measures[0].staff_size, Some(9000));
    assert_eq!(measures[2].staff_size, None, "the old bar starts no page");
    assert_eq!(measures[2].attributes, attributes);
    assert_eq!(numbers(session.score(), 0), [1, 2, 3, 4, 5]);
    assert_eq!(edit.select, Some(range(0, 1, 0)));

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn insert_at_the_end_moves_the_final_barline() {
    let font = font_or_skip!();
    let mut bars = numbered(3);
    bars[2].right_barline = Barline::Final;
    bars[2].closing_clef = Some(Clef::BASS);
    let score = score_of(vec![bars]);
    let before = score.clone();
    let mut session = opened(score, font);

    let two = session
        .insert_bars(&range(0, 1, 2), true)
        .expect("two bars are selected");
    applied(&mut session, &two);

    let measures = &session.score().parts[0].staves[0].measures;
    assert_eq!(measures.len(), 5);
    let barlines: Vec<_> = measures.iter().map(|bar| bar.right_barline).collect();
    assert_eq!(
        barlines,
        [
            Barline::Regular,
            Barline::Regular,
            Barline::Regular,
            Barline::Regular,
            Barline::Final
        ]
    );
    assert_eq!(
        measures[3].attributes.clef,
        Some(Clef::BASS),
        "the clef closing the staff is stated by the first bar after it"
    );
    assert_eq!(measures[4].attributes.clef, None);
    assert_eq!(numbers(session.score(), 0), [1, 2, 3, 4, 5]);

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn insert_uses_the_staffs_own_voice_number() {
    let font = font_or_skip!();
    let mut lower = numbered(3);
    for bar in &mut lower {
        bar.voices[0].number = 5;
        let mut second = bar.voices[0].clone();
        second.number = 6;
        bar.voices.push(second);
    }
    let mut empty = numbered(3);
    empty[1].voices.clear();
    let score = score_of(vec![lower, empty]);
    let mut session = opened(score, font);

    let edit = session
        .insert_bars(&range(0, 1, 1), true)
        .expect("a bar is selected");
    applied(&mut session, &edit);
    fn voice_of(session: &Session, part: usize, bar: usize) -> Vec<u8> {
        session.score().parts[part].staves[0].measures[bar]
            .voices
            .iter()
            .map(|voice| voice.number)
            .collect()
    }

    assert_eq!(voice_of(&session, 0, 2), [5]);
    assert_eq!(
        voice_of(&session, 1, 2),
        [1],
        "the bar before has no voice to follow"
    );

    let edit = session
        .insert_bars(&range(0, 0, 0), false)
        .expect("a bar is selected");
    applied(&mut session, &edit);
    assert_eq!(voice_of(&session, 0, 0), [5]);
    assert_eq!(voice_of(&session, 1, 0), [1]);
}

#[test]
fn insert_stops_renumbering_at_a_restart() {
    let font = font_or_skip!();
    let bars: Vec<_> = [1, 2, 3, 1, 2, 3]
        .into_iter()
        .map(|number| played(number, Step::C))
        .collect();
    let score = score_of(vec![bars]);
    let before = score.clone();
    let mut session = opened(score, font);

    let edit = session
        .insert_bars(&range(0, 0, 0), true)
        .expect("a bar is selected");
    applied(&mut session, &edit);
    assert_eq!(
        numbers(session.score(), 0),
        [1, 2, 3, 4, 1, 2, 3],
        "the run is numbered on and the next one keeps its numbers"
    );
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);

    // The bar after the new one is the restart itself.
    let edit = session
        .insert_bars(&range(0, 2, 2), true)
        .expect("a bar is selected");
    applied(&mut session, &edit);
    assert_eq!(numbers(session.score(), 0), [1, 2, 3, 4, 1, 2, 3]);
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);

    // Before the first bar, the run is numbered on up to the restart.
    let edit = session
        .insert_bars(&range(0, 0, 0), false)
        .expect("a bar is selected");
    applied(&mut session, &edit);
    assert_eq!(numbers(session.score(), 0), [1, 2, 3, 4, 1, 2, 3]);
}

#[test]
fn insert_cuts_a_tie_over_the_new_bars() {
    let font = font_or_skip!();
    let f_sharp = Pitch::new(Step::F, 1, 4);
    let a = Pitch::new(Step::A, 0, 4);
    let chord_of = |pitches: &[Pitch]| {
        let mut chord = Chord::single(pitches[0], Duration::new(NoteValue::Whole));
        chord
            .notes
            .extend(pitches[1..].iter().map(|&pitch| Note::new(pitch)));
        Event::Chord(chord)
    };
    let mut bars = numbered(4);
    for (bar, pitches) in [
        (1, vec![f_sharp, a]),
        (2, vec![f_sharp, a]),
        (3, vec![f_sharp]),
    ] {
        bars[bar].voices[0].events = vec![chord_of(&pitches)];
    }
    let mut score = score_of(vec![bars]);
    let notes: Vec<Vec<Id>> = (1..4)
        .map(|bar| {
            let Event::Chord(chord) = &score.parts[0].staves[0].measures[bar].voices[0].events[0]
            else {
                unreachable!("every bar holds a chord");
            };
            chord.notes.iter().map(|note| note.id).collect()
        })
        .collect();
    let tie = |from: Id, to: Id| Spanner::new(SpannerKind::Tie, from, to);
    // Two notes of one chord tied across the edge, and one of them on into
    // the bar after.
    score.parts[0].spanners = vec![
        tie(notes[0][0], notes[1][0]),
        tie(notes[0][1], notes[1][1]),
        tie(notes[1][0], notes[2][0]),
    ];
    score.assign_ids();
    let kept = score.parts[0].spanners[2];
    let before = score.clone();
    let mut session = opened(score, font);

    let edit = session
        .insert_bars(&range(0, 1, 1), true)
        .expect("a bar is selected");
    applied(&mut session, &edit);

    let score = session.score();
    assert_eq!(
        score.parts[0].spanners,
        [kept],
        "only the link inside stays"
    );
    let sign = |bar: usize, at: usize| {
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[bar].voices[0].events[0]
        else {
            unreachable!("a played bar holds a chord");
        };
        chord.notes[at].accidental
    };
    // The bar the tie led to is now the one after the new one.
    assert_eq!(sign(3, 0), Some(Accidental::Sharp));
    assert_eq!(sign(3, 1), None, "an A needs none in C major");
    assert_eq!(sign(4, 0), None, "the tie into it is still there");

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn insert_inside_a_declared_rest_lengthens_it() {
    let font = font_or_skip!();
    let mut resting: Vec<Measure> = (1..=6).map(Measure::new).collect();
    resting[0].multiple_rest = Some(4);
    let score = score_of(vec![numbered(6), resting]);
    let before = score.clone();
    let mut session = opened(score, font);
    let declared = |session: &Session| {
        session.score().parts[1].staves[0]
            .measures
            .iter()
            .find_map(|bar| bar.multiple_rest)
    };

    let edit = session
        .insert_bars(&range(0, 2, 2), false)
        .expect("a bar is selected");
    applied(&mut session, &edit);
    assert_eq!(declared(&session), Some(5));
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);

    // At either edge of the rest it keeps its length.
    for (selected, after) in [(0, false), (3, true)] {
        let edit = session
            .insert_bars(&range(0, selected, selected), after)
            .expect("a bar is selected");
        applied(&mut session, &edit);
        assert_eq!(declared(&session), Some(4), "bar {selected}, after {after}");
        session.undo().expect("one step undoes it");
    }
    assert_eq!(session.score(), &before);
}

#[test]
fn insert_in_a_part_view_reaches_every_part() {
    let font = font_or_skip!();
    let score = score_of(vec![numbered(5), numbered(5)]);
    let cello = score.parts[1].id;
    let before = score.clone();
    let mut session = opened(score, font);
    session.set_view(View::Part(cello)).expect("a part");

    let edit = session
        .insert_bars(&range(1, 1, 2), false)
        .expect("two bars are selected");
    applied(&mut session, &edit);

    let score = session.score();
    assert_eq!(lengths(score), [7, 7]);
    for part in 0..2 {
        assert!(
            score.parts[part].staves[0].measures[1..3]
                .iter()
                .all(is_whole_bar_rest)
        );
        assert_eq!(numbers(score, part), (1..=7).collect::<Vec<_>>());
    }
    let select = edit.select.expect("the new bars are selected");
    assert_eq!(select, range(1, 1, 2));
    assert!(
        session.bars_held(&select).is_some(),
        "drawn in the part view"
    );

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn insert_refuses_uneven_staves() {
    let font = font_or_skip!();
    let score = score_of(vec![numbered(6), numbered(5)]);
    let before = score.clone();
    let session = opened(score, font);

    assert_eq!(
        session.insert_bars(&range(0, 1, 2), true),
        Err(BarRefusal::Uneven)
    );
    assert_eq!(session.score(), &before);
}

/// A range the pages do not draw is refused rather than guessed at.
#[test]
fn insert_refuses_bars_that_are_gone() {
    let font = font_or_skip!();
    let session = opened(score_of(vec![numbered(3)]), font);
    assert_eq!(
        session.insert_bars(&range(0, 40, 41), true),
        Err(BarRefusal::Gone)
    );
}

/// The chord a played bar holds.
fn chord_in(score: &Score, part: usize, bar: usize) -> Id {
    let Event::Chord(chord) = &score.parts[part].staves[0].measures[bar].voices[0].events[0] else {
        unreachable!("a played bar holds a chord");
    };
    chord.id
}

/// The step of the note a played bar holds.
fn step_in(score: &Score, part: usize, bar: usize) -> Step {
    let Event::Chord(chord) = &score.parts[part].staves[0].measures[bar].voices[0].events[0] else {
        unreachable!("a played bar holds a chord");
    };
    chord.notes[0].pitch().expect("a pitched note").step
}

fn steps(score: &Score, part: usize) -> Vec<Step> {
    (0..score.parts[part].staves[0].measures.len())
        .map(|bar| step_in(score, part, bar))
        .collect()
}

/// Six bars, each on a note of its own.
fn lettered() -> Vec<Measure> {
    [Step::C, Step::D, Step::E, Step::F, Step::G, Step::A]
        .into_iter()
        .zip(1..)
        .map(|(step, number)| played(number, step))
        .collect()
}

#[test]
fn remove_takes_every_staff_in_one_undo() {
    let font = font_or_skip!();
    let score = score_of(vec![lettered(), lettered()]);
    let before = score.clone();
    let mut session = opened(score, font);

    let edit = session
        .remove_bars(&range(0, 2, 3))
        .expect("two bars are selected");
    assert_eq!(edit.select, None);
    applied(&mut session, &edit);

    let score = session.score();
    assert_eq!(lengths(score), [4, 4]);
    for part in 0..2 {
        assert_eq!(
            steps(score, part),
            [Step::C, Step::D, Step::G, Step::A],
            "part {part}"
        );
        assert_eq!(numbers(score, part), [1, 2, 3, 4], "part {part}");
        // What stays is the same bar, not a copy.
        let kept = [0, 1, 4, 5];
        assert!(
            score.parts[part].staves[0]
                .measures
                .iter()
                .zip(kept)
                .all(|(now, then)| now.id == before.parts[part].staves[0].measures[then].id)
        );
    }

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn remove_restates_clef_key_and_metre() {
    let font = font_or_skip!();
    let mut bars = lettered();
    bars[0].attributes.clef = Some(Clef::TREBLE);
    bars[0].attributes.key = Some(Key::Fifths(1));
    bars[0].attributes.time = Some(TimeSignature::new(3, 4));
    bars[1].attributes.clef = Some(Clef::BASS);
    bars[1].attributes.key = Some(Key::Fifths(-2));
    bars[2].attributes.time = Some(TimeSignature::new(2, 4));
    // A change inside the bar outlasts it, so the bar after reads in alto.
    let Event::Chord(change) = &mut bars[2].voices[0].events[0] else {
        unreachable!("a played bar holds a chord");
    };
    change.clef_change = Some(Clef::ALTO);
    // Bar 3 states nothing and bar 4 states its own key only.
    bars[4].attributes.key = Some(Key::Fifths(3));
    // A staff with nothing to restate, and one that already states its metre.
    let mut stated = lettered();
    stated[3].attributes.time = Some(TimeSignature::new(5, 4));
    let score = score_of(vec![bars, lettered(), stated]);
    let before = score.clone();
    let mut session = opened(score, font);

    let edit = session
        .remove_bars(&range(0, 1, 2))
        .expect("two bars are selected");
    applied(&mut session, &edit);

    let attributes = |part: usize, bar: usize| {
        session.score().parts[part].staves[0].measures[bar]
            .attributes
            .clone()
    };
    // Bar 3 is bar 1 now and reads as bar 3 did.
    let restated = attributes(0, 1);
    assert_eq!(restated.clef, Some(Clef::ALTO));
    assert_eq!(restated.key, Some(Key::Fifths(-2)));
    assert_eq!(restated.time, Some(TimeSignature::new(2, 4)));
    assert_eq!(
        attributes(0, 3).clef,
        None,
        "bars beyond the next are not touched"
    );
    assert_eq!(attributes(0, 2).key, Some(Key::Fifths(3)));
    assert_eq!(attributes(1, 1), Default::default());
    assert_eq!(attributes(2, 1).time, Some(TimeSignature::new(5, 4)));
    assert_eq!(attributes(2, 1).clef, None);

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn remove_the_first_bar_states_all_three() {
    let font = font_or_skip!();
    let mut bars = lettered();
    bars[0].attributes.clef = Some(Clef::BASS);
    bars[0].attributes.key = Some(Key::Fifths(2));
    bars[0].attributes.time = Some(TimeSignature::new(3, 4));
    bars[1].attributes.key = Some(Key::Fifths(-1));
    let score = score_of(vec![bars, lettered()]);
    let before = score.clone();
    let mut session = opened(score, font);

    let edit = session
        .remove_bars(&range(0, 0, 0))
        .expect("a bar is selected");
    applied(&mut session, &edit);

    let first = |part: usize| {
        session.score().parts[part].staves[0].measures[0]
            .attributes
            .clone()
    };
    let carried = first(0);
    assert_eq!(carried.clef, Some(Clef::BASS));
    assert_eq!(carried.key, Some(Key::Fifths(-1)), "its own key stays");
    assert_eq!(carried.time, Some(TimeSignature::new(3, 4)));
    // With nothing written before, the defaults are written out.
    let defaults = first(1);
    assert_eq!(defaults.clef, Some(Clef::TREBLE));
    assert_eq!(defaults.key, Some(Key::C_MAJOR));
    assert_eq!(defaults.time, Some(TimeSignature::new(4, 4)));

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn remove_drops_a_slur_into_the_block_and_keeps_one_over_it() {
    let font = font_or_skip!();
    let mut score = score_of(vec![lettered()]);
    let chords: Vec<Id> = (0..6).map(|bar| chord_in(&score, 0, bar)).collect();
    let slur = |from: usize, to: usize| Spanner::new(SpannerKind::Slur, chords[from], chords[to]);
    score.parts[0].spanners = vec![slur(0, 2), slur(1, 4), slur(2, 3), slur(3, 5)];
    score.assign_ids();
    let over = score.parts[0].spanners[1];
    let before = score.clone();
    let mut session = opened(score, font);

    let edit = session
        .remove_bars(&range(0, 2, 3))
        .expect("two bars are selected");
    applied(&mut session, &edit);

    assert_eq!(
        session.score().parts[0].spanners,
        [over],
        "only the slur over the block stays"
    );
    assert_eq!(lengths(session.score()), [4]);

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn remove_the_last_bar_moves_the_final_barline() {
    let font = font_or_skip!();
    let mut ended = lettered();
    ended[5].right_barline = Barline::Final;
    ended[5].closing_clef = Some(Clef::BASS);
    let mut doubled = lettered();
    doubled[3].right_barline = Barline::Double;
    doubled[5].right_barline = Barline::Final;
    // Not ending in a final barline: nothing is moved.
    let open = lettered();
    let score = score_of(vec![ended, doubled, open]);
    let before = score.clone();
    let mut session = opened(score, font);

    let edit = session
        .remove_bars(&range(0, 4, 5))
        .expect("two bars are selected");
    applied(&mut session, &edit);

    let score = session.score();
    let barlines = |part: usize| -> Vec<Barline> {
        score.parts[part].staves[0]
            .measures
            .iter()
            .map(|bar| bar.right_barline)
            .collect()
    };
    assert_eq!(
        barlines(0),
        [
            Barline::Regular,
            Barline::Regular,
            Barline::Regular,
            Barline::Final
        ]
    );
    assert_eq!(barlines(1)[3], Barline::Final);
    assert_eq!(barlines(2), [Barline::Regular; 4]);
    // The clef that closed the staff goes with its bar, and the bars left
    // read as they did.
    assert_eq!(
        score.parts[0].staves[0].measures[..3],
        before.parts[0].staves[0].measures[..3]
    );
    assert_eq!(score.parts[0].staves[0].measures[3].closing_clef, None);

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn remove_a_pickup_keeps_the_numbers() {
    let bars = |numbers: &[u32]| -> Vec<Measure> {
        numbers
            .iter()
            .map(|&number| played(number, Step::C))
            .collect()
    };
    let cases: [(&[u32], usize, &[u32]); 3] = [
        // The pickup goes, and the first full bar is still the first.
        (&[0, 1, 2, 3, 4], 0, &[1, 2, 3, 4]),
        // A bar after the pickup goes: what follows counts on from it.
        (&[0, 1, 2, 3, 4], 1, &[0, 1, 2, 3]),
        // Only up to the place where the source counts afresh.
        (&[1, 2, 3, 1, 2, 3], 1, &[1, 2, 1, 2, 3]),
    ];
    for (given, removed, expected) in cases {
        let score = score_of(vec![bars(given), bars(given)]);
        let before = score.clone();
        let mut session = opened(score, font_or_skip!());

        let edit = session
            .remove_bars(&range(0, removed, removed))
            .expect("a bar is selected");
        applied(&mut session, &edit);
        for part in 0..2 {
            assert_eq!(numbers(session.score(), part), expected, "{given:?}");
        }
        session.undo().expect("one step undoes it");
        assert_eq!(session.score(), &before);
    }
}

#[test]
fn remove_every_bar_is_refused() {
    let font = font_or_skip!();
    let score = score_of(vec![numbered(3), numbered(3)]);
    let before = score.clone();
    let mut session = opened(score, font);

    assert_eq!(
        session.remove_bars(&range(0, 0, 2)),
        Err(BarRefusal::EveryBar)
    );
    let mut every = range(0, 2, 0);
    every.stack = true;
    assert_eq!(session.remove_bars(&every), Err(BarRefusal::EveryBar));
    assert_eq!(session.score(), &before);
    // One short of every bar is allowed.
    let edit = session.remove_bars(&range(0, 0, 1)).expect("a bar is left");
    applied(&mut session, &edit);
    assert_eq!(lengths(session.score()), [1, 1]);

    let uneven = opened(score_of(vec![numbered(6), numbered(5)]), font_or_skip!());
    assert_eq!(uneven.remove_bars(&range(0, 1, 2)), Err(BarRefusal::Uneven));
    assert_eq!(uneven.remove_bars(&range(0, 40, 41)), Err(BarRefusal::Gone));
}

#[test]
fn remove_a_gathered_rest_takes_all_its_bars() {
    let font = font_or_skip!();
    let mut resting: Vec<Measure> = (1..=7).map(Measure::new).collect();
    resting[1].multiple_rest = Some(3);
    let score = score_of(vec![numbered(7), resting]);
    let cello = score.parts[1].id;
    let before = score.clone();
    let mut session = opened(score, font);
    // The rest is gathered only where every staff drawn is silent.
    session.set_view(View::Part(cello)).expect("a part");

    // The bar that shows the rest stands for the bars 1 to 3.
    let edit = session
        .remove_bars(&range(1, 1, 1))
        .expect("a bar is selected");
    applied(&mut session, &edit);

    let score = session.score();
    assert_eq!(lengths(score), [4, 4]);
    assert_eq!(numbers(score, 0), [1, 2, 3, 4]);
    assert!(
        score.parts[1].staves[0]
            .measures
            .iter()
            .all(|bar| bar.multiple_rest.is_none())
    );

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

fn bars(session: &Session, part: usize) -> &[Measure] {
    &session.score().parts[part].staves[0].measures
}

/// Removes `first..=last` of part 0 in one batch and returns the session as it
/// stands, with what it was before.
fn removed(score: Score, first: usize, last: usize) -> (Session, Score) {
    let before = score.clone();
    let mut session = opened(score, font().expect("checked by the caller"));
    let edit = session
        .remove_bars(&range(0, first, last))
        .expect("bars are selected");
    applied(&mut session, &edit);
    (session, before)
}

fn undone(mut session: Session, before: &Score) {
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), before);
}

#[test]
fn carry_a_repeat_start_to_the_next_bar() {
    let _ = font_or_skip!();
    let mut opening = numbered(6);
    opening[2].left_barline = Some(Barline::RepeatStart);
    // The bar after already opens a section: it keeps it.
    let mut doubled = numbered(6);
    doubled[2].left_barline = Some(Barline::RepeatStart);
    doubled[3].left_barline = Some(Barline::RepeatStart);
    // Nothing follows the block, so there is nothing to carry it to.
    let mut last = numbered(6);
    last[5].left_barline = Some(Barline::RepeatStart);
    let score = score_of(vec![opening, doubled]);

    let (session, before) = removed(score, 2, 2);
    let left = |part: usize| -> Vec<Option<Barline>> {
        bars(&session, part)
            .iter()
            .map(|bar| bar.left_barline)
            .collect()
    };
    let start = Some(Barline::RepeatStart);
    assert_eq!(left(0), [None, None, start, None, None]);
    assert_eq!(left(1), [None, None, start, None, None]);
    undone(session, &before);

    let (session, before) = removed(score_of(vec![last]), 5, 5);
    assert_eq!(bars(&session, 0).len(), 5);
    assert!(
        bars(&session, 0)
            .iter()
            .all(|bar| bar.left_barline.is_none())
    );
    undone(session, &before);
}

#[test]
fn carry_a_repeat_end_and_its_times_back() {
    let _ = font_or_skip!();
    let mut closing = numbered(6);
    closing[3].right_barline = Barline::RepeatEnd;
    closing[3].repeat_times = Some(3);
    // The bar before already closes a section: it keeps its own times.
    let mut doubled = numbered(6);
    doubled[2].right_barline = Barline::RepeatEnd;
    doubled[2].repeat_times = Some(2);
    doubled[3].right_barline = Barline::RepeatEnd;
    doubled[3].repeat_times = Some(3);
    // One bar both closes a section and opens the next: both ends come along.
    let mut both = numbered(6);
    both[3].right_barline = Barline::RepeatEnd;
    both[3].repeat_times = Some(4);
    both[4].left_barline = Some(Barline::RepeatStart);
    let score = score_of(vec![closing, doubled, both]);

    let (session, before) = removed(score.clone(), 3, 4);
    let right = |part: usize| -> Vec<(Barline, Option<u8>)> {
        bars(&session, part)
            .iter()
            .map(|bar| (bar.right_barline, bar.repeat_times))
            .collect()
    };
    assert_eq!(right(0)[2], (Barline::RepeatEnd, Some(3)));
    assert_eq!(right(0)[3], (Barline::Regular, None));
    assert_eq!(right(1)[2], (Barline::RepeatEnd, Some(2)));
    assert_eq!(right(2)[2], (Barline::RepeatEnd, Some(4)));
    // The bar that closed one section and opened the next gives each end to a
    // neighbour.
    assert_eq!(
        bars(&session, 2)[3].left_barline,
        Some(Barline::RepeatStart)
    );
    undone(session, &before);

    // Only the closing end goes with a single bar; the next bar still opens.
    let (session, before) = removed(score.clone(), 3, 3);
    assert_eq!(bars(&session, 2)[2].right_barline, Barline::RepeatEnd);
    assert_eq!(
        bars(&session, 2)[3].left_barline,
        Some(Barline::RepeatStart)
    );
    undone(session, &before);

    // A closing repeat on the first bars has no bar before it to go to.
    let (session, before) = removed(score, 0, 3);
    assert_eq!(bars(&session, 0).len(), 2);
    assert!(
        bars(&session, 0)
            .iter()
            .all(|bar| bar.right_barline == Barline::Regular && bar.repeat_times.is_none())
    );
    undone(session, &before);
}

#[test]
fn carry_a_repeat_end_in_place_of_the_final_barline() {
    let _ = font_or_skip!();
    let mut ended = numbered(6);
    ended[4].right_barline = Barline::RepeatEnd;
    ended[4].repeat_times = Some(2);
    ended[5].right_barline = Barline::Final;
    let (session, before) = removed(score_of(vec![ended]), 4, 5);
    let bar = &bars(&session, 0)[3];
    assert_eq!(
        (bar.right_barline, bar.repeat_times),
        (Barline::RepeatEnd, Some(2))
    );
    undone(session, &before);
}

#[test]
fn carry_nothing_for_a_whole_section() {
    let _ = font_or_skip!();
    let mut sections = numbered(6);
    sections[2].left_barline = Some(Barline::RepeatStart);
    sections[2].ending_start = Some(vec![1]);
    sections[3].right_barline = Barline::RepeatEnd;
    sections[3].repeat_times = Some(3);
    sections[3].ending_stop = Some(EndingStop::Hooked);
    let score = score_of(vec![sections]);

    let (session, before) = removed(score, 2, 3);
    let mut kept = before.parts[0].staves[0].measures.clone();
    kept.drain(2..4);
    for bar in &mut kept[2..] {
        bar.number -= 2;
    }
    assert_eq!(bars(&session, 0), kept);
    undone(session, &before);
}

#[test]
fn carry_an_ending_start_and_stop() {
    let _ = font_or_skip!();
    let mut brackets = numbered(7);
    brackets[2].ending_start = Some(vec![1]);
    brackets[3].ending_stop = Some(EndingStop::Hooked);
    brackets[4].ending_start = Some(vec![2]);
    brackets[5].ending_stop = Some(EndingStop::Open);
    // The bar before already has a stop, and the bar after a start.
    let mut kept = brackets.clone();
    kept[2].ending_stop = Some(EndingStop::Open);
    kept[5].ending_start = Some(vec![3]);
    let score = score_of(vec![brackets, kept]);

    let (session, before) = removed(score, 3, 4);
    let ending = |part: usize, bar: usize| {
        let bar = &bars(&session, part)[bar];
        (bar.ending_start.clone(), bar.ending_stop)
    };
    assert_eq!(ending(0, 2), (Some(vec![1]), Some(EndingStop::Hooked)));
    assert_eq!(ending(0, 3), (Some(vec![2]), Some(EndingStop::Open)));
    assert_eq!(ending(1, 2), (Some(vec![1]), Some(EndingStop::Open)));
    assert_eq!(ending(1, 3), (Some(vec![3]), Some(EndingStop::Open)));
    undone(session, &before);
}

#[test]
fn carry_a_staff_size_and_a_break() {
    let _ = font_or_skip!();
    let mut sized = numbered(6);
    sized[1].source_break = Some(SourceBreak::System);
    sized[1].staff_size = Some(9000);
    sized[2].source_break = Some(SourceBreak::Page);
    // The bar after has a size of its own, and keeps it.
    let mut own = sized.clone();
    own[3].staff_size = Some(8000);
    let score = score_of(vec![sized, own]);

    let (session, before) = removed(score.clone(), 1, 2);
    let layout = |session: &Session, part: usize, bar: usize| {
        let bar = &bars(session, part)[bar];
        (bar.source_break, bar.staff_size)
    };
    assert_eq!(
        layout(&session, 0, 1),
        (Some(SourceBreak::Page), Some(9000))
    );
    assert_eq!(
        layout(&session, 1, 1),
        (Some(SourceBreak::Page), Some(8000))
    );
    assert_eq!(layout(&session, 0, 0), (None, None));
    undone(session, &before);

    // The first bar never starts with a break, but its size carries on.
    let (session, before) = removed(score, 0, 2);
    assert_eq!(layout(&session, 0, 0), (None, Some(9000)));
    undone(session, &before);
}

#[test]
fn carry_a_declared_rests_remainder() {
    let _ = font_or_skip!();
    let mut resting: Vec<Measure> = (1..=8).map(Measure::new).collect();
    resting[2].multiple_rest = Some(4);
    // Another staff declares nothing there.
    let score = score_of(vec![resting, numbered(8)]);
    let declared = |session: &Session| -> Vec<(usize, u32)> {
        bars(session, 0)
            .iter()
            .enumerate()
            .filter_map(|(at, bar)| bar.multiple_rest.map(|count| (at, count)))
            .collect()
    };

    // A cut from the end of the rest: it is shorter by the bars that went.
    let (session, before) = removed(score.clone(), 5, 6);
    assert_eq!(declared(&session), [(2, 3)]);
    undone(session, &before);

    // A cut across its middle and beyond it.
    let (session, before) = removed(score.clone(), 4, 7);
    assert_eq!(declared(&session), [(2, 2)]);
    undone(session, &before);

    // The declaring bar goes: the bar after the block declares what is left.
    let (session, before) = removed(score.clone(), 1, 3);
    assert_eq!(declared(&session), [(1, 2)]);
    undone(session, &before);

    // Nothing is left of it after the block.
    let (session, before) = removed(score, 2, 5);
    assert_eq!(declared(&session), []);
    undone(session, &before);
}

/// A key announced past a line's last barline is the next bar's signature, and
/// no part of the bar before it.
#[test]
fn a_signature_announced_at_the_end_of_a_line_belongs_to_the_bar_it_opens() {
    let font = font_or_skip!();
    let mut bars = numbered(4);
    bars[2].attributes.key = Some(Key::Fifths(2));
    bars[2].source_break = Some(SourceBreak::System);
    let score = score_of(vec![bars]);
    let announced = score.parts[0].staves[0].measures[2].id;
    let mut options = EngraveOptions::default();
    options.system.breaks = SystemBreaks::AsSource;
    let session = Session::open(Document::new(score, options), font, Box::new(NominalText));

    let system = &session.layout().pages[0].systems[0];
    let staff = &system.staves[0];
    let last = staff.measures.last().expect("a bar on the line");
    let past = Point::new(last.right + 1.5, staff.top + 1.0);

    let held = session
        .bar_at(0, Point::new(last.right - 0.1, past.y))
        .expect("the last bar");
    assert_eq!((held.measure, held.right), (1, last.right));
    assert_eq!(session.bar_at(0, past), None, "no bar under the signature");

    let sharp = last
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.position.x > last.right => Some(glyph),
            _ => None,
        })
        .expect("the new key past the barline");
    let target = session
        .hit(0, Point::new(sharp.position.x + 0.4, sharp.position.y), 0.0)
        .expect("the signature is picked");
    assert_eq!(target.role, MarkRole::KeySignature);
    assert_eq!(target.source.id, announced);
}
