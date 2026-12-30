//! Giving a note a length and moving what follows it.
//!
//! The scores are written and read back as one token an event: a pitch with its
//! octave, `!` where the sign is printed, the value, dots, and `~` where it is
//! tied on. `r` is a rest, `s` one that is not drawn, `w` a whole-bar rest.

use otofu_document::{Document, lint};
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Articulation, Barline, Beats, Blank, BreathShape, Chord, Clef, Command, Direction,
    DirectionKind, Duration, Event, Fermata, GlissandoLine, Hairpin, Harmony, Id, Key, Lyric,
    LyricAlign, Note, NotePlacement, NoteValue, Pitch, Rest, Score, Spanner, SpannerKind, Step,
    Syllabic, TimeSignature, Transpose, TupletRatio, Voice, VoiceRef,
};
use otofu_session::{
    BarAt, BarRange, EntryMode, KeyEntry, KeyEvent, LengthKey, LengthRefusal, LengthStep, Lengths,
    Moved, Pressed, Session, With,
};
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

const VALUES: [(NoteValue, &str); 6] = [
    (NoteValue::Whole, "1"),
    (NoteValue::Half, "2"),
    (NoteValue::Quarter, "4"),
    (NoteValue::Eighth, "8"),
    (NoteValue::Sixteenth, "16"),
    (NoteValue::ThirtySecond, "32"),
];

const STEPS: [(Step, char); 7] = [
    (Step::C, 'C'),
    (Step::D, 'D'),
    (Step::E, 'E'),
    (Step::F, 'F'),
    (Step::G, 'G'),
    (Step::A, 'A'),
    (Step::B, 'B'),
];

/// A value as a digit key gives it, with a dot for `4.`.
fn value(written: &str) -> Duration {
    let dots = written.len() - written.trim_end_matches('.').len();
    let (value, _) = VALUES
        .into_iter()
        .find(|(_, name)| *name == written.trim_end_matches('.'))
        .expect("a known value");
    Duration::dotted(value, dots as u8)
}

/// One event of a token, and whether it is tied on.
fn event(token: &str) -> (Event, bool) {
    let tied = token.ends_with('~');
    let (head, length) = token
        .trim_end_matches('~')
        .split_once(':')
        .expect("a value");
    let duration = match length {
        "w" => Duration::Measure,
        length => value(length),
    };
    let event = match head {
        "r" => Event::Rest(Rest::new(duration)),
        "s" => Event::Rest(Rest::spacer(duration)),
        pitch => {
            let printed = pitch.ends_with('!');
            let pitch = pitch.trim_end_matches('!');
            let mut letters = pitch.chars();
            let name = letters.next().expect("a step");
            let (step, _) = STEPS
                .into_iter()
                .find(|(_, held)| *held == name)
                .expect("a known step");
            let rest: String = letters.collect();
            let alter = match rest.chars().next() {
                Some('#') => 1,
                Some('b') => -1,
                _ => 0,
            };
            let octave = rest.trim_start_matches(['#', 'b']).parse().expect("octave");
            let mut chord = Chord::single(Pitch::new(step, alter, octave), duration);
            if printed {
                chord.notes[0].accidental = Some(match alter {
                    1 => Accidental::Sharp,
                    -1 => Accidental::Flat,
                    _ => Accidental::Natural,
                });
            }
            Event::Chord(chord)
        }
    };
    (event, tied)
}

/// Fills a voice of a staff from tokens, `|` between bars, adding the ties.
fn fill(score: &mut Score, staff: usize, number: u8, written: &str) {
    let mut ties = Vec::new();
    for (bar, held) in written.split('|').enumerate() {
        let events: Vec<(Event, bool)> = held.split_whitespace().map(event).collect();
        if events.is_empty() {
            continue;
        }
        ties.extend(events.iter().map(|(_, tied)| *tied));
        let voices = &mut score.parts[0].staves[staff].measures[bar].voices;
        let events = events.into_iter().map(|(event, _)| event).collect();
        match voices.iter_mut().find(|voice| voice.number == number) {
            Some(voice) => voice.events = events,
            None => {
                let mut voice = Voice::new(number);
                voice.events = events;
                voices.push(voice);
            }
        }
    }
    score.assign_ids();
    let notes: Vec<Option<Id>> = score.parts[0].staves[staff]
        .measures
        .iter()
        .enumerate()
        .filter(|(bar, _)| {
            written
                .split('|')
                .nth(*bar)
                .is_some_and(|held| !held.trim().is_empty())
        })
        .flat_map(|(_, measure)| measure.voices.iter().filter(|v| v.number == number))
        .flat_map(|voice| &voice.events)
        .map(|event| match event {
            Event::Chord(chord) => Some(chord.notes[0].id),
            Event::Rest(_) => None,
        })
        .collect();
    for (at, tied) in ties.into_iter().enumerate() {
        if tied {
            let (from, to) = (notes[at].expect("a note"), notes[at + 1].expect("a note"));
            let id = score.unminted().next().expect("an id");
            score.parts[0].spanners.push(Spanner {
                id,
                ..Spanner::new(SpannerKind::Tie, from, to)
            });
        }
    }
}

/// A treble staff of `time` in C for each of `staves`, with as many bars as the
/// first has.
fn scored(time: (u8, u8), staves: &[&str]) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE; staves.len()],
        time: TimeSignature::new(time.0, time.1),
        measures: staves[0].split('|').count() as u32,
        ..Blank::default()
    });
    for (staff, written) in staves.iter().enumerate() {
        fill(&mut score, staff, 1, written);
    }
    score
}

/// Four-four, one staff.
fn common(written: &str) -> Score {
    scored((4, 4), &[written])
}

fn open(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

fn token(score: &Score, event: &Event) -> String {
    let tied = |id: Id| {
        score.parts[0]
            .spanners
            .iter()
            .any(|spanner| spanner.kind == SpannerKind::Tie && spanner.from == id)
    };
    let written = |duration: Duration| match duration {
        Duration::Written { value, dots, .. } => {
            let (_, name) = VALUES
                .into_iter()
                .find(|(held, _)| *held == value)
                .expect("a value the tests use");
            format!("{name}{}", ".".repeat(dots.into()))
        }
        Duration::Measure => "w".to_owned(),
        other => format!("{other:?}"),
    };
    match event {
        Event::Rest(rest) => {
            let kind = if rest.visible { "r" } else { "s" };
            format!("{kind}:{}", written(rest.duration))
        }
        Event::Chord(chord) => {
            let note = &chord.notes[0];
            let pitch = note.pitch().expect("pitched");
            let (_, name) = STEPS
                .into_iter()
                .find(|(step, _)| *step == pitch.step)
                .expect("a step");
            let alter = match pitch.alter_quarters {
                2 => "#",
                -2 => "b",
                _ => "",
            };
            let printed = if note.accidental.is_some() { "!" } else { "" };
            let tie = if tied(note.id) { "~" } else { "" };
            format!(
                "{name}{alter}{}{printed}:{}{tie}",
                pitch.octave,
                written(chord.duration)
            )
        }
    }
}

/// A voice of a staff, `|` between bars; `-` for a bar without it.
fn voice(session: &Session, staff: usize, number: u8) -> String {
    let score = session.score();
    score.parts[0].staves[staff]
        .measures
        .iter()
        .map(
            |measure| match measure.voices.iter().find(|voice| voice.number == number) {
                Some(voice) => voice
                    .events
                    .iter()
                    .map(|event| token(score, event))
                    .collect::<Vec<_>>()
                    .join(" "),
                None => "-".to_owned(),
            },
        )
        .collect::<Vec<_>>()
        .join(" | ")
}

fn read(session: &Session) -> String {
    voice(session, 0, 1)
}

/// The id of the event at `index` of a bar of a voice: of its first note, or of
/// the rest.
fn id(session: &Session, staff: usize, bar: usize, number: u8, index: usize) -> Id {
    let voices = &session.score().parts[0].staves[staff].measures[bar].voices;
    let voice = voices.iter().find(|voice| voice.number == number);
    match &voice.expect("the voice").events[index] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(rest) => rest.id,
    }
}

fn at(session: &Session, bar: usize, index: usize) -> Id {
    id(session, 0, bar, 1, index)
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is writable")
}

/// How long each bar lasts: its longest voice on any staff but a lone whole-bar
/// rest, or else its metre.
fn bar_lengths(score: &Score) -> Vec<Beats> {
    let mut times: Vec<TimeSignature> = Vec::new();
    (0..score.measure_count())
        .map(|at| {
            let mut longest = Beats::default();
            let mut metre = Beats::default();
            let staves = score.parts.iter().flat_map(|part| &part.staves);
            for (staff, held) in staves.enumerate() {
                if times.len() <= staff {
                    times.push(TimeSignature::new(4, 4));
                }
                if let Some(stated) = &held.measures[at].attributes.time {
                    times[staff] = stated.clone();
                }
                metre = metre.max(times[staff].measure_length());
                for voice in &held.measures[at].voices {
                    if !matches!(voice.events.as_slice(), [Event::Rest(rest)] if rest.duration == Duration::Measure)
                    {
                        longest = longest.max(voice.length(&times[staff]));
                    }
                }
            }
            if longest > Beats::default() {
                longest
            } else {
                metre
            }
        })
        .collect()
}

/// Gives the unit of `unit` a length, and checks what every change has to keep:
/// each bar is as long as it was, ids are unique after the change, its undo and
/// its redo, and one undo restores the score.
fn relength(session: &mut Session, unit: Id, written: &str, last: Option<Id>) -> Moved {
    let before = json(session);
    let lengths = bar_lengths(session.score());
    let moved = session
        .relength(&[unit], value(written), last)
        .expect("there is room");
    assert_eq!(json(session), before, "planning leaves the score alone");
    if moved.commands.is_empty() {
        return moved;
    }
    session
        .apply(moved.commands.clone())
        .expect("the batch applies");
    assert_eq!(lint(session.score()), Vec::new());
    assert_eq!(bar_lengths(session.score())[..lengths.len()], lengths);
    let after = json(session);
    session.undo().expect("one step undoes it");
    assert_eq!(json(session), before);
    assert_eq!(lint(session.score()), Vec::new());
    session.redo().expect("and one redoes it");
    assert_eq!(json(session), after);
    assert_eq!(lint(session.score()), Vec::new());
    moved
}

fn refused(session: &mut Session, unit: Id, written: &str, last: Option<Id>) -> LengthRefusal {
    let before = json(session);
    let refusal = session
        .relength(&[unit], value(written), last)
        .expect_err("the change is refused");
    assert_eq!(json(session), before);
    refusal
}

/// The same music, ids aside.
fn same(session: &Session, score: &Score) {
    assert_eq!(session.score(), score);
}

#[test]
fn move_up_and_back_restores_the_score() {
    let score = scored(
        (6, 8),
        &["C4:8 D4:8 E4:8 F4:8 G4:8 A4:8 | B4:8 C5:8 D5:8 E5:8 F5:8 G5:8 |"],
    );
    let mut session = open(score.clone(), font_or_skip!());
    let first = at(&session, 0, 0);

    let moved = relength(&mut session, first, "4", None);
    assert_eq!(
        read(&session),
        "C4:4 D4:8 E4:8 F4:8 G4:8 | A4:8 B4:8 C5:8 D5:8 E5:8 F5:8 | G5:8 r:8 r:4 r:4"
    );
    let moved = relength(&mut session, moved.unit[0], "8", moved.last);
    assert!(!moved.commands.is_empty());
    same(&session, &score);
}

#[test]
fn move_cuts_a_note_at_a_barline_and_ties_it() {
    let score = common("C4:4 D4:4 E4:4 F4:4 | G4:4 r:4 r:2 |");
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let cut = at(&session, 0, 3);

    let moved = relength(&mut session, first, "4.", None);

    assert_eq!(
        read(&session),
        "C4:4. D4:4 E4:4 F4:8~ | F4:8 G4:4 r:8 r:2 | r:w"
    );
    assert_eq!(at(&session, 0, 3), cut, "the first piece keeps its ids");
    assert_eq!(
        moved.last,
        session.score().parts[0].staves[0].measures[1].voices[0]
            .events
            .get(1)
            .map(Event::id)
    );
    assert_eq!(moved.unit, [first]);
}

#[test]
fn move_joins_the_pieces_again() {
    let score = common("C4:4. D4:4 E4:4 F4:8~ | F4:8 G4:4 r:8 r:2 |");
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let head = at(&session, 0, 3);

    relength(&mut session, first, "4", None);

    assert_eq!(read(&session), "C4:4 D4:4 E4:4 F4:4 | G4:4 r:4 r:2 | r:w");
    assert_eq!(at(&session, 0, 3), head);
    assert!(session.score().parts[0].spanners.is_empty());

    // A unit named by its first piece is both pieces.
    let score = common("C4:4 D4:4 E4:4 F4:4~ | F4:4 G4:4 r:2 |");
    let mut session = open(score, font_or_skip!());
    let tied = at(&session, 0, 3);
    let moved = relength(&mut session, tied, "4", None);
    assert_eq!(read(&session), "C4:4 D4:4 E4:4 F4:4 | G4:4 r:4 r:2 | r:w");
    assert_eq!(moved.unit, [tied]);
}

#[test]
fn move_takes_rests_between_notes_along() {
    let score = common("C4:4 D4:4 E4:4 r:4 | r:4 F4:4 r:2 |");
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);

    relength(&mut session, first, "2", None);

    // The two rests are one silence, written anew where it comes to stand.
    assert_eq!(read(&session), "C4:2 D4:4 E4:4 | r:2 F4:4 r:4 | r:w");
}

#[test]
fn move_stops_at_the_next_empty_bar() {
    let score = common("C4:4 D4:4 E4:4 F4:4 | | G4:4 A4:4 B4:4 C5:4");
    let mut session = open(score.clone(), font_or_skip!());
    let first = at(&session, 0, 0);

    let moved = relength(&mut session, first, "2", None);

    assert_eq!(
        read(&session),
        "C4:2 D4:4 E4:4 | F4:4 r:4 r:2 | G4:4 A4:4 B4:4 C5:4"
    );
    let after = &session.score().parts[0].staves[0].measures[2];
    assert_eq!(*after, score.parts[0].staves[0].measures[2]);
    assert_eq!(
        moved.last,
        Some(session.score().parts[0].staves[0].measures[1].voices[0].events[0].id())
    );
}

#[test]
fn move_keeps_its_end_in_a_filled_gap() {
    let score = common("C4:4 D4:4 E4:4 F4:4 | | G4:4 A4:4 B4:4 C5:4");
    let mut session = open(score.clone(), font_or_skip!());
    let first = at(&session, 0, 0);
    let second = at(&session, 0, 1);
    let moved = relength(&mut session, first, "2", None);
    let moved = relength(&mut session, second, "1", moved.last);
    assert_eq!(
        read(&session),
        "C4:2 D4:2~ | D4:2 E4:4 F4:4 | G4:4 A4:4 B4:4 C5:4"
    );

    // The end that was kept leaves the music after the gap where it is.
    let shortened = relength(&mut session, first, "4", moved.last);
    assert_eq!(
        read(&session),
        "C4:4 D4:4~ D4:2~ | D4:4 E4:4 F4:4 r:4 | G4:4 A4:4 B4:4 C5:4"
    );
    let after = &session.score().parts[0].staves[0].measures[2];
    assert_eq!(*after, score.parts[0].staves[0].measures[2]);

    // Without it, that music follows with no empty bar and moves along, the
    // rest before it too.
    let moved = relength(&mut session, first, "8", None);
    assert!(!moved.commands.is_empty());
    assert_eq!(
        read(&session),
        "C4:8 D4:8~ D4:4~ D4:2~ | D4:8 E4:4 F4:4 r:8 r:8 G4:8~ | G4:8 A4:4 B4:4 C5:4 r:8"
    );
    assert!(shortened.last.is_some());
}

#[test]
fn move_without_room_before_later_music_is_refused() {
    let score = common("C4:4 D4:4 E4:4 F4:4 | | G4:1");
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let second = at(&session, 0, 1);
    // The bar takes three quarters more of the music, not five.
    assert_eq!(
        refused(&mut session, first, "1.", None),
        LengthRefusal::NoRoom
    );
    let moved = relength(&mut session, first, "1", None);

    // Three quarters of the empty bar are used, and the key asks for three more.
    assert_eq!(
        refused(&mut session, second, "1", moved.last),
        LengthRefusal::NoRoom
    );
    // The last quarter of it still takes one.
    relength(&mut session, second, "2", moved.last);
    assert_eq!(read(&session), "C4:1 | D4:2 E4:4 F4:4 | G4:1");
    assert_eq!(
        refused(&mut session, second, "2.", moved.last),
        LengthRefusal::NoRoom
    );
}

#[test]
fn move_adds_bars_on_every_staff_at_the_end() {
    let score = scored((4, 4), &["C4:4 D4:4 E4:4 F4:4", "C3:1"]);
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let second = at(&session, 0, 1);

    relength(&mut session, first, "1", None);
    assert_eq!(read(&session), "C4:1 | D4:4 E4:4 F4:4 r:4");
    assert_eq!(voice(&session, 1, 1), "C3:1 | r:w");
    let barlines: Vec<Barline> = session.score().parts[0].staves[1]
        .measures
        .iter()
        .map(|bar| bar.right_barline)
        .collect();
    assert_eq!(barlines, [Barline::Regular, Barline::Final]);

    // Bars added stay when the music gets shorter.
    relength(&mut session, first, "4", None);
    assert_eq!(read(&session), "C4:4 D4:4 E4:4 F4:4 | r:w");
    // Two bars at once.
    relength(&mut session, first, "1", None);
    relength(&mut session, second, "1", None);
    let moved = relength(&mut session, first, "1.", None);
    assert!(!moved.commands.is_empty());
    assert_eq!(read(&session), "C4:1~ | C4:2 D4:2~ | D4:2 E4:4 F4:4");
    assert_eq!(voice(&session, 1, 1), "C3:1 | r:w | r:w");
}

#[test]
fn move_goes_through_bars_of_another_metre() {
    let mut score = common("C4:4 D4:4 E4:4 F4:4 | G4:4 A4:4 B4:4 | C5:4 D5:4 |");
    let bars = &mut score.parts[0].staves[0].measures;
    bars[1].attributes.time = Some(TimeSignature::new(3, 4));
    bars[2].attributes.time = Some(TimeSignature::new(2, 4));
    let mut session = open(score.clone(), font_or_skip!());
    let first = at(&session, 0, 0);

    let moved = relength(&mut session, first, "2", None);

    assert_eq!(
        read(&session),
        "C4:2 D4:4 E4:4 | F4:4 G4:4 A4:4 | B4:4 C5:4 | D5:4 r:4"
    );
    relength(&mut session, moved.unit[0], "4", moved.last);
    same(&session, &score);
}

#[test]
fn move_keeps_a_pickup_short() {
    let mut score = common("D4:4 | C4:4 E4:4 F4:4 G4:4 |");
    score.parts[0].staves[0].measures[0].number = 0;
    let mut session = open(score.clone(), font_or_skip!());
    let first = at(&session, 0, 0);

    let moved = relength(&mut session, first, "2", None);

    assert_eq!(read(&session), "D4:4~ | D4:4 C4:4 E4:4 F4:4 | G4:4 r:4 r:2");
    relength(&mut session, moved.unit[0], "4", moved.last);
    same(&session, &score);
}

#[test]
fn move_over_a_key_change_writes_the_signs() {
    let mut score = common("C4:4 C4:4 F#4!:4 F4!:4 | F#4:4 F#4:4 r:2 |");
    score.parts[0].staves[0].measures[1].attributes.key = Some(Key::Fifths(1));
    let mut session = open(score.clone(), font_or_skip!());
    let first = at(&session, 0, 0);

    let moved = relength(&mut session, first, "2", None);

    // The natural goes where the key says sharp, so it still has to be printed.
    assert_eq!(
        read(&session),
        "C4:2 C4:4 F#4!:4 | F4!:4 F#4!:4 F#4:4 r:4 | r:w"
    );
    relength(&mut session, moved.unit[0], "4", moved.last);
    same(&session, &score);

    // A sign the new key states is printed no longer, and comes back.
    let moved = relength(&mut session, first, "2.", None);
    assert_eq!(
        read(&session),
        "C4:2. C4:4 | F#4:4 F4!:4 F#4!:4 F#4:4 | r:w"
    );
    relength(&mut session, moved.unit[0], "4", moved.last);
    same(&session, &score);
}

#[test]
fn move_over_a_repeat_leaves_the_repeat() {
    let mut score = common("C4:4 D4:4 E4:4 F4:4 | G4:4 r:4 r:2 |");
    let bars = &mut score.parts[0].staves[0].measures;
    bars[0].right_barline = Barline::RepeatEnd;
    bars[1].left_barline = Some(Barline::RepeatStart);
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);

    relength(&mut session, first, "2", None);

    assert_eq!(read(&session), "C4:2 D4:4 E4:4 | F4:4 G4:4 r:2 | r:w");
    let bars = &session.score().parts[0].staves[0].measures;
    assert_eq!(bars[0].right_barline, Barline::RepeatEnd);
    assert_eq!(bars[1].left_barline, Some(Barline::RepeatStart));
}

fn mark(kind: DirectionKind) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }
}

fn chord_at(score: &Score, bar: usize, index: usize) -> &Chord {
    match &score.parts[0].staves[0].measures[bar].voices[0].events[index] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("a chord was expected"),
    }
}

fn chord_at_mut(score: &mut Score, bar: usize, index: usize) -> &mut Chord {
    match &mut score.parts[0].staves[0].measures[bar].voices[0].events[index] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("a chord was expected"),
    }
}

fn curve(score: &mut Score, kind: SpannerKind, from: Id, to: Id) {
    let id = score.unminted().next().expect("an id");
    score.parts[0].spanners.push(Spanner {
        id,
        ..Spanner::new(kind, from, to)
    });
}

#[test]
fn move_takes_lyrics_slurs_and_hairpins_along() {
    let mut score = common("C4:4 D4:4 E4:4 F4:4 | r:1 |");
    let start = mark(DirectionKind::HairpinStart {
        number: 1,
        shape: Hairpin::Crescendo,
    });
    let stop = mark(DirectionKind::HairpinStop { number: 1 });
    chord_at_mut(&mut score, 0, 1).directions = vec![start.clone()];
    chord_at_mut(&mut score, 0, 3).directions = vec![stop.clone()];
    chord_at_mut(&mut score, 0, 3).lyrics = vec![Lyric {
        number: 1,
        text: "la".to_owned(),
        syllabic: Syllabic::Single,
        extend: false,
        align: LyricAlign::Center,
    }];
    let (second, fourth) = (chord_at(&score, 0, 1).id, chord_at(&score, 0, 3).id);
    curve(&mut score, SpannerKind::Slur, second, fourth);
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);

    relength(&mut session, first, "4.", None);

    assert_eq!(
        read(&session),
        "C4:4. D4:4 E4:4 F4:8~ | F4:8 r:8 r:4 r:2 | r:w"
    );
    let score = session.score();
    assert_eq!(chord_at(score, 0, 1).directions, [start]);
    let head = chord_at(score, 0, 3);
    assert_eq!(head.id, fourth);
    assert_eq!(head.directions, [stop]);
    assert_eq!(head.lyrics.len(), 1);
    assert!(chord_at(score, 1, 0).lyrics.is_empty());
    let slur = score.parts[0]
        .spanners
        .iter()
        .find(|spanner| spanner.kind == SpannerKind::Slur)
        .expect("the slur");
    assert_eq!((slur.from, slur.to), (second, fourth));
}

#[test]
fn move_leaves_chord_names_and_tempo_in_place() {
    let mut score = common("C4:4 D4:4 E4:4 F4:4 | |");
    let name = |typed: &str| {
        mark(DirectionKind::Harmony(
            Harmony::parse(typed).expect("a chord name"),
        ))
    };
    let tempo = mark(DirectionKind::Words {
        text: "Allegro".to_owned(),
        italic: false,
        bold: true,
        size: None,
    });
    let soft = mark(DirectionKind::Dynamic("p".to_owned()));
    chord_at_mut(&mut score, 0, 1).directions = vec![name("C"), soft.clone()];
    chord_at_mut(&mut score, 0, 2).directions = vec![tempo.clone()];
    // A name over the empty bar the music moves into.
    score.parts[0].staves[0].measures[1].voices[0].events[0]
        .directions_mut()
        .push(name("G"));
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);

    relength(&mut session, first, "2", None);

    assert_eq!(read(&session), "C4:2 D4:4 E4:4 | F4:4 r:4 r:2 | r:w");
    let held = |bar: usize, index: usize| {
        session.score().parts[0].staves[0].measures[bar].voices[0].events[index]
            .directions()
            .to_vec()
    };
    // Beat 2 is within the half note, beat 3 is where the second note now is.
    let mut over = name("C");
    over.offset = Beats::new(1, 4);
    assert_eq!(held(0, 0), [over]);
    assert_eq!(held(0, 1), [tempo, soft]);
    assert_eq!(held(0, 2), []);
    assert_eq!(held(1, 0), [name("G")]);
}

#[test]
fn move_leaves_other_voices_and_staves() {
    let mut score = scored((4, 4), &["C4:4 D4:4 E4:4 F4:4 | |", "C3:2 D3:2 | E3:1 |"]);
    fill(&mut score, 0, 2, "A3:2 B3:2 | |");
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let (below, lower) = (voice(&session, 1, 1), voice(&session, 0, 2));

    relength(&mut session, first, "2", None);

    assert_eq!(read(&session), "C4:2 D4:4 E4:4 | F4:4 r:4 r:2 | r:w");
    assert_eq!(voice(&session, 1, 1), below);
    assert_eq!(voice(&session, 0, 2), lower);
}

#[test]
fn move_in_voice_two() {
    let mut score = common("C5:1 | |");
    fill(&mut score, 0, 2, "C4:4 D4:4 E4:4 F4:4");
    let mut session = open(score.clone(), font_or_skip!());
    let first = id(&session, 0, 0, 2, 0);

    let moved = relength(&mut session, first, "2", None);

    assert_eq!(voice(&session, 0, 2), "C4:2 D4:4 E4:4 | F4:4 r:4 r:2 | -");
    assert_eq!(read(&session), "C5:1 | r:w | r:w");
    // A second voice left with nothing in a bar goes again.
    relength(&mut session, moved.unit[0], "4", moved.last);
    same(&session, &score);
}

#[test]
fn move_keeps_octave_lines_over_their_notes() {
    let mut score = common("C5:4 D5:4 E5:4 F5:4 | |");
    let (second, fourth) = (
        chord_at(&score, 0, 1).notes[0].id,
        chord_at(&score, 0, 3).notes[0].id,
    );
    let (from, to) = (chord_at(&score, 0, 1).id, chord_at(&score, 0, 3).id);
    curve(&mut score, SpannerKind::OctaveLine { octaves: 1 }, from, to);
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let line = |session: &Session| {
        let held = &session.score().parts[0].spanners;
        let line = held
            .iter()
            .find(|spanner| matches!(spanner.kind, SpannerKind::OctaveLine { .. }))
            .expect("the line");
        (line.from, line.to)
    };

    relength(&mut session, first, "4.", None);

    // The line ends on the last piece of the note it ended on.
    assert_eq!(
        read(&session),
        "C5:4. D5:4 E5:4 F5:8~ | F5:8 r:8 r:4 r:2 | r:w"
    );
    let tail = session.score().parts[0].staves[0].measures[1].voices[0].events[0].id();
    assert_eq!(line(&session), (from, tail));
    let score = session.score();
    assert_eq!(chord_at(score, 0, 1).notes[0].id, second);
    assert_eq!(chord_at(score, 0, 3).notes[0].id, fourth);
    assert_eq!(
        chord_at(score, 1, 0).notes[0].pitch(),
        Some(Pitch::new(Step::F, 0, 5))
    );

    relength(&mut session, first, "4", None);
    assert_eq!(line(&session), (from, to));
}

const UPPER: &str = "C5:4 D5:4 E5:4 F5:4 | G5:4 F5:4 E5:4 D5:4 |";

/// Two bars of quarters with an octave line between two of them, each named by
/// its bar and place, and `second` as the second voice. The mode starts on the
/// first note of `voice`.
fn under_a_line(second: &str, line: [(usize, usize); 2], voice: u8, font: SmuflFont) -> Mode {
    let mut score = scored((4, 4), &[UPPER]);
    fill(&mut score, 0, 2, second);
    let [from, to] = line.map(|(bar, index)| chord_at(&score, bar, index).id);
    curve(&mut score, SpannerKind::OctaveLine { octaves: 1 }, from, to);
    let session = open(score, font);
    let first = id(&session, 0, 0, voice, 0);
    Mode::on(session, first)
}

fn octave_lines(session: &Session) -> Vec<(Id, Id)> {
    session.score().parts[0]
        .spanners
        .iter()
        .filter(|spanner| matches!(spanner.kind, SpannerKind::OctaveLine { .. }))
        .map(|line| (line.from, line.to))
        .collect()
}

/// The pitches of a voice, pieces and all.
fn pitched(session: &Session, number: u8) -> Vec<Pitch> {
    session.score().parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .filter(|voice| voice.number == number)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => chord.notes[0].pitch(),
            Event::Rest(_) => None,
        })
        .collect()
}

#[test]
fn mode_keeps_the_pitches_set_under_another_voices_line() {
    let played = "C4:8 D4:8 E4:8 F4:8 G4:8 F4:8 E4:8 D4:8 | |";
    let mut mode = under_a_line(played, [(0, 2), (0, 3)], 2, font_or_skip!());
    let (first, lines, upper) = (
        pitched(&mode.session, 2),
        octave_lines(&mode.session),
        mode.read(),
    );

    // Notes leave the line and others come under it.
    for _ in 0..8 {
        mode.press("4");
        assert_eq!(pitched(&mode.session, 2), first);
        assert_eq!(octave_lines(&mode.session), lines);
        assert_eq!(mode.read(), upper);
    }
}

#[test]
fn mode_does_not_stretch_another_voices_line_over_a_cut_note() {
    let second = "C4:8 D4:8 E4:8 r:8 r:2 | |";
    let mut mode = under_a_line(second, [(1, 0), (1, 1)], 2, font_or_skip!());
    let (lines, upper) = (octave_lines(&mode.session), mode.read());

    // The D is cut at the barline the line starts on, and is whole again.
    mode.presses("2 .");
    mode.press("2");
    assert_eq!(
        voice(&mode.session, 0, 2),
        "C4:2. D4:4~ | D4:4 E4:8 r:8 r:2 | -"
    );
    assert_eq!(octave_lines(&mode.session), lines);
    assert_eq!(mode.read(), upper);

    mode.presses("< < 2");
    mode.presses("4");
    assert_eq!(octave_lines(&mode.session), lines);
    assert_eq!(mode.read(), upper);
    assert_eq!(pitched(&mode.session, 2).len(), 3);
}

#[test]
fn mode_ties_over_the_end_of_another_voices_line() {
    let second = "D4:2 r:4 D4:4 | D4:4 r:4 r:2 |";
    let mut mode = under_a_line(second, [(1, 0), (1, 1)], 2, font_or_skip!());
    let (first, lines, upper) = (
        pitched(&mode.session, 2),
        octave_lines(&mode.session),
        mode.read(),
    );

    mode.presses("> >");
    // Not the rest just left: `t` means the current note.
    mode.lengths.touched();
    mode.press("t");

    assert_eq!(
        voice(&mode.session, 0, 2),
        "D4:2 r:4 D4:4~ | D4:4 r:4 r:2 | -"
    );
    assert_eq!(pitched(&mode.session, 2), first);
    assert_eq!(octave_lines(&mode.session), lines);
    assert_eq!(mode.read(), upper);
}

#[test]
fn mode_keeps_a_line_over_a_cut_note_of_its_own_voice() {
    let mut mode = under_a_line("", [(0, 2), (0, 3)], 1, font_or_skip!());
    let (own, lines) = (pitched(&mode.session, 1), octave_lines(&mode.session));

    // The F it ends on is cut, and whole again.
    mode.presses("4 .");

    let tail = id(&mode.session, 0, 1, 1, 0);
    let held = mode.session.score().parts[0]
        .spanners
        .iter()
        .find(|spanner| matches!(spanner.kind, SpannerKind::OctaveLine { .. }))
        .expect("the line");
    let Some(Event::Chord(tail)) = mode.session.score().parts[0].staves[0].measures[1].voices[0]
        .events
        .first()
    else {
        panic!("the second piece of {tail:?}");
    };
    assert_eq!(held.to, tail.id);
    let mut pieces = own.clone();
    pieces.insert(4, own[3]);
    // And so is the last note of the next bar.
    pieces.push(own[7]);
    assert_eq!(pitched(&mode.session, 1), pieces);

    mode.presses(".");
    assert_eq!(pitched(&mode.session, 1), own);
    assert_eq!(octave_lines(&mode.session), lines);
}

#[test]
fn mode_leaves_other_voices_in_place_under_a_line_that_moves() {
    let second = "C4:4 D4:4 E4:4 F4:4 | |";
    let mut mode = under_a_line(second, [(0, 1), (0, 2)], 1, font_or_skip!());
    let own = pitched(&mode.session, 1);

    // The line goes with the D and the E, a quarter later: the other voice
    // keeps its place on the page, and so changes pitch.
    mode.press("2");

    assert_eq!(pitched(&mode.session, 1), own);
    assert_eq!(voice(&mode.session, 0, 2), "C4:4 D3:4 E4:4 F5:4 | - | -");
}

/// A block of three eighths, C, D and E, in the time of two.
fn triplet() -> Vec<Event> {
    let ratio = TupletRatio {
        actual: 3,
        normal: 2,
    };
    let mut held: Vec<Event> = ["C5:8", "D5:8", "E5:8"]
        .into_iter()
        .map(|token| {
            let (mut held, _) = event(token);
            if let Event::Chord(chord) = &mut held {
                chord.duration = chord.duration.with_tuplet(ratio);
            }
            held
        })
        .collect();
    if let (Event::Chord(first), Event::Chord(last)) = (&mut held[0].clone(), &mut held[2].clone())
    {
        first.tuplet_start = true;
        last.tuplet_stop = true;
        held[0] = Event::Chord(first.clone());
        held[2] = Event::Chord(last.clone());
    }
    held
}

/// Four-four: three quarters and a triplet of a quarter's length, then an empty
/// bar.
fn tripled() -> Score {
    let mut score = common("C4:4 D4:4 E4:4 | |");
    score.parts[0].staves[0].measures[0].voices[0]
        .events
        .extend(triplet());
    score.assign_ids();
    score
}

#[test]
fn move_of_a_tuplet_over_a_barline_is_refused() {
    let mut session = open(tripled(), font_or_skip!());
    let first = at(&session, 0, 0);

    assert_eq!(
        refused(&mut session, first, "4.", None),
        LengthRefusal::Crosses { number: 1 }
    );
    // Whole beside the barline, the block moves as it is.
    let block = session.score().parts[0].staves[0].measures[0].voices[0].events[3..].to_vec();
    relength(&mut session, first, "2", None);
    let bars = &session.score().parts[0].staves[0].measures;
    assert_eq!(bars[1].voices[0].events[..3], block);
}

#[test]
fn move_inside_a_tuplet_stays_inside() {
    let mut score = common("C4:4 D4:4 E4:4 | F4:1");
    score.parts[0].staves[0].measures[0].voices[0]
        .events
        .extend(triplet());
    score.assign_ids();
    let mut session = open(score.clone(), font_or_skip!());
    let member = at(&session, 0, 3);

    let moved = relength(&mut session, member, "16", None);

    let bars = &session.score().parts[0].staves[0].measures;
    assert_eq!(bars[1], score.parts[0].staves[0].measures[1]);
    let events = &bars[0].voices[0].events;
    assert_eq!(events.len(), 7);
    let ratio = TupletRatio {
        actual: 3,
        normal: 2,
    };
    assert_eq!(events[3].duration(), value("16").with_tuplet(ratio));
    assert_eq!(moved.unit, [member]);

    // A rest put between tied notes takes the tie off.
    let mut tied = score.clone();
    let last = chord_at(&tied, 0, 5).notes[0].id;
    let next = chord_at(&tied, 1, 0).notes[0].id;
    curve(&mut tied, SpannerKind::Tie, last, next);
    let mut shorter = open(tied, font_or_skip!());
    let ending = at(&shorter, 0, 5);
    relength(&mut shorter, ending, "16", None);
    assert!(shorter.score().parts[0].spanners.is_empty());

    assert_eq!(
        refused(&mut session, member, "2", None),
        LengthRefusal::NoRoomInTuplet
    );
}

#[test]
fn move_in_free_time() {
    let mut score = common("C4:4 D4:4 r:4 r:4 | G4:1");
    score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    score.parts[0].staves[0].measures[1].attributes.time = Some(TimeSignature::new(4, 4));
    let mut session = open(score.clone(), font_or_skip!());
    let first = at(&session, 0, 0);
    let silence = at(&session, 0, 2);

    // The bar grows, and nothing leaves it.
    let before = json(&session);
    let checked = |session: &mut Session, unit: Id, written: &str, expected: &str| {
        let moved = session
            .relength(&[unit], value(written), None)
            .expect("free time takes any length");
        session.apply(moved.commands).expect("the batch applies");
        assert_eq!(read(session), expected);
        assert_eq!(lint(session.score()), Vec::new());
        let after = json(session);
        session.undo().expect("one step");
        assert_eq!(json(session), before);
        session.redo().expect("and back");
        assert_eq!(json(session), after);
        assert_eq!(lint(session.score()), Vec::new());
        session.undo().expect("one step");
        moved.unit
    };
    checked(&mut session, first, "2", "C4:2 D4:4 r:4 r:4 | G4:1");

    // A run of rests is one silence.
    let unit = checked(&mut session, silence, "8", "C4:4 D4:4 r:8 | G4:1");
    assert_eq!(unit, [silence]);
}

#[test]
fn move_takes_a_tie_off_where_a_rest_comes_between() {
    // The kept end is followed by music in its own bar.
    let score = common("C4:4 D4:4 E4:4~ E4:4 |");
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let kept = at(&session, 0, 2);
    let chord = chord_at(session.score(), 0, 2).id;

    relength(&mut session, first, "8", Some(kept));

    assert_eq!(read(&session), "C4:8 D4:4 E4:4 r:8 E4:4 | r:w");
    assert!(session.score().parts[0].spanners.is_empty());
    assert_eq!(chord_at(session.score(), 0, 2).id, chord);
}

fn ties(session: &Session) -> usize {
    let curves = &session.score().parts[0].spanners;
    curves
        .iter()
        .filter(|curve| curve.kind == SpannerKind::Tie)
        .count()
}

#[test]
fn move_takes_a_tie_off_where_a_triplet_leaves_a_rest_inside_it() {
    // The triplet takes the first of the tied pair, and what its rests have
    // beyond one member stays behind it, between the two.
    let score = common("C5:2 D5:4 r:4 | r:4 Bb4!:4~ Bb4:4 Bb4!:4 | r:w");
    let session = open(score, font_or_skip!());
    let before = json(&session);
    let unit = at(&session, 0, 1);
    let mut mode = Mode::on(session, unit);

    mode.press("9");

    assert_eq!(ties(&mode.session), 0, "{}", mode.read());
    // The note the tie led to needs its own flat again, which then covers the
    // one after it.
    assert!(
        mode.read().contains("| r:4 Bb4!:4 Bb4:4"),
        "{}",
        mode.read()
    );
    let after = json(&mode.session);
    mode.history(false);
    assert_eq!(json(&mode.session), before);
    mode.history(true);
    assert_eq!(json(&mode.session), after);
}

#[test]
fn move_takes_a_tie_off_a_joined_note_where_a_rest_comes_after_it() {
    // The triplet's last member is the two pieces joined, and the tie that left
    // the second of them now leaves the first, a rest away from its note.
    let score = common("D4:4 r:4 r:4 E4:4~ | E4:4~ E4:4 r:2 | r:w");
    let session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);

    mode.press("9");

    assert_eq!(ties(&mode.session), 0, "{}", mode.read());
}

#[test]
fn move_keeps_a_tie_of_a_triplet_that_leaves_no_rest() {
    let score = common("D4:4 r:4 E4:4~ E4:4 |");
    let session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);

    mode.press("9");

    assert_eq!(ties(&mode.session), 1, "{}", mode.read());
}

#[test]
fn mode_delete_takes_off_a_tie_to_a_note_that_stays() {
    // The mode remembers that its run ends at the first E. The E put in after
    // that, and tied to it, stays where it is when Delete moves the rest up.
    let mut mode = Mode::at_first_bar("C4:4 D4:4 E4:4 r:4 |", 0, font_or_skip!());
    let session = &mut mode.session;
    let (end, rest) = (chord_at(session.score(), 0, 2).id, at(session, 0, 3));
    let measure = session.score().parts[0].staves[0].measures[0].id;
    let again = Event::Chord(Chord::single(Pitch::new(Step::E, 0, 4), value("4")));
    session
        .apply(vec![
            Command::InsertEvent {
                voice: VoiceRef { measure, number: 1 },
                after: Some(end),
                event: again,
            },
            Command::RemoveEvent { id: rest },
        ])
        .expect("the batch applies");
    let ends = [at(session, 0, 2), at(session, 0, 3)];
    let tie = session.tie_toggle(&ends).expect("a tie");
    session.apply(tie).expect("the batch applies");
    assert_eq!(mode.read(), "C4:4 D4:4 E4:4~ E4:4 | r:w");

    mode.step(LengthKey::Delete);

    assert_eq!(ties(&mode.session), 0, "{}", mode.read());
}

#[test]
fn move_does_not_grow_a_line_over_a_tie_it_takes_off() {
    // The first E comes under the other voice's line, while the second stays
    // where it was, a rest away: no tie for the line to go on over.
    let mut score = common("C4:4 D4:4 E4:4~ E4:4 |");
    fill(&mut score, 0, 2, "G4:8 G4:8 G4:8 G4:8 r:2 |");
    let under = &score.parts[0].staves[0].measures[0].voices[1].events;
    let [from, to] = [2, 3].map(|index| under[index].id());
    let line = SpannerKind::OctaveLine { octaves: 1 };
    curve(&mut score, line, from, to);
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);
    let kept = at(&session, 0, 2);
    let lines = octave_lines(&session);

    relength(&mut session, first, "8", Some(kept));

    assert_eq!(ties(&session), 0);
    assert_eq!(octave_lines(&session), lines);
    // The second E still sounds as it did.
    assert!(
        read(&session).contains("E5:4 r:8 E4:4"),
        "{}",
        read(&session)
    );
}

#[test]
fn move_keeps_the_ties_the_source_wrote_oddly() {
    // Between two written pitches, as over a change to an instrument of another
    // transposition, and over a rest.
    let mut score = common("C4:4 r:4 D4:2 | E4:4 r:4 G4:4 r:4 | r:w");
    for [from, to] in [[(0, 2), (1, 0)], [(1, 0), (1, 2)]] {
        let [from, to] = [from, to].map(|(bar, index)| chord_at(&score, bar, index).notes[0].id);
        curve(&mut score, SpannerKind::Tie, from, to);
    }
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);

    // Only the first note and the rest after it move.
    relength(&mut session, first, "8", Some(first));

    assert_eq!(
        read(&session),
        "C4:8 r:8 r:4 D4:2~ | E4:4~ r:4 G4:4 r:4 | r:w"
    );
}

#[test]
fn move_of_a_digit_with_the_value_it_has_changes_nothing() {
    let score = common("C4:4 D4:4 E4:4 F4:4~ | F4:4 r:4 r:2");
    let mut session = open(score, font_or_skip!());
    for (index, written, pieces) in [(0, "4", 1), (3, "2", 2)] {
        let held = at(&session, 0, index);
        let moved = session.relength(&[held], value(written), None).unwrap();
        assert!(moved.commands.is_empty());
        assert_eq!(moved.unit.len(), pieces);
    }
}

/// A whole-bar rest says nothing of a bar's length, which a short voice on
/// another staff would then settle.
#[test]
fn move_keeps_a_bar_long_beside_a_short_voice() {
    let score = scored((4, 4), &["C4:1 | D4:4 r:4 r:2", "C3:1 | C3:4"]);
    let mut session = open(score, font_or_skip!());
    let first = at(&session, 0, 0);

    relength(&mut session, first, "4", None);

    assert_eq!(read(&session), "C4:4 D4:4 r:2 | r:1");
}

/// Every id the unit names is there once the batch is in.
#[test]
fn move_names_the_unit_as_it_will_stand() {
    let score = common("C4:4 D4:4 E4:4 F4:4");
    let mut session = open(score, font_or_skip!());
    let fourth = at(&session, 0, 3);
    let moved = relength(&mut session, fourth, "2", None);
    let ids: BTreeSet<Id> = moved.unit.iter().copied().collect();
    assert_eq!(ids.len(), 2);
    assert!(
        moved
            .unit
            .iter()
            .all(|&id| session.score().locate(id).is_some())
    );
    assert_eq!(read(&session), "C4:4 D4:4 E4:4 F4:4~ | F4:4 r:4 r:2");
    assert!(matches!(
        moved.commands.first(),
        Some(Command::InsertMeasure { .. })
    ));
}

/// A chord name over the second piece of a cut note does not keep the pieces
/// apart once no barline does.
#[test]
fn move_joins_pieces_with_a_chord_name_over_them() {
    let mut score = common("C4:4 D4:4 E4:4 F4:4 | G4:4 r:4 r:2 |");
    chord_at_mut(&mut score, 1, 0).directions = vec![mark(DirectionKind::Harmony(
        Harmony::parse("G").expect("a chord name"),
    ))];
    let mut session = open(score.clone(), font_or_skip!());
    let first = at(&session, 0, 0);

    let moved = relength(&mut session, first, "4.", None);
    assert_eq!(
        read(&session),
        "C4:4. D4:4 E4:4 F4:8~ | F4:8 G4:4 r:8 r:2 | r:w"
    );
    relength(&mut session, first, "4", moved.last);

    same(&session, &score);
}

/// A fermata and a breath mark go to the last piece of a cut note and come back
/// with it, as do the ties of a chord cut in three.
#[test]
fn move_joins_three_pieces_and_keeps_what_ends_the_note() {
    let mut score = common("C4:4 D4:4 E4:4 F4:4 | | |");
    let note = chord_at_mut(&mut score, 0, 1);
    note.fermata = Some(Fermata::default());
    note.articulations = vec![Articulation::BreathMark(BreathShape::Comma)];
    let mut second = Note::new(Pitch::new(Step::A, 0, 4));
    second.id = score.unminted().next().expect("an id");
    chord_at_mut(&mut score, 0, 1).notes.push(second);
    let mut session = open(score.clone(), font_or_skip!());
    let first = at(&session, 0, 0);
    let second = at(&session, 0, 1);

    let moved = relength(&mut session, second, "1.", None);
    assert_eq!(
        read(&session),
        "C4:4 D4:4~ D4:2~ | D4:2. E4:4 | F4:4 r:4 r:2 | r:w"
    );
    let last = chord_at(session.score(), 1, 0);
    assert!(last.fermata.is_some());
    assert_eq!(last.articulations.len(), 1);
    // Three pieces of a chord of two notes.
    assert_eq!(session.score().parts[0].spanners.len(), 4);
    // Back through the first note, so that the cut one has to move too.
    let moved = relength(&mut session, first, "8", moved.last);
    relength(&mut session, first, "4", moved.last);
    relength(&mut session, second, "4", moved.last);

    same(&session, &score);
}

// The mode that gives notes their lengths one after another.

const ODE: &str = "E4:4 E4:4 F4:4 G4:4 | G4:4 F4:4 E4:4 D4:4 | C4:4 C4:4 D4:4 E4:4 \
     | E4:4. D4:8 D4:2 | E4:4 E4:4 F4:4 G4:4 | G4:4 F4:4 E4:4 D4:4 | C4:4 C4:4 D4:4 E4:4 \
     | D4:4. C4:8 C4:2";

/// Without its first bar, the pickup.
const GRACE: &str = "G4:2 B4:8 G4:8 | B4:2 A4:4 | G4:2 E4:4 | D4:2 D4:4 | G4:2 B4:8 G4:8 \
     | B4:2 A4:4 | D5:2.~ | D5:4 r:4 B4:4 | D5:4. B4:8 D5:8 B4:8 | G4:2 D4:4 \
     | E4:4. G4:8 G4:8 E4:8 | D4:2 D4:4 | G4:2 B4:8 G4:8 | B4:2 A4:4 | G4:2.~ | G4:2";

const ROW: &str = "C4:4. C4:4. | C4:4 D4:8 E4:4. | E4:4 D4:8 E4:4 F4:8 | G4:2. \
     | C5:8 C5:8 C5:8 G4:8 G4:8 G4:8 | E4:8 E4:8 E4:8 C4:8 C4:8 C4:8 \
     | G4:4 F4:8 E4:4 D4:8 | C4:2.";

/// A note as it sounds, tied pieces as one.
type Sounding = (Pitch, Beats);

/// A note of a melody as written: two tied notes are two.
struct Played {
    pitch: Pitch,
    written: &'static str,
    tied: bool,
}

/// The notes of a melody, each with whether a rest comes before it.
fn melody(written: &'static str) -> Vec<(Played, Option<&'static str>)> {
    let mut rest = None;
    let mut notes = Vec::new();
    for token in written.split_whitespace().filter(|&token| token != "|") {
        let (head, tied) = (token.trim_end_matches('~'), token.ends_with('~'));
        let (_, written) = head.split_once(':').expect("a value");
        match event(token).0 {
            Event::Chord(chord) => notes.push((
                Played {
                    pitch: chord.notes[0].pitch().expect("pitched"),
                    written,
                    tied,
                },
                rest.take(),
            )),
            Event::Rest(_) => rest = Some(written),
        }
    }
    notes
}

fn midi(pitch: Pitch) -> u8 {
    const SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    let step = SEMITONES[pitch.step.diatonic_index() as usize];
    let key = (i32::from(pitch.octave) + 1) * 12 + step + i32::from(pitch.alter_quarters / 2);
    key as u8
}

/// Plays each note as an eighth, as entry does, and answers the keyboard with
/// what entry leaves selected.
fn play(session: &mut Session, pitches: &[Pitch]) -> (KeyEntry, Vec<Id>) {
    let mut keys = KeyEntry::default();
    keys.start(session, &[], None, 0);
    let selected = play_on(session, &mut keys, pitches);
    (keys, selected)
}

fn play_on(session: &mut Session, keys: &mut KeyEntry, pitches: &[Pitch]) -> Vec<Id> {
    let with = With {
        value: NoteValue::Eighth,
        voice: None,
        mode: EntryMode::Overwrite,
    };
    let mut selected = Vec::new();
    for &pitch in pitches {
        let pressed = keys.key(session, KeyEvent::Down(midi(pitch)), true, with);
        let Ok(Pressed::Entered(entry)) = pressed else {
            panic!("the note is entered: {pressed:?}");
        };
        keys.key(session, KeyEvent::Up(midi(pitch)), true, with)
            .expect("a release edits nothing");
        selected = entry.entered;
    }
    selected
}

/// The notes of the first voice, those tied together as one.
fn sounding(session: &Session) -> Vec<Sounding> {
    let score = session.score();
    let mut time = TimeSignature::new(4, 4);
    let mut notes: Vec<Sounding> = Vec::new();
    let mut tied = None;
    for measure in &score.parts[0].staves[0].measures {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        let voice = measure.voices.iter().find(|voice| voice.number == 1);
        for event in voice.map_or(&[][..], |voice| &voice.events) {
            let Event::Chord(chord) = event else {
                continue;
            };
            let length = event.whole_notes(&time);
            match notes.last_mut() {
                Some(last) if tied == Some(chord.notes[0].id) => last.1 += length,
                _ => notes.push((chord.notes[0].pitch().expect("pitched"), length)),
            }
            tied = score.parts[0]
                .spanners
                .iter()
                .find(|tie| tie.kind == SpannerKind::Tie && tie.from == chord.notes[0].id)
                .map(|tie| tie.to);
        }
    }
    notes
}

/// Presses a key of the mode with the selection it left.
struct Mode {
    session: Session,
    lengths: Lengths,
    selected: Vec<Id>,
    presses: usize,
    /// Each key pressed, with the bar and the first piece of the unit that was
    /// current after it.
    log: Vec<(String, usize, String)>,
}

impl Mode {
    fn new(session: Session, keys: &mut KeyEntry, selected: &[Id]) -> Self {
        let lengths = Lengths::start(&session, keys, selected, None, None, 0).expect("a note");
        Mode {
            selected: lengths.current().to_vec(),
            session,
            lengths,
            presses: 0,
            log: Vec::new(),
        }
    }

    /// Starts on `id` with nothing played.
    fn on(session: Session, id: Id) -> Self {
        Self::new(session, &mut KeyEntry::default(), &[id])
    }

    fn step(&mut self, key: LengthKey) -> LengthStep {
        self.presses += 1;
        let step = self
            .lengths
            .act(&mut self.session, &self.selected, key)
            .expect("a good batch");
        if let LengthStep::Done { select, .. } = &step {
            self.selected.clone_from(select);
            assert!(
                select
                    .iter()
                    .all(|&id| self.session.score().locate(id).is_some()),
                "what is selected is there"
            );
        }
        assert_eq!(lint(self.session.score()), Vec::new());
        step
    }

    /// A key that does something: whether it edited.
    fn press(&mut self, written: &str) -> bool {
        let key = written;
        let name = written.to_owned();
        let key = match key {
            "." => LengthKey::Dot,
            "t" => LengthKey::Tie,
            ">" => LengthKey::Next,
            "<" => LengthKey::Previous,
            "0" => LengthKey::Rest,
            "9" => LengthKey::Tuplet,
            written => LengthKey::Value(match value(written) {
                Duration::Written { value, .. } => value,
                _ => unreachable!("a digit"),
            }),
        };
        let edited = match self.step(key) {
            LengthStep::Done { changed, .. } => changed.is_some(),
            step => panic!("{key:?} did nothing: {step:?}"),
        };
        let (bar, token) = self.current_token();
        self.log.push((name, bar, token));
        edited
    }

    /// The bar and the token of the first selected event.
    fn current_token(&self) -> (usize, String) {
        let score = self.session.score();
        score.parts[0].staves[0]
            .measures
            .iter()
            .enumerate()
            .flat_map(|(bar, measure)| {
                let voices = measure.voices.iter();
                voices.flat_map(move |voice| voice.events.iter().map(move |event| (bar, event)))
            })
            .find(|(_, event)| match event {
                Event::Chord(chord) => self.selected.contains(&chord.notes[0].id),
                Event::Rest(rest) => self.selected.contains(&rest.id),
            })
            .map(|(bar, event)| (bar, token(score, event)))
            .expect("the current unit is in the voice")
    }

    fn presses(&mut self, keys: &str) {
        for key in keys.split_whitespace() {
            self.press(key);
        }
    }

    fn history(&mut self, redo: bool) {
        let history = self
            .lengths
            .history(&mut self.session, redo, &self.selected)
            .expect("something to do");
        if !history.select.is_empty() {
            self.selected = history.select;
        }
        assert_eq!(lint(self.session.score()), Vec::new());
    }

    fn read(&self) -> String {
        read(&self.session)
    }

    /// Which note of the first voice is current, tied pieces counted as written.
    fn current(&self) -> usize {
        let score = self.session.score();
        score.parts[0].staves[0]
            .measures
            .iter()
            .flat_map(|measure| &measure.voices)
            .filter(|voice| voice.number == 1)
            .flat_map(|voice| &voice.events)
            .position(|event| match event {
                Event::Chord(chord) => self.selected.contains(&chord.notes[0].id),
                Event::Rest(rest) => self.selected.contains(&rest.id),
            })
            .expect("the current unit is in the voice")
    }
}

/// A blank score with the melody played on it in eighths, and the mode started.
fn played(time: (u8, u8), melody: &[(Played, Option<&str>)], bars: usize, font: SmuflFont) -> Mode {
    let empty = vec![""; bars].join("|");
    let mut session = open(scored(time, &[&empty]), font);
    let pitches: Vec<Pitch> = melody.iter().map(|(note, _)| note.pitch).collect();
    let (mut keys, selected) = play(&mut session, &pitches);
    Mode::new(session, &mut keys, &selected)
}

/// Gives the played melody its lengths, a rest where one comes before a note,
/// and checks every other note after every key.
fn give_lengths(mode: &mut Mode, melody: &[(Played, Option<&str>)]) {
    let eighth = Beats::new(1, 8);
    let mut lengths = vec![eighth; melody.len()];
    let mut tied = vec![false; melody.len()];
    let wanted = |lengths: &[Beats], tied: &[bool]| {
        let mut notes: Vec<Sounding> = Vec::new();
        for (at, (note, _)) in melody.iter().enumerate() {
            match notes.last_mut() {
                Some(last) if at > 0 && tied[at - 1] => last.1 += lengths[at],
                _ => notes.push((note.pitch, lengths[at])),
            }
        }
        notes
    };
    let bars = bar_lengths(mode.session.score());
    for (at, (note, rest)) in melody.iter().enumerate() {
        if let Some(rest) = rest {
            mode.press("0");
            mode.press(rest);
        }
        let digit = note.written.trim_end_matches('.');
        mode.press(digit);
        lengths[at] = value(digit).whole_notes(&TimeSignature::new(4, 4));
        assert_eq!(
            sounding(&mode.session),
            wanted(&lengths, &tied),
            "note {at}"
        );
        if note.written.ends_with('.') {
            mode.press(".");
            lengths[at] *= Beats::new(3, 2);
            assert_eq!(
                sounding(&mode.session),
                wanted(&lengths, &tied),
                "note {at}"
            );
        }
        if note.tied {
            mode.press("t");
            tied[at] = true;
            assert_eq!(
                sounding(&mode.session),
                wanted(&lengths, &tied),
                "note {at}"
            );
        }
        assert_eq!(bar_lengths(mode.session.score())[..bars.len()], bars);
    }
}

#[test]
fn mode_ode_takes_32_steps() {
    let melody = melody(ODE);
    let mut mode = played((4, 4), &melody, 8, font_or_skip!());
    assert_eq!(melody.len(), 30);

    give_lengths(&mut mode, &melody);

    assert_eq!(mode.presses, 32);
    assert_eq!(mode.read(), ODE);
}

#[test]
fn mode_row_takes_32_steps() {
    let melody = melody(ROW);
    let mut mode = played((6, 8), &melody, 8, font_or_skip!());
    assert_eq!(melody.len(), 27);

    give_lengths(&mut mode, &melody);

    assert_eq!(mode.presses, 32);
    assert_eq!(mode.read(), ROW);
}

fn pitches(written: &str) -> Vec<Pitch> {
    written
        .split_whitespace()
        .map(|token| match event(&format!("{token}:8")).0 {
            Event::Chord(chord) => chord.notes[0].pitch().expect("pitched"),
            Event::Rest(_) => panic!("a pitch"),
        })
        .collect()
}

#[test]
fn mode_starts_on_the_first_note_played() {
    let font = font_or_skip!();
    // Each on a fresh entry, since starting the mode uses up what was played.
    let started = |font: SmuflFont, selected: fn(&Session, Vec<Id>) -> Vec<Id>| {
        let mut session = open(common("| |"), font);
        let (mut keys, last) = play(&mut session, &pitches("C4 D4 E4"));
        let ids = selected(&session, last);
        let lengths = Lengths::start(&session, &mut keys, &ids, None, None, 0).expect("a note");
        let current = lengths.current().to_vec();
        (current, [at(&session, 0, 0)], [at(&session, 0, 1)])
    };

    // With the last note selected, as entry leaves it, or with nothing.
    let (current, first, _) = started(font, |_, last| last);
    assert_eq!(current, first);
    let (current, first, _) = started(font_or_skip!(), |_, _| Vec::new());
    assert_eq!(current, first);
    // Another selection is where the user wants to be.
    let (current, _, second) = started(font_or_skip!(), |session, _| vec![at(session, 0, 1)]);
    assert_eq!(current, second);
}

#[test]
fn mode_starts_anew_after_entry_was_switched_on_again() {
    let font = font_or_skip!();
    let mut session = open(common("| |"), font);
    let (mut keys, selected) = play(&mut session, &pitches("C4 D4"));
    keys.start(&session, &selected, None, 0);
    // Nothing is played yet, so the selection says where.
    let lengths = Lengths::start(&session, &mut keys, &selected, None, None, 0).expect("a note");
    assert_eq!(lengths.current(), selected);

    let selected = play_on(&mut session, &mut keys, &pitches("E4 F4"));

    let lengths = Lengths::start(&session, &mut keys, &selected, None, None, 0).expect("a note");
    assert_eq!(lengths.current(), [at(&session, 0, 2)]);
}

#[test]
fn mode_starts_on_the_selection() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4~ | F4:4 G4:4 r:2 |"), font);
    let mut keys = KeyEntry::default();
    let mut start = |ids: &[Id], bars: Option<&BarRange>| {
        Lengths::start(&session, &mut keys, ids, bars, None, 0)
    };
    let current = |lengths: Option<Lengths>| lengths.expect("a note").current().to_vec();

    let chosen = [at(&session, 1, 1), at(&session, 0, 2)];
    assert_eq!(current(start(&chosen, None)), [at(&session, 0, 2)]);
    // The second piece of a cut note is the whole note.
    assert_eq!(
        current(start(&[at(&session, 1, 0)], None)),
        [at(&session, 0, 3), at(&session, 1, 0)]
    );
    // Nothing selected and nothing played: the page's first note.
    assert_eq!(current(start(&[], None)), [at(&session, 0, 0)]);
    let bar = |measure| {
        BarRange::one(BarAt {
            part: 0,
            staff: 0,
            measure,
        })
    };
    assert_eq!(
        current(start(&[], Some(&bar(1)))),
        [at(&session, 0, 3), at(&session, 1, 0)]
    );
    // A bar with no note.
    assert!(start(&[], Some(&bar(2))).is_none());
}

#[test]
fn mode_dot_acts_on_the_note_left() {
    let font = font_or_skip!();
    let session = open(common("C4:8 D4:8 E4:8 F4:8 r:2 |"), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);

    mode.presses("4 .");

    assert_eq!(mode.read(), "C4:4. D4:8 E4:8 F4:8 r:4 | r:w");
    assert_eq!(mode.current(), 1);
    // Again: off.
    mode.press(".");
    assert_eq!(mode.read(), "C4:4 D4:8 E4:8 F4:8 r:8 r:4 | r:w");
    assert_eq!(mode.current(), 1);
    // Straight after Right, the note that was left.
    mode.presses("> .");
    assert_eq!(mode.read(), "C4:4 D4:8. E4:8 F4:8 r:16 r:4 | r:w");
    assert_eq!(mode.current(), 2);
}

#[test]
fn mode_dot_after_left_acts_on_the_current() {
    let font = font_or_skip!();
    let session = open(common("C4:8 D4:8 E4:8 F4:8 r:2 |"), font);
    let second = at(&session, 0, 1);
    let mut mode = Mode::on(session, second);

    mode.presses("< .");

    assert_eq!(mode.read(), "C4:8. D4:8 E4:8 F4:8 r:16 r:8 r:4 | r:w");
    assert_eq!(mode.current(), 0);
    mode.press(".");
    assert_eq!(mode.read(), "C4:8 D4:8 E4:8 F4:8 r:2 | r:w");
}

#[test]
fn mode_dot_after_a_refused_digit_is_ignored() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4 | | G4:1"), font);
    let second = at(&session, 0, 1);
    let mut mode = Mode::on(session, second);
    mode.press("1");
    let before = json(&mode.session);

    assert_eq!(
        mode.step(LengthKey::Value(NoteValue::Whole)),
        LengthStep::Refused(LengthRefusal::NoRoom)
    );

    assert_eq!(mode.step(LengthKey::Dot), LengthStep::Ignored);
    assert_eq!(json(&mode.session), before);
    // Past the three pieces of the whole note.
    assert_eq!(mode.current(), 4);
    // Any other key ends that.
    mode.press(">");
    assert!(mode.press("."));
}

#[test]
fn mode_dot_after_another_edit_acts_on_the_current() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 r:2 |"), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    mode.press("4");
    let flat = mode
        .session
        .accidental_toggle(&[first], Accidental::Flat)
        .expect("a flat goes on");
    mode.session.apply(flat).expect("a good batch");

    mode.press(".");

    assert_eq!(mode.read(), "Cb4!:4 D4:4. r:8 r:4 | r:w");
    assert_eq!(mode.current(), 1);
}

#[test]
fn mode_tie_then_a_digit_sets_the_second_note_alone() {
    let written = "D5:8 D5:8 B4:8 r:8 r:4 | |";
    for (digit, expected) in [
        ("4", "D5:2.~ | D5:4 B4:8 r:8 r:4 | r:w"),
        ("2", "D5:2.~ | D5:2 B4:8 r:8 | r:w"),
    ] {
        let font = font_or_skip!();
        let session = open(scored((3, 4), &[written]), font);
        let first = at(&session, 0, 0);
        let mut mode = Mode::on(session, first);

        mode.presses("2 . t");

        assert_eq!(mode.read(), "D5:2.~ | D5:8 B4:8 r:4 r:4 | r:w");
        assert_eq!(mode.current(), 1);
        assert_eq!(mode.selected.len(), 1);
        mode.press(digit);
        assert_eq!(mode.read(), expected);
        assert_eq!(mode.current(), 2);
    }
}

/// In 2/4, `t` ties a dotted quarter to the eighth over the barline, which one
/// value could write as a half.
fn tied_by_t(font: SmuflFont) -> Mode {
    let written = "A4:8 C4:8 C4:8 D4:8 | E4:8 r:8 r:4 |";
    let session = open(scored((2, 4), &[written]), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    mode.presses("8 4 . t");
    assert_eq!(mode.read(), TIED_BY_T);
    mode
}

const TIED_BY_T: &str = "A4:8 C4:4.~ | C4:8 D4:8 E4:8 r:8 | r:w";

#[test]
fn mode_tied_by_t_stays_two_notes_when_gone_back_to() {
    let mut mode = tied_by_t(font_or_skip!());

    mode.press("<");
    assert_eq!(mode.selected.len(), 1);
    assert_eq!(mode.current(), 1);
    mode.presses("4 .");
    assert_eq!(mode.read(), TIED_BY_T);

    // By a click too.
    mode.selected = vec![at(&mode.session, 1, 0)];
    mode.lengths.touched();
    mode.press("4");
    assert_eq!(mode.read(), "A4:8 C4:4.~ | C4:4 D4:8 E4:8 | r:w");
}

#[test]
fn mode_tied_by_t_stays_two_notes_while_earlier_ones_move_them() {
    let mut mode = tied_by_t(font_or_skip!());

    mode.presses("< <");
    // The first of the pair is cut at the barline as any note is, and is one
    // again.
    mode.presses("4");
    assert_eq!(mode.read(), "A4:4 C4:4~ | C4:8~ C4:8 D4:8 E4:8 | r:w");
    mode.presses("< 8");
    assert_eq!(mode.read(), TIED_BY_T);
    mode.presses("8");
    assert_eq!(mode.read(), "A4:8 C4:8~ C4:8 D4:8 | E4:8 r:8 r:4 | r:w");
    mode.presses("< .");
    assert_eq!(
        mode.read(),
        "A4:8 C4:8.~ C4:8 D4:16~ | D4:16 E4:8 r:16 r:4 | r:w"
    );
}

#[test]
fn mode_tied_by_t_stays_two_notes_through_undo_and_redo() {
    let mut mode = tied_by_t(font_or_skip!());

    mode.history(false);
    assert_eq!(mode.read(), "A4:8 C4:4. | C4:8 D4:8 E4:8 r:8 | r:w");
    mode.history(true);
    mode.press("<");

    assert_eq!(mode.selected.len(), 1);
    assert_eq!(mode.read(), TIED_BY_T);
}

#[test]
fn mode_tie_made_otherwise_reads_as_one_note() {
    let mut mode = tied_by_t(font_or_skip!());
    // `t` again takes it off.
    mode.press("t");
    let ids = [at(&mode.session, 0, 1), at(&mode.session, 1, 0)];
    let tie = mode.session.tie_toggle(&ids).expect("a tie goes on");
    mode.session.apply(tie).expect("a good batch");

    mode.press("<");

    assert_eq!(mode.selected, ids);
}

#[test]
fn mode_tie_to_another_pitch_is_refused() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 r:2 |"), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    let before = json(&mode.session);

    assert_eq!(
        mode.step(LengthKey::Tie),
        LengthStep::Refused(LengthRefusal::NoTie)
    );
    // Before a rest too, and it never ties back.
    mode.press(">");
    mode.lengths.touched();
    assert_eq!(
        mode.step(LengthKey::Tie),
        LengthStep::Refused(LengthRefusal::NoTie)
    );
    assert_eq!(json(&mode.session), before);
}

#[test]
fn mode_left_onto_a_cut_note_takes_all_of_it() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4~ | F4:4 G4:4 r:2 |"), font);
    let last = at(&session, 1, 1);
    let (head, tail) = (at(&session, 0, 3), at(&session, 1, 0));
    let mut mode = Mode::on(session, last);

    mode.press("<");

    assert_eq!(mode.selected, [head, tail]);
    mode.press("4");
    assert_eq!(mode.read(), "C4:4 D4:4 E4:4 F4:4 | G4:4 r:4 r:2 | r:w");
}

#[test]
fn mode_same_value_makes_no_step() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4 |"), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);

    assert!(!mode.press("4"));
    assert_eq!(mode.current(), 1);
    assert!(!mode.session.can_undo());
    // The dot still falls on the note left.
    mode.press(".");
    assert_eq!(mode.read(), "C4:4. D4:4 E4:4 F4:8~ | F4:8 r:8 r:4 r:2");
}

#[test]
fn mode_last_note_stays_current() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 r:2 |"), font);
    let second = at(&session, 0, 1);
    let mut mode = Mode::on(session, second);

    mode.press("8");
    assert_eq!(mode.current(), 1);
    mode.press("2");
    assert_eq!(mode.read(), "C4:4 D4:2 r:4 | r:w");
    assert_eq!(mode.current(), 1);
    // The dot is for it too, and Right has nowhere to go.
    mode.press(".");
    assert_eq!(mode.read(), "C4:4 D4:2. | r:w");
    assert_eq!(mode.step(LengthKey::Next), LengthStep::Ignored);
}

#[test]
fn mode_right_goes_over_empty_bars_and_leaves_what_follows_the_gap() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 r:2 | | E4:4 F4:4 r:2"), font);
    let second = at(&session, 0, 1);
    let mut mode = Mode::on(session, second);

    mode.press(">");
    assert_eq!(mode.current(), 4, "past the rests");
    // The dot is for the note left, which moves only its own run.
    mode.press(".");
    assert_eq!(mode.read(), "C4:4 D4:4. r:8 r:4 | r:w | E4:4 F4:4 r:2");
    mode.press("2");
    assert_eq!(mode.read(), "C4:4 D4:4. r:8 r:4 | r:w | E4:2 F4:4 r:4");
}

#[test]
fn mode_undo_brings_back_the_state_before() {
    let font = font_or_skip!();
    let session = open(common("C4:8 D4:8 E4:8 F4:8 r:2 |"), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    let start = json(&mode.session);
    mode.press("4");
    let set = json(&mode.session);
    mode.press(".");

    // After a dot, the note after it is current again.
    mode.history(false);
    assert_eq!(json(&mode.session), set);
    assert_eq!(mode.current(), 1);
    // And the dot acts on the note left, as it did.
    mode.press(".");
    assert_eq!(mode.read(), "C4:4. D4:8 E4:8 F4:8 r:4 | r:w");
    mode.history(false);
    mode.history(false);
    assert_eq!(json(&mode.session), start);
    assert_eq!(mode.current(), 0);

    // A step undone and another edit made: the step is not come back to.
    mode.press("4");
    mode.history(false);
    let flat = mode
        .session
        .accidental_toggle(&mode.selected, Accidental::Flat)
        .expect("a flat goes on");
    mode.session.apply(flat).expect("a good batch");
    mode.press(">");
    mode.press(">");
    mode.history(false);
    assert_eq!(json(&mode.session), start);
    assert_eq!(mode.current(), 2, "where it was");
}

#[test]
fn mode_redo_goes_on() {
    let font = font_or_skip!();
    let session = open(common("C4:8 D4:8 E4:8 F4:8 r:2 |"), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    mode.presses("4 4");
    let after = json(&mode.session);
    mode.history(false);
    mode.history(false);

    mode.history(true);
    assert_eq!(mode.current(), 1);
    mode.history(true);
    assert_eq!(json(&mode.session), after);
    assert_eq!(mode.current(), 2);
    mode.press("4");
    assert_eq!(mode.read(), "C4:4 D4:4 E4:4 F4:8 r:8 | r:w");
}

#[test]
fn mode_follows_another_selection() {
    let font = font_or_skip!();
    let session = open(common("C4:8 D4:8 E4:8 F4:8 r:2 |"), font);
    let first = at(&session, 0, 0);
    let third = at(&session, 0, 2);
    let mut mode = Mode::on(session, first);
    mode.press("4");

    mode.selected = vec![third];
    mode.press(".");

    assert_eq!(mode.read(), "C4:4 D4:8 E4:8. F4:8 r:16 r:4 | r:w");
    assert_eq!(mode.current(), 2);
    mode.selected.clear();
    assert_eq!(mode.step(LengthKey::Next), LengthStep::Ignored);
}

#[test]
fn mode_does_not_join_pieces_an_edit_has_parted() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4~ | F4:4 G4:4 r:2 |"), font);
    let head = at(&session, 0, 3);
    let mut mode = Mode::on(session, head);
    let tie = mode.session.score().parts[0].spanners[0].id;
    mode.session
        .apply(vec![Command::RemoveSpanner { id: tie }])
        .expect("the tie comes off");

    mode.press("8");

    assert_eq!(
        mode.read(),
        "C4:4 D4:4 E4:4 F4:8 F4:8~ | F4:8 G4:4 r:8 r:2 | r:w"
    );
}

#[test]
fn mode_dot_that_uses_up_the_current_rest_keeps_a_current_unit() {
    let font = font_or_skip!();
    // A triplet of a dotted eighth, an eighth and a sixteenth rest, at the end.
    let mut score = scored((2, 4), &["E4:4"]);
    let ratio = TupletRatio {
        actual: 3,
        normal: 2,
    };
    let mut members: Vec<Event> = ["C5:8.", "D5:8", "r:16"]
        .into_iter()
        .map(|token| event(token).0)
        .collect();
    for member in &mut members {
        match member {
            Event::Chord(chord) => chord.duration = chord.duration.with_tuplet(ratio),
            Event::Rest(rest) => rest.duration = rest.duration.with_tuplet(ratio),
        }
    }
    if let Event::Chord(first) = &mut members[0] {
        first.tuplet_start = true;
    }
    if let Event::Rest(last) = &mut members[2] {
        last.tuplet_stop = true;
    }
    score.parts[0].staves[0].measures[0].voices[0]
        .events
        .extend(members);
    score.assign_ids();
    let session = open(score, font);
    let member = at(&session, 0, 2);
    let mut mode = Mode::on(session, member);
    assert!(!mode.press("8"));

    mode.press(".");

    assert_eq!(mode.selected, [member]);
    assert_eq!(mode.current(), 2);
}

#[test]
fn mode_digit_on_a_grace_goes_to_its_note() {
    let font = font_or_skip!();
    let mut session = open(common("C4:4 D4:4 E4:4 F4:4 |"), font);
    let entry = session
        .grace_toggle(&[at(&session, 0, 0)])
        .expect("a grace of the next note");
    session.apply(entry.commands).expect("a good batch");
    let grace = entry.entered[0];
    let note = at(&session, 0, 0);
    let mut mode = Mode::on(session, grace);
    assert_eq!(mode.selected, [grace]);

    assert!(mode.press("16"));

    assert_eq!(mode.selected, [note]);
    assert_eq!(
        mode.lengths.caret(&mode.session).map(|caret| caret.onset),
        Some(Beats::default())
    );
}

#[test]
fn rest_grace_takes_44_steps() {
    let melody = melody(GRACE);
    let mut mode = played((3, 4), &melody, 16, font_or_skip!());
    assert_eq!(melody.len(), 36);

    give_lengths(&mut mode, &melody);

    assert_eq!(mode.presses, 44);
    // The last note is a half, and a rest fills its bar.
    assert_eq!(mode.read(), format!("{GRACE} r:4"));
    // From the first of the two tied notes in the seventh bar on.
    let from = mode
        .log
        .iter()
        .position(|(key, bar, token)| (key.as_str(), *bar, token.as_str()) == ("4", 6, "D5:8"))
        .expect("the A before them leads to the first of them")
        + 1;
    let table: Vec<(&str, usize, &str)> = mode.log[from..from + 7]
        .iter()
        .map(|(key, bar, token)| (key.as_str(), *bar, token.as_str()))
        .collect();
    assert_eq!(
        table,
        [
            // The second D, by itself though tied to from the third key on.
            ("2", 6, "D5:8"),
            (".", 7, "D5:8"),
            ("t", 7, "D5:8"),
            ("4", 7, "B4:8"),
            ("0", 7, "r:8"),
            ("4", 7, "B4:8"),
            ("4", 8, "D5:8"),
        ]
    );
}

#[test]
fn rest_goes_before_the_current_note() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4 |"), font);
    let third = at(&session, 0, 2);
    let mut mode = Mode::on(session, third);

    assert!(mode.press("0"));

    assert_eq!(mode.read(), "C4:4 D4:4 r:4 E4:4 | F4:4 r:4 r:2");
    assert_eq!(mode.current_token(), (0, "r:4".to_owned()));
    // On a rest it does nothing.
    assert_eq!(mode.step(LengthKey::Rest), LengthStep::Ignored);
    // The rest takes its own length, and the note is next.
    mode.press("8");
    assert_eq!(mode.read(), "C4:4 D4:4 r:8 E4:4 F4:8~ | F4:8 r:8 r:4 r:2");
    assert_eq!(mode.current_token(), (0, "E4:4".to_owned()));
}

#[test]
fn rest_has_the_value_of_the_whole_note_undotted() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4~ | F4:2 r:2 |"), font);
    let cut = at(&session, 0, 3);
    let mut mode = Mode::on(session, cut);

    mode.press("0");

    // Three quarters are a dotted half, and the rest a half.
    assert_eq!(mode.read(), "C4:4 D4:4 E4:4 r:4 | r:4 F4:2. | r:w");
}

#[test]
fn rest_in_a_tuplet_is_refused() {
    let font = font_or_skip!();
    let session = open(tripled(), font);
    let member = at(&session, 0, 4);
    let mut mode = Mode::on(session, member);
    let before = json(&mode.session);

    assert_eq!(
        mode.step(LengthKey::Rest),
        LengthStep::Refused(LengthRefusal::NoRoomInTuplet)
    );
    assert_eq!(json(&mode.session), before);
}

#[test]
fn rest_twice_puts_in_one() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4 |"), font);
    let third = at(&session, 0, 2);
    let mut mode = Mode::on(session, third);
    mode.presses("0 >");
    let once = json(&mode.session);

    assert!(!mode.press("0"));

    assert_eq!(json(&mode.session), once);
    assert_eq!(mode.current_token(), (0, "r:4".to_owned()));
}

#[test]
fn rest_between_tied_notes_takes_the_tie_off() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4~ D4:4 E4:4 |"), font);
    let first = at(&session, 0, 1);
    let mut mode = Mode::on(session, first);
    mode.presses("4");
    assert_eq!(mode.current_token(), (0, "D4:4".to_owned()));

    mode.press("0");

    assert_eq!(mode.read(), "C4:4 D4:4 r:4 D4:4 | E4:4 r:4 r:2");
    assert!(mode.session.score().parts[0].spanners.is_empty());
}

#[test]
fn rest_in_free_time_grows_the_bar() {
    let font = font_or_skip!();
    let mut score = common("C4:4 D4:4~ D4:4 E4:4 |");
    score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    let session = open(score, font);
    let second = at(&session, 0, 2);
    let mut mode = Mode::on(session, second);

    mode.press("0");

    assert_eq!(voice(&mode.session, 0, 1), "C4:4 D4:4 r:4 D4:4 E4:4 | r:w");
    assert!(mode.session.score().parts[0].spanners.is_empty());
    // And shrinks again.
    mode.press("<");
    mode.lengths.touched();
    let delete = mode.step(LengthKey::Delete);
    assert!(matches!(
        delete,
        LengthStep::Done {
            changed: Some(_),
            ..
        }
    ));
    assert_eq!(voice(&mode.session, 0, 1), "C4:4 r:4 D4:4 E4:4 | r:w");
}

/// Presses Delete, which has no written key.
fn delete(mode: &mut Mode) -> bool {
    let before = bar_lengths(mode.session.score());
    let step = mode.step(LengthKey::Delete);
    assert_eq!(bar_lengths(mode.session.score())[..before.len()], before);
    match step {
        LengthStep::Done { changed, .. } => changed.is_some(),
        LengthStep::Ignored => false,
        step => panic!("refused: {step:?}"),
    }
}

#[test]
fn delete_closes_the_gap_over_barlines() {
    let font = font_or_skip!();
    let score = common("C4:4 D4:4 E4:4 F4:4 | G4:4 A4:4 r:2 |");
    let session = open(score.clone(), font);
    let second = at(&session, 0, 1);
    let mut mode = Mode::on(session, second);

    assert!(delete(&mut mode));

    assert_eq!(mode.read(), "C4:4 E4:4 F4:4 G4:4 | A4:4 r:4 r:2 | r:w");
    // The next is current.
    assert_eq!(mode.current_token(), (0, "E4:4".to_owned()));
    mode.history(false);
    same(&mode.session, &score);
    assert_eq!(mode.current_token(), (0, "D4:4".to_owned()));
}

#[test]
fn delete_moves_the_end_of_a_slur_to_the_note_left() {
    let font = font_or_skip!();
    let mut score = common("C4:4 D4:4 E4:4 F4:4 | G4:4 A4:4 r:2 |");
    let [from, to] = [0, 2].map(|index| chord_at(&score, 0, index).id);
    curve(&mut score, SpannerKind::Slur, from, to);
    let session = open(score.clone(), font);
    let third = at(&session, 0, 2);
    let mut mode = Mode::on(session, third);

    assert!(delete(&mut mode));

    assert_eq!(mode.read(), "C4:4 D4:4 F4:4 G4:4 | A4:4 r:4 r:2 | r:w");
    let [slur] = mode.session.score().parts[0].spanners[..] else {
        panic!("the slur stays");
    };
    let second = chord_at(mode.session.score(), 0, 1).id;
    assert_eq!((slur.from, slur.to), (from, second));
    mode.history(false);
    same(&mode.session, &score);
}

#[test]
fn delete_of_a_rest_pulls_the_music_up() {
    let font = font_or_skip!();
    let session = open(common("C4:4 r:4 D4:4 E4:4 | F4:4 r:4 r:2 |"), font);
    let rest = at(&session, 0, 1);
    let mut mode = Mode::on(session, rest);

    assert!(delete(&mut mode));

    assert_eq!(mode.read(), "C4:4 D4:4 E4:4 F4:4 | r:w | r:w");
    assert_eq!(mode.current_token(), (0, "D4:4".to_owned()));
    // The silence after the last note has nothing to pull up.
    let session = open(common("C4:4 D4:4 r:2 |"), font_or_skip!());
    let silence = at(&session, 0, 2);
    let mut mode = Mode::on(session, silence);
    assert!(!delete(&mut mode));
    assert_eq!(mode.read(), "C4:4 D4:4 r:2 | r:w");
}

#[test]
fn delete_takes_every_piece_of_a_cut_note() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4~ | F4:4 G4:4 r:2 |"), font);
    let tail = at(&session, 1, 0);
    let mut mode = Mode::on(session, tail);

    assert!(delete(&mut mode));

    assert_eq!(mode.read(), "C4:4 D4:4 E4:4 G4:4 | r:w | r:w");
    assert!(mode.session.score().parts[0].spanners.is_empty());
    assert_eq!(mode.current_token(), (0, "G4:4".to_owned()));
}

#[test]
fn delete_of_the_last_note_keeps_the_end() {
    let font = font_or_skip!();
    let score = common("C4:4 D4:4 E4:4 F4:4 | | G4:4 A4:4 B4:4 C5:4");
    let session = open(score.clone(), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    // The run now fills into the gap, up to the music after it.
    mode.presses("1 > >");
    assert_eq!(mode.current_token(), (1, "F4:4".to_owned()));

    assert!(delete(&mut mode));

    // The unit before is the last now, and current.
    assert_eq!(mode.current_token(), (1, "E4:4".to_owned()));
    mode.press("2");
    assert_eq!(mode.read(), "C4:1 | D4:4 E4:2 r:4 | G4:4 A4:4 B4:4 C5:4");
    let after = &mode.session.score().parts[0].staves[0].measures[2];
    assert_eq!(*after, score.parts[0].staves[0].measures[2]);
}

#[test]
fn delete_puts_hyphens_right() {
    let font = font_or_skip!();
    let mut score = common("C4:4 D4:4 E4:4 r:4 |");
    for (index, (text, syllabic)) in [
        ("al", Syllabic::Begin),
        ("le", Syllabic::Middle),
        ("lu", Syllabic::End),
    ]
    .into_iter()
    .enumerate()
    {
        chord_at_mut(&mut score, 0, index).lyrics = vec![Lyric {
            number: 1,
            text: text.to_owned(),
            syllabic,
            extend: false,
            align: LyricAlign::Center,
        }];
    }
    let session = open(score, font);
    let third = at(&session, 0, 2);
    let mut mode = Mode::on(session, third);

    assert!(delete(&mut mode));

    let sung = |mode: &Mode| -> Vec<(String, Syllabic)> {
        let bar = &mode.session.score().parts[0].staves[0].measures[0];
        bar.voices[0]
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => chord.lyrics.first(),
                Event::Rest(_) => None,
            })
            .map(|lyric| (lyric.text.clone(), lyric.syllabic))
            .collect()
    };
    assert_eq!(
        sung(&mode),
        [
            ("al".to_owned(), Syllabic::Begin),
            ("le".to_owned(), Syllabic::End)
        ]
    );
}

#[test]
fn delete_leaves_chord_names_in_place_and_keeps_a_dynamic() {
    let font = font_or_skip!();
    let mut score = common("C4:4 D4:4 E4:4 F4:4 |");
    let name = mark(DirectionKind::Harmony(
        Harmony::parse("G").expect("a chord name"),
    ));
    let soft = mark(DirectionKind::Dynamic("p".to_owned()));
    chord_at_mut(&mut score, 0, 1).directions = vec![name.clone(), soft.clone()];
    let session = open(score, font);
    let second = at(&session, 0, 1);
    let mut mode = Mode::on(session, second);

    assert!(delete(&mut mode));

    assert_eq!(mode.read(), "C4:4 E4:4 F4:4 r:4 | r:w");
    let bar = &mode.session.score().parts[0].staves[0].measures[0];
    assert_eq!(bar.voices[0].events[1].directions(), [name, soft]);
}

#[test]
fn delete_in_a_tuplet_leaves_a_rest() {
    let font = font_or_skip!();
    let session = open(tripled(), font);
    let member = at(&session, 0, 4);
    let mut mode = Mode::on(session, member);

    assert!(delete(&mut mode));

    let bar = &mode.session.score().parts[0].staves[0].measures[0];
    assert_eq!(bar.voices[0].events.len(), 6);
    assert!(matches!(bar.voices[0].events[4], Event::Rest(_)));
    assert_eq!(mode.selected, [bar.voices[0].events[4].id()]);
    assert!(!delete(&mut mode));
}

#[test]
fn delete_of_a_grace_goes_to_its_note() {
    let font = font_or_skip!();
    let mut session = open(common("C4:4 D4:4 E4:4 F4:4 |"), font);
    let entry = session
        .grace_toggle(&[at(&session, 0, 0)])
        .expect("a grace of the next note");
    session.apply(entry.commands).expect("a good batch");
    let grace = entry.entered[0];
    let note = at(&session, 0, 0);
    let mut mode = Mode::on(session, grace);

    assert!(delete(&mut mode));

    assert_eq!(mode.selected, [note]);
    assert!(mode.session.score().locate(grace).is_none());
}

/// Such a line does nothing, and moving its end to a note would turn it on.
#[test]
fn delete_drops_an_octave_line_that_ended_on_the_rest() {
    let font = font_or_skip!();
    let mut score = common("C5:4 D5:4 r:4 E5:4 |");
    let from = chord_at(&score, 0, 0).id;
    let to = score.parts[0].staves[0].measures[0].voices[0].events[2].id();
    curve(&mut score, SpannerKind::OctaveLine { octaves: 1 }, from, to);
    let session = open(score, font);
    let rest = at(&session, 0, 2);
    let mut mode = Mode::on(session, rest);

    assert!(delete(&mut mode));

    assert_eq!(mode.read(), "C5:4 D5:4 E5:4 r:4 | r:w");
    assert!(mode.session.score().parts[0].spanners.is_empty());
}

/// One-token events, a tuplet between brackets.
fn triplets(session: &Session) -> String {
    let score = session.score();
    let mut written = Vec::new();
    for (bar, measure) in score.parts[0].staves[0].measures.iter().enumerate() {
        if bar > 0 {
            written.push("|".to_owned());
        }
        for event in measure.voices.iter().flat_map(|voice| &voice.events) {
            let (starts, stops) = match event {
                Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop),
                Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop),
            };
            let token = token(score, event);
            written.push(format!(
                "{}{token}{}",
                if starts { "[" } else { "" },
                if stops { "]" } else { "" }
            ));
        }
    }
    written.join(" ")
}

#[test]
fn triplet_takes_the_next_two_notes() {
    let font = font_or_skip!();
    let session = open(common("C4:8 D4:8 E4:8 F4:8 r:2 |"), font);
    let before = json(&session);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);

    mode.presses("8");
    assert!(mode.press("9"));

    assert_eq!(
        triplets(&mode.session),
        "[C4:8 D4:8 E4:8] F4:8 r:8 r:2 | r:w"
    );
    // The note after it is current.
    assert_eq!(mode.current_token(), (0, "F4:8".to_owned()));
    assert_eq!(
        bar_lengths(mode.session.score()),
        vec![Beats::from_integer(1); 2]
    );
    mode.history(false);
    assert_eq!(json(&mode.session), before);
    // The note left is left again.
    assert_eq!(mode.current_token(), (0, "D4:8".to_owned()));
    mode.press("9");
    assert_eq!(
        triplets(&mode.session),
        "[C4:8 D4:8 E4:8] F4:8 r:8 r:2 | r:w"
    );
}

#[test]
fn triplet_gives_them_its_value() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:2 E4:8 F4:8 |"), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);

    mode.press("9");

    assert_eq!(
        triplets(&mode.session),
        "[C4:4 D4:4 E4:4] F4:8 r:8 r:4 | r:w"
    );
    assert_eq!(mode.current_token(), (0, "F4:8".to_owned()));
}

#[test]
fn triplet_takes_a_rest_as_a_member() {
    let font = font_or_skip!();
    // A rest of one member's value becomes it.
    let session = open(common("C4:8 r:8 E4:8 F4:8 r:2 |"), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    mode.press("9");
    assert_eq!(
        triplets(&mode.session),
        "[C4:8 r:8 E4:8] F4:8 r:8 r:2 | r:w"
    );

    // What a longer one has over stays behind the triplet.
    let session = open(common("C4:8 r:4 E4:8 F4:2 |"), font_or_skip!());
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    mode.press("9");
    assert_eq!(
        triplets(&mode.session),
        "[C4:8 r:8 E4:8] r:8 F4:2 r:8 | r:w"
    );

    // At the end of the music the silence is the last member.
    let session = open(common("C4:8 D4:8 r:4 r:2 |"), font_or_skip!());
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    mode.press("9");
    assert_eq!(triplets(&mode.session), "[C4:8 D4:8 r:8] r:4 r:2 | r:w");
    assert_eq!(mode.current_token(), (0, "r:8".to_owned()));
}

#[test]
fn triplet_moves_what_follows_up() {
    let font = font_or_skip!();
    let session = open(common("C4:4 D4:4 E4:4 F4:4 | G4:4 A4:4 r:2 |"), font);
    let score = session.score().clone();
    let second = at(&session, 0, 1);
    let mut mode = Mode::on(session, second);

    mode.press("9");

    assert_eq!(
        triplets(&mode.session),
        "C4:4 [D4:4 E4:4 F4:4] G4:4 | A4:4 r:4 r:2 | r:w"
    );
    assert_eq!(mode.current_token(), (0, "G4:4".to_owned()));
    mode.history(false);
    same(&mode.session, &score);
}

#[test]
fn triplet_again_takes_it_off() {
    let font = font_or_skip!();
    let session = open(common("C4:8 D4:8 E4:8 F4:8 r:2 |"), font);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    mode.presses("9");
    assert_eq!(mode.current_token(), (0, "F4:8".to_owned()));

    mode.press("9");

    // Every value is kept, and what follows moves back.
    assert_eq!(mode.read(), "C4:8 D4:8 E4:8 F4:8 r:2 | r:w");
    assert_eq!(triplets(&mode.session), mode.read());
    assert_eq!(mode.current_token(), (0, "F4:8".to_owned()));
    // And once more puts it back.
    mode.press("9");
    assert_eq!(
        triplets(&mode.session),
        "[C4:8 D4:8 E4:8] F4:8 r:8 r:2 | r:w"
    );

    // On a member, which stays current.
    let member = at(&mode.session, 0, 1);
    mode.selected = vec![member];
    mode.press("9");
    assert_eq!(mode.read(), "C4:8 D4:8 E4:8 F4:8 r:2 | r:w");
    assert_eq!(mode.current(), 1);
}

#[test]
fn triplet_over_a_barline_is_refused() {
    let font = font_or_skip!();
    let session = open(common("C4:2. D4:8 E4:8 | F4:4 r:4 r:2 |"), font);
    let last = at(&session, 0, 2);
    let before = json(&session);
    let mut mode = Mode::on(session, last);

    assert_eq!(
        mode.step(LengthKey::Tuplet),
        LengthStep::Refused(LengthRefusal::Crosses { number: 1 })
    );
    assert_eq!(json(&mode.session), before);

    // The notes may stand in two bars, where the triplet does not.
    mode.selected = vec![at(&mode.session, 0, 1)];
    mode.press("9");
    assert_eq!(
        triplets(&mode.session),
        "C4:2. [D4:8 E4:8 F4:8] | r:w | r:w"
    );
}

#[test]
fn triplet_of_a_dotted_note_is_refused() {
    let font = font_or_skip!();
    let session = open(common("C4:4. D4:8 E4:4 F4:4 |"), font);
    let before = json(&session);
    let first = at(&session, 0, 0);
    let mut mode = Mode::on(session, first);
    assert_eq!(
        mode.step(LengthKey::Tuplet),
        LengthStep::Refused(LengthRefusal::NotATuplet)
    );

    // Nor where two more are not there.
    mode.selected = vec![at(&mode.session, 0, 3)];
    assert_eq!(
        mode.step(LengthKey::Tuplet),
        LengthStep::Refused(LengthRefusal::NotATuplet)
    );
    assert_eq!(json(&mode.session), before);
}

impl Mode {
    /// A key of a keyboard going down and staying down.
    fn hold(&mut self, pitch: &str) -> LengthStep {
        let step = self.key(KeyEvent::Down(midi(pitches(pitch)[0])));
        assert_eq!(lint(self.session.score()), Vec::new());
        step
    }

    fn release(&mut self, pitch: &str) {
        let step = self.key(KeyEvent::Up(midi(pitches(pitch)[0])));
        assert_eq!(step, LengthStep::Ignored);
    }

    fn key(&mut self, event: KeyEvent) -> LengthStep {
        let step = self
            .lengths
            .key(&mut self.session, &self.selected, event, true)
            .expect("a good batch");
        if let LengthStep::Done { select, heard, .. } = &step {
            self.selected.clone_from(select);
            assert!(
                select
                    .iter()
                    .chain(heard)
                    .all(|&id| self.session.score().locate(id).is_some()),
                "what is selected and heard is there"
            );
        }
        step
    }

    /// Keys played one after another, each released before the next.
    fn play(&mut self, written: &str) {
        for pitch in written.split_whitespace() {
            self.presses += 1;
            let step = self.hold(pitch);
            assert!(matches!(step, LengthStep::Done { .. }), "{pitch}: {step:?}");
            self.release(pitch);
        }
    }

    /// Starts on the note or rest at `index` of the first bar.
    fn at_first_bar(written: &str, index: usize, font: SmuflFont) -> Mode {
        let session = open(common(written), font);
        let id = at(&session, 0, index);
        Mode::on(session, id)
    }
}

/// Starts on the note at `index` of a score of one staff.
fn mode_on(score: Score, index: usize, font: SmuflFont) -> Mode {
    let session = open(score, font);
    let id = at(&session, 0, index);
    Mode::on(session, id)
}

#[test]
fn played_key_puts_a_wrong_note_right_before_its_length() {
    let mut mode = Mode::at_first_bar("C4:8 D4:8 E4:8 F4:8 r:2 |", 0, font_or_skip!());

    mode.presses("4");
    mode.play("G4");
    // The key stays on the note it was for, and its length goes on.
    assert_eq!(mode.current(), 1);
    mode.presses("4");
    assert_eq!(mode.read(), "C4:4 G4:4 E4:8 F4:8 r:4 | r:w");

    // Two wrong notes in a row.
    mode.play("A4");
    mode.presses("4");
    mode.play("B4");
    mode.presses("4");
    assert_eq!(mode.read(), "C4:4 G4:4 A4:4 B4:4 | r:w");
}

#[test]
fn played_keys_run_over_a_finished_rhythm() {
    let mut mode = Mode::at_first_bar(
        "C4:4 C4:8 C4:8 C4:2 | C4:4. C4:8 C4:2 |",
        0,
        font_or_skip!(),
    );

    mode.play("E4 F4 G4 A4 B4 C5 D5");

    assert_eq!(mode.read(), "E4:4 F4:8 G4:8 A4:2 | B4:4. C5:8 D5:2 | r:w");
}

#[test]
fn played_keys_pass_rests() {
    let mut mode = Mode::at_first_bar("C4:4 r:4 C4:4 r:4 | r:w | r:2 C4:2 |", 0, font_or_skip!());

    mode.play("E4 F4 G4");

    assert_eq!(mode.read(), "E4:4 r:4 F4:4 r:4 | r:w | r:2 G4:2 | r:w");
    // None is left to go on to, and the last keeps its pitch.
    let before = json(&mode.session);
    assert_eq!(
        mode.hold("A4"),
        LengthStep::Refused(LengthRefusal::LastNote)
    );
    assert_eq!(json(&mode.session), before);
}

#[test]
fn played_key_changes_all_of_a_tied_note() {
    let font = font_or_skip!();
    let written = "C4:4 D4:4 E4:4 F4:4~ | F4:4~ F4:4 G4:2 |";
    let mut mode = Mode::at_first_bar(written, 3, font);

    mode.play("A4 B4");

    assert_eq!(mode.read(), "C4:4 D4:4 E4:4 A4:4~ | A4:4~ A4:4 B4:2 | r:w");

    // From a later piece, which an arrow or a click comes to, all change too.
    let session = open(common(written), font_or_skip!());
    let later = at(&session, 1, 1);
    let mut mode = Mode::on(session, later);
    mode.play("A4");
    assert_eq!(mode.read(), "C4:4 D4:4 E4:4 A4:4~ | A4:4~ A4:4 G4:2 | r:w");
}

#[test]
fn played_keys_held_together_make_a_chord() {
    let font = font_or_skip!();
    let mut mode = Mode::at_first_bar("C4:4 D4:4 E4:4 F4:4~ | F4:4 G4:4 r:2 |", 3, font);

    for pitch in ["A4", "C5", "E5"] {
        let step = mode.hold(pitch);
        let LengthStep::Done { heard, changed, .. } = step else {
            panic!("{step:?}");
        };
        assert!(changed.is_some());
        assert_eq!(heard.len(), 1);
    }
    // A key the chord has already adds nothing.
    assert_eq!(mode.hold("C5"), LengthStep::Ignored);
    for pitch in ["A4", "C5", "E5"] {
        mode.release(pitch);
    }

    let score = mode.session.score();
    for chord in [chord_at(score, 0, 3), chord_at(score, 1, 0)] {
        assert_eq!(chord.notes.len(), 3);
    }
    assert_eq!(score.parts[0].spanners.len(), 3);
    assert_eq!(mode.selected.len(), 6);
    // Once released, a key goes on.
    mode.play("B4");
    assert_eq!(chord_at(mode.session.score(), 1, 1).notes.len(), 1);
    // Each key is one step.
    mode.history(false);
    mode.history(false);
    assert_eq!(chord_at(mode.session.score(), 0, 3).notes.len(), 2);
}

#[test]
fn played_key_replaces_a_chord() {
    let font = font_or_skip!();
    let mut score = common("C4:4 D4:4~ D4:4 E4:4 |");
    for index in [1, 2] {
        let chord = chord_at_mut(&mut score, 0, index);
        let mut upper = chord.notes[0].clone();
        upper.id = Id::UNASSIGNED;
        upper.placement = Note::new(pitches("F4")[0]).placement;
        chord.notes.push(upper);
    }
    score.assign_ids();
    let upper = |score: &Score, index| chord_at(score, 0, index).notes[1].id;
    let (from, to) = (upper(&score, 1), upper(&score, 2));
    curve(&mut score, SpannerKind::Tie, from, to);
    // A glissando from the upper note goes on from the one that is left.
    let (from, to) = (upper(&score, 2), chord_at(&score, 0, 3).notes[0].id);
    let line = GlissandoLine::Straight;
    curve(&mut score, SpannerKind::Glissando { line }, from, to);
    let lower = chord_at(&score, 0, 1).notes[0].id;
    let mut mode = mode_on(score, 1, font);

    mode.play("G4");

    assert_eq!(mode.read(), "C4:4 G4:4~ G4:4 E4:4 | r:w");
    let score = mode.session.score();
    let part = &score.parts[0];
    assert_eq!(chord_at(score, 0, 1).notes.len(), 1);
    assert_eq!(chord_at(score, 0, 1).notes[0].id, lower);
    assert_eq!(part.spanners.len(), 2);
    let slide = part
        .spanners
        .iter()
        .find(|curve| curve.kind != SpannerKind::Tie)
        .expect("the glissando stays");
    assert_eq!(slide.from, chord_at(score, 0, 2).notes[0].id);
}

#[test]
fn played_key_on_a_rest_makes_a_note() {
    let font = font_or_skip!();
    let mut mode = Mode::at_first_bar("C4:4 r:4 D4:4 r:4 |", 1, font);
    mode.play("E4");
    assert_eq!(mode.read(), "C4:4 E4:4 D4:4 r:4 | r:w");
    assert_eq!(mode.current(), 1);
    // The next goes on.
    mode.play("F4");
    assert_eq!(mode.read(), "C4:4 E4:4 F4:4 r:4 | r:w");

    // Silence that no one value writes, over a barline.
    let mut mode = Mode::at_first_bar("C4:4 r:4 r:2 | r:8 D4:8 r:4 r:2 |", 1, font_or_skip!());
    mode.play("E4");
    assert_eq!(mode.read(), "C4:4 E4:4~ E4:2~ | E4:8 D4:8 r:4 r:2 | r:w");
    assert_eq!(mode.selected.len(), 3);

    // A missing note: a rest put in, played on, and given its length.
    let mut mode = Mode::at_first_bar("C4:4 E4:4 r:2 |", 1, font_or_skip!());
    mode.presses("0");
    mode.play("D4");
    mode.presses("4");
    assert_eq!(mode.read(), "C4:4 D4:4 E4:4 r:4 | r:w");

    // A bar of silence, and a member of a tuplet.
    let session = open(common("C4:4 D4:4 E4:4 F4:4 | r:w |"), font_or_skip!());
    let whole = at(&session, 1, 0);
    let mut mode = Mode::on(session, whole);
    mode.play("G4");
    assert_eq!(mode.read(), "C4:4 D4:4 E4:4 F4:4 | G4:1 | r:w");
    let mut mode = Mode::at_first_bar("C4:8 r:8 E4:8 F4:8 r:2 |", 0, font_or_skip!());
    mode.presses("9 < <");
    assert_eq!(mode.current_token(), (0, "r:8".to_owned()));
    mode.play("D4");
    assert_eq!(
        triplets(&mode.session),
        "[C4:8 D4:8 E4:8] F4:8 r:8 r:2 | r:w"
    );
}

#[test]
fn played_key_keeps_lyrics_and_slurs() {
    let font = font_or_skip!();
    let mut score = common("C4:4 D4:4 E4:4 F4:4 |");
    chord_at_mut(&mut score, 0, 1).lyrics.push(Lyric {
        text: "la".to_owned(),
        syllabic: Syllabic::Single,
        number: 1,
        extend: false,
        align: LyricAlign::default(),
    });
    let chord = chord_at_mut(&mut score, 0, 1);
    chord.articulations.push(Articulation::Accent);
    let (from, to) = (chord_at(&score, 0, 0).id, chord_at(&score, 0, 1).id);
    curve(&mut score, SpannerKind::Slur, from, to);
    let had = chord_at(&score, 0, 1).clone();
    let mut mode = mode_on(score, 1, font);

    mode.play("G4");

    let chord = chord_at(mode.session.score(), 0, 1);
    assert_eq!(chord.lyrics, had.lyrics);
    assert_eq!(chord.articulations, had.articulations);
    assert_eq!(chord.id, to);
    assert_eq!(mode.session.score().parts[0].spanners.len(), 1);
}

#[test]
fn played_key_prints_the_signs_needed() {
    let font = font_or_skip!();
    let mut mode = Mode::at_first_bar("C4:4 D4:4 F4:4 F4:4 |", 1, font);

    mode.play("F#4");

    // The F after it needs a natural now.
    assert_eq!(mode.read(), "C4:4 F#4!:4 F4!:4 F4:4 | r:w");
    // And no longer once the sharp is played over.
    let session = open(common("C4:4 F#4!:4 F4!:4 F4:4 |"), font_or_skip!());
    let second = at(&session, 0, 1);
    let mut mode = Mode::on(session, second);
    mode.play("D4");
    assert_eq!(mode.read(), "C4:4 D4:4 F4:4 F4:4 | r:w");

    // The same pitch changes nothing, and the next key goes on.
    let mut mode = Mode::at_first_bar("C4:4 D4:4 E4:4 F4:4 |", 0, font_or_skip!());
    let before = json(&mode.session);
    let step = mode.hold("C4");
    assert!(
        matches!(&step, LengthStep::Done { changed: None, heard, .. } if heard.len() == 1),
        "{step:?}"
    );
    mode.release("C4");
    assert_eq!(json(&mode.session), before);
    mode.play("G4");
    assert_eq!(mode.read(), "C4:4 G4:4 E4:4 F4:4 | r:w");
}

#[test]
fn played_key_on_a_drum_staff() {
    let font = font_or_skip!();
    let mut score = common("r:4 r:4 r:2 |");
    score.parts[0].staves[0].measures[0].attributes.clef = Some(Clef::PERCUSSION);
    let mut mode = mode_on(score, 0, font);

    let snare = mode.key(KeyEvent::Down(38));
    assert!(matches!(snare, LengthStep::Done { .. }), "{snare:?}");
    mode.key(KeyEvent::Up(38));
    let note = &chord_at(mode.session.score(), 0, 0).notes[0];
    assert!(matches!(
        note.placement,
        NotePlacement::Unpitched {
            sound: Some(38),
            ..
        }
    ));
    // A key with no drum.
    mode.lengths.touched();
    let before = json(&mode.session);
    assert_eq!(
        mode.key(KeyEvent::Down(12)),
        LengthStep::Refused(LengthRefusal::NoPlace)
    );
    assert_eq!(json(&mode.session), before);
}

#[test]
fn played_key_in_a_transposing_part() {
    let font = font_or_skip!();
    let mut score = common("C4:4 D4:4 E4:4 F4:4 |");
    // A clarinet in B flat.
    score.parts[0].transpose = Some(Transpose {
        diatonic: -1,
        chromatic: -2,
        octave_change: 0,
    });
    let mut mode = mode_on(score, 0, font);

    mode.play("A#4");

    assert_eq!(mode.read(), "C5:4 D4:4 E4:4 F4:4 | r:w");
}

#[test]
fn played_key_after_the_last_length_is_refused() {
    let font = font_or_skip!();
    let mut mode = Mode::at_first_bar("C4:8 D4:8 r:4 r:2 |", 0, font);
    mode.presses("4 4");
    let before = json(&mode.session);

    assert_eq!(
        mode.hold("A4"),
        LengthStep::Refused(LengthRefusal::LastNote)
    );
    assert_eq!(json(&mode.session), before);
    mode.release("A4");
    // Nor after a dot on it.
    mode.presses(".");
    assert_eq!(
        mode.hold("A4"),
        LengthStep::Refused(LengthRefusal::LastNote)
    );
    mode.release("A4");

    // Before a gap, the music after it is not played over.
    let mut mode = Mode::at_first_bar(
        "C4:8 r:8 r:4 r:2 | r:w | D4:4 r:4 r:2 |",
        0,
        font_or_skip!(),
    );
    mode.presses("4");
    assert_eq!(
        mode.hold("A4"),
        LengthStep::Refused(LengthRefusal::LastNote)
    );
    mode.release("A4");
    // A click on it says it is meant.
    mode.lengths.touched();
    mode.play("B4");
    assert_eq!(mode.read(), "B4:4 r:4 r:2 | r:w | D4:4 r:4 r:2 | r:w");
}

#[test]
fn played_key_undone_can_be_played_again() {
    let font = font_or_skip!();
    let mut mode = Mode::at_first_bar("C4:4 D4:4 E4:4 F4:4 |", 0, font);
    let start = json(&mode.session);
    mode.play("A4");
    mode.history(false);
    assert_eq!(json(&mode.session), start);
    mode.play("G4");
    assert_eq!(mode.read(), "G4:4 D4:4 E4:4 F4:4 | r:w");

    // One gone on to is gone on to again.
    mode.play("A4");
    mode.history(false);
    mode.play("B4");
    assert_eq!(mode.read(), "G4:4 B4:4 E4:4 F4:4 | r:w");
    mode.history(false);
    mode.history(false);
    mode.history(true);
    mode.history(true);
    mode.play("C5");
    assert_eq!(mode.read(), "G4:4 B4:4 C5:4 F4:4 | r:w");

    // Any other key and the next one stays on the current note.
    mode.presses("> <");
    mode.play("D5");
    assert_eq!(mode.read(), "G4:4 B4:4 D5:4 F4:4 | r:w");
}
