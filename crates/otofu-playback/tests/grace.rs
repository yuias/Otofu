//! Grace notes sound just ahead of the beat, in the time of what stands before
//! them in their voice.

use otofu_model::{
    Arpeggio, Articulation, Barline, Beats, BreathShape, CaesuraShape, Chord, Clef, Direction,
    DirectionKind, Duration, Event, Fermata, FermataShape, Grace, Id, Measure, Note, NotePlacement,
    NoteValue, Part, Pitch, Rest, Score, Spanner, SpannerKind, Staff, Step, Voice,
};
use otofu_playback::{Key, Moment, PPQ, Performance, Tick, perform, played_order};

const QUARTER: Tick = PPQ;
const HALF: Tick = 2 * PPQ;
const BAR: Tick = 4 * PPQ;
/// What a grace chord lasts where there is room: a 32nd note.
const GRACE: Tick = PPQ / 8;

const A4: Key = Key::Pitch(69);
const B4: Key = Key::Pitch(71);
const C5: Key = Key::Pitch(72);
const D5: Key = Key::Pitch(74);
const E4: Key = Key::Pitch(64);
const E5: Key = Key::Pitch(76);
const G5: Key = Key::Pitch(79);

fn value(value: NoteValue) -> Duration {
    Duration::new(value)
}

fn sixteenth() -> Duration {
    value(NoteValue::Sixteenth)
}

fn eighth() -> Duration {
    value(NoteValue::Eighth)
}

fn quarter() -> Duration {
    value(NoteValue::Quarter)
}

fn half() -> Duration {
    value(NoteValue::Half)
}

fn whole() -> Duration {
    value(NoteValue::Whole)
}

fn pitch(step: Step, octave: i8) -> Pitch {
    Pitch::new(step, 0, octave)
}

fn chord(step: Step, octave: i8, duration: Duration) -> Chord {
    Chord::single(pitch(step, octave), duration)
}

fn note(step: Step, octave: i8, duration: Duration) -> Event {
    Event::Chord(chord(step, octave, duration))
}

fn rest(duration: Duration) -> Event {
    Event::Rest(Rest::new(duration))
}

fn grace(step: Step, octave: i8) -> Grace {
    Grace::single(pitch(step, octave), NoteValue::Eighth)
}

/// A C5 with `count` grace notes on D5.
fn graced_chord(duration: Duration, count: usize) -> Chord {
    let mut chord = chord(Step::C, 5, duration);
    chord.graces = (0..count).map(|_| grace(Step::D, 5)).collect();
    chord
}

fn graced(duration: Duration) -> Event {
    Event::Chord(graced_chord(duration, 1))
}

fn marked(mut chord: Chord, mark: Articulation) -> Event {
    chord.articulations.push(mark);
    Event::Chord(chord)
}

fn fermata(mut event: Event) -> Event {
    let held = Some(Fermata {
        shape: FermataShape::Normal,
        placement: None,
    });
    match &mut event {
        Event::Chord(chord) => chord.fermata = held,
        Event::Rest(rest) => rest.fermata = held,
    }
    event
}

/// A bar of the given voices, numbered from 1 in the order given. An empty
/// voice is left out.
fn bar(voices: Vec<Vec<Event>>) -> Measure {
    let mut measure = Measure::default();
    for (index, events) in voices.into_iter().enumerate() {
        if events.is_empty() {
            continue;
        }
        let mut voice = Voice::new(index as u8 + 1);
        voice.events = events;
        measure.voices.push(voice);
    }
    measure
}

fn line(events: Vec<Event>) -> Measure {
    bar(vec![events])
}

fn score(parts: Vec<Vec<Vec<Measure>>>) -> Score {
    let mut score = Score {
        parts: parts
            .into_iter()
            .map(|staves| Part {
                staves: staves.into_iter().map(Staff::new).collect(),
                ..Part::default()
            })
            .collect(),
        ..Score::default()
    };
    score.assign_ids();
    score
}

fn one_staff(measures: Vec<Measure>) -> Score {
    score(vec![vec![measures]])
}

fn chord_at(score: &Score, measure: usize, event: usize) -> &Chord {
    match &score.parts[0].staves[0].measures[measure].voices[0].events[event] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("not a chord"),
    }
}

fn play(score: &Score) -> Performance {
    perform(score, &played_order(score))
}

/// What sounds, as (start, length, key).
fn sounds(performance: &Performance) -> Vec<(Tick, Tick, Key)> {
    performance
        .notes
        .iter()
        .map(|note| (note.start, note.length, note.key))
        .collect()
}

/// What a note with no mark sounds of its written length.
fn unmarked(length: Tick) -> Tick {
    length * 95 / 100
}

fn moment(measure: usize, quarters: i64) -> Moment {
    Moment {
        measure,
        onset: Beats::new(quarters, 4),
    }
}

fn tempos(performance: &Performance) -> Vec<(Tick, f64)> {
    performance
        .tempos
        .iter()
        .map(|tempo| (tempo.at, tempo.quarters_per_minute))
        .collect()
}

#[test]
fn graces_sound_ahead_of_the_beat_in_the_time_of_the_note_before() {
    let mut main = graced_chord(quarter(), 1);
    main.graces.push(grace(Step::E, 5));
    let score = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        Event::Chord(main),
        rest(half()),
    ])]);
    assert_eq!(
        sounds(&play(&score)),
        [
            (0, unmarked(QUARTER - 2 * GRACE), A4),
            (QUARTER - 2 * GRACE, GRACE, D5),
            (QUARTER - GRACE, GRACE, E5),
            (QUARTER, unmarked(QUARTER), C5),
        ]
    );
}

#[test]
fn a_run_takes_at_most_half_of_the_note_before() {
    // Half of a 32nd note is 240 ticks for one grace.
    let short = one_staff(vec![line(vec![
        note(Step::A, 4, value(NoteValue::ThirtySecond)),
        graced(quarter()),
    ])]);
    assert_eq!(
        sounds(&play(&short)),
        [
            (0, unmarked(240), A4),
            (240, 240, D5),
            (480, unmarked(QUARTER), C5),
        ]
    );
    // Eight graces after an eighth note share its second half.
    let run = one_staff(vec![line(vec![
        note(Step::A, 4, eighth()),
        Event::Chord(graced_chord(quarter(), 8)),
    ])]);
    let mut expected = vec![(0, unmarked(960), A4)];
    expected.extend((0..8).map(|nth| (960 + nth * 120, 120, D5)));
    expected.push((1920, unmarked(QUARTER), C5));
    assert_eq!(sounds(&play(&run)), expected);
}

#[test]
fn a_note_before_that_is_too_short_to_give_time_leaves_the_graces_on_the_beat() {
    let score = one_staff(vec![line(vec![
        note(Step::A, 4, Duration::Exact(Beats::new(1, 4 * PPQ as i64))),
        graced(quarter()),
    ])]);
    assert_eq!(
        sounds(&play(&score)),
        [
            (0, 1, A4),
            (1, GRACE, D5),
            (1 + GRACE, unmarked(QUARTER - GRACE), C5),
        ]
    );
}

#[test]
fn graces_that_open_the_piece_are_on_the_beat() {
    let score = one_staff(vec![line(vec![graced(quarter())])]);
    let performance = play(&score);
    assert_eq!(
        sounds(&performance),
        [(0, GRACE, D5), (GRACE, unmarked(QUARTER - GRACE), C5)]
    );
    assert_eq!(performance.tick_of(moment(0, 0), 0), Some(0));
}

#[test]
fn graces_that_open_the_bars_played_alone_are_on_the_beat() {
    let score = one_staff(vec![
        line(vec![note(Step::A, 4, whole())]),
        line(vec![graced(quarter())]),
    ]);
    assert_eq!(
        sounds(&perform(&score, &[1])),
        [(0, GRACE, D5), (GRACE, unmarked(QUARTER - GRACE), C5)]
    );
}

#[test]
fn the_first_note_keeps_half_of_what_its_own_graces_leave_it() {
    let score = one_staff(vec![line(vec![
        Event::Chord(graced_chord(sixteenth(), 2)),
        Event::Chord(graced_chord(quarter(), 2)),
    ])]);
    // The first note has 480 ticks after its graces, so the next run takes 240.
    assert_eq!(
        sounds(&play(&score)),
        [
            (0, 240, D5),
            (240, 240, D5),
            (480, unmarked(240), C5),
            (720, 120, D5),
            (840, 120, D5),
            (960, unmarked(QUARTER), C5),
        ]
    );
}

#[test]
fn playing_from_a_graced_note_takes_its_graces_along() {
    let score = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        graced(quarter()),
        rest(half()),
    ])]);
    let performance = play(&score);
    let from = performance.tick_of(moment(0, 1), 0).unwrap();
    assert_eq!(from, QUARTER - GRACE);
    let heard: Vec<_> = performance
        .notes
        .iter()
        .filter(|note| note.start >= from)
        .map(|note| (note.start, note.key))
        .collect();
    assert_eq!(heard, [(from, D5), (QUARTER, C5)]);
    // While the graces sound, the music is at the beat they lead to.
    for at in [from, QUARTER - 1, QUARTER] {
        assert_eq!(performance.moment_at(at), Some((0, moment(0, 1))), "{at}");
    }
    assert_eq!(
        performance.moment_at(from - 1).unwrap().1.onset,
        Beats::new(from as i64 - 1, 4 * PPQ as i64)
    );
    // Moments without graces are where they were.
    assert_eq!(performance.tick_of(moment(0, 0), 0), Some(0));
    assert_eq!(performance.tick_of(moment(0, 2), 0), Some(HALF));
}

#[test]
fn graces_of_a_first_beat_sound_at_the_end_of_the_bar_before() {
    let score = one_staff(vec![
        line(vec![note(Step::A, 4, whole())]),
        line(vec![graced(quarter())]),
    ]);
    let performance = play(&score);
    assert_eq!(
        sounds(&performance),
        [
            (0, unmarked(BAR - GRACE), A4),
            (BAR - GRACE, GRACE, D5),
            (BAR, unmarked(QUARTER), C5),
        ]
    );
    assert_eq!(performance.tick_of(moment(1, 0), 0), Some(BAR - GRACE));
    assert_eq!(performance.moment_at(BAR - GRACE), Some((1, moment(1, 0))));
    assert_eq!(performance.moment_at(BAR - GRACE - 1).unwrap().0, 0);
}

#[test]
fn the_longest_run_of_a_beat_is_where_playing_from_it_starts() {
    let score = score(vec![
        vec![vec![line(vec![
            note(Step::A, 4, quarter()),
            graced(quarter()),
        ])]],
        vec![vec![line(vec![
            note(Step::A, 4, quarter()),
            Event::Chord(graced_chord(quarter(), 3)),
        ])]],
    ]);
    assert_eq!(
        play(&score).tick_of(moment(0, 1), 0),
        Some(QUARTER - 3 * GRACE)
    );
}

#[test]
fn a_rest_before_the_beat_gives_its_end() {
    let score = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        rest(value(NoteValue::ThirtySecond)),
        graced(quarter()),
    ])]);
    // Half of the rest, not the note before it.
    let at = QUARTER + 480;
    assert_eq!(
        sounds(&play(&score)),
        [
            (0, unmarked(QUARTER), A4),
            (at - 240, 240, D5),
            (at, unmarked(QUARTER), C5),
        ]
    );
}

#[test]
fn a_whole_rest_longer_than_a_pickup_counts_as_the_bar() {
    let pickup = one_staff(vec![
        line(vec![note(Step::A, 4, quarter())]),
        line(vec![note(Step::A, 4, whole())]),
    ]);
    let mut score = pickup;
    let mut resting = Part {
        staves: vec![Staff::new(vec![
            line(vec![rest(Duration::Measure)]),
            line(vec![graced(quarter())]),
        ])],
        ..Part::default()
    };
    resting.name = Some("Flute".into());
    score.parts.push(resting);
    score.assign_ids();
    let performance = play(&score);
    let grace: Vec<_> = performance
        .notes
        .iter()
        .filter(|note| note.key == D5)
        .map(|note| (note.start, note.length))
        .collect();
    assert_eq!(grace, [(QUARTER - GRACE, GRACE)]);
}

#[test]
fn a_voice_with_nothing_in_the_bar_before_takes_from_no_other() {
    let score = one_staff(vec![
        bar(vec![vec![note(Step::A, 4, whole())]]),
        bar(vec![vec![note(Step::E, 4, whole())], vec![graced(whole())]]),
    ]);
    assert_eq!(
        sounds(&play(&score)),
        [
            (0, unmarked(BAR), A4),
            (BAR - GRACE, GRACE, D5),
            (BAR, unmarked(BAR), E4),
            (BAR, unmarked(BAR), C5),
        ]
    );
}

#[test]
fn a_voice_that_stops_short_gives_half_of_the_silence_after_it() {
    let score = one_staff(vec![
        bar(vec![
            vec![note(Step::A, 4, whole())],
            vec![
                note(Step::E, 4, half()),
                note(Step::E, 4, quarter()),
                note(Step::E, 4, eighth()),
                note(Step::E, 4, sixteenth()),
                note(Step::E, 4, value(NoteValue::ThirtySecond)),
            ],
        ]),
        bar(vec![vec![], vec![graced(whole())]]),
    ]);
    let performance = play(&score);
    let last: Vec<_> = sounds(&performance).into_iter().rev().take(3).collect();
    // 480 ticks of silence end the bar, and the last note before is whole.
    assert_eq!(
        last,
        [
            (BAR, unmarked(BAR), C5),
            (BAR - 240, 240, D5),
            (BAR - 960, unmarked(480), E4),
        ]
    );
}

#[test]
fn after_a_repeat_the_time_comes_from_the_note_played_before() {
    let mut repeated = line(vec![graced(quarter()), rest(quarter()), rest(half())]);
    repeated.left_barline = Some(Barline::RepeatStart);
    let mut end = line(vec![note(Step::E, 4, whole())]);
    end.right_barline = Barline::RepeatEnd;
    let score = one_staff(vec![line(vec![note(Step::A, 4, whole())]), repeated, end]);
    let performance = play(&score);
    assert_eq!(
        sounds(&performance),
        [
            (0, unmarked(BAR - GRACE), A4),
            (BAR - GRACE, GRACE, D5),
            (BAR, unmarked(QUARTER), C5),
            (2 * BAR, unmarked(BAR - GRACE), E4),
            (3 * BAR - GRACE, GRACE, D5),
            (3 * BAR, unmarked(QUARTER), C5),
            (4 * BAR, unmarked(BAR), E4),
        ]
    );
    // The second pass is found from the bar it is at.
    assert_eq!(performance.tick_of(moment(1, 0), 3), Some(3 * BAR - GRACE));
    assert_eq!(performance.moment_at(3 * BAR - 1), Some((3, moment(1, 0))));
}

#[test]
fn a_second_ending_takes_from_the_bar_that_leads_to_it() {
    let mut start = line(vec![note(Step::A, 4, whole())]);
    start.left_barline = Some(Barline::RepeatStart);
    let mut first = line(vec![note(Step::B, 4, whole())]);
    first.ending_start = Some(vec![1]);
    first.right_barline = Barline::RepeatEnd;
    let mut second = line(vec![graced(whole())]);
    second.ending_start = Some(vec![2]);
    let performance = play(&one_staff(vec![start, first, second]));
    assert_eq!(
        sounds(&performance),
        [
            (0, unmarked(BAR), A4),
            (BAR, unmarked(BAR), B4),
            (2 * BAR, unmarked(BAR - GRACE), A4),
            (3 * BAR - GRACE, GRACE, D5),
            (3 * BAR, unmarked(BAR), C5),
        ]
    );
}

#[test]
fn other_voices_staves_and_parts_are_not_moved() {
    let build = |graces: usize| {
        let other = || vec![note(Step::E, 4, quarter()), note(Step::E, 4, quarter())];
        score(vec![
            vec![
                vec![bar(vec![
                    vec![
                        note(Step::A, 4, quarter()),
                        Event::Chord(graced_chord(quarter(), graces)),
                    ],
                    other(),
                ])],
                vec![line(other())],
            ],
            vec![vec![line(other())]],
        ])
    };
    let (plain, ornamented) = (play(&build(0)), play(&build(1)));
    let others = |performance: &Performance| {
        performance
            .notes
            .iter()
            .filter(|note| note.key == E4 || note.key == C5)
            .map(|note| (note.part, note.staff, note.start, note.length))
            .collect::<Vec<_>>()
    };
    assert_eq!(others(&plain), others(&ornamented));
    assert_eq!(plain.bars.len(), ornamented.bars.len());
    assert_eq!(plain.length, ornamented.length);
    assert_eq!(plain.tempos, ornamented.tempos);
    let cut: Vec<_> = ornamented
        .notes
        .iter()
        .filter(|note| note.key == A4 || note.key == D5)
        .map(|note| (note.part, note.staff, note.start, note.length))
        .collect();
    assert_eq!(
        cut,
        [
            (0, 0, 0, unmarked(QUARTER - GRACE)),
            (0, 0, QUARTER - GRACE, GRACE),
        ]
    );
}

#[test]
fn graces_carry_the_part_and_staff_that_mute_and_solo_act_on() {
    let ornamented = || vec![line(vec![note(Step::A, 4, quarter()), graced(quarter())])];
    let plain = || vec![line(vec![note(Step::A, 4, quarter())])];
    let score = score(vec![vec![plain()], vec![plain(), ornamented()]]);
    let found: Vec<_> = play(&score)
        .notes
        .iter()
        .filter(|note| note.key == D5)
        .map(|note| (note.part, note.staff, note.start))
        .collect();
    assert_eq!(found, [(1, 1, QUARTER - GRACE)]);
}

fn tie(score: &mut Score, from: Id, to: Id) {
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
}

#[test]
fn a_note_tied_into_the_main_note_holds_under_the_graces() {
    let mut held = chord(Step::C, 5, half());
    held.notes.push(Note::new(pitch(Step::E, 5)));
    let mut target = graced_chord(half(), 1);
    target.notes.push(Note::new(pitch(Step::G, 5)));
    let mut score = one_staff(vec![line(vec![Event::Chord(held), Event::Chord(target)])]);
    let (from, to) = (
        chord_at(&score, 0, 0).notes[0].id,
        chord_at(&score, 0, 1).notes[0].id,
    );
    tie(&mut score, from, to);
    assert_eq!(
        sounds(&play(&score)),
        [
            (0, HALF + unmarked(HALF), C5),
            // The note of the chord that is not tied on gives its time.
            (0, unmarked(HALF - GRACE), E5),
            (HALF - GRACE, GRACE, D5),
            (HALF, unmarked(HALF), G5),
        ]
    );
}

#[test]
fn a_grace_tied_to_its_note_starts_it_ahead_of_the_beat() {
    let mut main = chord(Step::C, 5, quarter());
    main.graces = vec![grace(Step::C, 5)];
    let mut score = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        Event::Chord(main),
    ])]);
    let chord = chord_at(&score, 0, 1);
    let (from, to) = (chord.graces[0].notes[0].id, chord.notes[0].id);
    tie(&mut score, from, to);
    assert_eq!(
        sounds(&play(&score)),
        [
            (0, unmarked(QUARTER - GRACE), A4),
            (QUARTER - GRACE, GRACE + unmarked(QUARTER), C5),
        ]
    );
}

#[test]
fn the_marks_of_the_note_before_act_on_what_is_left_of_it() {
    let before = |event: Event| {
        let score = one_staff(vec![line(vec![event, graced(quarter())])]);
        play(&score).notes[0].length
    };
    let prior = |mark| marked(chord(Step::A, 4, quarter()), mark);
    let left = QUARTER - GRACE;
    assert_eq!(before(prior(Articulation::Staccato)), left / 2);
    assert_eq!(before(prior(Articulation::Tenuto)), left);
    assert_eq!(
        before(prior(Articulation::BreathMark(BreathShape::Comma))),
        left * 75 / 100
    );
}

#[test]
fn a_slur_leads_the_note_before_into_the_graces() {
    let mut score = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        graced(quarter()),
    ])]);
    let (from, to) = (chord_at(&score, 0, 0).id, chord_at(&score, 0, 1).id);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, from, to));
    assert_eq!(
        sounds(&play(&score)),
        [
            (0, QUARTER - GRACE, A4),
            (QUARTER - GRACE, GRACE, D5),
            (QUARTER, unmarked(QUARTER), C5),
        ]
    );
}

#[test]
fn graces_before_a_rolled_chord_are_ahead_of_it() {
    let mut main = graced_chord(quarter(), 1);
    main.notes.push(Note::new(pitch(Step::G, 5)));
    main.arpeggio = Some(Arpeggio::Rolled { direction: None });
    let score = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        Event::Chord(main),
    ])]);
    assert_eq!(
        sounds(&play(&score))[1..],
        [
            (QUARTER - GRACE, GRACE, D5),
            (QUARTER, unmarked(QUARTER), C5),
            (QUARTER, unmarked(QUARTER), G5),
        ]
    );
}

#[test]
fn drum_graces_are_ahead_of_the_beat() {
    let drum = |step, octave, graces: usize| {
        let mut chord = chord(Step::C, 4, quarter());
        let place = |note: &mut Note| {
            note.placement = NotePlacement::Unpitched {
                display: Some((step, octave)),
                sound: None,
            };
        };
        chord.notes.iter_mut().for_each(place);
        chord.graces = (0..graces).map(|_| grace(Step::C, 4)).collect();
        chord
            .graces
            .iter_mut()
            .flat_map(|grace| &mut grace.notes)
            .for_each(place);
        Event::Chord(chord)
    };
    let mut measure = line(vec![drum(Step::F, 4, 0), drum(Step::C, 5, 1)]);
    measure.attributes.clef = Some(Clef::PERCUSSION);
    assert_eq!(
        sounds(&play(&one_staff(vec![measure]))),
        [
            (0, unmarked(QUARTER - GRACE), Key::Drum(36)),
            (QUARTER - GRACE, GRACE, Key::Drum(38)),
            (QUARTER, unmarked(QUARTER), Key::Drum(38)),
        ]
    );
}

#[test]
fn graces_under_an_octave_line_keep_their_pitch() {
    let mut score = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        graced(quarter()),
    ])]);
    let (from, to) = (chord_at(&score, 0, 0).id, chord_at(&score, 0, 1).id);
    let before = sounds(&play(&score));
    score.parts[0].spanners.push(Spanner::new(
        SpannerKind::OctaveLine { octaves: 1 },
        from,
        to,
    ));
    assert_eq!(sounds(&play(&score)), before);
}

#[test]
fn a_silent_cue_note_neither_gives_time_to_others_nor_has_graces() {
    let mut cue = graced_chord(quarter(), 1);
    cue.cue = true;
    // Its graces are silent with it.
    let graced_cue = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        Event::Chord(cue.clone()),
    ])]);
    assert_eq!(sounds(&play(&graced_cue)), [(0, unmarked(QUARTER), A4)]);
    // Before a graced note it is as a rest.
    cue.graces.clear();
    let before = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        Event::Chord(cue),
        graced(quarter()),
    ])]);
    assert_eq!(
        sounds(&play(&before)),
        [
            (0, unmarked(QUARTER), A4),
            (HALF - GRACE, GRACE, D5),
            (HALF, unmarked(QUARTER), C5),
        ]
    );
}

#[test]
fn graces_keep_the_level_of_their_chord_though_they_sound_earlier() {
    let mut main = graced_chord(quarter(), 1);
    main.directions = vec![Direction {
        kind: DirectionKind::Dynamic("ff".into()),
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }];
    let score = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        Event::Chord(main),
    ])]);
    let heard: Vec<u8> = play(&score)
        .notes
        .iter()
        .map(|note| note.velocity)
        .collect();
    assert_eq!(heard, [80, 112, 112]);
}

#[test]
fn a_tempo_mark_on_the_main_note_does_not_change_the_graces() {
    let mut main = graced_chord(quarter(), 1);
    main.directions = vec![Direction {
        kind: DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 0,
            per_minute: "60".into(),
            parentheses: false,
        },
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }];
    let score = one_staff(vec![line(vec![
        note(Step::A, 4, quarter()),
        Event::Chord(main),
    ])]);
    assert_eq!(tempos(&play(&score)), [(0, 120.0), (QUARTER, 60.0)]);
}

#[test]
fn a_hold_on_what_stands_before_is_over_when_the_graces_start() {
    let held = |first: Event| {
        let score = one_staff(vec![line(vec![first, graced(half())])]);
        tempos(&play(&score))
    };
    let expected = [(0, 60.0), (HALF - GRACE, 120.0)];
    assert_eq!(held(fermata(note(Step::A, 4, half()))), expected);
    assert_eq!(held(fermata(rest(half()))), expected);
    // A caesura's break ends there too.
    let caesura = marked(
        chord(Step::A, 4, half()),
        Articulation::Caesura(CaesuraShape::Normal),
    );
    assert_eq!(
        held(caesura),
        [(0, 120.0), (HALF - 1920, 40.0), (HALF - GRACE, 120.0)]
    );
}

#[test]
fn a_hold_at_the_end_of_a_bar_is_over_when_the_graces_of_the_next_start() {
    let score = one_staff(vec![
        line(vec![
            note(Step::A, 4, half()),
            fermata(note(Step::A, 4, half())),
        ]),
        line(vec![graced(quarter())]),
    ]);
    assert_eq!(
        tempos(&play(&score)),
        [(0, 120.0), (HALF, 60.0), (BAR - GRACE, 120.0)]
    );
}

#[test]
fn a_hold_that_goes_on_past_the_beat_holds_the_graces_too() {
    let score = score(vec![
        vec![vec![line(vec![note(Step::A, 4, half()), graced(half())])]],
        vec![vec![line(vec![fermata(note(Step::E, 4, whole()))])]],
    ]);
    assert_eq!(tempos(&play(&score)), [(0, 60.0)]);
    // A hold on the main note itself starts at the beat.
    let on_it = one_staff(vec![line(vec![
        note(Step::A, 4, half()),
        fermata(graced(half())),
    ])]);
    assert_eq!(tempos(&play(&on_it)), [(0, 120.0), (HALF, 60.0)]);
}

#[test]
fn graces_leave_the_pedal_as_it_is() {
    let build = |graces: usize| {
        let pedal = |kind| Direction {
            kind,
            placement: None,
            source_height: None,
            offset: Beats::default(),
            shift: 0,
            align: None,
        };
        let mut first = chord(Step::A, 4, quarter());
        first.directions = vec![pedal(DirectionKind::PedalDown { line: false })];
        let mut second = graced_chord(quarter(), graces);
        second.directions = vec![pedal(DirectionKind::PedalChange)];
        play(&one_staff(vec![line(vec![
            Event::Chord(first),
            Event::Chord(second),
        ])]))
    };
    assert_eq!(build(0).pedals, build(2).pedals);
}
