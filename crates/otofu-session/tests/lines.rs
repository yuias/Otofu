//! Octave lines, trill lines and pedals put over the held notes, turned and
//! taken off, and lines kept over their notes through other edits.

use otofu_document::Document;
use otofu_drawlist::Point;
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::{Attached, MarkKind, MarkRole, Source};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Beats, Blank, Chord, Clef, Command, Direction, DirectionKind, Duration, Event,
    GlissandoLine, Grace, Id, Note, NotePlacement, NoteValue, Ornament, OrnamentKind, Pitch, Rest,
    Score, Spanner, SpannerKind, Step, TimeSignature, Transpose, Voice,
};
use otofu_session::{EntryMode, LineKind, Session, View};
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
