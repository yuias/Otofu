//! Lyrics typed along the notes, syllables taken off, and the hyphens and
//! lines beside them.

use otofu_document::Document;
use otofu_drawlist::{Point, Rect, TextAlign};
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::{Attached, MarkKind, MarkRole, Source, StaffLayout};
use otofu_engrave::place::Spot;
use otofu_font::{NominalText, SmuflFont, TextMetrics};
use otofu_model::Syllabic::{Begin, End, Middle, Single};
use otofu_model::{
    Beats, Blank, Chord, Command, Direction, DirectionKind, Duration, Enclosure, Event, Fingering,
    Grace, Id, Located, Lyric, LyricAlign, Note, NoteValue, Part, Pitch, Rest, Score, Spanner,
    SpannerKind, Step, Syllabic, Voice,
};
use otofu_session::{
    EntryMode, Erasure, Leave, Session, TypeLine, TypePlace, TypeSpot, Typed, View, lyric_paste,
};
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

/// A quarter note with nothing sung on it.
fn note() -> Event {
    sung(&[])
}

fn notes(count: usize) -> Vec<Event> {
    (0..count).map(|_| note()).collect()
}

/// Ties the first note of each chord to that of the chord after it, each chord
/// given by its bar and place in the first voice.
fn tie(score: &mut Score, ties: &[[(usize, usize); 2]]) {
    for &[from, to] in ties {
        let [from, to] = [from, to].map(|(measure, index)| {
            match &score.parts[0].staves[0].measures[measure].voices[0].events[index] {
                Event::Chord(chord) => chord.notes[0].id,
                Event::Rest(_) => panic!("expected a chord"),
            }
        });
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
    }
    score.assign_ids();
}

fn chord_of(session: &Session, id: Id) -> &Chord {
    let Some(Located::Chord(at)) = session.score().locate(id) else {
        panic!("the field stands on a chord");
    };
    match session.score().event(at) {
        Some(Event::Chord(chord)) => chord,
        _ => panic!("the field stands on a chord"),
    }
}

/// A syllable as `Twin-`, `-kle-`, `-y` or `star`, with `_` after a held one.
fn spelled(lyric: &Lyric) -> String {
    let before = matches!(lyric.syllabic, Middle | End);
    let after = matches!(lyric.syllabic, Begin | Middle);
    format!(
        "{}{}{}{}",
        if before { "-" } else { "" },
        lyric.text,
        if after { "-" } else { "" },
        if lyric.extend { "_" } else { "" },
    )
}

/// The verse as each chord of the first voice has it, `.` where it has none.
fn line(session: &Session, number: u8) -> Vec<String> {
    session.score().parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(
                chord
                    .lyrics
                    .iter()
                    .find(|lyric| lyric.number == number)
                    .map_or_else(|| ".".into(), spelled),
            ),
            Event::Rest(_) => None,
        })
        .collect()
}

/// A lyrics field as a front end keeps it.
struct Field {
    at: TypePlace,
    held: String,
    /// What was held when the field came to this place or text, which is what
    /// a front end sends with Join.
    given: String,
    /// What is held is selected whole, so typing replaces it.
    selected: bool,
    ended: bool,
    left_over: Option<usize>,
    /// Batches applied.
    steps: usize,
}

impl Field {
    fn at(session: &Session, chord: Id, verse: u8) -> Self {
        let mut field = Field {
            at: TypePlace::Syllable { chord, verse },
            held: String::new(),
            given: String::new(),
            selected: true,
            ended: false,
            left_over: None,
            steps: 0,
        };
        field.held = field.written(session);
        field.given = field.held.clone();
        field
    }

    /// Started on the chord at a place in the first voice.
    fn start(session: &Session, measure: usize, index: usize) -> Self {
        Self::at(session, chord(session, measure, index).id, 1)
    }

    fn place(&self) -> (Id, u8) {
        match self.at {
            TypePlace::Syllable { chord, verse } => (chord, verse),
            TypePlace::ChordName { .. } => panic!("expected a syllable"),
        }
    }

    fn written(&self, session: &Session) -> String {
        let (chord, verse) = self.place();
        chord_of(session, chord)
            .lyrics
            .iter()
            .find(|lyric| lyric.number == verse)
            .map_or_else(String::new, |lyric| lyric.text.clone())
    }

    fn send(&mut self, session: &mut Session, text: &str, leave: Leave) -> Typed {
        assert!(!self.ended, "typing has ended");
        let was = match leave {
            Leave::Join => &self.given,
            _ => &self.held,
        };
        let typed = session
            .typed(&self.at, was, text, leave)
            .expect("lyrics are never refused");
        let mut sent = HashSet::new();
        for command in &typed.commands {
            let Command::SetLyrics { chord, .. } = command else {
                panic!("lyrics alone are changed");
            };
            assert!(sent.insert(*chord), "two lists for one chord");
        }
        if !typed.commands.is_empty() {
            session
                .apply(typed.commands.clone())
                .expect("the edit applies");
            self.steps += 1;
        }
        self.left_over = typed.left_over;
        match typed.to {
            Some(to) => {
                let stayed = to == self.at && typed.text.as_deref() == Some(text);
                self.at = to;
                self.selected = typed.text.is_none() && typed.left_over.is_none();
                self.held = match &typed.text {
                    Some(text) => text.clone(),
                    None => self.written(session),
                };
                if !stayed {
                    // The rest of a text that was cut opens nothing here.
                    let cut = leave != Leave::Join && typed.text.is_some();
                    self.given = if cut {
                        String::new()
                    } else {
                        self.held.clone()
                    };
                }
            }
            None => self.ended = true,
        }
        typed
    }

    /// Types letter by letter.
    fn types(&mut self, session: &mut Session, letters: &str) {
        for letter in letters.chars() {
            let mut text = match self.selected {
                true => String::new(),
                false => self.held.clone(),
            };
            text.push(letter);
            self.send(session, &text, Leave::Stay);
        }
    }

    /// Leaves with the field as it is.
    fn leave(&mut self, session: &mut Session, leave: Leave) -> Typed {
        let held = self.held.clone();
        self.send(session, &held, leave)
    }
}

/// Every batch undone gives back the score as it was, to the letter.
fn undo_all(session: &mut Session, steps: usize, before: &str) {
    for _ in 0..steps {
        session.undo().expect("a step for each batch");
    }
    assert_eq!(json(session), before);
    assert!(session.undo().is_none(), "there were no other steps");
}

#[test]
fn typed_hyphen_joins_and_space_ends_the_word() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(4)]), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "Twin-");
    assert_eq!(line(&session, 1), ["Twin-", ".", ".", "."]);
    assert_eq!(field.place().0, chord(&session, 0, 1).id);
    assert_eq!(field.held, "");
    field.types(&mut session, "kle twin-kle");
    field.leave(&mut session, Leave::End);
    assert!(field.ended);
    assert_eq!(line(&session, 1), ["Twin-", "-kle", "twin-", "-kle"]);
    assert!(
        chord(&session, 0, 0)
            .lyrics
            .iter()
            .all(|lyric| lyric.align == LyricAlign::Center)
    );
    assert_eq!(field.steps, 4);
    undo_all(&mut session, field.steps, &before);
}

#[test]
fn typed_skips_rests_and_tied_notes() {
    let font = font_or_skip!();
    let mut unseen = note();
    let Event::Chord(hidden) = &mut unseen else {
        unreachable!()
    };
    hidden.notes[0].visible = false;
    let mut two = note();
    let Event::Chord(both) = &mut two else {
        unreachable!()
    };
    both.notes.push(Note::new(Pitch::new(Step::E, 0, 5)));
    let mut score = scored(vec![
        vec![note(), rest(), note(), note()],
        vec![note(), unseen, note(), two],
    ]);
    // A chain over the barline, and a chord only one of whose notes is tied.
    tie(
        &mut score,
        &[[(0, 2), (0, 3)], [(0, 3), (1, 0)], [(1, 2), (1, 3)]],
    );
    let mut session = opened(score, font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "a b c d e", Leave::End);
    assert_eq!(field.left_over, Some(1));
    assert_eq!(
        line(&session, 1),
        ["a", "b_", ".", ".", ".", "c", "d"],
        "the hidden chord, the tied ones and the rest are passed over"
    );
    // A tied note with a syllable is a stop all the same.
    let mut field = Field::start(&session, 0, 2);
    field.leave(&mut session, Leave::Next);
    assert_eq!(field.place().0, chord(&session, 1, 2).id);
    field.leave(&mut session, Leave::Previous);
    assert_eq!(field.place().0, chord(&session, 0, 2).id);
    undo_all(&mut session, 1, &before);

    let mut score = scored(vec![notes(3)]);
    tie(&mut score, &[[(0, 0), (0, 1)]]);
    let Event::Chord(tied) = &mut score.parts[0].staves[0].measures[0].voices[0].events[1] else {
        unreachable!()
    };
    let Event::Chord(with) = sung(&[(1, "too", Single)]) else {
        unreachable!()
    };
    tied.lyrics = with.lyrics;
    let mut session = opened(score, font_or_skip!());
    let mut field = Field::start(&session, 0, 0);
    field.leave(&mut session, Leave::Next);
    assert_eq!(field.held, "too");
}

#[test]
fn typed_over_a_tie_is_held() {
    let font = font_or_skip!();
    let mut score = scored(vec![notes(2), notes(2)]);
    tie(&mut score, &[[(0, 0), (0, 1)], [(1, 0), (1, 1)]]);
    let mut session = opened(score, font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "Ah ");
    assert_eq!(line(&session, 1), ["Ah_", ".", ".", "."]);
    field.types(&mut session, "oh");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["Ah_", ".", "oh_", "."]);

    // A word that goes on has no line; changed text keeps the one it has
    // otherwise.
    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "O", Leave::Next);
    assert_eq!(line(&session, 1), ["O_", ".", "oh_", "."]);
    field.leave(&mut session, Leave::Previous);
    field.types(&mut session, "Ah-");
    assert_eq!(line(&session, 1), ["Ah-", ".", "-oh_", "."]);
    undo_all(&mut session, 4, &before);
}

#[test]
fn typed_space_on_an_empty_note_draws_the_line() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(2), notes(2)]), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "a ");
    assert_eq!(line(&session, 1), ["a", ".", ".", "."]);
    field.types(&mut session, " ");
    assert_eq!(line(&session, 1), ["a_", ".", ".", "."]);
    assert!(
        field
            .send(&mut session, " ", Leave::Stay)
            .commands
            .is_empty()
    );
    assert_eq!(field.place().0, chord(&session, 1, 1).id);
    undo_all(&mut session, field.steps, &before);

    // No line over a rest, a bar without the voice, or within a word.
    let mut broken = scored(vec![vec![note()], vec![rest()], vec![note()]]);
    let Event::Chord(first) = &mut broken.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!()
    };
    let Event::Chord(with) = sung(&[(1, "a", Single)]) else {
        unreachable!()
    };
    first.lyrics = with.lyrics;
    let mut absent = broken.clone();
    absent.parts[0].staves[0].measures[1].voices.clear();
    let word = scored(vec![vec![sung(&[(1, "a", Begin)]), note(), note()]]);
    for score in [broken, absent, word] {
        let mut session = opened(score, font_or_skip!());
        let last = session.score().parts[0].staves[0]
            .measures
            .iter()
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .filter(|event| matches!(event, Event::Chord(_)))
            .map(Event::id)
            .next_back()
            .expect("a chord");
        let mut field = Field::at(&session, last, 1);
        assert!(
            field
                .send(&mut session, " ", Leave::Stay)
                .commands
                .is_empty()
        );
    }
}

#[test]
fn typed_a_new_syllable_ends_the_line_before() {
    let font = font_or_skip!();
    let mut score = scored(vec![notes(4)]);
    let Event::Chord(first) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!()
    };
    let Event::Chord(with) = sung(&[(1, "Ah", Single)]) else {
        unreachable!()
    };
    first.lyrics = with.lyrics;
    first.lyrics[0].extend = true;
    let mut session = opened(score.clone(), font);
    let before = json(&session);

    // In the middle of the held line, which runs on up to it.
    let mut field = Field::start(&session, 0, 2);
    field.send(&mut session, "oh", Leave::End);
    assert_eq!(line(&session, 1), ["Ah_", ".", "oh", "."]);
    // Directly after it.
    let mut near = Field::start(&session, 0, 1);
    near.send(&mut session, "so", Leave::End);
    assert_eq!(line(&session, 1), ["Ah", "so", "oh", "."]);
    undo_all(&mut session, 2, &before);

    tie(&mut score, &[[(0, 0), (0, 1)]]);
    let mut session = opened(score, font_or_skip!());
    let mut field = Field::start(&session, 0, 1);
    field.send(&mut session, "so", Leave::End);
    assert_eq!(line(&session, 1), ["Ah_", "so", ".", "."]);
}

#[test]
fn typed_line_ends_at_a_blank_syllable() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(4)]), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "Ah  \u{a0} ");
    assert_eq!(line(&session, 1), ["Ah_", ".", "\u{a0}", "."]);
    // A blank syllable starts no line of its own.
    field.types(&mut session, " ");
    assert_eq!(line(&session, 1), ["Ah_", ".", "\u{a0}", "."]);
    undo_all(&mut session, field.steps, &before);
}

#[test]
fn typed_space_over_an_unchanged_syllable_changes_nothing() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        sung(&[(1, "Twin", Begin)]),
        sung(&[(1, "kle", End)]),
        // As imports may have them.
        sung(&[(1, "1. my", Single)]),
        sung(&[(1, "lit-tle", Single)]),
        sung(&[(1, "star", Single)]),
    ]]);
    let mut session = opened(score, font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    for next in 1..5 {
        assert!(
            field
                .send(&mut session, " ", Leave::Stay)
                .commands
                .is_empty()
        );
        assert_eq!(field.place().0, chord(&session, 0, next).id);
        assert!(field.selected);
    }
    for leave in [Leave::Previous, Leave::Previous, Leave::Next] {
        assert!(field.leave(&mut session, leave).commands.is_empty());
    }
    assert_eq!(field.held, "lit-tle");
    assert!(
        field
            .send(&mut session, "lit-tle", Leave::End)
            .commands
            .is_empty()
    );
    assert_eq!(json(&session), before);

    // Editing beside a separator that was there leaves it whole.
    let mut field = Field::start(&session, 0, 2);
    assert!(
        field
            .send(&mut session, "2. my", Leave::Stay)
            .commands
            .is_empty()
    );
    assert_eq!(field.held, "2. my");
    assert!(
        field
            .send(&mut session, "2. m", Leave::Stay)
            .commands
            .is_empty()
    );
    field.send(&mut session, "2. m ", Leave::Stay);
    assert_eq!(line(&session, 1)[2], "2. m");
    assert_eq!(field.held, "lit-tle");
    undo_all(&mut session, 1, &before);
}

#[test]
fn typed_two_spaces_at_once_are_two_spaces() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        note(),
        note(),
        sung(&[(1, "kle", Begin)]),
        note(),
    ]]);
    let mut slow = opened(score.clone(), font);
    let mut fast = opened(score, font_or_skip!());
    let before = json(&fast);

    let mut typed = Field::start(&slow, 0, 0);
    typed.types(&mut slow, "a   ");
    let mut pasted = Field::start(&fast, 0, 0);
    pasted.send(&mut fast, "a   ", Leave::Stay);
    assert_eq!(line(&fast, 1), line(&slow, 1));
    // The third Space went over what was there.
    assert_eq!(line(&fast, 1), ["a_", ".", "kle-", "."]);
    assert_eq!(pasted.place().0, chord(&fast, 0, 3).id);
    assert_eq!(typed.place().0, chord(&slow, 0, 3).id);
    undo_all(&mut fast, 1, &before);

    // Over a syllable that is selected they move on twice as well.
    let mut field = Field::start(&fast, 0, 2);
    field.send(&mut fast, "  ", Leave::Stay);
    assert_eq!(json(&fast), before);
}

#[test]
fn typed_over_a_middle_syllable_mends_the_next() {
    let font = font_or_skip!();
    let mut session = opened(twinkley(), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 1);
    field.types(&mut session, "kly ");
    assert_eq!(line(&session, 1), ["Twin-", "-kly", "y", "star"]);
    // A hyphen over what is there joins it, and Space over it does not part it.
    field.types(&mut session, "-");
    assert_eq!(line(&session, 1), ["Twin-", "-kly", "y-", "-star"]);
    undo_all(&mut session, 2, &before);

    let score = scored(vec![vec![
        sung(&[(1, "Twin", Begin)]),
        note(),
        sung(&[(1, "kle", End)]),
    ]]);
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);
    let mut field = Field::start(&session, 0, 1);
    field.send(&mut session, "a", Leave::End);
    assert_eq!(line(&session, 1), ["Twin-", "-a", "kle"]);
    undo_all(&mut session, 1, &before);
}

#[test]
fn typed_empty_removes() {
    let font = font_or_skip!();
    let mut session = opened(twinkley(), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 1);
    assert!(
        field
            .send(&mut session, "", Leave::Stay)
            .commands
            .is_empty()
    );
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["Twin-", ".", "-y", "star"]);
    assert!(chord(&session, 0, 1).lyrics.is_empty());
    undo_all(&mut session, 1, &before);

    // With Space the word before is held over the note instead.
    let score = scored(vec![vec![
        sung(&[(1, "a", Single)]),
        sung(&[(1, "b", Single)]),
        note(),
    ]]);
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);
    let mut field = Field::start(&session, 0, 1);
    field.send(&mut session, "", Leave::Stay);
    field.types(&mut session, " ");
    assert_eq!(line(&session, 1), ["a_", ".", "."]);
    undo_all(&mut session, 1, &before);
}

#[test]
fn typed_kana_go_one_to_a_note() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(8)]), font);
    let before = json(&session);

    // As an input method confirms it.
    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "さくら", Leave::Stay);
    assert_eq!(line(&session, 1)[..3], ["さ", "く", "."]);
    assert_eq!(field.held, "ら");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1)[..3], ["さ", "く", "ら"]);
    undo_all(&mut session, 2, &before);

    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "春よ来い");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1)[..5], ["春", "よ", "来", "い", "."]);
    undo_all(&mut session, 4, &before);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "「さ」、く。（ら）時々ゝ", Leave::End);
    assert_eq!(
        line(&session, 1),
        ["「さ」、", "く。", "（ら）", "時", "々", "ゝ", ".", "."]
    );
}

#[test]
fn typed_small_kana_stay_together() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(8)]), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "しょっちゅうキャンディー", Leave::End);
    assert_eq!(
        line(&session, 1),
        ["しょ", "っ", "ちゅ", "う", "キャ", "ン", "ディ", "ー"]
    );
    undo_all(&mut session, 1, &before);

    // Letter by letter, the small kana joins the one in the field.
    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "きょう");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1)[..3], ["きょ", "う", "."]);
}

#[test]
fn typed_bracket_opens_a_syllable_but_not_inside_a_latin_word() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(4)]), font);
    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "belov(e)d あ「い", Leave::End);
    assert_eq!(line(&session, 1), ["belov(e)d", "あ", "「い", "."]);
}

#[test]
fn typed_full_width_space_goes_on() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(4)]), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "a\u{3000}b\u{ff0d}c");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["a", "b-", "-c", "."]);
    // Over selected text too.
    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "\u{3000}", Leave::Stay);
    assert_eq!(field.place().0, chord(&session, 0, 1).id);
    assert_eq!(line(&session, 1), ["a", "b-", "-c", "."]);
    undo_all(&mut session, 3, &before);
}

#[test]
fn typed_backspace_joins_and_is_not_cut_again() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(4)]), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "ない", Leave::Stay);
    field.leave(&mut session, Leave::Join);
    assert_eq!(field.place().0, chord(&session, 0, 0).id);
    assert_eq!((field.held.as_str(), field.selected), ("ない", false));
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["ない", ".", ".", "."]);

    // Opened later it stays whole, and what follows it goes on.
    let mut field = Field::start(&session, 0, 0);
    field.leave(&mut session, Leave::Next);
    field.leave(&mut session, Leave::Previous);
    field.send(&mut session, "ないよ", Leave::End);
    assert_eq!(line(&session, 1), ["ない", "よ", ".", "."]);
    undo_all(&mut session, 3, &before);

    // Twice over: what was written on the note on the way goes too.
    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "さくら", Leave::Stay);
    field.leave(&mut session, Leave::Join);
    assert_eq!(field.held, "くら");
    field.leave(&mut session, Leave::Join);
    assert_eq!(field.held, "さくら");
    // There is nothing before the first note.
    let typed = field.leave(&mut session, Leave::Join);
    assert!(typed.commands.is_empty());
    assert_eq!(typed.to, Some(field.at));
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["さくら", ".", ".", "."]);
    undo_all(&mut session, field.steps, &before);

    // A syllable taken along leaves no hyphen behind.
    let score = scored(vec![vec![
        sung(&[(1, "Twin", Begin)]),
        sung(&[(1, "kle", End)]),
    ]]);
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);
    let mut field = Field::start(&session, 0, 1);
    field.leave(&mut session, Leave::Join);
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["Twinkle", "."]);
    undo_all(&mut session, 2, &before);
}

#[test]
fn typed_backspace_keeps_what_was_not_opened() {
    let font = font_or_skip!();
    let score = scored(vec![vec![note(), note(), sung(&[(1, "x", Single)])]]);
    let mut session = opened(score, font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "さくら", Leave::Stay);
    assert_eq!(field.held, "ら");
    assert!(field.leave(&mut session, Leave::Join).commands.is_empty());
    assert_eq!(field.held, "くら");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["さ", "くら", "x"]);
    undo_all(&mut session, 2, &before);
}

#[test]
fn typed_backspace_takes_an_edited_syllable_along() {
    let score = scored(vec![vec![
        sung(&[(1, "Twin", Begin)]),
        sung(&[(1, "kle", End)]),
    ]]);
    // Emptied, and retyped with what was there as its end.
    for (edits, joined) in [(&[""][..], "Twin"), (&["c", "ckle"][..], "Twinckle")] {
        let mut session = opened(score.clone(), font_or_skip!());
        let mut field = Field::start(&session, 0, 1);
        for text in edits {
            field.send(&mut session, text, Leave::Stay);
        }
        field.leave(&mut session, Leave::Join);
        assert_eq!(field.held, joined);
        field.leave(&mut session, Leave::End);
        assert_eq!(line(&session, 1), [joined, "."]);
    }
}

#[test]
fn typed_backspace_over_a_hyphen_ends_the_word() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(4)]), font);
    let before = json(&session);
    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "Twin-");
    field.leave(&mut session, Leave::Join);
    assert_eq!(field.held, "Twin");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["Twin", ".", ".", "."]);
    undo_all(&mut session, field.steps, &before);

    // What is still in the field comes back to the word, which ends.
    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "Twin-kle");
    field.leave(&mut session, Leave::Join);
    assert_eq!(field.held, "Twinkle");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["Twinkle", ".", ".", "."]);
    undo_all(&mut session, field.steps, &before);

    // The syllable the hyphen led to starts a word of its own.
    let score = scored(vec![vec![
        sung(&[(1, "Twin", Begin)]),
        note(),
        sung(&[(1, "star", End)]),
    ]]);
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);
    let mut field = Field::start(&session, 0, 1);
    field.leave(&mut session, Leave::Join);
    assert_eq!(line(&session, 1), ["Twin", ".", "star"]);
    undo_all(&mut session, 1, &before);
}

#[test]
fn typed_backspace_keeps_a_hyphen_from_further_back() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        sung(&[(1, "Glo", Begin)]),
        note(),
        note(),
        sung(&[(1, "ri", End)]),
    ]]);
    let mut session = opened(score, font);
    let before = json(&session);
    // The note gone back to has no hyphen of its own to take.
    let mut field = Field::start(&session, 0, 2);
    assert!(field.leave(&mut session, Leave::Join).commands.is_empty());
    assert_eq!(json(&session), before);
}

#[test]
fn typed_deleting_in_a_joined_syllable_does_not_cut_it() {
    let score = scored(vec![vec![
        sung(&[(1, "さくら", Single)]),
        sung(&[(1, "x", Single)]),
        note(),
    ]]);
    // At the end, in the middle and at the start.
    for text in ["さく", "さら", "くら"] {
        let mut session = opened(score.clone(), font_or_skip!());
        let mut field = Field::start(&session, 0, 0);
        field.send(&mut session, text, Leave::Stay);
        assert_eq!(field.place().0, chord(&session, 0, 0).id, "{text}");
        assert_eq!(field.held, text);
        field.leave(&mut session, Leave::End);
        assert_eq!(line(&session, 1), [text, "x", "."]);
    }
}

#[test]
fn typed_japanese_is_cut_where_it_was_inserted() {
    let score = scored(vec![vec![sung(&[(1, "ない", Single)]), note(), note()]]);
    // Added at the end; all of it replaced; added at the start.
    for (text, cut) in [
        ("ないよ", ["ない", "よ", "."]),
        ("さく", ["さ", "く", "."]),
        ("よない", ["よ", "ない", "."]),
    ] {
        let mut session = opened(score.clone(), font_or_skip!());
        let mut field = Field::start(&session, 0, 0);
        field.send(&mut session, text, Leave::Stay);
        field.leave(&mut session, Leave::End);
        assert_eq!(line(&session, 1), cut, "{text}");
    }
}

#[test]
fn typed_retyping_in_a_joined_syllable_replaces_the_next_only_on_leaving() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        sung(&[(1, "ない", Single)]),
        sung(&[(1, "x", Single)]),
    ]]);
    let mut session = opened(score, font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "な", Leave::Stay);
    field.send(&mut session, "ない", Leave::Stay);
    assert_eq!(line(&session, 1), ["な", "x"]);
    assert_eq!(field.held, "い");
    // Backspace takes it back, and what the next note has stays.
    field.leave(&mut session, Leave::Join);
    assert_eq!(line(&session, 1), ["な", "x"]);
    assert_eq!(field.held, "ない");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["ない", "x"]);
    undo_all(&mut session, field.steps, &before);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "な", Leave::Stay);
    field.send(&mut session, "ない", Leave::Stay);
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["な", "い"]);
    undo_all(&mut session, field.steps, &before);
}

#[test]
fn typed_hyphen_takes_the_line_off_a_held_syllable() {
    let font = font_or_skip!();
    let mut score = scored(vec![notes(3)]);
    tie(&mut score, &[[(0, 0), (0, 1)]]);
    let mut session = opened(score, font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "Twin ");
    assert_eq!(line(&session, 1), ["Twin_", ".", "."]);
    field.leave(&mut session, Leave::Previous);
    field.types(&mut session, "-");
    assert_eq!(line(&session, 1), ["Twin-", ".", "."]);
    undo_all(&mut session, field.steps, &before);
}

#[test]
fn typed_verse_goes_one_past_the_last() {
    let font = font_or_skip!();
    let score = scored(vec![vec![sung(&[(1, "one", Single)]), note()]]);
    let mut session = opened(score, font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.leave(&mut session, Leave::VerseUp);
    assert_eq!(field.place().1, 1);
    field.leave(&mut session, Leave::VerseDown);
    assert_eq!((field.place().1, field.held.as_str()), (2, ""));
    field.leave(&mut session, Leave::VerseDown);
    assert_eq!(field.place().1, 2, "nothing is sung there yet");
    field.types(&mut session, "two");
    field.leave(&mut session, Leave::VerseDown);
    assert_eq!(field.place().1, 3);
    field.leave(&mut session, Leave::VerseUp);
    assert_eq!(field.held, "two");
    assert_eq!(line(&session, 2), ["two", "."]);
    undo_all(&mut session, 1, &before);

    // The list stays in the order of the verses.
    let score = scored(vec![vec![sung(&[(1, "a", Single), (3, "c", Single)])]]);
    let mut session = opened(score, font_or_skip!());
    let mut field = Field::at(&session, chord(&session, 0, 0).id, 2);
    field.send(&mut session, "b", Leave::End);
    let numbers: Vec<u8> = chord(&session, 0, 0)
        .lyrics
        .iter()
        .map(|lyric| lyric.number)
        .collect();
    assert_eq!(numbers, [1, 2, 3]);
}

#[test]
fn typed_tab_goes_by_bars() {
    let font = font_or_skip!();
    let score = scored(vec![notes(2), vec![rest()], notes(2)]);
    let mut session = opened(score, font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "a", Leave::NextBar);
    assert_eq!(field.place().0, chord(&session, 2, 0).id);
    field.leave(&mut session, Leave::Next);
    field.leave(&mut session, Leave::PreviousBar);
    assert_eq!(field.place().0, chord(&session, 0, 0).id);
    // Where there is nowhere to go, the field stays.
    for leave in [Leave::PreviousBar, Leave::Previous] {
        field.leave(&mut session, leave);
        assert_eq!(field.place().0, chord(&session, 0, 0).id);
    }
    field.leave(&mut session, Leave::NextBar);
    field.leave(&mut session, Leave::Next);
    for leave in [Leave::NextBar, Leave::Next] {
        field.leave(&mut session, leave);
        assert!(!field.ended);
        assert_eq!(field.place().0, chord(&session, 2, 1).id);
    }
    undo_all(&mut session, 1, &before);
}

#[test]
fn typed_stays_in_its_voice() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![note()], vec![note()], vec![note()]]);
    let measures = &mut score.parts[0].staves[0].measures;
    for (measure, number) in [(0, 2), (2, 3), (2, 2)] {
        measures[measure].voices.push(Voice {
            number,
            events: vec![note()],
        });
    }
    score.assign_ids();
    let voice = |score: &Score, measure: usize, number: u8| {
        score.parts[0].staves[0].measures[measure]
            .voices
            .iter()
            .find(|voice| voice.number == number)
            .expect("the voice")
            .events[0]
            .clone()
    };
    let mut session = opened(score.clone(), font);
    let before = json(&session);

    let mut field = Field::at(&session, voice(&score, 0, 2).id(), 1);
    field.send(&mut session, "Twin-kle star", Leave::End);
    assert_eq!(field.left_over, Some(1));
    let sung = |measure, number| {
        let Event::Chord(chord) = voice(session.score(), measure, number) else {
            unreachable!()
        };
        chord.lyrics.iter().map(spelled).collect::<Vec<_>>()
    };
    assert_eq!(sung(0, 2), ["Twin-"]);
    assert_eq!(sung(2, 2), ["-kle"]);
    assert!(sung(2, 3).is_empty());
    assert_eq!(line(&session, 1), [".", ".", "."]);
    undo_all(&mut session, 1, &before);
}

#[test]
fn typed_stays_in_what_the_view_draws() {
    let font = font_or_skip!();
    // Two bars of rest, which the part view gathers.
    let mut score = scored(vec![notes(1), vec![rest()], vec![rest()], notes(1)]);
    let mut other: Part = score.parts[0].clone();
    other.id = Id::UNASSIGNED;
    for staff in &mut other.staves {
        staff.id = Id::UNASSIGNED;
        for event in staff
            .measures
            .iter_mut()
            .flat_map(|measure| &mut measure.voices)
            .flat_map(|voice| &mut voice.events)
        {
            *event = match event {
                Event::Chord(_) => note(),
                Event::Rest(_) => rest(),
            };
        }
    }
    score.parts.push(other);
    score.assign_ids();
    let (first, second) = (score.parts[0].id, score.parts[1].id);
    let mut session = opened(score, font);
    let before = json(&session);
    session.set_view(View::Part(first)).expect("a part");
    let held = |session: &Session, part: usize| {
        let measure = &session.score().parts[part].staves[0].measures[0];
        [Source::new(measure.voices[0].events[0].id())]
    };
    assert!(
        session
            .type_start(&held(&session, 1), TypeLine::Lyrics)
            .is_none()
    );
    let other = TypePlace::Syllable {
        chord: held(&session, 1)[0].id,
        verse: 1,
    };
    assert_eq!(session.type_spot(&other), None);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "a b", Leave::End);
    assert_eq!(line(&session, 1), ["a", "b"]);
    session.set_view(View::Part(second)).expect("a part");
    assert!(
        session
            .type_start(&held(&session, 1), TypeLine::Lyrics)
            .is_some()
    );
    undo_all(&mut session, 1, &before);
}

#[test]
fn typed_past_the_last_note_counts_what_is_left() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(2)]), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "a b c d ", Leave::Stay);
    assert_eq!(field.left_over, Some(2));
    assert_eq!(line(&session, 1), ["a", "b"]);
    // It stays at the last note, the cursor after what is written there.
    let last = chord(&session, 0, 1).id;
    assert_eq!((field.place().0, field.held.as_str()), (last, "b"));
    assert!(!field.selected);
    undo_all(&mut session, 1, &before);

    // Left at once, it ends.
    let mut field = Field::start(&session, 0, 0);
    field.send(&mut session, "a b c", Leave::End);
    assert!(field.ended);
    assert_eq!(field.left_over, Some(1));
    undo_all(&mut session, 1, &before);

    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "a b  c");
    assert_eq!(field.held, "bc");
    assert_eq!(line(&session, 1), ["a", "b"]);
    // What is written there has been opened, so Backspace takes it along.
    field.leave(&mut session, Leave::Join);
    assert_eq!(field.held, "abc");
    field.leave(&mut session, Leave::End);
    assert_eq!(line(&session, 1), ["abc", "."]);
    undo_all(&mut session, 4, &before);
}

#[test]
fn typed_each_piece_is_one_undo() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(3)]), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    field.types(&mut session, "a b c");
    field.leave(&mut session, Leave::End);
    assert_eq!(field.steps, 3);
    for expected in [["a", "b", "."], ["a", ".", "."], [".", ".", "."]] {
        session.undo().expect("a step");
        assert_eq!(line(&session, 1), expected);
    }
    assert_eq!(json(&session), before);
    assert!(session.undo().is_none());
}

#[test]
fn typed_other_scripts_are_not_cut() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(2)]), font);
    let before = json(&session);
    for text in [
        "Héllo",
        "e\u{301}té",
        "o'er",
        "c’est",
        "a\u{2013}b",
        "1.\u{a0}Twin",
        "1.\u{a0}さ",
        "あ\u{2013}あ",
        "か\u{3099}",
        "ｱｲｳ",
        "🎵👩‍🎤",
        "Straße,",
    ] {
        let mut field = Field::start(&session, 0, 0);
        for typed in [text.to_owned(), format!("{text} ")] {
            field.send(&mut session, &typed, Leave::Stay);
        }
        assert_eq!(line(&session, 1), [text, "."], "{text:?}");
        undo_all(&mut session, 1, &before);
    }
}

#[test]
fn typed_at_a_place_that_is_gone_ends() {
    let font = font_or_skip!();
    let session = opened(scored(vec![notes(1)]), font);
    for at in [
        TypePlace::Syllable {
            chord: Id::UNASSIGNED,
            verse: 1,
        },
        TypePlace::ChordName {
            measure: Id::UNASSIGNED,
            onset: Beats::from_integer(0),
        },
    ] {
        let typed = session
            .typed(&at, "", "a ", Leave::Stay)
            .expect("nothing to refuse");
        assert!(typed.commands.is_empty());
        assert_eq!(typed.to, None);
    }
}

#[test]
fn pasted_text_is_one_undo() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![notes(4), notes(4)]), font);
    let before = json(&session);

    let mut field = Field::start(&session, 0, 0);
    let verse = lyric_paste("Twin-kle, twin-kle,\r\nlit-tle star\n", false);
    field.send(&mut session, &verse, Leave::Stay);
    assert_eq!(
        line(&session, 1),
        [
            "Twin-", "-kle,", "twin-", "-kle,", "lit-", "-tle", "star", "."
        ]
    );
    assert_eq!(field.place().0, chord(&session, 1, 3).id);
    assert_eq!(field.steps, 1);
    undo_all(&mut session, 1, &before);
}

#[test]
fn pasted_runs_of_separators_are_one() {
    for (text, pasted) in [
        ("a  - b", "a b"),
        ("a- \n b", "a-b"),
        ("Ah___oh\t_\u{3000}so", "Ah oh so"),
        ("a\u{ff0d}\u{3000}b", "a-b"),
        ("a_-b", "a b"),
        ("\na \r\n", " a "),
        ("1.\u{a0}a\u{2013}b\u{202f}c", "1.\u{a0}a\u{2013}b\u{202f}c"),
        ("", ""),
    ] {
        assert_eq!(lyric_paste(text, false), pasted, "{text:?}");
    }
}

#[test]
fn pasted_over_the_whole_text_skips_no_note() {
    for (text, pasted) in [
        (" kle", "kle"),
        ("\r\nTwin-kle", "Twin-kle"),
        ("\u{3000}- _a b\n", "a b "),
        ("-a", "a"),
        ("\n", ""),
        ("\u{a0}a", "\u{a0}a"),
    ] {
        assert_eq!(lyric_paste(text, true), pasted, "{text:?}");
    }
}

#[test]
fn start_takes_the_first_note_of_a_tie() {
    let font = font_or_skip!();
    let mut score = scored(vec![notes(2), notes(2)]);
    tie(&mut score, &[[(0, 1), (1, 0)]]);
    // A second voice listed first, and a second staff below.
    score.parts[0].staves[0].measures[0].voices.insert(
        0,
        Voice {
            number: 2,
            events: notes(1),
        },
    );
    score.parts[0].staves.truncate(1);
    let mut lower = score.parts[0].staves[0].clone();
    lower.id = Id::UNASSIGNED;
    for measure in &mut lower.measures {
        measure.id = Id::UNASSIGNED;
        measure.voices.truncate(1);
        measure.voices[0].number = 1;
        measure.voices[0].events = notes(1);
    }
    score.parts[0].staves.push(lower);
    score.assign_ids();
    let session = opened(score, font);

    let event = |staff: usize, measure: usize, voice: usize, index: usize| {
        let measures = &session.score().parts[0].staves[staff].measures;
        match &measures[measure].voices[voice].events[index] {
            Event::Chord(chord) => chord.clone(),
            Event::Rest(_) => panic!("expected a chord"),
        }
    };
    let start = |ids: &[Id]| {
        let held: Vec<Source> = ids.iter().copied().map(Source::new).collect();
        session.type_start(&held, TypeLine::Lyrics)
    };
    let first = |chord: Id| Some(TypePlace::Syllable { chord, verse: 1 });

    let tied = event(0, 1, 0, 0);
    let origin = event(0, 0, 1, 1).id;
    assert_eq!(start(&[tied.notes[0].id]), first(origin));
    // The top staff and its lowest voice, whatever is held earlier below it.
    let all = [
        event(1, 0, 0, 0).id,
        event(0, 0, 0, 0).id,
        event(0, 1, 0, 1).notes[0].id,
    ];
    assert_eq!(start(&all), first(event(0, 1, 0, 1).id));
    assert_eq!(start(&all[..2]), first(event(0, 0, 0, 0).id));
    assert_eq!(start(&all[..1]), first(event(1, 0, 0, 0).id));
    assert_eq!(session.type_start(&[], TypeLine::ChordNames), None);

    let score = scored(vec![vec![
        sung(&[(1, "a", Single)]),
        sung(&[(1, "b", Single), (2, "c", Single)]),
    ]]);
    let session = opened(score, font_or_skip!());
    let [a, b] = [chord(&session, 0, 0), chord(&session, 0, 1)].map(|chord| chord.id);
    let syllable = |chord, index| Source::attached(chord, Attached::Lyric, index);
    let second = Some(TypePlace::Syllable { chord: b, verse: 2 });
    assert_eq!(session.type_at(syllable(b, 1), MarkRole::Lyric), second);
    assert_eq!(session.type_at(syllable(b, 2), MarkRole::Lyric), None);
    assert_eq!(session.type_at(Source::new(b), MarkRole::Notehead), None);
    assert_eq!(
        session.type_start(&[syllable(b, 1)], TypeLine::Lyrics),
        second
    );
    // With notes held too, as bars are, the first note's first verse.
    assert_eq!(
        session.type_start(&[syllable(b, 1), Source::new(a)], TypeLine::Lyrics),
        Some(TypePlace::Syllable { chord: a, verse: 1 })
    );
}

#[test]
fn start_needs_a_note() {
    let font = font_or_skip!();
    let mut graced = note();
    let Event::Chord(chord_with) = &mut graced else {
        unreachable!()
    };
    chord_with.graces.push(Grace {
        id: Id::UNASSIGNED,
        value: NoteValue::Eighth,
        slash: true,
        notes: vec![Note::new(Pitch::new(Step::D, 0, 5))],
        staff_shift: 0,
    });
    let session = opened(scored(vec![vec![rest(), graced]]), font);
    // The chord stands after the rest.
    let grace = &chord(&session, 0, 1).graces[0];
    let rest = session.score().parts[0].staves[0].measures[0].voices[0].events[0].id();
    for held in [
        vec![],
        vec![rest],
        vec![grace.id],
        vec![grace.notes[0].id],
        vec![Id::UNASSIGNED],
    ] {
        let sources: Vec<Source> = held.iter().copied().map(Source::new).collect();
        assert_eq!(session.type_start(&sources, TypeLine::Lyrics), None);
    }
}

#[test]
fn typed_lyrics_come_back_from_musicxml() {
    let font = font_or_skip!();
    let mut score = scored(vec![notes(4), notes(4)]);
    tie(&mut score, &[[(1, 0), (1, 1)]]);
    let mut session = opened(score, font);

    let mut field = Field::start(&session, 0, 0);
    field.send(
        &mut session,
        "Twin-kle lit-tle star  é\u{2013}a ",
        Leave::Stay,
    );
    let mut second = Field::at(&session, chord(&session, 0, 0).id, 2);
    second.send(&mut session, "1.\u{a0}さくら", Leave::End);
    assert_eq!(
        line(&session, 1),
        [
            "Twin-",
            "-kle",
            "lit-",
            "-tle",
            "star_",
            ".",
            ".",
            "é\u{2013}a"
        ]
    );
    assert_eq!(line(&session, 2)[..3], ["1.\u{a0}さ", "く", "ら"]);

    let xml = otofu_musicxml::write_score(session.score(), &Default::default());
    let back = otofu_musicxml::parse_score(&xml).expect("what was written reads");
    let lyrics = |score: &Score| {
        score.parts[0].staves[0]
            .measures
            .iter()
            .flat_map(|measure| &measure.voices[0].events)
            .map(|event| match event {
                Event::Chord(chord) => chord.lyrics.clone(),
                Event::Rest(_) => Vec::new(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(lyrics(&back), lyrics(session.score()));
}

/// The spot of a verse on a chord.
fn spot(session: &Session, chord: Id, verse: u8) -> TypeSpot {
    session
        .type_spot(&TypePlace::Syllable { chord, verse })
        .expect("the place is drawn")
}

/// Types one syllable and leaves the field.
fn put(session: &mut Session, chord: Id, verse: u8, text: &str) {
    let at = TypePlace::Syllable { chord, verse };
    let typed = session
        .typed(&at, "", text, Leave::End)
        .expect("lyrics take any text");
    session.apply(typed.commands).expect("the edit applies");
}

/// The page, middle and baseline of a syllable's letters as drawn.
fn inked(session: &Session, chord: Id, index: usize) -> (usize, f32, f32) {
    let source = Source::attached(chord, Attached::Lyric, index);
    let mut found = Vec::new();
    for (page, sheet) in session.layout().pages.iter().enumerate() {
        for staff in sheet.systems.iter().flat_map(|system| &system.staves) {
            for mark in &staff.marks {
                // A hyphen is centred or ends at its place.
                if let MarkKind::Text(text) = &mark.kind
                    && mark.source == Some(source)
                    && text.align == TextAlign::Start
                {
                    let width = NominalText.width(&text.content, false, false) * text.size;
                    let middle = text.position.x + width * 0.5;
                    found.push((page, middle, text.position.y));
                }
            }
        }
    }
    assert_eq!(found.len(), 1, "drawn once");
    found[0]
}

/// The first staff of the first system.
fn top_staff(session: &Session) -> &StaffLayout {
    &session.layout().pages[0].systems[0].staves[0]
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn spot_is_the_ink_of_a_syllable() {
    let font = font_or_skip!();
    // A hyphen and a held line carry their syllable's source too. The line
    // needs a note after "star" to run to.
    let mut score = scored(vec![
        vec![
            sung(&[(1, "Twin", Begin)]),
            sung(&[(1, "kle", Middle)]),
            sung(&[(1, "y", End)]),
            sung(&[(1, "star", Single)]),
        ],
        notes(1),
    ]);
    let Event::Chord(last) = &mut score.parts[0].staves[0].measures[0].voices[0].events[3] else {
        unreachable!()
    };
    last.lyrics[0].extend = true;
    last.notes.push(Note::new(Pitch::new(Step::E, 0, 5)));
    let mut session = opened(score, font);

    let held = Source::attached(chord(&session, 0, 3).id, Attached::Lyric, 0);
    assert!(
        top_staff(&session)
            .marks
            .iter()
            .any(|mark| mark.source == Some(held) && matches!(mark.kind, MarkKind::Line(_))),
        "the line is drawn"
    );
    for index in [0, 3] {
        let held = chord(&session, 0, index);
        let (id, text) = (held.id, held.lyrics[0].text.clone());
        let owner = held.notes.last().expect("a note").id;
        let found = spot(&session, id, 1);
        let (page, middle, baseline) = inked(&session, id, 0);
        assert_eq!(found.page, page);
        assert!(close(found.x, middle), "{} against {middle}", found.x);
        assert!(close(found.baseline, baseline));
        assert_eq!(found.size, session.options().lyrics.size);
        assert_eq!(found.align, TextAlign::Center);
        assert_eq!(found.text, text);
        assert_eq!(found.ink, Some(Source::attached(id, Attached::Lyric, 0)));
        assert_eq!(found.owner, owner);
    }

    // As the pages are now.
    let first = chord(&session, 0, 0).id;
    put(&mut session, first, 1, "Twinkling");
    let found = spot(&session, first, 1);
    assert_eq!(found.text, "Twinkling");
    assert!(close(found.x, inked(&session, first, 0).1));

    // A syllable justified to an edge is anchored by it.
    let mut score = twinkley();
    let Event::Chord(left) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!()
    };
    left.lyrics[0].align = LyricAlign::Left;
    let session = opened(score, font_or_skip!());
    let found = spot(&session, chord(&session, 0, 0).id, 1);
    assert_eq!(found.align, TextAlign::Start);
    let width = NominalText.width("Twin", false, false) * found.size;
    let (_, middle, _) = inked(&session, chord(&session, 0, 0).id, 0);
    assert!(close(found.x, middle - width * 0.5));
}

#[test]
fn spot_of_the_next_note_is_on_the_same_row() {
    let font = font_or_skip!();
    let score = scored(vec![vec![sung(&[(1, "Twin", Single)]), note()]]);
    let mut session = opened(score, font);
    let second = chord(&session, 0, 1).id;

    let forecast = spot(&session, second, 1);
    assert_eq!(forecast.text, "");
    assert_eq!(forecast.ink, None);
    // Narrow enough to leave the bar spaced as it was.
    put(&mut session, second, 1, "a");
    let (_, middle, baseline) = inked(&session, second, 0);
    assert!(close(forecast.x, middle), "{} against {middle}", forecast.x);
    assert!(close(forecast.baseline, baseline));
}

#[test]
fn spot_of_a_second_verse_is_a_row_lower() {
    let font = font_or_skip!();
    let mut session = opened(twinkley(), font);
    let first = chord(&session, 0, 0).id;
    let above = spot(&session, first, 1).baseline;

    let forecast = spot(&session, first, 2);
    assert!(close(
        forecast.baseline,
        above + session.options().lyrics.verse_gap
    ));
    put(&mut session, first, 2, "How");
    assert!(close(forecast.baseline, inked(&session, first, 1).2));

    // A verse before all others takes the first one's row.
    let score = scored(vec![vec![sung(&[(2, "How", Single)]), note()]]);
    let mut session = opened(score, font_or_skip!());
    let second = chord(&session, 0, 1).id;
    let row = spot(&session, chord(&session, 0, 0).id, 2).baseline;
    let forecast = spot(&session, second, 1);
    assert!(close(forecast.baseline, row));
    put(&mut session, second, 1, "a");
    assert!(close(forecast.baseline, inked(&session, second, 0).2));
}

#[test]
fn spot_at_a_fixed_depth() {
    let font = font_or_skip!();
    let mut options = EngraveOptions::default();
    options.lyrics.verse_baselines = vec![9.0, 11.5];
    let mut session = Session::open(
        Document::new(scored(vec![notes(2)]), options),
        font,
        Box::new(NominalText),
    );
    let first = chord(&session, 0, 0).id;

    for (verse, depth) in [(1, 9.0), (2, 11.5)] {
        let forecast = spot(&session, first, verse);
        assert!(close(forecast.baseline, top_staff(&session).top + depth));
    }
    let forecast = spot(&session, first, 1);
    put(&mut session, first, 1, "a");
    assert!(close(forecast.baseline, inked(&session, first, 0).2));
}

#[test]
fn spot_at_a_fixed_depth_goes_down_with_the_verses_above() {
    let font = font_or_skip!();
    let mut options = EngraveOptions::default();
    options.lyrics.verse_baselines = vec![9.0, 11.5];
    let low = Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 3),
        Duration::new(NoteValue::Quarter),
    ));
    let mut session = Session::open(
        Document::new(scored(vec![vec![low]]), options),
        font,
        Box::new(NominalText),
    );
    let first = chord(&session, 0, 0).id;
    put(&mut session, first, 1, "a");
    let pushed = inked(&session, first, 0).2 - top_staff(&session).top;
    assert!(pushed > 9.5, "premise: {pushed}");

    let forecast = spot(&session, first, 2);
    put(&mut session, first, 2, "b");
    assert!(close(forecast.baseline, inked(&session, first, 1).2));
}

#[test]
fn spot_on_a_bare_staff_is_below_the_notes() {
    let font = font_or_skip!();
    let low = || {
        Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Quarter),
        ))
    };
    let mut score = scored(vec![vec![low(), low()]]);
    let Event::Chord(first) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!()
    };
    // A dynamic goes above once the staff is sung on, so its row does not count.
    first.directions.push(Direction {
        kind: DirectionKind::Dynamic("f".into()),
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    score.assign_ids();
    let mut session = opened(score, font);
    let first = chord(&session, 0, 0).id;

    let forecast = spot(&session, first, 1);
    // Middle C hangs a ledger line below the staff.
    assert!(forecast.baseline > top_staff(&session).top + 5.0 + session.options().lyrics.gap);
    put(&mut session, first, 1, "a");
    let (_, _, baseline) = inked(&session, first, 0);
    assert!(
        close(forecast.baseline, baseline),
        "{} against {baseline}",
        forecast.baseline
    );
}

/// [`NominalText`] that also holds one family.
struct Holding;

impl TextMetrics for Holding {
    fn width(&self, text: &str, italic: bool, bold: bool) -> f32 {
        NominalText.width(text, italic, bold)
    }

    fn descent(&self) -> f32 {
        NominalText.descent()
    }

    fn has_family(&self, family: &str) -> bool {
        family == "Held"
    }
}

#[test]
fn spot_names_the_page_and_family() {
    let font = font_or_skip!();
    let mut options = EngraveOptions::default();
    options.lyrics.family = Some("Held".into());
    let score = scored((0..200).map(|_| notes(4)).collect());
    let session = Session::open(Document::new(score, options), font, Box::new(Holding));
    assert!(session.layout().pages.len() > 1);
    let first = chord(&session, 0, 0).id;
    let last = chord(&session, 199, 0).id;

    assert_eq!(spot(&session, first, 1).page, 0);
    let found = spot(&session, last, 1);
    assert_eq!(found.page, session.layout().pages.len() - 1);
    assert_eq!(found.family.as_deref(), Some("Held"));

    // A family the faces do not hold is not named.
    let mut options = EngraveOptions::default();
    options.lyrics.family = Some("Absent".into());
    let score = scored(vec![notes(1)]);
    let session = Session::open(
        Document::new(score, options),
        font_or_skip!(),
        Box::new(Holding),
    );
    assert_eq!(spot(&session, chord(&session, 0, 0).id, 1).family, None);

    // Nor is a chord that is gone.
    assert!(
        session
            .type_spot(&TypePlace::Syllable {
                chord: Id::UNASSIGNED,
                verse: 1
            })
            .is_none()
    );
}

/// Applies a batch that takes notes out, and checks that no chord is sent its
/// lyrics twice, nor after it is gone.
fn send(session: &mut Session, commands: Vec<Command>) {
    let mut sent = HashSet::new();
    for command in &commands {
        if let Command::SetLyrics { chord, .. } = command {
            assert!(sent.insert(*chord), "two lists for one chord");
        }
    }
    session.apply(commands).expect("the batch applies");
    for chord in sent {
        assert!(
            session.score().locate(chord).is_some(),
            "lyrics for a chord that is gone"
        );
    }
}

fn delete_notes(session: &mut Session, chords: &[Id]) {
    let notes: Vec<Id> = chords
        .iter()
        .flat_map(|&chord| &chord_of(session, chord).notes)
        .map(|note| note.id)
        .collect();
    let commands = session.deletion(&notes).expect("the notes can go");
    send(session, commands);
}

#[test]
fn gone_with_its_note_leaves_no_hyphen() {
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![vec![
            sung(&[(1, "Twin", Begin)]),
            sung(&[(1, "kle", End)]),
            sung(&[(1, "star", Single)]),
        ]]),
        font,
    );
    let before = json(&session);
    let kle = chord(&session, 0, 1).id;
    delete_notes(&mut session, &[kle]);
    assert_eq!(verse(&session, 1), [("Twin", Single), ("star", Single)]);
    session.undo().expect("one step");
    assert_eq!(json(&session), before);
    assert!(!session.can_undo());

    // Several notes of a word at once, and every verse of each, over a barline.
    let mut score = scored(vec![
        vec![
            sung(&[(1, "Twin", Begin), (2, "How", Single)]),
            sung(&[(1, "kle", Middle), (2, "I", Single)]),
        ],
        vec![
            sung(&[(1, "y", End), (2, "won", Begin)]),
            sung(&[(1, "star", Single), (2, "der", End)]),
        ],
    ]);
    // A tie elsewhere, so that the ties are looked after as well.
    score.parts[0].staves[0].measures[1].voices[0]
        .events
        .extend([note(), note()]);
    score.assign_ids();
    tie(&mut score, &[[(1, 2), (1, 3)]]);
    let font = font_or_skip!();
    let mut session = opened(score, font);
    let gone = [chord(&session, 0, 1).id, chord(&session, 1, 0).id];
    delete_notes(&mut session, &gone);
    assert_eq!(verse(&session, 1), [("Twin", Single), ("star", Single)]);
    assert_eq!(
        verse(&session, 2),
        [("How", Single), ("der", Single)],
        "the other verse is mended too"
    );

    // A hyphen stays where one stood on both sides of what went.
    let font = font_or_skip!();
    let mut session = opened(twinkley(), font);
    let kle = chord(&session, 0, 1).id;
    let notes = [chord(&session, 0, 1).notes[0].id];
    let commands = session.deletion(&notes).expect("the note can go");
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, Command::SetLyrics { .. })),
        "the neighbours of {kle:?} stay as they are"
    );
    send(&mut session, commands);
    assert_eq!(
        verse(&session, 1),
        [("Twin", Begin), ("y", End), ("star", Single)]
    );

    // A whole bar cleared, with the word running into both sides of it.
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![
            vec![sung(&[(1, "Hal", Begin)])],
            vec![sung(&[(1, "le", Middle)]), sung(&[(1, "lu", End)])],
            vec![sung(&[(1, "jah", Single)])],
        ]),
        font,
    );
    let gone = [chord(&session, 1, 0).id, chord(&session, 1, 1).id];
    delete_notes(&mut session, &gone);
    assert_eq!(verse(&session, 1), [("Hal", Single), ("jah", Single)]);
}

#[test]
fn gone_with_its_note_by_a_rest_or_an_overwrite() {
    let font = font_or_skip!();
    let word = || {
        scored(vec![vec![
            sung(&[(1, "Twin", Begin)]),
            sung(&[(1, "kle", End)]),
            sung(&[(1, "star", Single)]),
        ]])
    };
    let left = [("Twin", Single), ("star", Single)];

    let mut session = opened(word(), font);
    let before = json(&session);
    let kle = chord(&session, 0, 1).id;
    let commands = session.rest_toggle(&[kle]).expect("a rest");
    send(&mut session, commands);
    assert_eq!(verse(&session, 1), left);
    // Back to a note, which has nothing to sing.
    let rest = session.score().parts[0].staves[0].measures[0].voices[0].events[1].id();
    let commands = session.rest_toggle(&[rest]).expect("a note");
    send(&mut session, commands);
    assert!(chord(&session, 0, 1).lyrics.is_empty());
    assert_eq!(verse(&session, 1), left);
    session.undo().expect("the note");
    session.undo().expect("the rest");
    assert_eq!(json(&session), before);

    let font = font_or_skip!();
    let mut session = opened(word(), font);
    let onset = Beats::new(1, 4);
    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: 4,
        before: onset,
        after: onset,
        across: 0.0,
    };
    let entry = session
        .entry(spot, None, note(), EntryMode::Overwrite)
        .expect("the entry is taken");
    send(&mut session, entry.commands);
    assert!(session.score().locate(kle).is_none());
    assert_eq!(verse(&session, 1), left);
    session.undo().expect("one step");
    assert_eq!(json(&session), before);
}

#[test]
fn gone_with_its_note_not_when_it_is_only_pushed() {
    // Bars with room to push within, to split over a barline, and to push
    // into a bar that is not there yet.
    let half = |mut event: Event| {
        if let Event::Chord(chord) = &mut event {
            chord.duration = Duration::new(NoteValue::Half);
        }
        event
    };
    // Each with whether something ends up in a second bar.
    let cases = [
        (
            vec![vec![
                sung(&[(1, "Twin", Begin)]),
                sung(&[(1, "kle", Middle)]),
                sung(&[(1, "y", End)]),
                rest(),
            ]],
            false,
        ),
        (
            vec![
                vec![
                    sung(&[(1, "Twin", Begin)]),
                    sung(&[(1, "kle", Middle)]),
                    half(sung(&[(1, "y", End)])),
                ],
                vec![rest()],
            ],
            true,
        ),
        (
            vec![vec![
                sung(&[(1, "Twin", Begin)]),
                sung(&[(1, "kle", Middle)]),
                note(),
                sung(&[(1, "y", End)]),
            ]],
            true,
        ),
    ];
    for (bars, over) in cases {
        let font = font_or_skip!();
        let mut session = opened(scored(bars), font);
        let chords: Vec<Id> = session.score().parts[0].staves[0].measures[0].voices[0]
            .events
            .iter()
            .filter(|event| matches!(event, Event::Chord(_)))
            .map(Event::id)
            .collect();
        let start = Spot {
            part: 0,
            staff: 0,
            measure: 0,
            position: 4,
            before: Beats::default(),
            after: Beats::default(),
            across: 0.0,
        };
        let entry = session
            .entry(start, None, note(), EntryMode::Insert)
            .expect("the entry is taken");
        assert!(
            !entry
                .commands
                .iter()
                .any(|command| matches!(command, Command::SetLyrics { .. })),
            "nothing went"
        );
        send(&mut session, entry.commands);
        assert!(
            chords
                .iter()
                .all(|&id| session.score().locate(id).is_some())
        );
        let second = session.score().parts[0].staves[0].measures.get(1);
        assert_eq!(
            second.is_some_and(|bar| bar.voices[0]
                .events
                .iter()
                .any(|event| matches!(event, Event::Chord(_)))),
            over
        );
        assert_eq!(
            verse(&session, 1),
            [("Twin", Begin), ("kle", Middle), ("y", End)]
        );
    }
}
