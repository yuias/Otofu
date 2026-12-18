//! Commands on selected bars: what they apply and what they leave selected.

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Barline, Chord, Clef, Duration, Event, Id, Key, Measure, Note, NoteValue, Part,
    Pitch, Score, Spanner, SpannerKind, Staff, Step, TimeSignature, Voice,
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
