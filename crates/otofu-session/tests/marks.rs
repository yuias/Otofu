//! Staff text, tempo marks, rehearsal marks and repeat signs, put on, changed
//! and taken off.

use otofu_document::Document;
use otofu_drawlist::Rect;
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::{Attached, Layout, MarkKind, MarkRole, Source};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Beats, Chord, Command, Direction, DirectionAlign, DirectionKind, Duration, Enclosure, Event,
    Grace, Id, Located, Lyric, LyricAlign, Measure, NoteValue, Part, Pitch, Placement, Rest, Score,
    Staff, Step, Syllabic, TimeSignature, Voice,
};
use otofu_session::{
    BarAt, BarRange, MarkChange, RehearsalStyle, RepeatSign, Session, StaffText, TempoText,
    TextKind, View,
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

const SIGNS: [RepeatSign; 8] = [
    RepeatSign::Segno,
    RepeatSign::Coda,
    RepeatSign::ToCoda,
    RepeatSign::Fine,
    RepeatSign::DcAlFine,
    RepeatSign::DcAlCoda,
    RepeatSign::DsAlFine,
    RepeatSign::DsAlCoda,
];

fn note(value: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 5),
        Duration::new(value),
    ))
}

fn quarters() -> Vec<Event> {
    (0..4).map(|_| note(NoteValue::Quarter)).collect()
}

fn whole() -> Vec<Event> {
    vec![note(NoteValue::Whole)]
}

fn silent() -> Vec<Event> {
    vec![Event::Rest(Rest::new(Duration::new(NoteValue::Whole)))]
}

/// A score of one staff to a part, each given as the events of voice 1 of its
/// bars, in four-four.
fn scored(parts: Vec<Vec<Vec<Event>>>) -> Score {
    let parts = parts
        .into_iter()
        .enumerate()
        .map(|(number, bars)| {
            let measures = bars
                .into_iter()
                .enumerate()
                .map(|(index, events)| {
                    let mut measure = Measure {
                        number: index as u32 + 1,
                        voices: vec![Voice { number: 1, events }],
                        ..Measure::default()
                    };
                    if index == 0 {
                        measure.attributes.time = Some(TimeSignature::new(4, 4));
                    }
                    measure
                })
                .collect();
            Part {
                source_id: format!("P{}", number + 1),
                staves: vec![Staff::new(measures)],
                ..Part::default()
            }
        })
        .collect();
    let mut score = Score {
        parts,
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// One part of `count` bars of quarters.
fn plain(count: usize) -> Score {
    scored(vec![(0..count).map(|_| quarters()).collect()])
}

fn put(score: &mut Score, part: usize, bar: usize, event: usize, direction: Direction) {
    score.parts[part].staves[0].measures[bar].voices[0].events[event]
        .directions_mut()
        .push(direction);
}

fn direction(kind: DirectionKind) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }
}

fn enclosed(text: &str, enclosure: Enclosure) -> Direction {
    direction(DirectionKind::Rehearsal {
        text: text.to_owned(),
        enclosure,
    })
}

fn letter(text: &str) -> Direction {
    enclosed(text, Enclosure::Rectangle)
}

fn words(text: &str, bold: bool) -> Direction {
    direction(DirectionKind::Words {
        text: text.to_owned(),
        italic: false,
        bold,
        size: None,
    })
}

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

fn event(session: &Session, part: usize, bar: usize, index: usize) -> Id {
    session.score().parts[part].staves[0].measures[bar].voices[0].events[index].id()
}

fn held(session: &Session, part: usize, bar: usize, index: usize) -> [Source; 1] {
    [Source::new(event(session, part, bar, index))]
}

fn mark(id: Id, index: usize) -> Source {
    Source::attached(id, Attached::Direction, index)
}

fn directions(session: &Session, part: usize, bar: usize, index: usize) -> &[Direction] {
    session.score().parts[part].staves[0].measures[bar].voices[0].events[index].directions()
}

/// Every rehearsal mark of a part, as its bar and text.
fn letters(session: &Session, part: usize) -> Vec<(usize, String)> {
    session.score().parts[part].staves[0]
        .measures
        .iter()
        .enumerate()
        .flat_map(|(bar, measure)| {
            measure.voices[0]
                .events
                .iter()
                .flat_map(Event::directions)
                .filter_map(move |direction| match &direction.kind {
                    DirectionKind::Rehearsal { text, .. } => Some((bar, text.clone())),
                    _ => None,
                })
        })
        .collect()
}

fn run(marks: &[(usize, &str)]) -> Vec<(usize, String)> {
    marks
        .iter()
        .map(|&(bar, text)| (bar, text.to_owned()))
        .collect()
}

fn saved(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is writable")
}

/// Applies `commands`, having seen that they rewrite no list twice and that one
/// undo restores the score exactly.
fn applied(session: &mut Session, commands: Vec<Command>) {
    let mut events = HashSet::new();
    for command in &commands {
        if let Command::SetDirections { event, .. } = command {
            assert!(events.insert(*event), "one list is rewritten twice");
        }
    }
    let before = saved(session);
    session.apply(commands).expect("the batch applies");
    let after = saved(session);
    session.undo().expect("there is something to undo");
    assert_eq!(saved(session), before);
    session.redo().expect("there is something to redo");
    assert_eq!(saved(session), after);
}

fn set(session: &mut Session, held: &[Source], change: MarkChange) {
    let commands = session.mark_set(held, &change).expect("something changes");
    applied(session, commands);
}

fn sign(session: &mut Session, held: &[Source], sign: RepeatSign) {
    set(session, held, MarkChange::Repeat(sign));
}

fn rehearse(session: &mut Session, bar: usize, style: RehearsalStyle) {
    let at = held(session, 0, bar, 0);
    set(session, &at, MarkChange::Rehearsal(style));
}

fn erase(session: &mut Session, picks: &[Source]) -> Vec<Id> {
    let picks: Vec<_> = picks
        .iter()
        .map(|&source| (source, MarkRole::Direction))
        .collect();
    let erasure = session.erasure(&picks).expect("marks are erasable");
    applied(session, erasure.commands);
    erasure.owners
}

fn ink(session: &Session, source: Source) -> Vec<Rect> {
    (0..session.page_count())
        .flat_map(|page| session.within(page, Rect::new(-1e4, -1e4, 1e4, 1e4)))
        .filter(|target| target.source == source)
        .map(|target| target.rect)
        .collect()
}

fn ticked(session: &Session, held: &[Source]) -> Vec<RepeatSign> {
    session.place_marks(held).expect("offered").repeats
}

#[test]
fn sign_goes_on_the_top_staff_from_a_lower_part() {
    let score = scored(vec![
        vec![quarters(), quarters()],
        vec![quarters(), quarters()],
    ]);
    let mut session = opened(score, font_or_skip!());
    let lower = held(&session, 1, 1, 2);

    sign(&mut session, &lower, RepeatSign::Segno);
    assert_eq!(
        directions(&session, 0, 1, 0),
        [direction(DirectionKind::Segno)]
    );
    sign(&mut session, &lower, RepeatSign::Coda);
    assert_eq!(
        directions(&session, 0, 1, 0)[1],
        direction(DirectionKind::Coda)
    );
    sign(&mut session, &lower, RepeatSign::ToCoda);
    assert_eq!(
        directions(&session, 0, 1, 3),
        [Direction {
            offset: Beats::new(1, 4),
            align: Some(DirectionAlign::Right),
            ..words("To Coda", true)
        }]
    );
    assert!(
        session.score().parts[1].staves[0].measures[1].voices[0]
            .events
            .iter()
            .all(|event| event.directions().is_empty())
    );
    assert_eq!(
        ticked(&session, &lower),
        [RepeatSign::Segno, RepeatSign::Coda, RepeatSign::ToCoda]
    );
}

#[test]
fn sign_hangs_on_a_note_that_began_earlier() {
    let score = scored(vec![vec![whole()], vec![quarters()]]);
    let mut session = opened(score, font_or_skip!());
    let lower = held(&session, 1, 0, 2);

    sign(&mut session, &lower, RepeatSign::DcAlFine);
    assert_eq!(
        directions(&session, 0, 0, 0)[0].offset,
        Beats::from_integer(1)
    );

    // Of two voices whose last notes start together, the first voice's.
    let halves = || vec![note(NoteValue::Half), note(NoteValue::Half)];
    let mut score = scored(vec![vec![halves()]]);
    score.parts[0].staves[0].measures[0].voices.insert(
        0,
        Voice {
            number: 2,
            events: halves(),
        },
    );
    score.assign_ids();
    let mut session = opened(score, font_or_skip!());
    let voices = &session.score().parts[0].staves[0].measures[0].voices;
    let (second, first) = (voices[0].events[1].id(), voices[1].events[1].id());
    sign(&mut session, &[Source::new(second)], RepeatSign::Fine);
    let score = session.score();
    let Some(Located::Chord(at)) = score.locate(first) else {
        panic!("the note is there");
    };
    let hung = score.event(at).expect("located").directions();
    assert_eq!(hung.len(), 1);
    assert_eq!(hung[0].offset, Beats::new(1, 2));
}

#[test]
fn sign_from_selected_bars_takes_the_first() {
    let mut session = opened(plain(4), font_or_skip!());
    let range = BarRange {
        from: BarAt {
            part: 0,
            staff: 0,
            measure: 2,
        },
        to: BarAt {
            part: 0,
            staff: 0,
            measure: 1,
        },
        stack: false,
    };
    let selected: Vec<Source> = session
        .bars_held(&range)
        .expect("drawn")
        .ids
        .into_iter()
        .rev()
        .map(Source::new)
        .collect();

    sign(&mut session, &selected, RepeatSign::Coda);
    assert_eq!(
        directions(&session, 0, 1, 0),
        [direction(DirectionKind::Coda)]
    );
}

#[test]
fn sign_comes_off_again() {
    let mut session = opened(plain(2), font_or_skip!());
    let at = held(&session, 0, 1, 1);
    let empty = saved(&session);
    for chosen in SIGNS {
        sign(&mut session, &at, chosen);
        assert_eq!(ticked(&session, &at), [chosen]);
        sign(&mut session, &at, chosen);
        assert!(ticked(&session, &at).is_empty());
        assert_eq!(saved(&session), empty, "{chosen:?}");
    }

    // Imported ones are found wherever they stand in the bar, in any case;
    // words that are not bold are not the sign.
    let mut score = plain(1);
    put(&mut score, 0, 0, 1, direction(DirectionKind::Segno));
    put(&mut score, 0, 0, 2, words("d.c. AL FINE", true));
    put(&mut score, 0, 0, 3, words("Fine", false));
    let mut session = opened(score, font_or_skip!());
    let at = held(&session, 0, 0, 0);
    assert_eq!(
        ticked(&session, &at),
        [RepeatSign::Segno, RepeatSign::DcAlFine]
    );
    sign(&mut session, &at, RepeatSign::Segno);
    sign(&mut session, &at, RepeatSign::DcAlFine);
    assert!(directions(&session, 0, 0, 1).is_empty());
    assert!(directions(&session, 0, 0, 2).is_empty());
    assert_eq!(directions(&session, 0, 0, 3), [words("Fine", false)]);
}

#[test]
fn sign_held_alone_is_its_own_place() {
    let mut score = scored(vec![vec![quarters()], vec![quarters()]]);
    put(&mut score, 1, 0, 2, direction(DirectionKind::Segno));
    let metronome = DirectionKind::Metronome {
        beat: NoteValue::Quarter,
        dots: 0,
        per_minute: "120".into(),
        parentheses: false,
    };
    put(&mut score, 1, 0, 1, direction(metronome));
    put(
        &mut score,
        1,
        0,
        3,
        Direction {
            offset: Beats::new(-1, 8),
            ..letter("A")
        },
    );
    let mut session = opened(score, font_or_skip!());
    let segno = [mark(event(&session, 1, 0, 2), 0)];
    let tempo = [mark(event(&session, 1, 0, 1), 0)];
    let rehearsal = [mark(event(&session, 1, 0, 3), 0)];

    assert!(session.place_marks(&tempo).expect("offered").metronome);
    let both = [tempo[0], segno[0]];
    assert!(!session.place_marks(&both).expect("offered").metronome);

    sign(&mut session, &segno, RepeatSign::Segno);
    assert!(directions(&session, 1, 0, 2).is_empty());
    assert!(directions(&session, 0, 0, 0).is_empty());

    assert_eq!(
        session.place_marks(&rehearsal).expect("offered").rehearsal,
        Some(RehearsalStyle::Letter)
    );
    set(
        &mut session,
        &rehearsal,
        MarkChange::Rehearsal(RehearsalStyle::Letter),
    );
    assert!(directions(&session, 1, 0, 3).is_empty());
    assert!(directions(&session, 0, 0, 0).is_empty());
}

#[test]
fn sign_of_another_kind_ignores_the_mark_held() {
    let mut score = scored(vec![vec![quarters()], vec![quarters()]]);
    put(&mut score, 1, 0, 2, letter("A"));
    let mut session = opened(score, font_or_skip!());
    let held_letter = [mark(event(&session, 1, 0, 2), 0)];

    // The words end the bar on the top staff, and are ticked from there.
    sign(&mut session, &held_letter, RepeatSign::Fine);
    assert_eq!(
        directions(&session, 0, 0, 3),
        [Direction {
            offset: Beats::new(1, 4),
            align: Some(DirectionAlign::Right),
            ..words("Fine", true)
        }]
    );
    assert_eq!(directions(&session, 1, 0, 2), [letter("A")]);
    assert_eq!(ticked(&session, &held_letter), [RepeatSign::Fine]);

    // And a letter goes to the start of the bar, whatever sign is held.
    let fine = [mark(event(&session, 0, 0, 3), 0)];
    assert_eq!(session.place_marks(&fine).expect("offered").rehearsal, None);
    set(
        &mut session,
        &fine,
        MarkChange::Rehearsal(RehearsalStyle::Letter),
    );
    assert_eq!(directions(&session, 0, 0, 0), [letter("A")]);
}

#[test]
fn sign_beside_a_held_sign_goes_to_its_own_end_of_the_bar() {
    let mut session = opened(plain(1), font_or_skip!());
    let first = held(&session, 0, 0, 0);
    sign(&mut session, &first, RepeatSign::Segno);
    let segno = [mark(event(&session, 0, 0, 0), 0)];
    sign(&mut session, &segno, RepeatSign::Fine);
    assert_eq!(directions(&session, 0, 0, 0).len(), 1);
    assert_eq!(directions(&session, 0, 0, 3).len(), 1);
    assert_eq!(
        ticked(&session, &segno),
        [RepeatSign::Segno, RepeatSign::Fine]
    );
}

#[test]
fn sign_words_end_at_the_barline() {
    let mut session = opened(plain(3), font_or_skip!());
    for (bar, chosen) in [(1, RepeatSign::DsAlCoda), (2, RepeatSign::Fine)] {
        let at = held(&session, 0, bar, 0);
        sign(&mut session, &at, chosen);
        let drawn = session.bars_in(
            0,
            &BarRange::one(BarAt {
                part: 0,
                staff: 0,
                measure: bar,
            }),
        )[0];
        let rects = ink(&session, mark(event(&session, 0, bar, 3), 0));
        let right = rects.iter().map(|rect| rect.right).fold(f32::MIN, f32::max);
        // At the end of a system the engraver keeps a little clear of the line.
        assert!(
            (drawn.right - 0.5..=drawn.right + 0.01).contains(&right),
            "{chosen:?} ends at {right}, the bar at {}",
            drawn.right
        );
    }
}

#[test]
fn sign_in_a_part_view_is_drawn() {
    let score = scored(vec![vec![quarters()], vec![quarters()]]);
    let mut session = opened(score, font_or_skip!());
    let part = session.score().parts[1].id;
    session.set_view(View::Part(part)).expect("a part");

    let at = held(&session, 1, 0, 2);
    sign(&mut session, &at, RepeatSign::Segno);
    assert_eq!(
        directions(&session, 0, 0, 0),
        [direction(DirectionKind::Segno)]
    );
    assert!(directions(&session, 1, 0, 0).is_empty());
    assert!(!ink(&session, mark(event(&session, 1, 0, 0), 0)).is_empty());
}

#[test]
fn sign_on_a_gathered_rest() {
    let score = scored(vec![
        (0..4).map(|_| quarters()).collect(),
        (0..4).map(|_| silent()).collect(),
    ]);
    let mut session = opened(score, font_or_skip!());
    let part = session.score().parts[1].id;
    session.set_view(View::Part(part)).expect("a part");
    let range = BarRange::one(BarAt {
        part: 1,
        staff: 0,
        measure: 0,
    });
    let gathered = session.bars_held(&range).expect("drawn").ids;
    assert_eq!(gathered.len(), 4, "the four bars are one rest");

    // What selecting the rest holds, and what a click on it names.
    let all: Vec<Source> = gathered.iter().copied().map(Source::new).collect();
    sign(&mut session, &all, RepeatSign::Segno);
    let first = held(&session, 1, 0, 0);
    sign(&mut session, &first, RepeatSign::Fine);
    // Both on the top staff of the score, at the start and end of its bar.
    assert_eq!(directions(&session, 0, 0, 0).len(), 1);
    assert_eq!(directions(&session, 0, 0, 3).len(), 1);
    assert!((1..4).all(|bar| directions(&session, 0, bar, 0).is_empty()));
    assert!((0..4).all(|bar| directions(&session, 1, bar, 0).is_empty()));
}

#[test]
fn sign_skips_a_hidden_top_staff() {
    let mut score = scored(vec![vec![silent()], vec![quarters()]]);
    score.parts[0].staves[0].measures[0].hidden_in_source = true;
    let mut session = opened(score, font_or_skip!());

    let at = held(&session, 1, 0, 1);
    sign(&mut session, &at, RepeatSign::Segno);
    assert!(directions(&session, 0, 0, 0).is_empty());
    assert_eq!(
        directions(&session, 1, 0, 0),
        [direction(DirectionKind::Segno)]
    );
}

#[test]
fn sign_needs_more_than_a_grace() {
    let mut score = plain(1);
    if let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] {
        chord.graces = vec![Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth)];
    }
    score.assign_ids();
    let session = opened(score, font_or_skip!());
    let Event::Chord(chord) = &session.score().parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        panic!("a chord");
    };
    let grace = [Source::new(chord.graces[0].notes[0].id)];

    let change = MarkChange::Repeat(RepeatSign::Segno);
    for held in [&grace[..], &[]] {
        assert_eq!(session.place_marks(held), None);
        assert_eq!(session.mark_set(held, &change), None);
    }
    // A note names its chord.
    assert!(
        session
            .place_marks(&[Source::new(chord.notes[0].id)])
            .is_some()
    );
}

#[test]
fn rehearsal_goes_to_the_start_of_the_bar() {
    let score = scored(vec![
        vec![quarters(), quarters()],
        vec![quarters(), quarters()],
    ]);
    let mut session = opened(score, font_or_skip!());
    let lower = held(&session, 1, 1, 2);

    set(
        &mut session,
        &lower,
        MarkChange::Rehearsal(RehearsalStyle::Letter),
    );
    assert_eq!(directions(&session, 0, 1, 0), [letter("A")]);
    assert_eq!(
        session.place_marks(&lower).expect("offered").rehearsal,
        Some(RehearsalStyle::Letter)
    );
}

#[test]
fn rehearsal_stands_by_moment_in_any_voice() {
    // Hung on the second note, back at the start of the bar.
    let mut score = plain(1);
    put(
        &mut score,
        0,
        0,
        1,
        Direction {
            offset: Beats::new(-1, 4),
            ..letter("A")
        },
    );
    let hung = score;
    // And on a second voice.
    let mut score = plain(1);
    let mut events = whole();
    events[0].directions_mut().push(letter("A"));
    score.parts[0].staves[0].measures[0]
        .voices
        .push(Voice { number: 2, events });
    score.assign_ids();

    for score in [hung, score] {
        let mut session = opened(score, font_or_skip!());
        let at = held(&session, 0, 0, 0);
        assert_eq!(
            session.place_marks(&at).expect("offered").rehearsal,
            Some(RehearsalStyle::Letter)
        );
        rehearse(&mut session, 0, RehearsalStyle::Letter);
        assert!(
            session.score().parts[0].staves[0].measures[0]
                .voices
                .iter()
                .flat_map(|voice| &voice.events)
                .all(|event| event.directions().is_empty())
        );
    }
}

#[test]
fn rehearsal_counts_each_style_apart() {
    use RehearsalStyle::{Letter, Measure, Number};
    let mut session = opened(plain(10), font_or_skip!());
    for (bar, style) in [
        (0, Letter),
        (4, Number),
        (5, Letter),
        (6, Number),
        (7, Measure),
        (8, Letter),
        (9, Number),
    ] {
        rehearse(&mut session, bar, style);
        let at = held(&session, 0, bar, 0);
        assert_eq!(
            session.place_marks(&at).expect("offered").rehearsal,
            Some(style)
        );
    }
    assert_eq!(
        letters(&session, 0),
        run(&[
            (0, "A"),
            (4, "1"),
            (5, "B"),
            (6, "2"),
            (7, "8"),
            (8, "C"),
            (9, "3")
        ])
    );
    assert_eq!(
        directions(&session, 0, 4, 0),
        [enclosed("1", Enclosure::Circle)]
    );
    assert_eq!(directions(&session, 0, 7, 0), [letter("8")]);
}

#[test]
fn rehearsal_after_z_doubles() {
    let mut score = plain(3);
    put(&mut score, 0, 0, 0, letter("Z"));
    let mut session = opened(score, font_or_skip!());
    rehearse(&mut session, 1, RehearsalStyle::Letter);
    rehearse(&mut session, 2, RehearsalStyle::Letter);
    assert_eq!(letters(&session, 0), run(&[(0, "Z"), (1, "AA"), (2, "BB")]));

    let mut score = plain(3);
    put(&mut score, 0, 0, 0, letter("Y"));
    put(&mut score, 0, 2, 0, letter("Z"));
    let mut session = opened(score, font_or_skip!());
    rehearse(&mut session, 1, RehearsalStyle::Letter);
    assert_eq!(letters(&session, 0), run(&[(0, "Y"), (1, "Z"), (2, "AA")]));
}

#[test]
fn rehearsal_takes_over_the_enclosure() {
    let mut score = plain(5);
    put(&mut score, 0, 0, 0, enclosed("A", Enclosure::Circle));
    put(&mut score, 0, 1, 0, enclosed("7", Enclosure::None));
    let mut session = opened(score, font_or_skip!());
    rehearse(&mut session, 3, RehearsalStyle::Letter);
    rehearse(&mut session, 4, RehearsalStyle::Number);
    assert_eq!(
        directions(&session, 0, 3, 0),
        [enclosed("B", Enclosure::Circle)]
    );
    assert_eq!(
        directions(&session, 0, 4, 0),
        [enclosed("8", Enclosure::None)]
    );
}

#[test]
fn rehearsal_put_between_moves_the_later_on() {
    let mut score = scored(vec![
        (0..5).map(|_| quarters()).collect(),
        (0..5).map(|_| quarters()).collect(),
    ]);
    for (bar, text) in [(0, "A"), (2, "B"), (3, "C"), (4, "D")] {
        put(&mut score, 0, bar, 0, letter(text));
    }
    // Another staff's copy of B, at another moment of the bar.
    put(&mut score, 1, 2, 1, letter("B"));
    let mut session = opened(score, font_or_skip!());

    rehearse(&mut session, 1, RehearsalStyle::Letter);
    assert_eq!(
        letters(&session, 0),
        run(&[(0, "A"), (1, "B"), (2, "C"), (3, "D"), (4, "E")])
    );
    assert_eq!(letters(&session, 1), run(&[(2, "C")]));
}

/// Five letters, C on a lower staff too, and a dynamic beside D.
fn lettered() -> Score {
    let mut score = scored(vec![
        (0..5).map(|_| quarters()).collect(),
        (0..5).map(|_| quarters()).collect(),
    ]);
    put(
        &mut score,
        0,
        3,
        0,
        direction(DirectionKind::Dynamic("f".into())),
    );
    for (bar, text) in ["A", "B", "C", "D", "E"].into_iter().enumerate() {
        put(&mut score, 0, bar, 0, letter(text));
    }
    put(&mut score, 1, 2, 0, letter("C"));
    score
}

#[test]
fn rehearsal_taken_off_moves_the_later_back() {
    let mut session = opened(lettered(), font_or_skip!());
    let moved = run(&[(0, "A"), (2, "B"), (3, "C"), (4, "D")]);

    // Choosing the item again.
    rehearse(&mut session, 1, RehearsalStyle::Letter);
    assert_eq!(letters(&session, 0), moved);
    assert_eq!(letters(&session, 1), run(&[(2, "B")]));
    session.undo().expect("undoable");

    // Delete, which selects what the mark stood on alone.
    let b = event(&session, 0, 1, 0);
    let owners = erase(&mut session, &[mark(b, 0)]);
    assert_eq!(letters(&session, 0), moved);
    assert_eq!(letters(&session, 1), run(&[(2, "B")]));
    assert_eq!(owners.len(), 1);
    session.undo().expect("undoable");

    // One copy takes the other with it.
    let below = event(&session, 1, 2, 0);
    erase(&mut session, &[mark(below, 0)]);
    assert_eq!(
        letters(&session, 0),
        run(&[(0, "A"), (1, "B"), (3, "C"), (4, "D")])
    );
    assert!(letters(&session, 1).is_empty());
    session.undo().expect("undoable");

    // Two letters at once, with a dynamic beside a letter that moves back.
    let [b, c, d] = [1, 2, 3].map(|bar| event(&session, 0, bar, 0));
    let owners = erase(&mut session, &[mark(c, 0), mark(d, 0), mark(b, 0)]);
    assert_eq!(letters(&session, 0), run(&[(0, "A"), (3, "B"), (4, "C")]));
    assert!(letters(&session, 1).is_empty());
    assert_eq!(directions(&session, 0, 3, 0), [letter("B")]);
    assert_eq!(owners.len(), 3);
}

#[test]
fn rehearsal_emptied_moves_the_later_back() {
    let mut session = opened(lettered(), font_or_skip!());
    let empty = |session: &mut Session, part, bar| {
        let id = event(session, part, bar, 0);
        let nth = mark(id, 0).nth;
        let commands = session
            .rewording(id, nth, MarkRole::Direction, "  ")
            .expect("a mark is retyped");
        applied(session, commands);
    };

    empty(&mut session, 0, 1);
    assert_eq!(
        letters(&session, 0),
        run(&[(0, "A"), (2, "B"), (3, "C"), (4, "D")])
    );
    assert_eq!(letters(&session, 1), run(&[(2, "B")]));
    session.undo().expect("undoable");

    // One copy takes the other with it.
    empty(&mut session, 1, 2);
    assert_eq!(
        letters(&session, 0),
        run(&[(0, "A"), (1, "B"), (3, "C"), (4, "D")])
    );
    assert!(letters(&session, 1).is_empty());
}

#[test]
fn rehearsal_numbers_in_a_row_from_the_first_bar() {
    use RehearsalStyle::Number;
    let mut session = opened(plain(3), font_or_skip!());
    for bar in 0..3 {
        rehearse(&mut session, bar, Number);
        let at = held(&session, 0, bar, 0);
        assert_eq!(
            session.place_marks(&at).expect("offered").rehearsal,
            Some(Number)
        );
    }
    assert_eq!(letters(&session, 0), run(&[(0, "1"), (1, "2"), (2, "3")]));

    // One put between moves the later on, and taking it off moves it back.
    rehearse(&mut session, 1, Number);
    assert_eq!(letters(&session, 0), run(&[(0, "1"), (2, "2")]));
    let between = saved(&session);
    rehearse(&mut session, 1, Number);
    assert_eq!(letters(&session, 0), run(&[(0, "1"), (1, "2"), (2, "3")]));
    rehearse(&mut session, 1, Number);
    assert_eq!(saved(&session), between);
}

#[test]
fn rehearsal_typed_by_hand_ends_the_run() {
    let mut score = plain(5);
    for (bar, text) in [(0, "A"), (2, "B"), (3, "Q"), (4, "C")] {
        put(&mut score, 0, bar, 0, letter(text));
    }
    let mut session = opened(score, font_or_skip!());
    rehearse(&mut session, 1, RehearsalStyle::Letter);
    assert_eq!(
        letters(&session, 0),
        run(&[(0, "A"), (1, "B"), (2, "C"), (3, "Q"), (4, "C")])
    );
    session.undo().expect("undoable");

    rehearse(&mut session, 0, RehearsalStyle::Letter);
    assert_eq!(letters(&session, 0), run(&[(2, "A"), (3, "Q"), (4, "C")]));
}

#[test]
fn rehearsal_of_another_style_is_replaced() {
    let mut score = plain(6);
    for (bar, text) in [(0, "A"), (1, "B"), (2, "C")] {
        put(&mut score, 0, bar, 0, letter(text));
    }
    put(&mut score, 0, 4, 0, enclosed("1", Enclosure::Circle));
    put(&mut score, 0, 5, 0, letter("Intro"));
    let mut session = opened(score, font_or_skip!());

    // The letters after it move back and the numbers after it move on.
    rehearse(&mut session, 1, RehearsalStyle::Number);
    assert_eq!(
        letters(&session, 0),
        run(&[(0, "A"), (1, "1"), (2, "B"), (4, "2"), (5, "Intro")])
    );
    assert_eq!(
        directions(&session, 0, 1, 0),
        [enclosed("1", Enclosure::Circle)]
    );

    rehearse(&mut session, 5, RehearsalStyle::Letter);
    assert_eq!(directions(&session, 0, 5, 0), [letter("C")]);
}

#[test]
fn rehearsal_read_as_another_style_still_comes_off() {
    let mut score = plain(4);
    put(&mut score, 0, 0, 0, letter("1"));
    put(&mut score, 0, 3, 0, letter("2"));
    let mut session = opened(score, font_or_skip!());
    let before = saved(&session);

    // Uncircled as the others are, "2" in bar 2 reads as that bar's number.
    rehearse(&mut session, 1, RehearsalStyle::Number);
    assert_eq!(letters(&session, 0), run(&[(0, "1"), (1, "2"), (3, "3")]));
    rehearse(&mut session, 1, RehearsalStyle::Number);
    assert_eq!(saved(&session), before);

    // And "1" in bar 1 as a number.
    let mut session = opened(plain(1), font_or_skip!());
    let empty = saved(&session);
    rehearse(&mut session, 0, RehearsalStyle::Measure);
    rehearse(&mut session, 0, RehearsalStyle::Measure);
    assert_eq!(saved(&session), empty);
}

fn text(said: &str, kind: TextKind) -> MarkChange {
    MarkChange::Text(StaffText {
        text: said.to_owned(),
        kind,
    })
}

fn pace(said: &str, per_minute: &str) -> TempoText {
    TempoText {
        text: said.to_owned(),
        beat: NoteValue::Quarter,
        dots: 0,
        per_minute: per_minute.to_owned(),
        parentheses: false,
    }
}

fn tempo(said: &str, per_minute: &str) -> MarkChange {
    MarkChange::Tempo(pace(said, per_minute))
}

/// Staff text as it is written: italic or not, and its side.
fn styled(said: &str, italic: bool, placement: Option<Placement>) -> Direction {
    Direction {
        placement,
        ..direction(DirectionKind::Words {
            text: said.to_owned(),
            italic,
            bold: false,
            size: None,
        })
    }
}

fn bold(said: &str) -> Direction {
    words(said, true)
}

/// A metronome mark beside its words.
fn beside(per_minute: &str) -> Direction {
    direction(DirectionKind::Metronome {
        beat: NoteValue::Quarter,
        dots: 0,
        per_minute: per_minute.to_owned(),
        parentheses: false,
    })
}

fn alone(per_minute: &str) -> Direction {
    Direction {
        align: Some(DirectionAlign::Left),
        ..beside(per_minute)
    }
}

/// The left and right edges of a mark's ink.
fn across(session: &Session, source: Source) -> (f32, f32) {
    let rects = ink(session, source);
    assert!(!rects.is_empty(), "the mark is drawn");
    (
        rects.iter().map(|rect| rect.left).fold(f32::MAX, f32::min),
        rects.iter().map(|rect| rect.right).fold(f32::MIN, f32::max),
    )
}

/// The heights the text and glyphs of a mark are set on.
fn baselines(session: &Session, source: Source) -> Vec<f32> {
    session
        .layout()
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .filter(|mark| mark.source == Some(source))
        .filter_map(|mark| match &mark.kind {
            MarkKind::Text(text) => Some(text.position.y),
            MarkKind::Glyph(glyph) => Some(glyph.position.y),
            _ => None,
        })
        .collect()
}

/// Whether the metronome mark at `metronome` of an event is drawn after the
/// words at `said`, on their baseline.
fn follows(session: &Session, id: Id, said: usize, metronome: usize) -> bool {
    let (_, end) = across(session, mark(id, said));
    let (start, _) = across(session, mark(id, metronome));
    let line = baselines(session, mark(id, said))[0];
    start >= end
        && baselines(session, mark(id, metronome))
            .iter()
            .all(|y| (y - line).abs() < 0.01)
}

fn opens_with(session: &Session, held: &[Source]) -> TempoText {
    session.place_marks(held).expect("offered").tempo
}

fn retype(session: &mut Session, id: Id, at: usize, said: &str) {
    let commands = session
        .rewording(id, mark(id, at).nth, MarkRole::Direction, said)
        .expect("words are retyped");
    applied(session, commands);
}

#[test]
fn text_expressive_goes_below_in_each_part() {
    let mut score = scored(vec![
        vec![quarters(), quarters()],
        vec![quarters(), quarters()],
    ]);
    let second = Staff::new(vec![Measure {
        voices: vec![Voice {
            number: 1,
            events: quarters(),
        }],
        ..Measure::new(1)
    }]);
    score.parts[0].staves.push(second);
    score.assign_ids();
    let mut session = opened(score, font_or_skip!());
    let below = session.score().parts[0].staves[1].measures[0].voices[0].events[0].id();
    // The later note of the top staff, one on the staff under it, and two bars
    // of the second part.
    let picks = [
        Source::new(event(&session, 0, 0, 2)),
        Source::new(below),
        Source::new(event(&session, 1, 1, 0)),
        Source::new(event(&session, 1, 0, 3)),
    ];
    let offered = session.place_marks(&picks).expect("offered");
    assert_eq!(offered.text.kind, TextKind::Expressive);
    assert_eq!(offered.text.text, "");

    set(&mut session, &picks, text(" dolce ", TextKind::Expressive));
    let dolce = styled("dolce", true, Some(Placement::Below));
    assert_eq!(directions(&session, 0, 0, 2), std::slice::from_ref(&dolce));
    assert_eq!(directions(&session, 1, 0, 3), std::slice::from_ref(&dolce));
    assert!(directions(&session, 1, 1, 0).is_empty());
    let lower = &session.score().parts[0].staves[1].measures[0].voices[0].events[0];
    assert!(lower.directions().is_empty());

    // More of it is added, on the note of the voice that is held.
    let mut score = plain(1);
    let mut events = whole();
    events[0].directions_mut().push(dolce.clone());
    score.parts[0].staves[0].measures[0]
        .voices
        .push(Voice { number: 2, events });
    score.assign_ids();
    let mut session = opened(score, font_or_skip!());
    let voice = |session: &Session| {
        session.score().parts[0].staves[0].measures[0].voices[1].events[0].clone()
    };
    let at = [Source::new(voice(&session).id())];
    set(&mut session, &at, text("dolce", TextKind::Expressive));
    assert_eq!(voice(&session).directions(), [dolce.clone(), dolce]);
}

#[test]
fn text_expressive_goes_above_lyrics() {
    let mut score = scored(vec![
        vec![quarters(), quarters()],
        vec![quarters(), quarters()],
    ]);
    // Sung in another bar than the one written on.
    if let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[1].voices[0].events[0] {
        chord.lyrics = vec![Lyric {
            number: 1,
            text: "la".into(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        }];
    }
    let mut session = opened(score, font_or_skip!());
    let picks = [
        Source::new(event(&session, 0, 0, 1)),
        Source::new(event(&session, 1, 0, 1)),
    ];
    set(&mut session, &picks, text("dolce", TextKind::Expressive));

    let sung = event(&session, 0, 0, 1);
    let unsung = event(&session, 1, 0, 1);
    assert_eq!(directions(&session, 0, 0, 1), [styled("dolce", true, None)]);
    assert_eq!(
        directions(&session, 1, 0, 1),
        [styled("dolce", true, Some(Placement::Below))]
    );
    let note = |id| {
        let Some(Located::Chord(at)) = session.score().locate(id) else {
            panic!("a chord");
        };
        let Some(Event::Chord(chord)) = session.score().event(at) else {
            panic!("a chord");
        };
        ink(&session, Source::new(chord.notes[0].id))[0]
    };
    assert!(ink(&session, mark(sung, 0))[0].bottom < note(sung).top);
    assert!(ink(&session, mark(unsung, 0))[0].top > note(unsung).bottom);
}

#[test]
fn text_technique_is_upright_above() {
    let mut session = opened(plain(1), font_or_skip!());
    let at = held(&session, 0, 0, 1);
    set(&mut session, &at, text("pizz.", TextKind::Technique));
    set(&mut session, &at, text("arco", TextKind::Technique));
    assert_eq!(
        directions(&session, 0, 0, 1),
        [styled("pizz.", false, None), styled("arco", false, None)]
    );
    let id = event(&session, 0, 0, 1);
    let Event::Chord(chord) = &session.score().parts[0].staves[0].measures[0].voices[0].events[1]
    else {
        panic!("a chord");
    };
    let note = ink(&session, Source::new(chord.notes[0].id))[0];
    assert!(ink(&session, mark(id, 0))[0].bottom < note.top);
}

#[test]
fn text_alteration_goes_on_the_top_staff() {
    let score = scored(vec![vec![whole()], vec![quarters()]]);
    let mut session = opened(score, font_or_skip!());
    // The earliest held, at the third beat, under a whole note.
    let picks = [
        Source::new(event(&session, 1, 0, 3)),
        Source::new(event(&session, 1, 0, 2)),
    ];
    set(
        &mut session,
        &picks,
        text("rit.", TextKind::TempoAlteration),
    );
    assert_eq!(
        directions(&session, 0, 0, 0),
        [Direction {
            offset: Beats::new(1, 2),
            ..styled("rit.", true, Some(Placement::Above))
        }]
    );
    assert!((0..4).all(|index| directions(&session, 1, 0, index).is_empty()));
}

#[test]
fn text_held_alone_is_changed_and_keeps_its_size() {
    let sized = Direction {
        kind: DirectionKind::Words {
            text: "dolce".into(),
            italic: true,
            bold: false,
            size: Some(1400),
        },
        placement: Some(Placement::Below),
        source_height: Some(-60),
        offset: Beats::new(1, 8),
        shift: 5,
        align: None,
    };
    let said = |said: &str, italic, placement, source_height| Direction {
        kind: DirectionKind::Words {
            text: said.into(),
            italic,
            bold: false,
            size: Some(1400),
        },
        placement,
        source_height,
        ..sized.clone()
    };
    let mut score = scored(vec![vec![quarters()], vec![quarters()]]);
    put(&mut score, 1, 0, 2, sized.clone());
    let mut session = opened(score, font_or_skip!());
    let at = [mark(event(&session, 1, 0, 2), 0)];
    let offered = |session: &Session| session.place_marks(&at).expect("offered").text;

    assert_eq!(
        offered(&session),
        StaffText {
            text: "dolce".into(),
            kind: TextKind::Expressive,
        }
    );
    assert_eq!(
        session.mark_set(&at, &text(" dolce", TextKind::Expressive)),
        None
    );
    // Only the text, with the file's side and height.
    set(&mut session, &at, text("con moto", TextKind::Expressive));
    assert_eq!(
        directions(&session, 1, 0, 2),
        [said("con moto", true, Some(Placement::Below), Some(-60))]
    );
    assert_eq!(session.still_picked(&at, &[]), at);

    for (kind, italic, placement) in [
        (TextKind::Technique, false, None),
        (TextKind::TempoAlteration, true, Some(Placement::Above)),
        (TextKind::Expressive, true, Some(Placement::Below)),
    ] {
        set(&mut session, &at, text("con moto", kind));
        assert_eq!(
            directions(&session, 1, 0, 2),
            [said("con moto", italic, placement, None)]
        );
        assert_eq!(offered(&session).kind, kind);
    }

    // Emptied, it goes.
    set(&mut session, &at, text("  ", TextKind::Expressive));
    assert!(directions(&session, 1, 0, 2).is_empty());
    assert!(directions(&session, 0, 0, 0).is_empty());

    // Tempo words and "Fine" held are not changed: the text is added where
    // they stand.
    let mut score = scored(vec![vec![quarters()], vec![quarters()]]);
    put(&mut score, 1, 0, 2, bold("Allegro"));
    put(&mut score, 1, 0, 1, bold("Fine"));
    let mut session = opened(score, font_or_skip!());
    for (index, was) in [(2, bold("Allegro")), (1, bold("Fine"))] {
        let at = [mark(event(&session, 1, 0, index), 0)];
        let offered = session.place_marks(&at).expect("offered").text;
        assert_eq!(offered.text, "");
        assert_eq!(offered.kind, TextKind::Expressive);
        set(&mut session, &at, text("pizz.", TextKind::Technique));
        assert_eq!(
            directions(&session, 1, 0, index),
            [was, styled("pizz.", false, None)]
        );
    }
}

#[test]
fn text_blank_adds_nothing() {
    let mut score = plain(1);
    put(&mut score, 0, 0, 1, beside("120"));
    let session = opened(score, font_or_skip!());
    let note = held(&session, 0, 0, 0);
    let metronome = [mark(event(&session, 0, 0, 1), 0)];
    for kind in [
        TextKind::Expressive,
        TextKind::Technique,
        TextKind::TempoAlteration,
    ] {
        for held in [&note[..], &metronome] {
            assert_eq!(session.mark_set(held, &text("", kind)), None);
            assert_eq!(session.mark_set(held, &text("  ", kind)), None);
        }
        assert_eq!(session.mark_set(&[], &text("dolce", kind)), None);
    }
}

#[test]
fn text_does_not_join_a_metronome() {
    let mut score = scored(vec![
        vec![quarters(), quarters(), quarters()],
        vec![quarters(), quarters(), quarters()],
    ]);
    put(&mut score, 0, 0, 1, beside("120"));
    // With words of its own.
    put(&mut score, 0, 1, 0, bold("Allegro"));
    put(&mut score, 0, 1, 0, beside("96"));
    // On another voice than the text goes to.
    let mut events = whole();
    events[0].directions_mut().push(beside("72"));
    score.parts[0].staves[0].measures[2]
        .voices
        .push(Voice { number: 2, events });
    score.assign_ids();
    let mut session = opened(score, font_or_skip!());

    // The metronome mark held is its own place, and stays held.
    let id = event(&session, 0, 0, 1);
    let at = [mark(id, 0)];
    let change = text("pizz.", TextKind::Technique);
    let commands = session.mark_set(&at, &change).expect("something changes");
    assert_eq!(session.still_picked(&at, &commands), at);
    applied(&mut session, commands);
    assert_eq!(
        directions(&session, 0, 0, 1),
        [alone("120"), styled("pizz.", false, None)]
    );
    assert!(!follows(&session, id, 1, 0));

    let first = held(&session, 0, 1, 0);
    set(&mut session, &first, change.clone());
    assert_eq!(
        directions(&session, 0, 1, 0),
        [bold("Allegro"), beside("96"), styled("pizz.", false, None)]
    );

    let third = held(&session, 0, 2, 0);
    set(&mut session, &third, change.clone());
    let voice = &session.score().parts[0].staves[0].measures[2].voices[1];
    assert_eq!(voice.events[0].directions(), [alone("72")]);

    // Words turned to the metronome's side do not join it either.
    let mut score = plain(1);
    put(&mut score, 0, 0, 0, beside("120"));
    put(
        &mut score,
        0,
        0,
        0,
        styled("dolce", true, Some(Placement::Below)),
    );
    let mut session = opened(score, font_or_skip!());
    let id = event(&session, 0, 0, 0);
    set(&mut session, &[mark(id, 1)], change);
    assert_eq!(
        directions(&session, 0, 0, 0),
        [alone("120"), styled("pizz.", false, None)]
    );

    // A metronome mark on a lower staff takes the text to its own staff.
    let mut score = scored(vec![vec![quarters()], vec![quarters()]]);
    put(&mut score, 1, 0, 2, alone("60"));
    let mut session = opened(score, font_or_skip!());
    let at = [mark(event(&session, 1, 0, 2), 0)];
    set(&mut session, &at, text("dolce", TextKind::Expressive));
    assert_eq!(directions(&session, 1, 0, 2).len(), 2);
    assert!(directions(&session, 0, 0, 2).is_empty());
}

#[test]
fn tempo_words_stand_before_the_metronome() {
    let score = scored(vec![
        vec![quarters(), quarters()],
        vec![quarters(), quarters()],
    ]);
    let mut session = opened(score, font_or_skip!());
    let lower = held(&session, 1, 0, 2);
    set(&mut session, &lower, tempo("Allegro", "120"));
    assert_eq!(
        directions(&session, 0, 0, 2),
        [bold("Allegro"), beside("120")]
    );
    assert!(directions(&session, 1, 0, 2).is_empty());
    assert!(follows(&session, event(&session, 0, 0, 2), 0, 1));

    // Alone, the metronome mark stays at its note, after "dolce" as well.
    let at = held(&session, 0, 1, 0);
    set(&mut session, &at, text("dolce", TextKind::Technique));
    set(&mut session, &at, tempo("", "60"));
    assert_eq!(
        directions(&session, 0, 1, 0),
        [styled("dolce", false, None), alone("60")]
    );
    assert!(!follows(&session, event(&session, 0, 1, 0), 0, 1));

    let words_only = held(&session, 0, 1, 2);
    set(&mut session, &words_only, tempo("Largo", ""));
    assert_eq!(directions(&session, 0, 1, 2), [bold("Largo")]);
}

#[test]
fn tempo_words_added_to_a_metronome_go_before_it() {
    let moved = Direction {
        placement: Some(Placement::Below),
        offset: Beats::new(1, 8),
        shift: 30,
        ..alone("120")
    };
    let mut score = plain(2);
    put(&mut score, 0, 0, 0, styled("dolce", false, None));
    put(&mut score, 0, 0, 0, alone("96"));
    put(&mut score, 0, 1, 0, moved.clone());
    let mut session = opened(score, font_or_skip!());

    let first = held(&session, 0, 0, 0);
    set(&mut session, &first, tempo("Allegro", "96"));
    assert_eq!(
        directions(&session, 0, 0, 0),
        [styled("dolce", false, None), bold("Allegro"), beside("96")]
    );
    assert!(follows(&session, event(&session, 0, 0, 0), 1, 2));

    let held_mark = [mark(event(&session, 0, 1, 0), 0)];
    set(&mut session, &held_mark, tempo("Allegro", "120"));
    let words = Direction {
        placement: moved.placement,
        offset: moved.offset,
        ..bold("Allegro")
    };
    let metronome = Direction {
        shift: 0,
        align: None,
        ..moved
    };
    assert_eq!(directions(&session, 0, 1, 0), [words, metronome]);
    assert!(follows(&session, event(&session, 0, 1, 0), 0, 1));

    // And a metronome mark added to words goes right after them.
    let mut score = plain(1);
    put(
        &mut score,
        0,
        0,
        0,
        Direction {
            align: Some(DirectionAlign::Center),
            ..bold("Allegro")
        },
    );
    put(&mut score, 0, 0, 0, styled("dolce", false, None));
    let mut session = opened(score, font_or_skip!());
    let at = held(&session, 0, 0, 0);
    set(&mut session, &at, tempo("Allegro", "120"));
    assert_eq!(
        directions(&session, 0, 0, 0),
        [bold("Allegro"), beside("120"), styled("dolce", false, None)]
    );
    assert!(follows(&session, event(&session, 0, 0, 0), 0, 1));
}

#[test]
fn tempo_opens_with_what_is_there() {
    let full = TempoText {
        text: "Andante".into(),
        beat: NoteValue::Half,
        dots: 1,
        per_minute: "c. 40".into(),
        parentheses: true,
    };
    let metronome = DirectionKind::Metronome {
        beat: full.beat,
        dots: full.dots,
        per_minute: full.per_minute.clone(),
        parentheses: full.parentheses,
    };
    let mut score = scored(vec![
        vec![quarters(), quarters(), quarters(), quarters()],
        vec![quarters(), quarters(), quarters(), quarters()],
    ]);
    // As a file may order them: the metronome first, or a dynamic between.
    put(&mut score, 0, 0, 0, direction(metronome.clone()));
    put(&mut score, 0, 0, 0, bold("Andante"));
    put(&mut score, 0, 1, 0, bold("Andante"));
    put(
        &mut score,
        0,
        1,
        0,
        direction(DirectionKind::Dynamic("p".into())),
    );
    put(&mut score, 0, 1, 0, direction(metronome.clone()));
    // Words that are not bold are its words where they are right before it.
    put(&mut score, 0, 2, 0, styled("Andante", false, None));
    put(&mut score, 0, 2, 0, direction(metronome));
    put(&mut score, 0, 3, 0, bold("Andante"));
    put(
        &mut score,
        1,
        3,
        2,
        styled("dolce", true, Some(Placement::Below)),
    );
    put(&mut score, 1, 3, 3, alone("50"));
    let mut session = opened(score, font_or_skip!());

    for bar in 0..3 {
        let at = held(&session, 1, bar, 0);
        assert_eq!(opens_with(&session, &at), full, "bar {bar}");
        assert!(!session.place_marks(&at).expect("offered").metronome);
    }
    let words_only = held(&session, 0, 3, 0);
    assert_eq!(opens_with(&session, &words_only), pace("Andante", ""));
    let empty = held(&session, 0, 0, 1);
    assert_eq!(opens_with(&session, &empty), pace("", ""));

    // A metronome mark held on a lower staff is its own place.
    let lower = [mark(event(&session, 1, 3, 3), 0)];
    assert_eq!(opens_with(&session, &lower), pace("", "50"));
    assert!(session.place_marks(&lower).expect("offered").metronome);
    set(&mut session, &lower, tempo("", "52"));
    assert_eq!(directions(&session, 1, 3, 3), [alone("52")]);

    // "dolce" held is no tempo mark: its note counts as held.
    let dolce = [mark(event(&session, 1, 3, 2), 0)];
    assert_eq!(opens_with(&session, &dolce), pace("", ""));
    set(&mut session, &dolce, tempo("Meno", ""));
    assert_eq!(directions(&session, 0, 3, 2), [bold("Meno")]);
    assert_eq!(directions(&session, 1, 3, 2).len(), 1);

    // "D.C. al Fine" is as bold, at the barline or where a file left it.
    for offset in [Beats::from_integer(1), Beats::default()] {
        let sign = Direction {
            offset,
            align: Some(DirectionAlign::Right),
            ..bold("D.C. al Fine")
        };
        let mut score = scored(vec![vec![whole()]]);
        put(&mut score, 0, 0, 0, sign.clone());
        let mut session = opened(score, font_or_skip!());
        let note = held(&session, 0, 0, 0);
        let held_sign = [mark(event(&session, 0, 0, 0), 0)];
        for at in [note, held_sign] {
            assert_eq!(opens_with(&session, &at), pace("", ""));
        }
        assert_eq!(session.mark_set(&note, &tempo("", "")), None);
        set(&mut session, &held_sign, tempo("Allegro", ""));
        assert_eq!(directions(&session, 0, 0, 0), [sign, bold("Allegro")]);
    }
}

#[test]
fn tempo_emptied_halves_go() {
    let mut score = plain(1);
    put(&mut score, 0, 0, 0, bold("Allegro"));
    put(&mut score, 0, 0, 0, beside("120"));
    put(&mut score, 0, 0, 0, letter("A"));
    let mut session = opened(score, font_or_skip!());
    let at = held(&session, 0, 0, 0);
    for (change, left) in [
        (tempo("  ", "120"), vec![alone("120"), letter("A")]),
        (tempo("Allegro", " "), vec![bold("Allegro"), letter("A")]),
        (tempo("", ""), vec![letter("A")]),
    ] {
        set(&mut session, &at, change);
        assert_eq!(directions(&session, 0, 0, 0), left);
        session.undo().expect("undoable");
    }

    // One half for the other.
    set(&mut session, &at, tempo("Allegro", ""));
    set(&mut session, &at, tempo("", "120"));
    assert_eq!(directions(&session, 0, 0, 0), [alone("120"), letter("A")]);
    set(&mut session, &at, tempo("Presto", ""));
    assert_eq!(directions(&session, 0, 0, 0), [bold("Presto"), letter("A")]);
}

#[test]
fn tempo_unchanged_is_no_step() {
    let dynamic = direction(DirectionKind::Dynamic("p".into()));
    let mut score = plain(4);
    // With the spaces a file may leave.
    put(&mut score, 0, 0, 0, bold("Allegro "));
    put(&mut score, 0, 0, 0, beside(" 120"));
    put(&mut score, 0, 1, 0, beside("96"));
    put(&mut score, 0, 2, 0, bold("Largo"));
    put(&mut score, 0, 3, 0, bold("Allegro"));
    put(&mut score, 0, 3, 0, dynamic.clone());
    put(&mut score, 0, 3, 0, beside("120"));
    let mut session = opened(score, font_or_skip!());
    for bar in 0..4 {
        let at = held(&session, 0, bar, 0);
        let same = MarkChange::Tempo(opens_with(&session, &at));
        assert_eq!(session.mark_set(&at, &same), None, "bar {bar}");
    }
    let empty = held(&session, 0, 0, 1);
    assert_eq!(session.mark_set(&empty, &tempo(" ", "")), None);

    // A rate alone leaves the two as they stand, words apart or not.
    let apart = held(&session, 0, 3, 0);
    set(&mut session, &apart, tempo("Allegro", "132"));
    assert_eq!(
        directions(&session, 0, 3, 0),
        [bold("Allegro"), dynamic, beside("132")]
    );
}

#[test]
fn tempo_beat_comes_from_the_metre() {
    for (beats, beat_type, beat, dots) in [
        (4, 4, NoteValue::Quarter, 0),
        (2, 2, NoteValue::Half, 0),
        (6, 8, NoteValue::Quarter, 1),
        (5, 8, NoteValue::Eighth, 0),
    ] {
        let mut score = scored(vec![vec![silent(), silent()]]);
        score.parts[0].staves[0].measures[0].attributes.time =
            Some(TimeSignature::new(beats, beat_type));
        let session = opened(score, font_or_skip!());
        // Read on from the bar that states it.
        let opened = opens_with(&session, &held(&session, 0, 1, 0));
        assert_eq!(
            (opened.beat, opened.dots),
            (beat, dots),
            "{beats}/{beat_type}"
        );
    }
}

#[test]
fn tempo_keeps_free_text() {
    let mut session = opened(plain(1), font_or_skip!());
    let at = held(&session, 0, 0, 0);
    for rate in ["c. 120", "120-132"] {
        set(
            &mut session,
            &at,
            tempo("  Tempo I, ma non troppo ", &format!(" {rate} ")),
        );
        assert_eq!(
            directions(&session, 0, 0, 0),
            [bold("Tempo I, ma non troppo"), beside(rate)]
        );
        assert_eq!(opens_with(&session, &at).per_minute, rate);
    }
}

#[test]
fn tempo_stands_under_the_rehearsal_mark() {
    let mut session = opened(plain(2), font_or_skip!());
    let first = held(&session, 0, 0, 0);
    rehearse(&mut session, 0, RehearsalStyle::Letter);
    set(&mut session, &first, tempo("Allegro", "120"));
    assert_eq!(
        directions(&session, 0, 0, 0),
        [bold("Allegro"), beside("120"), letter("A")]
    );
    let second = held(&session, 0, 1, 0);
    set(&mut session, &second, tempo("Presto", ""));
    rehearse(&mut session, 1, RehearsalStyle::Letter);
    assert_eq!(directions(&session, 0, 1, 0), [bold("Presto"), letter("B")]);

    let id = event(&session, 0, 0, 0);
    let top = |index| {
        ink(&session, mark(id, index))
            .iter()
            .map(|rect| rect.top)
            .fold(f32::MAX, f32::min)
    };
    let enclosed = ink(&session, mark(id, 2))
        .iter()
        .map(|rect| rect.bottom)
        .fold(f32::MIN, f32::max);
    assert!(enclosed <= top(0).min(top(1)));
}

#[test]
fn tempo_comes_back_from_musicxml() {
    let mut session = opened(plain(3), font_or_skip!());
    let first = held(&session, 0, 0, 0);
    set(&mut session, &first, text("dolce", TextKind::Technique));
    set(&mut session, &first, tempo("Allegro", "120"));
    let second = held(&session, 0, 1, 0);
    set(&mut session, &second, text("pizz.", TextKind::Technique));
    set(
        &mut session,
        &second,
        MarkChange::Tempo(TempoText {
            beat: NoteValue::Half,
            dots: 1,
            parentheses: true,
            ..pace("", "c. 60")
        }),
    );
    let third = held(&session, 0, 2, 2);
    set(
        &mut session,
        &third,
        text("rit.", TextKind::TempoAlteration),
    );
    set(&mut session, &third, tempo("Meno mosso", ""));

    let xml = otofu_musicxml::write_score(session.score(), &Default::default());
    let back = otofu_musicxml::parse_score(&xml).expect("what was written reads");
    for (bar, index) in [(0, 0), (1, 0), (2, 2)] {
        assert_eq!(
            back.parts[0].staves[0].measures[bar].voices[0].events[index].directions(),
            directions(&session, 0, bar, index),
            "bar {bar}"
        );
    }
}

#[test]
fn tempo_words_deleted_leave_the_metronome_alone() {
    let dolce = styled("dolce", false, None);
    let andante = styled("Andante", false, None);
    for own in [bold("Allegro"), andante.clone()] {
        let mut score = plain(1);
        put(&mut score, 0, 0, 0, dolce.clone());
        put(&mut score, 0, 0, 0, own);
        put(&mut score, 0, 0, 0, beside("120"));
        let mut session = opened(score, font_or_skip!());
        let id = event(&session, 0, 0, 0);
        assert!(follows(&session, id, 1, 2));
        let left = [dolce.clone(), alone("120")];
        let undone = |session: &mut Session| {
            assert_eq!(directions(session, 0, 0, 0), left);
            assert!(!follows(session, id, 0, 1));
            session.undo().expect("undoable");
        };

        erase(&mut session, &[mark(id, 1)]);
        undone(&mut session);
        retype(&mut session, id, 1, " ");
        undone(&mut session);
        set(&mut session, &[mark(id, 2)], tempo("", "120"));
        undone(&mut session);
    }

    // Without the words right before it, it stands alone, whatever words are
    // further off. Deleting others leaves it beside its own.
    let mut score = plain(1);
    put(&mut score, 0, 0, 0, bold("Allegro"));
    put(&mut score, 0, 0, 0, dolce);
    put(&mut score, 0, 0, 0, beside("120"));
    let mut session = opened(score, font_or_skip!());
    let id = event(&session, 0, 0, 0);
    erase(&mut session, &[mark(id, 0)]);
    assert_eq!(
        directions(&session, 0, 0, 0),
        [styled("dolce", false, None), alone("120")]
    );
    session.undo().expect("undoable");
    retype(&mut session, id, 1, "");
    assert_eq!(
        directions(&session, 0, 0, 0),
        [bold("Allegro"), beside("120")]
    );
}

fn viewed(score: Score, font: SmuflFont, part: usize) -> Session {
    let mut session = opened(score, font);
    view(&mut session, part);
    session
}

fn view(session: &mut Session, part: usize) {
    let id = session.score().parts[part].id;
    session.set_view(View::Part(id)).expect("a part");
}

fn ending(said: &str, offset: Beats) -> Direction {
    Direction {
        offset,
        align: Some(DirectionAlign::Right),
        ..bold(said)
    }
}

/// The directions the shown part is drawn with in one event, past the end of
/// those the score holds as well.
fn shown(session: &Session, bar: usize, index: usize) -> Vec<Direction> {
    session.shown_score().parts[0].staves[0].measures[bar].voices[0].events[index]
        .directions()
        .to_vec()
}

fn every_shown(session: &Session) -> Vec<Direction> {
    session.shown_score().parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(Event::directions)
        .cloned()
        .collect()
}

/// Whether the pages are those the score alone engraves, nothing repeated.
fn as_written(session: &Session) -> bool {
    let bare = otofu_engrave::engrave(
        session.score(),
        session.music_font(),
        &NominalText,
        session.view_options(),
    );
    bare == *session.layout()
}

fn gathered(session: &Session, part: usize, bar: usize) -> usize {
    let range = BarRange::one(BarAt {
        part,
        staff: 0,
        measure: bar,
    });
    session.bars_held(&range).expect("drawn").ids.len()
}

fn right_of_bar(session: &Session, part: usize, bar: usize) -> f32 {
    let range = BarRange::one(BarAt {
        part,
        staff: 0,
        measure: bar,
    });
    session.bars_in(0, &range)[0].right
}

#[test]
fn shared_marks_show_in_a_part_view() {
    let mut score = scored(vec![
        vec![quarters(), quarters(), quarters()],
        vec![whole(), whole(), whole()],
    ]);
    for held in [
        bold("Allegro"),
        beside("120"),
        letter("A"),
        direction(DirectionKind::Segno),
    ] {
        put(&mut score, 0, 0, 0, held);
    }
    put(
        &mut score,
        0,
        1,
        0,
        styled("rit.", true, Some(Placement::Above)),
    );
    put(
        &mut score,
        0,
        1,
        3,
        ending("D.S. al Coda", Beats::new(1, 4)),
    );
    put(&mut score, 0, 2, 0, direction(DirectionKind::Coda));
    let mut session = viewed(score, font_or_skip!(), 1);

    // The rehearsal mark goes on last, outermost of those at its moment.
    assert_eq!(
        shown(&session, 0, 0),
        [
            bold("Allegro"),
            beside("120"),
            direction(DirectionKind::Segno),
            letter("A")
        ]
    );
    let host = event(&session, 1, 0, 0);
    for index in 0..4 {
        assert!(!ink(&session, mark(host, index)).is_empty(), "{index}");
    }
    assert!(follows(&session, host, 0, 1));
    assert!(!ink(&session, mark(event(&session, 1, 2, 0), 0)).is_empty());

    // The cello's whole note starts the bar whose end the words stand at.
    let ds = mark(event(&session, 1, 1, 0), 1);
    let (_, right) = across(&session, ds);
    let barline = right_of_bar(&session, 1, 1);
    assert!(
        (barline - 0.5..=barline + 0.01).contains(&right),
        "{right} against {barline}"
    );

    // A mark of another part changes the pages of this one.
    let flute = event(&session, 0, 0, 0);
    let changed = session
        .apply(vec![Command::SetDirections {
            event: flute,
            directions: vec![bold("Adagio")],
        }])
        .expect("applies");
    assert_eq!(changed.redraw, [0]);
    assert_eq!(shown(&session, 0, 0), [bold("Adagio")]);
    assert_eq!(session.undo().expect("an edit").redraw, [0]);
    assert_eq!(shown(&session, 0, 0).len(), 4);
}

#[test]
fn shared_marks_break_a_gathered_rest() {
    let mut score = scored(vec![
        (0..8).map(|_| quarters()).collect(),
        (0..8).map(|_| silent()).collect(),
    ]);
    put(&mut score, 0, 1, 0, letter("A"));
    put(&mut score, 0, 4, 3, ending("Fine", Beats::new(1, 4)));
    let session = viewed(score, font_or_skip!(), 1);

    for (bar, run) in [(0, 1), (1, 3), (3, 3), (4, 1), (5, 3), (7, 3)] {
        assert_eq!(gathered(&session, 1, bar), run, "bar {bar}");
    }
    let fine = mark(event(&session, 1, 4, 0), 0);
    let (left, right) = across(&session, fine);
    let barline = right_of_bar(&session, 1, 4);
    assert!(
        (barline - 0.5..=barline + 0.01).contains(&right),
        "{right} against {barline}"
    );
    let range = BarRange::one(BarAt {
        part: 1,
        staff: 0,
        measure: 4,
    });
    assert!(left > session.bars_in(0, &range)[0].left);
}

#[test]
fn words_that_end_a_silent_bar_of_the_part_itself_stay_at_its_end() {
    let bars = vec![
        quarters(),
        silent(),
        silent(),
        silent(),
        silent(),
        quarters(),
    ];
    let session = |marked: usize| {
        let mut score = scored(vec![bars.clone()]);
        put(
            &mut score,
            0,
            marked,
            0,
            ending("Fine", Beats::from_integer(1)),
        );
        Some(viewed(score, font()?, 0))
    };
    let Some(first) = session(1) else {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    };
    assert_eq!(gathered(&first, 0, 1), 1);
    assert_eq!(gathered(&first, 0, 2), 3);
    let (_, right) = across(&first, mark(event(&first, 0, 1, 0), 0));
    let barline = right_of_bar(&first, 0, 1);
    assert!((barline - 0.5..=barline + 0.01).contains(&right));

    let later = session(3).expect("the font was there");
    assert_eq!(gathered(&later, 0, 1), 2);
    assert_eq!(gathered(&later, 0, 3), 1);
}

#[test]
fn shared_marks_are_not_doubled() {
    let marked = |score: &mut Score, part: usize| {
        for held in [
            bold("Allegro"),
            beside("120"),
            letter("A"),
            direction(DirectionKind::Segno),
        ] {
            put(score, part, 0, 0, held);
        }
        put(score, part, 1, 3, ending("Fine", Beats::new(1, 4)));
    };
    let parts = || vec![vec![quarters(), quarters()]; 3];
    let mut score = scored(parts());
    for part in 0..3 {
        marked(&mut score, part);
    }
    let mut session = opened(score, font_or_skip!());
    for part in 0..3 {
        view(&mut session, part);
        assert!(as_written(&session), "part {part}");
    }

    // Held by two others, each comes once.
    let mut score = scored(parts());
    marked(&mut score, 0);
    marked(&mut score, 1);
    let session = viewed(score, font_or_skip!(), 2);
    assert_eq!(every_shown(&session).len(), 5);

    // A part that holds them itself while the others hold nothing, and a score
    // of one part.
    for count in [3, 1] {
        let mut score = scored(vec![vec![quarters(), quarters()]; count]);
        marked(&mut score, count - 1);
        put(&mut score, count - 1, 0, 1, beside("90"));
        let session = viewed(score, font_or_skip!(), count - 1);
        assert!(as_written(&session), "{count} parts");
    }

    // The part's own words serve as the tempo's, in any style; an offset for
    // playback alone does not part the metronome mark from them.
    let mut score = scored(vec![vec![quarters(), quarters()]; 2]);
    put(&mut score, 0, 0, 0, bold("Allegro"));
    put(
        &mut score,
        0,
        0,
        0,
        Direction {
            offset: Beats::new(1, 16),
            ..beside("120")
        },
    );
    put(
        &mut score,
        0,
        1,
        0,
        styled("rit.", true, Some(Placement::Above)),
    );
    put(&mut score, 1, 0, 0, words("allegro ", false));
    put(&mut score, 1, 1, 0, styled("rit.", true, None));
    let session = viewed(score, font_or_skip!(), 1);
    assert_eq!(
        shown(&session, 0, 0),
        [words("allegro ", false), beside("120")]
    );
    assert!(follows(&session, event(&session, 1, 0, 0), 0, 1));
    assert_eq!(shown(&session, 1, 0).len(), 1);

    // Added words join the metronome mark the part has of theirs.
    let mut score = scored(vec![vec![quarters()]; 2]);
    put(&mut score, 0, 0, 0, bold("Allegro"));
    put(&mut score, 0, 0, 0, beside("120"));
    put(&mut score, 1, 0, 0, beside("120"));
    let session = viewed(score, font_or_skip!(), 1);
    assert_eq!(shown(&session, 0, 0), [beside("120"), bold("Allegro")]);
    let host = event(&session, 1, 0, 0);
    assert!(follows(&session, host, 1, 0));

    // With other words there too, it would be set after those instead.
    let mut score = scored(vec![vec![quarters()]; 2]);
    put(&mut score, 0, 0, 0, bold("Allegro"));
    put(&mut score, 0, 0, 0, beside("120"));
    put(&mut score, 1, 0, 0, bold("Allegro"));
    put(&mut score, 1, 0, 0, words("dolce", false));
    let session = viewed(score, font_or_skip!(), 1);
    assert_eq!(shown(&session, 0, 0)[2], alone("120"));
    assert!(!follows(&session, event(&session, 1, 0, 0), 1, 2));

    // A metronome mark without words of its own is not set after the part's.
    let mut score = scored(vec![vec![quarters(), quarters()]; 2]);
    put(&mut score, 0, 0, 0, beside("120"));
    put(&mut score, 1, 0, 0, words("pizz.", false));
    // Nor the part's own after words that are added alone.
    put(
        &mut score,
        0,
        1,
        0,
        styled("rit.", true, Some(Placement::Above)),
    );
    put(&mut score, 1, 1, 0, beside("60"));
    let session = viewed(score, font_or_skip!(), 1);
    assert_eq!(shown(&session, 0, 0), [words("pizz.", false), alone("120")]);
    assert!(!follows(&session, event(&session, 1, 0, 0), 0, 1));
    assert_eq!(
        shown(&session, 1, 0),
        [alone("60"), styled("rit.", true, Some(Placement::Above))]
    );
}

#[test]
fn shared_marks_leave_a_lower_solo_out() {
    let mut score = scored(vec![vec![quarters()]; 3]);
    put(&mut score, 0, 0, 0, bold("Allegro"));
    put(&mut score, 0, 0, 1, bold("poco rit."));
    put(
        &mut score,
        0,
        0,
        1,
        direction(DirectionKind::DashesStart { number: 1 }),
    );
    put(&mut score, 0, 0, 2, words("dolce", false));
    put(&mut score, 1, 0, 0, bold("Solo"));
    put(&mut score, 1, 0, 3, ending("Fine", Beats::new(1, 4)));
    let session = viewed(score, font_or_skip!(), 2);
    assert_eq!(every_shown(&session), [bold("Allegro")]);
}

#[test]
fn shared_marks_ignore_delete_and_typing() {
    let mut score = scored(vec![
        vec![quarters(), quarters()],
        vec![quarters(), quarters()],
    ]);
    for held in [bold("Allegro"), beside("120"), letter("A")] {
        put(&mut score, 0, 0, 0, held);
    }
    put(&mut score, 0, 0, 3, ending("Fine", Beats::new(1, 4)));
    put(&mut score, 1, 0, 0, words("dolce", false));
    let font = font_or_skip!();
    let mut session = viewed(score, font, 1);
    let flute = directions(&session, 0, 0, 0).to_vec();
    let host = event(&session, 1, 0, 0);
    let last = event(&session, 1, 0, 3);
    let repeated = [mark(host, 1), mark(host, 2), mark(host, 3), mark(last, 0)];

    for source in repeated {
        let rect = ink(&session, source)[0];
        let middle = otofu_drawlist::Point::new(
            (rect.left + rect.right) / 2.0,
            (rect.top + rect.bottom) / 2.0,
        );
        let hit = session.hit(0, middle, 0.0).expect("drawn marks are hit");
        assert_eq!(hit.source.id, source.id);

        assert_eq!(
            session.wording(source.id, source.nth, MarkRole::Direction),
            None
        );
        for said in ["B", ""] {
            assert_eq!(
                session.rewording(source.id, source.nth, MarkRole::Direction, said),
                None
            );
        }
        // Not `None`, which would take the note.
        let erasure = session
            .erasure(&[(source, MarkRole::Direction)])
            .expect("a mark is held");
        assert!(erasure.commands.is_empty(), "{source:?}");
        let there = session.place_marks(&[source]).expect("its note is held");
        assert_eq!(there.text.text, "");
    }
    // With a mark of its own beside it, only that goes.
    assert_eq!(
        erase(&mut session, &[mark(host, 0), mark(host, 1)]),
        [
            match &session.score().parts[1].staves[0].measures[0].voices[0].events[0] {
                Event::Chord(chord) => chord.notes[0].id,
                Event::Rest(rest) => rest.id,
            }
        ]
    );
    assert!(directions(&session, 1, 0, 0).is_empty());
    session.undo().expect("the erasure");

    // What else reads a mark's place copes with one past the end, and a mark
    // put on the list does not take over the selection.
    // The second of them, so that the list stays short of it after one more.
    let held = [mark(host, 2)];
    let changes = [
        text("piu", TextKind::Expressive),
        tempo("Presto", "180"),
        MarkChange::Rehearsal(RehearsalStyle::Number),
        MarkChange::Repeat(RepeatSign::Segno),
    ];
    for change in changes {
        let commands = session.mark_set(&held, &change).expect("something changes");
        assert!(session.still_picked(&held, &commands).is_empty());
        applied(&mut session, commands);
        // Staff text is the part's own; the other marks are the score's.
        let own = matches!(change, MarkChange::Text(_));
        assert_eq!(directions(&session, 0, 0, 0) == flute, own, "{change:?}");
        session.undo().expect("the change");
    }
    let commands = session.dynamic_set(&held, Some("f")).expect("a dynamic");
    assert!(session.still_picked(&held, &commands).is_empty());
    applied(&mut session, commands);
    assert_eq!(directions(&session, 0, 0, 0), flute);
}

#[test]
fn shared_marks_leave_the_document_alone() {
    let mut score = scored(vec![
        vec![quarters(), quarters()],
        vec![quarters(), quarters()],
    ]);
    for held in [bold("Allegro"), beside("120"), letter("A")] {
        put(&mut score, 0, 0, 0, held);
    }
    put(&mut score, 0, 1, 3, ending("Fine", Beats::new(1, 4)));
    let mut session = opened(score, font_or_skip!());
    let (before, file) = (saved(&session), session.document().to_file());
    let pages = session.layout().clone();

    view(&mut session, 1);
    assert!(!as_written(&session));
    assert_eq!(saved(&session), before);
    assert_eq!(session.document().to_file(), file);
    assert!(!session.can_undo());

    // What is written out holds them; a copy of bars does not.
    assert_eq!(every_shown(&session).len(), 4);
    let range = BarRange {
        from: BarAt {
            part: 1,
            staff: 0,
            measure: 0,
        },
        to: BarAt {
            part: 1,
            staff: 0,
            measure: 1,
        },
        stack: false,
    };
    let copied = session.copy_bars(&range).expect("the bars");
    assert!(!copied.contains("Allegro") && !copied.contains("Fine"));

    session.set_view(View::Score).expect("the score");
    assert!(*session.layout() == pages);
}

/// A flute, an oboe and a cello of two bars of quarters.
fn trio() -> Score {
    scored(vec![vec![quarters(), quarters()]; 3])
}

/// The music font again, for a test that has already seen it is there.
fn reloaded() -> SmuflFont {
    font().expect("the music font")
}

fn repeat_marks(session: &Session, part: usize, bar: usize) -> usize {
    (0..session.score().parts[part].staves[0].measures[bar].voices[0]
        .events
        .len())
        .map(|index| directions(session, part, bar, index).len())
        .sum()
}

#[test]
fn from_a_part_a_mark_goes_over_the_score() {
    let font = font_or_skip!();
    let mut session = viewed(trio(), font, 2);
    let at = held(&session, 2, 0, 2);

    let change = MarkChange::Rehearsal(RehearsalStyle::Letter);
    let commands = session.mark_set(&at, &change).expect("something changes");
    assert_eq!(session.apply(commands).expect("applies").redraw, [0]);
    assert_eq!(directions(&session, 0, 0, 0), [letter("A")]);
    assert_eq!(repeat_marks(&session, 2, 0), 0);
    assert_eq!(shown(&session, 0, 0), [letter("A")]);
    assert_eq!(
        session.place_marks(&at).expect("offered").rehearsal,
        Some(RehearsalStyle::Letter)
    );
    assert_eq!(session.undo().expect("one step").redraw, [0]);
    assert!(directions(&session, 0, 0, 0).is_empty());
    assert!(every_shown(&session).is_empty());
    session.redo().expect("the letter");

    sign(&mut session, &at, RepeatSign::Segno);
    sign(&mut session, &at, RepeatSign::Fine);
    set(&mut session, &at, text("rit.", TextKind::TempoAlteration));
    set(&mut session, &at, tempo("Allegro", "120"));
    // At the held note, the third of the bar.
    assert_eq!(repeat_marks(&session, 0, 0), 6);
    assert_eq!(
        directions(&session, 0, 0, 2),
        [
            styled("rit.", true, Some(Placement::Above)),
            bold("Allegro"),
            beside("120")
        ]
    );
    assert_eq!(repeat_marks(&session, 2, 0), 0);
    assert_eq!(repeat_marks(&session, 1, 0), 0);
    assert_eq!(every_shown(&session).len(), 6);

    // Staff text for one player stays where it was put.
    set(&mut session, &at, text("dolce", TextKind::Expressive));
    set(&mut session, &at, text("pizz.", TextKind::Technique));
    assert_eq!(repeat_marks(&session, 2, 0), 2);
    assert_eq!(repeat_marks(&session, 0, 0), 6);

    // In the full score the marks stand over the flute.
    session.set_view(View::Score).expect("the score");
    let flute = event(&session, 0, 0, 0);
    assert!(!ink(&session, mark(flute, 0)).is_empty());

    // The top staff with something in the bar takes the mark. Words alone are
    // repeated in other parts from the very top staff only, so a "Fine" there
    // does not show in the cello's.
    let mut score = trio();
    score.parts[0].staves[0].measures[1].voices[0]
        .events
        .clear();
    let mut session = viewed(score, font_or_skip!(), 2);
    let at = held(&session, 2, 1, 0);
    set(&mut session, &at, change);
    sign(&mut session, &at, RepeatSign::Fine);
    assert_eq!(repeat_marks(&session, 1, 1), 2);
    assert_eq!(repeat_marks(&session, 2, 1), 0);
    assert_eq!(every_shown(&session), [letter("A")]);
    assert_eq!(ticked(&session, &at), [RepeatSign::Fine]);
}

#[test]
fn from_a_part_a_tempo_is_changed() {
    font_or_skip!();
    let pair = |marks: &[(usize, usize, Direction)]| {
        let mut score = scored(vec![vec![quarters()], vec![whole()]]);
        for (part, index, direction) in marks {
            put(&mut score, *part, 0, *index, direction.clone());
        }
        viewed(score, reloaded(), 1)
    };
    let top = [(0, 0, bold("Allegro")), (0, 0, beside("120"))];

    let mut session = pair(&top);
    let at = held(&session, 1, 0, 0);
    assert_eq!(opens_with(&session, &at), pace("Allegro", "120"));
    let commands = session
        .mark_set(&at, &tempo("Presto", "140"))
        .expect("something changes");
    assert_eq!(session.apply(commands).expect("applies").redraw, [0]);
    assert_eq!(
        directions(&session, 0, 0, 0),
        [bold("Presto"), beside("140")]
    );
    assert!(directions(&session, 1, 0, 0).is_empty());
    assert_eq!(shown(&session, 0, 0), [bold("Presto"), beside("140")]);
    assert_eq!(session.undo().expect("one step").redraw, [0]);
    assert_eq!(
        directions(&session, 0, 0, 0),
        [bold("Allegro"), beside("120")]
    );
    // Emptied, it goes from the score.
    set(&mut session, &at, tempo("", ""));
    assert!(directions(&session, 0, 0, 0).is_empty());

    // What the part holds itself is drawn there, and is what changes.
    let own = [(1, 0, bold("Adagio")), (1, 0, beside("60"))];
    for marks in [own.to_vec(), [&top[..], &own[..]].concat()] {
        let mut session = pair(&marks);
        let at = held(&session, 1, 0, 0);
        let flute = directions(&session, 0, 0, 0).to_vec();
        assert_eq!(opens_with(&session, &at), pace("Adagio", "60"));
        set(&mut session, &at, tempo("Largo", "50"));
        assert_eq!(directions(&session, 1, 0, 0), [bold("Largo"), beside("50")]);
        assert_eq!(directions(&session, 0, 0, 0), flute);
    }
    // Words alone too, unless the score has a tempo there: a bold "Solo" is
    // read as tempo words.
    let session = pair(&[(1, 0, bold("Adagio"))]);
    assert_eq!(
        opens_with(&session, &held(&session, 1, 0, 0)).text,
        "Adagio"
    );
    let mut marks = top.to_vec();
    marks.push((1, 0, bold("Solo")));
    let session = pair(&marks);
    assert_eq!(
        opens_with(&session, &held(&session, 1, 0, 0)),
        pace("Allegro", "120")
    );

    // A repeated mark is acted on where it is drawn, not where the note it
    // hangs on starts.
    let mut session = pair(&[(0, 2, bold("Meno")), (0, 2, beside("80"))]);
    let host = event(&session, 1, 0, 0);
    for index in [0, 1] {
        let picked = [mark(host, index)];
        assert_eq!(opens_with(&session, &picked), pace("Meno", "80"));
        // Which a double-click on the metronome mark opens the dialog by.
        let there = session.place_marks(&picked).expect("offered");
        assert_eq!(there.metronome, index == 1);
    }
    let picked = [mark(host, 1)];
    let commands = session
        .mark_set(&picked, &tempo("Meno", "88"))
        .expect("something changes");
    assert!(session.still_picked(&picked, &commands).is_empty());
    applied(&mut session, commands);
    assert_eq!(directions(&session, 0, 0, 2), [bold("Meno"), beside("88")]);
    assert!(directions(&session, 1, 0, 0).is_empty());

    // So are repeated words, which Text… opens with and changes.
    let rit = styled("rit.", true, Some(Placement::Above));
    let mut session = pair(&[(
        0,
        2,
        Direction {
            source_height: Some(30),
            ..rit
        },
    )]);
    let picked = [mark(event(&session, 1, 0, 0), 0)];
    let there = session.place_marks(&picked).expect("offered").text;
    assert_eq!(
        (there.text.as_str(), there.kind),
        ("rit.", TextKind::TempoAlteration)
    );
    set(
        &mut session,
        &picked,
        text("accel.", TextKind::TempoAlteration),
    );
    let said: Vec<_> = directions(&session, 0, 0, 2)
        .iter()
        .map(|held| (&held.kind, held.source_height))
        .collect();
    assert_eq!(
        said,
        [(
            &styled("accel.", true, Some(Placement::Above)).kind,
            Some(30)
        )]
    );
    assert!(directions(&session, 1, 0, 0).is_empty());
    set(&mut session, &picked, text("", TextKind::TempoAlteration));
    assert!(directions(&session, 0, 0, 2).is_empty());
}

#[test]
fn from_a_part_a_mark_comes_off() {
    let font = font_or_skip!();
    let letter_change = MarkChange::Rehearsal(RehearsalStyle::Letter);
    let mut session = viewed(trio(), font, 2);
    let first = held(&session, 2, 0, 1);
    let second = held(&session, 2, 1, 1);
    set(&mut session, &first, letter_change.clone());
    set(&mut session, &second, letter_change.clone());
    sign(&mut session, &first, RepeatSign::Fine);
    sign(&mut session, &first, RepeatSign::Coda);

    set(&mut session, &first, letter_change.clone());
    assert_eq!(letters(&session, 0), run(&[(1, "A")]));
    sign(&mut session, &first, RepeatSign::Fine);
    sign(&mut session, &first, RepeatSign::Coda);
    assert_eq!(repeat_marks(&session, 0, 0), 0);

    // A repeated mark picked: choosing it again takes it off, and lets it go.
    let picked = [mark(event(&session, 2, 1, 0), 0)];
    assert_eq!(
        session.place_marks(&picked).expect("offered").rehearsal,
        Some(RehearsalStyle::Letter)
    );
    let commands = session
        .mark_set(&picked, &letter_change)
        .expect("something changes");
    assert!(session.still_picked(&picked, &commands).is_empty());
    applied(&mut session, commands);
    assert!(letters(&session, 0).is_empty());
    assert!(every_shown(&session).is_empty());

    // The part's own, as an import has them, are ticked and come off there.
    let mut score = trio();
    put(&mut score, 2, 0, 0, letter("A"));
    put(&mut score, 2, 0, 0, direction(DirectionKind::Segno));
    let mut session = viewed(score, reloaded(), 2);
    let at = held(&session, 2, 0, 1);
    assert_eq!(
        session.place_marks(&at).expect("offered").rehearsal,
        Some(RehearsalStyle::Letter)
    );
    assert_eq!(ticked(&session, &at), [RepeatSign::Segno]);
    // Another sign still goes over the score.
    sign(&mut session, &at, RepeatSign::Fine);
    assert_eq!(repeat_marks(&session, 0, 0), 1);
    assert_eq!(ticked(&session, &at), [RepeatSign::Segno, RepeatSign::Fine]);
    sign(&mut session, &at, RepeatSign::Segno);
    sign(&mut session, &at, RepeatSign::Fine);
    set(&mut session, &at, letter_change.clone());
    assert!((0..3).all(|part| repeat_marks(&session, part, 0) == 0));

    // Held by both the part and the top staff, one press takes off both.
    let mut score = trio();
    for part in [0, 2] {
        put(&mut score, part, 0, 0, letter("A"));
        put(&mut score, part, 0, 3, ending("Fine", Beats::new(1, 4)));
    }
    let mut session = viewed(score, reloaded(), 2);
    let at = held(&session, 2, 0, 1);
    set(&mut session, &at, letter_change);
    sign(&mut session, &at, RepeatSign::Fine);
    assert!((0..3).all(|part| repeat_marks(&session, part, 0) == 0));
    assert!(every_shown(&session).is_empty());
}

fn dynamic(said: &str) -> Direction {
    direction(DirectionKind::Dynamic(said.to_owned()))
}

/// A dynamic with everything a change of its letters is to keep.
fn placed_dynamic(said: &str) -> Direction {
    Direction {
        placement: Some(Placement::Above),
        source_height: Some(40),
        offset: Beats::new(1, 8),
        shift: 5,
        ..dynamic(said)
    }
}

#[test]
fn dynamic_text_replaces_the_one_there() {
    let mut score = scored(vec![vec![quarters()], vec![quarters()]]);
    let there = Direction {
        offset: Beats::default(),
        ..placed_dynamic("mf")
    };
    put(&mut score, 0, 0, 1, there.clone());
    put(&mut score, 1, 0, 0, beside("120"));
    let mut session = opened(score, font_or_skip!());
    // The later note of each part is held too, and takes none.
    let picks = [(0, 1), (0, 3), (1, 2), (1, 3)]
        .map(|(part, index)| Source::new(event(&session, part, 0, index)));
    set(&mut session, &picks, text("  più f  ", TextKind::Dynamic));
    let replaced = Direction {
        kind: DirectionKind::Dynamic("più f".into()),
        ..there
    };
    assert_eq!(directions(&session, 0, 0, 1), [replaced]);
    assert!(directions(&session, 0, 0, 3).is_empty());
    assert_eq!(directions(&session, 1, 0, 2), [dynamic("più f")]);
    assert_eq!(
        session.mark_set(&picks, &text("più f", TextKind::Dynamic)),
        None
    );

    // Another mark held alone only says where.
    let metronome = [mark(event(&session, 1, 0, 0), 0)];
    set(&mut session, &metronome, text("sffz", TextKind::Dynamic));
    assert_eq!(
        directions(&session, 1, 0, 0),
        [beside("120"), dynamic("sffz")]
    );
}

#[test]
fn dynamic_held_alone_is_changed() {
    let mut score = scored(vec![vec![quarters()], vec![quarters()]]);
    put(&mut score, 1, 0, 2, dynamic("p"));
    put(&mut score, 1, 0, 2, placed_dynamic("mf"));
    let mut session = opened(score, font_or_skip!());
    let id = event(&session, 1, 0, 2);
    let at = [mark(id, 1)];
    let offered = session.place_marks(&at).expect("offered");
    assert_eq!(
        offered.text,
        StaffText {
            text: "mf".into(),
            kind: TextKind::Dynamic,
        }
    );
    assert!(offered.dynamic && !offered.metronome);
    let note = session.place_marks(&[Source::new(id)]).expect("offered");
    assert!(!note.dynamic);
    assert_eq!(
        (note.text.text.as_str(), note.text.kind),
        ("", TextKind::Expressive)
    );
    assert_eq!(session.mark_set(&at, &text("mf", TextKind::Dynamic)), None);

    set(&mut session, &at, text(" p sub. ", TextKind::Dynamic));
    assert_eq!(
        directions(&session, 1, 0, 2),
        [dynamic("p"), placed_dynamic("p sub.")]
    );
}

#[test]
fn dynamic_becomes_words_and_back() {
    let mut score = plain(1);
    put(&mut score, 0, 0, 0, placed_dynamic("mf"));
    put(
        &mut score,
        0,
        0,
        0,
        Direction {
            offset: Beats::new(1, 8),
            ..beside("120")
        },
    );
    let mut session = opened(score, font_or_skip!());
    let at = [mark(event(&session, 0, 0, 0), 0)];
    let kept = |kind, placement| Direction {
        kind,
        placement,
        source_height: None,
        ..placed_dynamic("")
    };
    let words = |said: &str, italic| DirectionKind::Words {
        text: said.into(),
        italic,
        bold: false,
        size: None,
    };

    for (kind, italic, placement) in [
        (TextKind::Expressive, true, Some(Placement::Below)),
        (TextKind::Technique, false, None),
        (TextKind::TempoAlteration, true, Some(Placement::Above)),
    ] {
        set(&mut session, &at, text("subito", kind));
        assert_eq!(
            directions(&session, 0, 0, 0)[0],
            kept(words("subito", italic), placement),
            "{kind:?}"
        );
        // Or the metronome mark would be set after the new words.
        assert_eq!(
            directions(&session, 0, 0, 0)[1].align,
            Some(DirectionAlign::Left)
        );
        assert_eq!(session.place_marks(&at).expect("offered").text.kind, kind);

        set(&mut session, &at, text("sf", TextKind::Dynamic));
        assert_eq!(
            directions(&session, 0, 0, 0)[0],
            kept(DirectionKind::Dynamic("sf".into()), None),
            "{kind:?}"
        );
    }
}

#[test]
fn dynamic_blank_takes_off_only_what_is_held_alone() {
    let mut score = plain(1);
    put(&mut score, 0, 0, 0, dynamic("mf"));
    put(&mut score, 0, 0, 1, dynamic("f"));
    put(&mut score, 0, 0, 2, beside("120"));
    let mut session = opened(score, font_or_skip!());
    let [first, second, third] = [0, 1, 2].map(|index| event(&session, 0, 0, index));
    let blank = text("  ", TextKind::Dynamic);

    for held in [
        vec![Source::new(first)],
        vec![Source::new(first), Source::new(second)],
        vec![mark(first, 0), mark(second, 0)],
        vec![mark(third, 0)],
    ] {
        assert_eq!(session.mark_set(&held, &blank), None, "{held:?}");
    }

    set(&mut session, &[mark(first, 0)], blank);
    assert!(directions(&session, 0, 0, 0).is_empty());
    assert_eq!(directions(&session, 0, 0, 1), [dynamic("f")]);
    // Whichever kind is chosen over the empty field.
    set(
        &mut session,
        &[mark(second, 0)],
        text("", TextKind::Expressive),
    );
    assert!(directions(&session, 0, 0, 1).is_empty());
}

#[test]
fn dynamic_text_comes_back_from_musicxml() {
    let mut session = opened(plain(1), font_or_skip!());
    let said = ["più f", "sffz", "p sub.", "molto cresc."];
    for (index, said) in said.into_iter().enumerate() {
        let at = held(&session, 0, 0, index);
        set(&mut session, &at, text(said, TextKind::Dynamic));
    }
    let xml = otofu_musicxml::write_score(session.score(), &Default::default());
    let back = otofu_musicxml::parse_score(&xml).expect("what was written reads");
    for (index, said) in said.into_iter().enumerate() {
        let read = back.parts[0].staves[0].measures[0].voices[0].events[index].directions();
        assert_eq!(read.len(), 1, "{said}");
        assert_eq!(read[0].kind, DirectionKind::Dynamic(said.into()));
    }
}
