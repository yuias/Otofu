//! Putting in, taking out and moving a part.

use std::collections::HashSet;

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Barline, Beats, Chord, Clef, Command, Direction, DirectionKind, Duration, Enclosure,
    EndingStop, Event, Instrument, Measure, NoteValue, Part, PartGroup, Pitch, Placement, Score,
    Staff, Step, TimeSignature, Voice,
};
use otofu_session::Session;
use otofu_session::parts::{self, NewPart, PartRefusal};

macro_rules! font_or_skip {
    () => {
        match otofu_font::assets_dir() {
            Some(assets) => SmuflFont::load_bravura(&assets).expect("assets are there"),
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

fn note(value: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 5),
        Duration::new(value),
    ))
}

/// A part of `bars` bars of four quarter notes.
fn quarters(name: &str, bars: u32) -> Part {
    let measures = (1..=bars)
        .map(|number| {
            let mut measure = Measure::new(number);
            if number == 1 {
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
            }
            let mut voice = Voice::new(1);
            voice
                .events
                .extend((0..4).map(|_| note(NoteValue::Quarter)));
            measure.voices.push(voice);
            measure
        })
        .collect();
    Part {
        source_id: name.to_owned(),
        name: Some(name.to_owned()),
        staves: vec![Staff::new(measures)],
        ..Part::default()
    }
}

/// Parts called `names`, of four bars each.
fn band(names: &[&str]) -> Score {
    let mut score = Score {
        parts: names.iter().map(|name| quarters(name, 4)).collect(),
        ..Score::default()
    };
    score.assign_ids();
    score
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

/// Words over the staff, which are for everyone where they are bold, as a
/// tempo is, or italic, as "rit." is.
fn words(text: &str, bold: bool, italic: bool) -> Direction {
    Direction {
        placement: Some(Placement::Above),
        ..mark(DirectionKind::Words {
            text: text.to_owned(),
            italic,
            bold,
            size: None,
        })
    }
}

fn add(score: &mut Score, part: usize, bar: usize, event: usize, direction: Direction) {
    score.parts[part].staves[0].measures[bar].voices[0].events[event]
        .directions_mut()
        .push(direction);
}

/// What the top staff says over the score, bar by bar.
fn said(score: &Score, part: usize) -> Vec<Vec<String>> {
    score.parts[part].staves[0]
        .measures
        .iter()
        .map(|measure| {
            measure
                .voices
                .iter()
                .flat_map(|voice| &voice.events)
                .flat_map(Event::directions)
                .map(|direction| match &direction.kind {
                    DirectionKind::Words { text, .. } => text.clone(),
                    DirectionKind::Rehearsal { text, .. } => format!("[{text}]"),
                    DirectionKind::Metronome { per_minute, .. } => format!("={per_minute}"),
                    other => format!("{other:?}"),
                })
                .collect()
        })
        .collect()
}

/// The bar lines, endings and repeat counts of a part's first staff.
fn lines(score: &Score, part: usize) -> String {
    score.parts[part].staves[0]
        .measures
        .iter()
        .map(|measure| {
            format!(
                "{:?}/{:?}/{:?}/{:?}/{:?}/{:?};",
                measure.left_barline,
                measure.right_barline,
                measure.ending_start,
                measure.ending_stop,
                measure.repeat_times,
                measure.attributes.time.is_some(),
            )
        })
        .collect()
}

/// Makes the change a plan makes, as one command.
fn carried<T>(session: &mut Session, plan: impl FnOnce(&mut Score) -> T) -> T {
    let mut after = session.score().clone();
    let made = plan(&mut after);
    let command = parts::between(session.score(), &after);
    session.apply(vec![command]).expect("the plan applies");
    assert_eq!(exact(session.score()), exact(&after));
    made
}

/// The parts and groups, ids among them.
fn exact(score: &Score) -> String {
    format!("{:?}{:?}", score.parts, score.groups)
}

fn names(score: &Score) -> Vec<&str> {
    score
        .parts
        .iter()
        .map(|part| part.name.as_deref().unwrap_or("?"))
        .collect()
}

/// Three parts, with a tempo, a rehearsal mark, endings and a repeat written on
/// the top staff alone.
fn marked() -> Score {
    let mut score = band(&["Flute", "Oboe", "Cello"]);
    add(&mut score, 0, 0, 0, words("Allegro", true, false));
    add(
        &mut score,
        0,
        0,
        0,
        mark(DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 0,
            per_minute: "120".to_owned(),
            parentheses: false,
        }),
    );
    add(
        &mut score,
        0,
        1,
        0,
        mark(DirectionKind::Rehearsal {
            text: "A".to_owned(),
            enclosure: Enclosure::Rectangle,
        }),
    );
    let top = &mut score.parts[0].staves[0].measures;
    top[1].left_barline = Some(Barline::RepeatStart);
    top[2].ending_start = Some(vec![1]);
    top[2].ending_stop = Some(EndingStop::Hooked);
    top[2].right_barline = Barline::RepeatEnd;
    top[2].repeat_times = Some(3);
    top[3].ending_start = Some(vec![2]);
    top[3].ending_stop = Some(EndingStop::Open);
    top[3].right_barline = Barline::Final;
    score
}

#[test]
fn part_moved_from_the_top_hands_on_tempo_and_endings() {
    let font = font_or_skip!();
    let before = marked();
    let mut session = opened(before.clone(), font);
    let homeless = carried(&mut session, |score| parts::move_to(score, 0, 2));
    assert!(homeless.is_empty());
    let score = session.score();
    assert_eq!(names(score), ["Oboe", "Cello", "Flute"]);
    assert_eq!(said(score, 0), said(&before, 0));
    assert_eq!(said(score, 2), said(&band(&["Flute"]), 0));
    assert_eq!(lines(score, 0), lines(&before, 0));
    // The part below the new top is left as it was.
    assert_eq!(
        format!("{:?}", score.parts[1]),
        format!("{:?}", before.parts[2])
    );
    assert!(otofu_document::lint(score).is_empty());

    // Between two parts below the top nothing is handed on.
    let was = format!("{:?}", session.score().parts);
    carried(&mut session, |score| parts::move_to(score, 1, 2));
    carried(&mut session, |score| parts::move_to(score, 2, 1));
    assert_eq!(format!("{:?}", session.score().parts), was);
}

#[test]
fn part_moved_from_the_top_hands_on_signs() {
    let font = font_or_skip!();
    let mut before = band(&["Flute", "Oboe"]);
    add(&mut before, 0, 0, 0, mark(DirectionKind::Segno));
    add(&mut before, 0, 1, 0, mark(DirectionKind::Coda));
    add(&mut before, 0, 3, 3, words("Fine", true, true));
    // Below the top staff, which words over the score are not read from.
    add(&mut before, 1, 2, 0, words("Solo", false, false));
    let mut session = opened(before.clone(), font);
    let empty = vec![Vec::<String>::new(); 4];
    let mut solo = empty.clone();
    solo[2] = vec!["Solo".to_owned()];
    let signs = said(&before, 0);
    let mut both = signs.clone();
    both[2] = solo[2].clone();

    // The flute goes down and the oboe heads the score, then the other way up.
    for (from, to, top, below) in [(0, 1, &both, &empty), (1, 0, &signs, &solo)] {
        let homeless = carried(&mut session, |score| parts::move_to(score, from, to));
        assert!(homeless.is_empty());
        assert_eq!(&said(session.score(), 0), top);
        assert_eq!(&said(session.score(), 1), below);
    }
}

#[test]
fn part_moved_keeps_what_the_new_top_says_already() {
    let mut before = marked();
    // Written in the oboe's part as well, as files often have it.
    add(&mut before, 1, 0, 0, words("Allegro", true, false));
    let mut score = before.clone();
    parts::move_to(&mut score, 0, 2);
    // The metronome mark goes beside the words that are there.
    assert_eq!(said(&score, 0)[0], ["Allegro", "=120"]);
    assert_eq!(said(&score, 2)[0], ["Allegro"]);
    parts::move_to(&mut score, 2, 0);
    assert_eq!(said(&score, 0), said(&before, 0));
    assert_eq!(said(&score, 1), said(&before, 1));

    // Beside words of its own, the new top takes those of the mark with it.
    let mut before = marked();
    add(&mut before, 1, 0, 0, words("Andante", true, false));
    let mut score = before.clone();
    parts::move_to(&mut score, 0, 2);
    assert_eq!(said(&score, 0)[0], ["Allegro", "=120", "Andante"]);
}

#[test]
fn part_moved_back_gives_the_page_back() {
    let font = font_or_skip!();
    // Barlines are on every staff, as the editors write them; endings on the
    // top one alone.
    let mut before = marked();
    for part in 1..3 {
        let top = before.parts[0].staves[0].measures.clone();
        for (held, top) in before.parts[part].staves[0].measures.iter_mut().zip(top) {
            held.left_barline = top.left_barline;
            held.right_barline = top.right_barline;
        }
    }
    let mut session = opened(before.clone(), font);
    let page = session.drawing().pages.clone();

    carried(&mut session, |score| parts::move_to(score, 0, 2));
    assert_ne!(session.drawing().pages, page);
    carried(&mut session, |score| parts::move_to(score, 2, 0));
    assert_eq!(session.drawing().pages, page);
    assert_eq!(
        format!("{:?}", session.score().parts[0]),
        format!("{:?}", before.parts[0])
    );

    // And by Undo, every part as it was.
    session.undo().expect("the second move");
    session.undo().expect("the first move");
    assert_eq!(exact(session.score()), exact(&before));
    assert_eq!(session.drawing().pages, page);
}

#[test]
fn part_moved_out_of_a_bracket_leaves_it() {
    let grouped = |spans: &[(usize, usize)]| {
        let mut score = band(&["A", "B", "C", "D", "E"]);
        score.groups = spans
            .iter()
            .map(|&(first, end)| PartGroup {
                first,
                end,
                symbol: otofu_model::GroupSymbol::Bracket,
                ..PartGroup::default()
            })
            .collect();
        score.assign_ids();
        score
    };
    let spans = |score: &Score| -> Vec<(usize, usize)> {
        score
            .groups
            .iter()
            .map(|group| (group.first, group.end))
            .collect()
    };
    let moved = |held: &[(usize, usize)], from, to| {
        let mut score = grouped(held);
        parts::move_to(&mut score, from, to);
        spans(&score)
    };
    // Out of the group, and within it.
    assert_eq!(moved(&[(0, 3)], 1, 3), [(0, 2)]);
    assert_eq!(moved(&[(0, 3)], 1, 4), [(0, 2)]);
    assert_eq!(moved(&[(0, 3)], 0, 2), [(0, 3)]);
    // Into one, which needs a part of it on both sides.
    assert_eq!(moved(&[(0, 3)], 4, 1), [(0, 4)]);
    assert_eq!(moved(&[(0, 3)], 4, 3), [(0, 3)]);
    assert_eq!(moved(&[(1, 4)], 0, 3), [(0, 3)]);
    assert_eq!(moved(&[(1, 4)], 0, 2), [(0, 4)]);
    // Two parts that change places stay together; one left alone goes.
    assert_eq!(moved(&[(0, 2)], 1, 0), [(0, 2)]);
    assert_eq!(moved(&[(0, 2)], 1, 4), []);
    // A group inside another is left, and the one around it is not.
    assert_eq!(moved(&[(0, 4), (0, 3)], 0, 3), [(0, 4), (0, 2)]);
    // A group of one part is that part's own.
    assert_eq!(moved(&[(1, 2)], 1, 3), [(3, 4)]);
    assert_eq!(moved(&[(1, 2)], 0, 3), [(0, 1)]);
}

#[test]
fn part_added_rests_as_long_as_each_bar() {
    // A pickup of a quarter, a bar of three quarters and one of a half.
    let mut before = band(&["Flute"]);
    let measures = &mut before.parts[0].staves[0].measures;
    measures[0].number = 0;
    measures[0].voices[0].events.truncate(1);
    measures[2].attributes.time = Some(TimeSignature::new(3, 4));
    measures[2].voices[0].events.truncate(3);
    measures[3].voices[0].events = vec![note(NoteValue::Half)];
    before.assign_ids();

    let new = NewPart {
        instrument: Some(Instrument::TrebleStaff),
        source_id: String::new(),
        name: None,
        short: None,
        clefs: vec![Clef::TREBLE, Clef::BASS],
        transpose: None,
    };
    let lengths = |score: &Score, part: usize, staff: usize| -> Vec<Beats> {
        let staff = &score.parts[part].staves[staff];
        let times = parts::metres(staff);
        staff
            .measures
            .iter()
            .zip(times)
            .map(|(measure, time)| measure.voices[0].length(&time))
            .collect()
    };
    let held = [
        Beats::new(1, 4),
        Beats::new(1, 1),
        Beats::new(3, 4),
        Beats::new(1, 2),
    ];
    for at in [0, 1] {
        let mut score = before.clone();
        let put = parts::put_in(&mut score, at, new.clone(), &HashSet::new());
        assert_eq!(put.short, [0, 3]);
        for staff in 0..2 {
            assert_eq!(lengths(&score, at, staff), held);
        }
        let part = &score.parts[at];
        // A choice of a staff is no instrument, and `Flute` has the first id.
        assert_eq!(part.instrument, None);
        assert_eq!(part.source_id, "P1");
        assert!(part.ids().all(otofu_model::Id::is_assigned));
        assert!(otofu_document::lint(&score).is_empty());
    }

    // A bar at fault is rested whole.
    let mut score = before.clone();
    let put = parts::put_in(&mut score, 1, new.clone(), &HashSet::from([3]));
    assert_eq!(put.short, [0]);
    let last = &score.parts[1].staves[0].measures[3];
    assert_eq!(last.voices[0].events[0].duration(), Duration::Measure);

    // The first of `P1`, `P2` that no part has.
    let mut score = before.clone();
    score.parts[0].source_id = "P1".to_owned();
    parts::put_in(&mut score, 1, new, &HashSet::new());
    assert_eq!(score.parts[1].source_id, "P2");
}

#[test]
fn part_taken_out_leaves_its_marks() {
    let font = font_or_skip!();
    let mut before = marked();
    // One that the new top says already, and one it does not.
    add(&mut before, 1, 0, 0, words("Allegro", true, false));
    add(&mut before, 1, 3, 0, words("rit.", false, true));
    let mut session = opened(before.clone(), font);
    let homeless =
        carried(&mut session, |score| parts::take_out(score, 0)).expect("two parts are left");
    assert!(homeless.is_empty());
    let score = session.score();
    assert_eq!(names(score), ["Oboe", "Cello"]);
    assert_eq!(
        said(score, 0),
        [
            vec!["=120".to_owned(), "Allegro".to_owned()],
            vec!["[A]".to_owned()],
            vec![],
            vec!["rit.".to_owned()],
        ]
    );
    assert_eq!(lines(score, 0), lines(&before, 0));
    assert!(otofu_document::lint(score).is_empty());

    session.undo().expect("one step");
    assert_eq!(exact(session.score()), exact(&before));

    let mut alone = band(&["Flute"]);
    assert_eq!(parts::take_out(&mut alone, 0), Err(PartRefusal::LastPart));
    assert_eq!(parts::take_out(&mut alone, 1), Err(PartRefusal::Gone));
    assert_eq!(alone.parts.len(), 1);
}

#[test]
fn part_change_is_one_command_and_inverts() {
    let font = font_or_skip!();
    let mut before = marked();
    before.groups = vec![PartGroup {
        first: 0,
        end: 2,
        symbol: otofu_model::GroupSymbol::Bracket,
        ..PartGroup::default()
    }];
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    let saved = |session: &Session| session.document().to_file();
    let was = saved(&session);

    let mut after = session.score().clone();
    let new = NewPart {
        instrument: Some(Instrument::Cello),
        source_id: String::new(),
        name: Some("Violoncello".to_owned()),
        short: Some("Vc.".to_owned()),
        clefs: vec![Clef::BASS],
        transpose: None,
    };
    parts::put_in(&mut after, 3, new, &HashSet::new());
    parts::take_out(&mut after, 1).expect("others are left");
    parts::move_to(&mut after, 2, 0);
    let command = parts::between(session.score(), &after);
    let Command::SetParts { order, parts, .. } = &command else {
        panic!("one command: {command:?}");
    };
    assert_eq!(order.len(), 3);
    // The part that neither came nor changed is not sent.
    assert_eq!(parts.len(), 2);

    session.apply(vec![command]).expect("applies");
    let done = saved(&session);
    assert_eq!(exact(session.score()), exact(&after));
    session.undo().expect("one step");
    assert_eq!(saved(&session), was);
    assert!(!session.can_undo());
    session.redo().expect("and back");
    assert_eq!(saved(&session), done);
}
