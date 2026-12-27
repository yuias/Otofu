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
    DirectionKind, Duration, Event, Fermata, Hairpin, Harmony, Id, Key, Lyric, LyricAlign, Note,
    NoteValue, Pitch, Rest, Score, Spanner, SpannerKind, Step, Syllabic, TimeSignature,
    TupletRatio, Voice,
};
use otofu_session::{LengthRefusal, Moved, Session};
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
