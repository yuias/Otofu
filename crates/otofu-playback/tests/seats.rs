use otofu_model::{
    Beats, Chord, Clef, Direction, DirectionKind, Duration, Event, Grace, Id, Instrument,
    InstrumentSwitch, Measure, NotePlacement, NoteValue, Part, Pitch, Score, Spanner, SpannerKind,
    Staff, Step, Transpose, Voice,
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

/// A seat of the part's own program.
fn seat(part: usize, program: u8) -> Seat {
    Seat {
        part,
        program,
        raised: false,
        own: true,
    }
}

/// A seat of a program the part changes to.
fn further(part: usize, program: u8) -> Seat {
    Seat {
        own: false,
        ..seat(part, program)
    }
}

/// The seat tuned a quarter tone up of the same sound.
fn raised(seat: Seat) -> Seat {
    Seat {
        raised: true,
        ..seat
    }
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
        [seat(0, 73), seat(1, 42), further(0, 72), further(1, 40)]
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
    assert_eq!(seats(&score), [seat(0, 73), further(0, 72)]);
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

/// Writes the note at a place as `pitch`.
fn write(score: &mut Score, (part, measure, event): (usize, usize, usize), pitch: Pitch) {
    match &mut score.parts[part].staves[0].measures[measure].voices[0].events[event] {
        Event::Chord(chord) => chord.notes[0].placement = NotePlacement::Pitched(pitch),
        other => panic!("not a chord: {other:?}"),
    }
}

/// A pitch `quarters` quarter tones from the step.
fn quarter(step: Step, quarters: i8, octave: i8) -> Pitch {
    Pitch {
        alter_quarters: quarters,
        ..Pitch::new(step, 0, octave)
    }
}

fn tie(score: &mut Score, from: (usize, usize, usize), to: (usize, usize, usize)) {
    let tie = Spanner::new(
        SpannerKind::Tie,
        id_at(score, from.0, from.1, from.2),
        id_at(score, to.0, to.1, to.2),
    );
    score.parts[from.0].spanners.push(tie);
}

#[test]
fn quarter_tones_have_a_seat_after_the_others() {
    let mut score = score(vec![
        part(
            Instrument::Flute,
            3,
            &[(1, Some(Instrument::Piccolo)), (2, Some(Instrument::Flute))],
        ),
        part(Instrument::Cello, 3, &[]),
        part(Instrument::Violin, 3, &[]),
    ]);
    // The piccolo's comes first in the music, and still after the flute's.
    write(&mut score, (0, 1, 0), quarter(Step::C, 1, 5));
    write(&mut score, (0, 2, 0), quarter(Step::C, 1, 5));
    write(&mut score, (1, 1, 0), quarter(Step::C, -1, 3));
    assert_eq!(
        seats(&score),
        [
            seat(0, 73),
            seat(1, 42),
            seat(2, 40),
            further(0, 72),
            raised(seat(0, 73)),
            raised(further(0, 72)),
            raised(seat(1, 42)),
        ]
    );
    assert_eq!(seat_parts(&score), [0, 1, 2, 0, 0, 0, 1]);
    let performance = play(&score);
    let seat_of = |part, measure| {
        let id = id_at(&score, part, measure, 0);
        let note = performance.notes.iter().find(|note| note.id == id);
        let seat = note.expect("it is played").seat;
        assert_eq!(sound_of(&score, id).map(|(seat, _)| seat), Some(seat));
        seat
    };
    assert_eq!([seat_of(0, 0), seat_of(0, 1), seat_of(0, 2)], [0, 5, 4]);
    assert_eq!([seat_of(1, 0), seat_of(1, 1), seat_of(1, 2)], [1, 6, 1]);
}

#[test]
fn quarter_flat_is_the_key_below_raised() {
    let mut score = score(vec![
        part(Instrument::Flute, 1, &[]),
        part(Instrument::ClarinetBFlat, 1, &[]),
    ]);
    // In B♭: written a whole tone above what sounds.
    score.parts[1].transpose = Some(Transpose {
        diatonic: -1,
        chromatic: -2,
        ..Transpose::default()
    });
    write(&mut score, (0, 0, 0), quarter(Step::C, -1, 5));
    write(&mut score, (1, 0, 0), quarter(Step::C, -1, 5));
    let id = id_at(&score, 0, 0, 0);
    assert_eq!(sound_of(&score, id), Some((2, Key::Pitch(71))));
    let id = id_at(&score, 1, 0, 0);
    assert_eq!(sound_of(&score, id), Some((3, Key::Pitch(69))));
    let played: Vec<(usize, Key)> = play(&score)
        .notes
        .iter()
        .filter(|note| note.start == 0)
        .map(|note| (note.seat, note.key))
        .collect();
    assert_eq!(played, [(2, Key::Pitch(71)), (3, Key::Pitch(69))]);

    // The ends of the MIDI range: a quarter tone above the highest key is
    // played, one below the lowest is not, as there is no key under it.
    let mut ends = self::score(vec![part(Instrument::Flute, 1, &[])]);
    for (event, pitch) in [
        quarter(Step::C, -1, -1),
        quarter(Step::G, 3, 9),
        quarter(Step::C, 1, -1),
        quarter(Step::G, 1, 9),
    ]
    .into_iter()
    .enumerate()
    {
        write(&mut ends, (0, 0, event), pitch);
    }
    let sounded: Vec<_> = (0..4)
        .map(|event| sound_of(&ends, id_at(&ends, 0, 0, event)))
        .collect();
    assert_eq!(
        sounded,
        [
            None,
            None,
            Some((1, Key::Pitch(0))),
            Some((1, Key::Pitch(127)))
        ]
    );
    assert_eq!(play(&ends).notes.len(), 2);
    // A quarter tone that cannot sound needs no seat.
    write(&mut ends, (0, 0, 2), Pitch::new(Step::C, 0, 4));
    write(&mut ends, (0, 0, 3), Pitch::new(Step::C, 0, 4));
    assert_eq!(seats(&ends), [seat(0, 73)]);
}

#[test]
fn quarter_tones_under_a_switch_have_its_program() {
    let mut piccolo = score(vec![part(
        Instrument::Flute,
        2,
        &[(1, Some(Instrument::Piccolo))],
    )]);
    write(&mut piccolo, (0, 1, 0), quarter(Step::C, 1, 5));
    assert_eq!(
        seats(&piccolo),
        [seat(0, 73), further(0, 72), raised(further(0, 72))]
    );

    // A grace note alone needs the seat, and one of a silent cue does not.
    let mut graced = score(vec![part(Instrument::Flute, 1, &[])]);
    let Event::Chord(chord) = &mut graced.parts[0].staves[0].measures[0].voices[0].events[1] else {
        unreachable!("a note");
    };
    chord
        .graces
        .push(Grace::single(quarter(Step::D, 1, 5), NoteValue::Eighth));
    graced.assign_ids();
    assert_eq!(seats(&graced), [seat(0, 73), raised(seat(0, 73))]);
    let found: Vec<(usize, Key)> = play(&graced)
        .notes
        .iter()
        .filter(|note| note.seat == 1)
        .map(|note| (note.seat, note.key))
        .collect();
    assert_eq!(found, [(1, Key::Pitch(74))]);
    let Event::Chord(chord) = &mut graced.parts[0].staves[0].measures[0].voices[0].events[1] else {
        unreachable!("a note");
    };
    chord.cue = true;
    assert_eq!(seats(&graced), [seat(0, 73)]);

    // Drums for a bar: a pitched note under the percussion clef is a drum,
    // which has no tuning.
    let mut drums = score(vec![part(
        Instrument::Timpani,
        3,
        &[
            (1, Some(Instrument::DrumSet)),
            (2, Some(Instrument::Timpani)),
        ],
    )]);
    let measures = &mut drums.parts[0].staves[0].measures;
    measures[1].attributes.clef = Some(Clef::PERCUSSION);
    measures[2].attributes.clef = Some(Clef::BASS);
    write(&mut drums, (0, 1, 0), quarter(Step::C, 1, 5));
    assert_eq!(seats(&drums), [seat(0, 47)]);
    write(&mut drums, (0, 2, 0), quarter(Step::C, 1, 3));
    assert_eq!(seats(&drums), [seat(0, 47), raised(seat(0, 47))]);
    // Another sound, drums and back, with a quarter tone in each stretch.
    let mut all = score(vec![part(
        Instrument::Flute,
        4,
        &[
            (1, Some(Instrument::Piccolo)),
            (2, Some(Instrument::DrumSet)),
            (3, Some(Instrument::Flute)),
        ],
    )]);
    let measures = &mut all.parts[0].staves[0].measures;
    measures[2].attributes.clef = Some(Clef::PERCUSSION);
    measures[3].attributes.clef = Some(Clef::TREBLE);
    for measure in 0..4 {
        write(&mut all, (0, measure, 0), quarter(Step::C, 1, 5));
    }
    assert_eq!(
        seats(&all),
        [
            seat(0, 73),
            further(0, 72),
            raised(seat(0, 73)),
            raised(further(0, 72))
        ]
    );
    let first: Vec<(usize, bool)> = play(&all)
        .notes
        .iter()
        .filter(|note| note.start % BAR == 0)
        .map(|note| (note.seat, matches!(note.key, Key::Drum(_))))
        .collect();
    assert_eq!(first, [(2, false), (3, false), (0, true), (2, false)]);
}

#[test]
fn quarter_tones_leave_the_other_seats_as_they_are() {
    let plain = score(vec![
        part(Instrument::Flute, 3, &[(1, Some(Instrument::Piccolo))]),
        part(Instrument::Cello, 3, &[(2, Some(Instrument::Violin))]),
    ]);
    let mut tuned = plain.clone();
    write(&mut tuned, (0, 0, 0), quarter(Step::C, 1, 5));
    let without: Vec<Seat> = seats(&tuned)
        .into_iter()
        .filter(|seat| !seat.raised)
        .collect();
    assert_eq!(without, seats(&plain));
    assert_eq!(seats(&tuned).len(), seats(&plain).len() + 1);

    // Every other note keeps its key, and its seat but for the number: the
    // flute's raised seat stands before the cello's further one.
    let (before, after) = (play(&plain), play(&tuned));
    let seats_before = seats(&plain);
    let seats_after = seats(&tuned);
    let first = id_at(&tuned, 0, 0, 0);
    assert_eq!(before.notes.len(), after.notes.len());
    for (before, after) in before.notes.iter().zip(&after.notes) {
        if after.id == first {
            continue;
        }
        assert_eq!(
            (before.key, seats_before[before.seat]),
            (after.key, seats_after[after.seat])
        );
        assert_eq!((before.start, before.length), (after.start, after.length));
    }
}

#[test]
fn quarter_tie_is_one_note() {
    let lengths = |from: Pitch, to: Pitch| {
        // Over the barline.
        let mut score = score(vec![part(Instrument::Flute, 2, &[])]);
        write(&mut score, (0, 0, 3), from);
        write(&mut score, (0, 1, 0), to);
        tie(&mut score, (0, 0, 3), (0, 1, 0));
        let id = id_at(&score, 0, 0, 3);
        let performance = play(&score);
        let note = performance.notes.iter().find(|note| note.id == id);
        (performance.notes.len(), note.map(|note| note.length))
    };
    let joined = (7, Some(PPQ + PPQ * 95 / 100));
    let apart = (8, Some(PPQ * 95 / 100));
    let up = quarter(Step::C, 1, 5);
    assert_eq!(lengths(up, up), joined);
    // Three quarters above C is a quarter below D.
    assert_eq!(
        lengths(quarter(Step::C, 3, 5), quarter(Step::D, -1, 5)),
        joined
    );
    // The same key on the other seat is another pitch.
    assert_eq!(lengths(up, Pitch::new(Step::C, 0, 5)), apart);

    // Inside a bar.
    let mut score = score(vec![part(Instrument::Flute, 1, &[])]);
    write(&mut score, (0, 0, 0), up);
    write(&mut score, (0, 0, 1), up);
    tie(&mut score, (0, 0, 0), (0, 0, 1));
    assert_eq!(play(&score).notes.len(), 3);
}

#[test]
fn quarter_tone_seat_has_the_pedal() {
    let mut flute = part(Instrument::Flute, 3, &[]);
    for (measure, kind) in [
        (0, DirectionKind::PedalDown { line: false }),
        (2, DirectionKind::PedalUp),
    ] {
        flute.staves[0].measures[measure].voices[0].events[0]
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
    let mut score = score(vec![flute, part(Instrument::Cello, 3, &[])]);
    write(&mut score, (0, 1, 0), quarter(Step::C, 1, 5));
    let pedals: Vec<(usize, u64, u64)> = play(&score)
        .pedals
        .iter()
        .map(|pedal| (pedal.seat, pedal.start, pedal.end))
        .collect();
    assert_eq!(pedals, [(0, 0, 2 * BAR), (2, 0, 2 * BAR)]);
}
