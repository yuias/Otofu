//! Syllables taken off, and the hyphens beside them.

use otofu_document::Document;
use otofu_drawlist::{Point, Rect};
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::{Attached, MarkRole, Source};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::Syllabic::{Begin, End, Middle, Single};
use otofu_model::{
    Beats, Blank, Chord, Command, Direction, DirectionKind, Duration, Enclosure, Event, Fingering,
    Id, Lyric, LyricAlign, Note, NoteValue, Pitch, Rest, Score, Step, Syllabic, Voice,
};
use otofu_session::{Erasure, Session};
use std::collections::HashSet;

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

/// A quarter note carrying these syllables: verse, text, place in the word.
fn sung(syllables: &[(u8, &str, Syllabic)]) -> Event {
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    chord.lyrics = syllables
        .iter()
        .map(|&(number, text, syllabic)| Lyric {
            number,
            text: text.into(),
            syllabic,
            extend: false,
            align: LyricAlign::Center,
        })
        .collect();
    Event::Chord(chord)
}

fn rest() -> Event {
    Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)))
}

/// One treble staff with these bars in its first voice.
fn scored(bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        measures: bars.len() as u32,
        ..Blank::default()
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

/// "Twin-kle-y star" in one bar.
fn twinkley() -> Score {
    scored(vec![vec![
        sung(&[(1, "Twin", Begin)]),
        sung(&[(1, "kle", Middle)]),
        sung(&[(1, "y", End)]),
        sung(&[(1, "star", Single)]),
    ]])
}

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

/// The chord at a place in the first voice of a bar.
fn chord(session: &Session, measure: usize, index: usize) -> &Chord {
    match &session.score().parts[0].staves[0].measures[measure].voices[0].events[index] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

/// The text and place in its word of every syllable of a verse in the first
/// voice.
fn verse(session: &Session, number: u8) -> Vec<(&str, Syllabic)> {
    session.score().parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| &chord.lyrics)
        .filter(|lyric| lyric.number == number)
        .map(|lyric| (lyric.text.as_str(), lyric.syllabic))
        .collect()
}

/// What a marquee over everything gathers from one syllable: its text, and the
/// hyphens and lines that belong to it.
fn picks(session: &Session, chord: Id, index: usize) -> Vec<(Source, MarkRole)> {
    let source = Source::attached(chord, Attached::Lyric, index);
    let picks: Vec<_> = session
        .within(0, Rect::new(-1e4, -1e4, 1e4, 1e4))
        .into_iter()
        .filter(|target| target.source == source)
        .map(|target| (target.source, target.role))
        .collect();
    assert!(!picks.is_empty(), "the syllable is drawn");
    picks
}

/// Deletes what is picked, as the front ends do, and checks that no chord is
/// sent its lyrics twice.
fn delete(session: &mut Session, picks: &[(Source, MarkRole)]) -> Erasure {
    let erasure = session.erasure(picks).expect("marks alone");
    let mut sent = HashSet::new();
    for command in &erasure.commands {
        if let Command::SetLyrics { chord, .. } = command {
            assert!(sent.insert(*chord), "two lists for one chord");
        }
    }
    session
        .apply(erasure.commands.clone())
        .expect("the edit applies");
    erasure
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score serializes")
}

#[test]
fn removed_syllable_is_one_undo() {
    let font = font_or_skip!();
    let mut session = opened(twinkley(), font);
    let before = json(&session);
    let first = chord(&session, 0, 0).id;

    // A click in the middle of the syllable's own ink, not of its hyphen.
    let source = Source::attached(first, Attached::Lyric, 0);
    let ink = session
        .within(0, Rect::new(-1e4, -1e4, 1e4, 1e4))
        .into_iter()
        .filter(|target| target.source == source)
        .min_by(|a, b| a.rect.left.total_cmp(&b.rect.left))
        .expect("the syllable is drawn");
    let middle = Point::new(
        (ink.rect.left + ink.rect.right) / 2.0,
        (ink.rect.top + ink.rect.bottom) / 2.0,
    );
    let clicked = session.hit(0, middle, 0.0).expect("something is clicked");
    assert_eq!((clicked.source, clicked.role), (source, MarkRole::Lyric));

    delete(&mut session, &[(clicked.source, clicked.role)]);
    assert_eq!(
        verse(&session, 1),
        [("kle", Begin), ("y", End), ("star", Single)]
    );
    session.undo().expect("one step");
    assert_eq!(json(&session), before);
    assert!(session.undo().is_none(), "there was only one step");
}

#[test]
fn removed_middle_keeps_the_hyphen() {
    let font = font_or_skip!();
    let mut session = opened(twinkley(), font);
    let middle = chord(&session, 0, 1).id;

    // The syllable's hyphen is picked along with it.
    let held = picks(&session, middle, 0);
    assert!(held.len() > 1, "a hyphen follows the syllable");
    let erasure = delete(&mut session, &held);
    assert_eq!(erasure.commands.len(), 1, "the neighbours stay as they are");
    assert_eq!(
        verse(&session, 1),
        [("Twin", Begin), ("y", End), ("star", Single)]
    );
}

#[test]
fn removed_end_ends_the_word() {
    let font = font_or_skip!();
    let mut session = opened(twinkley(), font);
    let last = chord(&session, 0, 2).id;
    let held = picks(&session, last, 0);
    delete(&mut session, &held);
    assert_eq!(
        verse(&session, 1),
        [("Twin", Begin), ("kle", End), ("star", Single)]
    );

    // The syllable before is three bars back in the second voice, past rests,
    // a bar without that voice, and syllables of another voice and verse.
    let mut score = scored(vec![
        vec![sung(&[(1, "one", Begin)])],
        vec![sung(&[(1, "other", Begin)])],
        vec![sung(&[(2, "too", Begin)])],
        vec![rest()],
    ]);
    for (measure, events) in [
        (0, vec![sung(&[(1, "Twin", Begin), (2, "Lit", Begin)])]),
        (2, vec![rest()]),
        (
            3,
            vec![sung(&[(1, "kle", End)]), sung(&[(1, "star", Single)])],
        ),
    ] {
        score.parts[0].staves[0].measures[measure]
            .voices
            .push(Voice { number: 2, events });
    }
    // In one bar the voice stands third, so that only its number finds it.
    score.parts[0].staves[0].measures[2].voices.insert(
        1,
        Voice {
            number: 3,
            events: vec![sung(&[(1, "three", Begin)])],
        },
    );
    score.assign_ids();
    let mut session = opened(score, font_or_skip!());
    let voice = |session: &Session, measure: usize, index: usize| {
        let measures = &session.score().parts[0].staves[0].measures;
        match &measures[measure].voices.last().expect("a voice").events[index] {
            Event::Chord(chord) => chord.clone(),
            Event::Rest(_) => panic!("expected a chord"),
        }
    };

    let kle = voice(&session, 3, 0).id;
    let held = picks(&session, kle, 0);
    delete(&mut session, &held);
    let twin = voice(&session, 0, 0);
    assert_eq!(twin.lyrics[0].syllabic, Single);
    assert_eq!(twin.lyrics[1].syllabic, Begin);
    assert_eq!(voice(&session, 3, 1).lyrics[0].syllabic, Single);
    let Event::Chord(third) = &session.score().parts[0].staves[0].measures[2].voices[1].events[0]
    else {
        panic!("expected a chord")
    };
    assert_eq!(third.lyrics[0].syllabic, Begin);
    assert_eq!(
        verse(&session, 1),
        [("one", Begin), ("other", Begin)],
        "the first voice is left alone"
    );
}

#[test]
fn removed_beginning_starts_the_next() {
    let font = font_or_skip!();
    let mut session = opened(twinkley(), font);
    let first = chord(&session, 0, 0).id;
    let held = picks(&session, first, 0);
    delete(&mut session, &held);
    assert_eq!(
        verse(&session, 1),
        [("kle", Begin), ("y", End), ("star", Single)]
    );

    let score = scored(vec![
        vec![sung(&[(1, "Twin", Begin)])],
        vec![rest()],
        vec![sung(&[(1, "kle", End)])],
    ]);
    let mut session = opened(score, font_or_skip!());
    let first = chord(&session, 0, 0).id;
    let held = picks(&session, first, 0);
    delete(&mut session, &held);
    assert_eq!(verse(&session, 1), [("kle", Single)]);
}

#[test]
fn removed_several_at_once_leave_no_hyphen() {
    let font = font_or_skip!();
    let mut dotted = sung(&[(1, "kle", End), (2, "der", Middle)]);
    dotted.directions_mut().push(Direction {
        kind: DirectionKind::Dynamic("mf".into()),
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    let Event::Chord(with_dynamic) = &mut dotted else {
        unreachable!()
    };
    with_dynamic.notes[0].fingering = Some(Fingering {
        text: "1".into(),
        placement: None,
    });
    let mut marked = sung(&[(1, "lit", Begin)]);
    marked.directions_mut().push(Direction {
        kind: DirectionKind::Rehearsal {
            text: "A".into(),
            enclosure: Enclosure::Rectangle,
        },
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    let score = scored(vec![
        vec![sung(&[(1, "Twin", Begin), (2, "Won", Begin)]), dotted],
        vec![marked, sung(&[(1, "tle", End), (2, "ful", End)])],
    ]);
    let mut session = opened(score, font);
    let before = json(&session);
    let [kle, lit] = [chord(&session, 0, 1).id, chord(&session, 1, 0).id];
    let note = chord(&session, 0, 1).notes[0].id;

    // Both verses of one chord, its neighbour, and what else stands there.
    let mut held = picks(&session, kle, 0);
    held.extend(picks(&session, kle, 1));
    held.extend(picks(&session, lit, 0));
    // Ink drawn on two systems names its syllable twice.
    held.extend(picks(&session, kle, 0));
    held.push((
        Source::attached(kle, Attached::Direction, 0),
        MarkRole::Direction,
    ));
    held.push((
        Source::attached(note, Attached::Fingering, 0),
        MarkRole::Fingering,
    ));
    held.push((
        Source::attached(lit, Attached::Direction, 0),
        MarkRole::Direction,
    ));
    delete(&mut session, &held);
    assert_eq!(verse(&session, 1), [("Twin", Single), ("tle", Single)]);
    assert_eq!(verse(&session, 2), [("Won", Begin), ("ful", End)]);
    assert!(chord(&session, 0, 1).directions.is_empty());
    assert!(chord(&session, 0, 1).notes[0].fingering.is_none());
    assert!(chord(&session, 1, 0).directions.is_empty());
    session.undo().expect("one step");
    assert_eq!(json(&session), before);

    // Between two that stay, a hyphen remains only if every link had one.
    let score = scored(vec![vec![
        sung(&[(1, "a", Begin)]),
        sung(&[(1, "b", Middle)]),
        sung(&[(1, "c", Middle)]),
        sung(&[(1, "d", End)]),
    ]]);
    let mut session = opened(score, font_or_skip!());
    let [b, c] = [chord(&session, 0, 1).id, chord(&session, 0, 2).id];
    let mut held = picks(&session, b, 0);
    held.extend(picks(&session, c, 0));
    delete(&mut session, &held);
    assert_eq!(verse(&session, 1), [("a", Begin), ("d", End)]);
}

#[test]
fn removed_verse_leaves_the_other_picked() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        sung(&[(1, "Twin", Begin), (2, "Up", Single)]),
        sung(&[(1, "kle", End)]),
    ]]);
    let session = opened(score, font);
    let first = chord(&session, 0, 0).id;
    let both = [0, 1].map(|index| Source::attached(first, Attached::Lyric, index));

    let lower = session.erasure(&picks(&session, first, 1)).expect("a mark");
    assert_eq!(session.still_picked(&both, &lower.commands), [both[0]]);
    // The second verse moves into the first one's place, so neither name holds.
    let upper = session.erasure(&picks(&session, first, 0)).expect("a mark");
    assert!(session.still_picked(&both, &upper.commands).is_empty());
    // A neighbour whose hyphenation alone changes stays picked.
    let second = chord(&session, 0, 1).id;
    let neighbour = [Source::attached(second, Attached::Lyric, 0)];
    assert_eq!(session.still_picked(&neighbour, &upper.commands), neighbour);
}

#[test]
fn removed_selects_the_note() {
    let font = font_or_skip!();
    let mut first = sung(&[(1, "Twin", Begin)]);
    let Event::Chord(two_notes) = &mut first else {
        unreachable!()
    };
    two_notes.notes.push(Note::new(Pitch::new(Step::E, 0, 5)));
    let score = scored(vec![vec![first, sung(&[(1, "kle", End)])]]);
    let mut session = opened(score, font);
    let first = chord(&session, 0, 0).id;
    let notes: Vec<Id> = chord(&session, 0, 0).notes.iter().map(|n| n.id).collect();

    let held = picks(&session, first, 0);
    let erasure = delete(&mut session, &held);
    // The neighbour is mended, but is not what was deleted from.
    assert_eq!(erasure.owners, notes);
    assert!(chord(&session, 0, 0).lyrics.is_empty());
    assert!(session.deletion(&erasure.owners).is_some());
}
