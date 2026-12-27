//! Voices written again a bar at a time.

use otofu_document::{Document, lint};
use otofu_engrave::{EngraveOptions, HideEmptyStaves};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Blank, Chord, Clef, Command, Duration, Event, Id, NotePlacement, NoteValue, Pitch,
    Rest, Score, Spanner, SpannerKind, Step, Voice,
};
use otofu_session::{BarAt, BarRange, Rewritten, Session};

const SHARP: Option<Accidental> = Some(Accidental::Sharp);
const NATURAL: Option<Accidental> = Some(Accidental::Natural);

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

/// `bars` bars of rests in four-four and C, on one treble staff for each of
/// `staves`.
fn blank(staves: usize, bars: u32) -> Score {
    Score::blank(&Blank {
        clefs: vec![Clef::TREBLE; staves],
        measures: bars,
        ..Blank::default()
    })
}

/// Fills a voice of the first part, adding it where the bar has none.
fn put(score: &mut Score, staff: usize, bar: usize, number: u8, events: Vec<Event>) {
    let voices = &mut score.parts[0].staves[staff].measures[bar].voices;
    match voices.iter_mut().find(|voice| voice.number == number) {
        Some(voice) => voice.events = events,
        None => {
            let mut voice = Voice::new(number);
            voice.events = events;
            voices.push(voice);
        }
    }
    score.assign_ids();
}

fn value(value: NoteValue) -> Duration {
    Duration::new(value)
}

fn pitched(step: Step, alter: i8, length: NoteValue) -> Event {
    Event::Chord(Chord::single(Pitch::new(step, alter, 4), value(length)))
}

fn q(step: Step) -> Event {
    pitched(step, 0, NoteValue::Quarter)
}

fn fis() -> Event {
    pitched(Step::F, 1, NoteValue::Quarter)
}

fn f() -> Event {
    q(Step::F)
}

fn rest(length: NoteValue) -> Event {
    Event::Rest(Rest::new(value(length)))
}

fn rest_of_bar() -> Event {
    Event::Rest(Rest::new(Duration::Measure))
}

fn signed(mut event: Event, sign: Option<Accidental>, parentheses: bool) -> Event {
    if let Event::Chord(chord) = &mut event {
        chord.notes[0].accidental = sign;
        chord.notes[0].accidental_parentheses = parentheses;
    }
    event
}

fn voice(staff: usize, bar: usize, number: u8, events: Vec<Event>) -> Rewritten {
    Rewritten {
        part: 0,
        staff,
        measure: bar,
        number,
        events,
    }
}

fn curves(score: &Score) -> Vec<Vec<Spanner>> {
    score
        .parts
        .iter()
        .map(|part| part.spanners.clone())
        .collect()
}

fn events(score: &Score, staff: usize, bar: usize, voice: usize) -> &[Event] {
    &score.parts[0].staves[staff].measures[bar].voices[voice].events
}

fn chord(session: &Session, bar: usize, event: usize) -> &Chord {
    match &events(session.score(), 0, bar, 0)[event] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn sign(session: &Session, bar: usize, event: usize) -> (Option<Accidental>, bool) {
    let note = &chord(session, bar, event).notes[0];
    (note.accidental, note.accidental_parentheses)
}

/// The score as data, ids included.
fn written(score: &Score) -> String {
    serde_json::to_string(score).expect("a score is plain data")
}

/// Rewrites with the curves as they are.
fn rewrite(session: &mut Session, voices: &[Rewritten]) {
    let commands = session.rewrite(voices, curves(session.score()));
    session.apply(commands).expect("the batch applies");
    assert_eq!(lint(session.score()), []);
}

#[test]
fn rewrite_leaves_other_voices_and_bars() {
    let font = font_or_skip!();
    let mut score = blank(2, 3);
    put(&mut score, 0, 1, 1, vec![q(Step::C), q(Step::D)]);
    // An import may leave a needed sign out. The voice is not asked about.
    put(
        &mut score,
        0,
        1,
        2,
        vec![pitched(Step::G, 1, NoteValue::Half)],
    );
    put(&mut score, 1, 1, 1, vec![q(Step::E)]);
    put(&mut score, 0, 2, 1, vec![fis()]);
    let mut session = opened(score, font);
    let before = session.score().clone();

    let new = [voice(0, 1, 1, vec![q(Step::A), q(Step::B)])];
    let commands = session.rewrite(&new, curves(&before));
    assert!(
        matches!(
            commands[..],
            [Command::ReplaceMeasures {
                at: 1,
                removed: 1,
                ..
            }]
        ),
        "{commands:?}"
    );
    session.apply(commands).expect("the batch applies");

    let mut expected = before.clone();
    expected.parts[0].staves[0].measures[1].voices[0].events =
        events(session.score(), 0, 1, 0).to_vec();
    assert_eq!(written(session.score()), written(&expected));
    assert_eq!(events(session.score(), 0, 1, 0), new[0].events);

    session.undo().expect("one step to undo");
    assert_eq!(written(session.score()), written(&before));
    assert!(!session.can_undo());

    // A voice sent back as it is makes no step.
    let same = [voice(0, 1, 1, events(&before, 0, 1, 0).to_vec())];
    assert_eq!(session.rewrite(&same, curves(&before)), []);
}

#[test]
fn rewrite_keeps_ids_it_is_given() {
    let font = font_or_skip!();
    let mut score = blank(1, 2);
    put(
        &mut score,
        0,
        0,
        1,
        vec![q(Step::C), q(Step::D), q(Step::E)],
    );
    let mut session = opened(score, font);
    let kept = events(session.score(), 0, 0, 0)[0].clone();

    // Named ahead from the counter the unnamed note before it is named from.
    let mut named = q(Step::G);
    let Event::Chord(chord) = &mut named else {
        unreachable!()
    };
    let mut ahead = session.score().unminted();
    chord.id = ahead.next().expect("endless");
    chord.notes[0].id = ahead.next().expect("endless");
    let slur = Spanner::new(SpannerKind::Slur, kept.id(), named.id());

    let new = [voice(
        0,
        0,
        1,
        vec![kept.clone(), q(Step::F), named.clone()],
    )];
    let commands = session.rewrite(&new, vec![vec![slur]]);
    session.apply(commands).expect("the batch applies");
    assert_eq!(lint(session.score()), []);

    let now = events(session.score(), 0, 0, 0);
    assert_eq!(now[0].ids(), kept.ids());
    assert_eq!(now[2].ids(), named.ids());
    assert!(!now[1].ids().iter().any(|id| named.ids().contains(id)));
    let spanners = &session.score().parts[0].spanners;
    assert_eq!((spanners[0].from, spanners[0].to), (kept.id(), named.id()));

    // Curves can change with no bar changing.
    let before = written(session.score());
    let commands = session.rewrite(&[], vec![Vec::new()]);
    assert!(
        matches!(commands[..], [Command::ReplaceMeasures { removed: 0, .. }]),
        "{commands:?}"
    );
    session.apply(commands).expect("the batch applies");
    assert!(session.score().parts[0].spanners.is_empty());
    session.undo().expect("one step to undo");
    assert_eq!(written(session.score()), before);
}

#[test]
fn rewrite_writes_the_signs_of_the_bar() {
    let font = font_or_skip!();
    let mut score = blank(1, 3);
    put(&mut score, 0, 1, 1, vec![signed(fis(), SHARP, false)]);
    let mut session = opened(score, font);

    rewrite(&mut session, &[voice(0, 0, 1, vec![fis(), fis(), f()])]);
    assert_eq!(sign(&session, 0, 0).0, SHARP);
    assert_eq!(sign(&session, 0, 1).0, None);
    assert_eq!(sign(&session, 0, 2).0, NATURAL);

    // A note that relied on an earlier one takes its sign, and gives it up to
    // a note put before it.
    let mut later = events(session.score(), 0, 0, 0)[1].clone();
    rewrite(
        &mut session,
        &[voice(0, 0, 1, vec![q(Step::C), later.clone()])],
    );
    assert_eq!(sign(&session, 0, 1).0, SHARP);
    later = events(session.score(), 0, 0, 0)[1].clone();
    rewrite(&mut session, &[voice(0, 0, 1, vec![fis(), later])]);
    assert_eq!(sign(&session, 0, 1).0, None);

    // The same note at another pitch does not keep the sign of the old one.
    let mut raised = events(session.score(), 0, 0, 0)[0].clone();
    let Event::Chord(chord) = &mut raised else {
        unreachable!()
    };
    assert_eq!(chord.notes[0].accidental, SHARP);
    chord.notes[0].placement = NotePlacement::Pitched(Pitch::new(Step::G, 0, 4));
    rewrite(&mut session, &[voice(0, 0, 1, vec![raised])]);
    assert_eq!(sign(&session, 0, 0).0, None);

    // A tie that comes into a bar left alone takes its sign off, and gives it
    // back as it goes.
    let mut held = fis();
    let Event::Chord(chord) = &mut held else {
        unreachable!()
    };
    chord.notes[0].id = session.score().unminted().next().expect("endless");
    let from = chord.notes[0].id;
    let to = match &events(session.score(), 0, 1, 0)[0] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!(),
    };
    let tie = Spanner::new(SpannerKind::Tie, from, to);
    let commands = session.rewrite(&[voice(0, 0, 1, vec![held])], vec![vec![tie]]);
    session.apply(commands).expect("the batch applies");
    assert_eq!(sign(&session, 1, 0).0, None);
    let commands = session.rewrite(&[], vec![Vec::new()]);
    session.apply(commands).expect("the batch applies");
    assert_eq!(sign(&session, 1, 0).0, SHARP);
}

#[test]
fn rewrite_keeps_a_courtesy_sign() {
    let font = font_or_skip!();
    let mut score = blank(1, 1);
    put(&mut score, 0, 0, 1, vec![signed(f(), NATURAL, true), fis()]);
    let mut session = opened(score, font);
    let kept = events(session.score(), 0, 0, 0)[0].clone();
    let lacking = events(session.score(), 0, 0, 0)[1].clone();

    let new = vec![
        kept,
        // Left as it came: the rest of the bar asks of it what it did.
        lacking,
        // A courtesy asked for on a new note.
        signed(q(Step::C), NATURAL, false),
        // A needed sign asked for in parentheses.
        signed(pitched(Step::D, 1, NoteValue::Quarter), SHARP, true),
    ];
    rewrite(&mut session, &[voice(0, 0, 1, new)]);
    assert_eq!(sign(&session, 0, 0), (NATURAL, true));
    assert_eq!(sign(&session, 0, 1), (None, false));
    assert_eq!(sign(&session, 0, 2), (NATURAL, false));
    assert_eq!(sign(&session, 0, 3), (SHARP, true));

    // A missing sign is no longer left out once the note moves.
    let mut raised: Vec<Event> = events(session.score(), 0, 0, 0).to_vec();
    let Event::Chord(chord) = &mut raised[1] else {
        unreachable!()
    };
    chord.notes[0].placement = NotePlacement::Pitched(Pitch::new(Step::G, 1, 4));
    rewrite(&mut session, &[voice(0, 0, 1, raised)]);
    assert_eq!(sign(&session, 0, 1), (SHARP, false));

    // A courtesy moves with its note where it still names the pitch.
    let moved = |session: &Session, step, alter| {
        let mut event = events(session.score(), 0, 0, 0)[0].clone();
        let Event::Chord(chord) = &mut event else {
            unreachable!()
        };
        chord.notes[0].placement = NotePlacement::Pitched(Pitch::new(step, alter, 4));
        event
    };
    let to_g = moved(&session, Step::G, 0);
    rewrite(&mut session, &[voice(0, 0, 1, vec![to_g])]);
    assert_eq!(sign(&session, 0, 0), (NATURAL, true));
    let to_flat = moved(&session, Step::A, -1);
    rewrite(&mut session, &[voice(0, 0, 1, vec![to_flat])]);
    assert_eq!(sign(&session, 0, 0), (Some(Accidental::Flat), false));

    // A courtesy that names another pitch goes, where none is needed.
    let reminder = signed(q(Step::G), NATURAL, true);
    rewrite(&mut session, &[voice(0, 0, 1, vec![fis(), reminder])]);
    let mut raised = events(session.score(), 0, 0, 0)[1].clone();
    let Event::Chord(chord) = &mut raised else {
        unreachable!()
    };
    chord.notes[0].placement = NotePlacement::Pitched(Pitch::new(Step::F, 1, 4));
    let first = events(session.score(), 0, 0, 0)[0].clone();
    rewrite(&mut session, &[voice(0, 0, 1, vec![first, raised])]);
    assert_eq!(sign(&session, 0, 1), (None, false));
}

#[test]
fn rewrite_splits_a_declared_rest() {
    let font = font_or_skip!();
    let mut score = blank(2, 5);
    let mut other = blank(1, 5).parts.remove(0);
    other.source_id = "P2".into();
    // Its ids come from the other score, where they are the first part's too.
    other.id = Id::UNASSIGNED;
    for staff in &mut other.staves {
        staff.id = Id::UNASSIGNED;
        for measure in &mut staff.measures {
            measure.id = Id::UNASSIGNED;
            let mut voice = Voice::new(1);
            voice.events.push(rest_of_bar());
            measure.voices = vec![voice];
        }
    }
    score.parts.push(other);
    score.assign_ids();
    for staff in score.parts.iter_mut().flat_map(|part| &mut part.staves) {
        staff.measures[0].multiple_rest = Some(5);
    }
    let mut session = opened(score, font);

    rewrite(
        &mut session,
        &[voice(0, 2, 1, vec![q(Step::C), rest(NoteValue::Quarter)])],
    );
    for staff in &session.score().parts[0].staves {
        let counts: Vec<_> = staff.measures.iter().map(|bar| bar.multiple_rest).collect();
        assert_eq!(counts, [Some(2), None, Some(1), Some(2), None]);
    }
    // The other part goes on resting through.
    let other = &session.score().parts[1].staves[0].measures;
    assert_eq!(other[0].multiple_rest, Some(5));
    assert!(other[1..].iter().all(|bar| bar.multiple_rest.is_none()));

    session.undo().expect("one step to undo");
    let counts = |session: &Session| session.score().parts[0].staves[1].measures[0].multiple_rest;
    assert_eq!(counts(&session), Some(5));
}

#[test]
fn rewrite_without_events_takes_the_voice_out() {
    let font = font_or_skip!();
    let mut score = blank(1, 1);
    put(&mut score, 0, 0, 3, vec![q(Step::C)]);
    let mut session = opened(score, font);
    let numbers = |session: &Session| -> Vec<u8> {
        let bar = &session.score().parts[0].staves[0].measures[0];
        bar.voices.iter().map(|voice| voice.number).collect()
    };

    assert_eq!(
        session.rewrite(&[voice(0, 0, 2, Vec::new())], curves(session.score())),
        []
    );
    // A new voice goes where its number puts it.
    rewrite(&mut session, &[voice(0, 0, 2, vec![q(Step::D)])]);
    assert_eq!(numbers(&session), [1, 2, 3]);
    rewrite(&mut session, &[voice(0, 0, 2, Vec::new())]);
    assert_eq!(numbers(&session), [1, 3]);
    rewrite(
        &mut session,
        &[voice(0, 0, 1, Vec::new()), voice(0, 0, 3, Vec::new())],
    );
    assert_eq!(numbers(&session), [0u8; 0]);

    // A source need not list its voices by number.
    let mut score = blank(1, 1);
    put(&mut score, 0, 0, 3, vec![q(Step::C)]);
    score.parts[0].staves[0].measures[0].voices.reverse();
    let mut session = opened(score, font_or_skip!());
    rewrite(&mut session, &[voice(0, 0, 1, vec![q(Step::D)])]);
    assert_eq!(numbers(&session), [3, 1]);
}

#[test]
fn rewrite_undoes_exactly() {
    let font = font_or_skip!();
    let mut score = blank(2, 6);
    put(&mut score, 0, 1, 1, vec![q(Step::C), q(Step::D)]);
    put(&mut score, 0, 2, 1, vec![signed(fis(), SHARP, false)]);
    put(&mut score, 1, 1, 2, vec![q(Step::E)]);
    for staff in &mut score.parts[0].staves {
        staff.measures[3].multiple_rest = Some(3);
    }
    let first = events(&score, 0, 1, 0)[0].id();
    let second = events(&score, 0, 1, 0)[1].id();
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, first, second));
    score.assign_ids();
    let mut session = opened(score, font);
    let before = written(session.score());

    let mut held = fis();
    let Event::Chord(chord) = &mut held else {
        unreachable!()
    };
    let mut ahead = session.score().unminted();
    chord.id = ahead.next().expect("endless");
    chord.notes[0].id = ahead.next().expect("endless");
    let to: Id = match &events(session.score(), 0, 2, 0)[0] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!(),
    };
    let tie = Spanner::new(SpannerKind::Tie, chord.notes[0].id, to);

    // The slur's chords go, so it goes.
    let commands = session.rewrite(
        &[
            voice(0, 1, 1, vec![held]),
            voice(1, 1, 2, Vec::new()),
            voice(1, 4, 1, vec![q(Step::G)]),
        ],
        vec![vec![tie]],
    );
    session.apply(commands).expect("the batch applies");
    assert_eq!(lint(session.score()), []);
    let after = written(session.score());
    assert_ne!(after, before);

    session.undo().expect("one step to undo");
    assert_eq!(written(session.score()), before);
    assert!(!session.can_undo());
    session.redo().expect("a step to redo");
    assert_eq!(written(session.score()), after);
}

#[test]
fn an_undrawn_session_changes_bars_as_a_drawn_one_does() {
    let font = font_or_skip!();
    let mut score = blank(2, 6);
    put(
        &mut score,
        0,
        1,
        1,
        vec![pitched(Step::C, 0, NoteValue::Whole)],
    );
    put(
        &mut score,
        1,
        4,
        1,
        vec![pitched(Step::E, 0, NoteValue::Whole)],
    );
    // A rest the source gathered, which a page that gathers none draws bar by
    // bar all the same.
    score.parts[0].staves[0].measures[2].multiple_rest = Some(2);
    let mut options = EngraveOptions::default();
    options.rests.consolidate = false;
    options.system.hide_empty = HideEmptyStaves::Never;
    let document = Document::new(score, options);

    let drawn = Session::open(document.clone(), font, Box::new(NominalText));
    let font = SmuflFont::load_bravura(&otofu_font::assets_dir().expect("assets")).expect("font");
    let mut undrawn = Session::open_undrawn(document, font, Box::new(NominalText));
    assert!(drawn.page_count() > 0);
    assert_eq!(undrawn.page_count(), 0);

    let at = |staff, measure| BarAt {
        part: 0,
        staff,
        measure,
    };
    // Every range, past the last bar too.
    for first in 0..7 {
        for last in 0..7 {
            for (top, bottom, stack) in [(0, 0, false), (1, 1, false), (0, 1, false), (0, 0, true)]
            {
                let range = BarRange {
                    from: at(top, first),
                    to: at(bottom, last),
                    stack,
                };
                assert_eq!(
                    undrawn.bars_spanned(&range),
                    drawn.bars_spanned(&range),
                    "{range:?}"
                );
            }
        }
    }

    let range = BarRange {
        from: at(0, 1),
        to: at(0, 1),
        stack: true,
    };
    let copied = undrawn.copy_bars(&range).expect("bars to copy");
    assert_eq!(Some(&copied), drawn.copy_bars(&range).as_ref());
    let edit = undrawn.insert_bars(&range, true).expect("a bar more");
    undrawn.apply(edit.commands).expect("it goes in");
    assert_eq!(undrawn.score().measure_count(), 7);
    assert_eq!(undrawn.page_count(), 0);
}
