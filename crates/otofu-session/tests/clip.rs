//! Copied bars put over other bars: what ends up in them and what is left alone.

use otofu_document::{Document, lint};
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, BarStyle, Barline, Beats, Chord, ChordKind, Clef, Direction, DirectionKind,
    Duration, Enclosure, Event, Grace, Hairpin, Harmony, HarmonyNote, Id, Instrument,
    InstrumentSwitch, Key, Measure, Note, NotePlacement, NoteValue, Part, Pitch, Placement, Rest,
    Score, Spanner, SpannerKind, Staff, Step, TimeSignature, Transpose, Voice,
};
use otofu_session::{BarAt, BarEdit, BarRange, BarRefusal, Session, View};
use std::collections::{BTreeSet, HashSet};

macro_rules! assets_or_skip {
    () => {
        if otofu_font::assets_dir().is_none() {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        }
    };
}

/// Needs the assets, which the tests have checked for.
fn opened(score: Score) -> Session {
    let assets = otofu_font::assets_dir().expect("the assets are there");
    Session::open(
        Document::new(score, EngraveOptions::default()),
        SmuflFont::load_bravura(&assets).expect("assets are there but unreadable"),
        Box::new(NominalText),
    )
}

const STEPS: [Step; 7] = [
    Step::C,
    Step::D,
    Step::E,
    Step::F,
    Step::G,
    Step::A,
    Step::B,
];

fn pitch(step: Step) -> Pitch {
    Pitch::new(step, 0, 4)
}

fn chord(step: Step, value: NoteValue) -> Event {
    Event::Chord(Chord::single(pitch(step), Duration::new(value)))
}

/// A bar holding one whole note in voice 1.
fn played(number: u32, step: Step) -> Measure {
    let mut measure = Measure::new(number);
    let mut voice = Voice::new(1);
    voice.events.push(chord(step, NoteValue::Whole));
    measure.voices.push(voice);
    measure
}

/// `count` bars numbered from 1, each a different step.
fn numbered(count: usize) -> Vec<Measure> {
    (0..count)
        .map(|at| played(at as u32 + 1, STEPS[at % STEPS.len()]))
        .collect()
}

/// One staff in each of the parts.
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

fn bar_at(part: usize, staff: usize, measure: usize) -> BarAt {
    BarAt {
        part,
        staff,
        measure,
    }
}

fn range(part: usize, first: usize, last: usize) -> BarRange {
    BarRange {
        from: bar_at(part, 0, first),
        to: bar_at(part, 0, last),
        stack: false,
    }
}

fn bar(score: &Score, part: usize, at: usize) -> &Measure {
    &score.parts[part].staves[0].measures[at]
}

fn events(measure: &Measure) -> Vec<&Event> {
    measure
        .voices
        .iter()
        .flat_map(|voice| &voice.events)
        .collect()
}

fn chord_of(event: &Event) -> &Chord {
    match event {
        Event::Chord(chord) => chord,
        Event::Rest(_) => unreachable!("the bar holds a chord"),
    }
}

/// What a bar holds, with the ids left out, to compare bars that are copies.
fn shape(measure: &Measure) -> serde_json::Value {
    fn strip(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                map.remove("id");
                map.values_mut().for_each(strip);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(&measure.voices).expect("voices are plain data");
    strip(&mut value);
    value
}

fn assert_ids_unique(score: &Score) {
    let ids: Vec<Id> = score.ids().collect();
    assert!(ids.iter().all(|id| id.is_assigned()));
    assert_eq!(ids.len(), ids.iter().collect::<BTreeSet<_>>().len());
}

fn pasted(session: &mut Session, range: &BarRange, text: &str) -> BarEdit {
    let edit = session.paste_bars(range, text).expect("the text pastes");
    session
        .apply(edit.commands.clone())
        .expect("the batch applies");
    edit
}

fn mark(kind: DirectionKind, offset: Beats) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    }
}

#[test]
fn paste_replaces_in_one_undo() {
    assets_or_skip!();
    let mut bars = numbered(6);
    // One sharp, which neither copied note (C, D) has to be written against.
    bars[3].attributes.key = Some(Key::Fifths(1));
    bars[4].right_barline = Barline::Double;
    let mut session = opened(score_of(vec![bars]));
    let before = session.score().clone();
    let text = session.copy_bars(&range(0, 0, 1)).expect("bars are drawn");

    // One bar is selected and two are copied: both are put in.
    let edit = pasted(&mut session, &range(0, 3, 3), &text);

    let score = session.score();
    for nth in 0..2 {
        let (now, then) = (bar(score, 0, 3 + nth), bar(&before, 0, nth));
        assert_eq!(shape(now), shape(then));
        let new: Vec<_> = events(now).iter().flat_map(|event| event.ids()).collect();
        let old: Vec<_> = events(then).iter().flat_map(|event| event.ids()).collect();
        assert!(new.iter().all(|id| !old.contains(id)));
        // What belongs to the place stays.
        let target = bar(&before, 0, 3 + nth);
        assert_eq!(now.id, target.id);
        assert_eq!(now.number, target.number);
        assert_eq!(now.attributes, target.attributes);
        assert_eq!(now.right_barline, target.right_barline);
    }
    assert_eq!(bar(score, 0, 3).attributes.key, Some(Key::Fifths(1)));
    assert_eq!(bar(score, 0, 4).right_barline, Barline::Double);
    for untouched in [0, 1, 2, 5] {
        assert_eq!(bar(score, 0, untouched), bar(&before, 0, untouched));
    }
    assert_ids_unique(score);

    // What is selected is what was pasted.
    let select = edit.select.expect("the pasted bars are selected");
    assert_eq!(select, range(0, 3, 4));
    let held = session.bars_held(&select).expect("the bars are drawn");
    let notes: Vec<_> = (3..5)
        .flat_map(|at| events(bar(score, 0, at)))
        .flat_map(|event| chord_of(event).notes.iter().map(|note| note.id))
        .collect();
    assert_eq!(held.ids, notes);

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn paste_twice_keeps_ids_unique() {
    assets_or_skip!();
    let mut score = score_of(vec![numbered(7), numbered(7)]);
    // A grace and a tie onto it, a tie from it and a slur, all in the copy.
    let main = chord_of(events(bar(&score, 0, 1))[0]).clone();
    let mut with_grace = main.clone();
    with_grace.id = Id::UNASSIGNED;
    with_grace.notes[0].id = Id::UNASSIGNED;
    with_grace
        .graces
        .push(Grace::single(pitch(Step::C), NoteValue::Eighth));
    score.parts[0].staves[0].measures[1].voices[0].events = vec![Event::Chord(with_grace)];
    score.assign_ids();
    let first = chord_of(events(bar(&score, 0, 0))[0]);
    let second = chord_of(events(bar(&score, 0, 1))[0]);
    let grace = second.graces[0].notes[0].id;
    score.parts[0].spanners = vec![
        Spanner::new(SpannerKind::Slur, first.id, second.id),
        Spanner::new(SpannerKind::Tie, first.notes[0].id, grace),
        Spanner::new(SpannerKind::Tie, grace, second.notes[0].id),
    ];
    score.assign_ids();
    let mut session = opened(score);
    let before = session.score().clone();

    let both_parts = BarRange {
        from: bar_at(0, 0, 0),
        to: bar_at(1, 0, 1),
        stack: false,
    };
    let text = session.copy_bars(&both_parts).expect("bars are drawn");
    pasted(&mut session, &range(0, 2, 2), &text);
    pasted(&mut session, &range(0, 4, 4), &text);

    let score = session.score();
    assert_ids_unique(score);
    assert_eq!(score.parts[0].spanners.len(), 9);
    assert_eq!(score.parts[1].spanners.len(), 0);
    for part in 0..2 {
        for at in [2, 4] {
            assert_eq!(
                shape(bar(score, part, at)),
                shape(bar(&before, part, 0)),
                "part {part} bar {at}"
            );
            assert_eq!(
                shape(bar(score, part, at + 1)),
                shape(bar(&before, part, 1)),
                "part {part} bar {}",
                at + 1
            );
        }
    }

    session.undo().expect("the second paste undoes");
    session.undo().expect("the first paste undoes");
    assert_eq!(session.score(), &before);
}

#[test]
fn paste_into_another_document() {
    assets_or_skip!();
    // Both documents number their ids from 1, so the clip's ids are taken.
    let mut source = score_of(vec![numbered(4)]);
    let first = chord_of(events(bar(&source, 0, 0))[0]).id;
    let second = chord_of(events(bar(&source, 0, 1))[0]).id;
    source.parts[0].spanners = vec![Spanner::new(SpannerKind::Slur, first, second)];
    source.assign_ids();
    let from = opened(source);
    let text = from.copy_bars(&range(0, 0, 1)).expect("bars are drawn");

    let mut target = numbered(5);
    target.reverse();
    let mut into = opened(score_of(vec![target, numbered(5)]));
    let before = into.score().clone();

    pasted(&mut into, &range(1, 2, 2), &text);

    let score = into.score();
    assert_ids_unique(score);
    assert_eq!(shape(bar(score, 1, 2)), shape(bar(from.score(), 0, 0)));
    assert_eq!(shape(bar(score, 1, 3)), shape(bar(from.score(), 0, 1)));
    assert_eq!(score.parts[0], before.parts[0]);
    // The slur is there, between the pasted chords and not the source's.
    let [slur] = &score.parts[1].spanners[..] else {
        panic!("one slur came along");
    };
    assert_eq!(slur.from, chord_of(events(bar(score, 1, 2))[0]).id);
    assert_eq!(slur.to, chord_of(events(bar(score, 1, 3))[0]).id);
    assert!(score.parts[0].spanners.is_empty());

    into.undo().expect("one step undoes it");
    assert_eq!(into.score(), &before);
}

#[test]
fn paste_brings_ties_and_slurs_inside() {
    assets_or_skip!();
    let mut score = score_of(vec![numbered(6)]);
    let mut with_grace = chord_of(events(bar(&score, 0, 1))[0]).clone();
    with_grace.id = Id::UNASSIGNED;
    with_grace.notes[0].id = Id::UNASSIGNED;
    with_grace
        .graces
        .push(Grace::single(pitch(Step::D), NoteValue::Eighth));
    score.parts[0].staves[0].measures[1].voices[0].events = vec![Event::Chord(with_grace)];
    score.assign_ids();
    let one = chord_of(events(bar(&score, 0, 0))[0]);
    let two = chord_of(events(bar(&score, 0, 1))[0]);
    let grace = two.graces[0].notes[0].id;
    score.parts[0].spanners = vec![
        Spanner::new(SpannerKind::Slur, one.id, two.id),
        // Ends on a grace, then starts from it.
        Spanner::new(SpannerKind::Tie, one.notes[0].id, grace),
        Spanner::new(SpannerKind::Tie, grace, two.notes[0].id),
    ];
    score.assign_ids();
    let mut session = opened(score);
    let before = session.score().clone();
    let text = session.copy_bars(&range(0, 0, 1)).expect("bars are drawn");

    pasted(&mut session, &range(0, 3, 3), &text);

    let score = session.score();
    let (one, two) = (
        chord_of(events(bar(score, 0, 3))[0]),
        chord_of(events(bar(score, 0, 4))[0]),
    );
    let grace = two.graces[0].notes[0].id;
    let ends = |spanners: &[Spanner]| -> Vec<(SpannerKind, Id, Id)> {
        spanners
            .iter()
            .map(|spanner| (spanner.kind, spanner.from, spanner.to))
            .collect()
    };
    let spanners = ends(&score.parts[0].spanners);
    assert_eq!(spanners[..3], ends(&before.parts[0].spanners)[..]);
    assert_eq!(
        spanners[3..],
        [
            (SpannerKind::Slur, one.id, two.id),
            (SpannerKind::Tie, one.notes[0].id, grace),
            (SpannerKind::Tie, grace, two.notes[0].id),
        ]
    );
    assert_ids_unique(score);

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn paste_puts_a_slur_into_the_replaced_bars_on_the_pasted_notes() {
    assets_or_skip!();
    let mut bars = numbered(6);
    // F sharp in bars 4 and 5, the second reached by a tie and printing nothing.
    for at in [4, 5] {
        bars[at].voices[0].events = vec![Event::Chord(Chord::single(
            Pitch::new(Step::F, 1, 4),
            Duration::new(NoteValue::Whole),
        ))];
    }
    let start = mark(
        DirectionKind::HairpinStart {
            number: 1,
            shape: Hairpin::Crescendo,
        },
        Beats::from_integer(0),
    );
    let stop = mark(
        DirectionKind::HairpinStop { number: 1 },
        Beats::from_integer(0),
    );
    // One hairpin runs into the block and one over it.
    for (at, direction) in [
        (1, start.clone()),
        (3, stop.clone()),
        (0, start.clone()),
        (5, stop.clone()),
    ] {
        bars[at].voices[0].events[0]
            .directions_mut()
            .push(direction);
    }
    // Over the same bars the second pair is numbered 2.
    for at in [0, 5] {
        let number = |kind: &mut DirectionKind| match kind {
            DirectionKind::HairpinStart { number, .. } | DirectionKind::HairpinStop { number } => {
                *number = 2;
            }
            _ => {}
        };
        let directions = bars[at].voices[0].events[0].directions_mut();
        number(&mut directions.last_mut().expect("just pushed").kind);
    }
    let mut score = score_of(vec![bars]);
    let id = |score: &Score, at| events(bar(score, 0, at))[0].id();
    let chord_id = |at| id(&score, at);
    let note = |at| chord_of(events(bar(&score, 0, at))[0]).notes[0].id;
    let slur = |from, to| Spanner::new(SpannerKind::Slur, from, to);
    score.parts[0].spanners = vec![
        // Ends in the block, begins in it, lies in it, and runs over it.
        slur(chord_id(1), chord_id(3)),
        slur(chord_id(4), chord_id(5)),
        slur(chord_id(3), chord_id(4)),
        slur(chord_id(0), chord_id(5)),
        slur(chord_id(1), chord_id(2)),
        Spanner::new(SpannerKind::Tie, note(2), note(3)),
        Spanner::new(SpannerKind::Tie, note(4), note(5)),
    ];
    score.assign_ids();
    let mut session = opened(score);
    let before = session.score().clone();

    let other = opened(score_of(vec![numbered(2)]));
    let text = other.copy_bars(&range(0, 0, 1)).expect("bars are drawn");
    pasted(&mut session, &range(0, 3, 4), &text);

    let score = session.score();
    let kept: Vec<_> = score.parts[0]
        .spanners
        .iter()
        .map(|spanner| (spanner.kind, spanner.from, spanner.to))
        .collect();
    let (over, beside) = (
        (
            SpannerKind::Slur,
            events(bar(&before, 0, 0))[0].id(),
            events(bar(&before, 0, 5))[0].id(),
        ),
        (
            SpannerKind::Slur,
            events(bar(&before, 0, 1))[0].id(),
            events(bar(&before, 0, 2))[0].id(),
        ),
    );
    // The one that ended in the block ends on the note pasted there, the one
    // that began in it begins on one, and the one within it goes.
    let pasted = |at| events(bar(score, 0, at))[0].id();
    let was = |at| events(bar(&before, 0, at))[0].id();
    let into = (SpannerKind::Slur, was(1), pasted(3));
    let out = (SpannerKind::Slur, pasted(4), was(5));
    assert_eq!(kept, [over, beside, into, out]);

    // The hairpin that ran into the block lost its start; the one over it stays.
    let hairpins = |at| {
        events(bar(score, 0, at))[0]
            .directions()
            .iter()
            .map(|direction| direction.kind.clone())
            .collect::<Vec<_>>()
    };
    assert!(hairpins(1).is_empty());
    assert_eq!(hairpins(0).len(), 1);
    assert_eq!(hairpins(5).len(), 1);
    // The tie that reached the F sharp is cut, so it prints its sharp.
    assert_eq!(
        chord_of(events(bar(score, 0, 5))[0]).notes[0].accidental,
        Some(otofu_model::Accidental::Sharp)
    );
    assert_ids_unique(score);

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn paste_refuses_another_metre_and_takes_an_equal_length() {
    assets_or_skip!();
    let in_metre = |time: TimeSignature, bars: usize| {
        let mut measures = numbered(bars);
        measures[0].attributes.time = Some(time);
        measures
    };
    let mut session = opened(score_of(vec![in_metre(TimeSignature::new(4, 4), 5)]));
    let before = session.score().clone();
    let text_in = |time: TimeSignature, bars: usize| {
        opened(score_of(vec![in_metre(time, bars)]))
            .copy_bars(&range(0, 0, 1))
            .expect("bars are drawn")
    };

    let waltz = text_in(TimeSignature::new(3, 4), 3);
    assert_eq!(
        session.paste_bars(&range(0, 1, 1), &waltz).err(),
        Some(BarRefusal::Metre)
    );
    let free = text_in(TimeSignature::Free, 3);
    assert_eq!(
        session.paste_bars(&range(0, 1, 1), &free).err(),
        Some(BarRefusal::Metre)
    );
    // A later bar of the target is in another metre than the copied one.
    let mut score = before.clone();
    score.parts[0].staves[0].measures[2].attributes.time = Some(TimeSignature::new(3, 4));
    let changing = opened(score);
    let common = text_in(TimeSignature::new(4, 4), 3);
    assert_eq!(
        changing.paste_bars(&range(0, 1, 1), &common).err(),
        Some(BarRefusal::Metre)
    );
    assert!(changing.paste_bars(&range(0, 0, 0), &common).is_ok());

    // Two half notes' worth in each of two beats is as long as four quarters.
    let cut_time = text_in(TimeSignature::new(2, 2), 3);
    pasted(&mut session, &range(0, 1, 1), &cut_time);
    let score = session.score();
    assert_eq!(bar(score, 0, 1).number, 2);
    assert_ne!(bar(score, 0, 1), bar(&before, 0, 1));
    // The copied first bar states 2/2 and the target does not take it.
    assert_eq!(bar(score, 0, 1).attributes, bar(&before, 0, 1).attributes);
    assert_eq!(
        bar(score, 0, 0).attributes.time,
        Some(TimeSignature::new(4, 4))
    );
}

#[test]
fn paste_renumbers_voices_for_the_staff() {
    assets_or_skip!();
    let mut bars = numbered(4);
    // The lower staff of a part writes its voices from 5.
    bars[2].voices[0].number = 5;
    let mut two_voices = played(1, Step::C);
    let mut upper = Voice::new(2);
    upper.events.push(chord(Step::E, NoteValue::Whole));
    two_voices.voices.push(upper);
    let score = score_of(vec![
        bars,
        vec![
            two_voices,
            played(2, Step::D),
            played(3, Step::E),
            played(4, Step::F),
        ],
    ]);
    let before = score.clone();
    let mut session = opened(score);
    let text = session.copy_bars(&range(1, 0, 1)).expect("bars are drawn");

    pasted(&mut session, &range(0, 2, 2), &text);

    let score = session.score();
    let numbers = |at| -> Vec<u8> {
        bar(score, 0, at)
            .voices
            .iter()
            .map(|voice| voice.number)
            .collect()
    };
    assert_eq!(numbers(2), [5, 6]);
    // The next bar has one voice, which takes the shift too.
    assert_eq!(numbers(3), [5]);
    let again = |at, number: u8| {
        let mut staff = shape(bar(score, 0, at));
        staff[0]["number"] = number.into();
        staff
    };
    assert_eq!(
        again(3, 1),
        shape(bar(&before, 1, 1)),
        "only the number moves"
    );
    assert_ids_unique(score);
}

#[test]
fn paste_keeps_the_rehearsal_mark() {
    assets_or_skip!();
    let at = |measure: &mut Measure, number: usize, direction: Direction| {
        measure.voices[0].events[number]
            .directions_mut()
            .push(direction);
    };
    let rehearsal = DirectionKind::Rehearsal {
        text: "B".to_owned(),
        enclosure: Enclosure::Rectangle,
    };
    let mut bars = numbered(5);
    // Two half notes, the mark on the second, which starts half a bar in.
    bars[2].voices[0].events = vec![
        chord(Step::C, NoteValue::Half),
        chord(Step::D, NoteValue::Half),
    ];
    at(
        &mut bars[2],
        1,
        mark(rehearsal.clone(), Beats::from_integer(0)),
    );
    at(
        &mut bars[2],
        1,
        mark(
            DirectionKind::Dynamic("p".to_owned()),
            Beats::from_integer(0),
        ),
    );
    at(
        &mut bars[3],
        0,
        mark(DirectionKind::Segno, Beats::new(1, 4)),
    );
    at(&mut bars[3], 0, mark(DirectionKind::Coda, Beats::new(1, 8)));

    // The copy starts with a rest, and has a dynamic of its own.
    let mut copied = numbered(2);
    copied[0].voices[0].events = vec![
        Event::Rest(Rest::new(Duration::new(NoteValue::Half))),
        chord(Step::E, NoteValue::Half),
    ];
    at(
        &mut copied[0],
        1,
        mark(
            DirectionKind::Dynamic("f".to_owned()),
            Beats::from_integer(0),
        ),
    );
    let text = opened(score_of(vec![copied]))
        .copy_bars(&range(0, 0, 1))
        .expect("bars are drawn");
    let mut session = opened(score_of(vec![bars]));
    let before = session.score().clone();

    pasted(&mut session, &range(0, 2, 2), &text);

    let score = session.score();
    let first = events(bar(score, 0, 2))[0];
    assert!(matches!(first, Event::Rest(_)));
    let written = |event: &Event| -> Vec<(DirectionKind, Beats)> {
        event
            .directions()
            .iter()
            .map(|direction| (direction.kind.clone(), direction.offset))
            .collect()
    };
    // Half a bar in, where the mark stood, and no dynamic of the old bar.
    assert_eq!(written(first), [(rehearsal, Beats::new(1, 2))]);
    let second = events(bar(score, 0, 2))[1];
    assert_eq!(
        written(second),
        [(
            DirectionKind::Dynamic("f".to_owned()),
            Beats::from_integer(0)
        )]
    );
    // The next bar's marks, written on its note, are those of the place.
    let marks = written(events(bar(score, 0, 3))[0]);
    assert_eq!(
        marks,
        [
            (DirectionKind::Segno, Beats::new(1, 4)),
            (DirectionKind::Coda, Beats::new(1, 8)),
        ]
    );
    assert_ne!(bar(score, 0, 2), bar(&before, 0, 2));
}

#[test]
fn tempo_words_stay_with_their_place_and_a_rit_is_copied() {
    assets_or_skip!();
    let zero = Beats::from_integer(0);
    let words = |text: &str, italic, bold, placement| Direction {
        placement,
        ..mark(
            DirectionKind::Words {
                text: text.to_owned(),
                italic,
                bold,
                size: None,
            },
            zero,
        )
    };
    let tempo = |text| words(text, false, true, None);
    let slowing = |text| words(text, true, false, Some(Placement::Above));
    let metronome = mark(
        DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 0,
            per_minute: "96".to_owned(),
            parentheses: false,
        },
        zero,
    );
    // Italic and set above, yet part of the mark it stands before.
    let tempo_primo = slowing("Tempo I");
    // Bold, but it opens a line, which the copy cuts.
    let spread = tempo("cresc.");

    let mut copied = numbered(2);
    copied[0].voices[0].events[0].directions_mut().extend([
        tempo("Allegro"),
        tempo_primo.clone(),
        metronome.clone(),
        slowing("rit."),
        spread.clone(),
        mark(DirectionKind::DashesStart { number: 1 }, zero),
    ]);
    copied[1].voices[0].events[0]
        .directions_mut()
        .push(mark(DirectionKind::DashesStop { number: 1 }, zero));
    let mut bars = numbered(2);
    bars[0].voices[0].events[0]
        .directions_mut()
        .extend([tempo("Adagio"), slowing("accel.")]);
    let text = opened(score_of(vec![copied]))
        .copy_bars(&range(0, 0, 0))
        .expect("bars are drawn");
    let mut session = opened(score_of(vec![bars]));
    let before = serde_json::to_string(session.score()).expect("a score is plain data");

    pasted(&mut session, &range(0, 0, 0), &text);

    // The place keeps its tempo, not its "accel.", and takes the passage's
    // "rit." and the words whose line was cut.
    assert_eq!(
        events(bar(session.score(), 0, 0))[0].directions(),
        [tempo("Adagio"), slowing("rit."), spread]
    );
    session.undo().expect("one undo");
    assert_eq!(
        serde_json::to_string(session.score()).expect("a score is plain data"),
        before
    );
}

#[test]
fn a_guitar_position_is_copied_with_its_passage() {
    assets_or_skip!();
    let position = |text: &str| {
        mark(
            DirectionKind::Words {
                text: text.to_owned(),
                italic: false,
                bold: true,
                size: None,
            },
            Beats::from_integer(0),
        )
    };
    let mut copied = numbered(2);
    copied[0].voices[0].events[0]
        .directions_mut()
        .push(position("VII"));
    let mut bars = numbered(2);
    bars[0].voices[0].events[0]
        .directions_mut()
        .push(position("II"));
    let text = opened(score_of(vec![copied]))
        .copy_bars(&range(0, 0, 0))
        .expect("bars are drawn");
    let mut session = opened(score_of(vec![bars]));

    pasted(&mut session, &range(0, 0, 0), &text);

    assert_eq!(
        events(bar(session.score(), 0, 0))[0].directions(),
        [position("VII")]
    );
}

#[test]
fn paste_leaves_out_staves_past_the_last() {
    assets_or_skip!();
    let mut source = numbered(3);
    let tall = score_of(vec![
        source.clone(),
        {
            source.reverse();
            source.clone()
        },
        (0..3).map(|at| played(at + 1, Step::B)).collect(),
    ]);
    let from = opened(tall);
    let all = BarRange {
        from: bar_at(0, 0, 0),
        to: bar_at(2, 0, 1),
        stack: false,
    };
    let text = from.copy_bars(&all).expect("bars are drawn");

    let mut session = opened(score_of(vec![numbered(5), numbered(5), numbered(5)]));
    let before = session.score().clone();
    let edit = pasted(&mut session, &range(1, 2, 2), &text);

    let score = session.score();
    assert_eq!(score.parts[0], before.parts[0]);
    for (part, copied) in [(1, 0), (2, 1)] {
        assert_eq!(
            shape(bar(score, part, 2)),
            shape(bar(from.score(), copied, 0))
        );
        assert_eq!(
            shape(bar(score, part, 3)),
            shape(bar(from.score(), copied, 1))
        );
        assert_eq!(bar(score, part, 1), bar(&before, part, 1));
        assert_eq!(bar(score, part, 4), bar(&before, part, 4));
    }
    // The third copied staff has nowhere to go: the B in it is in no bar.
    let has_b = score
        .parts
        .iter()
        .flat_map(|part| &part.staves[0].measures)
        .flat_map(events)
        .any(|event| chord_of(event).notes[0].pitch() == Some(pitch(Step::B)));
    assert!(!has_b);
    assert_eq!(
        edit.select,
        Some(BarRange {
            from: bar_at(1, 0, 2),
            to: bar_at(2, 0, 3),
            stack: false,
        })
    );
    assert_ids_unique(score);

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

/// A part of two staves, a slur from the upper one's first chord to the lower
/// one's, over `bars` bars.
fn piano(bars: usize) -> Score {
    let mut score = Score {
        parts: vec![Part {
            staves: vec![Staff::new(numbered(bars)), Staff::new(numbered(bars))],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    let chord_in = |staff: usize| events(&score.parts[0].staves[staff].measures[0])[0].id();
    let slur = Spanner::new(SpannerKind::Slur, chord_in(0), chord_in(1));
    score.parts[0].spanners.push(slur);
    score.assign_ids();
    score
}

#[test]
fn paste_across_parts_drops_a_cross_staff_slur() {
    assets_or_skip!();
    let open = |score| opened(score);
    let from = open(piano(3));
    let both_staves = BarRange {
        from: bar_at(0, 0, 0),
        to: bar_at(0, 1, 1),
        stack: false,
    };
    let text = from.copy_bars(&both_staves).expect("bars are drawn");
    assert_eq!(from.score().parts[0].spanners.len(), 1);

    // The ends land in two parts, and then one of them nowhere.
    for target in [
        score_of(vec![numbered(4), numbered(4)]),
        score_of(vec![numbered(4)]),
    ] {
        let mut session = open(target);
        let before = session.score().clone();
        let edit = pasted(&mut session, &range(0, 1, 1), &text);
        let score = session.score();
        assert!(score.parts.iter().all(|part| part.spanners.is_empty()));
        assert_eq!(shape(bar(score, 0, 1)), shape(bar(from.score(), 0, 0)));
        assert_eq!(
            edit.select.map(|select| select.to.part),
            Some(before.parts.len() - 1)
        );
        session.undo().expect("one step undoes it");
        assert_eq!(session.score(), &before);
    }

    // Inside one part it stays.
    let mut session = opened(piano(4));
    session
        .apply(vec![otofu_model::Command::RemoveSpanner {
            id: session.score().parts[0].spanners[0].id,
        }])
        .expect("the slur goes");
    pasted(&mut session, &range(0, 1, 1), &text);
    let score = session.score();
    let [slur] = &score.parts[0].spanners[..] else {
        panic!("the slur came along");
    };
    assert_eq!(
        slur.from,
        events(&score.parts[0].staves[0].measures[1])[0].id()
    );
    assert_eq!(
        slur.to,
        events(&score.parts[0].staves[1].measures[1])[0].id()
    );
}

#[test]
fn paste_in_a_part_view_stays_in_the_part() {
    assets_or_skip!();
    let from = opened(score_of(vec![numbered(3), numbered(3)]));
    let text = from
        .copy_bars(&BarRange {
            from: bar_at(0, 0, 0),
            to: bar_at(1, 0, 0),
            stack: false,
        })
        .expect("bars are drawn");

    let mut session = opened(score_of(vec![numbered(4), numbered(4), numbered(4)]));
    let before = session.score().clone();
    let id = session.score().parts[1].id;
    session.set_view(View::Part(id)).expect("the part exists");

    let edit = pasted(&mut session, &range(1, 2, 2), &text);

    // The second copied staff would go to the part below, which is not shown.
    let score = session.score();
    assert_eq!(shape(bar(score, 1, 2)), shape(bar(from.score(), 0, 0)));
    assert_eq!(score.parts[0], before.parts[0]);
    assert_eq!(score.parts[2], before.parts[2]);
    assert_eq!(edit.select, Some(range(1, 2, 2)));
}

#[test]
fn paste_past_the_end_adds_bars_on_every_staff() {
    assets_or_skip!();
    let from = opened(score_of(vec![numbered(3)]));
    let text = from.copy_bars(&range(0, 0, 2)).expect("bars are drawn");

    let mut score = score_of(vec![numbered(4), numbered(4)]);
    for part in &mut score.parts {
        let last = &mut part.staves[0].measures[3];
        last.right_barline = Barline::Final;
        last.closing_clef = Some(Clef::BASS);
    }
    // A slur and a tie in the part left alone, both ending in the old last bar.
    let held = |at| chord_of(events(bar(&score, 1, at))[0]).clone();
    let (third, fourth) = (held(2), held(3));
    score.parts[1].spanners = vec![
        Spanner::new(SpannerKind::Slur, third.id, fourth.id),
        Spanner::new(SpannerKind::Tie, third.notes[0].id, fourth.notes[0].id),
    ];
    score.assign_ids();
    let mut session = opened(score);
    let before = session.score().clone();

    // Bar 4 is selected, and three bars go in from there: two do not exist.
    let edit = pasted(&mut session, &range(0, 3, 3), &text);

    let score = session.score();
    assert!(
        score
            .parts
            .iter()
            .all(|part| part.staves[0].measures.len() == 6)
    );
    for nth in 0..3 {
        assert_eq!(
            shape(bar(score, 0, 3 + nth)),
            shape(bar(from.score(), 0, nth))
        );
    }
    // The other staff has a whole-bar rest in each new bar.
    for at in [4, 5] {
        let rest = events(bar(score, 1, at));
        assert!(matches!(
            rest[..],
            [Event::Rest(rest)] if rest.duration == Duration::Measure
        ));
    }
    for part in 0..2 {
        let numbers: Vec<u32> = (0..6).map(|at| bar(score, part, at).number).collect();
        assert_eq!(numbers, [1, 2, 3, 4, 5, 6]);
        assert_eq!(bar(score, part, 3).right_barline, Barline::Regular);
        assert_eq!(bar(score, part, 5).right_barline, Barline::Final);
    }
    // The clef closing the staff is stated by the first new bar, unless the
    // copy says better.
    assert_eq!(bar(score, 1, 4).attributes.clef, Some(Clef::BASS));
    assert_eq!(bar(score, 0, 4).attributes.clef, None);
    assert_eq!(score.parts[1].spanners, before.parts[1].spanners);
    assert_ids_unique(score);

    let select = edit.select.expect("the pasted bars are selected");
    assert_eq!(select, range(0, 3, 5));
    assert!(session.bars_held(&select).is_some());

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

/// Bars with the clef one of them states, so that a copy of them holds it.
fn clefs_in(staff: usize, stated: &[(usize, Clef)]) -> Vec<Measure> {
    let mut bars = numbered(staff);
    for &(at, clef) in stated {
        bars[at].attributes.clef = Some(clef);
    }
    bars
}

fn copy_of(bars: Vec<Measure>, first: usize, last: usize) -> String {
    opened(score_of(vec![bars]))
        .copy_bars(&range(0, first, last))
        .expect("bars are drawn")
}

#[test]
fn paste_carries_a_clef_change_inside() {
    assets_or_skip!();
    // The second bar states bass, and the third changes inside.
    let mut copied = clefs_in(4, &[(1, Clef::BASS)]);
    *copied[2].voices[0].events[0].clef_change_mut() = Some(Clef::ALTO);
    let text = copy_of(copied, 0, 2);

    let mut bars = numbered(7);
    bars[3].attributes.key = Some(Key::Fifths(2));
    bars[3].attributes.key_hidden = true;
    bars[3].attributes.time = Some(TimeSignature::new(4, 4));
    // A clef the copy does not state in this bar goes, and the bar after it
    // reads it.
    bars[4].attributes.clef = Some(Clef::ALTO);
    let mut session = opened(score_of(vec![bars]));
    let before = session.score().clone();

    pasted(&mut session, &range(0, 2, 2), &text);

    let score = session.score();
    assert_eq!(bar(score, 0, 2).attributes, bar(&before, 0, 2).attributes);
    let second = &bar(score, 0, 3).attributes;
    assert_eq!(second.clef, Some(Clef::BASS));
    assert_eq!(second.key, Some(Key::Fifths(2)));
    assert!(second.key_hidden);
    assert_eq!(second.time, Some(TimeSignature::new(4, 4)));
    let third = bar(score, 0, 4);
    assert_eq!(third.attributes.clef, None);
    assert_eq!(events(third)[0].clef_change(), Some(Clef::ALTO));
    // The block ends in the clef the change gave, which the next bar read as
    // well.
    assert_eq!(bar(score, 0, 5), bar(&before, 0, 5));

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn paste_restores_the_clef_after_the_block() {
    assets_or_skip!();
    let ends_in_treble = copy_of(clefs_in(3, &[(0, Clef::BASS), (1, Clef::TREBLE)]), 0, 1);
    let ends_in_bass = copy_of(clefs_in(3, &[(1, Clef::BASS)]), 0, 1);

    // Everything from the first bar is in bass, then the block's own bars.
    let in_bass = || {
        let mut bars = numbered(6);
        bars[0].attributes.clef = Some(Clef::BASS);
        bars
    };
    let mut session = opened(score_of(vec![in_bass()]));
    let before = session.score().clone();

    pasted(&mut session, &range(0, 1, 1), &ends_in_treble);
    let score = session.score();
    // The bar after reads bass as it did.
    assert_eq!(bar(score, 0, 3).attributes.clef, Some(Clef::BASS));
    assert_eq!(bar(score, 0, 4), bar(&before, 0, 4));
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);

    // A block that ends in the clef the next bar read has nothing to restate.
    let edit = session
        .paste_bars(&range(0, 1, 1), &ends_in_bass)
        .expect("the text pastes");
    let writes_clef = |edit: &BarEdit, bar: &Measure| {
        edit.commands.iter().any(|command| {
            matches!(command, otofu_model::Command::SetAttributes { measure, .. } if *measure == bar.id)
        })
    };
    assert!(!writes_clef(&edit, bar(&before, 0, 3)));

    // A bar that states its own clef is left as it is.
    let mut own = in_bass();
    own[3].attributes.clef = Some(Clef::ALTO);
    let mut session = opened(score_of(vec![own]));
    let before = session.score().clone();
    pasted(&mut session, &range(0, 1, 1), &ends_in_treble);
    assert_eq!(bar(session.score(), 0, 3), bar(&before, 0, 3));

    // The replaced bar stated a clef the copy does not: the bar after reads
    // what that clef gave it, though the block now ends in bass.
    let mut stated = in_bass();
    stated[2].attributes.clef = Some(Clef::TREBLE);
    let mut session = opened(score_of(vec![stated]));
    let before = session.score().clone();
    pasted(&mut session, &range(0, 1, 1), &copy_of(numbered(3), 0, 1));
    let score = session.score();
    assert_eq!(bar(score, 0, 2).attributes.clef, None);
    assert_eq!(bar(score, 0, 3).attributes.clef, Some(Clef::TREBLE));
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn paste_ignores_the_opening_clef() {
    assets_or_skip!();
    // The copy opens in bass, and the bar it goes in states alto.
    let text = copy_of(clefs_in(3, &[(0, Clef::BASS)]), 0, 1);
    let clip: serde_json::Value = serde_json::from_str(&text).expect("a clip is JSON");
    let opening = &clip["score"]["parts"][0]["staves"][0]["measures"][0]["attributes"]["clef"];
    assert!(!opening.is_null());

    let mut bars = numbered(5);
    bars[1].attributes.clef = Some(Clef::ALTO);
    let mut session = opened(score_of(vec![bars]));
    let before = session.score().clone();
    pasted(&mut session, &range(0, 1, 1), &text);
    let score = session.score();
    assert_eq!(bar(score, 0, 1).attributes.clef, Some(Clef::ALTO));
    assert_eq!(bar(score, 0, 2).attributes.clef, None);
    // The block ends in the clef the first bar states, as the next bar read.
    assert_eq!(bar(score, 0, 3), bar(&before, 0, 3));
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);

    // Where the bar states none, it is not given the copy's either.
    let mut session = opened(score_of(vec![numbered(5)]));
    let before = session.score().clone();
    pasted(&mut session, &range(0, 1, 1), &text);
    assert_eq!(bar(session.score(), 0, 1).attributes.clef, None);
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

/// A bar of quarter notes in voice 1.
fn quarters(number: u32, pitches: [Pitch; 4]) -> Measure {
    let mut measure = Measure::new(number);
    let mut voice = Voice::new(1);
    for pitch in pitches {
        voice.events.push(Event::Chord(Chord::single(
            pitch,
            Duration::new(NoteValue::Quarter),
        )));
    }
    measure.voices.push(voice);
    measure
}

/// What the first note of each event prints, in order.
fn signs(measure: &Measure) -> Vec<Option<Accidental>> {
    events(measure)
        .into_iter()
        .map(|event| chord_of(event).notes[0].accidental)
        .collect()
}

/// A tie between the first notes of two events, which the accidentals of the
/// bars then read as one note.
fn tie(score: &mut Score, part: usize, from: (usize, usize), to: (usize, usize)) {
    let note = |(bar, event): (usize, usize)| {
        let staff = &score.parts[part].staves[0];
        chord_of(&staff.measures[bar].voices[0].events[event]).notes[0].id
    };
    let curve = Spanner::new(SpannerKind::Tie, note(from), note(to));
    score.parts[part].spanners.push(curve);
    score.assign_ids();
}

/// Writes the printed accidentals of every staff as an editor would have.
fn signed(mut score: Score) -> Score {
    score.assign_ids();
    for part in &mut score.parts {
        let tied: HashSet<Id> = part
            .spanners
            .iter()
            .filter(|curve| curve.kind == SpannerKind::Tie)
            .map(|curve| curve.to)
            .collect();
        for staff in &mut part.staves {
            staff.write_accidentals(&tied);
        }
    }
    score
}

#[test]
fn paste_into_another_key_rewrites_accidentals() {
    assets_or_skip!();
    let f = |alter| Pitch::new(Step::F, alter, 4);
    let g_sharp = Pitch::new(Step::G, 1, 4);
    let c = pitch(Step::C);
    // C major: the second bar's first note is tied from the first bar's last.
    let mut source = score_of(vec![vec![
        quarters(1, [f(1), f(0), f(0), g_sharp]),
        quarters(2, [g_sharp, f(1), f(0), f(1)]),
        quarters(3, [c; 4]),
    ]]);
    tie(&mut source, 0, (0, 3), (1, 0));
    let from = opened(signed(source));
    let [sharp, natural] = [Some(Accidental::Sharp), Some(Accidental::Natural)];
    assert_eq!(
        signs(bar(from.score(), 0, 0)),
        [sharp, natural, None, sharp]
    );
    assert_eq!(
        signs(bar(from.score(), 0, 1)),
        [None, sharp, natural, sharp]
    );

    // G major, with a tie from the last bar of the block into the next bar.
    let target = || {
        let mut bars: Vec<_> = (1..=6).map(|at| quarters(at, [c; 4])).collect();
        bars[0].attributes.key = Some(Key::Fifths(1));
        bars[3].voices[0].events[3] =
            Event::Chord(Chord::single(g_sharp, Duration::new(NoteValue::Quarter)));
        bars[4].voices[0].events[0] = bars[3].voices[0].events[3].clone();
        let mut score = score_of(vec![bars]);
        tie(&mut score, 0, (3, 3), (4, 0));
        opened(signed(score))
    };
    let mut session = target();
    let before = session.score().clone();
    assert_eq!(signs(bar(&before, 0, 4))[0], None);

    let text = from.copy_bars(&range(0, 0, 1)).expect("bars are drawn");
    pasted(&mut session, &range(0, 2, 2), &text);

    // F sharp is in the key now and F natural is not; the tied note prints
    // nothing, as before.
    let score = session.score();
    assert_eq!(signs(bar(score, 0, 2)), [None, natural, None, sharp]);
    assert_eq!(signs(bar(score, 0, 3)), [None, None, natural, sharp]);
    // The bar after the block is left alone but for the tie into it, which
    // went with the replaced bar.
    assert_eq!(score.parts[0].spanners.len(), 1);
    let mut after = signs(bar(&before, 0, 4));
    after[0] = sharp;
    assert_eq!(signs(bar(score, 0, 4)), after);
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);

    // A tie cut at the copy prints its note again.
    let mut session = target();
    let text = from.copy_bars(&range(0, 1, 1)).expect("bars are drawn");
    pasted(&mut session, &range(0, 2, 2), &text);
    assert_eq!(
        signs(bar(session.score(), 0, 2)),
        [sharp, None, natural, sharp]
    );
}

#[test]
fn paste_in_the_same_key_keeps_a_courtesy_accidental() {
    assets_or_skip!();
    let f = pitch(Step::F);
    let g = pitch(Step::G);
    let a = pitch(Step::A);
    // A reminder natural in brackets, in each bar.
    let mut source = score_of(vec![vec![
        quarters(1, [f, f, g, g]),
        quarters(2, [f, g, a, a]),
    ]]);
    for (at, event) in [(0, 1), (1, 1)] {
        let note = &mut source.parts[0].staves[0].measures[at].voices[0].events[event];
        let Event::Chord(chord) = note else {
            unreachable!("the bar holds chords");
        };
        chord.notes[0].accidental = Some(Accidental::Natural);
        chord.notes[0].accidental_parentheses = true;
    }
    let from = opened(source);
    let text = from.copy_bars(&range(0, 0, 1)).expect("bars are drawn");

    // The second bar of the block is in D major, which the copy was not.
    let mut bars: Vec<_> = (1..=5)
        .map(|at| quarters(at, [pitch(Step::C); 4]))
        .collect();
    bars[3].attributes.key = Some(Key::Fifths(2));
    let mut session = opened(score_of(vec![bars]));
    let before = session.score().clone();
    pasted(&mut session, &range(0, 2, 2), &text);

    let score = session.score();
    assert_eq!(shape(bar(score, 0, 2)), shape(bar(from.score(), 0, 0)));
    let natural = Some(Accidental::Natural);
    assert_eq!(signs(bar(score, 0, 2)), [None, natural, None, None]);

    // F is sharp there, so it needs the natural, and the reminder on G is not
    // needed and not kept.
    let rewritten = bar(score, 0, 3);
    assert_eq!(signs(rewritten), [natural, None, None, None]);
    assert!(
        events(rewritten)
            .iter()
            .all(|event| !chord_of(event).notes[0].accidental_parentheses)
    );
    assert_eq!(bar(score, 0, 4), bar(&before, 0, 4));

    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

/// A drum staff read from Finale holds pitched notes, which name lines and not
/// sounds, so a key prints nothing on it.
#[test]
fn paste_on_a_drum_staff_writes_no_accidentals() {
    assets_or_skip!();
    let drums = [Step::F, Step::C, Step::F, Step::C].map(pitch);
    let mut bars: Vec<_> = (1..=4).map(|at| quarters(at, drums)).collect();
    bars[0].attributes.clef = Some(Clef::PERCUSSION);
    bars[2].attributes.key = Some(Key::Fifths(2));
    let mut session = opened(score_of(vec![bars]));
    let before = session.score().clone();
    let text = session.copy_bars(&range(0, 0, 0)).expect("bars are drawn");

    pasted(&mut session, &range(0, 2, 2), &text);

    assert_eq!(shape(bar(session.score(), 0, 2)), shape(bar(&before, 0, 0)));
    assert_eq!(signs(bar(session.score(), 0, 2)), [None; 4]);
}

/// Parts of a flute, a B flat clarinet in D major and a guitar sounding an
/// octave down, each with `bars` bars of quarter notes, the flute's first ones
/// given.
fn transposing(mut flute: Vec<Measure>, bars: usize) -> Score {
    let blank = |key: Option<Key>| {
        let mut staff: Vec<_> = (1..=bars as u32)
            .map(|at| quarters(at, [pitch(Step::C); 4]))
            .collect();
        staff[0].attributes.key = key;
        staff
    };
    let rest = blank(None).split_off(flute.len());
    flute.extend(rest);
    let mut score = score_of(vec![flute, blank(Some(Key::Fifths(2))), blank(None)]);
    score.parts[1].transpose = Some(Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    });
    score.parts[2].transpose = Some(Transpose {
        chromatic: 0,
        diatonic: 0,
        octave_change: -1,
    });
    score
}

/// Two flute bars with a grace, a quarter-tone and an unpitched note.
fn flute_bars() -> Vec<Measure> {
    let at = |step, alter| Pitch::new(step, alter, 4);
    let mut bars = vec![
        quarters(
            1,
            [
                at(Step::C, 0),
                at(Step::F, 1),
                Pitch::new(Step::B, -1, 3),
                at(Step::E, 0),
            ],
        ),
        quarters(
            2,
            [
                Pitch::altered(Step::F, 1, 4),
                at(Step::C, 0),
                at(Step::G, 0),
                at(Step::A, 0),
            ],
        ),
    ];
    let Event::Chord(first) = &mut bars[0].voices[0].events[0] else {
        unreachable!("the bar holds chords");
    };
    first
        .graces
        .push(Grace::single(at(Step::D, 1), NoteValue::Eighth));
    let Event::Chord(drum) = &mut bars[1].voices[0].events[1] else {
        unreachable!("the bar holds chords");
    };
    drum.notes[0] = Note::placed(NotePlacement::Unpitched {
        display: Some((Step::C, 5)),
        sound: None,
    });
    bars
}

/// Every note of a bar, each chord's graces before it.
fn notes_in(measure: &Measure) -> Vec<&Note> {
    events(measure)
        .into_iter()
        .flat_map(|event| {
            let chord = chord_of(event);
            chord
                .graces
                .iter()
                .flat_map(|grace| &grace.notes)
                .chain(&chord.notes)
        })
        .collect()
}

#[test]
fn paste_between_transposing_parts_keeps_the_sound() {
    assets_or_skip!();
    let from = opened(signed(transposing(flute_bars(), 5)));
    let text = from.copy_bars(&range(0, 0, 1)).expect("bars are drawn");
    let mut session = opened(signed(transposing(flute_bars(), 5)));
    let before = session.score().clone();

    for part in [1, 2] {
        pasted(&mut session, &range(part, 2, 2), &text);
        let score = session.score();
        let target = &score.parts[part];
        let source = &from.score().parts[0];
        for nth in 0..2 {
            let then = notes_in(bar(from.score(), 0, nth));
            let now = notes_in(bar(score, part, 2 + nth));
            assert_eq!(then.len(), now.len());
            for (then, now) in then.into_iter().zip(now) {
                match (then.pitch(), now.pitch()) {
                    (Some(then), Some(now)) => {
                        assert_eq!(
                            Transpose::sounding_quarters(target.transpose, now),
                            Transpose::sounding_quarters(source.transpose, then)
                        );
                        // Octave-only: the spelling stays and the octave moves.
                        if part == 2 {
                            assert_eq!(
                                now,
                                Pitch::altered(then.step, then.alter_quarters, then.octave + 1)
                            );
                        }
                    }
                    // A drum is not moved.
                    (None, None) => assert_eq!(then.placement, now.placement),
                    _ => panic!("a note changed from pitched to unpitched"),
                }
            }
        }
        assert_ids_unique(score);

        if part == 1 {
            // D major: the spelling follows the interval, the key decides what
            // is printed. C is natural there, and the grace is E sharp.
            let first = bar(score, part, 2);
            let pitches: Vec<_> = notes_in(first).iter().filter_map(|n| n.pitch()).collect();
            let at = |step, alter, octave| Pitch::new(step, alter, octave);
            assert_eq!(
                pitches,
                [
                    at(Step::E, 1, 4),
                    at(Step::D, 0, 4),
                    at(Step::G, 1, 4),
                    at(Step::C, 0, 4),
                    at(Step::F, 1, 4),
                ]
            );
            let printed: Vec<_> = notes_in(first).iter().map(|note| note.accidental).collect();
            let [sharp, natural] = [Some(Accidental::Sharp), Some(Accidental::Natural)];
            assert_eq!(printed, [sharp, None, sharp, natural, None]);
            // A half-sharp stays a half-sharp, under its sign.
            let half = notes_in(bar(score, part, 3))[0];
            assert_eq!(half.pitch(), Some(Pitch::altered(Step::G, 1, 4)));
            assert_eq!(half.accidental, Some(Accidental::QuarterSharp));
        }

        session.undo().expect("one step undoes it");
        assert_eq!(session.score(), &before);
    }
}

#[test]
fn paste_moves_chord_names() {
    assets_or_skip!();
    let name = |step, alter, bass: Option<(Step, i8)>| {
        mark(
            DirectionKind::Harmony(Harmony {
                root: HarmonyNote { step, alter },
                kind: ChordKind::MajorSeventh,
                text: Some("maj7".to_owned()),
                bass: bass.map(|(step, alter)| HarmonyNote { step, alter }),
                degrees: Vec::new(),
            }),
            Beats::from_integer(0),
        )
    };
    let mut flute = flute_bars();
    // B flat over D, then F sharp.
    flute[0].voices[0].events[0]
        .directions_mut()
        .push(name(Step::B, -1, Some((Step::D, 0))));
    flute[0].voices[0].events[1]
        .directions_mut()
        .push(name(Step::F, 1, None));
    let from = opened(signed(transposing(flute, 5)));
    let text = from.copy_bars(&range(0, 0, 1)).expect("bars are drawn");
    let names = |score: &Score, part: usize, at: usize| -> Vec<Harmony> {
        events(bar(score, part, at))
            .iter()
            .flat_map(|event| event.directions().iter())
            .filter_map(|direction| match &direction.kind {
                DirectionKind::Harmony(harmony) => Some(harmony.clone()),
                _ => None,
            })
            .collect()
    };
    let source = names(from.score(), 0, 0);
    assert_eq!(source.len(), 2);

    let mut session = opened(signed(transposing(flute_bars(), 5)));
    let before = session.score().clone();

    // Up a tone for the clarinet; the quality and the text come along.
    pasted(&mut session, &range(1, 2, 2), &text);
    let moved = names(session.score(), 1, 2);
    let note = |step, alter| HarmonyNote { step, alter };
    assert_eq!(moved[0].root, note(Step::C, 0));
    assert_eq!(moved[0].bass, Some(note(Step::E, 0)));
    assert_eq!(moved[1].root, note(Step::G, 1));
    assert_eq!(moved[1].bass, None);
    assert!(
        moved
            .iter()
            .all(|harmony| harmony.text.as_deref() == Some("maj7"))
    );
    assert!(
        moved
            .iter()
            .all(|harmony| harmony.kind == ChordKind::MajorSeventh)
    );

    // An octave moves no chord name.
    pasted(&mut session, &range(2, 2, 2), &text);
    assert_eq!(names(session.score(), 2, 2), source);

    // And back to the flute, bars and names as they were.
    let clarinet = BarRange {
        from: bar_at(1, 0, 2),
        to: bar_at(1, 0, 3),
        stack: false,
    };
    let back = session.copy_bars(&clarinet).expect("bars are drawn");
    pasted(&mut session, &range(0, 3, 3), &back);
    let score = session.score();
    assert_eq!(names(score, 0, 3), source);
    for nth in 0..2 {
        assert_eq!(
            shape(bar(score, 0, 3 + nth)),
            shape(bar(from.score(), 0, nth))
        );
    }

    for _ in 0..3 {
        session.undo().expect("each paste is one step");
    }
    assert_eq!(session.score(), &before);
}

/// Six bars of a flute whose third and fourth are a B flat clarinet's, in the
/// bass clef to tell the clef of a change from one carried by a paste. Bar `n`
/// sounds one step above bar `n - 1`, from C.
fn switched() -> Score {
    let mut staff: Vec<Measure> = (0..6)
        .map(|at| {
            let sounds = pitch(STEPS[at]);
            let written = match at {
                2 | 3 => sounds.transposed(
                    Transpose {
                        chromatic: 2,
                        diatonic: 1,
                        octave_change: 0,
                    },
                    &Key::Fifths(2),
                ),
                _ => sounds,
            };
            quarters(at as u32 + 1, [written; 4])
        })
        .collect();
    staff[0].attributes.key = Some(Key::C_MAJOR);
    staff[2].attributes.switch = Some(InstrumentSwitch {
        instrument: Some(Instrument::ClarinetBFlat),
        transpose: Instrument::ClarinetBFlat.row().transpose,
        short: None,
    });
    staff[2].attributes.key = Some(Key::Fifths(2));
    staff[2].attributes.clef = Some(Clef::BASS);
    staff[4].attributes.switch = Some(InstrumentSwitch {
        instrument: Some(Instrument::Flute),
        transpose: None,
        short: None,
    });
    staff[4].attributes.key = Some(Key::C_MAJOR);
    staff[4].attributes.clef = Some(Clef::TREBLE);
    let mut score = score_of(vec![staff]);
    score.parts[0].instrument = Some(Instrument::Flute);
    score
}

/// The keys each bar of the first part sounds.
fn sounding(score: &Score) -> Vec<Vec<i32>> {
    let part = &score.parts[0];
    part.staves[0]
        .measures
        .iter()
        .zip(part.transposes())
        .map(|(measure, transpose)| {
            notes_in(measure)
                .iter()
                .filter_map(|note| note.pitch())
                .map(|pitch| Transpose::sounding_quarters(transpose, pitch))
                .collect()
        })
        .collect()
}

#[test]
fn paste_over_a_switch_keeps_the_sound() {
    assets_or_skip!();
    let from = opened(switched());
    let was = sounding(from.score());
    // Bars that start inside the clarinet's and end past them, and bars that
    // hold the change.
    for (first, last) in [(3, 4), (1, 2)] {
        let text = from
            .copy_bars(&range(0, first, last))
            .expect("bars are drawn");
        // Over one instrument, over the other, over each change, and past the
        // end.
        for at in [0, 1, 2, 3, 5] {
            let mut session = opened(switched());
            let before = session.score().clone();
            pasted(&mut session, &range(0, at, at), &text);

            let now = sounding(session.score());
            assert_eq!(
                now[at..at + 2],
                was[first..=last],
                "{first}..={last} at {at}"
            );
            assert_eq!(lint(session.score()), Vec::new());
            session.undo().expect("one step undoes it");
            assert_eq!(session.score(), &before);
        }
    }
}

#[test]
fn paste_over_a_switch_leaves_it_there() {
    assets_or_skip!();
    let from = opened(switched());
    let text = from.copy_bars(&range(0, 0, 3)).expect("bars are drawn");
    let mut session = opened(switched());
    let measures = |score: &Score| score.parts[0].staves[0].measures.clone();
    let before = measures(session.score());

    pasted(&mut session, &range(0, 1, 1), &text);

    for (at, (now, was)) in measures(session.score()).iter().zip(&before).enumerate() {
        assert_eq!(now.attributes.switch, was.attributes.switch, "bar {at}");
        // The clef a change states is its instrument's.
        if was.attributes.switch.is_some() {
            assert_eq!(now.attributes.clef, was.attributes.clef, "bar {at}");
        }
    }
    let now = sounding(session.score());
    assert_eq!(now[1..5], sounding(from.score())[0..4]);
    assert_eq!(now[5], sounding(from.score())[5]);
}

#[test]
fn paste_over_a_switch_drops_a_tie_a_file_had_over_it() {
    assets_or_skip!();
    let written = pitch(Step::C);
    let mut score = score_of(vec![vec![
        quarters(1, [written; 4]),
        quarters(2, [written; 4]),
    ]]);
    score.parts[0].staves[0].measures[1].attributes.switch = Some(InstrumentSwitch {
        instrument: Some(Instrument::Piccolo),
        transpose: Instrument::Piccolo.row().transpose,
        short: None,
    });
    // From the last note of the flute to the first of the piccolo, which is
    // written alike and sounds an octave higher.
    tie(&mut score, 0, (0, 3), (1, 0));
    let mut session = opened(score);
    let heard = sounding(session.score());
    let text = session.copy_bars(&range(0, 0, 1)).expect("bars are drawn");

    pasted(&mut session, &range(0, 0, 0), &text);

    assert_eq!(sounding(session.score()), heard);
    assert_eq!(session.score().parts[0].spanners, []);
}

#[test]
fn paste_does_not_move_notes_between_drums_and_pitches() {
    assets_or_skip!();
    // Six bars of a flute whose third and fourth are of drums, the third with
    // a drum and the fourth empty.
    let drummed = || {
        let mut score = switched();
        let measures = &mut score.parts[0].staves[0].measures;
        measures[2].attributes.switch = Some(InstrumentSwitch {
            instrument: Some(Instrument::DrumSet),
            transpose: None,
            short: None,
        });
        measures[2].attributes.clef = Some(Clef::PERCUSSION);
        measures[2].attributes.key = Some(Key::C_MAJOR);
        measures[2].attributes.key_hidden = true;
        for note in &mut measures[2].voices[0].events {
            let Event::Chord(chord) = note else {
                unreachable!("a note");
            };
            chord.notes[0].placement = NotePlacement::Unpitched {
                display: Some((Step::C, 5)),
                sound: Some(38),
            };
        }
        measures[3].voices[0].events = vec![Event::Rest(Rest::new(Duration::Measure))];
        score
    };
    let from = opened(drummed());
    let copied = |first, last| {
        from.copy_bars(&range(0, first, last))
            .expect("bars are drawn")
    };
    let session = opened(drummed());
    let refused = |at: usize, text: &str| {
        let done = session.paste_bars(&range(0, at, at), text);
        assert_eq!(done.err(), Some(BarRefusal::Drums), "at {at}");
    };
    // A pitched bar onto the drums, a drum bar onto pitches, and a block that
    // would end up shifted against the change.
    refused(2, &copied(0, 0));
    refused(3, &copied(1, 1));
    refused(0, &copied(2, 2));
    refused(1, &copied(2, 3));

    // Drums onto drums, and empty bars across the change either way.
    let drum_bars = |score: &Score| score.parts[0].staves[0].drum_bars();
    let wanted = [false, false, true, true, false, false];
    for (at, text) in [
        (3, copied(2, 2)),
        (3, copied(3, 3)),
        (2, copied(2, 3)),
        (1, copied(3, 3)),
    ] {
        let mut session = opened(drummed());
        // Over a pitched bar the empty one empties it.
        pasted(&mut session, &range(0, at, at), &text);
        assert_eq!(drum_bars(session.score()), wanted, "at {at}");
        assert_eq!(lint(session.score()), Vec::new());
    }
}

/// A flute over a drum set, two bars each, and `empty` for drum bars of rests.
fn flute_and_drums(empty: bool) -> Score {
    let mut drums = numbered(2);
    drums[0].attributes.clef = Some(Clef::PERCUSSION);
    for measure in &mut drums {
        for event in &mut measure.voices[0].events {
            match event {
                _ if empty => *event = Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))),
                Event::Chord(chord) => {
                    chord.notes[0].placement = NotePlacement::Unpitched {
                        display: Some((Step::C, 5)),
                        sound: Some(38),
                    };
                }
                Event::Rest(_) => {}
            }
        }
    }
    score_of(vec![numbered(2), drums])
}

#[test]
fn paste_does_not_turn_a_part_into_drums_or_out_of_them() {
    assets_or_skip!();
    let session = opened(flute_and_drums(false));
    let copied = |part| {
        session
            .copy_bars(&range(part, 0, 0))
            .expect("bars are drawn")
    };
    for (from, to) in [(0, 1), (1, 0)] {
        let done = session.paste_bars(&range(to, 0, 0), &copied(from));
        assert_eq!(done.err(), Some(BarRefusal::Drums), "{from} onto {to}");
    }

    // Each onto its own kind.
    for part in [0, 1] {
        let mut session = opened(flute_and_drums(false));
        let before = shape(bar(session.score(), part, 0));
        pasted(&mut session, &range(part, 1, 1), &copied(part));
        assert_eq!(shape(bar(session.score(), part, 1)), before);
    }
}

#[test]
fn paste_of_empty_pitched_bars_leaves_drum_bars_drums() {
    assets_or_skip!();
    // A clef of the copy, at a barline or inside a bar, would otherwise end
    // the drums.
    let mut rests = clefs_in(2, &[(1, Clef::BASS)]);
    let half = || Event::Rest(Rest::new(Duration::new(NoteValue::Half)));
    for measure in &mut rests {
        measure.voices[0].events = vec![half(), half()];
    }
    rests[0].voices[0].events[1]
        .clef_change_mut()
        .replace(Clef::ALTO);
    let text = copy_of(rests, 0, 1);
    let mut session = opened(flute_and_drums(true));
    let before = session.score().clone();

    pasted(&mut session, &range(1, 0, 0), &text);

    let staff = &session.score().parts[1].staves[0];
    assert_eq!(staff.drum_bars(), [true, true]);
    assert!(!staff.turns_drums());
    assert_eq!(lint(session.score()), Vec::new());
    session.undo().expect("one step undoes it");
    assert_eq!(session.score(), &before);
}

#[test]
fn paste_takes_the_style_with_the_bars() {
    assets_or_skip!();
    let mut bars = numbered(4);
    bars[0].style = Some(BarStyle::Slashes);
    bars[3].style = Some(BarStyle::Rhythm);
    let mut session = opened(score_of(vec![bars]));
    // A styled bar and a plain one, over a plain bar and a styled one.
    let text = session.copy_bars(&range(0, 0, 1)).expect("bars are drawn");

    pasted(&mut session, &range(0, 2, 2), &text);

    let styles = [2, 3].map(|at| bar(session.score(), 0, at).style);
    assert_eq!(styles, [Some(BarStyle::Slashes), None]);
}

#[test]
fn a_moved_rest_keeps_its_place_only_under_the_clef_it_was_copied_in() {
    assets_or_skip!();
    let mut bars = numbered(2);
    bars[0].voices[0].events = vec![Event::Rest(Rest {
        position: Some((Step::D, 5)),
        ..Rest::new(Duration::Measure)
    })];
    let mut low = numbered(2);
    low[0].attributes.clef = Some(Clef::BASS);
    let mut session = opened(score_of(vec![bars, low]));
    let text = session.copy_bars(&range(0, 0, 0)).expect("bars are drawn");

    pasted(&mut session, &range(0, 1, 1), &text);
    pasted(&mut session, &range(1, 1, 1), &text);

    let position = |part| {
        let Event::Rest(rest) = events(bar(session.score(), part, 1))[0] else {
            panic!("a rest")
        };
        rest.position
    };
    assert_eq!(position(0), Some((Step::D, 5)));
    assert_eq!(position(1), None);
}
