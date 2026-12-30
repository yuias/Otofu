//! What edits do around a change of instrument: a note they bring to bars of
//! another instrument sounds as it did.

use otofu_document::{Document, lint};
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::Source;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Beats, Chord, Clef, Direction, DirectionKind, Duration, EditError, Event, Harmony,
    Id, Instrument, InstrumentSwitch, Key, Measure, NameLanguage, Note, NotePlacement, NoteValue,
    Part, Pitch, Rest, Score, Spanner, SpannerKind, Staff, Step, TimeSignature, Transpose, Voice,
};
use otofu_session::{
    BarAt, BarChange, BarRange, Caret, EntryMode, Graced, KeyEntry, KeyEvent, LengthKey, Lengths,
    LineKind, PartEdit, Pressed, Session, With,
};
use std::collections::BTreeMap;

fn font() -> Option<SmuflFont> {
    let assets = otofu_font::assets_dir()?;
    Some(SmuflFont::load_bravura(&assets).expect("assets are there but unreadable"))
}

macro_rules! open_or_skip {
    ($score:expr) => {
        match font() {
            Some(font) => Session::open(
                Document::new($score, EngraveOptions::default()),
                font,
                Box::new(NominalText),
            ),
            None => {
                eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
                return;
            }
        }
    };
}

const B_FLAT: Transpose = Transpose {
    chromatic: -2,
    diatonic: -1,
    octave_change: 0,
};

fn clarinet() -> InstrumentSwitch {
    InstrumentSwitch {
        instrument: Some(Instrument::ClarinetBFlat),
        transpose: Some(B_FLAT),
        short: Some("Cl.".to_owned()),
    }
}

/// The way back, which states the flute's own in full.
fn flute() -> InstrumentSwitch {
    InstrumentSwitch {
        instrument: Some(Instrument::Flute),
        transpose: None,
        short: Some("Fl.".to_owned()),
    }
}

fn chord(step: Step, alter: i8, octave: i8, value: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(step, alter, octave),
        Duration::new(value),
    ))
}

fn quarter(step: Step) -> Event {
    chord(step, 0, 5, NoteValue::Quarter)
}

fn rest(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

fn four(steps: [Step; 4]) -> Vec<Event> {
    steps.map(quarter).into()
}

/// A flute in 4/4 and concert C whose bars from `from` up to `back` are a B
/// flat clarinet's.
fn played(bars: Vec<Vec<Event>>, from: usize, back: usize) -> Score {
    let measures = bars
        .into_iter()
        .enumerate()
        .map(|(at, events)| {
            let mut measure = Measure::new(at as u32 + 1);
            measure.voices.push(Voice { number: 1, events });
            if at == 0 {
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.key = Some(Key::C_MAJOR);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
            }
            if at == from {
                measure.attributes.switch = Some(clarinet());
                measure.attributes.key = Some(Key::Fifths(2));
            }
            if at == back {
                measure.attributes.switch = Some(flute());
                measure.attributes.key = Some(Key::C_MAJOR);
            }
            measure
        })
        .collect();
    let mut score = Score {
        parts: vec![Part {
            staves: vec![Staff::new(measures)],
            name: Some("Flute".to_owned()),
            abbreviation: Some("Fl.".to_owned()),
            instrument: Some(Instrument::Flute),
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// Two bars of flute, two of clarinet and two of flute again, with room at the
/// end for what is pushed there.
fn six_bars() -> Score {
    use Step::{A, B, C, D, E, F, G};
    played(
        vec![
            four([C, D, E, F]),
            four([G, A, B, C]),
            four([D, E, F, G]),
            four([A, B, C, D]),
            four([E, F, G, A]),
            vec![chord(B, 0, 4, NoteValue::Half), rest(NoteValue::Half)],
        ],
        2,
        4,
    )
}

fn events(score: &Score, bar: usize) -> &[Event] {
    &score.parts[0].staves[0].measures[bar].voices[0].events
}

fn notes(event: &Event) -> Vec<&Note> {
    match event {
        Event::Chord(chord) => chord
            .graces
            .iter()
            .flat_map(|grace| &grace.notes)
            .chain(&chord.notes)
            .collect(),
        Event::Rest(_) => Vec::new(),
    }
}

/// The note of the event at `at` of a bar.
fn note(score: &Score, bar: usize, at: usize) -> &Note {
    notes(&events(score, bar)[at])
        .pop()
        .unwrap_or_else(|| panic!("no note at {at} of bar {bar}"))
}

fn written(note: &Note) -> Pitch {
    note.pitch().expect("a pitched note")
}

/// The key each note and grace note sounds, by its id.
fn heard(score: &Score) -> BTreeMap<Id, i32> {
    let mut heard = BTreeMap::new();
    for part in &score.parts {
        for staff in &part.staves {
            for (measure, transpose) in staff.measures.iter().zip(part.transposes()) {
                for note in measure
                    .voices
                    .iter()
                    .flat_map(|voice| &voice.events)
                    .flat_map(notes)
                {
                    if let Some(pitch) = note.pitch() {
                        heard.insert(
                            note.id,
                            Transpose::sounding_quarters(transpose, pitch).div_euclid(2),
                        );
                    }
                }
            }
        }
    }
    heard
}

/// The bar each note stands in.
fn bar_of(score: &Score, id: Id) -> usize {
    score.parts[0].staves[0]
        .measures
        .iter()
        .position(|measure| {
            measure
                .voices
                .iter()
                .flat_map(|voice| &voice.events)
                .flat_map(notes)
                .any(|note| note.id == id)
        })
        .unwrap_or_else(|| panic!("note {id:?} is gone"))
}

fn ties(score: &Score) -> Vec<(Id, Id)> {
    score.parts[0]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Tie)
        .map(|tie| (tie.from, tie.to))
        .collect()
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is writable")
}

/// Does `edit`, which is one step of Undo, and checks that every note there was
/// and still is sounds as it did, and that Undo and Redo give the two documents
/// back exactly.
fn kept(session: &mut Session, edit: impl FnOnce(&mut Session)) {
    let (before, sounded) = (json(session), heard(session.score()));

    edit(session);

    let sounds = heard(session.score());
    for (id, key) in &sounded {
        if let Some(now) = sounds.get(id) {
            assert_eq!(now, key, "note {id:?} sounds otherwise");
        }
    }
    assert_eq!(lint(session.score()), Vec::new());
    let after = json(session);
    session.undo().expect("one step undoes it");
    assert_eq!(json(session), before);
    session.redo().expect("and one redoes it");
    assert_eq!(json(session), after);
}

fn caret(measure: usize, quarters: i64) -> Caret {
    Caret {
        part: 0,
        staff: 0,
        measure,
        onset: Beats::new(quarters, 4),
    }
}

fn enter(session: &mut Session, at: Caret, event: Event, mode: EntryMode) {
    let entry = session
        .entry_at(at, None, event, mode)
        .expect("it goes there");
    session.apply(entry.commands).expect("the batch applies");
}

fn id(session: &Session, bar: usize, at: usize) -> Id {
    note(session.score(), bar, at).id
}

#[test]
fn sound_is_kept_by_insert_mode() {
    let mut score = six_bars();
    // A reminder that would name another pitch once the note is written anew.
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[1].voices[0].events[3] else {
        unreachable!("a note");
    };
    chord.notes[0].accidental = Some(Accidental::Natural);
    chord.notes[0].accidental_parentheses = true;
    let mut session = open_or_skip!(score);
    let (into, out) = (id(&session, 1, 3), id(&session, 3, 3));

    kept(&mut session, |session| {
        enter(session, caret(1, 0), quarter(Step::C), EntryMode::Insert);
    });

    let score = session.score();
    assert_eq!((bar_of(score, into), bar_of(score, out)), (2, 4));
    let pushed = note(score, 2, 0);
    assert_eq!(written(pushed), Pitch::new(Step::D, 0, 5));
    assert_eq!(
        (pushed.accidental, pushed.accidental_parentheses),
        (None, false)
    );
    // Back to the flute, where it is written as it sounds: D as the clarinet's
    // third space sounded it, C.
    assert_eq!(written(note(score, 4, 0)), Pitch::new(Step::C, 0, 5));
}

#[test]
fn sound_is_kept_by_a_length() {
    let mut session = open_or_skip!(six_bars());
    let (first, last) = (id(&session, 1, 0), id(&session, 1, 3));

    kept(&mut session, |session| {
        let moved = session
            .relength(&[first], Duration::new(NoteValue::Half), None)
            .expect("there is room");
        session.apply(moved.commands).expect("the batch applies");
    });

    assert_eq!(bar_of(session.score(), last), 2);
    assert_eq!(written(note(session.score(), 2, 0)).step, Step::D);
}

#[test]
fn sound_is_kept_by_both_pieces_of_a_note_cut_at_the_change_without_a_tie() {
    use Step::{B, D, F};
    let score = || {
        let bar = || {
            vec![
                quarter(B),
                quarter(B),
                quarter(B),
                chord(F, 1, 5, NoteValue::Quarter),
            ]
        };
        played(vec![bar(), bar(), bar()], 1, 3)
    };
    let assert_cut = |session: &Session| {
        let score = session.score();
        let (head, tail) = (note(score, 0, 3), note(score, 1, 0));
        assert_eq!(heard(score)[&head.id], heard(score)[&tail.id]);
        assert_eq!(written(tail), Pitch::new(Step::G, 1, 5));
        // Nothing carries the sharp over the barline any more.
        assert_eq!(tail.accidental, Some(Accidental::Sharp));
        assert_eq!(ties(score), []);
    };

    // A note that was there, made longer.
    let mut session = open_or_skip!(score());
    let long = id(&session, 0, 3);
    kept(&mut session, |session| {
        let moved = session
            .relength(&[long], Duration::new(NoteValue::Half), None)
            .expect("there is room");
        session.apply(moved.commands).expect("the batch applies");
    });
    assert_eq!(id(&session, 0, 3), long);
    assert_cut(&session);

    // A new one, written across the change.
    let mut session = open_or_skip!(score());
    kept(&mut session, |session| {
        let half = chord(D, 0, 5, NoteValue::Half);
        enter(session, caret(0, 3), half, EntryMode::Insert);
    });
    let score = session.score();
    let (head, tail) = (note(score, 0, 3), note(score, 1, 0));
    assert_eq!(written(head), Pitch::new(Step::D, 0, 5));
    assert_eq!(written(tail), Pitch::new(Step::E, 0, 5));
    assert_eq!(ties(score), []);
}

#[test]
fn sound_is_kept_by_a_new_metre() {
    let mut session = open_or_skip!(six_bars());
    let pitches = |session: &Session| -> Vec<(Id, Pitch)> {
        let measures = &session.score().parts[0].staves[0].measures;
        let events = measures.iter().flat_map(|bar| &bar.voices[0].events);
        events
            .flat_map(notes)
            .map(|note| (note.id, written(note)))
            .collect()
    };
    let before = pitches(&session);
    let switched = id(&session, 2, 0);
    let all = bars(0, 5);

    kept(&mut session, |session| {
        let edit = session
            .change_bars(
                &all,
                BarChange::Time {
                    beats: 3,
                    unit: 4,
                    symbol: None,
                },
            )
            .expect("the bars divide");
        session.apply(edit.commands).expect("the batch applies");
    });

    // Every note stayed with its instrument, though its bar has another number.
    assert_ne!(bar_of(session.score(), switched), 2);
    let after = pitches(&session);
    for held in before {
        assert!(after.contains(&held), "{held:?} is written otherwise");
    }
}

fn bars(first: usize, last: usize) -> BarRange {
    let bar = |measure| BarAt {
        part: 0,
        staff: 0,
        measure,
    };
    BarRange {
        from: bar(first),
        to: bar(last),
        stack: false,
    }
}

#[test]
fn sound_is_kept_by_inserted_and_removed_bars() {
    for (first, last, insert) in [
        (1, 1, true),
        (2, 3, true),
        (2, 2, false),
        (3, 4, false),
        (1, 2, false),
        // The bar the switch stood in comes first: it is the part's own then.
        (0, 1, false),
    ] {
        let mut session = open_or_skip!(six_bars());
        kept(&mut session, |session| {
            let range = bars(first, last);
            let edit = if insert {
                session.insert_bars(&range, false)
            } else {
                session.remove_bars(&range)
            };
            let edit = edit.expect("the bars are there");
            session.apply(edit.commands).expect("the batch applies");
        });
    }
}

#[test]
fn sound_is_left_by_a_change_of_the_whole_part() {
    let mut session = open_or_skip!(six_bars());
    let part = session.score().parts[0].id;

    kept(&mut session, |session| {
        let change = PartEdit::Change {
            part,
            instrument: Instrument::AltoFlute,
        };
        let done = session
            .edit_parts(&change, NameLanguage::English)
            .expect("an alto flute takes the part")
            .expect("something changes");
        assert_eq!(done.octaves, 0);
    });

    // Its own bars are written for it, and the clarinet's are as they were.
    assert_eq!(written(note(session.score(), 0, 0)).step, Step::F);
    assert_eq!(written(note(session.score(), 2, 0)).step, Step::D);
}

#[test]
fn sound_is_written_once_for_a_key_played_in_a_switched_bar() {
    let mut session = open_or_skip!(six_bars());
    let at = id(&session, 2, 0);
    let mut keys = KeyEntry::default();
    keys.start(&session, &[at], None, 0);
    let with = With {
        value: NoteValue::Quarter,
        voice: None,
        mode: EntryMode::Insert,
    };

    let pressed = keys
        .key(&mut session, KeyEvent::Down(72), true, with)
        .expect("the key enters");

    let Pressed::Entered(entry) = pressed else {
        panic!("{pressed:?}");
    };
    let score = session.score();
    assert_eq!(heard(score)[&entry.entered[0]], 72);
    assert_eq!(written(note(score, 2, 0)), Pitch::new(Step::D, 0, 5));
}

#[test]
fn sound_is_kept_when_a_dot_takes_an_entry_back() {
    let mut session = open_or_skip!(six_bars());
    let (at, pushed) = (id(&session, 1, 0), id(&session, 1, 3));
    let sounded = heard(session.score())[&pushed];
    let mut keys = KeyEntry::default();
    keys.start(&session, &[at], None, 0);
    let with = With {
        value: NoteValue::Quarter,
        voice: None,
        mode: EntryMode::Insert,
    };
    let pressed = keys
        .key(&mut session, KeyEvent::Down(60), true, with)
        .expect("the key enters");
    let Pressed::Entered(entry) = pressed else {
        panic!("{pressed:?}");
    };
    assert_eq!(bar_of(session.score(), pushed), 2);

    let before = json(&session);
    let dotted = keys
        .dot(&mut session, &entry.entered, EntryMode::Insert)
        .expect("the entry goes back in");

    assert!(matches!(dotted, Pressed::Entered(_)), "{dotted:?}");
    let score = session.score();
    assert_eq!(bar_of(score, pushed), 2);
    assert_eq!(heard(score)[&pushed], sounded);
    let after = json(&session);
    session.undo().expect("one step undoes the dot");
    assert_eq!(json(&session), before);
    session.redo().expect("and one redoes it");
    assert_eq!(json(&session), after);
}

/// Three quarters and a rest of flute, then the clarinet.
fn open_end() -> Score {
    use Step::{B, D};
    played(
        vec![
            vec![quarter(B), quarter(B), quarter(B), rest(NoteValue::Quarter)],
            four([D, D, D, D]),
        ],
        1,
        2,
    )
}

#[test]
fn sound_is_kept_by_an_entry_made_a_grace_over_the_change() {
    let mut session = open_or_skip!(open_end());
    let at = match &events(session.score(), 0)[3] {
        Event::Rest(rest) => rest.id,
        Event::Chord(_) => unreachable!("a rest"),
    };
    let mut keys = KeyEntry::default();
    keys.start(&session, &[at], None, 0);
    // It fills the rest, so the note it can lead to is the clarinet's.
    let with = With {
        value: NoteValue::Quarter,
        voice: None,
        mode: EntryMode::Overwrite,
    };
    let pressed = keys
        .key(&mut session, KeyEvent::Down(77), true, with)
        .expect("the key enters");
    let Pressed::Entered(entry) = pressed else {
        panic!("{pressed:?}");
    };
    assert_eq!(bar_of(session.score(), entry.entered[0]), 0);

    let graced = keys
        .grace(&mut session, &entry.entered, true)
        .expect("the note turns into a grace");

    assert!(matches!(graced, Graced::Entered(_)), "{graced:?}");
    let score = session.score();
    assert_eq!(bar_of(score, entry.entered[0]), 1);
    assert_eq!(heard(score)[&entry.entered[0]], 77);
}

#[test]
fn sound_is_kept_by_a_note_turned_into_a_grace_of_the_next_bar() {
    let mut score = open_end();
    let events = &mut score.parts[0].staves[0].measures[0].voices[0].events;
    events[3] = quarter(Step::F);
    score.assign_ids();
    let mut session = open_or_skip!(score);
    let last = id(&session, 0, 3);

    kept(&mut session, |session| {
        let entry = session.grace_toggle(&[last]).expect("a note follows");
        session.apply(entry.commands).expect("the batch applies");
    });

    assert_eq!(bar_of(session.score(), last), 1);
}

#[test]
fn sound_is_kept_on_both_strikes_of_a_chord_held_over_the_change() {
    let mut session = open_or_skip!(played(
        vec![
            four([Step::B, Step::B, Step::B, Step::B]),
            vec![rest(NoteValue::Whole)],
        ],
        1,
        2,
    ));
    let at = id(&session, 0, 3);
    let mut keys = KeyEntry::default();
    keys.start(&session, &[at], None, 0);
    let mut lengths =
        Lengths::start(&session, &mut keys, &[at], None, None, 0).expect("the mode starts");
    // Made a half, which is struck again at the change.
    let current = lengths.current().to_vec();
    lengths
        .act(&mut session, &current, LengthKey::Value(NoteValue::Half))
        .expect("the step applies");
    let current = lengths.current().to_vec();
    lengths
        .act(&mut session, &current, LengthKey::Rest)
        .expect("the step applies");
    // Then two keys held down.
    for key in [72, 76] {
        let current = lengths.current().to_vec();
        lengths
            .key(&mut session, &current, KeyEvent::Down(key), true)
            .expect("the key enters");
    }

    let score = session.score();
    let heard = heard(score);
    for (bar, at) in [(0, 3), (1, 0)] {
        let sounds: Vec<i32> = notes(&events(score, bar)[at])
            .iter()
            .map(|note| heard[&note.id])
            .collect();
        assert_eq!(sounds, [72, 76], "bar {bar}");
    }
    assert_eq!(ties(score), []);
}

#[test]
fn sound_is_kept_on_both_strikes_of_a_note_played_again() {
    let mut session = open_or_skip!(played(
        vec![
            four([Step::B, Step::B, Step::B, Step::B]),
            vec![rest(NoteValue::Whole)],
        ],
        1,
        2,
    ));
    let at = id(&session, 0, 3);
    let mut keys = KeyEntry::default();
    keys.start(&session, &[at], None, 0);
    let mut lengths =
        Lengths::start(&session, &mut keys, &[at], None, None, 0).expect("the mode starts");
    let step = |session: &mut Session, lengths: &mut Lengths, key: LengthKey| {
        let current = lengths.current().to_vec();
        lengths
            .act(session, &current, key)
            .expect("the step applies");
    };
    let play = |session: &mut Session, lengths: &mut Lengths, key: u8| {
        let current = lengths.current().to_vec();
        lengths
            .key(session, &current, KeyEvent::Down(key), true)
            .expect("the key enters");
    };
    let sounds = |session: &Session| {
        let score = session.score();
        let heard = heard(score);
        [(0, 3), (1, 0)].map(|(bar, at)| -> Vec<i32> {
            notes(&events(score, bar)[at])
                .iter()
                .map(|note| heard[&note.id])
                .collect()
        })
    };
    // A note over the change, played, dotted and played again.
    step(
        &mut session,
        &mut lengths,
        LengthKey::Value(NoteValue::Half),
    );
    step(&mut session, &mut lengths, LengthKey::Rest);
    play(&mut session, &mut lengths, 72);
    lengths.release_all();
    step(&mut session, &mut lengths, LengthKey::Dot);
    let before = json(&session);

    play(&mut session, &mut lengths, 74);

    assert_eq!(sounds(&session), [vec![74], vec![74]]);
    assert_eq!(written(note(session.score(), 1, 0)).step, Step::E);
    assert_eq!(lint(session.score()), Vec::new());
    let after = json(&session);
    session.undo().expect("one step undoes the key");
    assert_eq!(json(&session), before);
    session.redo().expect("and one redoes it");
    assert_eq!(json(&session), after);
}

/// Puts an 8va over the second voice of the bar at `bar`, and so over the first.
fn under_8va(session: &mut Session, bar: usize) {
    let held: Vec<Source> = session.score().parts[0].staves[0].measures[bar].voices[1]
        .events
        .iter()
        .flat_map(notes)
        .map(|note| Source::new(note.id))
        .collect();
    let commands = session
        .line_toggle(&held, LineKind::OctaveUp)
        .expect("a line goes over them");
    session.apply(commands).expect("the batch applies");
}

/// Three B and an F of flute, then the clarinet, whose bar has a second voice
/// for an octave line to stand over.
fn two_voices_after(first: Vec<Event>) -> Score {
    use Step::{B, D, E, F, G};
    let mut score = played(
        vec![four([B, B, B, F]), first, vec![rest(NoteValue::Whole)]],
        1,
        2,
    );
    score.parts[0].staves[0].measures[1].voices.push(Voice {
        number: 2,
        events: four([D, E, F, G]),
    });
    score.assign_ids();
    score
}

/// Does `edit` and checks what `id` sounds before and after it, with Undo and
/// Redo.
fn moved_by_a_line(
    session: &mut Session,
    id: Id,
    sounds: [i32; 2],
    edit: impl FnOnce(&mut Session),
) {
    let before = json(session);
    assert_eq!(heard(session.score())[&id], sounds[0]);

    edit(session);

    assert_eq!(heard(session.score())[&id], sounds[1]);
    assert_eq!(lint(session.score()), Vec::new());
    let after = json(session);
    session.undo().expect("one step undoes it");
    assert_eq!(json(session), before);
    session.redo().expect("and one redoes it");
    assert_eq!(json(session), after);
}

#[test]
fn sound_is_kept_by_a_note_that_goes_under_an_octave_line() {
    let mut session = open_or_skip!(two_voices_after(vec![rest(NoteValue::Whole)]));
    under_8va(&mut session, 1);
    let pushed = id(&session, 0, 3);

    // The line lifts it an octave, as it stays on its place on the page.
    moved_by_a_line(&mut session, pushed, [77, 89], |session| {
        enter(session, caret(0, 0), quarter(Step::C), EntryMode::Insert);
    });

    assert_eq!(bar_of(session.score(), pushed), 1);
}

#[test]
fn sound_is_kept_by_a_note_that_leaves_an_octave_line() {
    use Step::{D, E, F, G};
    let mut session = open_or_skip!(two_voices_after(four([D, E, F, G])));
    under_8va(&mut session, 1);
    let pushed = id(&session, 1, 3);

    moved_by_a_line(&mut session, pushed, [89, 77], |session| {
        enter(session, caret(1, 0), quarter(Step::C), EntryMode::Insert);
    });

    assert_eq!(bar_of(session.score(), pushed), 2);
}

#[test]
fn sound_is_kept_by_a_piece_cut_off_under_an_octave_line() {
    let mut session = open_or_skip!(two_voices_after(vec![rest(NoteValue::Whole)]));
    under_8va(&mut session, 1);
    let long = id(&session, 0, 3);

    // The line goes on over the tie, so both pieces are an octave up.
    moved_by_a_line(&mut session, long, [77, 89], |session| {
        let moved = session
            .relength(&[long], Duration::new(NoteValue::Half), None)
            .expect("there is room");
        session.apply(moved.commands).expect("the batch applies");
    });

    let score = session.score();
    assert_eq!(heard(score)[&note(score, 1, 0).id], 89);
    assert_eq!(ties(score), []);
}

#[test]
fn sound_is_not_tied_over_a_change() {
    let session = open_or_skip!(played(
        vec![
            vec![chord(Step::C, 0, 5, NoteValue::Whole)],
            vec![chord(Step::C, 0, 5, NoteValue::Whole)],
        ],
        1,
        2,
    ));
    let (one, two) = (id(&session, 0, 0), id(&session, 1, 0));
    for held in [vec![one], vec![two], vec![one, two]] {
        assert_eq!(session.tie_toggle(&held).map(|_| ()), None, "{held:?}");
    }
}

#[test]
fn sound_is_as_written_where_a_file_ties_over_a_change() {
    let mut score = played(
        vec![
            vec![chord(Step::C, 0, 5, NoteValue::Whole)],
            vec![chord(Step::C, 0, 5, NoteValue::Whole)],
            vec![chord(Step::C, 0, 5, NoteValue::Whole)],
        ],
        1,
        3,
    );
    let tie = Spanner::new(
        SpannerKind::Tie,
        note(&score, 0, 0).id,
        note(&score, 1, 0).id,
    );
    score.parts[0].spanners.push(tie);
    score.assign_ids();
    let mut session = open_or_skip!(score);
    let (one, two) = (id(&session, 0, 0), id(&session, 1, 0));

    enter(
        &mut session,
        caret(2, 0),
        quarter(Step::E),
        EntryMode::Overwrite,
    );
    assert_eq!(ties(session.score()), [(one, two)]);

    // It can still be taken off.
    for held in [vec![one], vec![one, two]] {
        let commands = session.tie_toggle(&held).expect("a tie to take off");
        session.apply(commands).expect("the batch applies");
        assert_eq!(ties(session.score()), [], "{held:?}");
        session.undo().expect("undone");
    }
}

#[test]
fn sound_of_a_drum_staff_is_left_as_written() {
    let mut score = six_bars();
    let measures = &mut score.parts[0].staves[0].measures;
    measures[0].attributes.clef = Some(Clef::PERCUSSION);
    let mut session = open_or_skip!(score);
    let pushed = id(&session, 1, 3);

    enter(
        &mut session,
        caret(1, 0),
        quarter(Step::C),
        EntryMode::Insert,
    );

    let score = session.score();
    assert_eq!(bar_of(score, pushed), 2);
    assert_eq!(written(note(score, 2, 0)), Pitch::new(Step::C, 0, 5));
}

#[test]
fn sound_of_a_chord_name_stays_with_its_bar() {
    let mut score = six_bars();
    let name = Harmony::parse("C").expect("a chord");
    let held = &mut score.parts[0].staves[0].measures[1].voices[0].events;
    held[3].directions_mut().push(Direction {
        kind: DirectionKind::Harmony(name.clone()),
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    });
    let mut session = open_or_skip!(score);
    let pushed = id(&session, 1, 3);

    kept(&mut session, |session| {
        enter(session, caret(1, 0), quarter(Step::C), EntryMode::Insert);
    });

    // A chord name is the harmony from its beat on: it does not travel with the
    // note, so it stays written for the bar it names.
    let score = session.score();
    assert_eq!(bar_of(score, pushed), 2);
    let names = |bar: usize| -> Vec<DirectionKind> {
        events(score, bar)
            .iter()
            .flat_map(Event::directions)
            .map(|direction| direction.kind.clone())
            .collect()
    };
    assert_eq!(names(1), [DirectionKind::Harmony(name)]);
    assert_eq!(names(2), []);
}

#[test]
fn sound_is_spelled_by_an_enharmonic_key() {
    let mut score = played(
        vec![
            vec![
                quarter(Step::B),
                quarter(Step::B),
                quarter(Step::B),
                chord(Step::F, 1, 5, NoteValue::Quarter),
            ],
            vec![rest(NoteValue::Whole)],
        ],
        1,
        2,
    );
    let measures = &mut score.parts[0].staves[0].measures;
    // Concert F sharp, which the clarinet writes as A flat.
    measures[0].attributes.key = Some(Key::Fifths(6));
    measures[1].attributes.key = Some(Key::Fifths(-4));
    let mut session = open_or_skip!(score);
    let pushed = id(&session, 0, 3);

    kept(&mut session, |session| {
        enter(session, caret(0, 0), quarter(Step::C), EntryMode::Insert);
    });

    let score = session.score();
    assert_eq!(bar_of(score, pushed), 1);
    let held = note(score, 1, 0);
    assert_eq!(written(held), Pitch::new(Step::A, -1, 5));
    assert_eq!(held.accidental, None);
    assert!(matches!(held.placement, NotePlacement::Pitched(_)));
}

/// A quarter on the snare drum.
fn snare() -> Event {
    let mut held = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    held.notes = vec![Note::placed(NotePlacement::Unpitched {
        display: Some((Step::C, 5)),
        sound: Some(38),
    })];
    Event::Chord(held)
}

/// Two bars of flute, two of the drum set and two of flute again, with room at
/// the end for what is pushed there.
fn around_drums() -> Score {
    let mut score = six_bars();
    for (at, measure) in score.parts[0].staves[0].measures.iter_mut().enumerate() {
        match at {
            2 => {
                measure.attributes.switch = Some(InstrumentSwitch {
                    instrument: Some(Instrument::DrumSet),
                    transpose: None,
                    short: Some("Dr.".to_owned()),
                });
                measure.attributes.clef = Some(Clef::PERCUSSION);
                measure.attributes.key = Some(Key::C_MAJOR);
                measure.attributes.key_hidden = true;
            }
            4 => measure.attributes.clef = Some(Clef::TREBLE),
            _ => {}
        }
        if at == 2 || at == 3 {
            measure.voices[0].events = (0..4).map(|_| snare()).collect();
        }
    }
    score.assign_ids();
    score
}

#[test]
fn notes_are_not_moved_to_or_from_drums() {
    let mut session = open_or_skip!(around_drums());
    let before = json(&session);
    let refused = |session: &mut Session, commands| {
        assert_eq!(session.apply(commands), Err(EditError::AcrossDrums));
        assert_eq!(json(session), before);
        assert!(!session.can_undo());
    };

    // Insert mode, from a pitched bar into drums and from drums out of them.
    for (bar, event) in [(1, quarter(Step::C)), (3, snare())] {
        let entry = session
            .entry_at(caret(bar, 0), None, event, EntryMode::Insert)
            .expect("it goes there");
        refused(&mut session, entry.commands);
    }
    // A longer note cut at the barline before the drums.
    let last = id(&session, 1, 3);
    let moved = session
        .relength(&[last], Duration::new(NoteValue::Half), None)
        .expect("there is room");
    refused(&mut session, moved.commands);

    // Within the drums, and within the pitched bars, they move.
    let entry = session
        .entry_at(caret(2, 0), None, snare(), EntryMode::Overwrite)
        .expect("it goes there");
    session.apply(entry.commands).expect("drums on drums");
    enter(
        &mut session,
        caret(4, 0),
        quarter(Step::C),
        EntryMode::Insert,
    );
}

#[test]
fn notes_are_judged_by_the_clef_where_they_stand() {
    // As a file may have it: drums from the middle of the second bar on.
    let mut score = six_bars();
    let measures = &mut score.parts[0].staves[0].measures;
    for (at, measure) in measures.iter_mut().enumerate() {
        measure.attributes.switch = None;
        if at > 0 {
            measure.attributes.key = None;
        }
        let drums = match at {
            0 => 4..4,
            1 => 2..4,
            _ => 0..measure.voices[0].events.len(),
        };
        for event in &mut measure.voices[0].events[drums] {
            if let Event::Chord(_) = event {
                *event = snare();
            }
        }
    }
    *measures[1].voices[0].events[2].clef_change_mut() = Some(Clef::PERCUSSION);
    score.assign_ids();
    let mut session = open_or_skip!(score);
    let drums = session.score().parts[0].staves[0].drum_notes();
    let last = id(&session, 1, 3);

    // A drum put in among them pushes drums into the next bar, which is of
    // drums too.
    enter(&mut session, caret(1, 2), snare(), EntryMode::Insert);
    let held = &session.score().parts[0].staves[0];
    assert_eq!(bar_of(session.score(), last), 2);
    assert!(drums.iter().all(|id| held.drum_notes().contains(id)));
}

/// No tie joins the two notes a change cuts one into, so the pieces after it
/// are found by their place in the chord when a dot makes the unit whole again.
#[test]
fn dot_on_a_note_cut_over_a_change_and_tied_beyond_it_applies() {
    let c = chord(Step::C, 0, 5, NoteValue::Eighth);
    let first = vec![
        rest(NoteValue::Quarter),
        rest(NoteValue::Quarter),
        rest(NoteValue::Eighth),
        c,
        rest(NoteValue::Quarter),
    ];
    let score = played(vec![first, vec![rest(NoteValue::Whole)]], 1, 9);
    let mut session = open_or_skip!(score);
    let score = session.score();
    let at = score.parts[0].staves[0].measures[0].voices[0].events[3].ids()[1];
    let mut keys = KeyEntry::default();
    keys.start(&session, &[at], None, 0);
    let mut lengths =
        Lengths::start(&session, &mut keys, &[at], None, None, 0).expect("the mode starts");

    // Cut at the barline, the part after it a half and an eighth, tied.
    for key in [LengthKey::Value(NoteValue::Whole), LengthKey::Dot] {
        let current = lengths.current().to_vec();
        lengths
            .act(&mut session, &current, key)
            .expect("the batch applies");
    }

    assert_eq!(lint(session.score()), Vec::new());
}
