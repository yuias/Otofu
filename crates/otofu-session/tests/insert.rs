//! Entering an event in insert mode: the later events of the voice move later
//! and the rests after the entry point absorb the push.

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_engrave::place::Spot;
use otofu_engrave::staffpos::MIDDLE_POSITION;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Barline, BeamAction, Beats, Blank, Chord, Clef, Command, Direction, DirectionKind,
    Duration, Enclosure, Event, Fermata, Harmony, Id, Lyric, LyricAlign, Note, NoteValue, Pitch,
    Placement, Rest, Score, Spanner, SpannerKind, Step, Syllabic, TREMOLO_PAIR_RATIO,
    TimeSignature, Tremolo, TupletRatio, Voice,
};
use otofu_session::{BarAt, BarRange, Caret, Entry, EntryMode, Session};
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

fn beats(numerator: i64, denominator: i64) -> Beats {
    Beats::new(numerator, denominator)
}

/// One treble staff of four-four, one bar for each entry, holding whatever
/// events it is given.
fn scored(bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        measures: bars.len().max(1) as u32,
        ..Blank::default()
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

/// Makes the first bar a full one, whatever its first voice holds: a second
/// voice a whole note long.
fn in_a_full_bar(mut score: Score) -> Score {
    let mut second = Voice::new(2);
    second.events.push(note(Step::C, NoteValue::Whole));
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    score
}

fn note(step: Step, value: NoteValue) -> Event {
    Event::Chord(Chord::single(Pitch::new(step, 0, 4), Duration::new(value)))
}

fn quarter_at(step: Step) -> Event {
    note(step, NoteValue::Quarter)
}

fn rest_of(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

fn whole_rest() -> Event {
    Event::Rest(Rest::new(Duration::Measure))
}

/// Where a click falls, as the nearest onset it names.
fn at(measure: usize, onset: Beats) -> Spot {
    Spot {
        part: 0,
        staff: 0,
        measure,
        position: MIDDLE_POSITION,
        before: onset,
        after: onset + beats(1, 4),
        across: 0.0,
    }
}

fn entering(session: &Session, spot: Spot, event: Event, mode: EntryMode) -> Entry {
    session
        .entry(spot, None, event, mode)
        .expect("the entry should be taken")
}

fn events_of(score: &Score, measure: usize) -> &Vec<Event> {
    &score.parts[0].staves[0].measures[measure].voices[0].events
}

fn events(session: &Session, measure: usize) -> &Vec<Event> {
    &session.score().parts[0].staves[0].measures[measure].voices[0].events
}

fn id_of(score: &Score, measure: usize, index: usize) -> Id {
    score.parts[0].staves[0].measures[measure].voices[0].events[index].id()
}

fn note_ids(event: &Event) -> Vec<Id> {
    match event {
        Event::Chord(chord) => chord.notes.iter().map(|note| note.id).collect(),
        Event::Rest(_) => panic!("expected a chord"),
    }
}

/// The written values of a voice, which is how a bar reads at a glance, with
/// whether each is a rest, since a chord and a rest of one value read alike.
fn shape(events: &[Event]) -> Vec<(bool, Duration)> {
    events
        .iter()
        .map(|event| (matches!(event, Event::Rest(_)), event.duration()))
        .collect()
}

fn chord(duration: Duration) -> (bool, Duration) {
    (false, duration)
}

fn rest(duration: Duration) -> (bool, Duration) {
    (true, duration)
}

fn q() -> Duration {
    Duration::new(NoteValue::Quarter)
}

fn length(events: &[Event]) -> Beats {
    events
        .iter()
        .map(|event| event.whole_notes(&TimeSignature::new(4, 4)))
        .sum()
}

fn identity(score: &Score) -> (Vec<Id>, BTreeSet<Id>) {
    let mut event_ids = Vec::new();
    let mut spanner_ids = BTreeSet::new();
    for part in &score.parts {
        spanner_ids.extend(part.spanners.iter().map(|spanner| spanner.id));
        for staff in &part.staves {
            for measure in &staff.measures {
                for voice in &measure.voices {
                    for event in &voice.events {
                        event_ids.extend(event.ids());
                    }
                }
            }
        }
    }
    (event_ids, spanner_ids)
}

/// Checks that an undo restored not just the same music but the same things:
/// every event, note, grace and spanner keeping the id it had before.
fn assert_restored(after: &Score, before: &Score) {
    assert_eq!(after, before, "the music differs");
    assert_eq!(identity(after), identity(before), "the ids drifted");
}

fn assert_ids_unique(score: &Score) {
    let ids: Vec<Id> = score.ids().collect();
    let unique: BTreeSet<Id> = ids.iter().copied().collect();
    assert_eq!(ids.len(), unique.len(), "an id names two things");
}

fn dynamic(text: &str, offset: Beats) -> Direction {
    Direction {
        kind: DirectionKind::Dynamic(text.to_owned()),
        placement: None,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    }
}

#[test]
fn inserting_quarters_into_a_whole_rest_fills_the_bar_from_the_left() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![vec![whole_rest()], vec![whole_rest()]]), font);
    let second_bar = session.score().parts[0].staves[0].measures[1].clone();
    let second_bar_ids = session.score().parts[0].staves[0].measures[1].voices[0].events[0].ids();

    // Each click lands at the start of what is left of the rest.
    for (step, onset) in [Step::C, Step::D, Step::E, Step::F]
        .into_iter()
        .zip([0, 1, 2, 3])
    {
        let entry = entering(
            &session,
            at(0, beats(onset, 4)),
            quarter_at(step),
            EntryMode::Insert,
        );
        assert_eq!(entry.onset, beats(onset, 4));
        session.apply(entry.commands).expect("the batch applies");
        assert_eq!(length(events(&session, 0)), beats(1, 1), "the bar grew");
    }

    assert_eq!(
        shape(events(&session, 0)),
        vec![chord(q()), chord(q()), chord(q()), chord(q())]
    );
    let steps: Vec<_> = events(&session, 0)
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.notes[0].pitch().map(|pitch| pitch.step),
            Event::Rest(_) => None,
        })
        .collect();
    assert_eq!(
        steps,
        [Step::C, Step::D, Step::E, Step::F].map(Some).to_vec()
    );
    assert_eq!(
        session.score().parts[0].staves[0].measures[1],
        second_bar,
        "the next bar was not touched"
    );
    assert_eq!(
        session.score().parts[0].staves[0].measures[1].voices[0].events[0].ids(),
        second_bar_ids
    );
    assert_ids_unique(session.score());
}

#[test]
fn a_quarter_on_the_rest_after_three_quarters_takes_the_rest() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        rest_of(NoteValue::Quarter),
    ]]);
    let kept: Vec<Id> = (0..3).map(|index| id_of(&score, 0, index)).collect();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(3, 4)),
        quarter_at(Step::F),
        EntryMode::Insert,
    );
    assert_eq!(entry.onset, beats(3, 4));
    let removals: Vec<_> = entry
        .commands
        .iter()
        .filter(|command| matches!(command, Command::RemoveEvent { .. }))
        .collect();
    assert_eq!(removals.len(), 1, "only the rest comes out");
    let entered = entry.entered.clone();
    session.apply(entry.commands).expect("the batch applies");

    let bar = events(&session, 0);
    assert_eq!(
        shape(bar),
        vec![chord(q()), chord(q()), chord(q()), chord(q())]
    );
    assert_eq!(
        (0..3).map(|index| bar[index].id()).collect::<Vec<_>>(),
        kept,
        "nothing moved"
    );
    assert_eq!(entered, note_ids(&bar[3]));
}

#[test]
fn an_eighth_on_a_quarter_rest_leaves_an_eighth_rest_in_both_modes() {
    font_or_skip!();
    let eighth = Duration::new(NoteValue::Eighth);
    let bar = || {
        scored(vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            rest_of(NoteValue::Quarter),
        ]])
    };
    for mode in [EntryMode::Insert, EntryMode::Overwrite] {
        let mut session = opened(bar(), font_or_skip!());
        let entry = entering(
            &session,
            at(0, beats(3, 4)),
            note(Step::F, NoteValue::Eighth),
            mode,
        );
        session.apply(entry.commands).expect("the batch applies");
        assert_eq!(
            shape(events(&session, 0)),
            vec![
                chord(q()),
                chord(q()),
                chord(q()),
                chord(eighth),
                rest(eighth)
            ],
            "{mode:?}"
        );
        assert_eq!(length(events(&session, 0)), beats(1, 1), "{mode:?}");
    }
}

#[test]
fn inserting_on_a_note_pushes_it_into_the_rest_after_it() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        rest_of(NoteValue::Quarter),
        rest_of(NoteValue::Quarter),
    ]]);
    let (c, d) = (id_of(&score, 0, 0), id_of(&score, 0, 1));
    let slur = Spanner::new(SpannerKind::Slur, c, d);
    score.parts[0].spanners.push(slur);
    score.assign_ids();
    let slur_id = score.parts[0].spanners[0].id;
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    assert_eq!(entry.onset, beats(1, 4));
    let entered = entry.entered.clone();
    session.apply(entry.commands).expect("the batch applies");

    let bar = events(&session, 0);
    assert_eq!(
        shape(bar),
        vec![chord(q()), chord(q()), chord(q()), rest(q())]
    );
    assert_eq!(bar[0].id(), c);
    assert_eq!(entered, note_ids(&bar[1]));
    assert_eq!(bar[2].id(), d, "D was moved, not copied");
    let curves = &session.score().parts[0].spanners;
    assert_eq!(curves.len(), 1);
    assert_eq!(
        (curves[0].id, curves[0].kind, curves[0].from, curves[0].to),
        (slur_id, SpannerKind::Slur, c, d),
        "the slur still runs from C to D"
    );
    assert_ids_unique(session.score());
}

#[test]
fn inserting_between_tied_notes_drops_the_tie() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::C),
        quarter_at(Step::D),
        rest_of(NoteValue::Quarter),
    ]]);
    let ties = (id_of(&score, 0, 0), id_of(&score, 0, 1));
    let from = note_ids(&score.parts[0].staves[0].measures[0].voices[0].events[0])[0];
    let to = note_ids(&score.parts[0].staves[0].measures[0].voices[0].events[1])[0];
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    score.assign_ids();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let bar = events(&session, 0);
    assert_eq!(
        shape(bar),
        vec![chord(q()), chord(q()), chord(q()), chord(q())]
    );
    assert_eq!((bar[0].id(), bar[2].id()), ties, "both Cs were kept");
    assert!(
        session.score().parts[0].spanners.is_empty(),
        "the tie would jump over the entered note"
    );
    assert_ids_unique(session.score());
}

#[test]
fn an_absorbed_rest_leaves_its_dynamic_at_its_bar_position() {
    let font = font_or_skip!();
    let mut absorbed = rest_of(NoteValue::Quarter);
    absorbed
        .directions_mut()
        .push(dynamic("p", Beats::from_integer(0)));
    let mut session = opened(
        scored(vec![vec![
            quarter_at(Step::C),
            absorbed,
            rest_of(NoteValue::Half),
        ]]),
        font,
    );

    // Eighth of a push at the start: the dynamic stood a quarter in, which is
    // an eighth after where C now begins.
    let entry = entering(
        &session,
        at(0, beats(0, 1)),
        note(Step::B, NoteValue::Eighth),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let eighth = Duration::new(NoteValue::Eighth);
    let bar = events(&session, 0);
    assert_eq!(
        shape(bar),
        vec![
            chord(eighth),
            chord(q()),
            rest(eighth),
            rest(Duration::new(NoteValue::Half))
        ]
    );
    assert_eq!(
        bar[1].directions(),
        [dynamic("p", beats(1, 8))],
        "the dynamic stays a quarter into the bar, now an eighth after C"
    );
    assert!(bar[2].directions().is_empty());
}

#[test]
fn a_rest_with_a_fermata_is_pushed_not_absorbed() {
    let font = font_or_skip!();
    let mut held = rest_of(NoteValue::Quarter);
    if let Event::Rest(rest) = &mut held {
        rest.fermata = Some(Fermata::default());
    }
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        held,
        rest_of(NoteValue::Quarter),
    ]]);
    let (d, fermata_rest) = (id_of(&score, 0, 1), id_of(&score, 0, 2));
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let bar = events(&session, 0);
    assert_eq!(
        shape(bar),
        vec![chord(q()), chord(q()), chord(q()), rest(q())]
    );
    assert_eq!(bar[2].id(), d);
    assert_eq!(bar[3].id(), fermata_rest, "the fermata rest was moved");
    assert!(bar[3].fermata().is_some(), "and kept its fermata");
}

#[test]
fn a_short_voice_takes_the_push_in_its_unwritten_tail() {
    let font = font_or_skip!();
    let score = in_a_full_bar(scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]));
    let d = id_of(&score, 0, 1);
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let bar = events(&session, 0);
    assert_eq!(
        shape(bar),
        vec![chord(q()), chord(q()), chord(q()), rest(q())],
        "the silence nobody wrote is written out as rests"
    );
    assert_eq!(bar[2].id(), d);
    assert_eq!(length(bar), beats(1, 1));
}

#[test]
fn a_tie_leaving_the_event_at_the_onset_stays() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::D),
        rest_of(NoteValue::Quarter),
    ]]);
    let bar = &score.parts[0].staves[0].measures[0].voices[0].events;
    let (from, to) = (note_ids(&bar[1])[0], note_ids(&bar[2])[0]);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    score.assign_ids();
    let tie = score.parts[0].spanners[0].id;
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let curves = &session.score().parts[0].spanners;
    assert_eq!(curves.len(), 1);
    assert_eq!(
        (curves[0].id, curves[0].from, curves[0].to),
        (tie, from, to),
        "both ends moved together, so the tie stands"
    );
}

#[test]
fn a_click_inside_a_rest_splits_it_and_keeps_what_it_carried() {
    let font = font_or_skip!();
    let mut whole = whole_rest();
    whole
        .directions_mut()
        .push(dynamic("mf", Beats::from_integer(0)));
    let score = scored(vec![vec![whole]]);
    let rest_id = id_of(&score, 0, 0);
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 2)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    assert_eq!(entry.onset, beats(1, 2));
    session.apply(entry.commands).expect("the batch applies");

    let half = Duration::new(NoteValue::Half);
    let bar = events(&session, 0);
    assert_eq!(shape(bar), vec![rest(half), chord(q()), rest(q())]);
    assert_eq!(
        bar[0].id(),
        rest_id,
        "the part before the click is the rest"
    );
    assert_eq!(bar[0].directions(), [dynamic("mf", Beats::from_integer(0))]);
    assert!(bar[1].directions().is_empty() && bar[2].directions().is_empty());
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_click_past_the_written_voice_writes_the_gap_as_rests() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]);
    let mut session = opened(in_a_full_bar(score), font);

    let entry = entering(
        &session,
        at(0, beats(3, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    assert_eq!(entry.onset, beats(3, 4));
    session.apply(entry.commands).expect("the batch applies");

    assert_eq!(
        shape(events(&session, 0)),
        vec![chord(q()), chord(q()), rest(q()), chord(q())]
    );
}

#[test]
fn inserting_clears_explicit_beams_in_the_bar() {
    let font = font_or_skip!();
    let beamed = |step, beam| {
        let mut event = note(step, NoteValue::Eighth);
        if let Event::Chord(chord) = &mut event {
            chord.beams = vec![beam];
        }
        event
    };
    let mut session = opened(
        scored(vec![vec![
            beamed(Step::C, BeamAction::Begin),
            beamed(Step::D, BeamAction::Continue),
            beamed(Step::E, BeamAction::Continue),
            beamed(Step::F, BeamAction::End),
            rest_of(NoteValue::Half),
        ]]),
        font,
    );

    let entry = entering(
        &session,
        at(0, beats(1, 8)),
        note(Step::B, NoteValue::Eighth),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let bar = events(&session, 0);
    let chords: Vec<&Chord> = bar
        .iter()
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .collect();
    assert_eq!(chords.len(), 5);
    assert!(
        chords.iter().all(|chord| chord.beams.is_empty()),
        "the kept C and the moved D, E and F alike are beamed by the metre again"
    );
}

#[test]
fn an_insert_undoes_as_one_batch() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        rest_of(NoteValue::Half),
    ]]);
    let (c, d) = (id_of(&score, 0, 0), id_of(&score, 0, 1));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, c, d));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");
    let after = session.score().clone();
    assert_ne!(after, before);
    assert_ids_unique(&after);

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
    assert!(!session.can_undo(), "the click was one batch");

    session.redo().expect("redo");
    assert_eq!(session.score(), &after);
    assert_ids_unique(session.score());
}

fn steps_of(events: &[Event]) -> Vec<Option<Step>> {
    events
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.notes[0].pitch().map(|pitch| pitch.step),
            Event::Rest(_) => None,
        })
        .collect()
}

/// The rests a bar of `time` writes for silence from `from` of length `span`.
fn rests_for(time: &TimeSignature, from: Beats, span: Beats) -> Vec<(bool, Duration)> {
    time.rests(from, span).into_iter().map(rest).collect()
}

fn sum_in(events: &[Event], time: &TimeSignature) -> Beats {
    events.iter().map(|event| event.whole_notes(time)).sum()
}

#[test]
fn inserting_into_a_full_bar_pushes_the_last_quarter_into_the_next_bar() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ],
        vec![whole_rest()],
        vec![whole_rest()],
    ]);
    let ids: Vec<Id> = (0..4).map(|index| id_of(&score, 0, index)).collect();
    let third_bar = score.parts[0].staves[0].measures[2].clone();
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    assert_eq!(entry.onset, beats(1, 4));
    let entered = entry.entered.clone();
    session.apply(entry.commands).expect("the batch applies");

    let first = events(&session, 0);
    assert_eq!(shape(first), vec![chord(q()); 4]);
    assert_eq!(
        steps_of(first),
        [Step::C, Step::B, Step::D, Step::E].map(Some).to_vec()
    );
    assert_eq!(
        [first[0].id(), first[2].id(), first[3].id()],
        [ids[0], ids[1], ids[2]],
        "C, D and E were kept"
    );
    assert_eq!(entered, note_ids(&first[1]));

    let second = events(&session, 1);
    let mut expected = vec![chord(q())];
    expected.extend(rests_for(
        &TimeSignature::new(4, 4),
        beats(1, 4),
        beats(3, 4),
    ));
    assert_eq!(shape(second), expected);
    assert_eq!(second[0].id(), ids[3], "F was moved, not copied");
    assert_eq!(length(second), beats(1, 1));
    assert_eq!(
        session.score().parts[0].staves[0].measures[2],
        third_bar,
        "the bar after is untouched"
    );
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
    assert!(!session.can_undo(), "the click was one batch");
}

#[test]
fn a_slur_and_a_lyric_travel_with_a_pushed_chord() {
    let font = font_or_skip!();
    let mut sung = quarter_at(Step::F);
    if let Event::Chord(chord) = &mut sung {
        chord.lyrics.push(Lyric {
            number: 1,
            text: "la".to_owned(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::default(),
        });
    }
    let mut score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            sung,
        ],
        vec![whole_rest()],
    ]);
    let (e, f) = (id_of(&score, 0, 2), id_of(&score, 0, 3));
    let moved_event = score.parts[0].staves[0].measures[0].voices[0].events[3].clone();
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, e, f));
    score.assign_ids();
    let slur = score.parts[0].spanners[0];
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let second = events(&session, 1);
    assert_eq!(second[0], moved_event, "the chord arrived as it was");
    let Event::Chord(arrived) = &second[0] else {
        panic!("expected a chord");
    };
    assert_eq!(arrived.lyrics[0].text, "la");
    assert_eq!(
        session.score().parts[0].spanners,
        vec![slur],
        "the slur runs on from E to F across the barline"
    );
    assert_ids_unique(session.score());
}

#[test]
fn the_push_follows_the_voice_by_number_into_a_bar_without_it() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![whole_rest()], vec![whole_rest()]]);
    let mut lower = Voice::new(2);
    lower.events = vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ];
    score.parts[0].staves[0].measures[0].voices.push(lower);
    score.assign_ids();
    let before = score.clone();
    let measures = &before.parts[0].staves[0].measures;
    let (upper_first, upper_second) =
        (measures[0].voices[0].clone(), measures[1].voices[0].clone());
    let f = measures[0].voices[1].events[3].id();
    let mut session = opened(score, font);

    let entry = session
        .entry(
            at(0, beats(1, 4)),
            Some(2),
            quarter_at(Step::B),
            EntryMode::Insert,
        )
        .expect("the entry should be taken");
    session.apply(entry.commands).expect("the batch applies");

    let measures = &session.score().parts[0].staves[0].measures;
    assert_eq!(
        measures[0].voices[0], upper_first,
        "voice 1 was not touched"
    );
    assert_eq!(measures[1].voices[0], upper_second);
    let numbers: Vec<u8> = measures[1]
        .voices
        .iter()
        .map(|voice| voice.number)
        .collect();
    assert_eq!(numbers, [1, 2], "the next bar gained the voice");
    let carried = &measures[1].voices[1].events;
    let mut expected = vec![chord(q())];
    expected.extend(rests_for(
        &TimeSignature::new(4, 4),
        beats(1, 4),
        beats(3, 4),
    ));
    assert_eq!(shape(carried), expected);
    assert_eq!(carried[0].id(), f);
    assert_eq!(
        steps_of(&measures[0].voices[1].events),
        [Step::C, Step::B, Step::D, Step::E].map(Some).to_vec()
    );
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_bar_under_another_metre_fills_to_its_own_metre() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ],
        vec![whole_rest()],
        vec![whole_rest()],
    ]);
    let three_four = TimeSignature::new(3, 4);
    score.parts[0].staves[0].measures[1].attributes.time = Some(three_four.clone());
    let before = score.clone();
    let f = id_of(&score, 0, 3);
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let second = events(&session, 1);
    assert_eq!(
        shape(second),
        vec![chord(q()), rest(q()), rest(q())],
        "the rest of the bar is spelled for three-four"
    );
    assert_eq!(second[0].id(), f);
    assert_eq!(sum_in(second, &three_four), beats(3, 4));
    assert_eq!(length(events(&session, 0)), beats(1, 1));
    assert_eq!(
        session.score().parts[0].staves[0].measures[2],
        before.parts[0].staves[0].measures[2],
        "the bar after is untouched"
    );

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn other_voices_and_staves_are_untouched() {
    let font = font_or_skip!();
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        measures: 2,
        ..Blank::default()
    });
    let quarters = |steps: [Step; 4]| steps.map(quarter_at).to_vec();
    let staves = &mut score.parts[0].staves;
    staves[0].measures[0].voices[0].events = quarters([Step::C, Step::D, Step::E, Step::F]);
    let mut other = Voice::new(2);
    other.events = quarters([Step::G, Step::A, Step::B, Step::C]);
    staves[0].measures[0].voices.push(other.clone());
    staves[0].measures[1].voices.push(other);
    staves[1].measures[0].voices[0].events = quarters([Step::C, Step::D, Step::E, Step::F]);
    score.assign_ids();
    let before = score.clone();
    let f = id_of(&score, 0, 3);
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let (now, was) = (session.score(), &before);
    assert_eq!(
        now.parts[0].staves[1], was.parts[0].staves[1],
        "the staff below was not touched"
    );
    for bar in 0..2 {
        assert_eq!(
            now.parts[0].staves[0].measures[bar].voices[1],
            was.parts[0].staves[0].measures[bar].voices[1],
            "voice 2 of bar {bar} was not touched"
        );
    }
    let upper = &now.parts[0].staves[0].measures;
    assert_eq!(
        steps_of(&upper[0].voices[0].events),
        [Step::C, Step::B, Step::D, Step::E].map(Some).to_vec()
    );
    assert_eq!(upper[1].voices[0].events[0].id(), f);
    assert_eq!(upper[1].voices[0].events.len(), 3);
    assert_ids_unique(now);

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_push_runs_on_through_full_bars_to_the_first_rest() {
    let font = font_or_skip!();
    let full = |steps: [Step; 4]| steps.map(quarter_at).to_vec();
    let score = scored(vec![
        full([Step::C, Step::D, Step::E, Step::F]),
        full([Step::G, Step::A, Step::B, Step::C]),
        vec![whole_rest()],
    ]);
    let moved: Vec<Id> = [(0, 3), (1, 0), (1, 1), (1, 2), (1, 3)]
        .map(|(bar, index)| id_of(&score, bar, index))
        .to_vec();
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let ids = |bar: usize| -> Vec<Id> { events(&session, bar).iter().map(Event::id).collect() };
    assert_eq!(shape(events(&session, 1)), vec![chord(q()); 4]);
    assert_eq!(ids(1), moved[..4], "F and then G, A and B follow it");
    let last = events(&session, 2);
    let mut expected = vec![chord(q())];
    expected.extend(rests_for(
        &TimeSignature::new(4, 4),
        beats(1, 4),
        beats(3, 4),
    ));
    assert_eq!(shape(last), expected);
    assert_eq!(last[0].id(), moved[4]);
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

/// Every spanner of the first part as its kind and ends, in the order of its
/// ends so that a comparison does not depend on where a re-added one landed.
fn curves(score: &Score) -> Vec<(SpannerKind, Id, Id)> {
    let mut found: Vec<_> = score.parts[0]
        .spanners
        .iter()
        .map(|spanner| (spanner.kind, spanner.from, spanner.to))
        .collect();
    found.sort_by_key(|&(_, from, to)| (from, to));
    found
}

fn first_note(event: &Event) -> Id {
    note_ids(event)[0]
}

fn lyric(text: &str) -> Lyric {
    Lyric {
        number: 1,
        text: text.to_owned(),
        syllabic: Syllabic::Single,
        extend: false,
        align: LyricAlign::default(),
    }
}

#[test]
fn a_half_note_on_the_last_beat_is_tied_into_the_next_bar() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            rest_of(NoteValue::Quarter),
        ],
        vec![
            quarter_at(Step::F),
            quarter_at(Step::G),
            rest_of(NoteValue::Half),
        ],
    ]);
    let (f, g) = (id_of(&score, 1, 0), id_of(&score, 1, 1));
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(3, 4)),
        note(Step::B, NoteValue::Half),
        EntryMode::Insert,
    );
    let entered = entry.entered.clone();
    session.apply(entry.commands).expect("the batch applies");

    let first = events(&session, 0);
    let second = events(&session, 1);
    assert_eq!(shape(first), vec![chord(q()); 4]);
    assert_eq!(
        shape(second),
        vec![chord(q()), chord(q()), chord(q()), rest(q())]
    );
    assert_eq!(
        steps_of(second),
        [Step::B, Step::F, Step::G]
            .map(Some)
            .into_iter()
            .chain([None])
            .collect::<Vec<_>>()
    );
    assert_eq!((second[1].id(), second[2].id()), (f, g));
    assert_eq!(length(first), beats(1, 1));
    assert_eq!(length(second), beats(1, 1));

    let (head, tail) = (first_note(&first[3]), first_note(&second[0]));
    assert_ne!(head, tail);
    assert_eq!(
        entered,
        vec![head, tail],
        "both pieces of the entered note are selected"
    );
    assert_eq!(
        curves(session.score()),
        vec![(SpannerKind::Tie, head, tail)]
    );
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
    assert!(!session.can_undo(), "the click was one batch");
}

#[test]
fn overwriting_a_half_note_on_the_last_beat_still_takes_nothing() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            rest_of(NoteValue::Quarter),
        ],
        vec![
            quarter_at(Step::F),
            quarter_at(Step::G),
            rest_of(NoteValue::Half),
        ],
    ]);
    let session = opened(score, font);

    assert!(
        session
            .entry(
                at(0, beats(3, 4)),
                None,
                note(Step::B, NoteValue::Half),
                EntryMode::Overwrite,
            )
            .is_none(),
        "overwrite does not cross a barline"
    );
}

#[test]
fn a_pushed_half_note_straddling_the_barline_is_split_and_tied() {
    let font = font_or_skip!();
    let mut sung = note(Step::E, NoteValue::Half);
    if let Event::Chord(chord) = &mut sung {
        chord.lyrics.push(lyric("la"));
        chord.notes[0].accidental = Some(Accidental::Natural);
    }
    let score = scored(vec![
        vec![quarter_at(Step::C), quarter_at(Step::D), sung],
        vec![whole_rest()],
    ]);
    let kept = id_of(&score, 0, 2);
    let kept_note = first_note(&score.parts[0].staves[0].measures[0].voices[0].events[2]);
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, Beats::default()),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    let entered = entry.entered.clone();
    session.apply(entry.commands).expect("the batch applies");

    let first = events(&session, 0);
    let second = events(&session, 1);
    assert_eq!(shape(first), vec![chord(q()); 4]);
    assert_eq!(entered, note_ids(&first[0]), "only the entered note");
    let mut expected = vec![chord(q())];
    expected.extend(rests_for(
        &TimeSignature::new(4, 4),
        beats(1, 4),
        beats(3, 4),
    ));
    assert_eq!(shape(second), expected);

    let (Event::Chord(head), Event::Chord(tail)) = (&first[3], &second[0]) else {
        panic!("expected two chords");
    };
    assert_eq!(head.id, kept, "the first piece keeps the chord");
    assert_eq!(head.notes[0].id, kept_note);
    assert_eq!(head.lyrics[0].text, "la", "and the lyric");
    assert_eq!(head.notes[0].accidental, Some(Accidental::Natural));
    assert!(tail.lyrics.is_empty(), "the continuation sings nothing");
    assert_eq!(tail.notes[0].accidental, None, "and prints no accidental");
    assert_ne!(tail.id, kept);
    assert_eq!(tail.notes[0].pitch(), head.notes[0].pitch());
    assert_eq!(
        curves(session.score()),
        vec![(SpannerKind::Tie, kept_note, tail.notes[0].id)]
    );
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_note_already_tied_forward_keeps_its_tie_on_the_last_piece() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            note(Step::E, NoteValue::Half),
        ],
        vec![
            quarter_at(Step::E),
            quarter_at(Step::F),
            rest_of(NoteValue::Half),
        ],
    ]);
    let (held, next) = (
        first_note(&score.parts[0].staves[0].measures[0].voices[0].events[2]),
        first_note(&score.parts[0].staves[0].measures[1].voices[0].events[0]),
    );
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, held, next));
    score.assign_ids();
    let old_tie = score.parts[0].spanners[0].id;
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, Beats::default()),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let first = events(&session, 0);
    let second = events(&session, 1);
    assert_eq!(
        shape(second),
        vec![chord(q()), chord(q()), chord(q()), rest(q())]
    );
    assert_eq!(first[3].id(), id_of(&before, 0, 2), "the first piece is E");
    assert_eq!(second[1].id(), id_of(&before, 1, 0), "the next E is kept");
    let (head, tail) = (first_note(&first[3]), first_note(&second[0]));
    assert_eq!(head, held);
    assert_eq!(
        curves(session.score()),
        vec![
            (SpannerKind::Tie, head, tail),
            (SpannerKind::Tie, tail, next),
        ],
        "the old tie leaves from the last piece, and a new one joins the pieces"
    );
    assert!(
        session.score().parts[0]
            .spanners
            .iter()
            .any(|spanner| spanner.id == old_tie && spanner.from == tail),
        "it is the same tie, rewired"
    );
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_pushed_chord_splits_with_one_tie_per_note() {
    let font = font_or_skip!();
    let mut triad = note(Step::C, NoteValue::Half);
    if let Event::Chord(chord) = &mut triad {
        for step in [Step::E, Step::G] {
            chord.notes.push(Note::new(Pitch::new(step, 0, 4)));
        }
    }
    let score = scored(vec![
        vec![quarter_at(Step::C), quarter_at(Step::D), triad],
        vec![whole_rest()],
    ]);
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, Beats::default()),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let (head, tail) = (
        note_ids(&events(&session, 0)[3]),
        note_ids(&events(&session, 1)[0]),
    );
    assert_eq!((head.len(), tail.len()), (3, 3));
    let expected: Vec<_> = head
        .iter()
        .zip(&tail)
        .map(|(&from, &to)| (SpannerKind::Tie, from, to))
        .collect();
    assert_eq!(curves(session.score()), expected, "note j to note j");
    let (Event::Chord(first), Event::Chord(second)) =
        (&events(&session, 0)[3], &events(&session, 1)[0])
    else {
        panic!("expected two chords");
    };
    let pitches = |chord: &Chord| chord.notes.iter().map(Note::pitch).collect::<Vec<_>>();
    assert_eq!(pitches(first), pitches(second));
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_pushed_rest_with_a_fermata_splits_untied_with_the_fermata_last() {
    let font = font_or_skip!();
    let mut held = whole_rest();
    if let Event::Rest(rest) = &mut held {
        rest.fermata = Some(Fermata::default());
        rest.clef_change = Some(Clef::BASS);
        rest.directions.push(dynamic("p", Beats::default()));
    }
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ],
        vec![held],
        vec![whole_rest()],
    ]);
    let (f, fermata_rest) = (id_of(&score, 0, 3), id_of(&score, 1, 0));
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(3, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let second = events(&session, 1);
    assert_eq!(
        shape(second),
        vec![chord(q()), rest(q()), rest(Duration::new(NoteValue::Half))]
    );
    assert_eq!(second[0].id(), f);
    assert_eq!(
        second[1].id(),
        fermata_rest,
        "the first piece keeps the rest"
    );
    assert_eq!(second[1].directions().len(), 1);
    assert_eq!(second[1].clef_change(), Some(Clef::BASS));
    assert!(second[1].fermata().is_none() && second[2].fermata().is_none());

    let third = events(&session, 2);
    let mut expected = vec![rest(q())];
    expected.extend(rests_for(
        &TimeSignature::new(4, 4),
        beats(1, 4),
        beats(3, 4),
    ));
    assert_eq!(shape(third), expected);
    assert!(
        third[0].fermata().is_some(),
        "the fermata is on the last piece"
    );
    assert!(third[0].directions().is_empty() && third[0].clef_change().is_none());
    assert_ne!(third[0].id(), fermata_rest);
    assert!(
        session.score().parts[0].spanners.is_empty(),
        "rests are not tied"
    );
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_moved_whole_bar_rest_is_respelled_for_the_bar_it_lands_in() {
    let font = font_or_skip!();
    let mut held = whole_rest();
    if let Event::Rest(rest) = &mut held {
        rest.fermata = Some(Fermata::default());
        rest.directions.push(dynamic("p", Beats::default()));
    }
    let mut score = scored(vec![vec![held], vec![whole_rest()]]);
    let measures = &mut score.parts[0].staves[0].measures;
    measures[0].attributes.time = Some(TimeSignature::new(3, 4));
    measures[1].attributes.time = Some(TimeSignature::new(4, 4));
    let fermata_rest = id_of(&score, 0, 0);
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, Beats::default()),
        Event::Chord(Chord::single(
            Pitch::new(Step::B, 0, 4),
            Duration::dotted(NoteValue::Half, 1),
        )),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let second = events(&session, 1);
    let half = Duration::new(NoteValue::Half);
    assert_eq!(shape(second), vec![rest(half), rest(q()), rest(q())]);
    assert_eq!(second[0].id(), fermata_rest);
    assert_eq!(second[0].directions().len(), 1);
    assert!(second[0].fermata().is_none());
    assert!(
        second[1].fermata().is_some(),
        "the fermata is on the last piece"
    );
    assert!(second[1].directions().is_empty());
    assert_eq!(sum_in(second, &TimeSignature::new(4, 4)), beats(1, 1));
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_piece_is_spelled_on_the_beat_grid_and_tied_throughout() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![note(Step::C, NoteValue::Whole)],
        vec![whole_rest()],
    ]);
    let whole = id_of(&score, 0, 0);
    let whole_note = first_note(&score.parts[0].staves[0].measures[0].voices[0].events[0]);
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, Beats::default()),
        note(Step::B, NoteValue::Eighth),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let value = |value| Duration::new(value);
    let first = events(&session, 0);
    assert_eq!(
        shape(first),
        vec![
            chord(value(NoteValue::Eighth)),
            chord(value(NoteValue::Eighth)),
            chord(value(NoteValue::Quarter)),
            chord(value(NoteValue::Half)),
        ]
    );
    let second = events(&session, 1);
    let mut expected = vec![chord(value(NoteValue::Eighth))];
    expected.extend(rests_for(
        &TimeSignature::new(4, 4),
        beats(1, 8),
        beats(7, 8),
    ));
    assert_eq!(shape(second), expected);
    assert_eq!(first[1].id(), whole, "the first piece keeps the chord");

    let chain = [&first[1], &first[2], &first[3], &second[0]].map(first_note);
    assert_eq!(chain[0], whole_note);
    assert_eq!(
        curves(session.score()),
        vec![
            (SpannerKind::Tie, chain[0], chain[1]),
            (SpannerKind::Tie, chain[1], chain[2]),
            (SpannerKind::Tie, chain[2], chain[3]),
        ]
    );
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_line_ends_on_the_last_piece_while_a_slur_stays_on_the_first() {
    let font = font_or_skip!();
    let mut held = note(Step::E, NoteValue::Half);
    if let Event::Chord(chord) = &mut held {
        chord.fermata = Some(Fermata::default());
        chord.tremolo = Some(Tremolo::single(2));
    }
    let mut score = scored(vec![
        vec![quarter_at(Step::C), quarter_at(Step::D), held],
        vec![whole_rest()],
    ]);
    let (d, e) = (id_of(&score, 0, 1), id_of(&score, 0, 2));
    let line = SpannerKind::OctaveLine { octaves: 1 };
    for kind in [SpannerKind::Slur, line] {
        score.parts[0].spanners.push(Spanner::new(kind, d, e));
    }
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, Beats::default()),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let (head, tail) = (&events(&session, 0)[3], &events(&session, 1)[0]);
    let (Event::Chord(first), Event::Chord(second)) = (head, tail) else {
        panic!("expected two chords");
    };
    assert_eq!(first.id, e);
    assert_eq!(
        (first.fermata, second.fermata.is_some()),
        (None, true),
        "the fermata is on the last piece"
    );
    assert_eq!(
        (first.tremolo, second.tremolo),
        (Some(Tremolo::single(2)), Some(Tremolo::single(2))),
        "a single-note tremolo is on every piece"
    );
    let mut found = curves(session.score());
    found.sort_by_key(|&(_, _, to)| to);
    let mut expected = vec![
        (SpannerKind::Slur, d, e),
        (line, d, second.id),
        (SpannerKind::Tie, first.notes[0].id, second.notes[0].id),
    ];
    expected.sort_by_key(|&(_, _, to)| to);
    assert_eq!(found, expected);
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

/// A piano of two staves in `time`, one bar for each entry, the upper staff
/// holding the events and the lower one a whole-measure rest.
fn piano(time: TimeSignature, bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        time,
        measures: bars.len().max(1) as u32,
        ..Blank::default()
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

fn bars_of(score: &Score) -> Vec<usize> {
    score.parts[0]
        .staves
        .iter()
        .map(|staff| staff.measures.len())
        .collect()
}

fn barlines(score: &Score, staff: usize) -> Vec<Barline> {
    score.parts[0].staves[staff]
        .measures
        .iter()
        .map(|measure| measure.right_barline)
        .collect()
}

fn appended_measures(commands: &[Command]) -> Vec<usize> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::InsertMeasure { at, .. } => Some(*at),
            _ => None,
        })
        .collect()
}

#[test]
fn inserting_with_no_rest_left_appends_a_measure() {
    let font = font_or_skip!();
    let score = piano(
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ]],
    );
    let f = id_of(&score, 0, 3);
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    assert_eq!(appended_measures(&entry.commands), vec![1]);
    session.apply(entry.commands).expect("the batch applies");

    let score = session.score().clone();
    assert_eq!(bars_of(&score), vec![2, 2]);
    let upper = &score.parts[0].staves[0].measures;
    assert_eq!(shape(&upper[0].voices[0].events), vec![chord(q()); 4]);
    let mut expected = vec![chord(q())];
    expected.extend(rests_for(
        &TimeSignature::new(4, 4),
        beats(1, 4),
        beats(3, 4),
    ));
    assert_eq!(shape(&upper[1].voices[0].events), expected);
    assert_eq!(upper[1].voices[0].events[0].id(), f, "F keeps its id");
    assert_eq!(upper[1].voices.len(), 1);
    let lower = &score.parts[0].staves[1].measures;
    assert_eq!(
        shape(&lower[1].voices[0].events),
        vec![rest(Duration::Measure)]
    );
    assert_eq!(lower[1].voices.len(), 1);
    assert_eq!(
        (upper[1].number, lower[1].number),
        (2, 2),
        "the new bars follow the numbering"
    );
    for staff in 0..2 {
        assert_eq!(
            barlines(&score, staff),
            vec![Barline::Regular, Barline::Final],
            "the final barline moved to the new last bar"
        );
    }
    assert_ids_unique(&score);

    session.undo().expect("one undo");
    assert_eq!(bars_of(session.score()), vec![1, 1]);
    assert_restored(session.score(), &before);
    assert!(!session.can_undo(), "the click was one batch");

    session.redo().expect("redo");
    assert_eq!(session.score(), &score);
    assert_ids_unique(session.score());
}

#[test]
fn every_staff_of_every_part_takes_the_appended_measure() {
    let font = font_or_skip!();
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS, Clef::ALTO],
        time: TimeSignature::new(4, 4),
        measures: 1,
        ..Blank::default()
    });
    score.parts[0].staves[0].measures[0].voices[0].events = vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ];
    // A second part of two staves, so that a part index taken for a staff
    // index, or the other way round, leaves a staff without its bar.
    let lower = score.parts[0].staves.split_off(1);
    score.parts.push(otofu_model::Part {
        staves: lower,
        ..otofu_model::Part::default()
    });
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let score = session.score().clone();
    for part in &score.parts {
        for staff in &part.staves {
            assert_eq!(staff.measures.len(), 2, "every staff gets the bar");
            assert_eq!(
                staff
                    .measures
                    .iter()
                    .map(|m| m.right_barline)
                    .collect::<Vec<_>>(),
                vec![Barline::Regular, Barline::Final]
            );
            assert_eq!(staff.measures[1].number, 2);
        }
    }
    for staff in &score.parts[1].staves {
        assert_eq!(
            shape(&staff.measures[1].voices[0].events),
            vec![rest(Duration::Measure)]
        );
    }
    assert_ids_unique(&score);

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
    session.redo().expect("redo");
    assert_eq!(session.score(), &score);
}

#[test]
fn a_long_push_appends_as_many_measures_as_it_needs() {
    let font = font_or_skip!();
    let score = piano(
        TimeSignature::new(2, 4),
        vec![vec![quarter_at(Step::C), quarter_at(Step::D)]],
    );
    let (c, d) = (id_of(&score, 0, 0), id_of(&score, 0, 1));
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, Beats::default()),
        note(Step::B, NoteValue::Whole),
        EntryMode::Insert,
    );
    assert_eq!(
        appended_measures(&entry.commands),
        vec![1, 2],
        "one bar of the model's at a time"
    );
    let entered = entry.entered.clone();
    session.apply(entry.commands).expect("the batch applies");

    let score = session.score().clone();
    assert_eq!(bars_of(&score), vec![3, 3]);
    let upper = &score.parts[0].staves[0].measures;
    let half = Duration::new(NoteValue::Half);
    assert_eq!(shape(&upper[0].voices[0].events), vec![chord(half)]);
    assert_eq!(shape(&upper[1].voices[0].events), vec![chord(half)]);
    assert_eq!(shape(&upper[2].voices[0].events), vec![chord(q()); 2]);
    assert_eq!(
        (
            upper[2].voices[0].events[0].id(),
            upper[2].voices[0].events[1].id()
        ),
        (c, d)
    );
    let (head, tail) = (
        first_note(&upper[0].voices[0].events[0]),
        first_note(&upper[1].voices[0].events[0]),
    );
    assert_eq!(entered, vec![head, tail]);
    assert_eq!(
        curves(&score),
        vec![(SpannerKind::Tie, head, tail)],
        "the pieces are tied across the new bar"
    );
    let lower = &score.parts[0].staves[1].measures;
    for measure in &lower[1..] {
        assert_eq!(
            shape(&measure.voices[0].events),
            vec![rest(Duration::Measure)]
        );
    }
    assert_eq!(
        upper
            .iter()
            .map(|measure| measure.number)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    for staff in 0..2 {
        assert_eq!(
            barlines(&score, staff),
            vec![Barline::Regular, Barline::Regular, Barline::Final]
        );
    }
    assert_ids_unique(&score);

    session.undo().expect("one undo");
    assert_eq!(bars_of(session.score()), vec![1, 1]);
    assert_restored(session.score(), &before);

    session.redo().expect("redo");
    assert_eq!(session.score(), &score);
    assert_ids_unique(session.score());
}

#[test]
fn a_staff_ending_on_a_closing_clef_takes_no_appending_insert() {
    let full = || {
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ]
    };
    let mut score = piano(TimeSignature::new(4, 4), vec![full()]);
    // The staff that is not the one entered into counts as well.
    score.parts[0].staves[1].measures[0].closing_clef = Some(Clef::TREBLE);
    let session = opened(score, font_or_skip!());
    assert!(
        session
            .entry(
                at(0, beats(1, 4)),
                None,
                quarter_at(Step::B),
                EntryMode::Insert
            )
            .is_none()
    );

    // Staves of unequal length cannot take a bar each.
    let mut score = piano(TimeSignature::new(4, 4), vec![full()]);
    score.parts[0].staves[1]
        .measures
        .push(otofu_model::Measure::new(2));
    score.assign_ids();
    let session = opened(score, font_or_skip!());
    assert!(
        session
            .entry(
                at(0, beats(1, 4)),
                None,
                quarter_at(Step::B),
                EntryMode::Insert
            )
            .is_none()
    );

    // Without appending, the closing clef is no obstacle.
    let mut score = piano(
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            rest_of(NoteValue::Half),
            rest_of(NoteValue::Quarter),
        ]],
    );
    score.parts[0].staves[0].measures[0].closing_clef = Some(Clef::BASS);
    let session = opened(score, font_or_skip!());
    assert!(
        session
            .entry(
                at(0, beats(1, 4)),
                None,
                quarter_at(Step::B),
                EntryMode::Insert
            )
            .is_some()
    );
}

#[test]
fn a_second_voice_appends_beside_the_whole_bar_rest_of_the_first() {
    let font = font_or_skip!();
    let mut score = piano(TimeSignature::new(4, 4), vec![vec![whole_rest()]]);
    let mut voice = Voice::new(2);
    voice.events = vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ];
    score.parts[0].staves[0].measures[0].voices.push(voice);
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = session
        .entry(
            at(0, beats(1, 4)),
            Some(2),
            quarter_at(Step::B),
            EntryMode::Insert,
        )
        .expect("the entry should be taken");
    session.apply(entry.commands).expect("the batch applies");

    let appended = &session.score().parts[0].staves[0].measures[1];
    let numbers: Vec<u8> = appended.voices.iter().map(|voice| voice.number).collect();
    assert_eq!(numbers, vec![1, 2]);
    assert_eq!(
        shape(&appended.voices[0].events),
        vec![rest(Duration::Measure)]
    );
    assert_eq!(appended.voices[1].events[0].duration(), q());
    assert!(matches!(appended.voices[1].events[0], Event::Chord(_)));
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

/// Three chords in the time of two of their value, bracketed, and beamed when
/// they are eighths.
fn triplet(steps: [Step; 3], value: NoteValue) -> Vec<Event> {
    let duration = Duration::new(value).with_tuplet(TupletRatio::new(3, 2));
    let beams = [BeamAction::Begin, BeamAction::Continue, BeamAction::End];
    steps
        .into_iter()
        .zip(beams)
        .enumerate()
        .map(|(index, (step, beam))| {
            let mut chord = Chord::single(Pitch::new(step, 0, 4), duration);
            chord.tuplet_start = index == 0;
            chord.tuplet_stop = index == 2;
            chord.beams = vec![beam];
            Event::Chord(chord)
        })
        .collect()
}

/// What a chord moved by an insert looks like: the same, with the explicit
/// beaming gone.
fn unbeamed(events: &[Event]) -> Vec<Event> {
    events
        .iter()
        .cloned()
        .map(|mut event| {
            if let Event::Chord(chord) = &mut event {
                chord.beams.clear();
            }
            event
        })
        .collect()
}

/// A two-chord tremolo pair of `value` notes, sounding half as long each.
fn tremolo_pair(value: NoteValue) -> Vec<Event> {
    let paired = Duration::new(value).with_tuplet(TREMOLO_PAIR_RATIO);
    let mut first = Chord::single(Pitch::new(Step::C, 0, 4), paired);
    first.tremolo = Some(Tremolo::alternating(3));
    vec![
        Event::Chord(first),
        Event::Chord(Chord::single(Pitch::new(Step::E, 0, 4), paired)),
    ]
}

#[test]
fn a_triplet_in_the_way_moves_whole() {
    let font = font_or_skip!();
    let block = triplet([Step::E, Step::F, Step::G], NoteValue::Eighth);
    let mut bar = vec![quarter_at(Step::C)];
    bar.extend(block.clone());
    bar.push(rest_of(NoteValue::Half));
    let mut score = scored(vec![bar]);
    let (first, last) = (events_of(&score, 0)[1].id(), events_of(&score, 0)[3].id());
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, first, last));
    score.assign_ids();
    let slur = score.parts[0].spanners[0].id;
    let before = score.clone();
    let moved = unbeamed(&events_of(&score, 0)[1..4]);
    let c = id_of(&score, 0, 0);
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(0, 1)),
        quarter_at(Step::D),
        EntryMode::Insert,
    );
    let entered = entry.entered.clone();
    session.apply(entry.commands).expect("the batch applies");

    let bar = events(&session, 0);
    assert_eq!(entered, note_ids(&bar[0]));
    assert_eq!(bar[1].id(), c, "C was moved, not copied");
    assert_eq!(
        bar[2..5],
        moved[..],
        "the members keep ids, durations and brackets, and lose explicit beams"
    );
    assert_eq!(
        shape(&bar[5..]),
        rests_for(&TimeSignature::new(4, 4), beats(3, 4), beats(1, 4))
    );
    assert_eq!(length(bar), beats(1, 1));
    let slurs: Vec<_> = session.score().parts[0]
        .spanners
        .iter()
        .map(|spanner| (spanner.id, spanner.from, spanner.to))
        .collect();
    assert_eq!(slurs, vec![(slur, first, last)], "the slur is the same");
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_triplet_that_would_straddle_the_barline_takes_nothing() {
    let font = font_or_skip!();
    let block = triplet([Step::E, Step::F, Step::G], NoteValue::Eighth);
    let mut bar = vec![note(Step::C, NoteValue::Half), quarter_at(Step::D)];
    bar.extend(block);
    let session = opened(scored(vec![bar, vec![whole_rest()]]), font_or_skip!());
    let before = session.score().clone();

    // An eighth leaves the second member across the barline.
    assert_eq!(
        session.entry(
            at(0, beats(0, 1)),
            None,
            note(Step::B, NoteValue::Eighth),
            EntryMode::Insert
        ),
        None
    );
    // A triplet eighth puts the barline between the second member and the
    // third, so that no member is cut and the block still is.
    let triplet_eighth = Event::Chord(Chord::single(
        Pitch::new(Step::B, 0, 4),
        Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2)),
    ));
    assert_eq!(
        session.entry(at(0, beats(0, 1)), None, triplet_eighth, EntryMode::Insert),
        None
    );
    assert_eq!(session.score(), &before);

    // A pair of half notes on the last two beats, pushed a quarter, is the
    // same with the barline between its two chords.
    let mut bar = vec![note(Step::C, NoteValue::Half)];
    bar.extend(tremolo_pair(NoteValue::Half));
    let session = opened(scored(vec![bar, vec![whole_rest()]]), font);
    assert_eq!(
        session.entry(
            at(0, beats(0, 1)),
            None,
            quarter_at(Step::B),
            EntryMode::Insert
        ),
        None
    );
}

#[test]
fn inserting_inside_a_triplet_takes_nothing() {
    let font = font_or_skip!();
    let mut bar = triplet([Step::E, Step::F, Step::G], NoteValue::Quarter);
    bar.push(rest_of(NoteValue::Half));
    let session = opened(scored(vec![bar]), font);

    for onset in [beats(1, 6), beats(1, 3)] {
        assert_eq!(
            session.entry(at(0, onset), None, quarter_at(Step::B), EntryMode::Insert),
            None,
            "an event at {onset} is inside the triplet"
        );
    }
    // Before the first member the triplet is only in the way.
    assert!(
        session
            .entry(
                at(0, beats(0, 1)),
                None,
                quarter_at(Step::B),
                EntryMode::Insert
            )
            .is_some()
    );
}

#[test]
fn a_tremolo_pair_moves_as_one() {
    let font = font_or_skip!();

    // Within the bar, the rest after it takes up the push.
    let mut bar = tremolo_pair(NoteValue::Half);
    bar.push(rest_of(NoteValue::Half));
    let mut session = opened(scored(vec![bar]), font_or_skip!());
    let pair = events(&session, 0)[..2].to_vec();
    let entry = entering(
        &session,
        at(0, beats(0, 1)),
        note(Step::B, NoteValue::Eighth),
        EntryMode::Insert,
    );
    let before = session.score().clone();
    session.apply(entry.commands).expect("the batch applies");
    let bar = events(&session, 0);
    assert_eq!(
        bar[1..3],
        pair[..],
        "the pair keeps its ids, ratio and tremolo"
    );
    assert_eq!(
        shape(&bar[3..]),
        rests_for(&TimeSignature::new(4, 4), beats(5, 8), beats(3, 8))
    );
    assert_eq!(length(bar), beats(1, 1));
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);

    // Across the barline, whole: the pair starts the next bar.
    let mut bar = vec![note(Step::G, NoteValue::Half)];
    bar.extend(tremolo_pair(NoteValue::Half));
    let score = scored(vec![bar, vec![whole_rest()]]);
    let before = score.clone();
    let pair = events_of(&score, 0)[1..].to_vec();
    let mut session = opened(score, font);
    let entry = entering(
        &session,
        at(0, beats(0, 1)),
        note(Step::B, NoteValue::Half),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(steps_of(events(&session, 0)), [Step::B, Step::G].map(Some));
    let next = events(&session, 1);
    assert_eq!(next[..2], pair[..]);
    assert_eq!(
        shape(&next[2..]),
        rests_for(&TimeSignature::new(4, 4), beats(1, 2), beats(1, 2))
    );
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_bar_in_free_time_grows_instead_of_pushing() {
    let font = font_or_skip!();
    let metre = |score: &mut Score, bar: usize, time| {
        score.parts[0].staves[0].measures[bar].attributes.time = Some(time);
    };

    // An entry made in a free bar stands at its onset: nothing is pushed or
    // absorbed, and a tie that would jump it is dropped.
    let mut score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
        ],
        vec![whole_rest()],
    ]);
    metre(&mut score, 0, TimeSignature::Free);
    metre(&mut score, 1, TimeSignature::new(4, 4));
    // Nothing beams by the metre in free time, so the beams are explicit.
    for (event, beam) in score.parts[0].staves[0].measures[0].voices[0]
        .events
        .iter_mut()
        .zip([BeamAction::Begin, BeamAction::Continue, BeamAction::End])
    {
        if let Event::Chord(chord) = event {
            chord.beams = vec![beam];
        }
    }
    let (c, d) = (
        first_note(&events_of(&score, 0)[0]),
        first_note(&events_of(&score, 0)[1]),
    );
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, c, d));
    score.assign_ids();
    let before = score.clone();
    let ids: Vec<Id> = (0..3).map(|index| id_of(&score, 0, index)).collect();
    let next_bar = score.parts[0].staves[0].measures[1].clone();
    let mut session = opened(score, font_or_skip!());
    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    assert_eq!(entry.onset, beats(1, 4));
    let entered = entry.entered.clone();
    session.apply(entry.commands).expect("the batch applies");
    let bar = events(&session, 0);
    assert_eq!(
        steps_of(bar),
        [Step::C, Step::B, Step::D, Step::E].map(Some)
    );
    assert_eq!(
        [bar[0].id(), bar[2].id(), bar[3].id()],
        [ids[0], ids[1], ids[2]]
    );
    assert_eq!(entered, note_ids(&bar[1]));
    assert_eq!(
        sum_in(bar, &TimeSignature::Free),
        beats(1, 1),
        "the bar is a quarter longer"
    );
    assert!(
        session.score().parts[0].spanners.is_empty(),
        "the tie is gone"
    );
    let beams: Vec<Vec<BeamAction>> = bar
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.beams.clone(),
            Event::Rest(_) => Vec::new(),
        })
        .collect();
    assert_eq!(
        beams,
        vec![
            vec![],
            vec![],
            vec![BeamAction::Begin],
            vec![BeamAction::End]
        ],
        "nothing beams a free bar by the metre, so its beams stay, but the \
         entry splits the group: C is left alone and D E is a group of its own"
    );
    assert_eq!(session.score().parts[0].staves[0].measures[1], next_bar);
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);

    // Past the written end the event goes where the voice ends.
    let mut score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]);
    metre(&mut score, 0, TimeSignature::Free);
    let before = score.clone();
    let session = opened(score, font_or_skip!());
    let entry = entering(
        &session,
        at(0, beats(3, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    assert_eq!(entry.onset, beats(1, 2));
    let mut session = session;
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(
        steps_of(events(&session, 0)),
        [Step::C, Step::D, Step::B].map(Some)
    );
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);

    // Inside a rest, which absorbs nothing, the rest is cut and both parts
    // stay.
    let mut score = scored(vec![vec![quarter_at(Step::C), rest_of(NoteValue::Half)]]);
    metre(&mut score, 0, TimeSignature::Free);
    let before = score.clone();
    let cut = id_of(&score, 0, 1);
    let mut session = opened(score, font_or_skip!());
    let entry = entering(
        &session,
        at(0, beats(1, 2)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    assert_eq!(entry.onset, beats(1, 2));
    session.apply(entry.commands).expect("the batch applies");
    let bar = events(&session, 0);
    assert_eq!(
        shape(bar),
        vec![chord(q()), rest(q()), chord(q()), rest(q())]
    );
    assert_eq!(bar[1].id(), cut, "the part before the onset is the rest");
    assert_eq!(sum_in(bar, &TimeSignature::Free), beats(1, 1));
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);

    // A push that reaches a free bar stops there: the bar takes in what
    // reaches it, at its start, and the bar after it is not touched.
    let mut score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ],
        vec![quarter_at(Step::G), quarter_at(Step::A)],
        vec![whole_rest()],
    ]);
    for (event, beam) in score.parts[0].staves[0].measures[1].voices[0]
        .events
        .iter_mut()
        .zip([BeamAction::Begin, BeamAction::End])
    {
        if let Event::Chord(chord) = event {
            chord.beams = vec![beam];
        }
    }
    metre(&mut score, 1, TimeSignature::Free);
    metre(&mut score, 2, TimeSignature::new(4, 4));
    let before = score.clone();
    let f = id_of(&score, 0, 3);
    let last_bar = score.parts[0].staves[0].measures[2].clone();
    let mut session = opened(score, font);
    let entry = entering(
        &session,
        at(0, beats(0, 1)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(
        steps_of(events(&session, 0)),
        [Step::B, Step::C, Step::D, Step::E].map(Some)
    );
    let free = events(&session, 1);
    assert_eq!(steps_of(free), [Step::F, Step::G, Step::A].map(Some));
    assert_eq!(free[0].id(), f, "F was moved, not copied");
    let beams: Vec<Vec<BeamAction>> = free
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.beams.clone(),
            Event::Rest(_) => Vec::new(),
        })
        .collect();
    assert_eq!(
        beams,
        vec![vec![], vec![BeamAction::Begin], vec![BeamAction::End]],
        "the free bar keeps its own beams, which nothing would set again"
    );
    assert_eq!(sum_in(free, &TimeSignature::Free), beats(3, 4));
    assert_eq!(session.score().parts[0].staves[0].measures.len(), 3);
    assert_eq!(session.score().parts[0].staves[0].measures[2], last_bar);
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

/// The outermost beam marker of each event, which is what the engraver reads
/// to group a voice that was beamed by hand.
fn marks(events: &[Event]) -> Vec<Option<BeamAction>> {
    events
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.beams.first().copied(),
            Event::Rest(_) => None,
        })
        .collect()
}

#[test]
fn a_chord_pushed_into_a_free_bar_leaves_no_beam_marker_without_its_group() {
    let _ = font_or_skip!();
    let (begin, end) = (Some(BeamAction::Begin), Some(BeamAction::End));
    // C D E F in four-four, then a free bar holding the beamed pair G A.
    let build = |first: [Option<BeamAction>; 4]| {
        let steps = [Step::C, Step::D, Step::E, Step::F, Step::G, Step::A];
        let mut score = scored(vec![
            steps[..4].iter().map(|step| quarter_at(*step)).collect(),
            steps[4..].iter().map(|step| quarter_at(*step)).collect(),
            vec![whole_rest()],
        ]);
        let marked = first.into_iter().chain([begin, end]);
        for (event, mark) in score.parts[0].staves[0].measures[..2]
            .iter_mut()
            .flat_map(|measure| &mut measure.voices[0].events)
            .zip(marked)
        {
            if let (Event::Chord(chord), Some(mark)) = (event, mark) {
                chord.beams = vec![mark];
            }
        }
        score.parts[0].staves[0].measures[1].attributes.time = Some(TimeSignature::Free);
        score.parts[0].staves[0].measures[2].attributes.time = Some(TimeSignature::new(4, 4));
        score
    };
    let pushed = |score: Score, value: NoteValue| {
        let before = score.clone();
        let mut session = opened(score, font().expect("checked above"));
        let entry = entering(
            &session,
            at(0, beats(0, 1)),
            note(Step::B, value),
            EntryMode::Insert,
        );
        session.apply(entry.commands).expect("the batch applies");
        let free = marks(events(&session, 1));
        session.undo().expect("one undo");
        assert_restored(session.score(), &before);
        free
    };

    // F leaves the pair E F behind, so its End has nothing to close.
    assert_eq!(
        pushed(build([None, None, begin, end]), NoteValue::Quarter),
        [None, begin, end]
    );
    // F opens a group whose other notes stay behind.
    assert_eq!(
        pushed(build([None, None, None, begin]), NoteValue::Quarter),
        [None, begin, end]
    );
    // E and F move together, which keeps their pair.
    assert_eq!(
        pushed(build([None, None, begin, end]), NoteValue::Half),
        [begin, end, begin, end]
    );
    // The end of a longer group moves, and starts the group it is now.
    assert_eq!(
        pushed(
            build([None, begin, Some(BeamAction::Continue), end]),
            NoteValue::Half
        ),
        [begin, end, begin, end]
    );
}

#[test]
fn an_overfull_bar_keeps_its_length_and_pushes_its_last_event_on() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
            quarter_at(Step::G),
        ],
        vec![whole_rest()],
    ]);
    let ids: Vec<Id> = (0..5).map(|index| id_of(&score, 0, index)).collect();
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let first = events(&session, 0);
    assert_eq!(
        steps_of(first),
        [Step::C, Step::B, Step::D, Step::E, Step::F].map(Some)
    );
    assert_eq!(
        sum_in(first, &TimeSignature::new(4, 4)),
        beats(5, 4),
        "the bar is as long as it was written"
    );
    assert_eq!(
        [first[0].id(), first[2].id(), first[3].id(), first[4].id()],
        [ids[0], ids[1], ids[2], ids[3]]
    );
    let second = events(&session, 1);
    assert_eq!(second[0].id(), ids[4], "G was moved, not copied");
    let mut expected = vec![chord(q())];
    expected.extend(rests_for(
        &TimeSignature::new(4, 4),
        beats(1, 4),
        beats(3, 4),
    ));
    assert_eq!(shape(second), expected);
    assert_eq!(session.score().parts[0].staves[0].measures.len(), 2);
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_click_past_a_long_free_bar_enters_at_its_end() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        [Step::C, Step::D, Step::E, Step::F, Step::G, Step::A]
            .map(quarter_at)
            .to_vec(),
        vec![quarter_at(Step::F), rest_of(NoteValue::Half)],
    ]);
    score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    score.parts[0].staves[0].measures[1].attributes.time = Some(TimeSignature::new(4, 4));
    // The tie out of the last note would jump what is entered after it.
    let (last, next) = (
        first_note(&events_of(&score, 0)[5]),
        first_note(&events_of(&score, 1)[0]),
    );
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, last, next));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(7, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    assert_eq!(entry.onset, beats(3, 2), "the end of the voice");
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(
        steps_of(events(&session, 0)),
        [
            Step::C,
            Step::D,
            Step::E,
            Step::F,
            Step::G,
            Step::A,
            Step::B
        ]
        .map(Some)
    );
    assert!(session.score().parts[0].spanners.is_empty());
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_tie_out_of_a_short_voice_does_not_jump_an_event_entered_in_its_tail() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        vec![quarter_at(Step::C), quarter_at(Step::D)],
        vec![quarter_at(Step::D), rest_of(NoteValue::Half)],
    ]);
    let (d, next) = (
        first_note(&events_of(&score, 0)[1]),
        first_note(&events_of(&score, 1)[0]),
    );
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, d, next));
    let score = in_a_full_bar(score);
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 2)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(
        steps_of(events(&session, 0))[..3],
        [Step::C, Step::D, Step::B].map(Some)
    );
    assert!(session.score().parts[0].spanners.is_empty());
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn an_entry_between_two_triplets_is_taken() {
    let font = font_or_skip!();
    let first = triplet([Step::C, Step::D, Step::E], NoteValue::Eighth);
    let second = triplet([Step::F, Step::G, Step::A], NoteValue::Eighth);
    let mut bar = first.clone();
    bar.extend(second.clone());
    bar.push(rest_of(NoteValue::Half));
    let score = scored(vec![bar]);
    let before = score.clone();
    let moved = unbeamed(&events_of(&score, 0)[3..6]);
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");
    let bar = events(&session, 0);
    assert_eq!(bar[..3], unbeamed(&events_of(&before, 0)[..3])[..]);
    assert!(matches!(&bar[3], Event::Chord(chord) if chord.duration == q()));
    assert_eq!(bar[4..7], moved[..], "the second triplet moved whole");
    assert_eq!(length(bar), beats(1, 1));
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn an_entry_between_two_tremolo_pairs_is_taken() {
    let font = font_or_skip!();
    let mut bar = tremolo_pair(NoteValue::Quarter);
    bar.extend(tremolo_pair(NoteValue::Quarter));
    bar.push(rest_of(NoteValue::Half));
    let score = scored(vec![bar]);
    let before = score.clone();
    let second = events_of(&score, 0)[2..4].to_vec();
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(1, 4)),
        note(Step::B, NoteValue::Eighth),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");
    let bar = events(&session, 0);
    assert_eq!(bar[0..2], events_of(&before, 0)[0..2]);
    assert!(
        matches!(&bar[2], Event::Chord(chord) if chord.duration == Duration::new(NoteValue::Eighth))
    );
    assert_eq!(bar[3..5], second[..], "the second pair moved whole");
    assert_eq!(length(bar), beats(1, 1));
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn a_barline_between_two_triplets_cuts_neither() {
    let font = font_or_skip!();
    let first = triplet([Step::C, Step::D, Step::E], NoteValue::Eighth);
    let second = triplet([Step::F, Step::G, Step::A], NoteValue::Eighth);
    let mut bar = vec![note(Step::B, NoteValue::Half)];
    bar.extend(first);
    bar.extend(second);
    let score = scored(vec![bar, vec![whole_rest()]]);
    let before = score.clone();
    let (stays, moves) = (
        unbeamed(&events_of(&score, 0)[1..4]),
        unbeamed(&events_of(&score, 0)[4..7]),
    );
    let mut session = opened(score, font);

    let entry = entering(
        &session,
        at(0, beats(0, 1)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(events(&session, 0)[2..5], stays[..]);
    assert_eq!(events(&session, 1)[..3], moves[..]);
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

/// Whether a bar's rest is the whole-bar rest beside other events, which reads
/// as the bar being empty although it is not.
fn measure_rest_beside_events(events: &[Event]) -> bool {
    events.len() > 1
        && events
            .iter()
            .any(|event| matches!(event, Event::Rest(rest) if rest.duration == Duration::Measure))
}

#[test]
fn a_whole_bar_rest_in_free_time_is_written_as_a_whole_rest_once_joined() {
    let font = font_or_skip!();
    let free_score = |bars: Vec<Vec<Event>>, free: usize| {
        let mut score = scored(bars);
        for (bar, measure) in score.parts[0].staves[0].measures.iter_mut().enumerate() {
            measure.attributes.time = Some(if bar == free {
                TimeSignature::Free
            } else {
                TimeSignature::new(4, 4)
            });
        }
        score
    };

    // An entry before the empty free bar's rest, and one after it.
    for (click, entered_at) in [(beats(0, 1), 0), (beats(1, 1), 1)] {
        let score = free_score(vec![vec![whole_rest()]], 0);
        let before = score.clone();
        let held = id_of(&score, 0, 0);
        let mut session = opened(score, font_or_skip!());
        let entry = entering(
            &session,
            at(0, click),
            quarter_at(Step::B),
            EntryMode::Insert,
        );
        session.apply(entry.commands).expect("the batch applies");
        let bar = events(&session, 0);
        assert!(!measure_rest_beside_events(bar), "{bar:?}");
        assert_eq!(bar[1 - entered_at].id(), held, "the rest stays itself");
        assert_eq!(
            shape(bar)[1 - entered_at],
            rest(Duration::new(NoteValue::Whole))
        );
        assert_eq!(sum_in(bar, &TimeSignature::Free), beats(5, 4));
        session.undo().expect("one undo");
        assert_restored(session.score(), &before);
    }

    // A push that stops in an empty free bar.
    let score = free_score(
        vec![
            [Step::C, Step::D, Step::E, Step::F]
                .map(quarter_at)
                .to_vec(),
            vec![whole_rest()],
        ],
        1,
    );
    let before = score.clone();
    let mut session = opened(score, font);
    let entry = entering(
        &session,
        at(0, beats(0, 1)),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");
    let free = events(&session, 1);
    assert!(!measure_rest_beside_events(free), "{free:?}");
    assert_eq!(
        shape(free),
        vec![chord(q()), rest(Duration::new(NoteValue::Whole))]
    );
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

/// Two bars of four-four as a file would bring them in: a half note, a
/// quarter and a triplet with only two of its eighths, which leaves the bar a
/// twelfth short, then a bar of rest.
const INCOMPLETE_TRIPLET: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Music</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>12</divisions><key><fifths>0</fifths></key>
        <time><beats>4</beats><beat-type>4</beat-type></time>
        <clef><sign>G</sign><line>2</line></clef></attributes>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>24</duration><type>half</type></note>
      <note><pitch><step>D</step><octave>4</octave></pitch><duration>12</duration><type>quarter</type></note>
      <note><pitch><step>E</step><octave>4</octave></pitch><duration>4</duration><type>eighth</type>
        <time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>
        <notations><tuplet type="start"/></notations></note>
      <note><pitch><step>F</step><octave>4</octave></pitch><duration>4</duration><type>eighth</type>
        <time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>
        <notations><tuplet type="stop"/></notations></note>
    </measure>
    <measure number="2">
      <note><rest measure="yes"/><duration>48</duration></note>
    </measure>
  </part>
</score-partwise>
"#;

#[test]
fn an_insert_that_would_write_a_rest_off_the_beat_grid_is_refused() {
    let font = font_or_skip!();
    let score = otofu_musicxml::parse_score(INCOMPLETE_TRIPLET).expect("the score imports");
    let session = opened(score, font);
    // The triplet would start the next bar, leaving five sixths after it.
    assert!(
        session
            .entry(
                at(0, beats(0, 1)),
                None,
                quarter_at(Step::B),
                EntryMode::Insert,
            )
            .is_none(),
        "the push would leave the next bar a rest no written value expresses"
    );
    // Overwrite moves nothing, so it still takes the entry.
    entering(
        &session,
        at(0, beats(0, 1)),
        quarter_at(Step::B),
        EntryMode::Overwrite,
    );
}

/// A chord written into a bar with written beams has to stay in the group it
/// stands in, or the group splits around it.
mod written_beams {
    use super::*;
    use otofu_engrave::beam;

    const B: Option<BeamAction> = Some(BeamAction::Begin);
    const C: Option<BeamAction> = Some(BeamAction::Continue);
    const E: Option<BeamAction> = Some(BeamAction::End);
    const TWO_FOURS: [Option<BeamAction>; 8] = [B, C, C, E, B, C, C, E];

    /// Eight beamed eighths in 4/4, or in free time when `free`.
    fn bar(free: bool) -> Score {
        let steps = [
            Step::C,
            Step::D,
            Step::E,
            Step::F,
            Step::G,
            Step::A,
            Step::B,
            Step::C,
        ];
        let mut score = scored(vec![
            steps
                .iter()
                .map(|step| note(*step, NoteValue::Eighth))
                .collect(),
            vec![whole_rest()],
        ]);
        let voice = &mut score.parts[0].staves[0].measures[0].voices[0];
        for (event, mark) in voice.events.iter_mut().zip(TWO_FOURS) {
            if let (Event::Chord(chord), Some(mark)) = (event, mark) {
                chord.beams = vec![mark];
            }
        }
        if free {
            score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
            score.parts[0].staves[0].measures[1].attributes.time = Some(TimeSignature::new(4, 4));
        }
        score
    }

    fn markers(session: &Session) -> Vec<Option<BeamAction>> {
        events(session, 0)
            .iter()
            .map(|event| match event {
                Event::Chord(chord) => chord.beams.first().copied(),
                Event::Rest(_) => None,
            })
            .collect()
    }

    fn drawn(session: &Session) -> Vec<Vec<usize>> {
        let voice = &session.score().parts[0].staves[0].measures[0].voices[0];
        beam::groups(voice, &TimeSignature::new(4, 4))
            .into_iter()
            .map(|group| group.events)
            .collect()
    }

    fn toggle_all(session: &mut Session, indices: &[usize]) {
        let ids: Vec<Id> = indices
            .iter()
            .map(|&index| events(session, 0)[index].id())
            .collect();
        let commands = session.rest_toggle(&ids).expect("toggles");
        session.apply(commands).expect("applies");
    }

    fn overwrite(session: &mut Session, onset: Beats, value: NoteValue) {
        let entry = session
            .entry(
                at(0, onset),
                None,
                note(Step::A, value),
                EntryMode::Overwrite,
            )
            .expect("overwrite taken");
        session.apply(entry.commands).expect("applies");
    }

    fn two_groups() -> Vec<Vec<usize>> {
        vec![vec![0, 1, 2, 3], vec![4, 5, 6, 7]]
    }

    /// Runs `/` on the events at `indices`, checking that one undo takes it back.
    fn beam(session: &mut Session, indices: &[usize]) {
        let ids: Vec<Id> = indices
            .iter()
            .map(|&index| events(session, 0)[index].id())
            .collect();
        let before = session.score().clone();
        let commands = session.beam_toggle(&ids).expect("a beam can go there");
        session.apply(commands.clone()).expect("applies");
        session.undo().expect("undoes");
        assert_eq!(session.score(), &before);
        session.apply(commands).expect("applies");
    }

    /// Eighths beamed by the metre alone.
    fn plain(count: usize) -> Score {
        let mut events: Vec<Event> = (0..count)
            .map(|_| note(Step::B, NoteValue::Eighth))
            .collect();
        for _ in count..8 {
            events.push(Event::Rest(Rest::new(Duration::new(NoteValue::Eighth))));
        }
        scored(vec![events, vec![whole_rest()]])
    }

    #[test]
    fn a_beam_is_broken_before_a_note_and_joined_again() {
        let mut session = opened(plain(8), font_or_skip!());
        assert_eq!(drawn(&session), [[0, 1], [2, 3], [4, 5], [6, 7]]);
        beam(&mut session, &[1]);
        assert_eq!(drawn(&session), [[2, 3], [4, 5], [6, 7]]);
        beam(&mut session, &[1]);
        assert_eq!(drawn(&session), [[0, 1], [2, 3], [4, 5], [6, 7]]);
        // Over the middle of the bar, which the metre never does.
        beam(&mut session, &[4]);
        assert_eq!(drawn(&session), [vec![0, 1], vec![2, 3, 4, 5], vec![6, 7]]);

        let first = [events(&session, 0)[0].id()];
        assert_eq!(session.beam_toggle(&first), None, "nothing before it");
        let commands = session.beam_auto(&first).expect("beams are written");
        session.apply(commands).expect("applies");
        assert_eq!(markers(&session), [None; 8]);
        assert_eq!(session.beam_auto(&first), None);
    }

    #[test]
    fn notes_held_together_are_joined_or_all_parted() {
        let mut session = opened(plain(4), font_or_skip!());
        // They are under two beams, so they are joined first.
        beam(&mut session, &[1, 2, 3]);
        assert_eq!(drawn(&session), [[0, 1, 2, 3]]);
        beam(&mut session, &[1, 2, 3]);
        assert_eq!(drawn(&session), [[0, 1]]);
        // With the last beam broken the metre must not put it back.
        beam(&mut session, &[0, 1]);
        assert!(drawn(&session).is_empty());
        beam(&mut session, &[1]);
        assert_eq!(drawn(&session), [[0, 1]]);
    }

    #[test]
    fn a_beam_goes_over_no_quarter_or_quarter_rest() {
        let score = scored(vec![
            vec![
                note(Step::B, NoteValue::Eighth),
                rest_of(NoteValue::Quarter),
                note(Step::B, NoteValue::Eighth),
                note(Step::B, NoteValue::Quarter),
                note(Step::B, NoteValue::Eighth),
                rest_of(NoteValue::Eighth),
            ],
            vec![whole_rest()],
        ]);
        let session = opened(score, font_or_skip!());
        let ids: Vec<Id> = events(&session, 0).iter().map(Event::id).collect();
        assert_eq!(session.beam_toggle(&ids), None);
    }

    #[test]
    fn joined_sixteenths_carry_a_marker_for_each_beam() {
        let mut bar = vec![note(Step::B, NoteValue::Eighth)];
        bar.extend((0..2).map(|_| note(Step::B, NoteValue::Sixteenth)));
        bar.extend((0..3).map(|_| note(Step::B, NoteValue::Quarter)));
        let mut session = opened(scored(vec![bar, vec![whole_rest()]]), font_or_skip!());
        beam(&mut session, &[1]);
        let written = |session: &Session| -> Vec<Vec<BeamAction>> {
            events(session, 0)[..3]
                .iter()
                .map(|event| match event {
                    Event::Chord(chord) => chord.beams.clone(),
                    Event::Rest(_) => Vec::new(),
                })
                .collect()
        };
        use BeamAction::{Begin, Continue, End};
        assert_eq!(
            written(&session),
            [vec![], vec![Begin, Begin], vec![End, End]]
        );
        beam(&mut session, &[1]);
        assert_eq!(
            written(&session),
            [vec![Begin], vec![Continue, Begin], vec![End, End]]
        );
    }

    /// Every marker of each chord as a letter for each level: `b`egin,
    /// `c`ontinue, `e`nd, `f`orward and bac`k`ward hook. `-` for none.
    fn levels(session: &Session) -> String {
        events(session, 0)
            .iter()
            .map(|event| match event {
                Event::Chord(chord) if !chord.beams.is_empty() => chord
                    .beams
                    .iter()
                    .map(|action| match action {
                        BeamAction::Begin => 'b',
                        BeamAction::Continue => 'c',
                        BeamAction::End => 'e',
                        BeamAction::ForwardHook => 'f',
                        BeamAction::BackwardHook => 'k',
                    })
                    .collect(),
                _ => "-".to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Two beats of notes of `value`, `count` in each, then a half rest.
    fn short_notes(value: NoteValue, count: usize) -> Score {
        let mut bar: Vec<Event> = (0..2 * count).map(|_| note(Step::B, value)).collect();
        bar.push(rest_of(NoteValue::Half));
        scored(vec![bar, vec![whole_rest()]])
    }

    fn mark(session: &Session, indices: &[usize]) -> Option<bool> {
        let ids: Vec<Id> = indices
            .iter()
            .map(|&index| events(session, 0)[index].id())
            .collect();
        session.beam_marks(&ids).secondary
    }

    /// Breaks or joins the secondary beams before the events at `indices`,
    /// checking that one undo takes it back.
    fn secondary(session: &mut Session, indices: &[usize]) {
        let ids: Vec<Id> = indices
            .iter()
            .map(|&index| events(session, 0)[index].id())
            .collect();
        let before = session.score().clone();
        let commands = session
            .secondary_toggle(&ids)
            .expect("a break can go there");
        session.apply(commands.clone()).expect("applies");
        session.undo().expect("undoes");
        assert_eq!(session.score(), &before);
        session.apply(commands).expect("applies");
    }

    fn revalue(session: &mut Session, index: usize, value: NoteValue) {
        let id = [events(session, 0)[index].id()];
        let before = session.score().clone();
        let commands = session.revaluing(&id, value).expect("there is room");
        session.apply(commands.clone()).expect("applies");
        session.undo().expect("one undo");
        assert_eq!(session.score(), &before);
        session.apply(commands).expect("applies");
    }

    #[test]
    fn secondary_beams_break_before_a_note_and_join_again() {
        let mut session = opened(short_notes(NoteValue::Sixteenth, 4), font_or_skip!());
        assert_eq!(mark(&session, &[2]), Some(false));

        // The bar was beamed by the metre, so all of it is written out.
        secondary(&mut session, &[2]);
        assert_eq!(levels(&session), "bb ce cb ee bb cc cc ee -");
        assert_eq!(drawn(&session), two_groups());
        assert_eq!(mark(&session, &[2]), Some(true));
        secondary(&mut session, &[2]);
        assert_eq!(levels(&session), "bb cc cc ee bb cc cc ee -");
        assert_eq!(mark(&session, &[2]), Some(false));

        // A note left alone by a break is written as the stub it is drawn as:
        // ahead for the first of the group and after a break, back at the end.
        secondary(&mut session, &[1]);
        assert_eq!(levels(&session), "bf cb cc ee bb cc cc ee -");
        secondary(&mut session, &[3]);
        assert_eq!(levels(&session), "bf cb ce ek bb cc cc ee -");
        secondary(&mut session, &[2]);
        assert_eq!(levels(&session), "bf cf cf ek bb cc cc ee -");

        // Every level but the outermost breaks.
        let mut session = opened(short_notes(NoteValue::ThirtySecond, 8), font().unwrap());
        secondary(&mut session, &[4]);
        assert_eq!(
            levels(&session),
            "bbb ccc ccc cee cbb ccc ccc eee bbb ccc ccc ccc ccc ccc ccc eee -"
        );
        assert_eq!(mark(&session, &[4]), Some(true));
        secondary(&mut session, &[4]);
        assert_eq!(mark(&session, &[4]), Some(false));
        assert!(levels(&session).starts_with("bbb ccc ccc ccc ccc"));
    }

    /// Whether each chord of the first bar asks for a level beam, `_` for yes.
    fn flats(session: &Session) -> String {
        events(session, 0)
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(if chord.flat_beam { '_' } else { '/' }),
                Event::Rest(_) => None,
            })
            .collect()
    }

    fn flat_mark(session: &Session, indices: &[usize]) -> Option<bool> {
        let ids: Vec<Id> = indices
            .iter()
            .map(|&index| events(session, 0)[index].id())
            .collect();
        session.beam_marks(&ids).flat
    }

    /// Flattens the groups of the events at `indices` or slants them again,
    /// checking that one undo takes it back.
    fn flatten(session: &mut Session, indices: &[usize]) {
        let ids: Vec<Id> = indices
            .iter()
            .map(|&index| events(session, 0)[index].id())
            .collect();
        let before = session.score().clone();
        let commands = session.flat_toggle(&ids).expect("there is a beam");
        session.apply(commands.clone()).expect("applies");
        session.undo().expect("undoes");
        assert_eq!(session.score(), &before);
        session.apply(commands).expect("applies");
    }

    #[test]
    fn flat_beams_go_on_whole_groups_and_off_again() {
        let mut session = opened(plain(8), font_or_skip!());
        assert_eq!(flat_mark(&session, &[1]), Some(false));
        flatten(&mut session, &[1]);
        assert_eq!(flats(&session), "__//////");
        assert_eq!(flat_mark(&session, &[0]), Some(true));
        // One group of the two is level, so both are made so first.
        assert_eq!(flat_mark(&session, &[1, 2]), Some(false));
        flatten(&mut session, &[1, 2]);
        assert_eq!(flats(&session), "____////");
        flatten(&mut session, &[1, 2]);
        assert_eq!(flats(&session), "////////");
        // The bar stays beamed by the metre.
        assert_eq!(markers(&session), [None; 8]);

        // One note of a group asking draws it level, and it is slanted again.
        let mut score = plain(2);
        if let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[1] {
            chord.flat_beam = true;
        }
        let mut session = opened(score, font().unwrap());
        assert_eq!(flat_mark(&session, &[0]), Some(true));
        flatten(&mut session, &[0]);
        assert_eq!(flats(&session), "//");

        // No beam, nothing to flatten: a rest, or a note left alone.
        let session = opened(plain(1), font().unwrap());
        for index in [0, 1] {
            let id = [events(&session, 0)[index].id()];
            assert_eq!(session.beam_marks(&id).flat, None);
            assert_eq!(session.flat_toggle(&id), None);
        }
    }

    #[test]
    fn flat_beams_stay_on_both_sides_of_a_cut() {
        let mut session = opened(short_notes(NoteValue::Sixteenth, 4), font_or_skip!());
        flatten(&mut session, &[0]);
        beam(&mut session, &[2]);
        assert_eq!(drawn(&session), [vec![0, 1], vec![2, 3], vec![4, 5, 6, 7]]);
        assert_eq!(flat_mark(&session, &[0]), Some(true));
        assert_eq!(flat_mark(&session, &[2]), Some(true));
        // Joined with a group that is not, all of it is drawn level.
        beam(&mut session, &[4]);
        assert_eq!(flat_mark(&session, &[7]), Some(true));
        // The first note of a group goes and takes nothing from the others.
        let id = [events(&session, 0)[2].id()];
        let commands = session.deletion(&id).expect("a chord goes");
        session.apply(commands).expect("applies");
        assert_eq!(flat_mark(&session, &[6]), Some(true));
    }

    #[test]
    fn flat_beams_follow_a_changed_value_and_a_paste() {
        let mut session = opened(short_notes(NoteValue::Sixteenth, 4), font_or_skip!());
        flatten(&mut session, &[0]);
        revalue(&mut session, 1, NoteValue::Eighth);
        assert!(flats(&session).starts_with("____/"), "{}", flats(&session));

        let bar = |measure| {
            BarRange::one(BarAt {
                part: 0,
                staff: 0,
                measure,
            })
        };
        let clip = session.copy_bars(&bar(0)).expect("a clip");
        let edit = session.paste_bars(&bar(1), &clip).expect("pasted");
        session.apply(edit.commands).expect("applies");
        let pasted: Vec<bool> = events(&session, 1)
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord.flat_beam),
                Event::Rest(_) => None,
            })
            .collect();
        assert!(
            pasted.starts_with(&[true, true, true, true, false]),
            "{pasted:?}"
        );
    }

    #[test]
    fn flat_beams_outlast_automatic_beams() {
        let mut session = opened(plain(4), font_or_skip!());
        beam(&mut session, &[2]);
        flatten(&mut session, &[0]);
        assert_eq!(flats(&session), "____");
        let first = [events(&session, 0)[0].id()];
        let commands = session.beam_auto(&first).expect("beams are written");
        session.apply(commands).expect("applies");
        assert_eq!(markers(&session), [None; 8]);
        assert_eq!(flats(&session), "____");
        assert_eq!(flat_mark(&session, &[2]), Some(true));
    }

    #[test]
    fn secondary_beams_break_before_the_first_of_a_run() {
        let mut session = opened(short_notes(NoteValue::Sixteenth, 4), font_or_skip!());
        secondary(&mut session, &[2, 3]);
        assert_eq!(levels(&session), "bb ce cb ee bb cc cc ee -");

        // Two runs are two places. One broken and one not is not ticked, and
        // the item breaks both before it joins both.
        assert_eq!(mark(&session, &[2, 3, 6, 7]), Some(false));
        secondary(&mut session, &[2, 3, 6, 7]);
        assert_eq!(levels(&session), "bb ce cb ee bb ce cb ee -");
        assert_eq!(mark(&session, &[2, 3, 6, 7]), Some(true));
        secondary(&mut session, &[2, 3, 6, 7]);
        assert_eq!(levels(&session), "bb cc cc ee bb cc cc ee -");

        // A run from the first of a group has no note before it to part from,
        // and the run goes on into the next group.
        let ids: Vec<Id> = events(&session, 0)[..6].iter().map(Event::id).collect();
        assert_eq!(session.beam_marks(&ids).secondary, None);
        assert_eq!(session.secondary_toggle(&ids), None);
    }

    #[test]
    fn secondary_breaks_stay_when_the_beam_is_cut_elsewhere() {
        let mut session = opened(short_notes(NoteValue::Sixteenth, 4), font_or_skip!());
        secondary(&mut session, &[2]);
        // Joining the two groups leaves the break, and joins the two it newly
        // joins in full.
        beam(&mut session, &[4]);
        assert_eq!(levels(&session), "bb ce cb cc cc cc cc ee -");
        beam(&mut session, &[6]);
        assert_eq!(levels(&session), "bb ce cb cc cc ee bb ee -");
        // Cut next to the break, the notes before it and after stay two groups.
        beam(&mut session, &[3]);
        assert_eq!(levels(&session), "bb ce ek bb cc ee bb ee -");
        beam(&mut session, &[3]);
        assert_eq!(levels(&session), "bb ce cb cc cc ee bb ee -");
        // Cut at the break and joined again, the break is gone.
        beam(&mut session, &[2]);
        beam(&mut session, &[2]);
        assert_eq!(levels(&session), "bb cc cc cc cc ee bb ee -");

        secondary(&mut session, &[2]);
        let first = [events(&session, 0)[0].id()];
        let commands = session.beam_auto(&first).expect("beams are written");
        session.apply(commands).expect("applies");
        assert_eq!(levels(&session), "- - - - - - - - -");
        assert_eq!(mark(&session, &[2]), Some(false));
    }

    #[test]
    fn secondary_breaks_are_not_offered_for_eighths() {
        let font = font_or_skip!();
        let session = opened(plain(8), font);
        for index in 0..8 {
            assert_eq!(mark(&session, &[index]), None, "eighth {index}");
        }

        // Nor before the first note of a group, between an eighth and a
        // sixteenth, or at a rest.
        let bar = vec![
            note(Step::B, NoteValue::Eighth),
            note(Step::B, NoteValue::Sixteenth),
            note(Step::B, NoteValue::Sixteenth),
            note(Step::B, NoteValue::Sixteenth),
            note(Step::B, NoteValue::Sixteenth),
            rest_of(NoteValue::Eighth),
            rest_of(NoteValue::Half),
        ];
        let session = opened(
            scored(vec![bar, vec![whole_rest()]]),
            super::font().unwrap(),
        );
        assert_eq!(mark(&session, &[0]), None);
        assert_eq!(mark(&session, &[1]), None);
        assert_eq!(mark(&session, &[2]), Some(false));
        assert_eq!(mark(&session, &[3]), None);
        assert_eq!(mark(&session, &[5]), None);
        let id = [events(&session, 0)[1].id()];
        assert_eq!(session.secondary_toggle(&id), None);
    }

    #[test]
    fn written_beam_levels_follow_a_changed_value() {
        let mut session = opened(short_notes(NoteValue::Sixteenth, 4), font_or_skip!());
        secondary(&mut session, &[2]);
        revalue(&mut session, 1, NoteValue::Eighth);
        let after = levels(&session);
        assert!(after.starts_with("bf c cb ee bb cc cc ee -"), "{after}");
        assert_eq!(mark(&session, &[1]), None);
        revalue(&mut session, 1, NoteValue::Sixteenth);
        let after = levels(&session);
        assert!(after.starts_with("bb cc cc ee bb cc cc ee -"), "{after}");

        // A quarter leaves the group, and the note it leaves alone its marker.
        let mut session = opened(plain(4), font().unwrap());
        beam(&mut session, &[1]);
        beam(&mut session, &[1]);
        assert_eq!(drawn(&session), [[0, 1], [2, 3]]);
        // A group that stated one level states the two a sixteenth has.
        revalue(&mut session, 3, NoteValue::Sixteenth);
        assert!(
            levels(&session).starts_with("b e b ek"),
            "{}",
            levels(&session)
        );
        revalue(&mut session, 1, NoteValue::Quarter);
        assert!(
            levels(&session).starts_with("- - b ek -"),
            "{}",
            levels(&session)
        );

        // With no marker left the metre would beam what the writer flagged, so
        // a stub keeps the voice as written.
        let mut session = opened(plain(4), font().unwrap());
        beam(&mut session, &[3]);
        assert_eq!(drawn(&session), [[0, 1]]);
        revalue(&mut session, 1, NoteValue::Quarter);
        assert!(
            levels(&session).starts_with("f - - - -"),
            "{}",
            levels(&session)
        );
        assert!(drawn(&session).is_empty());
    }

    #[test]
    fn written_beam_levels_stay_paired_when_a_note_leaves_the_beam() {
        // The last note or the one before it becomes a quarter, with a break
        // before the third note or without.
        for (broken, gone, left) in [
            (true, 3, "bb ce ek -"),
            (false, 3, "bb cc ee -"),
            (false, 2, "bb ee -"),
        ] {
            let mut session = opened(short_notes(NoteValue::Sixteenth, 4), font_or_skip!());
            // Break and join again, so that the beams are written.
            secondary(&mut session, &[2]);
            if !broken {
                secondary(&mut session, &[2]);
            }
            revalue(&mut session, gone, NoteValue::Quarter);
            let after = levels(&session);
            assert!(after.starts_with(left), "{broken} {gone}: {after}");
        }
    }

    #[test]
    fn written_beam_levels_stay_paired_after_a_delete_beside_a_break() {
        for (gone, left) in [(1, "bf cb ee bb cc cc ee"), (2, "bb ce ek bb cc cc ee")] {
            let mut session = opened(short_notes(NoteValue::Sixteenth, 4), font_or_skip!());
            secondary(&mut session, &[2]);
            let before = session.score().clone();
            let id = [events(&session, 0)[gone].id()];
            let commands = session.deletion(&id).expect("a chord goes");
            session.apply(commands.clone()).expect("applies");
            assert!(
                levels(&session).starts_with(left),
                "{gone}: {}",
                levels(&session)
            );
            session.undo().expect("one undo");
            assert_eq!(session.score(), &before);
        }
    }

    #[test]
    fn a_file_with_more_beam_levels_than_a_break_can_name_is_still_parted() {
        let font = font_or_skip!();
        // A reader can state ten levels for the shortest values it accepts.
        let mut score = bar(false);
        for event in &mut score.parts[0].staves[0].measures[0].voices[0].events {
            if let Event::Chord(chord) = event {
                let first = chord.beams[0];
                chord.beams = vec![first; 10];
            }
        }
        let mut session = opened(score, font);
        beam(&mut session, &[2]);
        assert_eq!(drawn(&session), [vec![0, 1], vec![2, 3], vec![4, 5, 6, 7]]);
    }

    #[test]
    fn notes_entered_after_a_broken_beam_are_beamed_by_the_metre() {
        for mode in [EntryMode::Insert, EntryMode::Overwrite] {
            let mut session = opened(plain(4), font_or_skip!());
            beam(&mut session, &[1]);
            for eighths in 4..8 {
                let entry = session
                    .entry(
                        at(0, Beats::new(eighths, 8)),
                        None,
                        note(Step::A, NoteValue::Eighth),
                        mode,
                    )
                    .expect("the rest takes it");
                session.apply(entry.commands).expect("applies");
            }
            assert_eq!(drawn(&session), [[2, 3], [4, 5], [6, 7]], "{mode:?}");
        }
    }

    #[test]
    fn a_note_written_over_keeps_the_broken_beam_before_it() {
        let mut session = opened(plain(4), font_or_skip!());
        beam(&mut session, &[1]);
        overwrite(&mut session, Beats::new(1, 8), NoteValue::Eighth);
        assert_eq!(drawn(&session), [[2, 3]]);
    }

    #[test]
    fn a_rest_made_a_chord_again_rejoins_the_group_it_was_in() {
        let _ = font_or_skip!();
        for index in 0..4 {
            let mut session = opened(bar(false), font().unwrap());
            toggle_all(&mut session, &[index]);
            let as_rest = markers(&session);
            toggle_all(&mut session, &[index]);

            assert_eq!(markers(&session), TWO_FOURS, "index {index}");
            assert_eq!(drawn(&session), two_groups(), "index {index}");

            session.undo().expect("undoes the toggle back to a chord");
            assert_eq!(markers(&session), as_rest, "index {index} undone");
            session.redo().expect("redoes it");
            assert_eq!(markers(&session), TWO_FOURS, "index {index} redone");
            session.undo().expect("undoes it again");
            session.undo().expect("undoes the toggle to a rest");
            assert_eq!(markers(&session), TWO_FOURS, "index {index} undone fully");
        }
    }

    #[test]
    fn rests_made_chords_together_all_rejoin_the_group() {
        let _ = font_or_skip!();
        let mut session = opened(bar(false), font().unwrap());
        toggle_all(&mut session, &[1, 2]);
        toggle_all(&mut session, &[1, 2]);

        assert_eq!(markers(&session), TWO_FOURS);
        assert_eq!(drawn(&session), two_groups());
    }

    #[test]
    fn overwriting_an_eighth_inside_a_written_group_keeps_the_group_whole() {
        let _ = font_or_skip!();
        for index in [0, 1, 2, 3, 4, 7] {
            let mut session = opened(bar(false), font().unwrap());
            overwrite(&mut session, beats(index, 8), NoteValue::Eighth);

            assert_eq!(markers(&session), TWO_FOURS, "index {index}");
            assert_eq!(drawn(&session), two_groups(), "index {index}");

            session.undo().expect("undoes the entry");
            assert_eq!(markers(&session), TWO_FOURS, "index {index} undone");
        }
    }

    #[test]
    fn a_rest_made_a_chord_by_overwriting_rejoins_the_group_too() {
        let _ = font_or_skip!();
        let mut session = opened(bar(false), font().unwrap());
        toggle_all(&mut session, &[1]);
        overwrite(&mut session, beats(1, 8), NoteValue::Eighth);

        assert_eq!(markers(&session), TWO_FOURS);
        assert_eq!(drawn(&session), two_groups());
    }

    #[test]
    fn a_bar_in_free_time_keeps_the_split_a_chord_makes() {
        let _ = font_or_skip!();
        let mut session = opened(bar(true), font().unwrap());
        toggle_all(&mut session, &[1]);
        toggle_all(&mut session, &[1]);
        assert_eq!(markers(&session)[1], None);

        let mut session = opened(bar(true), font().unwrap());
        overwrite(&mut session, beats(1, 8), NoteValue::Eighth);
        assert_eq!(markers(&session)[1], None);
    }

    #[test]
    fn a_value_with_no_flag_takes_no_marker() {
        let _ = font_or_skip!();
        let mut session = opened(bar(false), font().unwrap());
        overwrite(&mut session, beats(2, 8), NoteValue::Quarter);

        assert_eq!(markers(&session)[2], None);
    }

    #[test]
    fn a_voice_with_no_written_beam_is_left_to_the_metre() {
        let _ = font_or_skip!();
        let mut score = bar(false);
        for event in &mut score.parts[0].staves[0].measures[0].voices[0].events {
            if let Event::Chord(chord) = event {
                chord.beams.clear();
            }
        }
        let mut session = opened(score, font().unwrap());
        toggle_all(&mut session, &[1]);
        toggle_all(&mut session, &[1]);
        overwrite(&mut session, beats(3, 8), NoteValue::Eighth);

        assert_eq!(markers(&session), [None; 8]);
    }

    /// A bar of notes and rests of `value` spelled as [`levels`] writes them,
    /// with `-` for a rest, `x` before a hidden chord's markers, and `Q` and
    /// `H` for a quarter and a half rest to fill the bar.
    fn spelled(value: NoteValue, spec: &str) -> Score {
        let bar = spec
            .split(' ')
            .map(|token| match token {
                "-" => rest_of(value),
                "Q" => rest_of(NoteValue::Quarter),
                "H" => rest_of(NoteValue::Half),
                token => {
                    let mut event = note(Step::B, value);
                    if let Event::Chord(chord) = &mut event {
                        let hidden = token.strip_prefix('x');
                        chord.notes[0].visible = hidden.is_none();
                        chord.beams = hidden
                            .unwrap_or(token)
                            .chars()
                            .map(|letter| match letter {
                                'b' => BeamAction::Begin,
                                'c' => BeamAction::Continue,
                                'e' => BeamAction::End,
                                _ => unreachable!(),
                            })
                            .collect();
                    }
                    event
                }
            })
            .collect();
        scored(vec![bar, vec![whole_rest()]])
    }

    /// Turns the events at `indices` into rests, checking that one undo takes
    /// it back.
    fn silence(session: &mut Session, indices: &[usize]) {
        let ids: Vec<Id> = indices
            .iter()
            .map(|&index| events(session, 0)[index].id())
            .collect();
        let before = session.score().clone();
        let commands = session.rest_toggle(&ids).expect("toggles");
        session.apply(commands.clone()).expect("applies");
        session.undo().expect("undoes");
        assert_eq!(session.score(), &before);
        session.apply(commands).expect("applies");
    }

    #[test]
    fn beam_over_rests_is_joined_and_broken_by_slash() {
        let score = spelled(NoteValue::Eighth, "b - e b e H");
        let mut session = opened(score, font_or_skip!());
        beam(&mut session, &[3]);
        assert_eq!(levels(&session), "b - c c e -");
        beam(&mut session, &[3]);
        assert_eq!(levels(&session), "b - e b e -");

        // Two notes beamed by the metre, with only rests between them.
        let score = scored(vec![
            vec![
                note(Step::B, NoteValue::Eighth),
                rest_of(NoteValue::Eighth),
                rest_of(NoteValue::Eighth),
                note(Step::B, NoteValue::Eighth),
                rest_of(NoteValue::Half),
            ],
            vec![whole_rest()],
        ]);
        let mut session = opened(score, font().unwrap());
        beam(&mut session, &[3]);
        assert_eq!(levels(&session), "b - - e -");
        assert_eq!(drawn(&session), [[0, 3]]);
        // Both held, they are under one beam already and are parted.
        beam(&mut session, &[0, 3]);
        assert!(drawn(&session).is_empty());
        // The stub keeps the bar from the metre, and `/` joins them again.
        beam(&mut session, &[0, 3]);
        assert_eq!(drawn(&session), [[0, 3]]);

        // A beam a file wrote over a quarter rest can be broken, not made.
        let score = spelled(NoteValue::Eighth, "b Q e H");
        let mut session = opened(score, font().unwrap());
        beam(&mut session, &[2]);
        assert!(drawn(&session).is_empty());
        let second = [events(&session, 0)[2].id()];
        assert_eq!(session.beam_toggle(&second), None);
    }

    #[test]
    fn beam_over_rests_takes_a_secondary_break_across_a_rest() {
        let score = spelled(NoteValue::Sixteenth, "bb - cc ee H");
        let mut session = opened(score, font_or_skip!());
        assert_eq!(mark(&session, &[2]), Some(false));
        secondary(&mut session, &[2]);
        assert_eq!(levels(&session), "bf - cb ee -");
        assert_eq!(mark(&session, &[2]), Some(true));
        secondary(&mut session, &[2]);
        assert_eq!(levels(&session), "bb - cc ee -");
    }

    #[test]
    fn beam_over_rests_is_level_on_both_sides() {
        let score = spelled(NoteValue::Eighth, "b - e H");
        let mut session = opened(score, font_or_skip!());
        flatten(&mut session, &[0]);
        assert_eq!(flats(&session), "__");
    }

    #[test]
    fn beam_over_rests_keeps_every_level_when_the_bar_is_edited() {
        let score = spelled(NoteValue::Sixteenth, "bb - cc ee H");
        let mut session = opened(score, font_or_skip!());
        revalue(&mut session, 3, NoteValue::Eighth);
        // The second beam runs over the rest to the chord beside it.
        assert!(
            levels(&session).starts_with("bb - ce e"),
            "{}",
            levels(&session)
        );

        // A break at the rest stays where the levels say so.
        let score = spelled(NoteValue::Sixteenth, "bb ce - cb ee H");
        let mut session = opened(score, font().unwrap());
        revalue(&mut session, 4, NoteValue::Eighth);
        assert!(
            levels(&session).starts_with("bb ce - cf e"),
            "{}",
            levels(&session)
        );

        // A value with no flag leaves the group, which is paired over the rest.
        let score = spelled(NoteValue::Eighth, "b - c c e H");
        let mut session = opened(score, font().unwrap());
        revalue(&mut session, 3, NoteValue::Quarter);
        assert!(
            levels(&session).starts_with("b - e - -"),
            "{}",
            levels(&session)
        );
    }

    #[test]
    fn beam_over_rests_leaves_the_next_group_as_written() {
        // The first group states less than its values ask for, over a rest.
        let score = spelled(NoteValue::Sixteenth, "bb - c ee bb ee Q");
        let mut session = opened(score, font_or_skip!());
        silence(&mut session, &[4]);
        assert!(
            levels(&session).starts_with("bb - c ee -"),
            "{}",
            levels(&session)
        );
    }

    #[test]
    fn beam_over_rests_stays_when_a_note_inside_turns_into_a_rest() {
        let score = spelled(NoteValue::Sixteenth, "bb cc cc ee H");
        let mut session = opened(score, font_or_skip!());
        silence(&mut session, &[1]);
        assert_eq!(levels(&session), "bb - cc ee -");
        assert_eq!(drawn(&session), [[0, 2, 3]]);

        // A rest at an edge leaves the group, which starts or ends inside it.
        let score = spelled(NoteValue::Eighth, "b c c e H");
        let mut session = opened(score.clone(), font().unwrap());
        silence(&mut session, &[0]);
        assert_eq!(levels(&session), "- b c e -");
        let mut session = opened(score, font().unwrap());
        silence(&mut session, &[3]);
        assert_eq!(levels(&session), "b c e - -");

        // The chord that was beyond the rest ends what is left of the group.
        let score = spelled(NoteValue::Eighth, "b - e - b e");
        let mut session = opened(score, font().unwrap());
        silence(&mut session, &[2]);
        assert_eq!(levels(&session), "- - - - b e");

        // One note left is no group; a stub keeps the bar from the metre.
        let score = spelled(NoteValue::Eighth, "b e H");
        let mut session = opened(score, font().unwrap());
        silence(&mut session, &[0]);
        assert_eq!(levels(&session), "- f -");
    }

    #[test]
    fn beam_over_rests_outlasts_a_deleted_note() {
        // The second group keeps the bar written whatever happens to the first.
        let score = spelled(NoteValue::Eighth, "b - c e b e -");
        let mut session = opened(score, font_or_skip!());
        let id = [events(&session, 0)[2].id()];
        let commands = session.deletion(&id).expect("a chord goes");
        session.apply(commands).expect("applies");
        assert!(
            levels(&session).starts_with("b - e b e"),
            "{}",
            levels(&session)
        );
    }

    #[test]
    fn beam_over_rests_takes_in_a_note_written_onto_a_rest() {
        let score = spelled(NoteValue::Eighth, "b - - - e Q -");
        let mut session = opened(score, font_or_skip!());
        overwrite(&mut session, beats(1, 4), NoteValue::Eighth);
        assert_eq!(levels(&session), "b - c - e - -");

        // A value with no flag written inside ends the group on both sides.
        let score = spelled(NoteValue::Eighth, "b - - e H");
        let mut session = opened(score, font().unwrap());
        overwrite(&mut session, beats(1, 8), NoteValue::Quarter);
        assert_eq!(levels(&session), "f - - -");
    }

    #[test]
    fn beam_over_rests_keeps_inner_levels_before_a_hidden_chord() {
        let score = spelled(NoteValue::Sixteenth, "bb cc xcc ee H");
        let mut session = opened(score, font_or_skip!());
        revalue(&mut session, 3, NoteValue::Eighth);
        assert!(
            levels(&session).starts_with("bb cc ce e"),
            "{}",
            levels(&session)
        );
    }
}

const BOTH_MODES: [EntryMode; 2] = [EntryMode::Insert, EntryMode::Overwrite];

fn caret(measure: usize, onset: Beats) -> Caret {
    Caret {
        part: 0,
        staff: 0,
        measure,
        onset,
    }
}

/// Enters at the caret, applies the batch and answers what was planned.
fn enter_at(
    session: &mut Session,
    caret: Caret,
    voice: Option<u8>,
    event: Event,
    mode: EntryMode,
) -> Entry {
    let entry = session
        .entry_at(caret, voice, event, mode)
        .expect("the entry should be taken");
    session
        .apply(entry.commands.clone())
        .expect("the batch applies");
    assert_ids_unique(session.score());
    entry
}

fn voice_events(session: &Session, staff: usize, measure: usize, number: u8) -> &[Event] {
    session.score().parts[0].staves[staff].measures[measure]
        .voices
        .iter()
        .find(|voice| voice.number == number)
        .map_or(&[][..], |voice| &voice.events)
}

fn four_quarters() -> Vec<Event> {
    [Step::C, Step::D, Step::E, Step::F]
        .map(quarter_at)
        .to_vec()
}

fn eighth() -> Duration {
    Duration::new(NoteValue::Eighth)
}

fn half() -> Duration {
    Duration::new(NoteValue::Half)
}

fn ties(session: &Session) -> usize {
    curves(session.score())
        .iter()
        .filter(|(kind, _, _)| *kind == SpannerKind::Tie)
        .count()
}

#[test]
fn exact_quarter_at_an_eighth_of_an_empty_bar_is_not_snapped() {
    let font = font_or_skip!();
    let score = scored(vec![vec![whole_rest()]]);
    let before = score.clone();
    let mut session = opened(score, font);

    for mode in BOTH_MODES {
        let entry = enter_at(
            &mut session,
            caret(0, beats(1, 8)),
            None,
            quarter_at(Step::B),
            mode,
        );

        assert_eq!(entry.onset, beats(1, 8), "{mode:?}");
        assert_eq!(
            shape(events(&session, 0)),
            vec![rest(eighth()), chord(q()), rest(eighth()), rest(half())],
            "{mode:?}"
        );
        assert_eq!(entry.entered, note_ids(&events(&session, 0)[1]));
        session.undo().expect("one undo");
        assert_restored(session.score(), &before);
    }
}

#[test]
fn exact_onset_between_grid_points_pushes_the_later_notes() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        rest_of(NoteValue::Quarter),
        quarter_at(Step::C),
        quarter_at(Step::D),
        rest_of(NoteValue::Quarter),
    ]]);
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = enter_at(
        &mut session,
        caret(0, beats(1, 8)),
        None,
        quarter_at(Step::B),
        EntryMode::Insert,
    );

    assert_eq!(entry.onset, beats(1, 8));
    assert_eq!(
        steps_of(events(&session, 0)),
        vec![None, Some(Step::B), Some(Step::C), Some(Step::D), None]
    );
    assert_eq!(
        shape(events(&session, 0)),
        vec![
            rest(eighth()),
            chord(q()),
            chord(q()),
            chord(q()),
            rest(eighth())
        ]
    );
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn exact_entry_at_the_end_of_the_last_full_bar_appends_a_bar() {
    let font = font_or_skip!();
    // Nothing of the full bar moves, so its written beams stay.
    let mut full: Vec<Event> = [Step::C, Step::D, Step::E, Step::F]
        .map(|step| note(step, NoteValue::Eighth))
        .to_vec();
    for event in &mut full {
        if let Event::Chord(chord) = event {
            chord.beams = vec![BeamAction::Continue];
        }
    }
    full.insert(0, rest_of(NoteValue::Half));
    let mut score = piano(TimeSignature::new(4, 4), vec![full]);
    score.parts[0].staves[0].measures[0].right_barline = Barline::Final;
    let before = score.clone();
    let mut session = opened(score, font);

    for mode in BOTH_MODES {
        let entry = enter_at(
            &mut session,
            caret(0, beats(1, 1)),
            None,
            quarter_at(Step::B),
            mode,
        );

        assert_eq!(entry.onset, beats(0, 1), "{mode:?}");
        assert_eq!(appended_measures(&entry.commands), vec![1], "{mode:?}");
        assert_eq!(bars_of(session.score()), vec![2, 2], "{mode:?}");
        assert_eq!(events(&session, 0), events_of(&before, 0), "{mode:?}");
        assert_eq!(
            shape(events(&session, 1)),
            vec![chord(q()), rest(q()), rest(half())],
            "{mode:?}"
        );
        assert_eq!(entry.entered, note_ids(&events(&session, 1)[0]));
        assert_eq!(
            shape(voice_events(&session, 1, 1, 1)),
            vec![rest(Duration::Measure)]
        );
        assert_eq!(
            barlines(session.score(), 0),
            vec![Barline::Regular, Barline::Final]
        );
        session.undo().expect("one undo");
        assert_restored(session.score(), &before);
    }
}

#[test]
fn exact_entry_at_the_end_of_a_full_bar_starts_the_next_one() {
    let font = font_or_skip!();
    let mut score = scored(vec![four_quarters(), four_quarters()]);
    // A tie across the barline would jump what is entered there.
    let (from, to) = (
        first_note(&events_of(&score, 0)[3]),
        first_note(&events_of(&score, 1)[0]),
    );
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = enter_at(
        &mut session,
        caret(0, beats(1, 1)),
        None,
        quarter_at(Step::B),
        EntryMode::Insert,
    );

    assert_eq!(entry.onset, beats(0, 1));
    assert_eq!(events(&session, 0), events_of(&before, 0));
    assert_eq!(entry.entered, note_ids(&events(&session, 1)[0]));
    assert_eq!(events(&session, 1)[1].id(), id_of(&before, 1, 0));
    assert_eq!(ties(&session), 0);
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn exact_entry_into_an_empty_second_voice_appends_a_bar() {
    let font = font_or_skip!();
    let score = piano(TimeSignature::new(4, 4), vec![four_quarters()]);
    let before = score.clone();
    let mut session = opened(score, font);

    for mode in BOTH_MODES {
        let entry = enter_at(
            &mut session,
            caret(0, beats(1, 1)),
            Some(2),
            quarter_at(Step::B),
            mode,
        );

        assert_eq!(entry.onset, beats(0, 1), "{mode:?}");
        assert_eq!(bars_of(session.score()), vec![2, 2], "{mode:?}");
        assert_eq!(events(&session, 0), events_of(&before, 0), "{mode:?}");
        assert_eq!(
            shape(voice_events(&session, 0, 0, 2)),
            vec![rest(Duration::Measure)],
            "{mode:?}"
        );
        assert_eq!(
            shape(voice_events(&session, 0, 1, 1)),
            vec![rest(Duration::Measure)],
            "{mode:?}"
        );
        assert_eq!(
            shape(voice_events(&session, 1, 1, 1)),
            vec![rest(Duration::Measure)],
            "{mode:?}"
        );
        let second = voice_events(&session, 0, 1, 2);
        assert_eq!(
            shape(second),
            vec![chord(q()), rest(q()), rest(half())],
            "{mode:?}"
        );
        assert_eq!(entry.entered, note_ids(&second[0]));
        session.undo().expect("one undo");
        assert_restored(session.score(), &before);
    }
}

#[test]
fn exact_value_longer_than_the_bar_is_tied_over_appended_bars() {
    let font = font_or_skip!();
    let score = piano(
        TimeSignature::new(3, 4),
        vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
        ]],
    );
    let before = score.clone();
    let mut session = opened(score, font);

    for (voice, mode) in [None, Some(2)]
        .into_iter()
        .flat_map(|voice| BOTH_MODES.map(|mode| (voice, mode)))
    {
        let number = voice.unwrap_or(1);
        let entry = enter_at(
            &mut session,
            caret(0, beats(3, 4)),
            voice,
            note(Step::B, NoteValue::Whole),
            mode,
        );

        assert_eq!(appended_measures(&entry.commands), vec![1, 2], "{mode:?}");
        assert_eq!(bars_of(session.score()), vec![3, 3], "{mode:?}");
        assert_eq!(events(&session, 0), events_of(&before, 0), "{mode:?}");
        assert_eq!(
            shape(voice_events(&session, 0, 1, number)),
            vec![chord(Duration::dotted(NoteValue::Half, 1))],
            "{mode:?}"
        );
        assert_eq!(
            voice_events(&session, 0, 2, number)[0].duration(),
            q(),
            "{mode:?}"
        );
        assert_eq!(entry.entered.len(), 2, "{mode:?}");
        assert_eq!(ties(&session), 1, "{mode:?}");
        session.undo().expect("one undo");
        assert_restored(session.score(), &before);
    }
}

#[test]
fn exact_entry_at_the_end_of_a_free_bar_makes_it_longer() {
    let _ = font_or_skip!();
    // Both short of a whole note and past one, since a free bar is read as a
    // whole note long where nothing else says.
    for count in [3, 5] {
        let mut score = scored(vec![
            (0..count).map(|_| quarter_at(Step::C)).collect(),
            vec![whole_rest()],
        ]);
        let measures = &mut score.parts[0].staves[0].measures;
        measures[0].attributes.time = Some(TimeSignature::Free);
        measures[1].attributes.time = Some(TimeSignature::new(4, 4));
        let before = score.clone();
        let mut session = opened(score, font().unwrap());
        let end = beats(count, 4);

        for mode in BOTH_MODES {
            let entry = enter_at(&mut session, caret(0, end), None, quarter_at(Step::B), mode);

            assert_eq!(entry.onset, end, "{count} {mode:?}");
            let bar = events(&session, 0);
            assert_eq!(bar.len() as i64, count + 1, "{count} {mode:?}");
            assert_eq!(
                entry.entered,
                note_ids(bar.last().expect("the bar has events"))
            );
            assert_eq!(events(&session, 1), events_of(&before, 1));
            session.undo().expect("one undo");
            assert_restored(session.score(), &before);
        }
    }
}

#[test]
fn exact_overwrite_across_a_barline_takes_nothing() {
    let font = font_or_skip!();
    let session = opened(scored(vec![vec![whole_rest()], vec![whole_rest()]]), font);

    let entry = session.entry_at(
        caret(0, beats(3, 4)),
        None,
        note(Step::B, NoteValue::Half),
        EntryMode::Overwrite,
    );

    assert_eq!(entry, None);
}

#[test]
fn exact_onset_past_a_full_voice_takes_nothing() {
    let font = font_or_skip!();
    let session = opened(scored(vec![four_quarters()]), font);

    for mode in BOTH_MODES {
        let entry = session.entry_at(caret(0, beats(5, 4)), None, quarter_at(Step::B), mode);

        assert_eq!(entry, None, "{mode:?}");
    }
}

#[test]
fn exact_entry_leaves_a_short_last_bar_short() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
    ]]);
    let before = score.clone();
    let mut session = opened(score, font);

    let entry = enter_at(
        &mut session,
        caret(0, beats(3, 4)),
        None,
        note(Step::B, NoteValue::Half),
        EntryMode::Insert,
    );

    assert_eq!(entry.onset, Beats::default());
    assert_eq!(events(&session, 0).len(), 3);
    assert_eq!(events(&session, 1)[0].duration(), half());
    assert_eq!(entry.entered.len(), 1);
    assert_eq!(ties(&session), 0);
    session.undo().expect("one undo");
    assert_restored(session.score(), &before);
}

#[test]
fn exact_onset_no_rest_can_reach_takes_nothing() {
    let font = font_or_skip!();
    let session = opened(scored(vec![vec![whole_rest()]]), font);

    for mode in BOTH_MODES {
        let entry = session.entry_at(caret(0, beats(1, 12)), None, quarter_at(Step::B), mode);

        assert_eq!(entry, None, "{mode:?}");
    }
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

fn words(text: &str, italic: bool, bold: bool, placement: Option<Placement>) -> Direction {
    Direction {
        placement,
        ..mark(
            DirectionKind::Words {
                text: text.to_owned(),
                italic,
                bold,
                size: None,
            },
            Beats::from_integer(0),
        )
    }
}

fn rehearsal(text: &str) -> Direction {
    mark(
        DirectionKind::Rehearsal {
            text: text.to_owned(),
            enclosure: Enclosure::Rectangle,
        },
        Beats::from_integer(0),
    )
}

fn metronome() -> Direction {
    mark(
        DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 0,
            per_minute: "120".to_owned(),
            parentheses: false,
        },
        Beats::from_integer(0),
    )
}

fn carrying(mut event: Event, directions: &[Direction]) -> Event {
    event.directions_mut().extend_from_slice(directions);
    event
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is plain data")
}

/// Inserts a quarter B at the start of the first bar.
fn push_from_the_start(session: &mut Session) {
    let entry = entering(
        session,
        at(0, Beats::default()),
        quarter_at(Step::B),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");
}

#[test]
fn score_marks_stay_when_their_note_is_pushed() {
    let font = font_or_skip!();
    let segno = mark(DirectionKind::Segno, Beats::default());
    // Written a quarter after its note, so its moment is the third beat.
    let coda = mark(DirectionKind::Coda, beats(1, 4));
    let mut session = opened(
        scored(vec![vec![
            carrying(quarter_at(Step::C), &[rehearsal("A"), segno.clone()]),
            carrying(quarter_at(Step::D), std::slice::from_ref(&coda)),
            rest_of(NoteValue::Half),
        ]]),
        font,
    );
    let before = json(&session);

    push_from_the_start(&mut session);

    let bar = events(&session, 0);
    assert_eq!(bar[0].directions(), [rehearsal("A"), segno]);
    // The D stood a quarter in, where the C now is.
    assert_eq!(bar[1].directions(), [coda]);
    assert!(bar[2].directions().is_empty());
    assert_ids_unique(session.score());

    session.undo().expect("one undo");
    assert_eq!(json(&session), before);
}

#[test]
fn score_marks_stay_when_a_note_crosses_the_barline() {
    let font = font_or_skip!();
    // A half note that is split over the barline.
    let mut session = opened(
        scored(vec![
            vec![
                quarter_at(Step::C),
                quarter_at(Step::D),
                carrying(note(Step::E, NoteValue::Half), &[rehearsal("A")]),
            ],
            vec![carrying(whole_rest(), &[rehearsal("B")])],
        ]),
        font,
    );
    let before = json(&session);

    push_from_the_start(&mut session);

    // Half a bar in, where the D now stands.
    assert_eq!(events(&session, 0)[2].directions(), [rehearsal("A")]);
    assert!(events(&session, 0)[3].directions().is_empty());
    let next = events(&session, 1);
    assert_eq!(
        next[0].directions(),
        [rehearsal("B")],
        "the next bar's own mark stays at its start"
    );
    assert!(next[1..].iter().all(|held| held.directions().is_empty()));
    session.undo().expect("one undo");
    assert_eq!(json(&session), before);

    // A note pushed whole into the next bar leaves its mark in the first, and
    // the mark on the first note there is pushed past in turn.
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![
            vec![
                quarter_at(Step::C),
                quarter_at(Step::D),
                quarter_at(Step::E),
                carrying(quarter_at(Step::F), &[rehearsal("A")]),
            ],
            vec![
                carrying(quarter_at(Step::G), &[rehearsal("B")]),
                rest_of(NoteValue::Quarter),
                rest_of(NoteValue::Half),
            ],
        ]),
        font,
    );
    let before = json(&session);

    push_from_the_start(&mut session);

    assert_eq!(events(&session, 0)[3].directions(), [rehearsal("A")]);
    let next = events(&session, 1);
    assert_eq!(steps_of(next)[..2], [Some(Step::F), Some(Step::G)]);
    assert_eq!(next[0].directions(), [rehearsal("B")]);
    assert!(next[1].directions().is_empty());
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_eq!(json(&session), before);
}

#[test]
fn score_marks_keep_words_and_metronome_together() {
    let font = font_or_skip!();
    // Plain words are tempo words only by standing before the metronome.
    let allegro = words("Allegro", false, false, None);
    let dynamic = dynamic("p", Beats::default());
    let mut session = opened(
        scored(vec![vec![
            carrying(
                quarter_at(Step::C),
                &[
                    dynamic.clone(),
                    allegro.clone(),
                    metronome(),
                    rehearsal("A"),
                ],
            ),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ]]),
        font,
    );
    let before = json(&session);

    push_from_the_start(&mut session);

    let bar = events(&session, 0);
    assert_eq!(
        bar[0].directions(),
        [allegro, metronome(), rehearsal("A")],
        "in the order they were written"
    );
    assert_eq!(bar[1].directions(), [dynamic]);
    session.undo().expect("one undo");
    assert_eq!(json(&session), before);
}

#[test]
fn score_marks_apart_a_dynamic_and_dolce_travel() {
    let font = font_or_skip!();
    let dolce = words("dolce", true, false, Some(Placement::Below));
    let pizzicato = words("pizz.", false, false, None);
    let tempo = words("Adagio", false, true, None);
    let slowing = words("rit.", true, false, Some(Placement::Above));
    let spread = words("cresc.", false, true, None);
    let dashes = mark(DirectionKind::DashesStart { number: 1 }, Beats::default());
    let dynamic = dynamic("p", Beats::default());
    let mut session = opened(
        scored(vec![vec![
            carrying(
                quarter_at(Step::C),
                &[
                    dynamic.clone(),
                    tempo.clone(),
                    dolce.clone(),
                    slowing.clone(),
                    pizzicato.clone(),
                    spread.clone(),
                    dashes.clone(),
                ],
            ),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ]]),
        font,
    );
    let before = json(&session);

    push_from_the_start(&mut session);

    let bar = events(&session, 0);
    assert_eq!(bar[0].directions(), [tempo, slowing]);
    assert_eq!(
        bar[1].directions(),
        [dynamic, dolce, pizzicato, spread, dashes]
    );
    session.undo().expect("one undo");
    assert_eq!(json(&session), before);
}

#[test]
fn a_staff_s_technique_travels_with_its_note() {
    let font = font_or_skip!();
    let pizzicato = words("pizz.", true, false, Some(Placement::Above));
    let position = words("VII", false, true, None);
    let slowing = words("rit.", true, false, Some(Placement::Above));
    let mut session = opened(
        scored(vec![vec![
            carrying(
                quarter_at(Step::C),
                &[pizzicato.clone(), position.clone(), slowing.clone()],
            ),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ]]),
        font,
    );

    push_from_the_start(&mut session);

    let bar = events(&session, 0);
    assert_eq!(bar[0].directions(), [slowing]);
    assert_eq!(bar[1].directions(), [pizzicato, position]);
}

fn chord_name(typed: &str, offset: Beats) -> Direction {
    let harmony = Harmony::parse(typed).expect("a chord name");
    mark(DirectionKind::Harmony(harmony), offset)
}

#[test]
fn chord_names_stay_when_their_note_is_pushed() {
    let font = font_or_skip!();
    // Two names over one note, the second on its second beat.
    let c = chord_name("C", Beats::default());
    let g7 = chord_name("G7", beats(1, 4));
    let dynamic = dynamic("p", Beats::default());
    let mut session = opened(
        scored(vec![vec![
            carrying(
                note(Step::C, NoteValue::Half),
                &[c.clone(), dynamic.clone(), g7.clone()],
            ),
            rest_of(NoteValue::Half),
        ]]),
        font,
    );
    let before = json(&session);

    push_from_the_start(&mut session);

    let bar = events(&session, 0);
    assert_eq!(bar[0].directions(), [c, g7]);
    assert_eq!(bar[1].directions(), [dynamic]);
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_eq!(json(&session), before);

    // Names from two notes meet on one that covers both, in their order.
    let font = font_or_skip!();
    let c = chord_name("C", Beats::default());
    let f = chord_name("F", beats(1, 4));
    let mut session = opened(
        scored(vec![vec![
            carrying(quarter_at(Step::C), &[c.clone(), f.clone()]),
            carrying(quarter_at(Step::D), &[chord_name("G7", Beats::default())]),
            rest_of(NoteValue::Half),
        ]]),
        font,
    );
    let before = json(&session);

    let entry = entering(
        &session,
        at(0, Beats::default()),
        note(Step::B, NoteValue::Half),
        EntryMode::Insert,
    );
    session.apply(entry.commands).expect("the batch applies");

    let bar = events(&session, 0);
    assert_eq!(bar[0].directions(), [c, f, chord_name("G7", beats(1, 4))]);
    assert!(bar[1..].iter().all(|held| held.directions().is_empty()));
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_eq!(json(&session), before);
}

#[test]
fn chord_names_stay_when_a_note_crosses_the_barline() {
    let font = font_or_skip!();
    // A half note that is split over the barline.
    let am = chord_name("Am", Beats::default());
    let e7 = chord_name("E7", beats(1, 4));
    let f = chord_name("F", Beats::default());
    let mut session = opened(
        scored(vec![
            vec![
                quarter_at(Step::C),
                quarter_at(Step::D),
                carrying(note(Step::E, NoteValue::Half), &[am.clone(), e7.clone()]),
            ],
            vec![carrying(whole_rest(), std::slice::from_ref(&f))],
        ]),
        font,
    );
    let before = json(&session);

    push_from_the_start(&mut session);

    // Half a bar in, where the D now stands.
    assert_eq!(events(&session, 0)[2].directions(), [am, e7]);
    assert!(events(&session, 0)[3].directions().is_empty());
    let next = events(&session, 1);
    assert_eq!(next[0].directions(), std::slice::from_ref(&f));
    assert!(next[1..].iter().all(|held| held.directions().is_empty()));
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_eq!(json(&session), before);

    // A note pushed whole into the next bar leaves its name in the first.
    let font = font_or_skip!();
    let c7 = chord_name("C7", Beats::default());
    let mut session = opened(
        scored(vec![
            vec![
                quarter_at(Step::C),
                quarter_at(Step::D),
                quarter_at(Step::E),
                carrying(quarter_at(Step::F), std::slice::from_ref(&c7)),
            ],
            vec![
                carrying(quarter_at(Step::G), std::slice::from_ref(&f)),
                rest_of(NoteValue::Quarter),
                rest_of(NoteValue::Half),
            ],
        ]),
        font,
    );
    let before = json(&session);

    push_from_the_start(&mut session);

    assert_eq!(events(&session, 0)[3].directions(), [c7]);
    let next = events(&session, 1);
    assert_eq!(steps_of(next)[..2], [Some(Step::F), Some(Step::G)]);
    assert_eq!(next[0].directions(), [f]);
    assert!(next[1].directions().is_empty());
    assert_ids_unique(session.score());
    session.undo().expect("one undo");
    assert_eq!(json(&session), before);
}
