//! Entering an event in insert mode: the later events of the voice move later
//! and the rests after the entry point absorb the push.

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_engrave::place::Spot;
use otofu_engrave::staffpos::MIDDLE_POSITION;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    BeamAction, Beats, Blank, Chord, Clef, Command, Direction, DirectionKind, Duration, Event,
    Fermata, Id, NoteValue, Pitch, Rest, Score, Spanner, SpannerKind, Step, TimeSignature,
};
use otofu_session::{Entry, EntryMode, Session};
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
fn a_short_bar_takes_the_push_in_its_unwritten_tail() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]);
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
    let mut session = opened(
        scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]),
        font,
    );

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
