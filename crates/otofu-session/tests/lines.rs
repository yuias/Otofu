//! Octave lines, trill lines and pedals put over the held notes, turned and
//! taken off, lines kept over their notes through other edits, and the ends of
//! lines dragged to other notes.

use otofu_document::Document;
use otofu_drawlist::Point;
use otofu_engrave::EngraveOptions;
use otofu_engrave::hit;
use otofu_engrave::layout::{Attached, MarkKind, MarkRole, PathCommand, Source};
use otofu_engrave::metrics::Metrics;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Beats, Blank, Chord, Clef, Command, Direction, DirectionKind, Duration, Event,
    GlissandoLine, Grace, Hairpin, Id, LineEnd, Note, NotePlacement, NoteValue, Ornament,
    OrnamentKind, Pitch, Placement, Rest, Score, Spanner, SpannerKind, Step, TimeSignature,
    Transpose, Voice,
};
use otofu_session::{
    BarAt, BarEdit, BarRange, BarRefusal, EntryMode, GripEnd, LineGrip, LineKind, LineMove,
    LineStop, MarkChange, Session, StaffText, TextKind, View,
};
use std::collections::{HashMap, HashSet};

macro_rules! font_or_skip {
    () => {
        match otofu_font::assets_dir() {
            Some(assets) => SmuflFont::load_bravura(&assets).expect("unreadable assets"),
            None => {
                eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
                return;
            }
        }
    };
}

const OCTAVES: [(LineKind, i8); 4] = [
    (LineKind::OctaveUp, 1),
    (LineKind::OctaveDown, -1),
    (LineKind::TwoOctavesUp, 2),
    (LineKind::TwoOctavesDown, -2),
];

/// A chord of `value` on `pitches`, each a step, an alteration and an octave.
fn chord(value: NoteValue, pitches: &[(Step, i8, i8)]) -> Chord {
    let duration = Duration::new(value);
    let pitch = |&(step, alter, octave): &(Step, i8, i8)| Pitch::new(step, alter, octave);
    let mut chord = Chord::single(pitch(&pitches[0]), duration);
    for more in &pitches[1..] {
        chord.notes.push(Note::new(pitch(more)));
    }
    chord
}

fn quarter(step: Step, octave: i8) -> Event {
    Event::Chord(chord(NoteValue::Quarter, &[(step, 0, octave)]))
}

fn quarters(steps: [Step; 4]) -> Vec<Event> {
    steps.map(|step| quarter(step, 5)).into()
}

/// One treble staff with `bars` in its first voice.
fn scored(bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        measures: bars.len() as u32,
        ..Blank::default()
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

/// The note `index` of a chord, by bar, voice and event of a staff.
fn note(score: &Score, part: usize, bar: usize, voice: usize, event: usize) -> Id {
    chord_of(score, part, bar, voice, event).notes[0].id
}

fn chord_of(score: &Score, part: usize, bar: usize, voice: usize, event: usize) -> &Chord {
    match &score.parts[part].staves[0].measures[bar].voices[voice].events[event] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn tie(score: &mut Score, from: Id, to: Id) {
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    score.assign_ids();
}

/// Two parts, the second transposing. The first has accidentals, ledger lines
/// both ways, a beam, graces, a second voice and a tie over the barline.
fn busy() -> Score {
    let mut score = scored(vec![quarters([Step::C; 4]), quarters([Step::C; 4])]);

    let mut graced = chord(NoteValue::Quarter, &[(Step::D, 1, 6)]);
    graced.graces = vec![
        Grace::single(Pitch::new(Step::C, 1, 6), NoteValue::Eighth),
        Grace::single(Pitch::new(Step::B, -1, 5), NoteValue::Eighth),
    ];
    score.parts[0].staves[0].measures[0].voices[0].events = vec![
        Event::Chord(chord(
            NoteValue::Quarter,
            &[(Step::F, 1, 5), (Step::G, 1, 5), (Step::E, -1, 6)],
        )),
        Event::Chord(graced),
        Event::Chord(chord(NoteValue::Eighth, &[(Step::A, 0, 5)])),
        Event::Chord(chord(NoteValue::Eighth, &[(Step::B, 0, 5)])),
        Event::Chord(chord(NoteValue::Quarter, &[(Step::G, 1, 5)])),
    ];
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: [(Step::C, 4), (Step::B, 3)]
            .map(|(step, octave)| Event::Chord(chord(NoteValue::Half, &[(step, 0, octave)])))
            .into(),
    });
    score.parts[0].staves[0].measures[1].voices[0].events = vec![
        Event::Chord(chord(NoteValue::Quarter, &[(Step::G, 1, 5)])),
        quarter(Step::G, 5),
        Event::Chord(chord(NoteValue::Half, &[(Step::C, 1, 6)])),
    ];

    let mut second = scored(vec![
        quarters([Step::D, Step::E, Step::F, Step::G]),
        quarters([Step::A, Step::B, Step::C, Step::D]),
    ])
    .parts
    .remove(0);
    second.source_id = "P2".into();
    second.transpose = Some(Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    });
    for measure in &mut second.staves[0].measures {
        measure.id = Id::UNASSIGNED;
        for voice in &mut measure.voices {
            for event in &mut voice.events {
                if let Event::Chord(chord) = event {
                    chord.id = Id::UNASSIGNED;
                    chord.notes[0].id = Id::UNASSIGNED;
                }
            }
        }
    }
    second.id = Id::UNASSIGNED;
    score.parts.push(second);
    score.assign_ids();

    let from = note(&score, 0, 0, 0, 4);
    let to = note(&score, 0, 1, 0, 0);
    tie(&mut score, from, to);
    let tied = HashSet::from([to]);
    for part in &mut score.parts {
        part.staves[0].write_accidentals(&tied);
    }
    // The last G sharp of bar one says so itself: a line over one of the two
    // would otherwise put the other in another octave, and have it signed.
    let last = &mut score.parts[0].staves[0].measures[0].voices[0].events[4];
    if let Event::Chord(chord) = last {
        chord.notes[0].accidental = Some(Accidental::Sharp);
    }
    score
}

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

fn held(ids: impl IntoIterator<Item = Id>) -> Vec<Source> {
    ids.into_iter().map(Source::new).collect()
}

/// Every chord and grace note of the score, as a sweep of it all holds them.
fn all_notes(score: &Score) -> Vec<Source> {
    let chords = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        });
    held(chords.flat_map(|chord| {
        let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
        graces.chain(&chord.notes).map(|note| note.id)
    }))
}

/// The octave of every pitched note of a part, graces included, in order.
fn octaves(score: &Score, part: usize) -> Vec<i8> {
    score.parts[part]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            graces.chain(&chord.notes)
        })
        .filter_map(|note| Some(note.pitch()?.octave))
        .collect()
}

fn raised(octaves: &[i8], by: i8) -> Vec<i8> {
    octaves.iter().map(|octave| octave + by).collect()
}

/// The octave lines of a part as their counts and ends.
fn lines(session: &Session, part: usize) -> Vec<(i8, Id, Id)> {
    session.score().parts[part]
        .spanners
        .iter()
        .filter_map(|line| match line.kind {
            SpannerKind::OctaveLine { octaves } => Some((octaves, line.from, line.to)),
            _ => None,
        })
        .collect()
}

fn chord_id(session: &Session, part: usize, bar: usize, voice: usize, event: usize) -> Id {
    chord_of(session.score(), part, bar, voice, event).id
}

/// Everything drawn of the notes themselves, measured from the top line of its
/// staff, which the room an octave line takes may move.
fn drawn(session: &Session) -> Vec<String> {
    let of_the_notes = |role| {
        matches!(
            role,
            MarkRole::Notehead
                | MarkRole::Accidental
                | MarkRole::LedgerLine
                | MarkRole::AugmentationDot
                | MarkRole::Stem
                | MarkRole::Flag
                | MarkRole::Beam
                | MarkRole::Tie
                | MarkRole::KeySignature
        )
    };
    let mut marks = Vec::new();
    for page in &session.layout().pages {
        for system in &page.systems {
            for (index, staff) in system.staves.iter().enumerate() {
                let mut moved = system.clone();
                moved.translate(-staff.top);
                let staff = &moved.staves[index];
                let all = staff.marks.iter().chain(
                    staff
                        .measures
                        .iter()
                        .flat_map(|measure| measure.marks.iter()),
                );
                marks.extend(
                    all.filter(|mark| of_the_notes(mark.role()))
                        .map(|mark| format!("{} {} {:.2?}", staff.part, staff.staff, mark.kind)),
                );
            }
        }
    }
    marks
}

fn line_marks_drawn(session: &Session) -> Vec<(Source, Point)> {
    session
        .layout()
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| system.marks())
        .filter_map(|mark| match &mark.kind {
            MarkKind::Line(line) if line.role == MarkRole::OctaveLine => {
                let middle = Point::new(
                    (line.from.x + line.to.x) * 0.5,
                    (line.from.y + line.to.y) * 0.5,
                );
                Some((mark.source?, middle))
            }
            _ => None,
        })
        .collect()
}

fn toggle(session: &mut Session, held: &[Source], kind: LineKind) {
    let commands = session.line_toggle(held, kind).expect("a change");
    session.apply(commands).expect("the batch applies");
}

/// The score as saved, ids included.
fn saved(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score")
}

#[test]
fn octave_line_leaves_the_notes_on_the_page() {
    for (kind, by) in OCTAVES {
        let font = font_or_skip!();
        let score = busy();
        let all = all_notes(&score);
        let part = score.parts[1].id;
        let was = [octaves(&score, 0), octaves(&score, 1)];
        let mut session = opened(score, font);
        let before = drawn(&session);
        assert!(before.iter().any(|mark| mark.contains("Accidental")));
        assert!(before.iter().any(|mark| mark.contains("LedgerLine")));
        assert!(before.iter().any(|mark| mark.contains("Tie")));

        toggle(&mut session, &all, kind);
        assert_eq!(drawn(&session), before, "{kind:?}");
        assert!(!line_marks_drawn(&session).is_empty());
        for (index, was) in was.iter().enumerate() {
            assert_eq!(octaves(session.score(), index), raised(was, by), "{kind:?}");
        }

        // On the transposing part's own page too.
        session.set_view(View::Part(part)).expect("a part");
        let own = drawn(&session);
        assert!(!own.is_empty());
        toggle(&mut session, &all, kind);
        assert_eq!(drawn(&session), own, "{kind:?}");
        assert_eq!(octaves(session.score(), 1), was[1]);
        toggle(&mut session, &all, kind);
        assert_eq!(drawn(&session), own, "{kind:?}");
    }
}

#[test]
fn octave_line_off_brings_the_pitch_back() {
    let font = font_or_skip!();
    let score = busy();
    let all = all_notes(&score);
    let was = score.clone();
    let mut session = opened(score, font);
    assert_eq!(session.line_marks(&all), []);
    let before = saved(&session);

    toggle(&mut session, &all, LineKind::OctaveDown);
    assert_eq!(session.line_marks(&all), [LineKind::OctaveDown]);
    assert_eq!(octaves(session.score(), 0), raised(&octaves(&was, 0), -1));
    let with_line = saved(&session);
    toggle(&mut session, &all, LineKind::OctaveDown);
    assert_eq!(session.score(), &was);
    assert!(lines(&session, 0).is_empty());

    session.undo().expect("one step");
    assert_eq!(saved(&session), with_line);
    session.undo().expect("one step");
    assert_eq!(saved(&session), before);
}

#[test]
fn octave_line_is_turned() {
    let font = font_or_skip!();
    let score = scored(vec![quarters([Step::C, Step::D, Step::E, Step::F])]);
    let picked = held([note(&score, 0, 0, 0, 1), note(&score, 0, 0, 0, 2)]);
    let mut session = opened(score, font);
    toggle(&mut session, &picked, LineKind::OctaveUp);
    let id = session.score().parts[0].spanners[0].id;
    let before = drawn(&session);
    assert_eq!(octaves(session.score(), 0), [5, 6, 6, 5]);

    // Over the same notes.
    toggle(&mut session, &picked, LineKind::TwoOctavesUp);
    assert_eq!(octaves(session.score(), 0), [5, 7, 7, 5]);
    assert_eq!(drawn(&session), before);
    assert_eq!(session.score().parts[0].spanners[0].id, id);
    assert_eq!(session.score().parts[0].spanners.len(), 1);
    assert_eq!(session.line_marks(&picked), [LineKind::TwoOctavesUp]);

    // With the line held.
    let line = held([id]);
    assert_eq!(session.held(&[id]).lines, [id]);
    assert_eq!(session.line_marks(&line), [LineKind::TwoOctavesUp]);
    toggle(&mut session, &line, LineKind::OctaveDown);
    assert_eq!(octaves(session.score(), 0), [5, 4, 4, 5]);
    assert_eq!(drawn(&session), before);
    assert_eq!(session.score().parts[0].spanners[0].id, id);
    for other in [LineKind::Trill, LineKind::Pedal, LineKind::PedalLine] {
        assert_eq!(session.line_toggle(&line, other), None);
    }
    toggle(&mut session, &line, LineKind::OctaveDown);
    assert_eq!(octaves(session.score(), 0), [5, 5, 5, 5]);
    assert!(session.score().parts[0].spanners.is_empty());
}

#[test]
fn octave_line_replaces_one_it_overlaps() {
    let font = font_or_skip!();
    let score = scored(vec![quarters([Step::C, Step::D, Step::E, Step::F])]);
    let notes = [0, 1, 2, 3].map(|event| note(&score, 0, 0, 0, event));
    let mut session = opened(score, font);
    let chords = [0, 1, 2, 3].map(|event| chord_id(&session, 0, 0, 0, event));
    let before = drawn(&session);

    toggle(&mut session, &held(notes[..2].to_vec()), LineKind::OctaveUp);
    // Sharing the chord at its end is overlapping it.
    toggle(
        &mut session,
        &held(notes[1..3].to_vec()),
        LineKind::OctaveDown,
    );
    assert_eq!(lines(&session, 0), [(-1, chords[1], chords[2])]);
    assert_eq!(octaves(session.score(), 0), [5, 4, 4, 5]);
    assert_eq!(drawn(&session), before);

    // One that only stands beside another leaves it.
    toggle(&mut session, &held([notes[3]]), LineKind::OctaveUp);
    assert_eq!(
        lines(&session, 0),
        [(-1, chords[1], chords[2]), (1, chords[3], chords[3])]
    );
    assert_eq!(octaves(session.score(), 0), [5, 4, 4, 6]);
    assert_eq!(drawn(&session), before);

    toggle(&mut session, &held(notes.to_vec()), LineKind::TwoOctavesUp);
    assert_eq!(lines(&session, 0), [(2, chords[0], chords[3])]);
    assert_eq!(octaves(session.score(), 0), [7, 7, 7, 7]);
    assert_eq!(drawn(&session), before);
}

#[test]
fn octave_line_goes_on_to_the_end_of_a_tie() {
    let font = font_or_skip!();
    let score = busy();
    let first = note(&score, 0, 0, 0, 4);
    let second = note(&score, 0, 1, 0, 0);
    let ends = [
        chord_of(&score, 0, 0, 0, 4).id,
        chord_of(&score, 0, 1, 0, 0).id,
    ];
    let mut session = opened(score, font);
    let before = drawn(&session);

    for alone in [first, second] {
        toggle(&mut session, &held([alone]), LineKind::OctaveUp);
        assert_eq!(lines(&session, 0), [(1, ends[0], ends[1])]);
        assert_eq!(drawn(&session), before);
        assert_eq!(session.line_marks(&held([alone])), [LineKind::OctaveUp]);
        session.undo().expect("one step");
    }

    // A tie of the other voice, running out from under the notes held in the
    // first.
    let mut score = scored(vec![
        quarters([Step::C, Step::D, Step::E, Step::F]),
        quarters([Step::C, Step::D, Step::E, Step::F]),
    ]);
    for measure in &mut score.parts[0].staves[0].measures {
        measure.voices.push(Voice {
            number: 2,
            events: vec![Event::Chord(chord(NoteValue::Whole, &[(Step::A, 0, 3)]))],
        });
    }
    score.assign_ids();
    let (from, to) = (note(&score, 0, 0, 1, 0), note(&score, 0, 1, 1, 0));
    tie(&mut score, from, to);
    let picked = held([0, 2].map(|event| note(&score, 0, 0, 0, event)));
    let start = chord_of(&score, 0, 0, 0, 0).id;
    let end = chord_of(&score, 0, 1, 0, 0).id;
    let mut session = opened(score, font_or_skip!());
    let before = drawn(&session);
    toggle(&mut session, &picked, LineKind::OctaveDown);
    assert_eq!(lines(&session, 0), [(-1, start, end)]);
    assert_eq!(drawn(&session), before);
}

#[test]
fn octave_line_on_each_held_staff() {
    let font = font_or_skip!();
    let score = busy();
    let picked = held([note(&score, 0, 0, 0, 0), note(&score, 1, 1, 0, 1)]);
    let mut session = opened(score, font);
    let before = drawn(&session);
    let commands = session
        .line_toggle(&picked, LineKind::OctaveUp)
        .expect("a change");
    session.apply(commands).expect("the batch applies");
    let one = chord_id(&session, 0, 0, 0, 0);
    let other = chord_id(&session, 1, 1, 0, 1);
    assert_eq!(lines(&session, 0), [(1, one, one)]);
    assert_eq!(lines(&session, 1), [(1, other, other)]);
    assert_eq!(drawn(&session), before);
    session.undo().expect("one step");
    assert!(lines(&session, 0).is_empty() && lines(&session, 1).is_empty());

    // Two staves of one part, which share its list of lines.
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        measures: 1,
        ..Blank::default()
    });
    for (staff, octave) in score.parts[0].staves.iter_mut().zip([5, 3]) {
        staff.measures[0].voices[0].events = quarters([Step::C, Step::D, Step::E, Step::F]);
        for event in &mut staff.measures[0].voices[0].events {
            let Event::Chord(chord) = event else { continue };
            chord.notes[0].placement = NotePlacement::Pitched(Pitch::new(Step::C, 0, octave));
        }
    }
    score.assign_ids();
    let ends = [0, 1].map(|staff| {
        let Event::Chord(chord) = &score.parts[0].staves[staff].measures[0].voices[0].events[1]
        else {
            panic!("expected a chord");
        };
        (chord.id, chord.notes[0].id)
    });
    let picked = held(ends.map(|(_, note)| note));
    let mut session = opened(score, font_or_skip!());
    let before = drawn(&session);
    toggle(&mut session, &picked, LineKind::OctaveUp);
    assert_eq!(lines(&session, 0), ends.map(|(chord, _)| (1, chord, chord)));
    assert_eq!(octaves(session.score(), 0), [5, 6, 5, 5, 3, 4, 3, 3]);
    assert_eq!(drawn(&session), before);
    toggle(&mut session, &picked, LineKind::OctaveUp);
    assert!(lines(&session, 0).is_empty());
    assert_eq!(drawn(&session), before);
}

#[test]
fn octave_line_over_one_note() {
    let font = font_or_skip!();
    let score = scored(vec![quarters([Step::C, Step::D, Step::E, Step::F])]);
    let picked = held([note(&score, 0, 0, 0, 2)]);
    let mut session = opened(score, font);
    let chord = chord_id(&session, 0, 0, 0, 2);
    let before = drawn(&session);
    toggle(&mut session, &picked, LineKind::TwoOctavesDown);
    assert_eq!(lines(&session, 0), [(-2, chord, chord)]);
    assert_eq!(octaves(session.score(), 0), [5, 5, 3, 5]);
    assert_eq!(drawn(&session), before);
    assert!(!line_marks_drawn(&session).is_empty());
}

#[test]
fn octave_line_skips_percussion() {
    let font = font_or_skip!();
    let mut score = busy();
    score.parts[1].transpose = None;
    for measure in &mut score.parts[1].staves[0].measures {
        for event in &mut measure.voices[0].events {
            let Event::Chord(chord) = event else { continue };
            chord.notes[0].placement = NotePlacement::Unpitched {
                display: Some((Step::C, 5)),
                sound: None,
            };
        }
    }
    let drum = held([note(&score, 1, 0, 0, 0)]);
    let both = held([note(&score, 0, 0, 0, 0), note(&score, 1, 0, 0, 0)]);
    let mut session = opened(score, font);
    assert_eq!(session.line_toggle(&drum, LineKind::OctaveUp), None);
    assert_eq!(session.line_marks(&drum), []);
    toggle(&mut session, &both, LineKind::OctaveUp);
    assert_eq!(lines(&session, 0).len(), 1);
    assert!(lines(&session, 1).is_empty());
}

#[test]
fn octave_line_is_erased() {
    let font = font_or_skip!();
    let score = busy();
    let all = all_notes(&score);
    let was = score.clone();
    let mut session = opened(score, font);
    toggle(&mut session, &all, LineKind::OctaveUp);
    let before = drawn(&session);
    let first = session.score().parts[0].spanners[1].id;

    let (_, point) = line_marks_drawn(&session)
        .into_iter()
        .find(|(source, _)| source.id == first)
        .expect("the line is drawn");
    let target = session.hit(0, point, 0.3).expect("something is there");
    assert_eq!(target.role, MarkRole::OctaveLine);
    let erasure = session
        .erasure(&[(target.source, target.role)])
        .expect("a line is a mark");
    assert!(erasure.owners.is_empty());
    session.apply(erasure.commands).expect("the batch applies");

    assert!(lines(&session, 0).is_empty());
    assert_eq!(lines(&session, 1).len(), 1);
    assert_eq!(drawn(&session), before);
    assert_eq!(octaves(session.score(), 0), octaves(&was, 0));
}

#[test]
fn glissando_runs_from_note_to_note_and_turns_wavy() {
    let font = font_or_skip!();
    let two = |low: Step, high: Step| {
        Event::Chord(chord(NoteValue::Quarter, &[(low, 0, 4), (high, 0, 4)]))
    };
    let score = scored(vec![vec![
        two(Step::C, Step::E),
        two(Step::D, Step::F),
        Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))),
        two(Step::E, Step::G),
    ]]);
    let ids = |event: usize| chord_of(&score, 0, 0, 0, event).notes.iter().map(|n| n.id);
    let (first, second): (Vec<Id>, Vec<Id>) = (ids(0).collect(), ids(1).collect());
    let fourth: Vec<Id> = ids(3).collect();
    let before = score.clone();
    let mut session = opened(score.clone(), font);
    let drawn = |session: &Session| -> Vec<(SpannerKind, Id, Id)> {
        let spanners = &session.score().parts[0].spanners;
        spanners
            .iter()
            .map(|line| (line.kind, line.from, line.to))
            .collect()
    };
    let straight = SpannerKind::Glissando {
        line: GlissandoLine::Straight,
    };
    let wavy = SpannerKind::Glissando {
        line: GlissandoLine::Wavy,
    };

    // One note leads to the one in its place in the next chord.
    toggle(&mut session, &held([first[0]]), LineKind::Glissando);
    assert_eq!(drawn(&session), [(straight, first[0], second[0])]);

    // Both chords: the missing one is drawn, and then both go.
    let all = held(first.iter().chain(&second).copied());
    toggle(&mut session, &all, LineKind::Glissando);
    assert_eq!(drawn(&session).len(), 2);
    assert_eq!(session.line_marks(&all), [LineKind::Glissando]);
    toggle(&mut session, &all, LineKind::GlissandoWavy);
    assert!(drawn(&session).iter().all(|line| line.0 == wavy));

    // One held by itself turns, and keeps its id.
    let line = session.score().parts[0].spanners[0].id;
    toggle(&mut session, &held([line]), LineKind::Glissando);
    let kinds = |session: &Session| {
        let spanners = &session.score().parts[0].spanners;
        spanners
            .iter()
            .find(|held| held.id == line)
            .map(|held| held.kind)
    };
    assert_eq!(kinds(&session), Some(straight));
    toggle(&mut session, &held([line]), LineKind::Glissando);
    assert_eq!(kinds(&session), None);
    for _ in 0..5 {
        session.undo().expect("a step to undo");
    }
    assert_eq!(session.score(), &before);

    // No chord comes next: a rest, or the end.
    for note in [second[0], fourth[0]] {
        assert_eq!(
            session.line_toggle(&held([note]), LineKind::Glissando),
            None
        );
    }
}

#[test]
fn trill_line_and_glissando_are_erased() {
    let font = font_or_skip!();
    let mut score = scored(vec![quarters([Step::C, Step::D, Step::E, Step::F])]);
    let chords = [0, 1].map(|event| chord_of(&score, 0, 0, 0, event).id);
    let notes = [2, 3].map(|event| note(&score, 0, 0, 0, event));
    let line = GlissandoLine::Wavy;
    score.parts[0].spanners = vec![
        Spanner::new(SpannerKind::TrillLine, chords[0], chords[1]),
        Spanner::new(SpannerKind::Glissando { line }, notes[0], notes[1]),
    ];
    score.assign_ids();
    let ids: Vec<Id> = score.parts[0].spanners.iter().map(|line| line.id).collect();
    let was = octaves(&score, 0);
    let mut session = opened(score, font);
    assert_eq!(session.held(&ids).lines, ids);
    // Lines held by themselves turn only into others of their family.
    for kind in [LineKind::OctaveUp, LineKind::Pedal, LineKind::PedalLine] {
        assert_eq!(session.line_toggle(&held(ids.clone()), kind), None);
    }
    assert_eq!(session.line_marks(&held([ids[0]])), [LineKind::Trill]);

    let picks = [
        (Source::new(ids[0]), MarkRole::TrillLine),
        (Source::new(ids[1]), MarkRole::Glissando),
    ];
    let erasure = session.erasure(&picks).expect("lines are marks");
    assert_eq!(
        erasure.commands,
        ids.iter()
            .map(|&id| Command::RemoveSpanner { id })
            .collect::<Vec<_>>()
    );
    session.apply(erasure.commands).expect("the batch applies");
    assert!(session.score().parts[0].spanners.is_empty());
    assert_eq!(octaves(session.score(), 0), was);
}

#[test]
fn octave_line_comes_back_from_musicxml() {
    for (kind, by) in OCTAVES {
        let font = font_or_skip!();
        let score = busy();
        // Both voices of the first part's first bar, and on into the second.
        let picked = held([
            note(&score, 0, 0, 0, 1),
            note(&score, 0, 0, 1, 1),
            note(&score, 0, 1, 0, 1),
            note(&score, 1, 0, 0, 2),
        ]);
        let mut session = opened(score, font);
        toggle(&mut session, &picked, kind);
        assert_eq!(lines(&session, 0).len(), 1, "{by}");

        let xml = otofu_musicxml::write_score(session.score(), &Default::default());
        let back = otofu_musicxml::parse_score(&xml).expect("what was written reads");
        for part in 0..2 {
            assert_eq!(octaves(&back, part), octaves(session.score(), part));
        }
        let again = opened(back, font_or_skip!());
        assert_eq!(lines(&again, 0).len(), 1);
        assert_eq!(lines(&again, 1).len(), 1);
        assert_eq!(drawn(&again), drawn(&session), "{kind:?}");
    }
}

#[test]
fn octave_line_from_one_voice_to_another_comes_back_from_musicxml() {
    let font = font_or_skip!();
    let halves = [Step::E, Step::F].map(|step| chord(NoteValue::Half, &[(step, 0, 5)]));
    let mut score = scored(vec![halves.map(Event::Chord).into()]);
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: [Step::C, Step::D, Step::E, Step::F]
            .map(|step| quarter(step, 4))
            .into(),
    });
    score.assign_ids();
    // The first half note of one voice and the second quarter of the other,
    // where the first voice has no chord: the line starts in the other too.
    let picked = held([note(&score, 0, 0, 0, 0), note(&score, 0, 0, 1, 1)]);
    let ends = [0, 1].map(|event| chord_of(&score, 0, 0, 1, event).id);
    let mut session = opened(score, font);
    toggle(&mut session, &picked, LineKind::OctaveUp);
    assert_eq!(lines(&session, 0), [(1, ends[0], ends[1])]);

    let xml = otofu_musicxml::write_score(session.score(), &Default::default());
    let back = otofu_musicxml::parse_score(&xml).expect("what was written reads");
    assert_eq!(drawn(&opened(back, font_or_skip!())), drawn(&session));
}

/// Bar 1 has C to F from the fifth octave, bar 2 G to the C above.
fn run() -> Score {
    scored(vec![
        quarters([Step::C, Step::D, Step::E, Step::F]),
        vec![
            quarter(Step::G, 5),
            quarter(Step::A, 5),
            quarter(Step::B, 5),
            quarter(Step::C, 6),
        ],
    ])
}

/// How far below the top line of its staff each notehead is drawn.
fn heads(session: &Session) -> HashMap<Id, f32> {
    let mut heads = HashMap::new();
    for page in &session.layout().pages {
        for system in &page.systems {
            for staff in &system.staves {
                let measured = staff.measures.iter().flat_map(|measure| &measure.marks);
                for mark in staff.marks.iter().chain(measured) {
                    if let (Some(source), MarkKind::Glyph(glyph)) = (mark.source, &mark.kind)
                        && glyph.role == MarkRole::Notehead
                    {
                        heads.insert(source.id, glyph.position.y - staff.top);
                    }
                }
            }
        }
    }
    heads
}

/// The notes still in the score are drawn at the height `before` has for them.
fn assert_unmoved(session: &Session, before: &HashMap<Id, f32>) {
    for (id, height) in heads(session) {
        if let Some(was) = before.get(&id) {
            assert!(
                (was - height).abs() < 0.01,
                "{id:?} went from {was} to {height}"
            );
        }
    }
}

/// A click `across` from the head of `note`, `height` below the top line.
fn beside(session: &Session, note: Id, across: f32, height: f32) -> Point {
    session
        .layout()
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| &system.staves)
        .find_map(|staff| {
            let measured = staff.measures.iter().flat_map(|measure| &measure.marks);
            staff.marks.iter().chain(measured).find_map(|mark| {
                if mark.source?.id != note {
                    return None;
                }
                let MarkKind::Glyph(glyph) = &mark.kind else {
                    return None;
                };
                (glyph.role == MarkRole::Notehead)
                    .then(|| Point::new(glyph.position.x + across, staff.top + height))
            })
        })
        .expect("the head is drawn")
}

/// Applies a click that enters `value`, and answers the notes it entered.
fn click(session: &mut Session, point: Point, value: NoteValue, mode: EntryMode) -> Vec<Id> {
    let entry = session
        .placing(0, point, value, None, mode, false)
        .expect("something to enter");
    session.apply(entry.commands).expect("the batch applies");
    entry.entered
}

fn delete(session: &mut Session, notes: &[Id]) {
    let commands = session.deletion(notes).expect("something to delete");
    session.apply(commands).expect("the batch applies");
}

fn rest_toggle(session: &mut Session, notes: &[Id]) -> Vec<Id> {
    let commands = session.rest_toggle(notes).expect("something to toggle");
    session.apply(commands).expect("the batch applies").added
}

/// The chord a note is in.
fn chord_holding(session: &Session, note: Id) -> Id {
    session
        .score()
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .find_map(|event| match event {
            Event::Chord(chord) => chord
                .notes
                .iter()
                .any(|held| held.id == note)
                .then_some(chord.id),
            Event::Rest(_) => None,
        })
        .expect("the note is in a chord")
}

/// The ids of the notes of `places`, each a bar and an event of the first voice.
fn notes_at<const N: usize>(score: &Score, places: [(usize, usize); N]) -> [Id; N] {
    places.map(|(bar, event)| note(score, 0, bar, 0, event))
}

/// An 8va over each pair of notes, on a score opened fresh.
fn under(score: Score, spans: &[(Id, Id)], font: SmuflFont) -> Session {
    let mut session = opened(score, font);
    for &(from, to) in spans {
        toggle(&mut session, &held([from, to]), LineKind::OctaveUp);
    }
    session
}

/// The lines of the first part as the notes their end chords hold.
fn spans(session: &Session) -> Vec<(Id, Id)> {
    let first_note = |chord: Id| {
        session.score().parts[0]
            .staves
            .iter()
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .find_map(|event| match event {
                Event::Chord(held) if held.id == chord => Some(held.notes[0].id),
                _ => None,
            })
            .expect("a line ends on a chord")
    };
    lines(session, 0)
        .into_iter()
        .map(|(_, from, to)| (first_note(from), first_note(to)))
        .collect()
}

/// A slur between the chords of each pair of notes, on a score opened fresh.
fn slurred(mut score: Score, ends: &[(Id, Id)], font: SmuflFont) -> Session {
    let chord = |score: &Score, note: Id| {
        score.parts[0]
            .staves
            .iter()
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .find(|event| event.ids().contains(&note))
            .expect("the note is in a chord")
            .id()
    };
    let slurs: Vec<Spanner> = ends
        .iter()
        .map(|&(from, to)| Spanner::new(SpannerKind::Slur, chord(&score, from), chord(&score, to)))
        .collect();
    score.parts[0].spanners = slurs;
    score.assign_ids();
    opened(score, font)
}

/// The slurs of the first part as the first note of each end chord.
fn slurred_over(session: &Session) -> Vec<(Id, Id)> {
    let first_note = |chord: Id| {
        session.score().parts[0]
            .staves
            .iter()
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .find_map(|event| match event {
                Event::Chord(held) if held.id == chord => Some(held.notes[0].id),
                _ => None,
            })
            .expect("a slur ends on a chord")
    };
    session.score().parts[0]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Slur)
        .map(|spanner| (first_note(spanner.from), first_note(spanner.to)))
        .collect()
}

/// The slur of `had` over the run of eight quarters, the notes deleted, and what
/// is left of it, undone again.
fn delete_under_a_slur(had: (usize, usize), deleted: &[usize], left: Option<(usize, usize)>) {
    let score = run();
    let notes = notes_at(
        &score,
        [0, 1, 2, 3, 4, 5, 6, 7].map(|at: usize| (at / 4, at % 4)),
    );
    let pair = |(from, to): (usize, usize)| (notes[from], notes[to]);
    let Some(assets) = otofu_font::assets_dir() else {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    };
    let font = SmuflFont::load_bravura(&assets).expect("unreadable assets");
    let mut session = slurred(score, &[pair(had)], font);
    let id = session.score().parts[0].spanners[0].id;
    let saved_as = saved(&session);
    let deleted: Vec<Id> = deleted.iter().map(|&at| notes[at]).collect();
    delete(&mut session, &deleted);
    assert_eq!(
        slurred_over(&session),
        Vec::from_iter(left.map(pair)),
        "{deleted:?} of {had:?}"
    );
    // It is the slur there was, with its side and name.
    if left.is_some() {
        assert_eq!(session.score().parts[0].spanners[0].id, id);
    }
    session.undo().expect("undoable");
    assert_eq!(saved(&session), saved_as, "{deleted:?} of {had:?}");
}

#[test]
fn slur_end_moves_to_the_note_left_inside_it() {
    delete_under_a_slur((0, 2), &[2], Some((0, 1)));
    delete_under_a_slur((0, 2), &[0], Some((1, 2)));
    delete_under_a_slur((0, 3), &[0, 3], Some((1, 2)));
}

#[test]
fn slur_left_with_one_note_or_none_goes() {
    delete_under_a_slur((0, 2), &[0, 2], None);
    delete_under_a_slur((0, 1), &[1], None);
    delete_under_a_slur((0, 1), &[0, 1], None);
}

#[test]
fn slur_end_moves_past_a_bar_of_deleted_notes() {
    delete_under_a_slur((2, 5), &[4, 5, 6, 7], Some((2, 3)));
    delete_under_a_slur((2, 5), &[2, 3], Some((4, 5)));
}

#[test]
fn slur_keeps_to_its_own_voice() {
    let font = font_or_skip!();
    let mut score = run();
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: [Step::C, Step::D, Step::E, Step::F]
            .map(|step| quarter(step, 4))
            .into(),
    });
    score.assign_ids();
    let [c, d, e] = notes_at(&score, [(0, 0), (0, 1), (0, 2)]);
    let mut session = slurred(score, &[(c, e)], font);
    delete(&mut session, &[e]);
    assert_eq!(slurred_over(&session), [(c, d)]);
    delete(&mut session, &[d]);
    assert!(
        slurred_over(&session).is_empty(),
        "the other voice gives it no end"
    );
}

#[test]
fn slur_end_made_a_rest_moves_to_the_note_left() {
    let score = run();
    let [c, d, e, f] = notes_at(&score, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    let mut session = slurred(score, &[(c, f)], font_or_skip!());
    let saved_as = saved(&session);
    rest_toggle(&mut session, &[f]);
    assert_eq!(slurred_over(&session), [(c, e)]);
    rest_toggle(&mut session, &[c]);
    assert_eq!(slurred_over(&session), [(d, e)]);
    session.undo().expect("undoable");
    session.undo().expect("undoable");
    assert_eq!(saved(&session), saved_as);
}

#[test]
fn slur_end_written_over_goes_to_the_note_written() {
    let score = run();
    let [d, f] = notes_at(&score, [(0, 1), (0, 3)]);
    let mut session = slurred(score, &[(d, f)], font_or_skip!());
    let saved_as = saved(&session);
    let point = beside(&session, d, 0.3, 1.0);
    let entered = click(&mut session, point, NoteValue::Half, EntryMode::Overwrite);
    assert_eq!(slurred_over(&session), [(entered[0], f)]);
    session.undo().expect("undoable");
    assert_eq!(saved(&session), saved_as);
}

#[test]
fn slur_written_over_down_to_one_note_goes() {
    let score = run();
    let [c, d] = notes_at(&score, [(0, 0), (0, 1)]);
    let mut session = slurred(score, &[(c, d)], font_or_skip!());
    let point = beside(&session, c, 0.3, 1.0);
    click(&mut session, point, NoteValue::Half, EntryMode::Overwrite);
    assert!(slurred_over(&session).is_empty());
}

#[test]
fn slur_end_in_a_removed_bar_moves_to_the_note_left() {
    let score = four_bars();
    let [c, high] = notes_at(&score, [(0, 0), (1, 3)]);
    let [f] = notes_at(&score, [(0, 3)]);
    let mut session = slurred(score, &[(c, high)], font_or_skip!());
    let saved_as = saved(&session);
    let edit = session.remove_bars(&bar(1));
    apply_bars(&mut session, edit);
    assert_eq!(slurred_over(&session), [(c, f)]);
    session.undo().expect("undoable");
    assert_eq!(saved(&session), saved_as);
}

#[test]
fn slur_end_in_a_pasted_bar_goes_to_the_note_pasted() {
    let score = four_bars();
    let [c, high] = notes_at(&score, [(0, 0), (1, 3)]);
    let mut session = slurred(score, &[(c, high)], font_or_skip!());
    let saved_as = saved(&session);
    paste(&mut session, 2, 2, 1);
    let [(from, to)] = slurred_over(&session)[..] else {
        panic!("the slur stays");
    };
    assert_eq!(from, c);
    let pasted = &session.score().parts[0].staves[0].measures[1].voices[0].events[0];
    assert!(pasted.ids().contains(&to));
    session.undo().expect("undoable");
    assert_eq!(saved(&session), saved_as);
}

#[test]
fn slur_with_one_note_outside_removed_bars_or_none_goes() {
    let score = four_bars();
    let [c, f, g] = notes_at(&score, [(0, 0), (0, 3), (1, 0)]);
    for ends in [(c, f), (f, g)] {
        let mut session = slurred(score.clone(), &[ends], font_or_skip!());
        let edit = session.remove_bars(&bar(0));
        apply_bars(&mut session, edit);
        assert!(slurred_over(&session).is_empty(), "{ends:?}");
    }
}

#[test]
fn slur_taken_off_with_both_notes_standing_stays_off() {
    let score = run();
    let [c, e] = notes_at(&score, [(0, 0), (0, 2)]);
    let mut session = slurred(score, &[(c, e)], font_or_skip!());
    let commands = session.slur_toggle(&[c, e]).expect("a slur to take off");
    session.apply(commands).expect("the batch applies");
    assert!(slurred_over(&session).is_empty());
}

#[test]
fn follow_a_deleted_end() {
    let score = run();
    let [c, d, e, f] = notes_at(&score, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    let [g, a, b, high] = notes_at(&score, [(1, 0), (1, 1), (1, 2), (1, 3)]);
    // The lines there are, the notes deleted, and the lines left.
    type Case = (Vec<(Id, Id)>, Vec<Id>, Vec<(Id, Id)>);
    let cases: [Case; 6] = [
        (vec![(c, e)], vec![e], vec![(c, d)]),
        (vec![(c, e)], vec![c], vec![(d, e)]),
        (vec![(c, e)], vec![c, e], vec![(d, d)]),
        // A whole bar.
        (vec![(e, b)], vec![g, a, b, high], vec![(e, f)]),
        (vec![(e, b)], vec![e, f], vec![(g, b)]),
        // Two side by side, each keeping its own.
        (vec![(c, d), (e, f)], vec![d, e], vec![(c, c), (f, f)]),
    ];
    for (had, deleted, left) in cases {
        let mut session = under(score.clone(), &had, font_or_skip!());
        let before = heads(&session);
        delete(&mut session, &deleted);
        assert_eq!(spans(&session), left, "{deleted:?} of {had:?}");
        assert_unmoved(&session, &before);
    }
}

#[test]
fn follow_a_deleted_end_with_a_tie() {
    let mut score = run();
    let [c, d, e] = notes_at(&score, [(0, 0), (0, 1), (0, 2)]);
    score.parts[0].staves[0].measures[0].voices[0].events[2] = quarter(Step::D, 5);
    score.assign_ids();
    let tied = note(&score, 0, 0, 0, 2);
    assert_ne!(tied, e);
    tie(&mut score, d, tied);
    for (deleted, left) in [(tied, (c, d)), (d, (c, tied))] {
        let mut session = under(score.clone(), &[(c, d)], font_or_skip!());
        assert_eq!(spans(&session), [(c, tied)]);
        let before = heads(&session);
        delete(&mut session, &[deleted]);
        assert_eq!(spans(&session), [left]);
        assert_unmoved(&session, &before);
    }
}

#[test]
fn follow_a_trill_line_in_its_own_voice() {
    let font = font_or_skip!();
    let mut score = run();
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: [Step::C, Step::D, Step::E, Step::F]
            .map(|step| quarter(step, 4))
            .into(),
    });
    score.assign_ids();
    let [c, d, e] = notes_at(&score, [(0, 0), (0, 1), (0, 2)]);
    let ends = [0, 2].map(|event| chord_of(&score, 0, 0, 0, event).id);
    score.parts[0].spanners = vec![Spanner::new(SpannerKind::TrillLine, ends[0], ends[1])];
    score.assign_ids();
    let mut session = opened(score, font);
    let line = session.score().parts[0].spanners[0];

    delete(&mut session, &[e]);
    let left = [c, d].map(|note| chord_holding(&session, note));
    assert_eq!(
        session.score().parts[0].spanners,
        [Spanner {
            from: left[0],
            to: left[1],
            ..line
        }]
    );
    assert_eq!(session.score().parts[0].spanners[0].id, line.id);

    // The other voice's chords at those moments are none of its own.
    delete(&mut session, &[c, d]);
    assert!(session.score().parts[0].spanners.is_empty());
}

#[test]
fn follow_an_overwritten_start() {
    let score = run();
    let [d, f] = notes_at(&score, [(0, 1), (0, 3)]);
    // On the head, and left of it where the click still rounds to its start
    // though no line covers the moment before it.
    for across in [0.3, -0.6] {
        let mut session = under(score.clone(), &[(d, f)], font_or_skip!());
        let before = heads(&session);
        let point = beside(&session, d, across, 1.0);
        let spot = session.spot(0, point).expect("on the staff");
        assert_eq!(spot.before == Beats::new(0, 1), across < 0.0);

        let entered = click(&mut session, point, NoteValue::Half, EntryMode::Overwrite);
        assert_eq!(spans(&session), [(entered[0], f)], "{across}");
        assert!(
            (heads(&session)[&entered[0]] - 1.0).abs() < 0.01,
            "{across}"
        );
        assert_unmoved(&session, &before);
    }
}

#[test]
fn follow_an_end_made_a_rest() {
    let score = run();
    let [d, e, f] = notes_at(&score, [(0, 1), (0, 2), (0, 3)]);
    let mut session = under(score, &[(d, f)], font_or_skip!());
    let before = heads(&session);
    let line = session.score().parts[0].spanners[0].id;

    let added = rest_toggle(&mut session, &[f]);
    assert_eq!(spans(&session), [(d, e)]);
    // The line is the one there was, so nothing new to select.
    assert!(!added.contains(&line));
    assert_eq!(session.score().parts[0].spanners[0].id, line);
    assert_unmoved(&session, &before);

    rest_toggle(&mut session, &[d]);
    assert_eq!(spans(&session), [(e, e)]);
    assert_unmoved(&session, &before);
}

#[test]
fn a_rest_under_a_line_becomes_a_note_on_the_middle_line() {
    let mut score = run();
    score.parts[0].staves[0].measures[0].voices[0].events[1] =
        Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)));
    score.assign_ids();
    let [c, f] = notes_at(&score, [(0, 0), (0, 3)]);
    let rest = score.parts[0].staves[0].measures[0].voices[0].events[1].id();
    let mut session = under(score, &[(c, f)], font_or_skip!());

    let added = rest_toggle(&mut session, &[rest]);
    let note = *added
        .iter()
        .find(|&&id| session.score().note(id).is_some())
        .expect("a note went in");
    assert!((heads(&session)[&note] - 2.0).abs() < 0.01);
    // Drawn as a B4, which the 8va makes a B5.
    assert_eq!(
        session.score().note(note).and_then(|note| note.pitch()),
        Some(Pitch::new(Step::B, 0, 5))
    );
}

#[test]
fn a_rest_made_a_note_as_its_line_goes_is_drawn_on_the_middle_line() {
    let mut score = run();
    score.parts[0].staves[0].measures[0].voices[0].events[1] =
        Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)));
    score.assign_ids();
    let [c, e] = notes_at(&score, [(0, 0), (0, 2)]);
    let rest = score.parts[0].staves[0].measures[0].voices[0].events[1].id();
    let mut session = under(score, &[(c, e)], font_or_skip!());

    // Both notes the line ends on become rests in the same batch.
    let added = rest_toggle(&mut session, &[c, rest, e]);
    let note = *added
        .iter()
        .find(|&&id| session.score().note(id).is_some())
        .expect("a note went in");
    assert!((heads(&session)[&note] - 2.0).abs() < 0.01);
}

#[test]
fn follow_to_nothing_left() {
    let score = run();
    let [c, d, e, f] = notes_at(&score, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    let was = octaves(&score, 0);
    let mut session = under(score.clone(), &[(c, f)], font_or_skip!());
    delete(&mut session, &[c]);
    assert_eq!(spans(&session), [(d, f)]);
    delete(&mut session, &[f]);
    assert_eq!(spans(&session), [(d, e)]);
    delete(&mut session, &[d, e]);
    assert!(session.score().parts[0].spanners.is_empty());
    assert_eq!(octaves(session.score(), 0), was[4..]);

    let mut session = under(score, &[(c, c)], font_or_skip!());
    rest_toggle(&mut session, &[c]);
    assert!(session.score().parts[0].spanners.is_empty());
}

#[test]
fn follow_does_not_take_in_a_note_that_slid_up() {
    let mut score = run();
    score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    let [c, d, e] = notes_at(&score, [(0, 0), (0, 1), (0, 2)]);
    let mut session = under(score, &[(c, d)], font_or_skip!());
    let before = heads(&session);
    let was = session.score().parts[0].staves[0].measures[0].voices[0].events[2].clone();

    delete(&mut session, &[d]);
    // Nothing fills a bar in free time, so E now starts where D did.
    let events = &session.score().parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(events[1], was);
    assert_eq!(spans(&session), [(c, c)]);
    assert!(heads(&session).contains_key(&e));
    assert_unmoved(&session, &before);
}

#[test]
fn follow_a_note_inserted_at_the_start() {
    let free = |mut score: Score| {
        score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
        score
    };
    // A quarter pushes the end over the barline, an eighth splits it there,
    // and in free time nothing is pushed out of the bar.
    let cases = [
        (run(), NoteValue::Quarter),
        (run(), NoteValue::Eighth),
        (free(run()), NoteValue::Quarter),
    ];
    for (score, value) in cases {
        let [d, f] = notes_at(&score, [(0, 1), (0, 3)]);
        for across in [0.3, -0.6] {
            let mut session = under(score.clone(), &[(d, f)], font_or_skip!());
            let before = heads(&session);
            let point = beside(&session, d, across, 1.0);
            let entered = click(&mut session, point, value, EntryMode::Insert);
            let (from, _) = spans(&session)[0];
            assert_eq!(from, entered[0], "{value:?} {across}");
            assert!(
                (heads(&session)[&entered[0]] - 1.0).abs() < 0.01,
                "{value:?} {across}"
            );
            assert_unmoved(&session, &before);
        }
    }
}

#[test]
fn follow_undo_restores_the_line() {
    let score = run();
    let [c, d, e] = notes_at(&score, [(0, 0), (0, 1), (0, 2)]);
    let mut session = opened(score, font_or_skip!());
    let slur = session.slur_toggle(&[c, d]).expect("a slur");
    session.apply(slur).expect("the batch applies");
    toggle(&mut session, &held([c, e]), LineKind::OctaveUp);

    for edit in [delete as fn(&mut Session, &[Id]), |session, notes| {
        rest_toggle(session, notes);
    }] {
        let was = saved(&session);
        edit(&mut session, &[e]);
        let edited = saved(&session);
        session.undo().expect("undoable");
        assert_eq!(saved(&session), was);
        session.redo().expect("redoable");
        assert_eq!(saved(&session), edited);
        session.undo().expect("undoable");
    }
}

/// A piano: the run of [`run`] in the right hand, and `left` under it.
fn piano(left: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        measures: 2,
        ..Blank::default()
    });
    let right = run().parts[0].staves[0].measures.clone();
    for (measure, right) in score.parts[0].staves[0].measures.iter_mut().zip(right) {
        measure.voices[0].events = right.voices[0].events.clone();
    }
    for (measure, events) in score.parts[0].staves[1].measures.iter_mut().zip(left) {
        measure.voices[0].events = events;
    }
    // The notes copied keep no ids of the other score.
    for measure in &mut score.parts[0].staves[0].measures {
        for event in &mut measure.voices[0].events {
            if let Event::Chord(chord) = event {
                chord.id = Id::UNASSIGNED;
                chord.notes[0].id = Id::UNASSIGNED;
            }
        }
    }
    score.assign_ids();
    score
}

fn low(value: NoteValue, step: Step) -> Event {
    Event::Chord(chord(value, &[(step, 0, 3)]))
}

/// Left-hand bars of one rest each.
fn silent() -> Vec<Vec<Event>> {
    let rest = || vec![Event::Rest(Rest::new(Duration::Measure))];
    vec![rest(), rest()]
}

/// The notes of the right hand, by their place in the run.
fn right(score: &Score) -> [Id; 8] {
    [0, 1, 2, 3, 4, 5, 6, 7].map(|at| note(score, 0, at / 4, 0, at % 4))
}

/// A bar and a moment in it, in quarters.
type At = (usize, i64);

/// A pedal to draw from one note of the run to another, and where it then goes
/// down and comes up.
type Drawn = ((usize, usize), At, At);

/// The pedals of a staff as the engraver pairs them: whether each is a line,
/// where it goes down and where it comes up. A mark with nothing to pair with
/// fails the test.
fn pedals(score: &Score, staff: usize) -> Vec<(bool, At, At)> {
    let mut pedals = Vec::new();
    let mut open = None;
    let measures = &score.parts[0].staves[staff].measures;
    for (bar, measure) in measures.iter().enumerate() {
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                for direction in event.directions() {
                    let quarters = (onset + direction.offset) * 4;
                    assert!(quarters.is_integer());
                    let at = (bar, quarters.to_integer());
                    match direction.kind {
                        DirectionKind::PedalDown { line } => {
                            assert!(open.replace((line, at)).is_none(), "two downs at {at:?}");
                        }
                        DirectionKind::PedalUp => {
                            let (line, from) = open.take().expect("an up after its down");
                            pedals.push((line, from, at));
                        }
                        _ => {}
                    }
                }
                onset += event.whole_notes(&TimeSignature::new(4, 4));
            }
        }
    }
    assert!(open.is_none(), "a down with no up");
    pedals.sort_by_key(|&(_, from, to)| (from, to));
    pedals
}

/// The ink of the pedals: what it names, and where it is.
fn pedal_ink(session: &Session) -> Vec<(Source, Point)> {
    session
        .layout()
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| system.marks())
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::Pedal => {
                Some((mark.source?, glyph.position))
            }
            MarkKind::Line(line) if line.role == MarkRole::Pedal => Some((
                mark.source?,
                Point::new(
                    (line.from.x + line.to.x) * 0.5,
                    (line.from.y + line.to.y) * 0.5,
                ),
            )),
            _ => None,
        })
        .collect()
}

fn staff_top(session: &Session, staff: usize) -> f32 {
    session.layout().pages[0].systems[0].staves[staff].top
}

#[test]
fn trill_line_brings_its_sign_and_takes_it_off() {
    let mut score = run();
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: [Step::C, Step::D, Step::E, Step::F]
            .map(|step| quarter(step, 4))
            .into(),
    });
    score.assign_ids();
    let mordent = Ornament {
        accidental_above: Some(Accidental::Flat),
        ..Ornament::new(OrnamentKind::Mordent)
    };
    if let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] {
        chord.ornament = Some(mordent);
    }
    let [c, d, e, f] = notes_at(&score, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    let low = note(&score, 0, 0, 1, 1);
    let mut session = opened(score, font_or_skip!());
    let sign = |session: &Session, voice: usize, event: usize| {
        chord_of(session.score(), 0, 0, voice, event).ornament
    };
    let trills = |session: &Session| {
        let chords: Vec<(Id, Id)> = session.score().parts[0]
            .spanners
            .iter()
            .filter(|line| line.kind == SpannerKind::TrillLine)
            .map(|line| (line.from, line.to))
            .collect();
        chords
    };
    let chords = |session: &Session, voice: usize, from: usize, to: usize| {
        (
            chord_id(session, 0, 0, voice, from),
            chord_id(session, 0, 0, voice, to),
        )
    };

    // One for each voice, the sign taking the place of the one there and
    // keeping what is over it.
    let was = saved(&session);
    let picked = held([c, e, low]);
    assert!(session.line_marks(&picked).is_empty());
    toggle(&mut session, &picked, LineKind::Trill);
    assert_eq!(
        trills(&session),
        [chords(&session, 0, 0, 2), chords(&session, 1, 1, 1)]
    );
    let trill = Ornament {
        kind: OrnamentKind::Trill,
        ..mordent
    };
    assert_eq!(sign(&session, 0, 0), Some(trill));
    assert_eq!(
        sign(&session, 1, 1),
        Some(Ornament::new(OrnamentKind::Trill))
    );
    assert_eq!(session.line_marks(&picked), [LineKind::Trill]);

    toggle(&mut session, &picked, LineKind::Trill);
    assert!(trills(&session).is_empty());
    assert_eq!(sign(&session, 0, 0), None);
    assert_eq!(sign(&session, 1, 1), None);
    session.undo().expect("undoable");
    session.undo().expect("undoable");
    assert_eq!(saved(&session), was);

    // One that overlaps another takes its place, sign and all.
    toggle(&mut session, &held([c, e]), LineKind::Trill);
    toggle(&mut session, &held([d, f]), LineKind::Trill);
    assert_eq!(trills(&session), [chords(&session, 0, 1, 3)]);
    assert_eq!(sign(&session, 0, 0), None);

    // Held by itself it goes with its sign; Delete leaves the sign.
    let line = session.score().parts[0].spanners[0].id;
    let erasure = session
        .erasure(&[(Source::new(line), MarkRole::TrillLine)])
        .expect("a line is a mark");
    session.apply(erasure.commands).expect("the batch applies");
    assert!(trills(&session).is_empty());
    assert_eq!(
        sign(&session, 0, 1),
        Some(Ornament::new(OrnamentKind::Trill))
    );
    session.undo().expect("undoable");
    toggle(&mut session, &held([line]), LineKind::Trill);
    assert!(trills(&session).is_empty());
    assert_eq!(sign(&session, 0, 1), None);
}

#[test]
fn trill_line_over_one_whole_note_is_drawn() {
    let whole = vec![Event::Chord(chord(NoteValue::Whole, &[(Step::C, 0, 5)]))];
    let score = scored(vec![whole]);
    let one = note(&score, 0, 0, 0, 0);
    let mut session = opened(score, font_or_skip!());
    toggle(&mut session, &held([one]), LineKind::Trill);
    let line = session.score().parts[0].spanners[0].id;
    let drawn = session.layout().pages[0].systems[0]
        .marks()
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph)
                if glyph.role == MarkRole::TrillLine && mark.source?.id == line =>
            {
                Some(glyph.position.x)
            }
            _ => None,
        });
    let head = beside(&session, one, 0.0, 0.0).x;
    assert!(drawn.expect("the wavy line is drawn") > head);
}

#[test]
fn pedal_goes_under_the_lowest_staff() {
    let score = piano(silent());
    let [_, d, e, f, ..] = right(&score);
    let mut session = opened(score, font_or_skip!());
    let was = saved(&session);
    toggle(&mut session, &held([d, e]), LineKind::Pedal);
    assert_eq!(pedals(session.score(), 1), [(false, (0, 1), (0, 3))]);
    assert!(pedals(session.score(), 0).is_empty());
    assert_eq!(session.line_marks(&held([d, e])), [LineKind::Pedal]);

    // Under the left hand, from the first note to the end of the last.
    let ink = pedal_ink(&session);
    let [(_, ped), (_, star)] = ink[..] else {
        panic!("Ped. and a star, not {ink:?}");
    };
    assert!(ped.y > staff_top(&session, 1) + 4.0);
    let x = |note| beside(&session, note, 0.0, 0.0).x;
    assert!((ped.x - x(d)).abs() < 1.5, "{} {}", ped.x, x(d));
    assert!(x(e) < star.x && star.x <= x(f), "{}", star.x);

    toggle(&mut session, &held([d, e]), LineKind::Pedal);
    assert!(pedals(session.score(), 1).is_empty());
    session.undo().expect("undoable");
    session.undo().expect("undoable");
    assert_eq!(saved(&session), was);

    // A left hand with nothing in the bar holds no mark.
    let mut score = piano(silent());
    score.parts[0].staves[1].measures[0].voices.clear();
    let [c, ..] = right(&score);
    let mut session = opened(score, font_or_skip!());
    toggle(&mut session, &held([c]), LineKind::Pedal);
    assert_eq!(pedals(session.score(), 0), [(false, (0, 0), (0, 1))]);
}

#[test]
fn pedal_hangs_inside_a_long_note() {
    let whole = || vec![low(NoteValue::Whole, Step::C)];
    let score = piano(vec![whole(), whole()]);
    let [_, d, e, ..] = right(&score);
    let mut session = opened(score, font_or_skip!());
    toggle(&mut session, &held([d, e]), LineKind::Pedal);
    assert_eq!(pedals(session.score(), 1), [(false, (0, 1), (0, 3))]);
    let under = &session.score().parts[0].staves[1].measures[0].voices[0].events;
    assert_eq!(under[0].directions().len(), 2);
    let ink = pedal_ink(&session);
    let x = beside(&session, d, 0.0, 0.0).x;
    assert!((ink[0].1.x - x).abs() < 1.5, "{} {x}", ink[0].1.x);
}

#[test]
fn pedal_ends_on_the_next_note_or_the_barline() {
    let halves = || [Step::C, Step::G].map(|step| low(NoteValue::Half, step));
    let score = piano(vec![halves().into(), halves().into()]);
    let [c, d, e, f, ..] = right(&score);
    let mut session = opened(score, font_or_skip!());
    let kinds = |session: &Session, event: usize| -> Vec<(DirectionKind, Beats)> {
        session.score().parts[0].staves[1].measures[0].voices[0].events[event]
            .directions()
            .iter()
            .map(|direction| (direction.kind.clone(), direction.offset))
            .collect()
    };
    let down = DirectionKind::PedalDown { line: false };
    let zero = Beats::default();

    toggle(&mut session, &held([c, d]), LineKind::Pedal);
    assert_eq!(kinds(&session, 0), [(down.clone(), zero)]);
    assert_eq!(kinds(&session, 1), [(DirectionKind::PedalUp, zero)]);

    // To the barline: on the last event of the bar, at its end.
    toggle(&mut session, &held([e, f]), LineKind::Pedal);
    assert_eq!(
        kinds(&session, 1),
        [
            (DirectionKind::PedalUp, zero),
            (down, zero),
            (DirectionKind::PedalUp, Beats::new(1, 2)),
        ]
    );
    assert_eq!(
        pedals(session.score(), 1),
        [(false, (0, 0), (0, 2)), (false, (0, 2), (0, 4))]
    );
    assert_eq!(session.line_marks(&held([e, f])), [LineKind::Pedal]);
}

#[test]
fn pedal_over_rests() {
    let score = piano(silent());
    let rests: Vec<Id> = score.parts[0].staves[1]
        .measures
        .iter()
        .map(|measure| measure.voices[0].events[0].id())
        .collect();
    let mut session = opened(score, font_or_skip!());
    toggle(&mut session, &held(rests.clone()), LineKind::Pedal);
    assert_eq!(pedals(session.score(), 1), [(false, (0, 0), (1, 4))]);
    assert_eq!(session.line_marks(&held(rests.clone())), [LineKind::Pedal]);
    assert_eq!(pedal_ink(&session).len(), 2, "Ped. and a star");
    toggle(&mut session, &held(rests), LineKind::Pedal);
    assert!(pedals(session.score(), 1).is_empty());

    // A grace note alone takes no pedal.
    let mut score = run();
    if let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] {
        chord.graces = vec![Grace::single(Pitch::new(Step::B, 0, 4), NoteValue::Eighth)];
    }
    score.assign_ids();
    let grace = chord_of(&score, 0, 0, 0, 0).graces[0].notes[0].id;
    let session = opened(score, font_or_skip!());
    for kind in [LineKind::Trill, LineKind::Pedal] {
        assert_eq!(session.line_toggle(&held([grace]), kind), None);
    }
}

#[test]
fn pedal_replaces_one_it_overlaps() {
    let score = piano(silent());
    let [c, d, e, f, g, ..] = right(&score);
    let mut session = opened(score, font_or_skip!());
    toggle(&mut session, &held([c, d]), LineKind::PedalLine);
    toggle(&mut session, &held([f, g]), LineKind::PedalLine);
    toggle(&mut session, &held([d, e]), LineKind::Pedal);
    assert_eq!(
        pedals(session.score(), 1),
        [(false, (0, 1), (0, 3)), (true, (0, 3), (1, 1))]
    );
    toggle(&mut session, &held([c, g]), LineKind::Pedal);
    assert_eq!(pedals(session.score(), 1), [(false, (0, 0), (1, 1))]);

    // Its changes go with it.
    let mut score = piano(silent());
    let mark = |kind, quarter| Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::new(quarter, 4),
        shift: 0,
        align: None,
    };
    *score.parts[0].staves[1].measures[0].voices[0].events[0].directions_mut() = vec![
        mark(DirectionKind::PedalDown { line: true }, 0),
        mark(DirectionKind::PedalChange, 2),
        mark(DirectionKind::PedalUp, 3),
    ];
    let [_, _, e, f, ..] = right(&score);
    let mut session = opened(score, font_or_skip!());
    toggle(&mut session, &held([e, f]), LineKind::Pedal);
    let left = &session.score().parts[0].staves[1].measures[0].voices[0].events[0];
    assert_eq!(left.directions().len(), 2);
    assert_eq!(pedals(session.score(), 1), [(false, (0, 2), (0, 4))]);
}

#[test]
fn pedal_next_to_another_keeps_it() {
    let halves = || [Step::C, Step::G].map(|step| low(NoteValue::Half, step));
    for left in [silent(), vec![halves().into(), halves().into()]] {
        // Two back to back in a bar, two with a gap, and two over a barline,
        // each entered in both orders.
        let pairs: [[Drawn; 2]; 3] = [
            [((0, 1), (0, 0), (0, 2)), ((2, 3), (0, 2), (0, 4))],
            [((0, 0), (0, 0), (0, 1)), ((3, 3), (0, 3), (0, 4))],
            [((2, 3), (0, 2), (0, 4)), ((4, 5), (1, 0), (1, 2))],
        ];
        for [one, other] in pairs {
            for order in [[one, other], [other, one]] {
                let score = piano(left.clone());
                let notes = right(&score);
                let mut session = opened(score, font_or_skip!());
                for ((from, to), ..) in order {
                    toggle(
                        &mut session,
                        &held([notes[from], notes[to]]),
                        LineKind::Pedal,
                    );
                }
                assert_eq!(
                    pedals(session.score(), 1),
                    [(false, one.1, one.2), (false, other.1, other.2)],
                    "{order:?}"
                );
            }
        }
    }
}

#[test]
fn pedal_is_turned_into_a_line() {
    let score = piano(silent());
    let [c, d, ..] = right(&score);
    let mut session = opened(score, font_or_skip!());
    let picked = held([c, d]);
    toggle(&mut session, &picked, LineKind::Pedal);
    toggle(&mut session, &picked, LineKind::PedalLine);
    assert_eq!(pedals(session.score(), 1), [(true, (0, 0), (0, 2))]);
    assert_eq!(session.line_marks(&picked), [LineKind::PedalLine]);
    toggle(&mut session, &picked, LineKind::PedalLine);
    assert!(pedals(session.score(), 1).is_empty());

    // The pedal held by itself turns, and comes off.
    toggle(&mut session, &picked, LineKind::Pedal);
    let ink = |session: &Session| vec![pedal_ink(session)[0].0];
    let alone = ink(&session);
    assert_eq!(session.line_marks(&alone), [LineKind::Pedal]);
    for kind in [LineKind::OctaveUp, LineKind::Trill] {
        assert_eq!(session.line_toggle(&alone, kind), None);
    }
    toggle(&mut session, &alone, LineKind::PedalLine);
    assert_eq!(pedals(session.score(), 1), [(true, (0, 0), (0, 2))]);
    let alone = ink(&session);
    toggle(&mut session, &alone, LineKind::PedalLine);
    assert!(pedals(session.score(), 1).is_empty());
}

#[test]
fn pedal_is_erased_from_any_of_its_ink() {
    for kind in [LineKind::Pedal, LineKind::PedalLine] {
        let score = piano(silent());
        let [c, d, _, f, g, ..] = right(&score);
        let mut session = opened(score, font_or_skip!());
        toggle(&mut session, &held([c, d]), kind);
        toggle(&mut session, &held([f, g]), kind);
        let was = saved(&session);
        let ink = pedal_ink(&session);
        assert!(ink.len() >= 4, "{ink:?}");
        for &(_, point) in &ink {
            let target = session.hit(0, point, 0.3).expect("something is there");
            assert_eq!(target.role, MarkRole::Pedal);
            let erasure = session
                .erasure(&[(target.source, target.role)])
                .expect("a pedal is a mark");
            assert!(erasure.owners.is_empty());
            session.apply(erasure.commands).expect("the batch applies");
            assert_eq!(pedals(session.score(), 1).len(), 1);
            session.undo().expect("undoable");
            assert_eq!(saved(&session), was);
        }
    }

    // Named by its change or its up, as by the down all its ink names.
    let mut score = piano(silent());
    let mark = |kind, quarter| Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::new(quarter, 4),
        shift: 0,
        align: None,
    };
    *score.parts[0].staves[1].measures[0].voices[0].events[0].directions_mut() = vec![
        mark(DirectionKind::PedalDown { line: true }, 0),
        mark(DirectionKind::PedalChange, 2),
        mark(DirectionKind::PedalUp, 3),
    ];
    let under = score.parts[0].staves[1].measures[0].voices[0].events[0].id();
    let mut session = opened(score, font_or_skip!());
    for index in 0..3 {
        let source = Source::attached(under, Attached::Direction, index);
        let erasure = session
            .erasure(&[(source, MarkRole::Pedal)])
            .expect("a pedal is a mark");
        session.apply(erasure.commands).expect("the batch applies");
        assert!(pedal_ink(&session).is_empty());
        session.undo().expect("undoable");
    }
}

#[test]
fn pedal_is_in_order_with_two_voices() {
    let halves = [Step::C, Step::G].map(|step| low(NoteValue::Half, step));
    let mut score = piano(vec![halves.into()]);
    score.parts[0].staves[1].measures[0].voices.push(Voice {
        number: 5,
        events: [Step::E, Step::F, Step::G, Step::A]
            .map(|step| low(NoteValue::Quarter, step))
            .into(),
    });
    score.assign_ids();
    // The second starts where only voice 5 has a note, and the third where
    // voice 1 has one too.
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0], [1, 0, 2]] {
        let notes = right(&score);
        let mut session = opened(score.clone(), font_or_skip!());
        for at in order {
            toggle(&mut session, &held([notes[at]]), LineKind::Pedal);
        }
        assert_eq!(
            pedals(session.score(), 1),
            [0, 1, 2].map(|at| (false, (0, at), (0, at + 1))),
            "{order:?}"
        );
    }
}

#[test]
fn pedal_keeps_its_order_with_two_voices_over_a_barline() {
    let halves = || [Step::C, Step::G].map(|step| low(NoteValue::Half, step));
    let mut score = piano(vec![halves().into(), halves().into()]);
    for measure in &mut score.parts[0].staves[1].measures {
        measure.voices.push(Voice {
            number: 5,
            events: [Step::E, Step::F, Step::G, Step::A]
                .map(|step| low(NoteValue::Quarter, step))
                .into(),
        });
    }
    score.assign_ids();
    // From where only voice 5 has a note, into the next bar, beside one that
    // starts where voice 1 has one too: after it, and before it.
    let cases: [[Drawn; 2]; 2] = [
        [((1, 4), (0, 1), (1, 1)), ((6, 6), (1, 2), (1, 3))],
        [((0, 0), (0, 0), (0, 1)), ((1, 4), (0, 1), (1, 1))],
    ];
    for [one, other] in cases {
        for order in [[one, other], [other, one]] {
            let notes = right(&score);
            let mut session = opened(score.clone(), font_or_skip!());
            for ((from, to), ..) in order {
                toggle(
                    &mut session,
                    &held([notes[from], notes[to]]),
                    LineKind::Pedal,
                );
            }
            assert_eq!(
                pedals(session.score(), 1),
                [(false, one.1, one.2), (false, other.1, other.2)],
                "{order:?}"
            );
        }
    }
}

#[test]
fn pedal_comes_back_from_musicxml() {
    let whole = || vec![low(NoteValue::Whole, Step::C)];
    let halves = [Step::C, Step::G].map(|step| low(NoteValue::Half, step));
    for left in [
        silent(),
        vec![whole(), whole()],
        vec![halves.into(), whole()],
    ] {
        let score = piano(left);
        let [_, d, e, f, g, a, _, high] = right(&score);
        let mut session = opened(score, font_or_skip!());
        // Inside a bar, to a barline and over one.
        toggle(&mut session, &held([d, e]), LineKind::Pedal);
        toggle(&mut session, &held([f, g]), LineKind::PedalLine);
        toggle(&mut session, &held([a, high]), LineKind::Pedal);
        let had = pedals(session.score(), 1);
        assert_eq!(had.len(), 3);

        let xml = otofu_musicxml::write_score(session.score(), &Default::default());
        let back = otofu_musicxml::parse_score(&xml).expect("what was written reads");
        assert_eq!(pedals(&back, 1), had);
        let again = opened(back, font_or_skip!());
        let at = |session: &Session| -> Vec<String> {
            pedal_ink(session)
                .iter()
                .map(|(_, point)| format!("{:.2} {:.2}", point.x, point.y))
                .collect()
        };
        assert_eq!(at(&again), at(&session));
    }
}

/// The font again, for a test that has found it is there: it cannot be copied.
fn bravura() -> SmuflFont {
    let assets = otofu_font::assets_dir().expect("font assets");
    SmuflFont::load_bravura(&assets).expect("unreadable assets")
}

/// How far a press may miss by in these tests.
const SLACK: f32 = 0.1;

/// The leftmost and rightmost points of the ink named `line` on the first page:
/// the ends of a curve, else the middle of the sides of the boxes.
fn tips(session: &Session, line: Source) -> (Point, Point) {
    let metrics = Metrics::new(session.music_font(), &NominalText);
    let points: Vec<Point> = session.layout().pages[0]
        .systems
        .iter()
        .flat_map(|system| system.marks())
        .filter(|mark| mark.source == Some(line))
        .flat_map(|mark| match &mark.kind {
            MarkKind::Path(shape) => match shape.path.commands[..] {
                [
                    PathCommand::MoveTo(from),
                    PathCommand::CubicTo { to, .. },
                    ..,
                ] => [from, to],
                _ => panic!("a curve"),
            },
            _ => {
                let rect = hit::bounds(mark, &metrics);
                let y = (rect.top + rect.bottom) * 0.5;
                [Point::new(rect.left, y), Point::new(rect.right, y)]
            }
        })
        .collect();
    let by_x = |a: &&Point, b: &&Point| a.x.total_cmp(&b.x);
    (
        *points.iter().min_by(by_x).expect("the line is drawn"),
        *points.iter().max_by(by_x).expect("the line is drawn"),
    )
}

/// What names the ink of each line of `role`, in the order drawn.
fn named(session: &Session, role: MarkRole) -> Vec<Source> {
    let mut names = Vec::new();
    for page in &session.layout().pages {
        for mark in page.systems.iter().flat_map(|system| system.marks()) {
            if mark.role() == role
                && let Some(source) = mark.source
                && !names.contains(&source)
            {
                names.push(source);
            }
        }
    }
    names
}

fn only(session: &Session, role: MarkRole) -> Source {
    match named(session, role)[..] {
        [source] => source,
        ref names => panic!("one line, not {names:?}"),
    }
}

/// A point of the pointer at the head of `note`.
fn over(session: &Session, note: Id) -> Point {
    beside(session, note, 0.6, 2.0)
}

fn gripped(session: &Session, at: Point) -> LineGrip {
    session
        .line_grip(0, at, SLACK)
        .unwrap_or_else(|| panic!("no end at {at:?}"))
}

fn stop_at(session: &Session, grip: &LineGrip, to: Point) -> LineStop {
    session.line_stop(grip, 0, to).expect("somewhere to stop")
}

/// Drags the end at `at` to `to`.
fn drag(session: &mut Session, at: Point, to: Point) -> LineMove {
    let grip = gripped(session, at);
    let stop = stop_at(session, &grip, to);
    let moved = session.line_move(&grip, &stop).expect("a move");
    session
        .apply(moved.commands.clone())
        .expect("the batch applies");
    moved
}

/// Drags `end` of the one line of `role` to `to`.
fn drag_end(session: &mut Session, role: MarkRole, end: GripEnd, to: Point) -> LineMove {
    let (left, right) = tips(session, only(session, role));
    let at = match end {
        GripEnd::From => left,
        GripEnd::To => right,
    };
    drag(session, at, to)
}

/// Where a stop is, as a bar and a moment in quarters.
fn at_of(session: &Session, staff: usize, stop: &LineStop) -> At {
    let bar = session.score().parts[0].staves[staff]
        .measures
        .iter()
        .position(|measure| measure.id == stop.measure)
        .expect("a measure of the staff");
    let quarters = stop.onset * 4;
    assert!(quarters.is_integer());
    (bar, quarters.to_integer())
}

/// The hairpins of the first staff, paired by number in the order the engraver
/// collects them: the voice and moment of each end.
fn hairpins(session: &Session) -> Vec<((u8, At), (u8, At))> {
    let mut open: HashMap<u8, (u8, At)> = HashMap::new();
    let mut pairs = Vec::new();
    let measures = &session.score().parts[0].staves[0].measures;
    for (bar, measure) in measures.iter().enumerate() {
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                for direction in event.directions() {
                    let quarters = (onset + direction.offset) * 4;
                    assert!(quarters.is_integer());
                    let end = (voice.number, (bar, quarters.to_integer()));
                    match direction.kind {
                        DirectionKind::HairpinStart { number, .. } => {
                            assert!(open.insert(number, end).is_none(), "two of {number}");
                        }
                        DirectionKind::HairpinStop { number } => {
                            let start = open.remove(&number).expect("a start before the stop");
                            pairs.push((start, end));
                        }
                        _ => {}
                    }
                }
                onset += event.whole_notes(&TimeSignature::new(4, 4));
            }
        }
    }
    assert!(open.is_empty(), "a start with no stop");
    pairs.sort_by_key(|&((_, from), _)| from);
    pairs
}

/// Draws a crescendo from the first note to the second.
fn wedge(session: &mut Session, from: Id, to: Id) {
    let commands = session
        .hairpin_toggle(&held([from, to]), Hairpin::Crescendo)
        .expect("a hairpin");
    session.apply(commands).expect("the batch applies");
}

fn slur(session: &mut Session, from: Id, to: Id) {
    let commands = session.slur_toggle(&[from, to]).expect("a slur");
    session.apply(commands).expect("the batch applies");
}

fn slurs(session: &Session) -> Vec<Spanner> {
    session.score().parts[0]
        .spanners
        .iter()
        .filter(|line| line.kind == SpannerKind::Slur)
        .copied()
        .collect()
}

/// Twenty-four bars of quarters, which the page breaks into systems.
fn long() -> Score {
    scored(vec![quarters([Step::C, Step::D, Step::E, Step::F]); 24])
}

/// The first bar of the second system of the first page.
fn second_system(session: &Session) -> usize {
    let systems = &session.layout().pages[0].systems;
    systems[1].staves[0].measures[0].index
}

#[test]
fn end_is_gripped_only_near_a_true_end() {
    let score = run();
    let [c, d, e, f] = notes_at(&score, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    font_or_skip!();

    let kinds = [
        MarkRole::Hairpin,
        MarkRole::Slur,
        MarkRole::OctaveLine,
        MarkRole::TrillLine,
        MarkRole::Pedal,
    ];
    for role in kinds {
        let mut session = opened(score.clone(), bravura());
        match role {
            MarkRole::Hairpin => wedge(&mut session, c, f),
            MarkRole::Slur => slur(&mut session, c, f),
            MarkRole::OctaveLine => toggle(&mut session, &held([c, f]), LineKind::OctaveUp),
            MarkRole::TrillLine => toggle(&mut session, &held([c, f]), LineKind::Trill),
            _ => toggle(&mut session, &held([c, f]), LineKind::PedalLine),
        }
        let line = only(&session, role);
        let (left, right) = tips(&session, line);
        let end = |point| session.line_grip(0, point, SLACK).map(|grip| grip.end);
        assert_eq!(end(left), Some(GripEnd::From), "{role:?}");
        assert_eq!(end(right), Some(GripEnd::To), "{role:?}");
        assert_eq!(gripped(&session, left).line, line);
        let middle = Point::new((left.x + right.x) * 0.5, (left.y + right.y) * 0.5);
        assert_eq!(end(middle), None, "{role:?}");
        // More than a staff space in from an end, on the ink of a level line.
        if role != MarkRole::Slur {
            assert_eq!(end(Point::new(left.x + 1.5, left.y)), None, "{role:?}");
        }
        // A note under the line is the note.
        assert_eq!(end(over(&session, d)), None, "{role:?}");
    }

    // A hairpin over less than three spaces leaves its middle third alone.
    let mut session = opened(score.clone(), bravura());
    wedge(&mut session, c, d);
    let (left, right) = tips(&session, only(&session, MarkRole::Hairpin));
    let length = right.x - left.x;
    let slack = 0.01;
    let at = |part: f32| {
        let point = Point::new(left.x + length * part, left.y);
        session.line_grip(0, point, slack).map(|grip| grip.end)
    };
    assert_eq!(at(0.5), None);
    assert_eq!(at(0.05), Some(GripEnd::From));

    // The sign and the star are the two ends, whole.
    let mut session = opened(score.clone(), bravura());
    toggle(&mut session, &held([c, e]), LineKind::Pedal);
    let glyphs = pedal_ink(&session);
    let metrics = Metrics::new(session.music_font(), &NominalText);
    let boxes: Vec<_> = session.layout().pages[0]
        .systems
        .iter()
        .flat_map(|system| system.marks())
        .filter(|mark| mark.role() == MarkRole::Pedal)
        .map(|mark| hit::bounds(mark, &metrics))
        .collect();
    assert_eq!((glyphs.len(), boxes.len()), (2, 2));
    for (rect, wanted) in boxes.iter().zip([GripEnd::From, GripEnd::To]) {
        for x in [rect.left + 0.1, rect.right - 0.1] {
            let point = Point::new(x, (rect.top + rect.bottom) * 0.5);
            assert_eq!(gripped(&session, point).end, wanted);
        }
    }
}

#[test]
fn end_is_not_the_cut_of_a_line_at_a_system_break() {
    let score = long();
    font_or_skip!();
    let breaks = second_system(&opened(score.clone(), bravura()));
    let from = note(&score, 0, breaks - 1, 0, 0);
    let to = note(&score, 0, breaks, 0, 3);

    for role in [
        MarkRole::Hairpin,
        MarkRole::Slur,
        MarkRole::OctaveLine,
        MarkRole::TrillLine,
        MarkRole::Pedal,
    ] {
        let mut session = opened(score.clone(), bravura());
        match role {
            MarkRole::Hairpin => wedge(&mut session, from, to),
            MarkRole::Slur => slur(&mut session, from, to),
            MarkRole::OctaveLine => toggle(&mut session, &held([from, to]), LineKind::OctaveUp),
            MarkRole::TrillLine => toggle(&mut session, &held([from, to]), LineKind::Trill),
            _ => toggle(&mut session, &held([from, to]), LineKind::PedalLine),
        }
        // The pieces of the two systems, which a hairpin names apart.
        let metrics = Metrics::new(session.music_font(), &NominalText);
        let pieces: Vec<Vec<(Point, Point)>> = session.layout().pages[0].systems[..2]
            .iter()
            .map(|system| {
                system
                    .marks()
                    .filter(|mark| mark.role() == role)
                    .map(|mark| match &mark.kind {
                        MarkKind::Path(shape) => match shape.path.commands[..] {
                            [
                                PathCommand::MoveTo(from),
                                PathCommand::CubicTo { to, .. },
                                ..,
                            ] => (from, to),
                            _ => panic!("a curve"),
                        },
                        _ => {
                            let rect = hit::bounds(mark, &metrics);
                            let y = (rect.top + rect.bottom) * 0.5;
                            (Point::new(rect.left, y), Point::new(rect.right, y))
                        }
                    })
                    .collect()
            })
            .collect();
        let left = |system: &[(Point, Point)]| {
            let points = system.iter().map(|piece| piece.0);
            points.min_by(|a, b| a.x.total_cmp(&b.x)).expect("a piece")
        };
        let right = |system: &[(Point, Point)]| {
            let points = system.iter().map(|piece| piece.1);
            points.max_by(|a, b| a.x.total_cmp(&b.x)).expect("a piece")
        };
        let end = |point| session.line_grip(0, point, SLACK).map(|grip| grip.end);
        assert_eq!(end(left(&pieces[0])), Some(GripEnd::From), "{role:?}");
        assert_eq!(end(right(&pieces[0])), None, "{role:?}");
        assert_eq!(end(left(&pieces[1])), None, "{role:?}");
        assert_eq!(end(right(&pieces[1])), Some(GripEnd::To), "{role:?}");
        // Both ends name the line as its start does.
        assert_eq!(
            gripped(&session, right(&pieces[1])).line,
            gripped(&session, left(&pieces[0])).line,
            "{role:?}"
        );
    }
}

#[test]
fn end_of_a_pedal_line_cut_by_a_break_is_dragged_on_either_system() {
    let score = long();
    font_or_skip!();
    let breaks = second_system(&opened(score.clone(), bravura()));
    let from = note(&score, 0, breaks - 1, 0, 1);
    let to = note(&score, 0, breaks, 0, 2);
    let mut session = opened(score.clone(), bravura());
    toggle(&mut session, &held([from, to]), LineKind::PedalLine);
    let line = only(&session, MarkRole::Pedal);

    // A click on the continued line picks the pedal.
    let metrics = Metrics::new(session.music_font(), &NominalText);
    let targets = hit::targets(&session.layout().pages[0], &metrics);
    let carried = session.layout().pages[0].systems[1]
        .marks()
        .find(|mark| mark.role() == MarkRole::Pedal)
        .expect("the line goes on");
    let rect = hit::bounds(carried, &metrics);
    let middle = Point::new(
        (rect.left + rect.right) * 0.5,
        (rect.top + rect.bottom) * 0.5,
    );
    assert_eq!(
        hit::at(&targets, middle).map(|target| target.source),
        Some(line)
    );

    // The end of the line's ink in one system: where the pedal goes down on the
    // first, and where it comes up on whichever holds its release.
    let tip = |session: &Session, system: usize, end: GripEnd| {
        let metrics = Metrics::new(session.music_font(), &NominalText);
        let rects = session.layout().pages[0].systems[system]
            .marks()
            .filter(|mark| mark.role() == MarkRole::Pedal)
            .map(|mark| hit::bounds(mark, &metrics));
        let point =
            |x: f32, rect: otofu_drawlist::Rect| Point::new(x, (rect.top + rect.bottom) * 0.5);
        match end {
            GripEnd::From => rects
                .map(|rect| point(rect.left, rect))
                .min_by(|a, b| a.x.total_cmp(&b.x)),
            GripEnd::To => rects
                .map(|rect| point(rect.right, rect))
                .max_by(|a, b| a.x.total_cmp(&b.x)),
        }
        .expect("the line is drawn")
    };

    // The release, held on the second system, goes to another of its notes.
    let onto = over(&session, note(&score, 0, breaks, 0, 1));
    let at = tip(&session, 1, GripEnd::To);
    drag(&mut session, at, onto);
    assert_eq!(
        pedals(session.score(), 0),
        [(true, (breaks - 1, 1), (breaks, 1))]
    );
    // The down, on the first.
    let onto = over(&session, note(&score, 0, breaks - 1, 0, 2));
    let at = tip(&session, 0, GripEnd::From);
    drag(&mut session, at, onto);
    assert_eq!(
        pedals(session.score(), 0),
        [(true, (breaks - 1, 2), (breaks, 1))]
    );
    // The release back onto the first system leaves nothing on the second.
    let onto = over(&session, note(&score, 0, breaks - 1, 0, 3));
    let at = tip(&session, 1, GripEnd::To);
    drag(&mut session, at, onto);
    assert_eq!(
        pedals(session.score(), 0),
        [(true, (breaks - 1, 2), (breaks - 1, 3))]
    );
    assert!(
        session.layout().pages[0].systems[1]
            .marks()
            .all(|mark| mark.role() != MarkRole::Pedal)
    );
}

#[test]
fn end_of_a_hairpin_goes_to_a_note_and_to_the_barline() {
    let score = run();
    let [c, d, e, f] = notes_at(&score, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    let [g, a] = notes_at(&score, [(1, 0), (1, 1)]);
    let mut session = opened(score, font_or_skip!());
    wedge(&mut session, c, d);
    let before = saved(&session);

    let (_, right) = tips(&session, only(&session, MarkRole::Hairpin));
    let grip = gripped(&session, right);
    let stop = stop_at(&session, &grip, over(&session, a));
    assert_eq!(at_of(&session, 0, &stop), (1, 1));
    // The line that shows it stands where a caret would.
    let caret = otofu_session::Caret {
        part: 0,
        staff: 0,
        measure: 1,
        onset: Beats::new(1, 4),
    };
    assert_eq!(Some(stop.drawn), session.caret_line(&caret));
    let to = over(&session, a);
    drag(&mut session, right, to);
    assert_eq!(hairpins(&session), [((1, (0, 0)), (1, (1, 1)))]);
    let (_, right) = tips(&session, only(&session, MarkRole::Hairpin));
    assert!(right.x > over(&session, g).x, "drawn to the new note");
    assert!(session.undo().is_some());
    assert_eq!(saved(&session), before);
    session.redo();

    // The barline, just short of the next bar's first note.
    let barline = session.layout().pages[0].systems[0].staves[0].measures[0].right;
    drag_end(
        &mut session,
        MarkRole::Hairpin,
        GripEnd::To,
        Point::new(barline, right.y),
    );
    assert_eq!(hairpins(&session), [((1, (0, 0)), (1, (0, 4)))]);

    // Its start goes to notes only, and keeps a length.
    let to = over(&session, e);
    drag_end(&mut session, MarkRole::Hairpin, GripEnd::From, to);
    assert_eq!(hairpins(&session), [((1, (0, 2)), (1, (0, 4)))]);
    let (left, _) = tips(&session, only(&session, MarkRole::Hairpin));
    let grip = gripped(&session, left);
    let stop = stop_at(&session, &grip, Point::new(barline + 20.0, left.y));
    assert_eq!(at_of(&session, 0, &stop), (0, 3));
    assert!(over(&session, f).x < barline);

    // One over a single chord has both ends on one event.
    let score = run();
    let [c, e] = notes_at(&score, [(0, 0), (0, 2)]);
    let mut session = opened(score, bravura());
    let commands = session
        .hairpin_toggle(&held([c]), Hairpin::Crescendo)
        .expect("a hairpin");
    session.apply(commands).expect("the batch applies");
    let to = over(&session, e);
    drag_end(&mut session, MarkRole::Hairpin, GripEnd::To, to);
    assert_eq!(hairpins(&session), [((1, (0, 0)), (1, (0, 2)))]);
}

/// Two bars with a half note pair under the quarters, as voice 2.
fn two_voices() -> Score {
    let mut score = run();
    for measure in &mut score.parts[0].staves[0].measures {
        measure.voices.push(Voice {
            number: 2,
            events: [Step::C, Step::D]
                .map(|step| Event::Chord(chord(NoteValue::Half, &[(step, 0, 4)])))
                .into(),
        });
    }
    score.assign_ids();
    score
}

#[test]
fn end_of_a_hairpin_in_voice_two_still_pairs() {
    let score = two_voices();
    let [low, mid] = [0, 1].map(|at| note(&score, 0, 0, 1, at));
    let higher = note(&score, 0, 1, 1, 1);
    let [d, f] = notes_at(&score, [(0, 1), (0, 3)]);
    let [g, a] = notes_at(&score, [(1, 0), (1, 1)]);
    let mut session = opened(score, font_or_skip!());
    wedge(&mut session, low, mid);
    assert_eq!(hairpins(&session), [((2, (0, 0)), (2, (0, 2)))]);

    // To a note of the first voice, in the middle of the second's half note.
    let to = over(&session, f);
    drag_end(&mut session, MarkRole::Hairpin, GripEnd::To, to);
    assert_eq!(hairpins(&session), [((2, (0, 0)), (2, (0, 3)))]);
    // To the next bar, and the start into the middle of a note.
    let to = over(&session, higher);
    drag_end(&mut session, MarkRole::Hairpin, GripEnd::To, to);
    assert_eq!(hairpins(&session), [((2, (0, 0)), (2, (1, 2)))]);
    let to = over(&session, d);
    drag_end(&mut session, MarkRole::Hairpin, GripEnd::From, to);
    assert_eq!(hairpins(&session), [((2, (0, 1)), (2, (1, 2)))]);
    // Into the bar of the stop, between the voices' notes.
    let to = over(&session, a);
    drag_end(&mut session, MarkRole::Hairpin, GripEnd::From, to);
    assert_eq!(hairpins(&session), [((2, (1, 1)), (2, (1, 2)))]);
    let to = over(&session, g);
    drag_end(&mut session, MarkRole::Hairpin, GripEnd::From, to);
    assert_eq!(hairpins(&session), [((2, (1, 0)), (2, (1, 2)))]);
    assert_eq!(named(&session, MarkRole::Hairpin).len(), 1);
}

#[test]
fn end_of_a_hairpin_takes_a_free_number_where_it_meets_another() {
    let score = two_voices();
    let [c, d] = notes_at(&score, [(0, 0), (0, 1)]);
    let [low, mid] = [0, 1].map(|at| note(&score, 0, 1, 1, at));
    let high = note(&score, 0, 1, 1, 1);
    let mut session = opened(score, font_or_skip!());
    wedge(&mut session, c, d);
    wedge(&mut session, low, mid);
    let numbers = |session: &Session| {
        let measures = &session.score().parts[0].staves[0].measures;
        let mut numbers: Vec<u8> = measures
            .iter()
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .flat_map(Event::directions)
            .filter_map(|direction| match direction.kind {
                DirectionKind::HairpinStart { number, .. } => Some(number),
                _ => None,
            })
            .collect();
        numbers.sort_unstable();
        numbers
    };
    assert_eq!(numbers(&session), [1, 1], "bars apart");

    let to = over(&session, high);
    let first = named(&session, MarkRole::Hairpin)[0];
    let (_, right) = tips(&session, first);
    drag(&mut session, right, to);
    assert_eq!(numbers(&session), [1, 2]);
    assert_eq!(
        hairpins(&session),
        [((1, (0, 0)), (1, (1, 2))), ((2, (1, 0)), (2, (1, 2)))]
    );
}

#[test]
fn end_does_not_pass_the_next_line() {
    let score = run();
    let [c, d, e, f] = notes_at(&score, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    let [g, a, high] = notes_at(&score, [(1, 0), (1, 1), (1, 3)]);
    font_or_skip!();
    let far = |session: &Session, end: GripEnd, role: MarkRole, nth: usize| {
        let (left, right) = tips(session, named(session, role)[nth]);
        let (at, x) = match end {
            GripEnd::From => (left, 0.0),
            GripEnd::To => (right, 1000.0),
        };
        let grip = gripped(session, at);
        assert_eq!(grip.end, end);
        let stop = stop_at(session, &grip, Point::new(x, at.y));
        at_of(session, 0, &stop)
    };

    // Hairpins may meet.
    let mut session = opened(score.clone(), bravura());
    wedge(&mut session, c, d);
    wedge(&mut session, g, a);
    assert_eq!(far(&session, GripEnd::To, MarkRole::Hairpin, 0), (1, 0));
    assert_eq!(far(&session, GripEnd::From, MarkRole::Hairpin, 1), (0, 1));

    // Pedals may meet too.
    let mut session = opened(score.clone(), bravura());
    toggle(&mut session, &held([c, d]), LineKind::PedalLine);
    toggle(&mut session, &held([g, a]), LineKind::PedalLine);
    assert_eq!(far(&session, GripEnd::To, MarkRole::Pedal, 0), (1, 0));
    assert_eq!(far(&session, GripEnd::From, MarkRole::Pedal, 1), (0, 2));

    // Lines over chords stop one chord short.
    for (role, kind) in [
        (MarkRole::OctaveLine, LineKind::OctaveUp),
        (MarkRole::TrillLine, LineKind::Trill),
    ] {
        let mut session = opened(score.clone(), bravura());
        toggle(&mut session, &held([c, d]), kind);
        toggle(&mut session, &held([g, a]), kind);
        assert_eq!(far(&session, GripEnd::To, role, 0), (0, 3));
        assert_eq!(far(&session, GripEnd::From, role, 1), (0, 2));
        // Nor past the line's own other end, which it may come down to.
        assert_eq!(far(&session, GripEnd::From, role, 0), (0, 0));
        assert_eq!(far(&session, GripEnd::To, role, 1), (1, 3));
    }

    // Slurs have no such limit.
    let mut session = opened(score, bravura());
    slur(&mut session, c, d);
    slur(&mut session, e, f);
    let (_, right) = tips(&session, named(&session, MarkRole::Slur)[0]);
    let grip = gripped(&session, right);
    let stop = stop_at(&session, &grip, over(&session, high));
    assert_eq!(at_of(&session, 0, &stop), (1, 3));
}

#[test]
fn end_of_an_octave_line_takes_in_notes_where_they_stand() {
    let mut score = run();
    let [c, d, e, f] = notes_at(&score, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    let [g, a, b, high] = notes_at(&score, [(1, 0), (1, 1), (1, 2), (1, 3)]);
    font_or_skip!();
    let mut session = under(score.clone(), &[(c, d)], bravura());
    let heads_before = heads(&session);
    let written = octaves(session.score(), 0);
    let before = saved(&session);
    let id = session.score().parts[0].spanners[0].id;

    let to = over(&session, a);
    drag_end(&mut session, MarkRole::OctaveLine, GripEnd::To, to);
    assert_eq!(spans(&session), [(c, a)]);
    assert_eq!(session.score().parts[0].spanners[0].id, id);
    assert_eq!(
        octaves(session.score(), 0),
        [6, 6, 6, 6, 6, 6, 5, 6],
        "E to A are under it now"
    );
    assert_unmoved(&session, &heads_before);
    assert!(session.undo().is_some());
    assert_eq!(saved(&session), before);
    session.redo();

    // And back off them, to one chord.
    let to = over(&session, c);
    drag_end(&mut session, MarkRole::OctaveLine, GripEnd::To, to);
    assert_eq!(spans(&session), [(c, c)]);
    assert_eq!(written, [6, 6, 5, 5, 5, 5, 5, 6]);
    assert_eq!(octaves(session.score(), 0), [6, 5, 5, 5, 5, 5, 5, 6]);
    assert_unmoved(&session, &heads_before);

    // A dragged end goes on over a tie, as a drawn line does.
    tie(&mut score, b, high);
    if let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[1].voices[0].events[3] {
        chord.notes[0].placement = NotePlacement::Pitched(Pitch::new(Step::B, 0, 5));
    }
    let mut session = under(score, &[(e, f)], bravura());
    let (_, right) = tips(&session, only(&session, MarkRole::OctaveLine));
    let grip = gripped(&session, right);
    let stop = stop_at(&session, &grip, over(&session, b));
    assert_eq!(at_of(&session, 0, &stop), (1, 3));
    let heads_before = heads(&session);
    let to = over(&session, b);
    drag(&mut session, right, to);
    assert_eq!(spans(&session), [(e, high)]);
    assert_unmoved(&session, &heads_before);
    let (left, _) = tips(&session, only(&session, MarkRole::OctaveLine));
    let to = over(&session, g);
    drag(&mut session, left, to);
    assert_eq!(spans(&session), [(g, high)]);
    assert_unmoved(&session, &heads_before);
}

#[test]
fn end_of_a_slur_and_a_pedal() {
    let score = run();
    let [c, d, e, f] = notes_at(&score, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    let [g, a] = notes_at(&score, [(1, 0), (1, 1)]);
    font_or_skip!();

    let mut session = opened(score.clone(), bravura());
    slur(&mut session, c, d);
    let [first] = slurs(&session)[..] else {
        panic!("one slur")
    };
    session
        .apply(vec![Command::SetSpannerPlacement {
            spanner: first.id,
            placement: Some(Placement::Above),
        }])
        .expect("the batch applies");
    let (_, right) = tips(&session, Source::new(first.id));
    let to = over(&session, g);
    drag(&mut session, right, to);
    let [moved] = slurs(&session)[..] else {
        panic!("one slur")
    };
    assert_eq!(
        (moved.id, moved.placement, moved.from, moved.to),
        (
            first.id,
            Some(Placement::Above),
            first.from,
            chord_holding(&session, g)
        )
    );
    // The start cannot reach the end.
    let (left, _) = tips(&session, Source::new(first.id));
    let grip = gripped(&session, left);
    let stop = stop_at(&session, &grip, over(&session, a));
    assert_eq!(at_of(&session, 0, &stop), (0, 3));

    // A sign pedal, by its star and then its sign.
    let mut session = opened(score.clone(), bravura());
    toggle(&mut session, &held([c, d]), LineKind::Pedal);
    let star = pedal_ink(&session)[1].1;
    let to = over(&session, g);
    drag(&mut session, Point::new(star.x + 0.3, star.y - 0.3), to);
    assert_eq!(pedals(session.score(), 0), [(false, (0, 0), (1, 0))]);
    let sign = pedal_ink(&session)[0].1;
    let to = over(&session, e);
    drag(&mut session, Point::new(sign.x + 0.3, sign.y - 0.3), to);
    assert_eq!(pedals(session.score(), 0), [(false, (0, 2), (1, 0))]);

    // A retake left outside the pedal comes off with the move, and a side
    // stated is kept.
    let mut retaken = score;
    let mark = |kind| Direction {
        placement: Some(Placement::Above),
        ..unstated(kind)
    };
    let events = &mut retaken.parts[0].staves[0].measures[0].voices[0].events;
    events[0]
        .directions_mut()
        .push(mark(DirectionKind::PedalDown { line: true }));
    events[1]
        .directions_mut()
        .push(mark(DirectionKind::PedalChange));
    events[3]
        .directions_mut()
        .push(mark(DirectionKind::PedalUp));
    let mut session = opened(retaken, bravura());
    let sides = |session: &Session| -> Vec<(Option<Placement>, DirectionKind)> {
        let measures = &session.score().parts[0].staves[0].measures;
        measures
            .iter()
            .flat_map(|measure| &measure.voices[0].events)
            .flat_map(Event::directions)
            .map(|direction| (direction.placement, direction.kind.clone()))
            .collect()
    };
    let to = over(&session, d);
    drag_end(&mut session, MarkRole::Pedal, GripEnd::To, to);
    let above = Some(Placement::Above);
    assert_eq!(
        sides(&session),
        [
            (above, DirectionKind::PedalDown { line: true }),
            (above, DirectionKind::PedalUp),
        ]
    );
    assert_eq!(pedals(session.score(), 0), [(true, (0, 0), (0, 1))]);
    let to = over(&session, f);
    drag_end(&mut session, MarkRole::Pedal, GripEnd::To, to);
    assert_eq!(pedals(session.score(), 0), [(true, (0, 0), (0, 3))]);
}

#[test]
fn end_of_a_pedal_on_a_piano_stays_on_the_lower_staff() {
    let score = piano(silent());
    let [c, d, e, f, g, ..] = right(&score);
    font_or_skip!();
    let mut session = opened(score, bravura());
    toggle(&mut session, &held([c, d]), LineKind::Pedal);
    assert_eq!(pedals(session.score(), 1), [(false, (0, 0), (0, 2))]);

    // Its up stands at no event of that staff, and let go there it stays.
    let star = pedal_ink(&session)[1].1;
    let at = Point::new(star.x + 0.3, star.y - 0.3);
    let grip = gripped(&session, at);
    let stop = stop_at(&session, &grip, over(&session, e));
    assert_eq!(at_of(&session, 1, &stop), (0, 2));
    assert_eq!(session.line_move(&grip, &stop), None);

    // It goes to the notes of the right hand, where the left has none.
    let to = over(&session, f);
    drag(&mut session, at, to);
    assert_eq!(pedals(session.score(), 1), [(false, (0, 0), (0, 3))]);

    let star = pedal_ink(&session)[1].1;
    let to = over(&session, g);
    drag(&mut session, Point::new(star.x + 0.3, star.y - 0.3), to);
    assert_eq!(pedals(session.score(), 1), [(false, (0, 0), (1, 0))]);
    assert_eq!(pedals(session.score(), 0), []);
}

fn unstated(kind: DirectionKind) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }
}

#[test]
fn end_of_a_pedal_keeps_its_order_with_two_voices() {
    let score = two_voices();
    let low = note(&score, 0, 0, 1, 1);
    let [c, d, f] = notes_at(&score, [(0, 0), (0, 1), (0, 3)]);
    let [g, a] = notes_at(&score, [(1, 0), (1, 1)]);
    let mut session = opened(score, font_or_skip!());
    toggle(&mut session, &held([c]), LineKind::PedalLine);
    toggle(&mut session, &held([g, a]), LineKind::PedalLine);
    let second = named(&session, MarkRole::Pedal)[1];
    // Back over the notes of both voices, to where the first pedal ends.
    for (onto, at) in [(f, (0, 3)), (low, (0, 2)), (d, (0, 1))] {
        let (left, _) = tips(&session, *named(&session, MarkRole::Pedal).last().unwrap());
        let to = over(&session, onto);
        drag(&mut session, left, to);
        let drawn = pedals(session.score(), 0);
        assert_eq!(drawn, [(true, (0, 0), (0, 1)), (true, at, (1, 2))]);
    }
    assert_eq!(named(&session, MarkRole::Pedal).len(), 2);
    assert_ne!(named(&session, MarkRole::Pedal)[1], second);
}

#[test]
fn end_of_a_trill_line_takes_its_sign() {
    let score = run();
    let [c, e] = notes_at(&score, [(0, 0), (0, 2)]);
    let [g, a] = notes_at(&score, [(1, 0), (1, 1)]);
    let mut session = opened(score, font_or_skip!());
    toggle(&mut session, &held([c, g]), LineKind::Trill);
    let to = over(&session, e);
    drag_end(&mut session, MarkRole::TrillLine, GripEnd::From, to);
    let sign = |session: &Session, event| {
        chord_of(session.score(), 0, 0, 0, event)
            .ornament
            .map(|ornament| ornament.kind)
    };
    assert_eq!(
        (sign(&session, 0), sign(&session, 2)),
        (None, Some(OrnamentKind::Trill))
    );
    let to = over(&session, a);
    drag_end(&mut session, MarkRole::TrillLine, GripEnd::To, to);
    let line = session.score().parts[0].spanners[0];
    assert_eq!(
        (line.from, line.to),
        (chord_holding(&session, e), chord_holding(&session, a))
    );
}

/// Every kind of line from `from` to `to`, each on a score of its own.
fn one_of_each(score: &Score, from: Id, to: Id) -> Vec<(MarkRole, Session)> {
    [
        MarkRole::Hairpin,
        MarkRole::Slur,
        MarkRole::OctaveLine,
        MarkRole::TrillLine,
        MarkRole::Pedal,
    ]
    .map(|role| {
        let mut session = opened(score.clone(), bravura());
        match role {
            MarkRole::Hairpin => wedge(&mut session, from, to),
            MarkRole::Slur => slur(&mut session, from, to),
            MarkRole::OctaveLine => toggle(&mut session, &held([from, to]), LineKind::OctaveUp),
            MarkRole::TrillLine => toggle(&mut session, &held([from, to]), LineKind::Trill),
            _ => toggle(&mut session, &held([from, to]), LineKind::PedalLine),
        }
        (role, session)
    })
    .into()
}

#[test]
fn end_dropped_where_it_was_is_no_step() {
    let score = run();
    let [c, e] = notes_at(&score, [(0, 0), (0, 2)]);
    font_or_skip!();
    for (role, session) in one_of_each(&score, c, e) {
        let line = only(&session, role);
        let (left, right) = tips(&session, line);
        for (at, end) in [(left, GripEnd::From), (right, GripEnd::To)] {
            let grip = gripped(&session, at);
            // A pedal comes up where the last note ends, the others stop where
            // it starts.
            let held = match end {
                GripEnd::From => over(&session, c),
                GripEnd::To if role == MarkRole::Pedal => over(&session, note(&score, 0, 0, 0, 3)),
                GripEnd::To => over(&session, e),
            };
            let stop = stop_at(&session, &grip, held);
            assert_eq!(session.line_move(&grip, &stop), None, "{role:?} {end:?}");

            // Nor does a click that slips.
            for (x, y) in [(0.6, 0.0), (-0.6, 0.0), (0.0, 0.6), (0.0, -0.6)] {
                let stop = stop_at(&session, &grip, Point::new(at.x + x, at.y + y));
                assert_eq!(session.line_move(&grip, &stop), None, "{role:?} {end:?}");
            }

            // Nor does a stop that is none of the line's.
            let elsewhere = LineStop {
                onset: Beats::new(1, 64),
                ..stop
            };
            assert_eq!(session.line_move(&grip, &elsewhere), None, "{role:?}");
            let no_measure = LineStop { measure: c, ..stop };
            assert_eq!(session.line_move(&grip, &no_measure), None, "{role:?}");
        }
        // A grip on a line that is gone takes hold of nothing.
        let grip = gripped(&session, left);
        let other = opened(score.clone(), bravura());
        assert_eq!(other.line_stop(&grip, 0, left), None, "{role:?}");
    }
}

#[test]
fn end_moved_names_the_line() {
    let score = run();
    let [c, e] = notes_at(&score, [(0, 0), (0, 2)]);
    let [g, b] = notes_at(&score, [(1, 0), (1, 2)]);
    font_or_skip!();
    for (role, mut session) in one_of_each(&score, c, e) {
        for (end, onto) in [(GripEnd::To, b), (GripEnd::From, g)] {
            let to = over(&session, onto);
            let moved = drag_end(&mut session, role, end, to);
            assert_eq!(moved.line, only(&session, role), "{role:?} {end:?}");
            let (left, _) = tips(&session, moved.line);
            assert_eq!(gripped(&session, left).line, moved.line, "{role:?} {end:?}");
        }
    }

    // Where another mark leaves the list of the start's event with it, the
    // name follows.
    let mut session = opened(score, bravura());
    wedge(&mut session, c, e);
    wedge(&mut session, g, b);
    let second = named(&session, MarkRole::Hairpin)[1];
    let (left, _) = tips(&session, second);
    let to = over(&session, e);
    let moved = drag(&mut session, left, to);
    assert!(named(&session, MarkRole::Hairpin).contains(&moved.line));
    let (left, _) = tips(&session, moved.line);
    assert_eq!(gripped(&session, left).line, moved.line);
}

/// One bar with C to F of the fifth octave in the first voice, and of the
/// fourth in the second.
fn scale_in_two_voices() -> Score {
    let mut score = scored(vec![quarters([Step::C, Step::D, Step::E, Step::F])]);
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: [Step::C, Step::D, Step::E, Step::F]
            .map(|step| quarter(step, 4))
            .into(),
    });
    score.assign_ids();
    score
}

fn in_free_time(mut score: Score) -> Score {
    score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    score
}

/// The notes of the first bar, four in each of two voices.
fn both(score: &Score) -> [[Id; 4]; 2] {
    [0, 1].map(|voice| [0, 1, 2, 3].map(|event| note(score, 0, 0, voice, event)))
}

fn octave_of(session: &Session, id: Id) -> i8 {
    let note = session.score().note(id).expect("the note is there");
    note.pitch().expect("pitched").octave
}

fn assert_ties_join_one_pitch(session: &Session) {
    let score = session.score();
    for tie in &score.parts[0].spanners {
        if tie.kind == SpannerKind::Tie {
            let ends = [tie.from, tie.to].map(|id| score.note(id).expect("a note").placement);
            assert_eq!(ends[0], ends[1], "{tie:?}");
        }
    }
}

/// [`click`] into a voice.
fn click_in(session: &mut Session, voice: u8, point: Point, mode: EntryMode) -> Vec<Id> {
    let entry = session
        .placing(0, point, NoteValue::Quarter, Some(voice), mode, false)
        .expect("something to enter");
    session.apply(entry.commands).expect("the batch applies");
    entry.entered
}

#[test]
fn unmoved_when_a_deletion_slides_the_end_in() {
    for score in [scale_in_two_voices(), in_free_time(scale_in_two_voices())] {
        let [[c, d, _, f], [.., low_f]] = both(&score);
        let mut session = under(score, &[(c, f)], font_or_skip!());
        let before = heads(&session);
        let was = saved(&session);

        delete(&mut session, &[d]);
        assert_unmoved(&session, &before);
        assert_eq!(spans(&session), [(c, f)]);
        // No line is over it any more, so it sounds as written.
        assert_eq!(octave_of(&session, low_f), 4);

        session.undo().expect("undoable");
        assert_eq!(saved(&session), was);
    }
}

#[test]
fn unmoved_when_a_line_comes_back_over_a_slid_note() {
    for score in [scale_in_two_voices(), in_free_time(scale_in_two_voices())] {
        let [[c, d, e, _], [low_c, low_d, _, _]] = both(&score);
        let mut session = under(score, &[(c, d)], font_or_skip!());
        let before = heads(&session);

        delete(&mut session, &[c]);
        assert_unmoved(&session, &before);
        // The second voice has a chord at each of the line's two moments.
        assert_eq!(spans(&session), [(low_c, low_d)]);
        assert_eq!(octave_of(&session, e), 6);
    }
}

#[test]
fn unmoved_when_insert_moves_a_line_over_or_off_the_other_voice() {
    for score in [scale_in_two_voices(), in_free_time(scale_in_two_voices())] {
        let [upper, lower] = both(&score);
        // The voice entered into, the note clicked on, and the line's ends.
        let cases = [
            // Pushes the end on, over the other voice's E.
            (1, upper[1], (0, 1)),
            // Pushes the line along, off its D and onto its F.
            (1, upper[0], (1, 2)),
            // Pushes the other voice's D out from under the line.
            (2, lower[0], (0, 1)),
        ];
        for (voice, at, (from, to)) in cases {
            let mut session = under(score.clone(), &[(upper[from], upper[to])], font_or_skip!());
            let before = heads(&session);
            let was = saved(&session);
            let point = beside(&session, at, 0.3, 1.0);

            click_in(&mut session, voice, point, EntryMode::Insert);
            assert_unmoved(&session, &before);

            session.undo().expect("undoable");
            assert_eq!(saved(&session), was);
        }
    }
}

#[test]
fn unmoved_grace_notes_too() {
    let mut score = scale_in_two_voices();
    let last = chord_of(&score, 0, 0, 1, 3).id;
    let Some(Event::Chord(chord)) = score.parts[0].staves[0].measures[0].voices[1]
        .events
        .iter_mut()
        .find(|event| event.id() == last)
    else {
        panic!("a chord");
    };
    chord.graces = vec![Grace::single(Pitch::new(Step::G, 0, 4), NoteValue::Eighth)];
    score.assign_ids();
    let grace = chord_of(&score, 0, 0, 1, 3).graces[0].notes[0].id;
    let [[c, d, _, f], _] = both(&score);
    let mut session = under(score, &[(c, f)], font_or_skip!());
    assert_eq!(octave_of(&session, grace), 5);
    delete(&mut session, &[d]);
    assert_eq!(octave_of(&session, grace), 4);
}

/// [`scale_in_two_voices`] with the second voice's D tied to another on the third beat.
fn tied_below() -> Score {
    let mut score = scale_in_two_voices();
    score.parts[0].staves[0].measures[0].voices[1].events[2] = quarter(Step::D, 4);
    score.assign_ids();
    let [_, [_, from, to, _]] = both(&score);
    tie(&mut score, from, to);
    score
}

#[test]
fn unmoved_tie_keeps_one_pitch_as_the_line_goes_on_over_it() {
    let score = tied_below();
    let [[c, d, e, f], _] = both(&score);
    let mut session = under(score, &[(c, e)], font_or_skip!());
    let before = heads(&session);
    let was = saved(&session);

    // E slides to the second beat, which would leave the tie half under.
    delete(&mut session, &[d]);
    assert_unmoved(&session, &before);
    assert_ties_join_one_pitch(&session);
    assert_eq!(spans(&session), [(c, f)]);
    assert!(
        session.score().parts[0]
            .spanners
            .iter()
            .any(|spanner| spanner.kind == SpannerKind::Tie)
    );

    session.undo().expect("undoable");
    assert_eq!(saved(&session), was);
}

#[test]
fn unmoved_pieces_of_a_note_split_over_the_barline() {
    let mut score = scale_in_two_voices();
    let voice = &mut score.parts[0].staves[0].measures[0].voices[1];
    voice.events.truncate(2);
    voice
        .events
        .push(Event::Chord(chord(NoteValue::Half, &[(Step::E, 0, 4)])));
    score.assign_ids();
    let [c, f] = [0, 3].map(|event| note(&score, 0, 0, 0, event));
    let low = [0, 2].map(|event| note(&score, 0, 0, 1, event));
    // Over the last beat, which the half note is pushed into and past, and
    // over the third, where it starts.
    for over in [f, note(&score, 0, 0, 0, 2)] {
        let mut session = under(score.clone(), &[(over, f)], font_or_skip!());
        let before = heads(&session);
        let point = beside(&session, c, 0.3, 1.0);

        click_in(&mut session, 2, point, EntryMode::Insert);
        assert_unmoved(&session, &before);
        assert_ties_join_one_pitch(&session);
        let measures = &session.score().parts[0].staves[0].measures;
        assert_eq!(measures.len(), 2);
        let Event::Chord(rest_of_it) = &measures[1].voices[1].events[0] else {
            panic!("the other piece");
        };
        // Drawn where the first piece is.
        let heads = heads(&session);
        assert_eq!(heads[&rest_of_it.notes[0].id], heads[&low[1]]);
    }
}

/// A trill line with its `tr`, a sharp over it, on C to E.
fn trilled(score: Score, font: SmuflFont) -> Session {
    let [c, e] = [0, 2].map(|event| note(&score, 0, 0, 0, event));
    let mut session = opened(score, font);
    toggle(&mut session, &held([c, e]), LineKind::Trill);
    let start = chord_holding(&session, c);
    let sign = session
        .ornament_sign(
            &[Source::attached(start, Attached::Ornament, 0)],
            Accidental::Sharp,
        )
        .expect("a sign");
    session.apply(sign).expect("the batch applies");
    session
}

/// The ornament of the chord the trill line starts on.
fn trill_sign(session: &Session) -> Option<Ornament> {
    let score = session.score();
    let line = score.parts[0]
        .spanners
        .iter()
        .find(|line| line.kind == SpannerKind::TrillLine)
        .expect("a trill line");
    score.parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .find_map(|event| match event {
            Event::Chord(chord) if chord.id == line.from => Some(chord.ornament),
            _ => None,
        })
        .expect("it starts on a chord")
}

#[test]
fn follow_takes_the_sign_of_a_trill_to_its_new_start() {
    type Edit = fn(&mut Session, Id);
    let overwrite: Edit = |session, c| {
        let point = beside(session, c, 0.3, 2.0);
        click(session, point, NoteValue::Quarter, EntryMode::Overwrite);
    };
    let remove: Edit = |session, c| delete(session, &[c]);
    let rest: Edit = |session, c| {
        rest_toggle(session, &[c]);
    };
    for edit in [overwrite, remove, rest] {
        let score = run();
        let c = note(&score, 0, 0, 0, 0);
        let mut session = trilled(score, font_or_skip!());
        let sign = trill_sign(&session);
        assert_eq!(
            sign.and_then(|sign| sign.accidental_above),
            Some(Accidental::Sharp)
        );
        let was = saved(&session);

        edit(&mut session, c);
        assert_eq!(trill_sign(&session), sign);

        session.undo().expect("undoable");
        assert_eq!(saved(&session), was);
    }
}

#[test]
fn follow_leaves_the_ornament_of_the_new_start() {
    let mut score = run();
    let mordent = Ornament {
        kind: OrnamentKind::Mordent,
        placement: None,
        accidental_above: None,
        accidental_below: None,
    };
    let Event::Chord(second) = &mut score.parts[0].staves[0].measures[0].voices[0].events[1] else {
        panic!("a chord");
    };
    second.ornament = Some(mordent);
    let c = note(&score, 0, 0, 0, 0);
    let mut session = trilled(score, font_or_skip!());
    delete(&mut session, &[c]);
    assert_eq!(trill_sign(&session), Some(mordent));
}

/// Bars 1 and 2 have C to F and G to the C above, bars 3 and 4 a C below.
fn four_bars() -> Score {
    let low = || vec![Event::Chord(chord(NoteValue::Whole, &[(Step::C, 0, 5)]))];
    let mut bars: Vec<Vec<Event>> = run().parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| measure.voices[0].events.clone())
        .collect();
    bars.extend([low(), low()]);
    let mut score = scored(bars);
    for measure in &mut score.parts[0].staves[0].measures {
        for event in &mut measure.voices[0].events {
            if let Event::Chord(chord) = event {
                chord.id = Id::UNASSIGNED;
                chord.notes[0].id = Id::UNASSIGNED;
            }
        }
    }
    score.assign_ids();
    score
}

fn bar(measure: usize) -> BarRange {
    BarRange::one(BarAt {
        part: 0,
        staff: 0,
        measure,
    })
}

fn apply_bars(session: &mut Session, edit: Result<BarEdit, BarRefusal>) {
    let commands = edit.expect("an edit of bars").commands;
    session.apply(commands).expect("the batch applies");
}

/// Copies the bars from `from` to `to` over those at `over`.
fn paste(session: &mut Session, from: usize, to: usize, over: usize) {
    let mut range = bar(from);
    range.to.measure = to;
    let text = session.copy_bars(&range).expect("a copy");
    let edit = session.paste_bars(&bar(over), &text);
    apply_bars(session, edit);
}

/// How high the notes of a bar are drawn.
fn heights(session: &Session, measure: usize) -> Vec<f32> {
    let heads = heads(session);
    session.score().parts[0].staves[0].measures[measure]
        .voices
        .iter()
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(heads[&chord.notes[0].id]),
            Event::Rest(_) => None,
        })
        .collect()
}

#[test]
fn unmoved_line_keeps_the_notes_left_of_pasted_or_removed_bars() {
    let paste_over_end: fn(&mut Session) = |session| paste(session, 2, 2, 1);
    let remove_end: fn(&mut Session) = |session| {
        let edit = session.remove_bars(&bar(1));
        apply_bars(session, edit);
    };
    let paste_over_start: fn(&mut Session) = |session| paste(session, 2, 2, 0);
    for (edit, left) in [(paste_over_end, 0), (remove_end, 0), (paste_over_start, 1)] {
        let score = four_bars();
        let [c, high] = notes_at(&score, [(0, 0), (1, 3)]);
        let mut session = under(score, &[(c, high)], font_or_skip!());
        let was = heights(&session, left);
        let saved_as = saved(&session);

        edit(&mut session);
        assert_eq!(lines(&session, 0).len(), 1);
        let now = if left == 0 { 0 } else { 1 };
        assert_eq!(heights(&session, now), was);

        session.undo().expect("undoable");
        assert_eq!(saved(&session), saved_as);
    }
}

#[test]
fn unmoved_line_goes_with_the_last_of_its_bars() {
    let score = four_bars();
    let [c, f] = notes_at(&score, [(0, 0), (0, 3)]);
    for remove in [true, false] {
        let mut session = under(score.clone(), &[(c, f)], font_or_skip!());
        let other = heights(&session, 1);
        if remove {
            let edit = session.remove_bars(&bar(0));
            apply_bars(&mut session, edit);
        } else {
            paste(&mut session, 2, 2, 0);
        }
        assert!(lines(&session, 0).is_empty());
        assert_eq!(heights(&session, usize::from(!remove)), other);
    }
}

#[test]
fn unmoved_pasted_notes_stand_as_they_did_where_copied() {
    // Out from under a line over bars 1 to 3, under it, and into another
    // score with none.
    for (from, over) in [(0, 3), (3, 1)] {
        let score = four_bars();
        let [c, third] = notes_at(&score, [(0, 0), (2, 0)]);
        let mut session = under(score, &[(c, third)], font_or_skip!());
        let was = heights(&session, from);
        paste(&mut session, from, from, over);
        assert_eq!(heights(&session, over), was, "{from} over {over}");
    }

    let score = four_bars();
    let [c, high] = notes_at(&score, [(0, 0), (1, 3)]);
    let session = under(score, &[(c, high)], font_or_skip!());
    let text = session.copy_bars(&bar(0)).expect("a copy");
    let was = heights(&session, 0);
    let mut other = opened(four_bars(), font_or_skip!());
    let edit = other.paste_bars(&bar(2), &text);
    apply_bars(&mut other, edit);
    assert_eq!(heights(&other, 2), was);
}

#[test]
fn unmoved_pasted_line_cuts_back_the_one_it_overlaps() {
    let score = four_bars();
    let [c, third, last] = notes_at(&score, [(0, 0), (2, 0), (3, 0)]);
    // One over bars 1 to 3, and one over bar 4, which is pasted over bar 2.
    let mut session = under(score, &[(c, third), (last, last)], font_or_skip!());
    let was = heights(&session, 0);
    let pasted = heights(&session, 3);
    paste(&mut session, 3, 3, 1);
    // What is left of the long line in bar 1, the one pasted over bar 2, and
    // the one over bar 4.
    assert_eq!(
        stretches(&session),
        [
            (1, (0, 0), (0, 3)),
            (1, (1, 0), (1, 0)),
            (1, (3, 0), (3, 0))
        ]
    );
    assert_eq!(heights(&session, 0), was);
    assert_eq!(heights(&session, 1), pasted);
}

#[test]
fn unmoved_entered_note_split_under_a_line_stands_where_clicked() {
    let mut score = two_voices_over_two_bars();
    score.assign_ids();
    let [from, to] = [0, 3].map(|event| note(&score, 0, 1, 0, event));
    let low = note(&score, 0, 0, 1, 3);
    let mut session = under(score, &[(from, to)], font_or_skip!());
    let before = heads(&session);
    let point = beside(&session, low, 0.0, 2.0);

    let entry = session
        .placing(0, point, NoteValue::Half, Some(2), EntryMode::Insert, false)
        .expect("something to enter");
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(entry.entered.len(), 2, "cut at the barline");
    assert_unmoved(&session, &before);
    assert_ties_join_one_pitch(&session);
    for id in entry.entered {
        assert!((heads(&session)[&id] - 2.0).abs() < 0.01);
    }
}

/// C to F of the fifth octave in the first voice over two bars, and of the
/// fourth in the second.
fn two_voices_over_two_bars() -> Score {
    let mut score = scored(vec![quarters([Step::C, Step::D, Step::E, Step::F]); 2]);
    for measure in &mut score.parts[0].staves[0].measures {
        for event in &mut measure.voices[0].events {
            if let Event::Chord(chord) = event {
                chord.id = Id::UNASSIGNED;
                chord.notes[0].id = Id::UNASSIGNED;
            }
        }
        measure.voices.push(Voice {
            number: 2,
            events: [Step::C, Step::D, Step::E, Step::F]
                .map(|step| quarter(step, 4))
                .into(),
        });
    }
    score
}

#[test]
fn unmoved_by_a_metre_change() {
    let mut score = scale_in_two_voices();
    let voice = &mut score.parts[0].staves[0].measures[0].voices[1];
    voice.events.truncate(2);
    voice
        .events
        .push(Event::Chord(chord(NoteValue::Half, &[(Step::E, 0, 4)])));
    score.assign_ids();
    let third = note(&score, 0, 0, 0, 2);
    // The line ends where the half note starts, which 3/4 cuts.
    let mut session = under(score, &[(third, third)], font_or_skip!());
    let before = heads(&session);
    let edit = session.change_metre(&bar(0), &TimeSignature::new(3, 4));
    apply_bars(&mut session, edit);
    assert_unmoved(&session, &before);
    assert_ties_join_one_pitch(&session);
    let measures = &session.score().parts[0].staves[0].measures;
    let Event::Chord(rest_of_it) = &measures[1].voices[1].events[0] else {
        panic!("the other piece");
    };
    let Event::Chord(first) = &measures[0].voices[1].events[2] else {
        panic!("the first piece");
    };
    let heads = heads(&session);
    assert_eq!(heads[&rest_of_it.notes[0].id], heads[&first.notes[0].id]);
}

/// A bar, and a moment in it.
type Moment = (usize, Beats);

/// Where each chord of the first staff starts.
fn starts(session: &Session) -> HashMap<Id, Moment> {
    let mut starts = HashMap::new();
    let mut time = TimeSignature::new(4, 4);
    let measures = &session.score().parts[0].staves[0].measures;
    for (bar, measure) in measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                if let Event::Chord(chord) = event {
                    starts.insert(chord.id, (bar, onset));
                }
                onset += event.whole_notes(&time);
            }
        }
    }
    starts
}

/// An octave line as its count and where its two ends start, each a bar and a
/// quarter of it.
type Stretch = (i8, (usize, i64), (usize, i64));

/// The octave lines of the first staff, earliest first.
fn stretches(session: &Session) -> Vec<Stretch> {
    let starts = starts(session);
    let at = |chord: Id| {
        let (bar, onset) = starts[&chord];
        (bar, (onset * Beats::from_integer(4)).to_integer())
    };
    let mut stretches: Vec<Stretch> = lines(session, 0)
        .into_iter()
        .map(|(octaves, from, to)| (octaves, at(from), at(to)))
        .collect();
    stretches.sort_by_key(|&(_, from, to)| (from, to));
    stretches
}

/// The id of the octave line of `octaves` octaves.
fn line_of(session: &Session, octaves: i8) -> Id {
    session.score().parts[0]
        .spanners
        .iter()
        .find(|line| line.kind == SpannerKind::OctaveLine { octaves })
        .expect("such a line")
        .id
}

/// Inserts `value` into `voice` before the note `before`.
fn insert(session: &mut Session, voice: u8, before: Id, value: NoteValue) {
    let point = beside(session, before, 0.0, 1.0);
    let entry = session
        .placing(0, point, value, Some(voice), EntryMode::Insert, false)
        .expect("something to enter");
    session.apply(entry.commands).expect("the batch applies");
}

/// `bars` in the first voice, and C to F of the fourth octave in a second one
/// in the first of them.
fn over_low_voice(bars: Vec<Vec<Event>>) -> Score {
    let mut score = scored(bars);
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: [Step::C, Step::D, Step::E, Step::F]
            .map(|step| quarter(step, 4))
            .into(),
    });
    score.assign_ids();
    score
}

/// Draws each line of `drawn` over the two notes named with it.
fn with_lines(score: Score, drawn: &[(LineKind, Id, Id)], font: SmuflFont) -> Session {
    let mut session = opened(score, font);
    for &(kind, from, to) in drawn {
        toggle(&mut session, &held([from, to]), kind);
    }
    session
}

#[test]
fn brought_together_by_insert_the_longer_part_is_left() {
    let score = over_low_voice(
        run().parts[0].staves[0]
            .measures
            .iter()
            .map(|measure| measure.voices[0].events.clone())
            .collect(),
    );
    let [e, last] = notes_at(&score, [(0, 2), (1, 3)]);
    let [first, low] = [0, 1].map(|event| note(&score, 0, 0, 1, event));
    let mut session = with_lines(
        score,
        &[
            (LineKind::OctaveUp, e, last),
            (LineKind::OctaveDown, low, low),
        ],
        font_or_skip!(),
    );
    let long = line_of(&session, 1);
    let short = line_of(&session, -1);
    let before = heads(&session);
    let was = saved_in_any_order(&session);

    // The one-note line goes to the fourth beat, inside the long one.
    insert(&mut session, 2, first, NoteValue::Half);
    assert_eq!(
        stretches(&session),
        [(-1, (0, 3), (0, 3)), (1, (1, 0), (1, 3))]
    );
    assert_eq!(line_of(&session, 1), long);
    assert_eq!(line_of(&session, -1), short);
    assert_unmoved(&session, &before);
    // Under no line now, so it sounds as written.
    assert_eq!(octave_of(&session, e), 5);
    assert_eq!(octave_of(&session, last), 7);

    session.undo().expect("one step");
    assert_eq!(saved_in_any_order(&session), was);
}

#[test]
fn brought_together_the_earlier_line_is_cut_before_the_later() {
    let score = over_low_voice(vec![quarters([Step::C, Step::D, Step::E, Step::F])]);
    let f = note(&score, 0, 0, 0, 3);
    let [first, low, next] = [0, 1, 2].map(|event| note(&score, 0, 0, 1, event));
    // A line of the low voice is pushed over the start of the later one, or
    // onto the whole of it.
    for (to, value, left) in [
        (
            next,
            NoteValue::Quarter,
            vec![(-1, (0, 2), (0, 2)), (1, (0, 3), (0, 3))],
        ),
        (low, NoteValue::Half, vec![(-1, (0, 3), (0, 3))]),
    ] {
        let drawn = [(LineKind::OctaveDown, low, to), (LineKind::OctaveUp, f, f)];
        let mut session = with_lines(score.clone(), &drawn, font_or_skip!());
        let before = heads(&session);
        let was = saved_in_any_order(&session);

        insert(&mut session, 2, first, value);
        assert_eq!(stretches(&session), left);
        assert_unmoved(&session, &before);

        session.undo().expect("one step");
        assert_eq!(saved_in_any_order(&session), was);
    }
}

#[test]
fn brought_together_the_cut_keeps_one_pitch_over_a_tie() {
    // A one-note line of the low voice is pushed to the fourth beat, inside
    // the long one, which is cut back to the second bar. Each case has its
    // count, the ties by the first of their two notes, and the lines left.
    let cases = [
        // At the cut, and the line pushed in goes on over it.
        (
            LineKind::OctaveDown,
            vec![3],
            [(-1, (0, 3), (1, 0)), (1, (1, 1), (1, 3))],
        ),
        // On both sides of it.
        (
            LineKind::OctaveDown,
            vec![2, 3],
            [(-1, (0, 2), (1, 0)), (1, (1, 1), (1, 3))],
        ),
        // As many octaves on both sides, so the tie may cross the cut.
        (
            LineKind::OctaveUp,
            vec![3],
            [(1, (0, 3), (0, 3)), (1, (1, 0), (1, 3))],
        ),
    ];
    for (kind, tied, left) in cases {
        let mut steps = [Step::C, Step::D, Step::F, Step::G].repeat(2);
        for &at in &tied {
            steps[at] = Step::E;
            steps[at + 1] = Step::E;
        }
        let bars = steps
            .chunks(4)
            .map(|bar| bar.iter().map(|&step| quarter(step, 5)).collect());
        let mut score = over_low_voice(bars.collect());
        let flat: [Id; 8] = std::array::from_fn(|at| note(&score, 0, at / 4, 0, at % 4));
        for &at in &tied {
            tie(&mut score, flat[at], flat[at + 1]);
        }
        let [first, low] = [0, 1].map(|event| note(&score, 0, 0, 1, event));
        let mut session = with_lines(
            score,
            &[(LineKind::OctaveUp, flat[2], flat[7]), (kind, low, low)],
            font_or_skip!(),
        );
        let before = heads(&session);
        let was = saved_in_any_order(&session);

        insert(&mut session, 2, first, NoteValue::Half);
        assert_eq!(stretches(&session), left, "{kind:?} {tied:?}");
        assert_unmoved(&session, &before);
        assert_ties_join_one_pitch(&session);
        let ties = session.score().parts[0]
            .spanners
            .iter()
            .filter(|line| line.kind == SpannerKind::Tie)
            .count();
        assert_eq!(ties, tied.len());

        session.undo().expect("one step");
        assert_eq!(saved_in_any_order(&session), was);
    }
}

#[test]
fn brought_together_by_paste_the_old_line_is_cut() {
    let score = scored(vec![quarters([Step::C, Step::D, Step::E, Step::F]); 4]);
    let [first, last, from, to] = notes_at(&score, [(0, 0), (2, 3), (3, 1), (3, 2)]);
    // Over the start of the long line, its end and its middle, where the two
    // parts are as long and the earlier one is left.
    let cases = [
        (0, [(-1, (0, 1), (0, 2)), (1, (0, 3), (2, 3))]),
        (2, [(1, (0, 0), (2, 0)), (-1, (2, 1), (2, 2))]),
        (1, [(1, (0, 0), (1, 0)), (-1, (1, 1), (1, 2))]),
    ];
    for (over, left) in cases {
        let drawn = [
            (LineKind::OctaveUp, first, last),
            (LineKind::OctaveDown, from, to),
        ];
        let mut session = with_lines(score.clone(), &drawn, font_or_skip!());
        let long = line_of(&session, 1);
        let source = heights(&session, 3);
        let before = heads(&session);
        let was = saved_in_any_order(&session);

        paste(&mut session, 3, 3, over);
        // The pasted line, and the one it was copied from.
        let mut expected = left.to_vec();
        expected.push((-1, (3, 1), (3, 2)));
        assert_eq!(stretches(&session), expected, "over bar {over}");
        assert_eq!(line_of(&session, 1), long);
        assert_unmoved(&session, &before);
        assert_eq!(heights(&session, over), source);

        session.undo().expect("one step");
        assert_eq!(saved_in_any_order(&session), was);
    }
}

#[test]
fn brought_together_no_line_a_file_had_overlapping_is_cut() {
    let mut score = scored(vec![quarters([Step::C, Step::D, Step::E, Step::F]); 2]);
    let chords = [0, 1, 2, 3].map(|event| chord_of(&score, 0, 0, 0, event).id);
    for (octaves, from, to) in [(1, 0, 2), (-1, 1, 3)] {
        let kind = SpannerKind::OctaveLine { octaves };
        score.parts[0]
            .spanners
            .push(Spanner::new(kind, chords[from], chords[to]));
    }
    score.assign_ids();
    let other = note(&score, 0, 1, 0, 0);
    let mut session = opened(score, font_or_skip!());
    let was = lines(&session, 0);
    delete(&mut session, &[other]);
    assert_eq!(lines(&session, 0), was);
}

#[test]
fn a_line_taken_off_one_end_of_a_tie_takes_the_tie_off() {
    // As a file may write it: both notes of one pitch, one drawn under a line.
    let mut score = scored(vec![quarters([Step::C, Step::D, Step::D, Step::F])]);
    let [first, from, to] = [0, 1, 2].map(|event| chord_of(&score, 0, 0, 0, event).id);
    let ends = [1, 2].map(|event| note(&score, 0, 0, 0, event));
    let line = SpannerKind::OctaveLine { octaves: 1 };
    score.parts[0]
        .spanners
        .push(Spanner::new(line, first, from));
    assert_ne!(from, to);
    tie(&mut score, ends[0], ends[1]);
    let mut session = opened(score, font_or_skip!());
    let line = session.score().parts[0].spanners[0].id;
    let was = saved_in_any_order(&session);

    let picked = [(Source::new(line), MarkRole::OctaveLine)];
    let erasure = session.erasure(&picked).expect("a line is a mark");
    session.apply(erasure.commands).expect("the batch applies");

    assert!(session.score().parts[0].spanners.is_empty());
    session.undo().expect("one step");
    assert_eq!(saved_in_any_order(&session), was);
}

/// A small linear congruential generator, for edits that are the same on every
/// run.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % bound
    }
}

/// The chords of the first staff, each with its notes.
fn chords_of(session: &Session) -> Vec<Chord> {
    session.score().parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord.clone()),
            Event::Rest(_) => None,
        })
        .collect()
}

/// The score as saved, whatever order undo leaves the curves and lines in.
fn saved_in_any_order(session: &Session) -> String {
    let mut score = session.score().clone();
    for part in &mut score.parts {
        part.spanners.sort_by_key(|spanner| spanner.id);
    }
    serde_json::to_string(&score).expect("a score")
}

/// A bar, and a moment in it.
/// Where each octave line of the first staff starts and ends.
fn covers(session: &Session) -> HashMap<Id, (Moment, Moment)> {
    let starts = starts(session);
    session.score().parts[0]
        .spanners
        .iter()
        .filter(|line| matches!(line.kind, SpannerKind::OctaveLine { .. }))
        .map(|line| (line.id, (starts[&line.from], starts[&line.to])))
        .collect()
}

/// Deletions, rests, entries in both modes, pasted bars and undo on two voices
/// with ties under one or two octave lines: no note that was there and is not
/// entered moves on the page, no tie joins two pitches, no two lines come to
/// overlap, and undo is exact.
#[test]
fn unmoved_under_random_edits() {
    // Edits after which a line no longer reaches a chord it ended on, though
    // the chord is still there.
    let mut cut = 0;
    for seed in 1..=24 {
        let mut random = Lcg(seed);
        let mut score = scored(vec![quarters([Step::C, Step::D, Step::E, Step::F]); 3]);
        for measure in &mut score.parts[0].staves[0].measures {
            measure.voices.push(Voice {
                number: 2,
                events: [Step::C, Step::D, Step::D, Step::F]
                    .map(|step| quarter(step, 4))
                    .into(),
            });
        }
        if seed % 4 == 0 {
            score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
        }
        score.assign_ids();
        for bar in 0..3 {
            let [from, to] = [1, 2].map(|event| note(&score, 0, bar, 1, event));
            tie(&mut score, from, to);
        }
        let mut session = opened(score, font_or_skip!());
        for _ in 0..1 + seed % 2 {
            let chords = chords_of(&session);
            let [from, to] = [0; 2].map(|_| chords[random.below(chords.len())].notes[0].id);
            let kind = OCTAVES[random.below(4)].0;
            if let Some(commands) = session.line_toggle(&held([from, to]), kind) {
                session.apply(commands).expect("the batch applies");
            }
        }

        for step in 0..30 {
            let chords = chords_of(&session);
            if chords.is_empty() {
                break;
            }
            let picked = chords[random.below(chords.len())].notes[0].id;
            let before = heads(&session);
            let was = saved_in_any_order(&session);
            let mut entered = Vec::new();
            let lines_before: Vec<(Id, Id, Id)> = session.score().parts[0]
                .spanners
                .iter()
                .filter(|line| matches!(line.kind, SpannerKind::OctaveLine { .. }))
                .map(|line| (line.id, line.from, line.to))
                .collect();
            let commands = match random.below(6) {
                0 => session.deletion(&[picked]),
                1 => session.rest_toggle(&[picked]),
                5 => {
                    let bars = session.score().measure_count();
                    let [from, over] = [0; 2].map(|_| random.below(bars));
                    session
                        .copy_bars(&bar(from))
                        .and_then(|text| session.paste_bars(&bar(over), &text).ok())
                        .map(|edit| edit.commands)
                }
                choice => {
                    let mode = if choice == 2 {
                        EntryMode::Overwrite
                    } else {
                        EntryMode::Insert
                    };
                    let voice = 1 + random.below(2) as u8;
                    let value =
                        [NoteValue::Eighth, NoteValue::Quarter, NoteValue::Half][random.below(3)];
                    let point = beside(&session, picked, 0.3, random.below(5) as f32);
                    session
                        .placing(0, point, value, Some(voice), mode, false)
                        .map(|entry| {
                            entered = entry.entered;
                            entry.commands
                        })
                }
            };
            let Some(commands) = commands else { continue };
            let mut given = HashSet::new();
            for command in &commands {
                if let Command::SetPlacement { note, .. } = command {
                    assert!(given.insert(*note), "two pitches: seed {seed} step {step}");
                }
            }
            session.apply(commands).expect("the batch applies");

            for (id, height) in heads(&session) {
                if let Some(was) = before.get(&id)
                    && !entered.contains(&id)
                {
                    assert!(
                        (was - height).abs() < 0.01,
                        "seed {seed} step {step}: {id:?} went from {was} to {height}"
                    );
                }
            }
            assert_ties_join_one_pitch(&session);
            let now = covers(&session);
            let mut stretches: Vec<_> = now.values().collect();
            stretches.sort();
            assert!(
                stretches.windows(2).all(|pair| pair[0].1 < pair[1].0),
                "seed {seed} step {step}: {stretches:?}"
            );
            let starts = starts(&session);
            cut += lines_before
                .iter()
                .filter(|(id, from, to)| {
                    now.get(id).is_some_and(|&(first, last)| {
                        [from, to]
                            .into_iter()
                            .any(|end| starts.get(end).is_some_and(|&at| at < first || last < at))
                    })
                })
                .count();

            if random.below(4) == 0 {
                session.undo().expect("undoable");
                let now = saved_in_any_order(&session);
                assert_eq!(now, was, "seed {seed} step {step}");
            }
        }
    }
    assert!(cut > 0, "no line was cut back");
}

// Solid and dashed lines and line brackets.

/// The directions on an event of a staff of the first part.
fn marks_on(session: &Session, staff: usize, bar: usize, event: usize) -> &[Direction] {
    session.score().parts[0].staves[staff].measures[bar].voices[0].events[event].directions()
}

fn kinds_on(session: &Session, staff: usize, bar: usize, event: usize) -> Vec<DirectionKind> {
    let marks = marks_on(session, staff, bar, event);
    marks.iter().map(|mark| mark.kind.clone()).collect()
}

/// One bar of quarters with a line of `kind` over its first three notes, those
/// notes, and the ink of the line's start.
fn lined(font: SmuflFont, kind: LineKind) -> (Session, Vec<Source>, Source) {
    let mut session = opened(scored(vec![quarters([Step::C; 4])]), font);
    let picked = held([0, 1, 2].map(|at| note(session.score(), 0, 0, 0, at)));
    toggle(&mut session, &picked, kind);
    let first = chord_of(session.score(), 0, 0, 0, 0).id;
    (
        session,
        picked,
        Source::attached(first, Attached::Direction, 0),
    )
}

/// Enters words of `kind` at the notes held.
fn say(session: &mut Session, held: &[Source], text: &str, kind: TextKind) {
    let change = MarkChange::Text(StaffText {
        text: text.to_owned(),
        kind,
    });
    let commands = session.mark_set(held, &change).expect("words go on");
    session.apply(commands).expect("the batch applies");
}

fn words(text: &str) -> DirectionKind {
    DirectionKind::Words {
        text: text.to_owned(),
        italic: true,
        bold: false,
        size: None,
    }
}

fn bracket_start(number: u8, end: LineEnd) -> DirectionKind {
    DirectionKind::BracketStart {
        number,
        end,
        dashed: false,
    }
}

fn bracket_stop(number: u8, end: LineEnd) -> DirectionKind {
    DirectionKind::BracketStop { number, end }
}

#[test]
fn a_bracket_goes_over_the_held_notes_and_chosen_again_comes_off() {
    let (mut session, picked, _) = lined(font_or_skip!(), LineKind::Bracket);
    let down = LineEnd::Down;
    assert_eq!(kinds_on(&session, 0, 0, 0), [bracket_start(1, down)]);
    assert_eq!(kinds_on(&session, 0, 0, 2), [bracket_stop(1, down)]);
    assert_eq!(session.line_marks(&picked), [LineKind::Bracket]);

    let drawn = saved(&session);
    toggle(&mut session, &picked, LineKind::Bracket);
    assert!(kinds_on(&session, 0, 0, 0).is_empty());
    assert!(kinds_on(&session, 0, 0, 2).is_empty());
    session.undo().expect("one step");
    assert_eq!(saved(&session), drawn);
}

#[test]
fn dashes_after_rit_take_its_side_and_end_with_the_last_note() {
    let left = [Step::C, Step::D, Step::E, Step::F].map(|step| low(NoteValue::Quarter, step));
    let score = piano(vec![left.to_vec(), left.to_vec()]);
    let mut session = opened(score, font_or_skip!());
    let upper = right(session.score());
    let lower = session.score().parts[0].staves[1].measures[0].voices[0].events[2].id();
    let picked = held([upper[1], upper[2], lower]);
    say(&mut session, &picked, "rit.", TextKind::TempoAlteration);
    toggle(&mut session, &picked, LineKind::DashedLine);

    let starts = marks_on(&session, 0, 0, 1);
    assert_eq!(
        kinds_on(&session, 0, 0, 1),
        [words("rit."), DirectionKind::DashesStart { number: 1 }]
    );
    assert_eq!(starts[1].placement, starts[0].placement);
    assert_eq!(starts[1].placement, Some(Placement::Above));
    let stop = &marks_on(&session, 0, 0, 2)[0];
    assert_eq!(stop.kind, DirectionKind::DashesStop { number: 1 });
    assert_eq!(stop.offset, Beats::new(1, 4));
    assert!(kinds_on(&session, 1, 0, 2).is_empty());
}

#[test]
fn words_entered_at_the_start_of_a_line_go_before_it_and_turn_it_to_their_side() {
    let (mut session, picked, _) = lined(font_or_skip!(), LineKind::Bracket);
    say(&mut session, &picked, "con sord.", TextKind::Expressive);

    let start = marks_on(&session, 0, 0, 0);
    assert_eq!(
        kinds_on(&session, 0, 0, 0),
        [words("con sord."), bracket_start(1, LineEnd::None)]
    );
    assert_eq!(start[1].placement, Some(Placement::Below));
    assert_eq!(kinds_on(&session, 0, 0, 2), [bracket_stop(1, LineEnd::Up)]);
}

#[test]
fn a_bracket_held_alone_turns_into_dashes() {
    let (mut session, _, line) = lined(font_or_skip!(), LineKind::Bracket);
    toggle(&mut session, &[line], LineKind::DashedLine);

    let start = DirectionKind::DashesStart { number: 1 };
    assert_eq!(kinds_on(&session, 0, 0, 0), [start]);
    let stop = &marks_on(&session, 0, 0, 2)[0];
    assert_eq!(stop.kind, DirectionKind::DashesStop { number: 1 });
    assert_eq!(stop.offset, Beats::new(1, 4));
    assert_eq!(session.line_marks(&[line]), [LineKind::DashedLine]);
}

#[test]
fn flip_turns_a_line_with_its_words_and_hooks() {
    let mut session = opened(scored(vec![quarters([Step::C; 4])]), font_or_skip!());
    let picked = held([0, 1, 2].map(|at| note(session.score(), 0, 0, 0, at)));
    say(&mut session, &picked, "rit.", TextKind::TempoAlteration);
    toggle(&mut session, &picked, LineKind::Bracket);
    let first = chord_of(session.score(), 0, 0, 0, 0).id;
    let line = Source::attached(first, Attached::Direction, 1);
    let commands = session.line_flip(&[line]).expect("a line turns");
    session.apply(commands).expect("the batch applies");

    let sides: Vec<_> = [0, 2]
        .into_iter()
        .flat_map(|event| marks_on(&session, 0, 0, event))
        .map(|mark| mark.placement)
        .collect();
    assert_eq!(sides, [Some(Placement::Below); 3]);
    assert_eq!(kinds_on(&session, 0, 0, 2), [bracket_stop(1, LineEnd::Up)]);
}

#[test]
fn delete_takes_both_ends_of_a_line_and_leaves_its_words() {
    let (mut session, picked, _) = lined(font_or_skip!(), LineKind::Bracket);
    say(&mut session, &picked, "con sord.", TextKind::Expressive);
    let first = chord_of(session.score(), 0, 0, 0, 0).id;
    let line = Source::attached(first, Attached::Direction, 1);
    let erasure = session
        .erasure(&[(line, MarkRole::Direction)])
        .expect("a line is a mark");
    assert!(erasure.owners.is_empty());
    session.apply(erasure.commands).expect("the batch applies");

    assert_eq!(kinds_on(&session, 0, 0, 0), [words("con sord.")]);
    assert!(kinds_on(&session, 0, 0, 2).is_empty());
}

#[test]
fn a_new_line_takes_a_number_no_line_around_it_has() {
    let (mut session, _, _) = lined(font_or_skip!(), LineKind::Bracket);
    let inner = held([1, 3].map(|at| note(session.score(), 0, 0, 0, at)));
    toggle(&mut session, &inner, LineKind::Line);

    assert_eq!(
        kinds_on(&session, 0, 0, 1),
        [bracket_start(2, LineEnd::None)]
    );
    assert_eq!(
        kinds_on(&session, 0, 0, 3),
        [bracket_stop(2, LineEnd::None)]
    );
}

#[test]
fn a_line_over_rests_alone_is_drawn() {
    let rest = || Event::Rest(Rest::new(Duration::new(NoteValue::Half)));
    let mut session = opened(scored(vec![vec![rest(), rest()]]), font_or_skip!());
    let events = &session.score().parts[0].staves[0].measures[0].voices[0].events;
    let ids: Vec<Id> = events.iter().map(Event::id).collect();
    toggle(&mut session, &held(ids.clone()), LineKind::Line);

    let line = Some(Source::attached(ids[0], Attached::Direction, 0));
    let pages = &session.layout().pages;
    let mut marks = pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| system.marks());
    assert!(marks.any(|mark| mark.source == line));
}

#[test]
fn a_slur_is_made_dashed_and_plain_again() {
    let mut session = opened(scored(vec![quarters([Step::C; 4])]), font_or_skip!());
    let ids = [0, 2].map(|at| note(session.score(), 0, 0, 0, at));
    let picked = held(ids);
    toggle(&mut session, &picked, LineKind::DashedSlur);
    let slur = session.score().parts[0].spanners[0];
    assert!(slur.dashed);
    assert_eq!(session.line_marks(&picked), [LineKind::DashedSlur]);

    let commands = session.slur_toggle(&ids).expect("it is made plain");
    session.apply(commands).expect("the batch applies");
    let plain = Spanner {
        dashed: false,
        ..slur
    };
    assert_eq!(session.score().parts[0].spanners, [plain]);

    // Held by itself it is dashed again.
    toggle(&mut session, &held([slur.id]), LineKind::DashedSlur);
    assert_eq!(session.score().parts[0].spanners, [slur]);
}
