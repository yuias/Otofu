use otofu_model::{
    Beats, Chord, Clef, Direction, DirectionKind, Duration, Event, Id, Instrument,
    InstrumentSwitch, Measure, NotePlacement, NoteValue, Part, Pitch, Score, Spanner, SpannerKind,
    Staff, Step, Voice,
};
use otofu_playback::{
    Key, PPQ, Performance, Seat, perform, played_order, seat_parts, seats, sound_of,
};

/// A bar of four quarter notes, all of one bar long.
const BAR: u64 = 4 * PPQ;

fn bar() -> Measure {
    let mut voice = Voice::new(1);
    voice.events = (0..4)
        .map(|_| {
            Event::Chord(Chord::single(
                Pitch::new(Step::C, 0, 5),
                Duration::new(NoteValue::Quarter),
            ))
        })
        .collect();
    let mut measure = Measure::default();
    measure.voices.push(voice);
    measure
}

/// A part of `bars` bars for `instrument`, with a change before each bar of
/// `changes`.
fn part(instrument: Instrument, bars: usize, changes: &[(usize, Option<Instrument>)]) -> Part {
    let mut measures: Vec<Measure> = (0..bars).map(|_| bar()).collect();
    for &(at, instrument) in changes {
        measures[at].attributes.switch = Some(InstrumentSwitch {
            instrument,
            ..InstrumentSwitch::default()
        });
    }
    Part {
        instrument: Some(instrument),
        staves: vec![Staff::new(measures)],
        ..Part::default()
    }
}

fn score(parts: Vec<Part>) -> Score {
    let mut score = Score {
        parts,
        ..Score::default()
    };
    score.assign_ids();
    score
}

fn play(score: &Score) -> Performance {
    perform(score, &played_order(score))
}

fn seat(part: usize, program: u8) -> Seat {
    Seat { part, program }
}

fn id_at(score: &Score, part: usize, measure: usize, event: usize) -> Id {
    match &score.parts[part].staves[0].measures[measure].voices[0].events[event] {
        Event::Chord(chord) => chord.notes[0].id,
        other => panic!("not a chord: {other:?}"),
    }
}

/// The seats of the notes of the part at `part`, one for each played bar.
fn by_bar(score: &Score, performance: &Performance, part: usize) -> Vec<usize> {
    let parts = seat_parts(score);
    performance
        .bars
        .iter()
        .map(|bar| {
            let mut found: Vec<usize> = performance
                .notes
                .iter()
                .filter(|note| parts[note.seat] == part)
                .filter(|note| (bar.start..bar.start + bar.length).contains(&note.start))
                .map(|note| note.seat)
                .collect();
            found.dedup();
            assert_eq!(found.len(), 1, "one seat to a bar: {found:?}");
            found[0]
        })
        .collect()
}

#[test]
fn seat_numbers_are_the_parts_without_a_switch() {
    let score = score(vec![
        part(Instrument::Flute, 2, &[]),
        part(Instrument::Cello, 2, &[]),
    ]);
    assert_eq!(seats(&score), [seat(0, 73), seat(1, 42)]);
    assert_eq!(seat_parts(&score), [0, 1]);
    let performance = play(&score);
    assert_eq!(by_bar(&score, &performance, 0), [0, 0]);
    assert_eq!(by_bar(&score, &performance, 1), [1, 1]);
}

#[test]
fn seat_of_a_switch_comes_after_the_parts() {
    let score = score(vec![
        part(
            Instrument::Flute,
            4,
            &[(1, Some(Instrument::Piccolo)), (3, Some(Instrument::Flute))],
        ),
        part(Instrument::Cello, 4, &[(2, Some(Instrument::Violin))]),
    ]);
    assert_eq!(
        seats(&score),
        [seat(0, 73), seat(1, 42), seat(0, 72), seat(1, 40)]
    );
    assert_eq!(seat_parts(&score), [0, 1, 0, 1]);
    let performance = play(&score);
    for (part, wanted) in [(0, [0, 2, 2, 0]), (1, [1, 1, 3, 3])] {
        assert_eq!(by_bar(&score, &performance, part), wanted);
        for (measure, seat) in wanted.into_iter().enumerate() {
            let heard = sound_of(&score, id_at(&score, part, measure, 0));
            assert_eq!(heard.map(|(seat, _)| seat), Some(seat), "bar {measure}");
        }
    }
}

#[test]
fn seat_is_shared_on_coming_back() {
    // An alto flute has the flute's program, and so needs no seat of its own.
    let score = score(vec![part(
        Instrument::Flute,
        5,
        &[
            (1, Some(Instrument::Piccolo)),
            (2, Some(Instrument::Flute)),
            (3, Some(Instrument::Piccolo)),
            (4, Some(Instrument::AltoFlute)),
        ],
    )]);
    assert_eq!(seats(&score), [seat(0, 73), seat(0, 72)]);
    assert_eq!(by_bar(&score, &play(&score), 0), [0, 1, 0, 1, 0]);
}

#[test]
fn seat_of_an_unknown_instrument_is_the_parts() {
    // Nothing tells what plays the second bar, and the third has no program.
    let mut unnamed = part(
        Instrument::Flute,
        3,
        &[(1, None), (2, Some(Instrument::Percussion))],
    );
    unnamed.name = Some("Melody".into());
    let score = score(vec![unnamed]);
    assert_eq!(seats(&score), [seat(0, 73)]);
    assert_eq!(by_bar(&score, &play(&score), 0), [0, 0, 0]);
}

#[test]
fn seat_of_drums_is_the_parts_and_their_notes_are_drums() {
    let mut timpani = part(
        Instrument::Timpani,
        3,
        &[
            (1, Some(Instrument::DrumSet)),
            (2, Some(Instrument::Timpani)),
        ],
    );
    let measures = &mut timpani.staves[0].measures;
    measures[1].attributes.clef = Some(Clef::PERCUSSION);
    measures[2].attributes.clef = Some(Clef::BASS);
    for event in &mut measures[1].voices[0].events {
        let Event::Chord(chord) = event else {
            unreachable!("a note");
        };
        chord.notes[0].placement = NotePlacement::Unpitched {
            display: Some((Step::C, 5)),
            sound: Some(38),
        };
    }
    let score = score(vec![timpani]);
    assert_eq!(seats(&score), [seat(0, 47)]);
    let performance = play(&score);
    assert_eq!(by_bar(&score, &performance, 0), [0, 0, 0]);
    let keys: Vec<Key> = performance.notes.iter().map(|note| note.key).collect();
    let pitch = [Key::Pitch(72); 4];
    assert_eq!(keys, [pitch, [Key::Drum(38); 4], pitch].concat());
}

#[test]
fn seat_follows_the_written_bar_in_any_order() {
    let score = score(vec![part(
        Instrument::Flute,
        3,
        &[(1, Some(Instrument::Piccolo)), (2, Some(Instrument::Flute))],
    )]);
    // A start inside the stretch, and a repeat that goes back over the change.
    assert_eq!(by_bar(&score, &perform(&score, &[1]), 0), [1]);
    assert_eq!(
        by_bar(&score, &perform(&score, &[0, 1, 0, 1, 2]), 0),
        [0, 1, 0, 1, 0]
    );
}

#[test]
fn seat_tie_does_not_join_over_a_change() {
    for (instrument, notes) in [
        (Instrument::Piccolo, 8),
        // The same program, so one seat plays both and the tie holds.
        (Instrument::AltoFlute, 7),
    ] {
        let mut score = score(vec![part(Instrument::Flute, 2, &[(1, Some(instrument))])]);
        let tie = Spanner::new(
            SpannerKind::Tie,
            id_at(&score, 0, 0, 3),
            id_at(&score, 0, 1, 0),
        );
        score.parts[0].spanners.push(tie);
        assert_eq!(play(&score).notes.len(), notes, "{instrument:?}");
    }
}

#[test]
fn seat_pedal_is_on_every_seat() {
    let mut flute = part(Instrument::Flute, 3, &[(1, Some(Instrument::Piccolo))]);
    let mut cello = part(Instrument::Cello, 3, &[]);
    for (part, up) in [(&mut flute, 2), (&mut cello, 1)] {
        let measures = &mut part.staves[0].measures;
        for (measure, kind) in [
            (0, DirectionKind::PedalDown { line: false }),
            (up, DirectionKind::PedalUp),
        ] {
            measures[measure].voices[0].events[0]
                .directions_mut()
                .push(Direction {
                    kind,
                    placement: None,
                    source_height: None,
                    offset: Beats::default(),
                    shift: 0,
                    align: None,
                });
        }
    }
    let score = score(vec![flute, cello]);
    let pedals: Vec<(usize, u64, u64)> = play(&score)
        .pedals
        .iter()
        .map(|pedal| (pedal.seat, pedal.start, pedal.end))
        .collect();
    assert_eq!(pedals, [(0, 0, 2 * BAR), (2, 0, 2 * BAR), (1, 0, BAR)]);
}
