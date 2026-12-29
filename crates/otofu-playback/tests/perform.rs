use otofu_model::{
    Articulation, Barline, Beats, Chord, Clef, Duration, EndingStop, Event, Grace, Id,
    InstrumentSwitch, Measure, NotePlacement, NoteValue, NoteheadShape, Part, Pitch, Rest, Score,
    Spanner, SpannerKind, Staff, Step, TimeSignature, Transpose, TupletRatio, Voice,
};
use otofu_playback::{
    Key, Moment, PPQ, Performance, Tempo, Tick, perform, played_order, seats, sound_of,
};

const QUARTER: Tick = PPQ;
const BAR: Tick = 4 * PPQ;

fn value(value: NoteValue) -> Duration {
    Duration::new(value)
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

fn chord(step: Step, octave: i8, duration: Duration) -> Chord {
    Chord::single(Pitch::new(step, 0, octave), duration)
}

fn note(step: Step, octave: i8, duration: Duration) -> Event {
    Event::Chord(chord(step, octave, duration))
}

/// What a note with no mark sounds of its written length.
fn unmarked(length: Tick) -> Tick {
    length * 95 / 100
}

/// A note held to its written end, for checks of where a note ends.
fn held(mut event: Event) -> Event {
    if let Event::Chord(chord) = &mut event {
        chord.articulations.push(Articulation::Tenuto);
    }
    event
}

fn rest(duration: Duration) -> Event {
    Event::Rest(Rest::new(duration))
}

/// A bar of the given voices, numbered from 1 in the order given.
fn bar(voices: Vec<Vec<Event>>) -> Measure {
    let mut measure = Measure::default();
    for (index, events) in voices.into_iter().enumerate() {
        let mut voice = Voice::new(index as u8 + 1);
        voice.events = events;
        measure.voices.push(voice);
    }
    measure
}

fn part(name: &str, measures: Vec<Measure>) -> Part {
    Part {
        name: Some(name.into()),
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

fn one_part(measures: Vec<Measure>) -> Score {
    score(vec![part("", measures)])
}

/// The id of the first note of the chord at `event` in staff 0 of `part`.
fn id_at(score: &Score, part: usize, measure: usize, voice: usize, event: usize) -> Id {
    let Event::Chord(chord) =
        &score.parts[part].staves[0].measures[measure].voices[voice].events[event]
    else {
        panic!("not a chord");
    };
    chord.notes[0].id
}

fn tie(score: &mut Score, part: usize, from: Id, to: Id) {
    score.parts[part]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
}

/// What sounds, as (start, length, key).
fn sounds(performance: &Performance) -> Vec<(Tick, Tick, Key)> {
    performance
        .notes
        .iter()
        .map(|note| (note.start, note.length, note.key))
        .collect()
}

fn keys(performance: &Performance) -> Vec<Key> {
    performance.notes.iter().map(|note| note.key).collect()
}

fn play(score: &Score) -> Performance {
    perform(score, &played_order(score))
}

#[test]
fn bars_follow_the_order_and_a_missing_measure_is_left_out() {
    let score = one_part(vec![
        bar(vec![vec![note(Step::C, 4, whole())]]),
        bar(vec![vec![note(Step::D, 4, half()), rest(half())]]),
    ]);
    let performance = perform(&score, &[1, 99, 0, 1]);
    let bars: Vec<_> = performance
        .bars
        .iter()
        .map(|bar| (bar.measure, bar.start, bar.length))
        .collect();
    assert_eq!(
        bars,
        [(1, 0, BAR), (0, BAR, BAR), (1, 2 * BAR, BAR)],
        "the bar is as long as the metre says"
    );
    assert_eq!(performance.length, 3 * BAR);
    assert_eq!(
        performance.tempos,
        [Tempo {
            at: 0,
            quarters_per_minute: 120.0
        }]
    );
    assert!(performance.notes.iter().all(|note| note.velocity == 80));
    assert!(
        performance
            .notes
            .windows(2)
            .all(|pair| pair[0].start <= pair[1].start)
    );
}

#[test]
fn nothing_to_play_is_an_empty_performance() {
    let performance = perform(&one_part(vec![]), &[]);
    assert!(performance.bars.is_empty() && performance.notes.is_empty());
    assert_eq!(performance.length, 0);
    assert_eq!(performance.moment_at(0), None);
    let moment = Moment {
        measure: 0,
        onset: Beats::default(),
    };
    assert_eq!(performance.tick_of(moment, 0), None);
}

#[test]
fn parts_and_staves_are_kept_apart() {
    let mut piano = part("Piano", vec![bar(vec![vec![note(Step::C, 4, whole())]])]);
    piano
        .staves
        .push(Staff::new(vec![bar(vec![vec![note(Step::C, 3, whole())]])]));
    let score = score(vec![
        part("Flute", vec![bar(vec![vec![note(Step::G, 4, whole())]])]),
        piano,
    ]);
    let performance = play(&score);
    let found: Vec<_> = performance
        .notes
        .iter()
        .map(|note| (note.seat, note.staff, note.key))
        .collect();
    assert_eq!(
        found,
        [
            (0, 0, Key::Pitch(67)),
            (1, 0, Key::Pitch(60)),
            (1, 1, Key::Pitch(48)),
        ]
    );
}

#[test]
fn a_transposing_part_sounds_where_it_sounds() {
    let mut clarinet = part(
        "Clarinet in B flat",
        vec![bar(vec![vec![
            note(Step::C, 5, quarter()),
            // A written C-1 sounds below 0.
            note(Step::C, -1, quarter()),
            note(Step::D, -1, quarter()),
        ]])],
    );
    clarinet.transpose = Some(Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    });
    let performance = play(&score(vec![clarinet]));
    assert_eq!(
        sounds(&performance),
        [
            (0, unmarked(QUARTER), Key::Pitch(70)),
            (2 * QUARTER, unmarked(QUARTER), Key::Pitch(0))
        ]
    );
}

#[test]
fn a_note_outside_the_midi_range_is_left_out() {
    let sharp = |step, octave| Event::Chord(Chord::single(Pitch::new(step, 1, octave), quarter()));
    let performance = play(&one_part(vec![bar(vec![vec![
        note(Step::C, -1, quarter()),
        note(Step::B, -2, quarter()),
        note(Step::G, 9, quarter()),
        sharp(Step::G, 9),
    ]])]));
    assert_eq!(
        sounds(&performance),
        [
            (0, unmarked(QUARTER), Key::Pitch(0)),
            (2 * QUARTER, unmarked(QUARTER), Key::Pitch(127))
        ]
    );
}

#[test]
fn tuplets_end_on_the_barline_in_every_part() {
    let triplet = |step| {
        note(
            step,
            4,
            value(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2)),
        )
    };
    let septuplet = |step| {
        note(
            step,
            4,
            value(NoteValue::Sixteenth).with_tuplet(TupletRatio::new(7, 4)),
        )
    };
    let quintuplet = |step| {
        note(
            step,
            4,
            value(NoteValue::Eighth).with_tuplet(TupletRatio::new(5, 4)),
        )
    };
    let first: Vec<Event> = [Step::C, Step::D, Step::E]
        .into_iter()
        .map(triplet)
        .chain(
            [
                Step::C,
                Step::D,
                Step::E,
                Step::F,
                Step::G,
                Step::A,
                Step::B,
            ]
            .map(septuplet),
        )
        .chain([note(Step::C, 5, half())])
        .map(held)
        .collect();
    let second: Vec<Event> = [Step::C, Step::D, Step::E, Step::F, Step::G]
        .into_iter()
        .map(quintuplet)
        .chain([note(Step::C, 5, quarter()), note(Step::D, 5, quarter())])
        .map(held)
        .collect();
    let score = score(vec![
        part("A", vec![bar(vec![first.clone()]), bar(vec![first])]),
        part("B", vec![bar(vec![second.clone()]), bar(vec![second])]),
    ]);
    let performance = play(&score);
    assert_eq!(performance.length, 2 * BAR);

    let round =
        |numerator: Tick, denominator: Tick| (2 * numerator + denominator) / (2 * denominator);
    let mut expected_first = vec![(0, 1280), (1280, 1280), (2560, 1280)];
    for nth in 0..7 {
        let start = round(3840 * 28 + nth * 15360, 28);
        let end = round(3840 * 28 + (nth + 1) * 15360, 28);
        expected_first.push((start, end - start));
    }
    expected_first.push((7680, 7680));
    for (part_index, expected) in [(0, expected_first), (1, expected_second())] {
        let found: Vec<(Tick, Tick)> = performance
            .notes
            .iter()
            .filter(|note| note.seat == part_index && note.start < BAR)
            .map(|note| (note.start, note.length))
            .collect();
        assert_eq!(found, expected, "part {part_index}, first bar");
        for bar_index in 0..2 {
            let in_bar: Vec<_> = performance
                .notes
                .iter()
                .filter(|note| note.seat == part_index && note.start / BAR == bar_index)
                .collect();
            let last = in_bar.last().expect("notes in the bar");
            assert_eq!(
                last.start + last.length,
                (bar_index + 1) * BAR,
                "part {part_index} ends on the barline of bar {bar_index}"
            );
            assert_eq!(in_bar[0].start, bar_index * BAR);
        }
    }
}

fn expected_second() -> Vec<(Tick, Tick)> {
    // Five eighths in the time of four are 1536 ticks each.
    let mut expected: Vec<_> = (0..5).map(|nth| (nth * 1536, 1536)).collect();
    expected.push((7680, QUARTER));
    expected.push((7680 + QUARTER, QUARTER));
    expected
}

/// Two bars repeated by an ending, as [0, 1, 0, 2]: bar 0 has a half rest and
/// a half note, the first ending a half note and the second another.
fn endings(first: Event, second: Event) -> Score {
    let mut opening = bar(vec![vec![rest(half()), held(note(Step::C, 4, half()))]]);
    opening.left_barline = Some(Barline::RepeatStart);
    let mut one = bar(vec![vec![first, rest(half())]]);
    one.ending_start = Some(vec![1]);
    one.ending_stop = Some(EndingStop::Hooked);
    one.right_barline = Barline::RepeatEnd;
    let mut two = bar(vec![vec![second, rest(half())]]);
    two.ending_start = Some(vec![2]);
    two.ending_stop = Some(EndingStop::Open);
    one_part(vec![opening, one, two])
}

#[test]
fn a_tie_goes_into_the_first_ending_and_not_into_the_second() {
    let mut score = endings(note(Step::C, 4, half()), note(Step::D, 4, half()));
    let (from, to) = (id_at(&score, 0, 0, 0, 1), id_at(&score, 0, 1, 0, 0));
    tie(&mut score, 0, from, to);
    assert_eq!(played_order(&score), [0, 1, 0, 2]);
    let c = Key::Pitch(60);
    assert_eq!(
        sounds(&play(&score)),
        [
            // The first time the half note holds on through the ending.
            (2 * QUARTER, 2 * QUARTER + unmarked(2 * QUARTER), c),
            // The second time it stops where the bar does.
            (2 * BAR + 2 * QUARTER, 2 * QUARTER, c),
            (3 * BAR, unmarked(2 * QUARTER), Key::Pitch(62)),
        ]
    );
}

#[test]
fn a_tie_is_followed_from_the_previous_played_bar_only() {
    let mut score = endings(note(Step::C, 4, half()), note(Step::D, 4, half()));
    let (from, to) = (id_at(&score, 0, 0, 0, 1), id_at(&score, 0, 1, 0, 0));
    tie(&mut score, 0, from, to);
    let c = Key::Pitch(60);
    let half = 2 * QUARTER;

    // Starting in the middle of a tie, the held note sounds on its own.
    assert_eq!(sounds(&perform(&score, &[1])), [(0, unmarked(half), c)]);
    // Played bars that are not next to each other are not one note.
    assert_eq!(
        sounds(&perform(&score, &[0, 2, 1])),
        [
            (half, half, c),
            (BAR, unmarked(half), Key::Pitch(62)),
            (2 * BAR, unmarked(half), c)
        ]
    );
    // The bar before the later one is the one that counts, not the first.
    assert_eq!(
        sounds(&perform(&score, &[0, 0, 1])),
        [(half, half, c), (BAR + half, half + unmarked(half), c)]
    );
}

#[test]
fn a_chain_of_ties_is_one_note_whatever_order_the_ties_are_written_in() {
    let bars = || {
        vec![
            bar(vec![vec![note(Step::C, 4, whole())]]),
            bar(vec![vec![note(Step::C, 4, whole())]]),
            bar(vec![vec![note(Step::C, 4, whole())]]),
        ]
    };
    for reversed in [false, true] {
        let mut score = one_part(bars());
        let ids: Vec<Id> = (0..3).map(|bar| id_at(&score, 0, bar, 0, 0)).collect();
        let mut pairs = vec![(ids[0], ids[1]), (ids[1], ids[2])];
        if reversed {
            pairs.reverse();
        }
        for (from, to) in pairs {
            tie(&mut score, 0, from, to);
        }
        let c = Key::Pitch(60);
        assert_eq!(sounds(&play(&score)), [(0, 2 * BAR + unmarked(BAR), c)]);
        // Started in the second bar, the chain begins there.
        assert_eq!(
            sounds(&perform(&score, &[1, 2])),
            [(0, BAR + unmarked(BAR), c)]
        );
        // A bar left out in between ends it.
        assert_eq!(
            sounds(&perform(&score, &[0, 2])),
            [(0, unmarked(BAR), c), (BAR, unmarked(BAR), c)]
        );
    }
}

#[test]
fn a_tie_over_a_repeat_joins_only_the_pass_that_goes_on() {
    let mut opening = bar(vec![vec![rest(half()), note(Step::C, 4, half())]]);
    opening.right_barline = Barline::RepeatEnd;
    let after = bar(vec![vec![note(Step::C, 4, half()), rest(half())]]);
    let mut score = one_part(vec![opening, after]);
    let (from, to) = (id_at(&score, 0, 0, 0, 1), id_at(&score, 0, 1, 0, 0));
    tie(&mut score, 0, from, to);
    assert_eq!(played_order(&score), [0, 0, 1]);
    let c = Key::Pitch(60);
    assert_eq!(
        sounds(&play(&score)),
        [
            (2 * QUARTER, unmarked(2 * QUARTER), c),
            (BAR + 2 * QUARTER, 2 * QUARTER + unmarked(2 * QUARTER), c)
        ]
    );
}

#[test]
fn a_tie_between_voices_does_not_depend_on_which_voice_comes_first() {
    // The held note is in the second voice, and what it is tied to in the
    // first, which is the one that is walked first.
    let holder = || vec![note(Step::C, 4, quarter()), rest(quarter()), rest(half())];
    let target = || vec![rest(half()), note(Step::C, 4, quarter()), rest(quarter())];
    for (voices, from_voice) in [(vec![target(), holder()], 1), (vec![holder(), target()], 0)] {
        let mut score = one_part(vec![bar(voices)]);
        let to_voice = 1 - from_voice;
        let (from, to) = (
            id_at(&score, 0, 0, from_voice, 0),
            id_at(&score, 0, 0, to_voice, 1),
        );
        tie(&mut score, 0, from, to);
        assert_eq!(
            sounds(&play(&score)),
            [(0, 2 * QUARTER + unmarked(QUARTER), Key::Pitch(60))]
        );
    }
}

/// A bar of two quarters tied to each other, and a half rest.
fn tied_pair(held: Chord, target: Chord) -> Performance {
    let mut score = one_part(vec![bar(vec![vec![
        Event::Chord(held),
        Event::Chord(target),
        rest(half()),
    ]])]);
    let (from, to) = (id_at(&score, 0, 0, 0, 0), id_at(&score, 0, 0, 0, 1));
    tie(&mut score, 0, from, to);
    play(&score)
}

#[test]
fn a_tie_with_an_end_that_is_not_played_changes_nothing() {
    let c = Key::Pitch(60);
    let silent = |step| {
        let mut cue = chord(step, 4, quarter());
        cue.cue = true;
        cue
    };

    // A silent cue as the one that is held on to.
    let performance = tied_pair(chord(Step::C, 4, quarter()), silent(Step::C));
    assert_eq!(sounds(&performance), [(0, unmarked(QUARTER), c)]);
    // A silent cue as the one that holds.
    let performance = tied_pair(silent(Step::C), chord(Step::C, 4, quarter()));
    assert_eq!(sounds(&performance), [(QUARTER, unmarked(QUARTER), c)]);
    // A tie to another pitch is not one.
    let performance = tied_pair(chord(Step::C, 4, quarter()), chord(Step::D, 4, quarter()));
    assert_eq!(
        sounds(&performance),
        [
            (0, unmarked(QUARTER), c),
            (QUARTER, unmarked(QUARTER), Key::Pitch(62))
        ]
    );
    // A tie to a note that sounds is one, hidden or not.
    let mut hidden = chord(Step::C, 4, quarter());
    hidden.notes[0].visible = false;
    let performance = tied_pair(chord(Step::C, 4, quarter()), hidden);
    assert_eq!(sounds(&performance), [(0, QUARTER + unmarked(QUARTER), c)]);
}

#[test]
fn cues_sound_only_where_the_source_said_so_and_hidden_notes_sound() {
    let mut silent = chord(Step::D, 4, quarter());
    silent.cue = true;
    let mut sounding = chord(Step::E, 4, quarter());
    sounding.cue = true;
    sounding.cue_sounds = true;
    let mut hidden = chord(Step::F, 4, quarter());
    hidden.notes[0].visible = false;
    let mut score = one_part(vec![bar(vec![vec![
        note(Step::C, 4, quarter()),
        Event::Chord(silent),
        Event::Chord(sounding),
        Event::Chord(hidden),
    ]])]);
    // A staff the source hid in a measure sounds too.
    score.parts[0].staves[0].measures[0].hidden_in_source = true;
    assert_eq!(
        keys(&play(&score)),
        [Key::Pitch(60), Key::Pitch(64), Key::Pitch(65)]
    );
}

fn grace(step: Step, octave: i8) -> Grace {
    Grace::single(Pitch::new(step, 0, octave), NoteValue::Eighth)
}

#[test]
fn graces_come_ahead_of_the_beat_and_leave_the_note_whole() {
    let mut ornamented = chord(Step::C, 5, quarter());
    ornamented.graces = vec![grace(Step::D, 5), grace(Step::E, 5)];
    let score = one_part(vec![bar(vec![vec![
        rest(quarter()),
        Event::Chord(ornamented),
        rest(half()),
    ]])]);
    // A 32nd note each, at the end of the rest.
    assert_eq!(
        sounds(&play(&score)),
        [
            (QUARTER - 960, 480, Key::Pitch(74)),
            (QUARTER - 480, 480, Key::Pitch(76)),
            (QUARTER, unmarked(QUARTER), Key::Pitch(72)),
        ]
    );
}

#[test]
fn graces_on_the_first_note_of_a_bar_sound_before_the_barline() {
    let mut ornamented = chord(Step::C, 5, quarter());
    ornamented.graces = vec![grace(Step::D, 5)];
    let score = one_part(vec![
        bar(vec![vec![note(Step::C, 4, whole())]]),
        bar(vec![vec![
            Event::Chord(ornamented),
            rest(half()),
            rest(quarter()),
        ]]),
    ]);
    let performance = play(&score);
    assert_eq!(
        sounds(&performance),
        [
            (0, unmarked(BAR - 480), Key::Pitch(60)),
            (BAR - 480, 480, Key::Pitch(74)),
            (BAR, unmarked(QUARTER), Key::Pitch(72)),
        ]
    );
}

#[test]
fn graces_take_at_most_half_of_a_short_note() {
    let ornamented = |duration, graces: usize| {
        let mut ornamented = chord(Step::C, 5, duration);
        ornamented.graces = (0..graces).map(|_| grace(Step::D, 5)).collect();
        score_of_one(ornamented)
    };
    // A 64th note is 240 ticks: two graces of 60 and the note after them.
    assert_eq!(
        sounds(&play(&ornamented(value(NoteValue::SixtyFourth), 2))),
        [
            (0, 60, Key::Pitch(74)),
            (60, 60, Key::Pitch(74)),
            (120, unmarked(120), Key::Pitch(72)),
        ]
    );
    // Three graces on a 60 tick note have 10 ticks each.
    assert_eq!(
        sounds(&play(&ornamented(
            value(NoteValue::TwoHundredFiftySixth),
            3
        ))),
        [
            (0, 10, Key::Pitch(74)),
            (10, 10, Key::Pitch(74)),
            (20, 10, Key::Pitch(74)),
            (30, unmarked(30), Key::Pitch(72)),
        ]
    );
    // One tick has no room to give: the note keeps it, and the graces are
    // left out instead of becoming notes of no length.
    assert_eq!(
        sounds(&play(&ornamented(
            Duration::Exact(Beats::new(1, 4 * PPQ as i64)),
            2
        ))),
        [(0, 1, Key::Pitch(72))]
    );
}

fn score_of_one(event: Chord) -> Score {
    one_part(vec![bar(vec![vec![Event::Chord(event)]])])
}

#[test]
fn several_grace_chords_on_one_event_follow_each_other() {
    let mut ornamented = chord(Step::C, 5, half());
    ornamented
        .notes
        .push(otofu_model::Note::new(Pitch::new(Step::G, 0, 5)));
    ornamented.graces = (0..3)
        .map(|nth| {
            let mut grace = grace(Step::D, 5);
            grace
                .notes
                .push(otofu_model::Note::new(Pitch::new(Step::F, 0, 4 + nth)));
            grace
        })
        .collect();
    let performance = play(&score_of_one(ornamented));
    let found: Vec<_> = performance
        .notes
        .iter()
        .map(|note| (note.start, note.length))
        .collect();
    assert_eq!(
        found,
        [
            (0, 480),
            (0, 480),
            (480, 480),
            (480, 480),
            (960, 480),
            (960, 480),
            (1440, unmarked(2 * QUARTER - 1440)),
            (1440, unmarked(2 * QUARTER - 1440)),
        ]
    );
}

#[test]
fn graces_on_tied_notes_keep_their_own_time() {
    let mut held = chord(Step::C, 5, half());
    held.graces = vec![grace(Step::D, 5)];
    let mut target = chord(Step::C, 5, half());
    target.graces = vec![grace(Step::B, 4)];
    let mut score = one_part(vec![bar(vec![vec![
        Event::Chord(held),
        Event::Chord(target),
    ]])]);
    let (from, to) = (id_at(&score, 0, 0, 0, 0), id_at(&score, 0, 0, 0, 1));
    tie(&mut score, 0, from, to);
    assert_eq!(
        sounds(&play(&score)),
        [
            (0, 480, Key::Pitch(74)),
            // After its grace, which opens the piece, up to the end of the note
            // it is tied to.
            (
                480,
                2 * QUARTER - 480 + unmarked(2 * QUARTER),
                Key::Pitch(72)
            ),
            // The grace of the held-on note sounds over the note held.
            (2 * QUARTER - 480, 480, Key::Pitch(71)),
        ]
    );
}

fn unpitched(display: Option<(Step, i8)>, head: NoteheadShape) -> Event {
    let mut chord = chord(Step::C, 4, quarter());
    chord.notes[0].placement = NotePlacement::Unpitched {
        display,
        sound: None,
    };
    chord.notes[0].head = head;
    Event::Chord(chord)
}

fn drum_part(name: &str, clef: Clef, events: Vec<Event>) -> Score {
    let mut measure = bar(vec![events]);
    measure.attributes.clef = Some(clef);
    score(vec![part(name, vec![measure])])
}

#[test]
fn a_drum_that_states_its_sound_lends_it_to_its_line() {
    use NoteheadShape::{Normal, X};
    let stated = |head, sound| {
        let mut event = unpitched(None, head);
        if let Event::Chord(chord) = &mut event {
            chord.notes[0].placement = NotePlacement::Unpitched {
                display: Some((Step::C, 5)),
                sound: Some(sound),
            };
        }
        event
    };
    let events = vec![
        // Entered on the woodblock's line, before the first note that says so.
        unpitched(Some((Step::C, 5)), Normal),
        stated(Normal, 76),
        stated(Normal, 77),
        // Another head is another drum.
        unpitched(Some((Step::C, 5)), X),
        // A key no drum set has says nothing.
        stated(X, 91),
    ];
    let performance = play(&drum_part("Percussion", Clef::PERCUSSION, events));
    assert_eq!(
        keys(&performance),
        [
            Key::Drum(76),
            Key::Drum(76),
            Key::Drum(77),
            Key::Drum(37),
            Key::Drum(37)
        ]
    );
}

#[test]
fn unpitched_notes_are_drums_by_where_they_are_drawn() {
    use NoteheadShape::{Normal, X};
    let events = vec![
        unpitched(Some((Step::C, 5)), Normal),
        unpitched(Some((Step::F, 4)), Normal),
        unpitched(Some((Step::G, 5)), X),
        unpitched(None, Normal),
    ];
    // The clef does not matter: an unpitched position reads as in a treble.
    for clef in [Clef::PERCUSSION, Clef::TREBLE, Clef::BASS] {
        let performance = play(&drum_part("Drum Set", clef, events.clone()));
        assert_eq!(
            keys(&performance),
            [Key::Drum(38), Key::Drum(36), Key::Drum(42), Key::Drum(38)]
        );
    }
    // Without a place, the name of the part says.
    let performance = play(&drum_part("Bass Drum", Clef::PERCUSSION, events));
    assert_eq!(performance.notes[3].key, Key::Drum(36));
}

#[test]
fn pitched_notes_under_a_percussion_clef_are_drums_where_the_clef_draws_them() {
    let pitched = |step, octave| note(step, octave, quarter());
    // A percussion clef puts F3 on the bottom line, where a treble clef has
    // E4: the written D4 is drawn on the third space as the snare drum, and
    // G3 on the first space as the bass drum.
    let events = vec![
        pitched(Step::D, 4),
        pitched(Step::G, 3),
        pitched(Step::A, 3),
        pitched(Step::C, 3),
    ];
    let performance = play(&drum_part("Cymbal", Clef::PERCUSSION, events.clone()));
    assert_eq!(
        keys(&performance),
        // A3 is drawn on the G4 line, a tom. C3 is drawn off the table, so the
        // name of the part says.
        [Key::Drum(38), Key::Drum(36), Key::Drum(41), Key::Drum(49)]
    );
    // The same notes under a clef of pitches are pitches.
    let performance = play(&drum_part("Cymbal", Clef::TREBLE, events));
    assert_eq!(
        keys(&performance),
        [
            Key::Pitch(62),
            Key::Pitch(55),
            Key::Pitch(57),
            Key::Pitch(48)
        ]
    );
}

#[test]
fn the_clef_in_force_at_the_note_decides() {
    let mut change = chord(Step::D, 4, quarter());
    change.clef_change = Some(Clef::PERCUSSION);
    let mut back = bar(vec![vec![note(Step::D, 4, whole())]]);
    back.attributes.clef = Some(Clef::TREBLE);
    let score = one_part(vec![
        bar(vec![vec![
            note(Step::D, 4, quarter()),
            Event::Chord(change),
            note(Step::G, 3, quarter()),
            rest(quarter()),
        ]]),
        // A change inside a bar is still in force in the next one.
        bar(vec![vec![note(Step::D, 4, whole())]]),
        back,
    ]);
    assert_eq!(
        keys(&play(&score)),
        [
            Key::Pitch(62),
            // The change takes effect at the note that carries it.
            Key::Drum(38),
            Key::Drum(36),
            Key::Drum(38),
            Key::Pitch(62),
        ]
    );
}

#[test]
fn the_clef_change_in_another_voice_counts_for_the_whole_staff() {
    let mut change = chord(Step::D, 4, quarter());
    change.clef_change = Some(Clef::PERCUSSION);
    let score = one_part(vec![bar(vec![
        vec![note(Step::D, 4, half()), note(Step::D, 4, half())],
        vec![rest(half()), Event::Chord(change), rest(quarter())],
    ])]);
    assert_eq!(keys(&play(&score))[..2], [Key::Pitch(62), Key::Drum(38)]);
}

#[test]
fn a_tick_and_a_moment_are_each_other_over_a_repeat() {
    let score = {
        let mut closing = bar(vec![vec![note(Step::D, 4, whole())]]);
        closing.right_barline = Barline::RepeatEnd;
        let mut opening = bar(vec![vec![note(Step::C, 4, whole())]]);
        opening.left_barline = Some(Barline::RepeatStart);
        one_part(vec![
            opening,
            closing,
            bar(vec![vec![note(Step::E, 4, whole())]]),
        ])
    };
    let performance = play(&score);
    let measures: Vec<_> = performance.bars.iter().map(|bar| bar.measure).collect();
    assert_eq!(measures, [0, 1, 0, 1, 2]);
    for tick in (0..performance.length).step_by(997).chain([
        0,
        1,
        BAR - 1,
        BAR,
        BAR + 1,
        3 * BAR + QUARTER,
        performance.length - 1,
    ]) {
        let (index, moment) = performance
            .moment_at(tick)
            .unwrap_or_else(|| panic!("a moment at {tick}"));
        assert_eq!(performance.bars[index].measure, moment.measure);
        assert_eq!(performance.tick_of(moment, index), Some(tick), "at {tick}");
    }
    assert_eq!(
        performance.moment_at(BAR + QUARTER).map(|(index, moment)| (
            index,
            moment.measure,
            moment.onset
        )),
        Some((1, 1, Beats::new(1, 4)))
    );
}

#[test]
fn a_moment_goes_to_the_pass_nearest_to_where_the_playhead_is() {
    let mut closing = bar(vec![vec![note(Step::D, 4, whole())]]);
    closing.right_barline = Barline::RepeatEnd;
    let score = one_part(vec![closing, bar(vec![vec![note(Step::E, 4, whole())]])]);
    // Bars: measure 0 at 0 and at BAR, measure 1 at 2 BAR.
    let performance = play(&score);
    let quarter = |measure| Moment {
        measure,
        onset: Beats::new(1, 4),
    };
    assert_eq!(performance.tick_of(quarter(0), 0), Some(QUARTER));
    // Where the pass at `near` plays it, that one.
    assert_eq!(performance.tick_of(quarter(0), 1), Some(BAR + QUARTER));
    // Else the first after.
    assert_eq!(performance.tick_of(quarter(1), 0), Some(2 * BAR + QUARTER));
    // Else the last before, also from beyond the last bar.
    assert_eq!(performance.tick_of(quarter(0), 2), Some(BAR + QUARTER));
    assert_eq!(performance.tick_of(quarter(0), 99), Some(BAR + QUARTER));
    // A measure that is not played, or not there, has no tick.
    assert_eq!(performance.tick_of(quarter(2), 0), None);
    assert_eq!(perform(&score, &[0]).tick_of(quarter(1), 0), None);
    // A moment past the end of its bar is the end of it.
    let late = Moment {
        measure: 1,
        onset: Beats::new(3, 1),
    };
    assert_eq!(performance.tick_of(late, 0), Some(3 * BAR));
}

#[test]
fn the_end_of_the_performance_is_no_moment() {
    let performance = perform(
        &one_part(vec![bar(vec![vec![note(Step::C, 4, whole())]])]),
        &[0],
    );
    assert!(performance.moment_at(BAR - 1).is_some());
    assert_eq!(performance.moment_at(BAR), None);
    assert_eq!(performance.moment_at(BAR + 1), None);
    assert_eq!(performance.moment_at(Tick::MAX), None);
}

#[test]
fn a_bar_without_length_holds_no_moment() {
    let mut empty = bar(vec![]);
    empty.attributes.time = Some(TimeSignature::new(0, 4));
    let mut after = bar(vec![vec![note(Step::C, 4, whole())]]);
    after.attributes.time = Some(TimeSignature::new(4, 4));
    let score = one_part(vec![
        bar(vec![vec![note(Step::C, 4, whole())]]),
        empty,
        after,
    ]);
    let performance = perform(&score, &[0, 1, 2]);
    let lengths: Vec<_> = performance.bars.iter().map(|bar| bar.length).collect();
    assert_eq!(lengths, [BAR, 0, BAR]);
    assert_eq!(performance.moment_at(BAR - 1).map(|found| found.0), Some(0));
    // The bar after it starts where the empty one does.
    assert_eq!(performance.moment_at(BAR).map(|found| found.0), Some(2));
    assert_eq!(performance.moment_at(2 * BAR), None);
    let moment = Moment {
        measure: 1,
        onset: Beats::default(),
    };
    assert_eq!(performance.tick_of(moment, 0), Some(BAR));
    // An empty bar at the end has no moment either.
    let performance = perform(&score, &[0, 1]);
    assert_eq!(performance.moment_at(BAR), None);
    assert_eq!(performance.length, BAR);
}

#[test]
fn a_long_chain_costs_no_more_than_its_notes() {
    // Every note is tied to the one before: a search through the score for
    // each of them would take minutes.
    let count = 20_000;
    let mut score = one_part(
        (0..count)
            .map(|_| bar(vec![vec![note(Step::C, 4, whole())]]))
            .collect(),
    );
    let ids: Vec<Id> = (0..count).map(|nth| id_at(&score, 0, nth, 0, 0)).collect();
    for pair in ids.windows(2) {
        tie(&mut score, 0, pair[0], pair[1]);
    }
    let performance = play(&score);
    assert_eq!(
        sounds(&performance),
        [(0, (count as Tick - 1) * BAR + unmarked(BAR), Key::Pitch(60))]
    );
}

/// The ids of the notes of the chord at `event` in voice 0 of staff 0 of
/// `part`, and then those of its graces.
fn note_ids(score: &Score, part: usize, measure: usize, event: usize) -> (Vec<Id>, Vec<Id>) {
    let Event::Chord(chord) =
        &score.parts[part].staves[0].measures[measure].voices[0].events[event]
    else {
        panic!("not a chord");
    };
    (
        chord.notes.iter().map(|note| note.id).collect(),
        chord
            .graces
            .iter()
            .flat_map(|group| group.notes.iter().map(|note| note.id))
            .collect(),
    )
}

#[test]
fn sound_of_a_transposed_note() {
    let mut clarinet = part(
        "Clarinet in B flat",
        vec![bar(vec![vec![
            note(Step::C, 5, quarter()),
            note(Step::C, -1, quarter()),
            note(Step::B, 9, quarter()),
        ]])],
    );
    clarinet.transpose = Some(Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    });
    // The second part, so that the part's index is told from 0.
    let score = score(vec![part("Piano", vec![bar(vec![])]), clarinet]);
    let id = |event| id_at(&score, 1, 0, 0, event);
    assert_eq!(sound_of(&score, id(0)), Some((1, Key::Pitch(70))));
    // Below 0 and above 127 nothing sounds, as in `perform`.
    assert_eq!(sound_of(&score, id(1)), None);
    assert_eq!(sound_of(&score, id(2)), None);
}

#[test]
fn a_switch_sounds_by_its_own_transposition() {
    let b_flat = Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    };
    let bars = (0..4)
        .map(|_| bar(vec![vec![note(Step::C, 5, whole())]]))
        .collect();
    let mut clarinet = part("Clarinet in B flat", bars);
    clarinet.transpose = Some(b_flat);
    // To an instrument at concert pitch, which is not the transposition before,
    // and back.
    let measures = &mut clarinet.staves[0].measures;
    measures[1].attributes.switch = Some(InstrumentSwitch::default());
    measures[3].attributes.switch = Some(InstrumentSwitch {
        transpose: Some(b_flat),
        ..InstrumentSwitch::default()
    });
    let score = score(vec![clarinet]);

    let wanted = [70, 72, 72, 70].map(Key::Pitch);
    assert_eq!(keys(&play(&score)), wanted);
    for (measure, key) in wanted.into_iter().enumerate() {
        let id = id_at(&score, 0, measure, 0, 0);
        assert_eq!(sound_of(&score, id), Some((0, key)), "bar {measure}");
    }
}

#[test]
fn sound_of_a_drum() {
    use NoteheadShape::{Normal, X};
    let events = vec![
        unpitched(Some((Step::C, 5)), Normal),
        unpitched(Some((Step::G, 5)), X),
        unpitched(None, Normal),
        note(Step::D, 4, quarter()),
    ];
    // Drums and pitches in one part, the second of two.
    let drums = drum_part("Bass Drum", Clef::PERCUSSION, events);
    let score = score(vec![
        part("Piano", vec![bar(vec![])]),
        drums.parts[0].clone(),
    ]);
    let id = |event| id_at(&score, 1, 0, 0, event);
    assert_eq!(sound_of(&score, id(0)), Some((1, Key::Drum(38))));
    assert_eq!(sound_of(&score, id(1)), Some((1, Key::Drum(42))));
    // Without a place the part's name says.
    assert_eq!(sound_of(&score, id(2)), Some((1, Key::Drum(36))));
    // A pitched note under a percussion clef is drawn where a drum is.
    assert_eq!(sound_of(&score, id(3)), Some((1, Key::Drum(38))));
}

#[test]
fn sound_of_a_grace_note_a_tied_note_and_a_hidden_note() {
    let mut ornamented = chord(Step::C, 5, quarter());
    ornamented.graces = vec![grace(Step::D, 5), grace(Step::E, 5)];
    let mut hidden = chord(Step::F, 4, quarter());
    hidden.notes[0].visible = false;
    let mut score = one_part(vec![
        bar(vec![vec![
            Event::Chord(ornamented),
            Event::Chord(hidden),
            note(Step::G, 4, half()),
        ]]),
        bar(vec![vec![note(Step::G, 4, whole())]]),
    ]);
    let (held, target) = (id_at(&score, 0, 0, 0, 2), id_at(&score, 0, 1, 0, 0));
    tie(&mut score, 0, held, target);

    let (main, graces) = note_ids(&score, 0, 0, 0);
    assert_eq!(sound_of(&score, main[0]), Some((0, Key::Pitch(72))));
    assert_eq!(sound_of(&score, graces[0]), Some((0, Key::Pitch(74))));
    assert_eq!(sound_of(&score, graces[1]), Some((0, Key::Pitch(76))));
    assert_eq!(
        sound_of(&score, id_at(&score, 0, 0, 0, 1)),
        Some((0, Key::Pitch(65)))
    );
    // `perform` joins the second of two tied notes into the first, which has
    // the same key.
    assert_eq!(sound_of(&score, held), Some((0, Key::Pitch(67))));
    assert_eq!(sound_of(&score, target), Some((0, Key::Pitch(67))));
}

#[test]
fn sound_of_a_cue_note_is_as_silent_as_it_is_in_playing() {
    let mut silent = chord(Step::D, 4, quarter());
    silent.cue = true;
    let mut sounding = chord(Step::E, 4, quarter());
    sounding.cue = true;
    sounding.cue_sounds = true;
    let score = one_part(vec![bar(vec![vec![
        Event::Chord(silent),
        Event::Chord(sounding),
    ]])]);
    assert_eq!(sound_of(&score, id_at(&score, 0, 0, 0, 0)), None);
    assert_eq!(
        sound_of(&score, id_at(&score, 0, 0, 0, 1)),
        Some((0, Key::Pitch(64)))
    );
}

#[test]
fn sound_of_follows_the_clef_changed_inside_the_bar() {
    let mut change = chord(Step::D, 4, quarter());
    change.clef_change = Some(Clef::PERCUSSION);
    let score = one_part(vec![
        bar(vec![vec![
            note(Step::D, 4, quarter()),
            Event::Chord(change),
            note(Step::G, 3, quarter()),
            rest(quarter()),
        ]]),
        // The change is still in force in the next bar.
        bar(vec![vec![note(Step::D, 4, whole())]]),
    ]);
    let found: Vec<_> = [(0, 0), (0, 1), (0, 2), (1, 0)]
        .into_iter()
        .map(|(measure, event)| sound_of(&score, id_at(&score, 0, measure, 0, event)))
        .collect();
    assert_eq!(
        found,
        [
            Some((0, Key::Pitch(62))),
            Some((0, Key::Drum(38))),
            Some((0, Key::Drum(36))),
            Some((0, Key::Drum(38))),
        ]
    );
}

#[test]
fn sound_of_what_is_not_a_note_is_nothing() {
    let score = one_part(vec![bar(vec![vec![
        rest(quarter()),
        note(Step::C, 4, quarter()),
    ]])]);
    let chord_id = {
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[1] else {
            panic!("not a chord");
        };
        chord.id
    };
    let Event::Rest(rest) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        panic!("not a rest");
    };
    assert_eq!(sound_of(&score, rest.id), None);
    assert_eq!(sound_of(&score, chord_id), None);
    assert_eq!(sound_of(&score, score.parts[0].id), None);
    assert_eq!(sound_of(&score, Id::default()), None);
}

#[test]
fn sound_of_is_what_perform_makes_of_every_note() {
    // One of everything that changes a key, over two parts and two staves.
    let mut clarinet = part("Clarinet in B flat", vec![bar(vec![vec![]])]);
    clarinet.transpose = Some(Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    });
    let mut ornamented = chord(Step::C, 5, quarter());
    ornamented.graces = vec![grace(Step::D, 5)];
    let mut hidden = chord(Step::F, 4, quarter());
    hidden.notes[0].visible = false;
    let mut cue = chord(Step::A, 4, quarter());
    cue.cue = true;
    cue.cue_sounds = true;
    let mut change = chord(Step::D, 4, quarter());
    change.clef_change = Some(Clef::PERCUSSION);
    clarinet.staves[0].measures[0].voices[0].events = vec![
        Event::Chord(ornamented),
        Event::Chord(hidden),
        Event::Chord(cue),
        Event::Chord(change),
    ];
    let mut drums = part(
        "Drum Set",
        vec![bar(vec![vec![
            unpitched(Some((Step::F, 4)), NoteheadShape::Normal),
            unpitched(Some((Step::A, 5)), NoteheadShape::Normal),
            note(Step::D, 4, half()),
        ]])],
    );
    drums.staves[0].measures[0].attributes.clef = Some(Clef::PERCUSSION);
    let score = score(vec![clarinet, drums]);

    let performance = play(&score);
    assert_eq!(performance.notes.len(), 8);
    for played in &performance.notes {
        assert_eq!(
            sound_of(&score, played.id),
            Some((played.seat, played.key)),
            "{played:?}"
        );
    }
}

#[test]
fn a_switch_to_what_the_name_tells_keeps_the_parts_sound() {
    let octave_down = Transpose {
        octave_change: -1,
        ..Transpose::default()
    };
    // Names the table of instruments and the sound words read differently.
    for name in ["Bass", "Mandolin"] {
        let mut measures: Vec<Measure> = (0..3)
            .map(|_| bar(vec![vec![note(Step::C, 4, whole())]]))
            .collect();
        for (measure, transpose) in [(1, Some(octave_down)), (2, None)] {
            measures[measure].attributes.switch = Some(InstrumentSwitch {
                transpose,
                ..InstrumentSwitch::default()
            });
        }
        let score = score(vec![part(name, measures)]);
        assert_eq!(seats(&score).len(), 1, "{name}");
        assert!(play(&score).notes.iter().all(|note| note.seat == 0));
    }
}
