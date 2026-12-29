use otofu_model::{
    Articulation, Barline, BreathShape, CaesuraShape, Chord, Clef, Direction, DirectionKind,
    Duration, Event, Grace, Hairpin, Id, Measure, NotePlacement, NoteValue, NoteheadShape, Part,
    Pitch, Rest, Score, Spanner, SpannerKind, Staff, Step, Voice,
};
use otofu_playback::{Key, PPQ, Performance, Tick, perform, played_order, sound_of};

use Articulation::{
    Accent, BreathMark, Caesura, DoubleTongue, DownBow, Fingernails, HalfStopped, Harmonic,
    Marcato, Open, OpenString, SnapPizzicato, SoftAccent, Spiccato, Staccatissimo, Staccato,
    Stopped, Stress, Tenuto, ThumbPosition, TripleTongue, Unstress, UpBow,
};

const Q: Tick = PPQ;
const BAR: Tick = 4 * PPQ;

/// What a quarter note sounds with no mark, and with the common ones.
const PLAIN: Tick = Q * 95 / 100;
const DOTTED: Tick = Q / 2;
const SHORT: Tick = Q / 4;
const BETWEEN: Tick = Q * 3 / 4;

fn quarter() -> Duration {
    Duration::new(NoteValue::Quarter)
}

fn half() -> Duration {
    Duration::new(NoteValue::Half)
}

fn chord(marks: &[Articulation]) -> Chord {
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), quarter());
    chord.articulations = marks.to_vec();
    chord
}

fn marked(marks: &[Articulation]) -> Event {
    Event::Chord(chord(marks))
}

fn rest(duration: Duration) -> Event {
    Event::Rest(Rest::new(duration))
}

/// A quarter note for each entry, up to a bar of four.
fn quarters(marks: &[&[Articulation]]) -> Vec<Event> {
    (0..4)
        .map(|nth| marked(marks.get(nth).copied().unwrap_or(&[])))
        .collect()
}

fn bar(voices: Vec<Vec<Event>>) -> Measure {
    let mut measure = Measure::default();
    for (index, events) in voices.into_iter().enumerate() {
        let mut voice = Voice::new(index as u8 + 1);
        voice.events = events;
        measure.voices.push(voice);
    }
    measure
}

fn plain_bar() -> Measure {
    bar(vec![quarters(&[])])
}

fn staves(staves: Vec<Vec<Measure>>) -> Score {
    let mut score = Score {
        parts: vec![Part {
            staves: staves.into_iter().map(Staff::new).collect(),
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

fn one_staff(measures: Vec<Measure>) -> Score {
    staves(vec![measures])
}

/// One bar of four quarters with the marks given.
fn bar_of(marks: &[&[Articulation]]) -> Score {
    one_staff(vec![bar(vec![quarters(marks)])])
}

fn play(score: &Score) -> Performance {
    perform(score, &played_order(score))
}

/// The lengths of the notes of the first part, by start.
fn lengths(performance: &Performance) -> Vec<Tick> {
    performance.notes.iter().map(|note| note.length).collect()
}

fn lengths_of_staff(performance: &Performance, staff: usize) -> Vec<Tick> {
    performance
        .notes
        .iter()
        .filter(|note| note.staff == staff)
        .map(|note| note.length)
        .collect()
}

fn velocities(performance: &Performance) -> Vec<u8> {
    performance.notes.iter().map(|note| note.velocity).collect()
}

fn event_at(score: &Score, staff: usize, measure: usize, voice: usize, event: usize) -> &Event {
    &score.parts[0].staves[staff].measures[measure].voices[voice].events[event]
}

fn chord_at(score: &Score, staff: usize, measure: usize, voice: usize, event: usize) -> &Chord {
    let Event::Chord(chord) = event_at(score, staff, measure, voice, event) else {
        panic!("not a chord");
    };
    chord
}

/// The chord of voice 0 of staff 0 at `event` of `measure`.
fn id(score: &Score, measure: usize, event: usize) -> Id {
    chord_at(score, 0, measure, 0, event).id
}

fn note_id(score: &Score, measure: usize, event: usize) -> Id {
    chord_at(score, 0, measure, 0, event).notes[0].id
}

fn slur(score: &mut Score, from: Id, to: Id) {
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, from, to));
}

fn slur_at(score: &mut Score, from: (usize, usize), to: (usize, usize)) {
    let (from, to) = (id(score, from.0, from.1), id(score, to.0, to.1));
    slur(score, from, to);
}

fn tie(score: &mut Score, from: Id, to: Id) {
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
}

fn direction(kind: DirectionKind) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset: otofu_model::Beats::default(),
        shift: 0,
        align: None,
    }
}

fn direct(score: &mut Score, event: usize, kind: DirectionKind) {
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[event]
    else {
        panic!("not a chord");
    };
    chord.directions.push(direction(kind));
}

#[test]
fn an_unmarked_note_sounds_95_percent_and_stops_short_of_the_barline() {
    let performance = play(&one_staff(vec![plain_bar(), plain_bar()]));
    assert_eq!(lengths(&performance), [PLAIN; 8]);
    // The same key again after each, and at the end of the bar.
    for note in &performance.notes {
        assert!(note.start % Q + note.length < Q);
    }
    let last = performance.notes.last().expect("notes");
    assert!(last.start + last.length < performance.length);
}

#[test]
fn each_mark_has_its_length() {
    let table: [(&[Articulation], Tick); 12] = [
        (&[Staccato], DOTTED),
        (&[Staccatissimo], SHORT),
        (&[Tenuto], Q),
        (&[Accent], PLAIN),
        (&[Marcato], PLAIN),
        (&[BreathMark(BreathShape::Comma)], BETWEEN),
        (&[BreathMark(BreathShape::Tick)], BETWEEN),
        (&[BreathMark(BreathShape::UpBow)], BETWEEN),
        (&[BreathMark(BreathShape::Salzedo)], BETWEEN),
        // Not a length: the next task plays a caesura, and a bowing is not
        // heard in a General MIDI instrument.
        (&[Caesura(CaesuraShape::Normal)], PLAIN),
        (&[UpBow], PLAIN),
        (&[DownBow], PLAIN),
    ];
    for (marks, length) in table {
        let performance = play(&bar_of(&[&[], marks]));
        assert_eq!(
            lengths(&performance),
            [PLAIN, length, PLAIN, PLAIN],
            "{marks:?}"
        );
    }
}

#[test]
fn a_staccato_and_a_tenuto_together_sound_between_the_two() {
    // What <detached-legato> reads as. 75 %: halfway between 50 % and 100 %.
    let performance = play(&bar_of(&[&[Staccato, Tenuto], &[Tenuto, Staccato]]));
    assert_eq!(lengths(&performance)[..2], [BETWEEN, BETWEEN]);
    // The shorter mark wins over the longer one.
    let performance = play(&bar_of(&[
        &[Staccato, Staccatissimo],
        &[Staccatissimo, Tenuto],
    ]));
    assert_eq!(lengths(&performance)[..2], [SHORT, SHORT]);
}

#[test]
fn accents_add_to_the_velocity_and_combine_with_the_length_marks() {
    let performance = play(&bar_of(&[
        &[Accent],
        &[Marcato],
        &[Accent, Staccato],
        &[Marcato, Staccato],
    ]));
    assert_eq!(velocities(&performance), [95, 105, 95, 105]);
    // An accent leaves the length alone; the others set it.
    assert_eq!(lengths(&performance), [PLAIN, PLAIN, DOTTED, DOTTED]);
    // Both on one chord do not add up: the stronger one counts.
    let performance = play(&bar_of(&[&[Accent, Marcato], &[Marcato, Accent]]));
    assert_eq!(velocities(&performance)[..2], [105, 105]);
}

#[test]
fn an_accent_comes_on_top_of_the_dynamic_and_stays_within_127() {
    let mut score = bar_of(&[&[Accent], &[Accent], &[Marcato], &[]]);
    direct(&mut score, 0, DirectionKind::Dynamic("p".into()));
    direct(&mut score, 1, DirectionKind::Dynamic("sfz".into()));
    direct(&mut score, 2, DirectionKind::Dynamic("ffff".into()));
    // p + accent; sfz is 112, so + accent is 127; ffff is 127 already.
    assert_eq!(velocities(&play(&score)), [65, 127, 127, 127]);

    // The raise of fp is one chord's, and the accent of its chord comes on it.
    let mut score = bar_of(&[&[Accent]]);
    direct(&mut score, 0, DirectionKind::Dynamic("fp".into()));
    assert_eq!(velocities(&play(&score)), [111, 50, 50, 50]);
}

#[test]
fn an_accent_comes_on_top_of_the_hairpin() {
    let mut score = bar_of(&[&[], &[Accent], &[Marcato]]);
    direct(
        &mut score,
        0,
        DirectionKind::HairpinStart {
            number: 1,
            shape: Hairpin::Crescendo,
        },
    );
    direct(&mut score, 3, DirectionKind::HairpinStop { number: 1 });
    // The line alone is 80, 85, 91, 96.
    assert_eq!(velocities(&play(&score)), [80, 100, 116, 96]);
}

#[test]
fn a_chord_gives_all_its_notes_its_marks() {
    let mut triad = chord(&[Staccato, Accent]);
    triad
        .notes
        .push(otofu_model::Note::new(Pitch::new(Step::E, 0, 4)));
    triad
        .notes
        .push(otofu_model::Note::new(Pitch::new(Step::G, 0, 4)));
    let performance = play(&one_staff(vec![bar(vec![vec![
        Event::Chord(triad),
        rest(quarter()),
        rest(half()),
    ]])]));
    assert_eq!(lengths(&performance), [DOTTED; 3]);
    assert_eq!(velocities(&performance), [95; 3]);
}

#[test]
fn a_full_length_note_is_not_cut_by_the_same_key_after_it() {
    let performance = play(&bar_of(&[&[Tenuto], &[Tenuto], &[Tenuto], &[Tenuto]]));
    assert_eq!(lengths(&performance), [Q; 4]);
    for pair in performance.notes.windows(2) {
        // It ends where the next begins and no later, so it sounds in full.
        assert_eq!(pair[0].start + pair[0].length, pair[1].start);
        assert_eq!(pair[0].key, pair[1].key);
    }
    let last = performance.notes.last().expect("notes");
    assert_eq!(last.start + last.length, BAR);
}

#[test]
fn a_note_is_never_shorter_than_a_tick() {
    let note = |ticks: i64, marks: &[Articulation]| {
        let mut chord = chord(marks);
        chord.duration = Duration::Exact(otofu_model::Beats::new(ticks, 4 * PPQ as i64));
        perform(&one_staff(vec![bar(vec![vec![Event::Chord(chord)]])]), &[0]).notes[0].length
    };
    assert_eq!(note(1, &[]), 1);
    assert_eq!(note(1, &[Staccatissimo]), 1);
    assert_eq!(note(3, &[Staccatissimo]), 1);
    assert_eq!(note(2, &[]), 1);
    assert_eq!(note(40, &[Staccato]), 20);
    assert_eq!(note(40, &[]), 38);
    assert_eq!(note(40, &[BreathMark(BreathShape::Comma)]), 30);
}

#[test]
fn grace_notes_keep_their_length_and_take_no_accent() {
    let mut ornamented = chord(&[Staccato, Accent]);
    ornamented.graces = vec![Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth)];
    let performance = play(&one_staff(vec![bar(vec![vec![
        Event::Chord(ornamented),
        rest(quarter()),
        rest(half()),
    ]])]));
    let found: Vec<_> = performance
        .notes
        .iter()
        .map(|note| (note.start, note.length, note.velocity))
        .collect();
    // The note after the grace sounds half of what is left of it.
    assert_eq!(found, [(0, 480, 80), (480, (Q - 480) / 2, 95)]);
}

#[test]
fn drums_follow_the_same_marks() {
    let mut drum = chord(&[Staccato, Accent]);
    drum.notes[0].placement = NotePlacement::Unpitched {
        display: None,
        sound: None,
    };
    let mut measure = bar(vec![vec![
        Event::Chord(drum),
        rest(quarter()),
        rest(half()),
    ]]);
    measure.attributes.clef = Some(Clef::PERCUSSION);
    let performance = play(&one_staff(vec![measure]));
    assert!(matches!(performance.notes[0].key, Key::Drum(_)));
    assert_eq!(lengths(&performance), [DOTTED]);
    assert_eq!(velocities(&performance), [95]);
}

#[test]
fn a_breath_mark_shortens_the_note_before_it() {
    let breath = BreathMark(BreathShape::Comma);
    let performance = play(&bar_of(&[
        &[breath],
        &[breath, Tenuto],
        &[breath, Staccato],
        &[breath, Staccatissimo],
    ]));
    // The shorter of the breath and the other marks counts.
    assert_eq!(lengths(&performance), [BETWEEN, BETWEEN, DOTTED, SHORT]);

    // Also at the end of a slur, and inside one.
    let mut score = bar_of(&[&[breath], &[breath]]);
    slur_at(&mut score, (0, 0), (0, 3));
    assert_eq!(lengths(&play(&score)), [BETWEEN, BETWEEN, Q, PLAIN]);
}

#[test]
fn a_slur_holds_its_notes_to_their_written_end_and_its_last_ends_early() {
    let mut score = bar_of(&[]);
    slur_at(&mut score, (0, 0), (0, 2));
    // The last chord of the slur ends early, as a phrase does; the
    // one after the slur is not under it.
    assert_eq!(lengths(&play(&score)), [Q, Q, PLAIN, PLAIN]);
}

#[test]
fn nested_and_overlapping_slurs_hold_every_note_under_any_of_them() {
    let two_bars = || one_staff(vec![plain_bar(), plain_bar()]);
    let chords =
        |score: &Score| -> Vec<Id> { (0..8).map(|nth| id(score, nth / 4, nth % 4)).collect() };

    let mut score = two_bars();
    let at = chords(&score);
    slur(&mut score, at[0], at[5]);
    slur(&mut score, at[1], at[2]);
    slur(&mut score, at[4], at[7]);
    // 0..5 are under the first, 4..7 under the third; the second lies inside
    // the first and does not end it.
    assert_eq!(lengths(&play(&score)), [Q, Q, Q, Q, Q, Q, Q, PLAIN]);

    // Apart, the early end of each shows.
    let mut score = two_bars();
    let at = chords(&score);
    slur(&mut score, at[0], at[2]);
    slur(&mut score, at[4], at[6]);
    assert_eq!(
        lengths(&play(&score)),
        [Q, Q, PLAIN, PLAIN, Q, Q, PLAIN, PLAIN]
    );
}

#[test]
fn a_slur_over_a_barline_holds_both_sides() {
    let mut score = one_staff(vec![plain_bar(), plain_bar()]);
    slur_at(&mut score, (0, 3), (1, 1));
    assert_eq!(
        lengths(&play(&score)),
        [PLAIN, PLAIN, PLAIN, Q, Q, PLAIN, PLAIN, PLAIN]
    );
    // Starting inside it sounds as if played up to there.
    assert_eq!(lengths(&perform(&score, &[1])), [Q, PLAIN, PLAIN, PLAIN]);
    assert_eq!(lengths(&perform(&score, &[0])), [PLAIN, PLAIN, PLAIN, Q]);
}

#[test]
fn a_slur_over_a_repeat_holds_the_same_notes_each_time() {
    let mut first = plain_bar();
    first.right_barline = Barline::RepeatEnd;
    let mut score = one_staff(vec![first, plain_bar()]);
    slur_at(&mut score, (0, 3), (1, 1));
    assert_eq!(played_order(&score), [0, 0, 1]);
    // Written time counts: the last chord of the repeated bar is under the
    // slur the first time as well, though the next one played is its own bar.
    assert_eq!(
        lengths(&play(&score)),
        [
            PLAIN, PLAIN, PLAIN, Q, //
            PLAIN, PLAIN, PLAIN, Q, //
            Q, PLAIN, PLAIN, PLAIN
        ]
    );
}

#[test]
fn a_slur_between_staves_holds_the_voice_it_starts_in() {
    let mut score = staves(vec![vec![plain_bar()], vec![plain_bar()]]);
    let from = id(&score, 0, 1);
    let to = chord_at(&score, 1, 0, 0, 3).id;
    slur(&mut score, from, to);
    let performance = play(&score);
    // The first staff from its second chord up to the moment of the end; the
    // second staff has only its last chord at the end of the slur.
    assert_eq!(lengths_of_staff(&performance, 0), [PLAIN, Q, Q, PLAIN]);
    assert_eq!(lengths_of_staff(&performance, 1), [PLAIN; 4]);
}

#[test]
fn a_slur_between_voices_holds_the_voice_it_starts_in() {
    let lower = (0..2)
        .map(|_| Event::Chord(Chord::single(Pitch::new(Step::E, 0, 4), half())))
        .collect();
    let mut score = one_staff(vec![bar(vec![quarters(&[]), lower])]);
    let from = id(&score, 0, 0);
    let to = chord_at(&score, 0, 0, 1, 1).id;
    slur(&mut score, from, to);
    let performance = play(&score);
    let of_key = |key| -> Vec<Tick> {
        performance
            .notes
            .iter()
            .filter(|note| note.key == key)
            .map(|note| note.length)
            .collect()
    };
    // The upper voice is held up to the moment of the end, at the third beat;
    // the lower voice has the end of the slur only.
    assert_eq!(of_key(Key::Pitch(60)), [Q, Q, PLAIN, PLAIN]);
    assert_eq!(of_key(Key::Pitch(64)), [2 * Q * 95 / 100; 2]);
}

#[test]
fn a_slur_with_an_end_that_is_not_a_chord_of_the_part_holds_nothing() {
    let mut ornamented = chord(&[]);
    ornamented.graces = vec![Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth)];
    let mut score = one_staff(vec![bar(vec![vec![
        marked(&[]),
        marked(&[]),
        Event::Chord(ornamented),
        marked(&[]),
    ]])]);
    let grace = chord_at(&score, 0, 0, 0, 2).graces[0].id;
    assert!(grace.is_assigned());
    let first = id(&score, 0, 0);
    let last = id(&score, 0, 3);
    // Ends on a grace group, on a note, on nothing; and one that runs back.
    slur(&mut score, first, grace);
    let a_note = note_id(&score, 0, 3);
    slur(&mut score, first, a_note);
    slur(&mut score, first, Id::UNASSIGNED);
    slur(&mut score, Id::UNASSIGNED, last);
    slur(&mut score, last, first);
    let heard: Vec<Tick> = play(&score)
        .notes
        .iter()
        .filter(|note| note.length != 480)
        .map(|note| note.length)
        .collect();
    // The note before the graces gives them their time.
    assert_eq!(heard, [PLAIN, (Q - 480) * 95 / 100, PLAIN, PLAIN]);
}

#[test]
fn a_slur_that_starts_on_a_chord_with_graces_holds_the_note_and_leaves_the_graces() {
    let mut ornamented = chord(&[]);
    ornamented.graces = vec![Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth)];
    let mut score = one_staff(vec![bar(vec![vec![
        Event::Chord(ornamented),
        marked(&[]),
        rest(half()),
    ]])]);
    let (from, to) = (id(&score, 0, 0), id(&score, 0, 1));
    slur(&mut score, from, to);
    let found: Vec<_> = play(&score)
        .notes
        .iter()
        .map(|note| (note.start, note.length))
        .collect();
    assert_eq!(found, [(0, 480), (480, Q - 480), (Q, PLAIN)]);
}

#[test]
fn a_staccato_under_a_slur_is_a_portato() {
    let mut score = bar_of(&[&[], &[Staccato], &[Staccatissimo], &[]]);
    slur_at(&mut score, (0, 0), (0, 3));
    assert_eq!(lengths(&play(&score)), [Q, BETWEEN, SHORT, PLAIN]);
}

#[test]
fn a_tied_note_has_the_length_marks_of_its_last_note_and_the_accent_of_its_first() {
    let pair = |held: &[Articulation], target: &[Articulation]| {
        let mut score = one_staff(vec![bar(vec![vec![
            marked(held),
            marked(target),
            rest(half()),
        ]])]);
        let (from, to) = (note_id(&score, 0, 0), note_id(&score, 0, 1));
        tie(&mut score, from, to);
        let performance = play(&score);
        assert_eq!(performance.notes.len(), 1);
        (performance.notes[0].length, performance.notes[0].velocity)
    };
    // The mark of the last note takes the part of its own length.
    assert_eq!(pair(&[], &[Staccato]), (Q + DOTTED, 80));
    assert_eq!(pair(&[], &[]), (Q + PLAIN, 80));
    assert_eq!(pair(&[], &[Tenuto]), (2 * Q, 80));
    // Marks on the first note of the tie do not count for length.
    assert_eq!(pair(&[Staccato], &[]), (Q + PLAIN, 80));
    assert_eq!(pair(&[Staccatissimo], &[Tenuto]), (2 * Q, 80));
    // The accent is the first's.
    assert_eq!(pair(&[Accent], &[]), (Q + PLAIN, 95));
    assert_eq!(pair(&[], &[Accent]), (Q + PLAIN, 80));
    assert_eq!(pair(&[Marcato], &[Accent, Staccato]), (Q + DOTTED, 105));
}

#[test]
fn a_breath_mark_on_a_tied_chord_counts_only_on_the_last_one() {
    let breath = BreathMark(BreathShape::Comma);
    let mut score = one_staff(vec![bar(vec![vec![
        marked(&[breath]),
        marked(&[]),
        rest(half()),
    ]])]);
    let (from, to) = (note_id(&score, 0, 0), note_id(&score, 0, 1));
    tie(&mut score, from, to);
    assert_eq!(lengths(&play(&score)), [Q + PLAIN]);

    let mut score = one_staff(vec![bar(vec![vec![
        marked(&[]),
        marked(&[breath]),
        rest(half()),
    ]])]);
    let (from, to) = (note_id(&score, 0, 0), note_id(&score, 0, 1));
    tie(&mut score, from, to);
    assert_eq!(lengths(&play(&score)), [Q + BETWEEN]);
}

#[test]
fn a_tied_note_across_a_barline_ends_as_its_last_note_does() {
    let mut score = one_staff(vec![
        bar(vec![vec![
            rest(half()),
            Event::Chord({
                let mut chord = chord(&[]);
                chord.duration = half();
                chord
            }),
        ]]),
        bar(vec![vec![
            Event::Chord({
                let mut chord = chord(&[Staccato]);
                chord.duration = half();
                chord
            }),
            rest(half()),
        ]]),
    ]);
    let (from, to) = (note_id(&score, 0, 1), note_id(&score, 1, 0));
    tie(&mut score, from, to);
    assert_eq!(lengths(&play(&score)), [3 * Q]);
}

#[test]
fn a_tie_over_a_repeat_is_cut_by_each_pass_as_it_is_joined() {
    let half_note = |marks: &[Articulation]| {
        let mut chord = chord(marks);
        chord.duration = half();
        Event::Chord(chord)
    };
    let mut opening = bar(vec![vec![rest(half()), half_note(&[])]]);
    opening.right_barline = Barline::RepeatEnd;
    let after = bar(vec![vec![half_note(&[Staccato]), rest(half())]]);
    let mut score = one_staff(vec![opening, after]);
    let (from, to) = (note_id(&score, 0, 1), note_id(&score, 1, 0));
    tie(&mut score, from, to);
    assert_eq!(played_order(&score), [0, 0, 1]);
    let performance = play(&score);
    let found: Vec<_> = performance
        .notes
        .iter()
        .map(|note| (note.start, note.length))
        .collect();
    // The first pass is not joined: the note sounds on its own, as marked. The
    // second goes on into the staccato note, which sounds half of its length.
    assert_eq!(found, [(2 * Q, 2 * Q * 95 / 100), (BAR + 2 * Q, 2 * Q + Q)]);
}

#[test]
fn a_slur_over_a_tied_note_holds_it_to_its_last_note() {
    let mut score = one_staff(vec![bar(vec![vec![
        marked(&[]),
        marked(&[]),
        marked(&[]),
        marked(&[]),
    ]])]);
    let (from, to) = (note_id(&score, 0, 0), note_id(&score, 0, 1));
    tie(&mut score, from, to);
    slur_at(&mut score, (0, 0), (0, 3));
    // The tied note and the third chord are under the slur; the fourth is its end.
    assert_eq!(lengths(&play(&score)), [2 * Q, Q, PLAIN]);
}

#[test]
fn the_bars_and_the_end_do_not_depend_on_the_length_of_notes() {
    let marks: [&[Articulation]; 4] = [
        &[Staccatissimo],
        &[BreathMark(BreathShape::Comma), Accent],
        &[Tenuto],
        &[Staccato],
    ];
    let build = |with_marks: bool| {
        let mut first = bar(vec![quarters(if with_marks { &marks } else { &[] })]);
        first.right_barline = Barline::RepeatEnd;
        let mut score = one_staff(vec![first, bar(vec![quarters(&[])])]);
        if with_marks {
            slur_at(&mut score, (1, 0), (1, 2));
        }
        score
    };
    let (plain, heard) = (play(&build(false)), play(&build(true)));
    assert_eq!(plain.bars, heard.bars);
    assert_eq!(plain.length, heard.length);
    assert_eq!(plain.tempos, heard.tempos);
    for at in (0..=plain.length + 1).step_by(PPQ as usize / 4) {
        assert_eq!(plain.moment_at(at), heard.moment_at(at), "at {at}");
    }
    // The notes begin where they did.
    let starts = |performance: &Performance| -> Vec<Tick> {
        performance.notes.iter().map(|note| note.start).collect()
    };
    assert_eq!(starts(&plain), starts(&heard));
    assert_ne!(lengths(&plain), lengths(&heard));
}

#[test]
fn a_single_sounded_note_is_untouched() {
    let mut score = bar_of(&[&[Staccatissimo, Accent], &[Tenuto]]);
    slur_at(&mut score, (0, 0), (0, 2));
    let performance = play(&score);
    for nth in 0..performance.notes.len() {
        assert_eq!(
            sound_of(&score, note_id(&score, 0, nth)),
            Some((0, Key::Pitch(60)))
        );
    }
    assert_eq!(performance.notes.len(), 4);
}

#[test]
fn many_slurs_cost_no_more_than_their_chords() {
    // A search through the score for each slur would take minutes.
    let count = 20_000;
    let mut score = one_staff((0..count).map(|_| plain_bar()).collect());
    let last = id(&score, count - 1, 3);
    let first = id(&score, 0, 0);
    slur(&mut score, first, last);
    for measure in 0..count {
        let (from, to) = (id(&score, measure, 0), id(&score, measure, 3));
        slur(&mut score, from, to);
    }
    let performance = play(&score);
    let found = lengths(&performance);
    assert_eq!(found.len(), count * 4);
    assert!(found[..found.len() - 1].iter().all(|&length| length == Q));
    assert_eq!(found[found.len() - 1], PLAIN);
}

#[test]
fn a_rest_in_the_slurs_voice_does_not_end_it() {
    // A rest in the slur's voice has no note to hold and does not end it.
    let mut score = one_staff(vec![bar(vec![vec![
        marked(&[]),
        rest(quarter()),
        marked(&[]),
        marked(&[]),
    ]])]);
    let (from, to) = (id(&score, 0, 0), id(&score, 0, 3));
    slur(&mut score, from, to);
    assert_eq!(lengths(&play(&score)), [Q, Q, PLAIN]);
}

#[test]
fn a_breath_mark_on_a_chord_with_one_note_tied_shortens_the_other() {
    let mut held = chord(&[BreathMark(BreathShape::Comma)]);
    held.notes
        .push(otofu_model::Note::new(Pitch::new(Step::E, 0, 4)));
    let mut score = one_staff(vec![bar(vec![vec![
        Event::Chord(held),
        marked(&[]),
        rest(half()),
    ]])]);
    let (from, to) = (note_id(&score, 0, 0), note_id(&score, 0, 1));
    tie(&mut score, from, to);
    let found: Vec<_> = play(&score)
        .notes
        .iter()
        .map(|note| (note.key, note.length))
        .collect();
    // The tied note goes on through the next chord, which has no breath mark.
    assert_eq!(
        found,
        [(Key::Pitch(60), Q + PLAIN), (Key::Pitch(64), BETWEEN)]
    );
}

#[test]
fn a_slur_that_ends_on_a_chord_with_graces_leaves_that_chord_ending_early() {
    let mut ornamented = chord(&[]);
    ornamented.graces = vec![Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth)];
    let mut score = one_staff(vec![bar(vec![vec![
        marked(&[]),
        Event::Chord(ornamented),
        rest(half()),
    ]])]);
    slur_at(&mut score, (0, 0), (0, 1));
    let found: Vec<_> = play(&score)
        .notes
        .iter()
        .map(|note| (note.start, note.length))
        .collect();
    assert_eq!(found, [(0, Q - 480), (Q - 480, 480), (Q, PLAIN)]);
}

#[test]
fn many_separate_slurs_cost_no_more_than_their_chords() {
    let count = 20_000;
    let mut score = one_staff((0..count).map(|_| plain_bar()).collect());
    for measure in 0..count {
        slur_at(&mut score, (measure, 0), (measure, 3));
    }
    let found = lengths(&play(&score));
    assert_eq!(found.len(), count * 4);
    for bar in found.chunks(4) {
        assert_eq!(bar, [Q, Q, Q, PLAIN]);
    }
}

/// A quarter note of the drum drawn on the top space, where the hi-hat is.
fn hat(head: NoteheadShape, sound: Option<u8>, marks: &[Articulation]) -> Chord {
    let mut chord = chord(marks);
    chord.notes[0].placement = NotePlacement::Unpitched {
        display: Some((Step::G, 5)),
        sound,
    };
    chord.notes[0].head = head;
    chord
}

fn drum_bar(chords: Vec<Chord>) -> Score {
    let mut measure = bar(vec![chords.into_iter().map(Event::Chord).collect()]);
    measure.attributes.clef = Some(Clef::PERCUSSION);
    one_staff(vec![measure])
}

fn keys(performance: &Performance) -> Vec<Key> {
    performance.notes.iter().map(|note| note.key).collect()
}

const CLOSED: Key = Key::Drum(42);
const OPENED: Key = Key::Drum(46);

#[test]
fn playing_marks_spiccato_is_as_short_as_staccato() {
    let performance = play(&bar_of(&[
        &[Spiccato],
        &[Spiccato, Tenuto],
        &[Spiccato, Staccatissimo],
        &[Spiccato, Accent],
    ]));
    assert_eq!(lengths(&performance), [DOTTED, BETWEEN, SHORT, DOTTED]);
    assert_eq!(velocities(&performance), [80, 80, 80, 95]);

    // Under a slur, as a staccato is.
    let mut score = bar_of(&[&[Spiccato], &[Spiccato]]);
    slur_at(&mut score, (0, 0), (0, 2));
    assert_eq!(lengths(&play(&score))[..2], [BETWEEN, BETWEEN]);
}

#[test]
fn playing_marks_soft_accent_and_stress_add_to_the_strength() {
    let performance = play(&bar_of(&[&[SoftAccent], &[Stress], &[SoftAccent, Stress]]));
    assert_eq!(velocities(&performance), [88, 88, 88, 80]);
    assert_eq!(lengths(&performance), [PLAIN; 4]);

    // The strongest of several counts.
    let performance = play(&bar_of(&[
        &[Stress, Accent],
        &[SoftAccent, Marcato],
        &[Stress, Staccato],
    ]));
    assert_eq!(velocities(&performance)[..3], [95, 105, 88]);
    assert_eq!(lengths(&performance)[2], DOTTED);

    let mut score = bar_of(&[&[Stress]]);
    direct(&mut score, 0, DirectionKind::Dynamic("ffff".into()));
    assert_eq!(velocities(&play(&score))[0], 127);
}

#[test]
fn playing_marks_open_and_close_the_hi_hat() {
    use NoteheadShape::{CircleX, X};

    // Read off the head, and as the note states it.
    for (closed, open) in [(None, None), (Some(42), Some(46))] {
        let score = drum_bar(vec![
            hat(X, closed, &[Open]),
            hat(X, closed, &[HalfStopped]),
            hat(X, closed, &[Stopped]),
            hat(X, closed, &[]),
        ]);
        assert_eq!(keys(&play(&score)), [OPENED, OPENED, CLOSED, CLOSED]);
        let score = drum_bar(vec![
            hat(CircleX, open, &[Stopped]),
            hat(CircleX, open, &[Open]),
            hat(CircleX, open, &[HalfStopped]),
            // Both signs, as only a file has them: the key changes once.
            hat(CircleX, open, &[Stopped, Open]),
        ]);
        assert_eq!(keys(&play(&score)), [CLOSED, OPENED, OPENED, CLOSED]);
        // A click sounds what playback does.
        let first = id(&score, 0, 0);
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
            panic!("not a chord");
        };
        assert_eq!(chord.id, first);
        assert_eq!(
            sound_of(&score, chord.notes[0].id).map(|(_, key)| key),
            Some(CLOSED)
        );
    }

    // A pitched note on a drum staff is the drum at its place: under the
    // percussion clef, A4 stands on the top space.
    let mut struck = chord(&[Open]);
    struck.notes[0] = otofu_model::Note::new(Pitch::new(Step::A, 0, 4));
    struck.notes[0].head = X;
    assert_eq!(keys(&play(&drum_bar(vec![struck]))), [OPENED]);

    // The marks are the chord's, not its grace notes'.
    let mut flam = hat(X, None, &[Open]);
    flam.graces = vec![Grace::single(Pitch::new(Step::A, 0, 4), NoteValue::Eighth)];
    flam.graces[0].notes[0] = hat(X, None, &[]).notes.remove(0);
    let score = drum_bar(vec![flam]);
    assert_eq!(keys(&play(&score)), [CLOSED, OPENED]);
    let grace = chord_at(&score, 0, 0, 0, 0).graces[0].notes[0].id;
    assert_eq!(sound_of(&score, grace).map(|(_, key)| key), Some(CLOSED));

    // Cut at a barline, the mark stays on the first piece; the tie holds.
    let tied = |marks: &[Articulation]| {
        let measure = |marks: &[Articulation]| {
            bar(vec![vec![
                Event::Chord(hat(X, None, marks)),
                rest(quarter()),
                rest(half()),
            ]])
        };
        let mut score = drum_bar(Vec::new());
        score.parts[0].staves[0].measures = vec![measure(marks), measure(&[])];
        score.parts[0].staves[0].measures[0].attributes.clef = Some(Clef::PERCUSSION);
        score.assign_ids();
        let (from, to) = (note_id(&score, 0, 0), note_id(&score, 1, 0));
        tie(&mut score, from, to);
        keys(&play(&score))
    };
    assert_eq!(tied(&[Open]), [OPENED]);
    assert_eq!(tied(&[]), [CLOSED]);

    // Neither a snare nor a pitched note of the same number changes.
    let mut snare = chord(&[Open]);
    snare.notes[0].placement = NotePlacement::Unpitched {
        display: Some((Step::C, 5)),
        sound: Some(38),
    };
    assert_eq!(keys(&play(&drum_bar(vec![snare]))), [Key::Drum(38)]);
    let pitched = |alter, octave, marks: &[Articulation]| {
        let mut chord = chord(marks);
        chord.notes[0] = otofu_model::Note::new(Pitch::new(Step::F, alter, octave));
        keys(&play(&one_staff(vec![bar(vec![vec![Event::Chord(
            chord,
        )]])])))
    };
    assert_eq!(pitched(1, 2, &[Open]), [Key::Pitch(42)]);
    assert_eq!(pitched(1, 2, &[HalfStopped]), [Key::Pitch(42)]);
}

#[test]
fn playing_marks_of_technique_are_silent() {
    let marks = [
        Harmonic,
        OpenString,
        ThumbPosition,
        SnapPizzicato,
        Fingernails,
        DoubleTongue,
        TripleTongue,
        Unstress,
        // On a pitched note these three are a brass player's, with no sound.
        Stopped,
        HalfStopped,
        Open,
    ];
    let plain = play(&bar_of(&[]));
    for mark in marks {
        assert_eq!(play(&bar_of(&[&[mark]])).notes, plain.notes, "{mark:?}");
    }
}
