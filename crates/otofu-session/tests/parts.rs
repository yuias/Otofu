//! Putting in, taking out, moving and changing a part.

use std::collections::HashSet;

use otofu_document::{Document, Sound};
use otofu_engrave::layout::MarkRole;
use otofu_engrave::{EngraveOptions, Parts};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Barline, Beats, Chord, ChordKind, Clef, Command, Direction, DirectionKind,
    Duration, Enclosure, EndingStop, Event, Grace, Harmony, HarmonyNote, Instrument,
    InstrumentSwitch, Key, Lyric, LyricAlign, Measure, NameLanguage, NotePlacement, NoteValue,
    Part, PartGroup, Pitch, Placement, Score, Spanner, SpannerKind, Staff, StemDirection, Step,
    Syllabic, TimeSignature, Transpose, Voice,
};
use otofu_session::parts::{self, InstrumentChange, NewPart, PartRefusal};
use otofu_session::{
    BarAt, BarChange, BarRange, EntryMode, KeyEntry, KeyEvent, NewDocument, PartEdit, PartsDone,
    Session, SwitchRow, View, With,
};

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

fn whole(step: Step, octave: i8) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(step, 0, octave),
        Duration::new(NoteValue::Whole),
    ))
}

fn rest() -> Event {
    Event::Rest(otofu_model::Rest::new(Duration::Measure))
}

/// A staff of one event a bar under `clef`, in voice `voice`.
fn staff(clef: Clef, voice: u8, bars: Vec<Event>) -> Staff {
    let measures = bars
        .into_iter()
        .zip(1..)
        .map(|(event, number)| {
            let mut measure = Measure::new(number);
            if number == 1 {
                measure.attributes.clef = Some(clef);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
            }
            let mut held = Voice::new(voice);
            held.events.push(event);
            measure.voices.push(held);
            measure
        })
        .collect();
    Staff::new(measures)
}

fn scored(parts: Vec<Part>) -> Score {
    let mut score = Score {
        parts,
        ..Score::default()
    };
    score.assign_ids();
    score
}

fn part(name: Option<&str>, staves: Vec<Staff>) -> Part {
    Part {
        source_id: "P1".to_owned(),
        name: name.map(str::to_owned),
        staves,
        ..Part::default()
    }
}

/// One part of one treble staff, a whole note a bar.
fn melody(name: &str, notes: &[(Step, i8)]) -> Score {
    let bars = notes
        .iter()
        .map(|&(step, octave)| whole(step, octave))
        .collect();
    scored(vec![part(Some(name), vec![staff(Clef::TREBLE, 1, bars)])])
}

fn chord_at(score: &mut Score, part: usize, staff: usize, bar: usize) -> &mut Chord {
    match &mut score.parts[part].staves[staff].measures[bar].voices[0].events[0] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("a rest in bar {bar}"),
    }
}

fn pitches(score: &Score, part: usize, staff: usize) -> Vec<Pitch> {
    score.parts[part].staves[staff]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| &chord.notes)
        .filter_map(|note| note.pitch())
        .collect()
}

fn sounding(score: &Score, part: usize) -> Vec<i32> {
    (0..score.parts[part].staves.len())
        .flat_map(|staff| pitches(score, part, staff))
        .map(|pitch| Transpose::sounding_quarters(score.parts[part].transpose, pitch).div_euclid(2))
        .collect()
}

fn keys(score: &Score, part: usize, staff: usize) -> Vec<Option<i8>> {
    score.parts[part].staves[staff]
        .measures
        .iter()
        .map(|measure| measure.attributes.key.as_ref().and_then(Key::fifths))
        .collect()
}

/// Changes the instrument on a copy, carries that out in a session as one
/// command, and sees that one Undo takes all of it back.
fn changed(
    score: &mut Score,
    at: usize,
    instrument: Instrument,
) -> Result<InstrumentChange, PartRefusal> {
    let before = score.clone();
    let mut after = before.clone();
    let made = parts::change_to(&mut after, at, instrument, NameLanguage::English);
    if made.is_err() {
        assert_eq!(exact(&after), exact(&before), "a refusal changed something");
        return made;
    }
    let font = otofu_font::assets_dir().map(|assets| SmuflFont::load_bravura(&assets));
    let font = font.expect("the caller has skipped without fonts");
    let mut session = opened(before.clone(), font.expect("assets are there"));
    carried(&mut session, |score| {
        parts::change_to(score, at, instrument, NameLanguage::English)
    })
    .expect("as before");
    let problems = otofu_document::lint(session.score());
    assert!(problems.is_empty(), "{problems:?}");
    *score = session.score().clone();
    assert_eq!(exact(score), exact(&after));
    session.undo().expect("one step");
    assert_eq!(exact(session.score()), exact(&before));
    made
}

#[test]
fn change_moves_by_the_fewest_octaves() {
    let _font = font_or_skip!();
    let mut score = melody("Flute", &[(Step::C, 5), (Step::F, 6)]);
    let made = changed(&mut score, 0, Instrument::Tuba).expect("notes may go to a tuba");
    assert_eq!(made.octaves, -2);
    assert_eq!(sounding(&score, 0), [48, 65]);
    assert_eq!(parts::first_clef(&score.parts[0].staves[0]), Clef::BASS);
    assert_eq!(score.parts[0].name.as_deref(), Some("Tuba"));

    // One note too low and one too high for a range of one note: down, and
    // grace notes count as any other.
    let range = (72, 72);
    let mut score = melody("Flute", &[(Step::C, 4), (Step::C, 6)]);
    assert_eq!(parts::fit(&mut score.clone(), 0, range), -1);
    let mut grace = Grace::single(Pitch::new(Step::C, 0, 4), NoteValue::Eighth);
    grace.slash = true;
    chord_at(&mut score, 0, 0, 0).graces.push(grace.clone());
    assert_eq!(parts::fit(&mut score, 0, range), 1);
    assert_eq!(sounding(&score, 0), [72, 96]);
    let graces = &chord_at(&mut score, 0, 0, 0).graces;
    assert_eq!(graces[0].notes[0].pitch(), Some(Pitch::new(Step::C, 0, 5)));

    // A cue that does not sound moves with the rest and has no say.
    let mut score = melody("Flute", &[(Step::C, 4), (Step::C, 6), (Step::C, 6)]);
    for bar in 1..3 {
        chord_at(&mut score, 0, 0, bar).cue = true;
    }
    assert_eq!(parts::fit(&mut score, 0, range), 1);
    assert_eq!(sounding(&score, 0), [72, 96, 96]);
}

#[test]
fn change_within_the_range_moves_nothing() {
    let _font = font_or_skip!();
    let mut score = melody("Flute", &[(Step::C, 5), (Step::D, 5)]);
    let was = pitches(&score, 0, 0);
    let made = changed(&mut score, 0, Instrument::Oboe).expect("an oboe");
    assert_eq!(made, InstrumentChange::default());
    assert_eq!(pitches(&score, 0, 0), was);
    assert_eq!(score.parts[0].instrument, Some(Instrument::Oboe));

    // A part that plays the instrument already keeps its notes where they are,
    // even out of its range.
    let mut score = melody("Flute", &[(Step::C, 2)]);
    let made = changed(&mut score, 0, Instrument::Flute).expect("the same");
    assert_eq!(made.octaves, 0);
    assert_eq!(score.parts[0].instrument, Some(Instrument::Flute));
    // And where it holds it, nothing at all is done.
    let was = exact(&score);
    changed(&mut score, 0, Instrument::Flute).expect("the same");
    assert_eq!(exact(&score), was);
    assert_eq!(
        parts::change_to(&mut score, 1, Instrument::Oboe, NameLanguage::English),
        Err(PartRefusal::Gone)
    );
}

#[test]
fn change_to_a_transposing_instrument_sounds_the_same() {
    let _font = font_or_skip!();
    let mut score = melody("Flute", &[(Step::C, 5), (Step::F, 5)]);
    let top = &mut score.parts[0].staves[0].measures;
    top[0].attributes.key = Some(Key::Fifths(0));
    top[1].attributes.key = Some(Key::Fifths(-1));
    add(
        &mut score,
        0,
        0,
        0,
        mark(DirectionKind::Harmony(Harmony {
            root: HarmonyNote {
                step: Step::C,
                alter: 0,
            },
            kind: ChordKind::Major,
            text: None,
            bass: None,
            degrees: Vec::new(),
        })),
    );
    // A reminder of the natural.
    let note = &mut chord_at(&mut score, 0, 0, 0).notes[0];
    note.accidental = Some(Accidental::Natural);
    note.accidental_parentheses = true;
    let was = sounding(&score, 0);

    let made = changed(&mut score, 0, Instrument::ClarinetBFlat).expect("a clarinet");
    assert_eq!(made.octaves, 0);
    assert_eq!(sounding(&score, 0), was);
    assert_eq!(
        pitches(&score, 0, 0),
        [Pitch::new(Step::D, 0, 5), Pitch::new(Step::G, 0, 5)]
    );
    assert_eq!(keys(&score, 0, 0), [Some(2), Some(1)]);
    let note = &chord_at(&mut score, 0, 0, 0).notes[0];
    assert_eq!(
        (note.accidental, note.accidental_parentheses),
        (Some(Accidental::Natural), true)
    );
    let Some(DirectionKind::Harmony(harmony)) = score.parts[0].staves[0].measures[0].voices[0]
        .events[0]
        .directions()
        .first()
        .map(|direction| &direction.kind)
    else {
        panic!("the chord name is gone");
    };
    assert_eq!((harmony.root.step, harmony.root.alter), (Step::D, 0));

    // And back to concert pitch.
    changed(&mut score, 0, Instrument::Flute).expect("a flute");
    assert_eq!(sounding(&score, 0), was);
    assert_eq!(keys(&score, 0, 0), [Some(0), Some(-1)]);
    assert_eq!(score.parts[0].transpose, None);
}

#[test]
fn change_drops_old_clef_changes_only_for_another_clef() {
    let _font = font_or_skip!();
    let bars = vec![whole(Step::C, 3), rest(), whole(Step::E, 4), rest()];
    let mut before = scored(vec![part(Some("Cello"), vec![staff(Clef::BASS, 1, bars)])]);
    let measures = &mut before.parts[0].staves[0].measures;
    measures[2].attributes.clef = Some(Clef {
        line: 4,
        ..Clef::ALTO
    });
    let mut rested = otofu_model::Rest::new(Duration::Measure);
    rested.position = Some((Step::D, 3));
    rested.clef_change = Some(Clef::TREBLE);
    measures[3].voices[0].events = vec![Event::Rest(rested)];
    before.assign_ids();
    let clefs = |score: &Score| -> Vec<(Option<Clef>, Option<Clef>)> {
        score.parts[0].staves[0]
            .measures
            .iter()
            .map(|measure| {
                let event = &measure.voices[0].events[0];
                (measure.attributes.clef, event.clef_change())
            })
            .collect()
    };
    let positioned = |score: &Score| {
        let event = &score.parts[0].staves[0].measures[3].voices[0].events[0];
        matches!(event, Event::Rest(rest) if rest.position.is_some())
    };

    let mut score = before.clone();
    changed(&mut score, 0, Instrument::Bassoon).expect("a bassoon");
    assert_eq!(clefs(&score), clefs(&before));
    assert!(positioned(&score));

    // Nor is an opening in another C clef.
    let mut score = before.clone();
    score.parts[0].staves[0].measures[0].attributes.clef = Some(Clef::ALTO);
    let opened = clefs(&score);
    changed(&mut score, 0, Instrument::Bassoon).expect("a bassoon");
    assert_eq!(clefs(&score), opened);

    let mut score = before.clone();
    changed(&mut score, 0, Instrument::Viola).expect("a viola");
    assert_eq!(
        clefs(&score),
        [
            (Some(Clef::ALTO), None),
            (None, None),
            (None, None),
            (None, None)
        ]
    );
    // The height was a pitch read in the treble clef, which is gone.
    assert!(!positioned(&score));
}

#[test]
fn change_writes_over_an_opening_clef_the_new_instrument_does_not_read() {
    let _font = font_or_skip!();
    let treble_down = Clef {
        octave_change: -1,
        ..Clef::TREBLE
    };
    let tenor = Clef {
        line: 4,
        ..Clef::ALTO
    };
    // A part that opens in `opening` and goes to the treble clef in bar 2.
    let opening_in = |name: &str, opening: Clef| {
        let bars = vec![whole(Step::C, 4), whole(Step::E, 4)];
        let mut score = scored(vec![part(Some(name), vec![staff(opening, 1, bars)])]);
        score.parts[0].staves[0].measures[1].attributes.clef = Some(Clef::TREBLE);
        score
    };
    let clefs = |score: &Score| -> Vec<Option<Clef>> {
        score.parts[0].staves[0]
            .measures
            .iter()
            .map(|measure| measure.attributes.clef)
            .collect()
    };
    for (name, opening, instrument, new) in [
        ("Guitar", treble_down, Instrument::Violin, Clef::TREBLE),
        ("Guitar", treble_down, Instrument::Soprano, Clef::TREBLE),
        ("Guitar", treble_down, Instrument::TenorSax, Clef::TREBLE),
        ("Piano", Clef::BASS, Instrument::Flute, Clef::TREBLE),
        ("Cello", Clef::TREBLE, Instrument::Bassoon, Clef::BASS),
        ("Cello", treble_down, Instrument::Trombone, Clef::BASS),
        // The viola's own clef is none of the cello's.
        ("Viola", Clef::ALTO, Instrument::Cello, Clef::BASS),
    ] {
        let mut score = opening_in(name, opening);
        changed(&mut score, 0, instrument).expect("a change");
        assert_eq!(clefs(&score), [Some(new), None], "{name} to {instrument:?}");
    }
    // A C clef is read by the instrument that starts in the bass clef.
    let mut score = opening_in("Cello", tenor);
    changed(&mut score, 0, Instrument::Bassoon).expect("a bassoon");
    assert_eq!(clefs(&score), [Some(tenor), Some(Clef::TREBLE)]);
    // And not by one that starts in another.
    let mut score = opening_in("Violin", tenor);
    changed(&mut score, 0, Instrument::Flute).expect("a flute");
    assert_eq!(clefs(&score), [Some(Clef::TREBLE), None]);
    // Where the part opens in the new clef already, later changes stay.
    let mut score = opening_in("Flute", Clef::TREBLE);
    score.parts[0].staves[0].measures[1].attributes.clef = Some(Clef::BASS);
    changed(&mut score, 0, Instrument::Oboe).expect("an oboe");
    assert_eq!(clefs(&score), [Some(Clef::TREBLE), Some(Clef::BASS)]);
    // Choosing what the part plays already, by its name, is no other clef.
    let mut score = opening_in("Viola", Clef::TREBLE);
    changed(&mut score, 0, Instrument::Viola).expect("a viola");
    assert_eq!(clefs(&score), [Some(Clef::TREBLE), Some(Clef::TREBLE)]);
}

#[test]
fn change_to_two_staves_keeps_the_music_on_top() {
    let _font = font_or_skip!();
    // A pickup, in a part whose key and staff size are its own.
    let mut before = band(&["Flute", "Oboe"]);
    for held in &mut before.parts {
        held.staves[0].measures[0].voices[0].events.truncate(1);
    }
    let measures = &mut before.parts[0].staves[0].measures;
    measures[0].attributes.key = Some(Key::Fifths(2));
    measures[0].staff_size = Some(8000);
    before.parts[0].staves[0].measures[2].attributes.key = Some(Key::Fifths(-3));
    before.assign_ids();
    let top = pitches(&before, 0, 0);

    let mut score = before.clone();
    let made = changed(&mut score, 0, Instrument::Piano).expect("a piano");
    assert_eq!(made.parted.short, [0]);
    assert!(made.parted.split.is_empty() && made.parted.curves == 0);
    let piano = &score.parts[0];
    assert_eq!(piano.staves.len(), 2);
    assert_eq!(pitches(&score, 0, 0), top);
    assert_eq!(pitches(&score, 0, 1), []);
    assert_eq!(parts::first_clef(&piano.staves[1]), Clef::BASS);
    assert_eq!(keys(&score, 0, 1), keys(&score, 0, 0));
    assert_eq!(piano.staves[1].measures[0].staff_size, Some(8000));
    assert_eq!(
        piano.staves[1].measures[0].voices[0].events[0].duration(),
        Duration::new(NoteValue::Quarter)
    );
    assert_eq!(piano.name.as_deref(), Some("Piano"));
    assert_eq!(piano.abbreviation.as_deref(), Some("Pno."));
    assert_eq!(exact_part(&score, 1), exact_part(&before, 1));
}

fn exact_part(score: &Score, part: usize) -> String {
    format!("{:?}", score.parts[part])
}

/// A piano with no name, the music of its lower staff in voice 5.
fn grand(upper: Vec<Event>, lower: Vec<Event>) -> Score {
    scored(vec![part(
        None,
        vec![staff(Clef::TREBLE, 1, upper), staff(Clef::BASS, 5, lower)],
    )])
}

#[test]
fn change_to_one_staff_parts_the_lower() {
    let _font = font_or_skip!();
    let mut before = grand(
        vec![whole(Step::C, 5), whole(Step::D, 5)],
        vec![whole(Step::C, 3), whole(Step::G, 2)],
    );
    before.parts[0].staves[0].measures[0].right_barline = Barline::Double;
    before.parts[0].staves[0].measures[1].attributes.time = Some(TimeSignature::new(4, 4));
    before.parts[0].staves[1].measures[1].voices[0].events[0]
        .directions_mut()
        .push(mark(DirectionKind::PedalDown { line: true }));
    before.groups = vec![PartGroup {
        first: 0,
        end: 1,
        symbol: otofu_model::GroupSymbol::None,
        name: Some("Keys".to_owned()),
        ..PartGroup::default()
    }];
    before.assign_ids();

    let mut score = before.clone();
    let made = changed(&mut score, 0, Instrument::Flute).expect("a flute");
    assert_eq!(made.parted.split, [1]);
    assert!(made.parted.dropped.is_empty());
    assert_eq!(score.parts.len(), 2);
    let [flute, lower] = &score.parts[..] else {
        panic!("two parts");
    };
    assert_eq!(flute.name.as_deref(), Some("Flute"));
    assert_eq!(flute.staves.len(), 1);
    assert_eq!((lower.name.as_deref(), lower.instrument), (None, None));
    assert_eq!(lower.source_id, "P2");
    assert_eq!(pitches(&score, 1, 0), pitches(&before, 0, 1));
    assert_eq!(parts::first_clef(&lower.staves[0]), Clef::BASS);
    assert_eq!(lower.staves[0].measures[0].voices[0].number, 1);
    // What only the upper staff wrote on the bar lines comes along.
    assert_eq!(lower.staves[0].measures[0].right_barline, Barline::Double);
    assert!(lower.staves[0].measures[1].attributes.time.is_some());
    let pedal = lower.staves[0].measures[1].voices[0].events[0].directions();
    assert_eq!(pedal.len(), 1);
    // The group of the one part stays over it.
    assert_eq!((score.groups[0].first, score.groups[0].end), (0, 1));

    // A transposing instrument writes the upper staff anew, not the lower.
    let mut score = before.clone();
    changed(&mut score, 0, Instrument::ClarinetBFlat).expect("a clarinet");
    assert_eq!(pitches(&score, 1, 0), pitches(&before, 0, 1));
    assert_eq!(score.parts[1].transpose, None);
    assert_eq!(keys(&score, 0, 0)[0], Some(2));

    // An organ's pedals become a part under the two hands.
    let mut organ = grand(vec![whole(Step::C, 5)], vec![whole(Step::C, 3)]);
    organ.parts[0]
        .staves
        .push(staff(Clef::BASS, 9, vec![whole(Step::C, 2)]));
    organ.assign_ids();
    let made = changed(&mut organ, 0, Instrument::Piano).expect("a piano");
    assert_eq!(made.parted.split, [2]);
    assert_eq!(organ.parts[0].staves.len(), 2);
    assert_eq!(pitches(&organ, 1, 0), [Pitch::new(Step::C, 0, 2)]);
}

#[test]
fn change_to_one_staff_rests_where_the_music_crossed() {
    let _font = font_or_skip!();
    // A figure of six quavers begun by the left hand and ended by the right.
    let quaver = || note(NoteValue::Eighth);
    let mut hidden = otofu_model::Rest::new(Duration::new(NoteValue::Quarter));
    hidden.visible = false;
    let mut spacer = otofu_model::Rest::new(Duration::new(NoteValue::Eighth));
    spacer.visible = false;
    let mut before = grand(vec![quaver()], vec![quaver()]);
    let measures = &mut before.parts[0].staves;
    measures[0].measures[0].attributes.time = Some(TimeSignature::new(3, 4));
    measures[1].measures[0].attributes.time = Some(TimeSignature::new(3, 4));
    measures[0].measures[0].voices[0].events = vec![
        Event::Rest(hidden),
        Event::Rest(spacer),
        quaver(),
        quaver(),
        quaver(),
    ];
    measures[1].measures[0].voices[0].events = vec![quaver(), quaver(), quaver()];
    // The same beside a voice that fills the bar on the lower staff.
    let mut held = Voice::new(6);
    held.events = vec![note(NoteValue::Half), note(NoteValue::Quarter)];
    let mut two = before.clone();
    two.parts[0].staves[1].measures[0].voices.push(held);
    two.assign_ids();
    before.assign_ids();

    let mut score = before.clone();
    changed(&mut score, 0, Instrument::Flute).expect("a flute");
    let time = TimeSignature::new(3, 4);
    for held in &score.parts {
        let voice = &held.staves[0].measures[0].voices[0];
        assert_eq!(voice.length(&time), Beats::new(3, 4), "{:?}", held.name);
    }
    let filled = |score: &Score| -> bool {
        let lower = &score.parts[1].staves[0].measures[0].voices[0].events;
        match lower.last() {
            Some(Event::Rest(rest)) => rest.visible,
            other => panic!("not filled: {other:?}"),
        }
    };
    assert!(filled(&score));
    // The other voice shows where the bar ends.
    changed(&mut two, 0, Instrument::Flute).expect("a flute");
    assert!(!filled(&two));
    assert_eq!(
        two.parts[1].staves[0].measures[0].voices[0].length(&time),
        Beats::new(3, 4)
    );
}

#[test]
fn change_to_one_staff_drops_an_empty_lower() {
    let _font = font_or_skip!();
    let mut before = grand(
        vec![whole(Step::C, 5), whole(Step::C, 3)],
        vec![rest(), rest()],
    );
    // A note of the right hand drawn down there, and a tempo written there.
    chord_at(&mut before, 0, 0, 1).staff_shift = 1;
    before.parts[0].staves[1].measures[0].voices[0].events[0]
        .directions_mut()
        .push(words("Adagio", true, false));
    before.assign_ids();

    let mut score = before.clone();
    let made = changed(&mut score, 0, Instrument::Oboe).expect("an oboe");
    assert_eq!(made.parted.dropped, [1]);
    assert!(made.parted.split.is_empty() && made.parted.returned);
    assert_eq!(score.parts.len(), 1);
    assert_eq!(score.parts[0].staves.len(), 1);
    assert_eq!(chord_at(&mut score, 0, 0, 1).staff_shift, 0);
    assert_eq!(said(&score, 0)[0], ["Adagio"]);
}

#[test]
fn change_parts_curves_between_staves() {
    let _font = font_or_skip!();
    let mut before = grand(
        vec![whole(Step::C, 5), whole(Step::D, 5), whole(Step::F, 4)],
        vec![whole(Step::C, 3), whole(Step::D, 3), whole(Step::E, 3)],
    );
    let id = |score: &mut Score, staff, bar| chord_at(score, 0, staff, bar).id;
    let [a, b, c, d, e] = [
        id(&mut before, 0, 0),
        id(&mut before, 0, 1),
        id(&mut before, 1, 1),
        id(&mut before, 1, 2),
        id(&mut before, 1, 0),
    ];
    let slur = |from, to| Spanner::new(SpannerKind::Slur, from, to);
    before.parts[0].spanners = vec![slur(a, b), slur(b, c), slur(c, d), slur(e, a)];
    // A note of each hand drawn on the other's staff, the stem turned to it.
    chord_at(&mut before, 0, 0, 2).staff_shift = 1;
    chord_at(&mut before, 0, 0, 2).stem = StemDirection::Up;
    chord_at(&mut before, 0, 1, 2).staff_shift = -1;
    chord_at(&mut before, 0, 0, 1).stem = StemDirection::Down;
    before.assign_ids();

    let mut score = before.clone();
    let made = changed(&mut score, 0, Instrument::Violin).expect("a violin");
    assert_eq!(made.parted.curves, 2);
    assert!(made.parted.returned);
    let ends = |part: usize| -> Vec<_> {
        score.parts[part]
            .spanners
            .iter()
            .map(|spanner| (spanner.from, spanner.to))
            .collect()
    };
    assert_eq!(ends(0), [(a, b)]);
    assert_eq!(ends(1), [(c, d)]);
    assert_eq!(chord_at(&mut score, 0, 0, 2).staff_shift, 0);
    assert_eq!(chord_at(&mut score, 1, 0, 2).staff_shift, 0);
    assert_eq!(chord_at(&mut score, 0, 0, 2).stem, StemDirection::Automatic);
    // A note that was at home keeps its stem.
    assert_eq!(chord_at(&mut score, 0, 0, 1).stem, StemDirection::Down);
}

#[test]
fn change_to_drums_with_notes_is_refused() {
    let _font = font_or_skip!();
    let mut score = melody("Flute", &[(Step::C, 5)]);
    assert_eq!(
        changed(&mut score, 0, Instrument::DrumSet),
        Err(PartRefusal::Drums)
    );
    let mut drums = melody("Drums", &[(Step::C, 5)]);
    drums.parts[0].staves[0].measures[0].attributes.clef = Some(Clef::PERCUSSION);
    chord_at(&mut drums, 0, 0, 0).notes[0].placement = otofu_model::NotePlacement::Unpitched {
        display: None,
        sound: None,
    };
    assert_eq!(
        changed(&mut drums, 0, Instrument::Flute),
        Err(PartRefusal::Drums)
    );
    // From one kind of drums to the other nothing is refused.
    changed(&mut drums, 0, Instrument::Percussion).expect("drums still");
    assert_eq!(drums.parts[0].name.as_deref(), Some("Percussion"));
}

#[test]
fn change_to_drums_without_notes_and_back() {
    let _font = font_or_skip!();
    let resting = |name| {
        part(
            Some(name),
            vec![staff(Clef::TREBLE, 1, vec![rest(), rest()])],
        )
    };
    let mut before = scored(vec![resting("Oboe"), resting("Flute")]);
    for held in &mut before.parts {
        held.staves[0].measures[0].attributes.key = Some(Key::Fifths(2));
        held.staves[0].measures[1].attributes.key = Some(Key::Fifths(-1));
    }
    before.assign_ids();

    let mut score = before.clone();
    changed(&mut score, 1, Instrument::DrumSet).expect("no notes yet");
    let drums = &score.parts[1];
    assert_eq!(parts::first_clef(&drums.staves[0]), Clef::PERCUSSION);
    assert_eq!(keys(&score, 1, 0), [None, None]);
    assert_eq!(drums.name.as_deref(), Some("Drum Set"));
    assert_eq!(drums.transpose, None);

    changed(&mut score, 1, Instrument::ClarinetBFlat).expect("no notes yet");
    let clarinet = &score.parts[1];
    assert_eq!(parts::first_clef(&clarinet.staves[0]), Clef::TREBLE);
    assert_eq!(keys(&score, 1, 0), [Some(4), Some(1)]);
    assert!(clarinet.transpose.is_some());
}

#[test]
fn change_keeps_a_name_of_ones_own() {
    let _font = font_or_skip!();
    let mut score = melody("Melody", &[(Step::C, 5)]);
    score.parts[0].abbreviation = Some("Mel.".to_owned());
    score.parts[0].name_display = Some("Mel\nody".to_owned());
    changed(&mut score, 0, Instrument::Violin).expect("a violin");
    let held = &score.parts[0];
    assert_eq!(
        (held.name.as_deref(), held.abbreviation.as_deref()),
        (Some("Melody"), Some("Mel."))
    );
    assert_eq!(held.name_display.as_deref(), Some("Mel\nody"));
    assert_eq!(held.instrument, Some(Instrument::Violin));
    // A name that is not the instrument's stays too.
    changed(&mut score, 0, Instrument::Viola).expect("a viola");
    assert_eq!(score.parts[0].name.as_deref(), Some("Melody"));

    // One that is hidden and stays is not printed by this.
    score.parts[0].print_name = false;
    changed(&mut score, 0, Instrument::Violin).expect("a violin");
    assert!(!score.parts[0].print_name);

    // "Bass" with nothing to sing is the string bass.
    let mut score = melody("Bass", &[(Step::C, 3)]);
    changed(&mut score, 0, Instrument::Tuba).expect("a tuba");
    assert_eq!(score.parts[0].name.as_deref(), Some("Tuba"));
    // With words it is the voice, whose name goes the same way.
    let mut score = melody("Bass", &[(Step::C, 3)]);
    chord_at(&mut score, 0, 0, 0).lyrics.push(Lyric {
        number: 1,
        text: "la".to_owned(),
        syllabic: Syllabic::Single,
        extend: false,
        align: LyricAlign::Center,
    });
    let was = sounding(&score, 0);
    changed(&mut score, 0, Instrument::Cello).expect("a cello");
    assert_eq!(score.parts[0].name.as_deref(), Some("Cello"));
    assert_eq!(sounding(&score, 0), was);
}

#[test]
fn change_replaces_a_plural_name() {
    let _font = font_or_skip!();
    for name in ["Flutes", "Flute 1", "フルート"] {
        let mut score = melody(name, &[(Step::C, 5)]);
        score.parts[0].name_display = Some(format!("{name}\n"));
        score.parts[0].print_name = false;
        score.parts[0].print_abbreviation = false;
        changed(&mut score, 0, Instrument::Oboe).expect("an oboe");
        let held = &score.parts[0];
        assert_eq!(
            (held.name.as_deref(), held.abbreviation.as_deref()),
            (Some("Oboe"), Some("Ob.")),
            "{name}"
        );
        assert_eq!(held.name_display, None);
        assert!(held.print_name && held.print_abbreviation);
    }
    let mut score = melody("Flute", &[(Step::C, 5)]);
    parts::change_to(&mut score, 0, Instrument::Violin, NameLanguage::Japanese).expect("a violin");
    assert_eq!(score.parts[0].name.as_deref(), Some("ヴァイオリン"));
    assert_eq!(score.parts[0].abbreviation.as_deref(), Some("Vln."));

    // A plain staff has no instrument and no name.
    changed(&mut score, 0, Instrument::BassStaff).expect("a staff");
    let held = &score.parts[0];
    assert_eq!((&held.name, &held.abbreviation), (&None, &None));
    assert_eq!(held.instrument, None);
    assert_eq!(parts::first_clef(&held.staves[0]), Clef::BASS);
}

/// The parts of `score` as a session, names put in as English.
fn edited(session: &mut Session, edit: PartEdit) -> PartsDone {
    session
        .edit_parts(&edit, NameLanguage::English)
        .expect("the edit is taken")
        .expect("something changes")
}

fn part_id(session: &Session, at: usize) -> otofu_model::Id {
    session.score().parts[at].id
}

/// The document as the bytes it is saved as.
fn bytes(session: &Session) -> Vec<u8> {
    session.document().to_file()
}

fn add_of(instrument: Instrument) -> PartEdit {
    PartEdit::Add {
        instrument,
        below: None,
    }
}

#[test]
fn edit_removing_the_shown_part_shows_the_score() {
    let font = font_or_skip!();
    let mut session = opened(band(&["Flute", "Oboe"]), font);
    let oboe = part_id(&session, 1);
    session.set_view(View::Part(oboe)).expect("a part");
    let done = edited(&mut session, PartEdit::Remove { part: oboe });
    assert!(done.changed.parts);
    assert_eq!(done.part, Some(part_id(&session, 0)));
    assert_eq!(session.view(), View::Score);
    assert_eq!(session.view_options().parts, Parts::All);
    assert_eq!(names(&session.shown_score()), ["Flute"]);
    assert!(session.undo().expect("a step").parts);
    // Undo brings the part back, not the view of it.
    assert_eq!(session.view(), View::Score);
    session.set_view(View::Part(oboe)).expect("a part again");
    session.redo().expect("and forth");
    assert_eq!(session.view(), View::Score);
    assert_eq!(session.page_count(), 1);
}

#[test]
fn edit_undoing_an_added_shown_part_shows_the_score() {
    let font = font_or_skip!();
    let mut session = opened(band(&["Flute"]), font);
    let added = edited(&mut session, add_of(Instrument::Oboe))
        .part
        .expect("the new part");
    assert_eq!(part_id(&session, 1), added);
    session.set_view(View::Part(added)).expect("a part");
    session.undo().expect("a step");
    assert_eq!(session.view(), View::Score);
    assert_eq!(session.part_rows().len(), 1);
}

#[test]
fn edit_filter_of_a_gone_part_shows_all() {
    let font = font_or_skip!();
    let score = band(&["Flute", "Oboe", "Cello"]);
    let oboe = score.parts[1].id;
    let options = EngraveOptions {
        parts: Parts::Only(vec![oboe]),
        ..EngraveOptions::default()
    };
    let mut session = Session::open(Document::new(score, options), font, Box::new(NominalText));
    let before = bytes(&session);
    edited(&mut session, PartEdit::Remove { part: oboe });
    assert_eq!(session.view_options().parts, Parts::All);
    assert_eq!(session.document().options.parts, Parts::All);
    assert!(session.page_count() > 0);
    // The settings as they are shown are no change to them.
    let shown = session.view_options().clone();
    assert!(session.set_options(shown).is_none());
    session.undo().expect("a step");
    assert_eq!(session.view_options().parts, Parts::Only(vec![oboe]));
    assert_eq!(bytes(&session), before);

    // A part that comes in shows where only some do.
    let added = edited(&mut session, add_of(Instrument::Tuba))
        .part
        .expect("the new part");
    assert_eq!(session.view_options().parts, Parts::Only(vec![oboe, added]));
    session.undo().expect("a step");
    assert_eq!(bytes(&session), before);
    session.redo().expect("and forth");
    assert_eq!(session.view_options().parts, Parts::Only(vec![oboe, added]));

    // Where none that was named is left, all show, a new one with them.
    session.undo().expect("a step");
    edited(&mut session, PartEdit::Remove { part: oboe });
    edited(&mut session, add_of(Instrument::Tuba));
    assert_eq!(session.view_options().parts, Parts::All);
}

/// A session over a flute and an oboe, the oboe with settings of its own.
fn laid_out(font: SmuflFont) -> (Session, otofu_model::Id) {
    let mut session = opened(band(&["Flute", "Oboe"]), font);
    let oboe = part_id(&session, 1);
    session.set_view(View::Part(oboe)).expect("a part");
    let mut options = session.view_options().clone();
    options.page.even_left = Some(30.0);
    session.set_options(options).expect("a change");
    session.set_view(View::Score).expect("the score");
    assert_eq!(session.document().part_layouts.len(), 1);
    (session, oboe)
}

#[test]
fn edit_layout_of_a_gone_part_is_not_saved_but_undone() {
    let font = font_or_skip!();
    let (mut session, oboe) = laid_out(font);
    let before = bytes(&session);
    edited(&mut session, PartEdit::Remove { part: oboe });
    assert_eq!(session.document().part_layouts, []);
    session.undo().expect("a step");
    assert_eq!(bytes(&session), before);
}

#[test]
fn edit_reopened_file_gives_a_new_part_no_old_layout() {
    let font = font_or_skip!();
    let (mut session, oboe) = laid_out(font);
    edited(&mut session, PartEdit::Remove { part: oboe });
    let mut saved = session.document();
    // As a file from before the list was pruned would have it.
    saved.part_layouts.push(saved.options.for_part(oboe));
    let read = Document::from_json(&saved.to_json()).expect("readable");
    assert_eq!(read.part_layouts, []);

    let mut session = Session::open(read, session.into_font(), Box::new(NominalText));
    let added = edited(&mut session, add_of(Instrument::Oboe))
        .part
        .expect("the new part");
    assert_eq!(session.document().part_layouts, []);
    session.set_view(View::Part(added)).expect("a part");
    assert_eq!(*session.view_options(), session.options().for_part(added));
}

#[test]
fn edit_change_drops_the_chosen_sound_and_undo_restores_it() {
    let font = font_or_skip!();
    let mut session = opened(band(&["Flute", "Oboe"]), font);
    let (flute, oboe) = (part_id(&session, 0), part_id(&session, 1));
    let chosen = Sound {
        program: Some(12),
        gain_db: -3.0,
        ..Sound::new(flute)
    };
    let other = Sound {
        program: Some(40),
        ..Sound::new(oboe)
    };
    assert!(session.set_sound(chosen) && session.set_sound(other));
    let before = bytes(&session);

    // A rename and a move keep it, and so does choosing the instrument the
    // name says.
    edited(
        &mut session,
        PartEdit::Rename {
            part: flute,
            name: Some("Solo".to_owned()),
            short: None,
        },
    );
    edited(&mut session, PartEdit::Move { part: flute, to: 1 });
    assert_eq!(session.sound(flute), chosen);
    edited(
        &mut session,
        PartEdit::Change {
            part: oboe,
            instrument: Instrument::Oboe,
        },
    );
    assert_eq!(session.sound(oboe), other);
    while session.can_undo() {
        session.undo().expect("a step");
    }
    assert_eq!(bytes(&session), before);

    let tuba = PartEdit::Change {
        part: flute,
        instrument: Instrument::Tuba,
    };
    edited(&mut session, tuba);
    // The volume stays.
    let dropped = Sound {
        program: None,
        ..chosen
    };
    assert_eq!(session.sounds(), [dropped, other]);
    let after = bytes(&session);
    session.undo().expect("a step");
    assert_eq!(session.sounds(), [chosen, other]);
    assert_eq!(bytes(&session), before);
    session.redo().expect("and forth");
    assert_eq!(bytes(&session), after);

    // Without a volume the entry goes, and comes back in its place.
    session.undo().expect("a step");
    assert!(session.set_sound(Sound {
        gain_db: 0.0,
        ..chosen
    }));
    let before = bytes(&session);
    edited(
        &mut session,
        PartEdit::Change {
            part: flute,
            instrument: Instrument::Tuba,
        },
    );
    assert_eq!(session.sounds(), [other]);
    session.undo().expect("a step");
    assert_eq!(bytes(&session), before);
}

#[test]
fn edit_selected_bars_follow_their_staff() {
    let font = font_or_skip!();
    let mut session = opened(band(&["Flute", "Oboe", "Cello"]), font);
    let bar = |part, measure| BarAt {
        part,
        staff: 0,
        measure,
    };
    let range = BarRange {
        from: bar(1, 1),
        to: bar(2, 2),
        stack: false,
    };
    let held = session.bars_held(&range).expect("drawn");
    let staff = |session: &Session, part: usize| session.score().parts[part].staves[0].id;
    assert_eq!(held.staves, (staff(&session, 1), staff(&session, 2)));

    edited(&mut session, add_of(Instrument::Piccolo));
    let moved = session
        .range_on(&range, held.staves)
        .expect("both are there");
    assert_eq!((moved.from, moved.to), (bar(2, 1), bar(3, 2)));
    let now = session.bars_held(&moved).expect("drawn");
    assert_eq!((now.ids, now.staves), (held.ids, held.staves));

    let cello = part_id(&session, 3);
    edited(&mut session, PartEdit::Remove { part: cello });
    assert_eq!(session.range_on(&moved, held.staves), None);
}

#[test]
fn edit_removing_the_only_part_is_refused() {
    let font = font_or_skip!();
    let mut session = opened(band(&["Flute"]), font);
    let part = part_id(&session, 0);
    let (revision, before) = (session.revision(), bytes(&session));
    let refused =
        |session: &mut Session, edit: PartEdit| session.edit_parts(&edit, NameLanguage::English);
    assert_eq!(
        refused(&mut session, PartEdit::Remove { part }),
        Err(PartRefusal::LastPart)
    );
    let gone = otofu_model::Id::UNASSIGNED;
    for edit in [
        PartEdit::Remove { part: gone },
        PartEdit::Move { part: gone, to: 0 },
        PartEdit::Change {
            part: gone,
            instrument: Instrument::Oboe,
        },
        PartEdit::Rename {
            part: gone,
            name: None,
            short: None,
        },
    ] {
        assert_eq!(refused(&mut session, edit), Err(PartRefusal::Gone));
    }
    // A part with notes does not turn into drums.
    assert_eq!(
        refused(
            &mut session,
            PartEdit::Change {
                part,
                instrument: Instrument::DrumSet
            }
        ),
        Err(PartRefusal::Drums)
    );
    assert_eq!((session.revision(), bytes(&session)), (revision, before));
    assert!(!session.can_undo());
}

#[test]
fn edit_that_changes_nothing_makes_no_step() {
    let font = font_or_skip!();
    let mut session = opened(band(&["Flute", "Oboe"]), font);
    let (flute, oboe) = (part_id(&session, 0), part_id(&session, 1));
    edited(
        &mut session,
        PartEdit::Change {
            part: flute,
            instrument: Instrument::Flute,
        },
    );
    session.undo().expect("a step");
    for edit in [
        PartEdit::Move { part: flute, to: 0 },
        PartEdit::Move { part: oboe, to: 99 },
        PartEdit::Rename {
            part: flute,
            name: Some("Flute".to_owned()),
            short: None,
        },
        PartEdit::Rename {
            part: oboe,
            name: Some("Oboe".to_owned()),
            short: Some(String::new()),
        },
    ] {
        assert_eq!(
            session.edit_parts(&edit, NameLanguage::Japanese),
            Ok(None),
            "{edit:?}"
        );
    }
    assert!(!session.can_undo() && session.can_redo());
}

#[test]
fn edit_each_kind_is_one_undo_step() {
    let font = font_or_skip!();
    let mut session = opened(band(&["Flute", "Oboe"]), font);
    let (flute, oboe) = (part_id(&session, 0), part_id(&session, 1));
    for edit in [
        add_of(Instrument::Flute),
        PartEdit::Remove { part: oboe },
        PartEdit::Move { part: flute, to: 1 },
        PartEdit::Change {
            part: flute,
            instrument: Instrument::Tuba,
        },
        PartEdit::Rename {
            part: flute,
            name: Some("Melody".to_owned()),
            short: Some("Mel.".to_owned()),
        },
    ] {
        let before = bytes(&session);
        let done = edited(&mut session, edit.clone());
        // A rename leaves the list of parts as it is.
        let renamed = matches!(edit, PartEdit::Rename { .. });
        assert_eq!(done.changed.parts, !renamed, "{edit:?}");
        let after = bytes(&session);
        assert_eq!(session.undo().expect("a step").parts, !renamed);
        assert_eq!(bytes(&session), before, "{edit:?}");
        assert_eq!(session.redo().expect("and forth").parts, !renamed);
        assert_eq!(bytes(&session), after, "{edit:?}");
    }
    let rows: Vec<_> = session
        .part_rows()
        .into_iter()
        .map(|row| (row.label, row.name, row.short, row.instrument))
        .collect();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        rows,
        [
            (
                "Flute".to_owned(),
                some("Flute"),
                some("Fl."),
                Some(Instrument::Flute)
            ),
            (
                "Melody".to_owned(),
                some("Melody"),
                some("Mel."),
                Some(Instrument::Tuba)
            ),
        ]
    );
}

#[test]
fn edit_names_follow_the_score_else_the_setting() {
    let font = font_or_skip!();
    let mut session = opened(band(&["Violoncello"]), font);
    let add = add_of(Instrument::Flute);
    session
        .edit_parts(&add, NameLanguage::Japanese)
        .expect("taken")
        .expect("a part more");
    // The one name in the score is Italian, which goes before the setting.
    assert_eq!(names(session.score()), ["Flauto", "Violoncello"]);

    let mut session = opened(band(&["Melody"]), session.into_font());
    session
        .edit_parts(&add, NameLanguage::Japanese)
        .expect("taken")
        .expect("a part more");
    // Nothing tells the order about "Melody", so the flute goes last.
    assert_eq!(names(session.score()), ["Melody", "フルート"]);
}

#[test]
fn edit_names_of_a_new_score_are_followed() {
    let mut font = font_or_skip!();
    // "Piano" is the table's name in English alone, so a score made with it
    // stays English whatever the setting says; one made in Japanese stays so.
    for (made, expected) in [
        (NameLanguage::English, ["Cello", "Piano"]),
        (NameLanguage::Japanese, ["チェロ", "ピアノ"]),
    ] {
        let settings = NewDocument {
            names: made,
            ..NewDocument::default()
        };
        let mut session = Session::open(settings.document(), font, Box::new(NominalText));
        session
            .edit_parts(&add_of(Instrument::Cello), NameLanguage::Japanese)
            .expect("taken")
            .expect("a part more");
        assert_eq!(names(session.score()), expected);
        font = session.into_font();
    }
}

#[test]
fn edit_new_name_takes_the_language_of_its_instruments_names_first() {
    let _font = font_or_skip!();
    let names_after = |held: &[&str], edit: fn(&Session) -> PartEdit, setting| {
        let assets = otofu_font::assets_dir().expect("skipped without fonts");
        let font = SmuflFont::load_bravura(&assets).expect("assets are there");
        let mut session = opened(band(held), font);
        let edit = edit(&session);
        session.edit_parts(&edit, setting).expect("taken");
        let held: Vec<String> = names(session.score())
            .iter()
            .map(|&n| n.to_owned())
            .collect();
        held
    };
    let cello = |_: &Session| add_of(Instrument::Cello);
    // The score's names share no language, the cello's own is Italian.
    let mixed = ["English Horn", "Violoncello"];
    assert_eq!(
        names_after(&mixed, cello, NameLanguage::English),
        ["English Horn", "Violoncello 1", "Violoncello 2"]
    );
    // Where its instrument's names tell nothing, those of the score do.
    assert_eq!(
        names_after(&["Corno inglese", "Solo"], cello, NameLanguage::English),
        ["Corno inglese", "Violoncello", "Solo"]
    );
    // Where those do not either, the setting does.
    assert_eq!(
        names_after(
            &mixed,
            |_| add_of(Instrument::Flute),
            NameLanguage::Japanese
        ),
        ["フルート", "English Horn", "Violoncello"]
    );
    // A part changed to the instrument is named as one added.
    let change = |session: &Session| PartEdit::Change {
        part: part_id(session, 0),
        instrument: Instrument::Cello,
    };
    assert_eq!(
        names_after(
            &["English Horn", "Violoncello"],
            change,
            NameLanguage::English
        ),
        ["Violoncello 1", "Violoncello 2"]
    );
}

#[test]
fn edit_entering_a_name_prints_one_the_source_hides() {
    let font = font_or_skip!();
    let mut score = band(&["Soprano", "Piano"]);
    let held = &mut score.parts[0];
    held.abbreviation = Some("S.".to_owned());
    held.name_display = Some("Soprano".to_owned());
    held.print_name = false;
    held.print_abbreviation = false;
    let soprano = held.id;
    let mut session = opened(score, font);
    let printed = |session: &Session| {
        let part = &session.score().parts[0];
        (part.print_name, part.print_abbreviation)
    };
    // On the page: the same text is no command for a name that is printed.
    for (nth, text, wanted) in [
        (Part::NAME, "Soprano", (true, false)),
        (Part::ABBREVIATION, "S.", (true, true)),
    ] {
        let again = |session: &Session| {
            session
                .rewording(soprano, nth, MarkRole::PartName, text)
                .expect("a name is text")
        };
        let commands = again(&session);
        session.apply(commands).expect("accepted");
        assert_eq!(printed(&session), wanted);
        assert_eq!(again(&session), []);
    }
    // The printed form stays.
    assert_eq!(
        session.score().parts[0].name_display.as_deref(),
        Some("Soprano")
    );
}

#[test]
fn edit_print_shows_one_hidden_name_at_a_time() {
    let font = font_or_skip!();
    let mut score = band(&["Soprano", "Piano"]);
    let held = &mut score.parts[0];
    held.abbreviation = Some("S.".to_owned());
    held.print_name = false;
    held.print_abbreviation = false;
    let soprano = held.id;
    let piano = score.parts[1].id;
    let mut session = opened(score, font);
    let before = bytes(&session);
    let print = |short| PartEdit::Print {
        part: soprano,
        short,
    };
    let printed = |session: &Session| {
        let part = &session.score().parts[0];
        (part.print_name, part.print_abbreviation)
    };
    let done = edited(&mut session, print(true));
    assert!(!done.changed.parts);
    assert_eq!(printed(&session), (false, true));
    edited(&mut session, print(false));
    assert_eq!(printed(&session), (true, true));
    // Printed already, or nothing to print: no step.
    for edit in [
        print(false),
        PartEdit::Print {
            part: piano,
            short: true,
        },
    ] {
        assert_eq!(session.edit_parts(&edit, NameLanguage::English), Ok(None));
    }
    session.undo().expect("a step");
    session.undo().expect("a step");
    assert_eq!(bytes(&session), before);
    assert!(!session.can_undo());
}

/// What a measure states to give its part to `instrument`, in full.
fn switch(instrument: Instrument) -> InstrumentSwitch {
    let row = instrument.row();
    InstrumentSwitch {
        instrument: Some(instrument),
        transpose: row.transpose,
        short: Some(row.short_name(NameLanguage::English).to_owned()),
    }
}

/// What a way back states once the part has changed: the part's own, whatever
/// it comes to be called.
fn back(instrument: Instrument) -> InstrumentSwitch {
    InstrumentSwitch {
        short: None,
        ..switch(instrument)
    }
}

fn chord_name(step: Step) -> Direction {
    mark(DirectionKind::Harmony(Harmony {
        root: HarmonyNote { step, alter: 0 },
        kind: ChordKind::Major,
        text: None,
        bass: None,
        degrees: Vec::new(),
    }))
}

/// Six bars of a whole note each in concert D major: a flute that takes
/// `other` for the third and fourth, where `theirs` are written.
fn switched_flute(other: Instrument, theirs: [(Step, i8); 2]) -> Score {
    let own = [(Step::D, 5), (Step::G, 5)];
    let mut score = melody("Flute", &[own, theirs, own].concat());
    let held = &mut score.parts[0];
    held.instrument = Some(Instrument::Flute);
    held.abbreviation = Some("Fl.".to_owned());
    let concert = Key::Fifths(2);
    let written = other.row().transpose.map(|by| by.written_key(&concert));
    let measures = &mut held.staves[0].measures;
    measures[0].attributes.key = Some(concert.clone());
    if let Some(written) = written.filter(|written| *written != concert) {
        measures[2].attributes.key = Some(written);
        measures[4].attributes.key = Some(concert);
    }
    measures[2].attributes.switch = Some(switch(other));
    measures[4].attributes.switch = Some(switch(Instrument::Flute));
    add(&mut score, 0, 1, 0, chord_name(Step::C));
    add(&mut score, 0, 2, 0, chord_name(Step::C));
    score.assign_ids();
    score
}

/// The sounding pitches of each bar of a part, by what plays it there.
fn heard(score: &Score, part: usize) -> Vec<Vec<i32>> {
    let held = &score.parts[part];
    (0..held.measure_count())
        .map(|bar| {
            held.staves
                .iter()
                .flat_map(|staff| &staff.measures[bar].voices)
                .flat_map(|voice| &voice.events)
                .filter_map(|event| match event {
                    Event::Chord(chord) => Some(chord),
                    Event::Rest(_) => None,
                })
                .flat_map(|chord| &chord.notes)
                .filter_map(|note| note.pitch())
                .map(|pitch| {
                    Transpose::sounding_quarters(held.transpose_at(bar), pitch).div_euclid(2)
                })
                .collect()
        })
        .collect()
}

/// `heard` with the own bars of `switched_flute` moved by `octaves`.
fn moved(mut heard: Vec<Vec<i32>>, octaves: i8) -> Vec<Vec<i32>> {
    for bar in [0, 1, 4, 5] {
        for midi in &mut heard[bar] {
            *midi += 12 * i32::from(octaves);
        }
    }
    heard
}

/// What each bar of a staff says of its instrument.
fn stated(score: &Score, part: usize, staff: usize) -> Vec<Option<InstrumentSwitch>> {
    score.parts[part].staves[staff]
        .measures
        .iter()
        .map(|measure| measure.attributes.switch.clone())
        .collect()
}

/// Everything in the bars the other instrument plays in `switched_flute`.
fn others(score: &Score) -> String {
    let measures = &score.parts[0].staves[0].measures;
    format!("{:?}{:?}", measures[2].voices, measures[3].voices)
}

fn roots(score: &Score) -> Vec<Step> {
    score.parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(Event::directions)
        .filter_map(|direction| match &direction.kind {
            DirectionKind::Harmony(harmony) => Some(harmony.root.step),
            _ => None,
        })
        .collect()
}

/// The octaves the own bars of `switched_flute` move by for a tuba, as those of
/// a flute that never changes do.
fn tuba_octaves() -> i8 {
    let mut alone = melody("Flute", &[(Step::D, 5), (Step::G, 5)]);
    changed(&mut alone, 0, Instrument::Tuba)
        .expect("a tuba")
        .octaves
}

#[test]
fn switched_part_changes_its_own_bars_alone() {
    let _font = font_or_skip!();
    let before = switched_flute(Instrument::Piccolo, [(Step::D, 7), (Step::E, 7)]);
    let mut score = before.clone();
    let made = changed(&mut score, 0, Instrument::ClarinetBFlat).expect("a clarinet");
    assert_eq!(made.octaves, 0);
    assert_eq!(heard(&score, 0), heard(&before, 0));
    assert_eq!(others(&score), others(&before));
    let written: Vec<Step> = pitches(&score, 0, 0).iter().map(|p| p.step).collect();
    use Step::{A, D, E};
    assert_eq!(written, [E, A, D, E, E, A]);
    assert_eq!(
        keys(&score, 0, 0),
        [Some(4), None, Some(2), None, Some(4), None]
    );
    assert_eq!(roots(&score), [D, Step::C]);
    assert_eq!(score.parts[0].abbreviation.as_deref(), Some("Cl."));
    let states = stated(&score, 0, 0);
    assert_eq!(states[2], Some(switch(Instrument::Piccolo)));
    assert_eq!(states[4], Some(back(Instrument::ClarinetBFlat)));
    assert_eq!(score.parts[0].stretches().len(), 3);

    // Another clef: the piccolo goes on in what it was read in, which the bar
    // before it had changed to, and the way back opens in the new one.
    let mut before = before;
    let measures = &mut before.parts[0].staves[0].measures;
    *measures[1].voices[0].events[0].clef_change_mut() = Some(Clef::ALTO);
    *measures[3].voices[0].events[0].clef_change_mut() = Some(Clef::TREBLE);
    let octaves = tuba_octaves();
    assert!(octaves < 0);
    let mut score = before.clone();
    let made = changed(&mut score, 0, Instrument::Tuba).expect("a tuba");
    // The piccolo's notes, far above a tuba, have no say and stay.
    assert_eq!(made.octaves, octaves);
    assert_eq!(heard(&score, 0), moved(heard(&before, 0), octaves));
    assert_eq!(others(&score), others(&before));
    let measures = &score.parts[0].staves[0].measures;
    let clefs: Vec<Option<Clef>> = measures.iter().map(|m| m.attributes.clef).collect();
    let (bass, alto) = (Some(Clef::BASS), Some(Clef::ALTO));
    assert_eq!(clefs, [bass, None, alto, None, bass, None]);
    assert_eq!(measures[1].voices[0].events[0].clef_change(), None);
}

#[test]
fn switched_part_drops_a_switch_that_says_nothing_new() {
    let _font = font_or_skip!();
    let before = switched_flute(Instrument::Piccolo, [(Step::D, 6), (Step::E, 6)]);
    let mut score = before.clone();
    let made = changed(&mut score, 0, Instrument::Piccolo).expect("a piccolo");
    assert!(!score.parts[0].switches(), "{:?}", stated(&score, 0, 0));
    assert_eq!(heard(&score, 0), moved(heard(&before, 0), made.octaves));
    assert_eq!(keys(&score, 0, 0), [Some(2), None, None, None, None, None]);
}

#[test]
fn switched_part_retransposed_keeps_the_other_stretch() {
    let before = switched_flute(Instrument::Piccolo, [(Step::D, 6), (Step::E, 6)]);
    let mut score = before.clone();
    let new = Instrument::ClarinetBFlat.row().transpose;
    parts::retranspose(&mut score, 0, new);
    assert_eq!(heard(&score, 0), heard(&before, 0));
    assert_eq!(others(&score), others(&before));
    assert_eq!(
        stated(&score, 0, 0)[4],
        Some(InstrumentSwitch {
            transpose: new,
            ..back(Instrument::Flute)
        })
    );
    assert_eq!(
        keys(&score, 0, 0),
        [Some(4), None, Some(2), None, Some(4), None]
    );
}

#[test]
fn switched_part_to_drums_plays_one_instrument() {
    let _font = font_or_skip!();
    let mut score = switched_flute(Instrument::ClarinetBFlat, [(Step::E, 5), (Step::B, 4)]);
    let measures = &mut score.parts[0].staves[0].measures;
    for measure in measures.iter_mut() {
        measure.voices[0].events = vec![rest()];
    }
    score.assign_ids();
    changed(&mut score, 0, Instrument::DrumSet).expect("there is no note");
    assert!(!score.parts[0].switches(), "{:?}", stated(&score, 0, 0));
    assert_eq!(keys(&score, 0, 0), [None; 6]);
}

#[test]
fn switched_part_gives_a_new_part_the_concert_key() {
    let added = |score: &Score, instrument| {
        let mut score = score.clone();
        let new = NewPart::of(instrument, NameLanguage::English);
        parts::put_in(&mut score, 1, new, &HashSet::new());
        score
    };

    // Concert F, then B flat inside the clarinet's bars.
    let mut score = switched_flute(Instrument::ClarinetBFlat, [(Step::E, 5), (Step::B, 4)]);
    let measures = &mut score.parts[0].staves[0].measures;
    for (bar, fifths) in [(0, -1), (2, 1), (3, 0), (4, -2)] {
        measures[bar].attributes.key = Some(Key::Fifths(fifths));
    }
    let oboe = added(&score, Instrument::Oboe);
    // The clarinet writing the same concert key otherwise is no change of it.
    assert_eq!(
        keys(&oboe, 1, 0),
        [Some(-1), None, None, Some(-2), None, None]
    );
    assert_eq!(parts::bar_keys(&oboe, None)[0].staff, Some((1, 0)));
    let clarinet = added(&score, Instrument::ClarinetBFlat);
    assert_eq!(
        keys(&clarinet, 1, 0),
        [Some(1), None, None, Some(0), None, None]
    );

    // Where nobody states a key, a change of instrument still changes what a
    // bare signature sounds as.
    for measure in &mut score.parts[0].staves[0].measures {
        measure.attributes.key = None;
    }
    let oboe = added(&score, Instrument::Oboe);
    assert_eq!(
        keys(&oboe, 1, 0),
        [None, None, Some(-2), None, Some(0), None]
    );

    // Another part's notes are spelled by the score's key, read in each bar by
    // what plays it: G flat here, and not the F sharp the part writes.
    let mut score = switched_flute(Instrument::ClarinetBFlat, [(Step::E, 5), (Step::B, 4)]);
    let measures = &mut score.parts[0].staves[0].measures;
    for (bar, fifths) in [(0, -6), (2, -4), (4, -6)] {
        measures[bar].attributes.key = Some(Key::Fifths(fifths));
    }
    let mut score = added(&score, Instrument::Oboe);
    for bar in [0, 2] {
        score.parts[1].staves[0].measures[bar].attributes.key = Some(Key::Fifths(6));
    }
    parts::retranspose(&mut score, 1, Instrument::Horn.row().transpose);
    assert_eq!(
        keys(&score, 1, 0),
        [Some(-5), None, Some(-5), None, None, None]
    );
}

#[test]
fn switched_part_adds_a_staff_with_its_switches() {
    let _font = font_or_skip!();
    let before = switched_flute(Instrument::ClarinetBFlat, [(Step::E, 5), (Step::B, 4)]);
    let mut score = before.clone();
    changed(&mut score, 0, Instrument::Piano).expect("a piano");
    assert_eq!(score.parts[0].staves.len(), 2);
    assert_eq!(stated(&score, 0, 1), stated(&score, 0, 0));
    assert_eq!(
        stated(&score, 0, 0)[2],
        Some(switch(Instrument::ClarinetBFlat))
    );
    assert_eq!(stated(&score, 0, 0)[4], Some(back(Instrument::Piano)));
    assert_eq!(keys(&score, 0, 1), keys(&score, 0, 0));
    assert_eq!(
        keys(&score, 0, 1),
        [Some(2), None, Some(4), None, Some(2), None]
    );
    assert_eq!(pitches(&score, 0, 1), []);
    assert_eq!(heard(&score, 0), heard(&before, 0));
    assert_eq!(others(&score), others(&before));
}

#[test]
fn switched_part_parts_its_lower_staff() {
    let _font = font_or_skip!();
    let music = |octave| {
        let bars = (0..6).map(|_| whole(Step::C, octave)).collect();
        let clef = if octave > 3 { Clef::TREBLE } else { Clef::BASS };
        staff(clef, 1, bars)
    };
    let mut score = scored(vec![part(Some("Piano"), vec![music(5), music(3)])]);
    score.parts[0].instrument = Some(Instrument::Piano);
    score.parts[0].abbreviation = Some("Pno.".to_owned());
    for staff in &mut score.parts[0].staves {
        let turns = [
            (2, Instrument::Celesta),
            (4, Instrument::Piano),
            (5, Instrument::Harpsichord),
        ];
        for (bar, instrument) in turns {
            staff.measures[bar].attributes.switch = Some(switch(instrument));
        }
    }
    let before = score.clone();
    let made = changed(&mut score, 0, Instrument::Flute).expect("a flute");
    assert_eq!(made.parted.split, [1]);

    let upper = stated(&score, 0, 0);
    assert_eq!(upper[2], Some(switch(Instrument::Celesta)));
    assert_eq!(upper[4], Some(back(Instrument::Flute)));
    assert_eq!(upper[5], Some(switch(Instrument::Harpsichord)));

    let unnamed = |transpose| {
        Some(InstrumentSwitch {
            instrument: None,
            transpose,
            short: None,
        })
    };
    let celesta = Instrument::Celesta.row().transpose;
    assert!(celesta.is_some());
    // The harpsichord sounds as what was before it, so without a name the
    // change to it says nothing.
    let lower = stated(&score, 1, 0);
    assert_eq!(
        lower,
        [None, None, unnamed(celesta), None, unnamed(None), None]
    );
    let was: Vec<Vec<i32>> = heard(&before, 0).iter().map(|bar| vec![bar[1]]).collect();
    assert_eq!(heard(&score, 1), was);
}

#[test]
fn switched_part_moves_and_undoes_exactly() {
    let font = font_or_skip!();
    let octaves = tuba_octaves();
    let before = switched_flute(Instrument::Piccolo, [(Step::D, 7), (Step::E, 7)]);
    let mut session = opened(before.clone(), font);
    let saved = bytes(&session);
    let part = part_id(&session, 0);
    let done = edited(
        &mut session,
        PartEdit::Change {
            part,
            instrument: Instrument::Tuba,
        },
    );
    assert_eq!(done.octaves, octaves);
    let score = session.score();
    assert_eq!(heard(score, 0), moved(heard(&before, 0), octaves));
    assert_eq!(others(score), others(&before));
    assert_eq!(stated(score, 0, 0)[2], Some(switch(Instrument::Piccolo)));
    assert_eq!(stated(score, 0, 0)[4], Some(back(Instrument::Tuba)));
    let changed = bytes(&session);

    session.undo().expect("one step");
    assert_eq!(bytes(&session), saved);
    assert!(!session.can_undo());
    session.redo().expect("and back");
    assert_eq!(bytes(&session), changed);
}

/// A flute of `bars` bars in D, a whole note a bar, D and G by turns.
fn flute(bars: usize) -> Score {
    let notes: Vec<(Step, i8)> = [(Step::D, 5), (Step::G, 5)]
        .into_iter()
        .cycle()
        .take(bars)
        .collect();
    let mut score = melody("Flute", &notes);
    let held = &mut score.parts[0];
    held.instrument = Some(Instrument::Flute);
    held.abbreviation = Some("Fl.".to_owned());
    held.staves[0].measures[0].attributes.key = Some(Key::Fifths(2));
    score
}

/// The bars from `first` to `last`, counted from 0, of the top staff.
fn selected(first: usize, last: usize) -> BarRange {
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

fn given(first: usize, last: usize, instrument: Instrument) -> PartEdit {
    PartEdit::PlayBars {
        bars: selected(first, last),
        instrument,
    }
}

/// Another instrument for the stretch that starts at the bar `bar` of the first
/// part.
fn retaken(session: &Session, bar: usize, instrument: Instrument) -> PartEdit {
    let part = &session.score().parts[0];
    PartEdit::PlaySwitch {
        part: part.id,
        measure: part.staves[0].measures[bar].id,
        instrument,
    }
}

fn dropped(session: &Session, bar: usize) -> PartEdit {
    let part = &session.score().parts[0];
    PartEdit::DropSwitch {
        part: part.id,
        measure: part.staves[0].measures[bar].id,
    }
}

/// Makes `edit` and sees that the score has no fault and that Undo and Redo
/// give back exactly what was there.
fn played_edit(session: &mut Session, edit: &PartEdit) -> PartsDone {
    let before = (bytes(session), exact(session.score()));
    let done = edited(session, edit.clone());
    let problems = otofu_document::lint(session.score());
    assert!(problems.is_empty(), "{problems:?}");
    let after = (bytes(session), exact(session.score()));
    session.undo().expect("one step");
    assert_eq!((bytes(session), exact(session.score())), before);
    session.redo().expect("and back");
    assert_eq!((bytes(session), exact(session.score())), after);
    done
}

/// What plays each bar of the part at `at`.
fn instruments(score: &Score, at: usize) -> Vec<Instrument> {
    (0..score.parts[at].measure_count())
        .map(|bar| score.instrument_at(at, bar).expect("a known one"))
        .collect()
}

/// The instrument, transposition and short name printed in each bar.
fn printed_by_bar(part: &Part) -> Vec<(Option<Instrument>, Option<Transpose>, String)> {
    (0..part.measure_count())
        .map(|bar| {
            let switch = part.switch_at(bar);
            let own = part.abbreviation.clone().unwrap_or_default();
            match switch {
                Some(switch) => (
                    switch.instrument,
                    switch.transpose,
                    switch.short.clone().unwrap_or(own),
                ),
                None => (part.instrument, part.transpose, own),
            }
        })
        .collect()
}

/// The clef each bar of a staff states.
fn stated_clefs(score: &Score, part: usize, staff: usize) -> Vec<Option<Clef>> {
    score.parts[part].staves[staff]
        .measures
        .iter()
        .map(|measure| measure.attributes.clef)
        .collect()
}

/// Every bar of `after` sounds as in `before` but those of `moved`, which are
/// `octaves` away.
fn assert_sounds(before: &Score, after: &Score, moved: &[usize], octaves: i8) {
    let mut wanted = heard(before, 0);
    for &bar in moved {
        for midi in &mut wanted[bar] {
            *midi += 12 * i32::from(octaves);
        }
    }
    assert_eq!(heard(after, 0), wanted);
}

/// Ties the first note of the bar `from` to that of the bar `from + 1`.
fn tie(score: &mut Score, from: usize) {
    let id = |score: &mut Score, bar| chord_at(score, 0, 0, bar).notes[0].id;
    let (from, to) = (id(score, from), id(score, from + 1));
    let tie = Spanner::new(SpannerKind::Tie, from, to);
    score.parts[0].spanners.push(tie);
    score.assign_ids();
}

#[test]
fn play_over_two_bars_comes_back() {
    let font = font_or_skip!();
    let mut before = flute(6);
    // Only the name tells what the part is, which a way back has to state.
    before.parts[0].instrument = None;
    add(&mut before, 0, 2, 0, chord_name(Step::C));
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    let done = played_edit(&mut session, &given(2, 3, Instrument::ClarinetBFlat));
    assert_eq!(done.octaves, 0);
    assert_eq!(done.instrument, Some(Instrument::ClarinetBFlat));

    let score = session.score();
    use Instrument::{ClarinetBFlat, Flute};
    assert_eq!(
        instruments(score, 0),
        [Flute, Flute, ClarinetBFlat, ClarinetBFlat, Flute, Flute]
    );
    assert_eq!(score.parts[0].instrument, Some(Flute));
    assert_eq!(score.parts[0].name.as_deref(), Some("Flute"));
    let states = stated(score, 0, 0);
    assert_eq!(states[2], Some(switch(ClarinetBFlat)));
    assert_eq!(states[4], Some(back(Flute)));
    assert_eq!(states.iter().flatten().count(), 2);
    assert_sounds(&before, score, &[], 0);
    use Step::{A, D, E, G};
    let written: Vec<Step> = pitches(score, 0, 0).iter().map(|p| p.step).collect();
    assert_eq!(written, [D, G, E, A, D, G]);
    assert_eq!(
        keys(score, 0, 0),
        [Some(2), None, Some(4), None, Some(2), None]
    );
    assert_eq!(roots(score), [D]);

    let measures = &score.parts[0].staves[0].measures;
    let row = &session.part_rows()[0];
    assert_eq!(
        row.switches,
        [
            SwitchRow {
                measure: measures[2].id,
                number: 3,
                instrument: Some(ClarinetBFlat),
            },
            SwitchRow {
                measure: measures[4].id,
                number: 5,
                instrument: Some(Flute),
            },
        ]
    );
    for (bar, instrument) in [(1, Flute), (3, ClarinetBFlat), (4, Flute)] {
        let marks = session.bar_marks(&selected(bar, bar)).expect("drawn");
        assert_eq!(marks.instrument, Some(instrument), "bar {bar}");
        assert!(marks.takes_instrument);
    }
}

#[test]
fn play_from_one_bar_runs_to_the_next_switch() {
    let font = font_or_skip!();
    let before = switched_flute(Instrument::Piccolo, [(Step::D, 6), (Step::E, 6)]);
    let mut session = opened(before.clone(), font);
    let done = played_edit(&mut session, &given(1, 1, Instrument::Oboe));
    let score = session.score();
    use Instrument::{Flute, Oboe, Piccolo};
    assert_eq!(
        instruments(score, 0),
        [Flute, Oboe, Piccolo, Piccolo, Flute, Flute]
    );
    assert_sounds(&before, score, &[1], done.octaves);
    assert_eq!(others(score), others(&before));
}

#[test]
fn play_from_one_bar_runs_to_the_end() {
    let font = font_or_skip!();
    let mut before = flute(6);
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    played_edit(&mut session, &given(3, 3, Instrument::ClarinetBFlat));
    let score = session.score();
    use Instrument::{ClarinetBFlat, Flute};
    assert_eq!(
        instruments(score, 0),
        [
            Flute,
            Flute,
            Flute,
            ClarinetBFlat,
            ClarinetBFlat,
            ClarinetBFlat
        ]
    );
    assert_eq!(stated(score, 0, 0).iter().flatten().count(), 1);
    assert_eq!(
        keys(score, 0, 0),
        [Some(2), None, None, Some(4), None, None]
    );
    assert_sounds(&before, score, &[], 0);
}

#[test]
fn play_inside_a_switch_comes_back_to_it() {
    let font = font_or_skip!();
    let mut before = flute(8);
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    let first = played_edit(&mut session, &given(2, 5, Instrument::Piccolo));
    let done = played_edit(&mut session, &given(3, 4, Instrument::ClarinetBFlat));
    let score = session.score();
    use Instrument::{ClarinetBFlat, Flute, Oboe, Piccolo};
    assert_eq!(
        instruments(score, 0),
        [
            Flute,
            Flute,
            Piccolo,
            ClarinetBFlat,
            ClarinetBFlat,
            Piccolo,
            Flute,
            Flute
        ]
    );
    assert_eq!(stated(score, 0, 0)[5], Some(switch(Piccolo)));
    // Each bar is an octave or more from where it was, or where it was.
    for (bar, (now, was)) in heard(score, 0).iter().zip(heard(&before, 0)).enumerate() {
        let octaves = match bar {
            2 | 5 => first.octaves,
            3 | 4 => first.octaves + done.octaves,
            _ => 0,
        };
        assert_eq!(now[0], was[0] + 12 * i32::from(octaves), "bar {bar}");
    }

    // A selection that covers changes replaces them.
    let before = session.score().clone();
    let done = played_edit(&mut session, &given(1, 6, Oboe));
    let score = session.score();
    assert_eq!(
        instruments(score, 0),
        [Flute, Oboe, Oboe, Oboe, Oboe, Oboe, Oboe, Flute]
    );
    assert_eq!(stated(score, 0, 0).iter().flatten().count(), 2);
    assert_sounds(&before, score, &[1, 2, 3, 4, 5, 6], done.octaves);
}

#[test]
fn play_what_is_in_force_changes_nothing() {
    let font = font_or_skip!();
    let mut before = switched_flute(Instrument::Piccolo, [(Step::D, 6), (Step::E, 6)]);
    // Nothing is stored on the way either.
    before.parts[0].instrument = None;
    let mut session = opened(before, font);
    let saved = bytes(&session);
    let piccolo = retaken(&session, 2, Instrument::Piccolo);
    for edit in [
        given(0, 1, Instrument::Flute),
        given(3, 3, Instrument::Piccolo),
        given(5, 5, Instrument::Flute),
        piccolo,
    ] {
        let done = session.edit_parts(&edit, NameLanguage::English);
        assert_eq!(done, Ok(None), "{edit:?}");
    }
    assert!(!session.can_undo());
    assert_eq!(bytes(&session), saved);
}

#[test]
fn play_what_was_before_takes_the_change_off() {
    let font = font_or_skip!();
    let mut before = flute(8);
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    let whole = exact(session.score());
    played_edit(&mut session, &given(2, 3, Instrument::Piccolo));
    let off = retaken(&session, 2, Instrument::Flute);
    played_edit(&mut session, &off);
    assert_eq!(exact(session.score()), whole);

    // Also by the bars, and where what goes on is itself a change.
    played_edit(&mut session, &given(2, 3, Instrument::Piccolo));
    played_edit(&mut session, &given(2, 3, Instrument::Flute));
    assert_eq!(exact(session.score()), whole);
    played_edit(&mut session, &given(1, 2, Instrument::Piccolo));
    played_edit(&mut session, &given(3, 4, Instrument::ClarinetBFlat));
    let merged = retaken(&session, 3, Instrument::Piccolo);
    played_edit(&mut session, &merged);
    let score = session.score();
    use Instrument::{Flute, Piccolo};
    assert_eq!(
        instruments(score, 0),
        [
            Flute, Piccolo, Piccolo, Piccolo, Piccolo, Flute, Flute, Flute
        ]
    );
    assert_eq!(stated(score, 0, 0).iter().flatten().count(), 2);
}

#[test]
fn play_moves_only_these_bars_by_octaves() {
    let font = font_or_skip!();
    let mut before = flute(6);
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    let done = played_edit(&mut session, &given(2, 3, Instrument::Tuba));
    assert!(done.octaves < 0);
    assert_sounds(&before, session.score(), &[2, 3], done.octaves);

    // Bars that play the new one already stay where they are.
    let mut before = switched_flute(Instrument::Piccolo, [(Step::D, 6), (Step::E, 6)]);
    for bar in [0, 1, 4, 5] {
        chord_at(&mut before, 0, 0, bar).notes[0].placement =
            NotePlacement::Pitched(Pitch::new(Step::D, 0, 4));
    }
    let mut session = opened(before.clone(), font_or_skip!());
    let done = played_edit(&mut session, &given(0, 5, Instrument::Piccolo));
    assert_eq!(done.octaves, 1);
    assert!(!session.score().parts[0].switches());
    assert_sounds(&before, session.score(), &[0, 1, 4, 5], 1);
}

#[test]
fn play_sets_and_restores_the_clef() {
    let font = font_or_skip!();
    let mut before = flute(8);
    let measures = &mut before.parts[0].staves[0].measures;
    // Another clef before the bars, and one inside them that goes.
    measures[1].attributes.clef = Some(Clef::ALTO);
    measures[5].attributes.clef = Some(Clef::TREBLE);
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    played_edit(&mut session, &given(3, 6, Instrument::Bassoon));
    let (treble, alto, bass) = (Some(Clef::TREBLE), Some(Clef::ALTO), Some(Clef::BASS));
    let clefs = stated_clefs(session.score(), 0, 0);
    assert_eq!(clefs, [treble, alto, None, bass, None, None, None, treble]);

    // Back to the flute: its own clef, not the one that was read before.
    let off = dropped(&session, 3);
    played_edit(&mut session, &off);
    let clefs = stated_clefs(session.score(), 0, 0);
    assert_eq!(clefs, [treble, alto, None, treble, None, None, None, None]);

    // A cello in the tenor clef keeps it for a bassoon, which reads it.
    let tenor = Clef {
        line: 4,
        ..Clef::ALTO
    };
    let mut cello = flute(4);
    cello.parts[0].instrument = Some(Instrument::Cello);
    cello.parts[0].name = Some("Cello".to_owned());
    let measures = &mut cello.parts[0].staves[0].measures;
    measures[0].attributes.clef = Some(Clef::BASS);
    measures[1].attributes.clef = Some(tenor);
    measures[2].attributes.clef = Some(Clef::BASS);
    cello.assign_ids();
    let mut session = opened(cello.clone(), font_or_skip!());
    played_edit(&mut session, &given(1, 2, Instrument::Bassoon));
    let clefs = stated_clefs(session.score(), 0, 0);
    assert_eq!(clefs, stated_clefs(&cello, 0, 0));
}

#[test]
fn play_takes_the_top_part_and_all_its_staves() {
    let font = font_or_skip!();
    let held = |clef, octave| {
        let bars = (0..4).map(|_| whole(Step::C, octave)).collect();
        staff(clef, 1, bars)
    };
    let mut before = scored(vec![
        part(Some("Flute"), vec![held(Clef::TREBLE, 5)]),
        part(
            Some("Piano"),
            vec![held(Clef::TREBLE, 5), held(Clef::BASS, 3)],
        ),
        part(Some("Cello"), vec![held(Clef::BASS, 3)]),
    ]);
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    let bar = |part, staff| BarAt {
        part,
        staff,
        measure: 1,
    };
    // Dragged upwards, from the cello to the piano's lower staff.
    let range = BarRange {
        from: bar(2, 0),
        to: bar(1, 1),
        stack: false,
    };
    let edit = PartEdit::PlayBars {
        bars: range,
        instrument: Instrument::Celesta,
    };
    played_edit(&mut session, &edit);
    let score = session.score();
    let celesta = switch(Instrument::Celesta);
    assert_eq!(stated(score, 1, 0)[1], Some(celesta.clone()));
    assert_eq!(stated(score, 1, 1), stated(score, 1, 0));
    for other in [0, 2] {
        assert!(!score.parts[other].switches());
        assert_eq!(score.parts[other].instrument, None);
    }

    // In a part view the bars are that part's.
    let cello = part_id(&session, 2);
    assert!(session.set_view(View::Part(cello)).is_some());
    let edit = PartEdit::PlayBars {
        bars: BarRange::one(bar(2, 0)),
        instrument: Instrument::DoubleBass,
    };
    let done = played_edit(&mut session, &edit);
    assert_eq!(done.part, Some(cello));
    assert!(session.score().parts[2].switches());
}

#[test]
fn play_from_the_first_bar_changes_the_parts_own() {
    let font = font_or_skip!();
    let mut before = flute(6);
    before.assign_ids();
    let mut session = opened(before, font);
    played_edit(&mut session, &given(3, 3, Instrument::Piccolo));
    let off = retaken(&session, 3, Instrument::Piccolo);
    assert_eq!(session.edit_parts(&off, NameLanguage::English), Ok(None));
    played_edit(&mut session, &given(4, 5, Instrument::Flute));
    let part = session.score().parts[0].id;
    let chosen = Sound {
        program: Some(12),
        ..Sound::new(part)
    };
    assert!(session.set_sound(chosen));
    let before = session.score().clone();

    played_edit(&mut session, &given(0, 1, Instrument::ClarinetBFlat));
    let score = session.score();
    let held = &score.parts[0];
    assert_eq!(held.instrument, Some(Instrument::ClarinetBFlat));
    assert_eq!(held.name.as_deref(), Some("Clarinet in B♭"));
    assert_eq!(held.abbreviation.as_deref(), Some("Cl."));
    assert_eq!(stated(score, 0, 0)[0], None);
    // What the other bars sound, play and print is as it was.
    assert_eq!(
        printed_by_bar(held)[2..],
        printed_by_bar(&before.parts[0])[2..]
    );
    assert_sounds(&before, score, &[], 0);
    assert_eq!(session.sound(part).program, None);
    session.undo().expect("one step");
    assert_eq!(session.sound(part), chosen);

    // What leads becomes what a later stretch plays, which then says nothing.
    // Every other way back is stated with the name it printed.
    played_edit(&mut session, &given(0, 2, Instrument::Piccolo));
    let held = &session.score().parts[0];
    assert_eq!(held.instrument, Some(Instrument::Piccolo));
    let states = stated(session.score(), 0, 0);
    assert_eq!(states[3], None);
    assert_eq!(
        states[4],
        Some(InstrumentSwitch {
            short: Some("Fl.".to_owned()),
            ..back(Instrument::Flute)
        })
    );

    // A name of one's own stays, and so ways back go on printing it.
    let mut before = flute(4);
    before.parts[0].name = Some("Solo".to_owned());
    before.assign_ids();
    let mut session = opened(before, font_or_skip!());
    played_edit(&mut session, &given(0, 1, Instrument::Oboe));
    let score = session.score();
    assert_eq!(score.parts[0].name.as_deref(), Some("Solo"));
    assert_eq!(stated(score, 0, 0)[2], Some(back(Instrument::Flute)));
}

#[test]
fn play_over_everything_is_the_panels_change() {
    let font = font_or_skip!();
    let mut before = flute(6);
    before.assign_ids();
    let mut by_bars = opened(before.clone(), font);
    let mut by_row = opened(before, font_or_skip!());
    let done = played_edit(&mut by_bars, &given(0, 5, Instrument::ClarinetBFlat));
    let row = PartEdit::Change {
        part: part_id(&by_row, 0),
        instrument: Instrument::ClarinetBFlat,
    };
    let changed = edited(&mut by_row, row);
    assert_eq!(exact(by_bars.score()), exact(by_row.score()));
    assert_eq!(done.octaves, changed.octaves);

    // With a change inside: it goes, and every bar moves as one.
    let before = switched_flute(Instrument::Piccolo, [(Step::D, 6), (Step::E, 6)]);
    let mut session = opened(before.clone(), font_or_skip!());
    let done = played_edit(&mut session, &given(0, 5, Instrument::Tuba));
    assert!(done.octaves < 0);
    let score = session.score();
    assert!(!score.parts[0].switches(), "{:?}", stated(score, 0, 0));
    assert_eq!(score.parts[0].name.as_deref(), Some("Tuba"));
    assert_sounds(&before, score, &[0, 1, 2, 3, 4, 5], done.octaves);

    // The part's own over everything: only the other bars change.
    let before = switched_flute(Instrument::Piccolo, [(Step::D, 7), (Step::E, 7)]);
    let mut session = opened(before.clone(), font_or_skip!());
    let done = played_edit(&mut session, &given(0, 5, Instrument::Flute));
    assert!(done.octaves < 0);
    let score = session.score();
    assert!(!score.parts[0].switches());
    assert_sounds(&before, score, &[2, 3], done.octaves);
    assert_eq!(keys(score, 0, 0), [Some(2), None, None, None, None, None]);
}

#[test]
fn play_cuts_a_tie_at_the_edge() {
    let font = font_or_skip!();
    let mut before = flute(6);
    for bar in 0..6 {
        chord_at(&mut before, 0, 0, bar).notes[0].placement =
            NotePlacement::Pitched(Pitch::new(Step::G, 1, 5));
    }
    chord_at(&mut before, 0, 0, 0).notes[0].accidental = Some(Accidental::Sharp);
    before.assign_ids();
    // Into the bars, inside them, and out of them.
    for from in [1, 2, 3] {
        tie(&mut before, from);
    }
    let mut session = opened(before.clone(), font);
    played_edit(&mut session, &given(2, 3, Instrument::Oboe));
    let score = session.score();
    let kept = &score.parts[0].spanners;
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].id, before.parts[0].spanners[1].id);
    // The note that stood under the tie now says its own sign.
    for bar in [2, 4] {
        let measure = &score.parts[0].staves[0].measures[bar];
        let Event::Chord(chord) = &measure.voices[0].events[0] else {
            panic!("a note")
        };
        assert_eq!(chord.notes[0].accidental, Some(Accidental::Sharp), "{bar}");
    }
}

#[test]
fn change_cuts_a_tie_the_octaves_split() {
    let font = font_or_skip!();
    let mut before = switched_flute(Instrument::Piccolo, [(Step::D, 5), (Step::D, 5)]);
    // As a file may have it: D5 to the same D5 of the piccolo, written lower.
    chord_at(&mut before, 0, 0, 1).notes[0].placement =
        NotePlacement::Pitched(Pitch::new(Step::D, 0, 6));
    tie(&mut before, 1);
    let mut session = opened(before, font);
    let part = part_id(&session, 0);
    for (instrument, kept) in [(Instrument::Oboe, 1), (Instrument::Tuba, 0)] {
        let edit = PartEdit::Change { part, instrument };
        let done = played_edit(&mut session, &edit);
        assert_eq!(done.octaves == 0, kept == 1, "{instrument:?}");
        assert_eq!(session.score().parts[0].spanners.len(), kept);
    }
}

#[test]
fn quarter_tie_is_not_one_pitch_with_its_semitone() {
    // The flute's D, tied over to the piccolo's D a quarter tone higher, which
    // the file wrote an octave lower. Only the flute's side moves for a tuba.
    for (from, kept) in [(0, 1), (1, 0)] {
        let mut before = switched_flute(Instrument::Piccolo, [(Step::D, 5), (Step::D, 5)]);
        chord_at(&mut before, 0, 0, 1).notes[0].placement =
            NotePlacement::Pitched(Pitch::altered(Step::D, from, 6));
        chord_at(&mut before, 0, 0, 2).notes[0].placement =
            NotePlacement::Pitched(Pitch::altered(Step::D, 1, 5));
        tie(&mut before, 1);
        let mut session = opened(before, font_or_skip!());
        let part = part_id(&session, 0);
        let edit = PartEdit::Change {
            part,
            instrument: Instrument::Tuba,
        };
        assert!(played_edit(&mut session, &edit).octaves < 0);
        // A tie the change splits is taken off; one that already joined two
        // pitches is not the change's to take.
        assert_eq!(session.score().parts[0].spanners.len(), kept, "from {from}");
    }
}

#[test]
fn play_splits_a_declared_rest() {
    let font = font_or_skip!();
    let resting = |name: &str| {
        let mut held = part(
            Some(name),
            vec![staff(Clef::TREBLE, 1, { (0..6).map(|_| rest()).collect() })],
        );
        held.staves[0].measures[0].multiple_rest = Some(6);
        held
    };
    // The one that plays keeps the score from gathering the others' bars.
    let mut playing = flute(6).parts.remove(0);
    playing.name = Some("Cello".to_owned());
    let mut before = scored(vec![resting("Flute"), resting("Oboe"), playing]);
    before.assign_ids();
    let mut session = opened(before, font);
    played_edit(&mut session, &given(2, 3, Instrument::Piccolo));
    let counts = |part: usize| -> Vec<Option<u32>> {
        let measures = &session.score().parts[part].staves[0].measures;
        measures.iter().map(|m| m.multiple_rest).collect()
    };
    assert_eq!(counts(0), [Some(2), None, Some(2), None, Some(2), None]);
    assert_eq!(counts(1), [Some(6), None, None, None, None, None]);
}

#[test]
fn play_keeps_a_chosen_sound() {
    let font = font_or_skip!();
    let mut before = flute(6);
    before.parts[0].instrument = None;
    before.assign_ids();
    let mut session = opened(before, font);
    let part = part_id(&session, 0);
    let chosen = Sound {
        program: Some(12),
        ..Sound::new(part)
    };
    assert!(session.set_sound(chosen));
    played_edit(&mut session, &given(2, 3, Instrument::Piccolo));
    assert_eq!(session.sound(part), chosen);
    let off = dropped(&session, 2);
    played_edit(&mut session, &off);
    assert_eq!(session.sound(part), chosen);
}

/// A flute in D, which turns to G at the fourth bar, over a timpani part that
/// plays in the first two bars and the last two of six.
fn band_with_timpani() -> Score {
    let mut top = flute(6).parts.remove(0);
    top.staves[0].measures[3].attributes.key = Some(Key::Fifths(1));
    let bars = [true, true, false, false, true, true]
        .map(|sounds| match sounds {
            true => whole(Step::A, 2),
            false => rest(),
        })
        .to_vec();
    let mut low = part(Some("Timpani"), vec![staff(Clef::BASS, 1, bars)]);
    low.instrument = Some(Instrument::Timpani);
    low.abbreviation = Some("Timp.".to_owned());
    low.staves[0].measures[0].attributes.key = Some(Key::Fifths(2));
    low.staves[0].measures[3].attributes.key = Some(Key::Fifths(1));
    scored(vec![top, low])
}

/// The bars from `first` to `last`, counted from 0, of the staff `staff` of the
/// part at `part`.
fn bars_of(part: usize, staff: usize, first: usize, last: usize) -> BarRange {
    let bar = |measure| BarAt {
        part,
        staff,
        measure,
    };
    BarRange {
        from: bar(first),
        to: bar(last),
        stack: false,
    }
}

fn played_by(part: usize, first: usize, last: usize, instrument: Instrument) -> PartEdit {
    PartEdit::PlayBars {
        bars: bars_of(part, 0, first, last),
        instrument,
    }
}

/// Whether each bar of a staff states a key that is not printed.
fn hidden_keys(score: &Score, part: usize, staff: usize) -> Vec<bool> {
    score.parts[part].staves[staff]
        .measures
        .iter()
        .map(|measure| measure.attributes.key_hidden)
        .collect()
}

fn drum_bars(score: &Score, part: usize, staff: usize) -> Vec<bool> {
    score.parts[part].staves[staff].drum_bars()
}

#[test]
fn play_drums_in_empty_bars() {
    let font = font_or_skip!();
    let before = band_with_timpani();
    let mut session = opened(before.clone(), font);
    let range = bars_of(1, 0, 2, 3);
    assert!(session.bar_marks(&range).expect("drawn").takes_instrument);
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::DrumSet));

    let score = session.score();
    let held = &score.parts[1];
    assert_eq!(held.instrument, Some(Instrument::Timpani));
    assert_eq!(held.switch_at(2), Some(&switch(Instrument::DrumSet)));
    assert_eq!(held.switch_at(4), Some(&back(Instrument::Timpani)));
    assert_eq!(
        drum_bars(score, 1, 0),
        [false, false, true, true, false, false]
    );
    // The other part is as it was.
    assert_eq!(
        format!("{:?}", score.parts[0]),
        format!("{:?}", before.parts[0])
    );
    // A drum part takes the item too.
    assert!(session.bar_marks(&range).expect("drawn").takes_instrument);

    // A key played under the drums is a drum, one after them a pitch.
    let written = |session: &mut Session, bar: usize, key: u8| {
        let pick = session.score().parts[1].staves[0].measures[bar].voices[0].events[0].id();
        let mut keys = KeyEntry::default();
        keys.start(session, &[pick], None, 0);
        let with = With {
            value: NoteValue::Whole,
            voice: None,
            mode: EntryMode::Overwrite,
        };
        keys.key(session, KeyEvent::Down(key), true, with)
            .expect("a good batch");
        match &session.score().parts[1].staves[0].measures[bar].voices[0].events[0] {
            Event::Chord(chord) => chord.notes[0].placement,
            Event::Rest(_) => panic!("no note in bar {bar}"),
        }
    };
    assert!(matches!(
        written(&mut session, 2, 38),
        NotePlacement::Unpitched {
            sound: Some(38),
            ..
        }
    ));
    assert_eq!(
        written(&mut session, 4, 45),
        NotePlacement::Pitched(Pitch::new(Step::A, 0, 2))
    );
}

#[test]
fn play_drums_state_no_printed_key() {
    let font = font_or_skip!();
    let mut session = opened(band_with_timpani(), font);
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::DrumSet));
    let score = session.score();
    assert_eq!(
        keys(score, 1, 0),
        [Some(2), None, Some(0), None, Some(1), None]
    );
    assert_eq!(
        hidden_keys(score, 1, 0),
        [false, false, true, false, false, false]
    );
    let clefs = stated_clefs(score, 1, 0);
    let (bass, drum) = (Some(Clef::BASS), Some(Clef::PERCUSSION));
    assert_eq!(clefs, [bass, None, drum, None, bass, None]);

    // A key chosen over the drums leaves them in none, and the pitched bars on
    // both sides of them take it.
    let set = |session: &mut Session, first, last, fifths| {
        let range = bars_of(0, 0, first, last);
        let edit = session.change_bars(&range, BarChange::Key(fifths));
        session
            .apply(edit.expect("a key").commands)
            .expect("applies");
    };
    set(&mut session, 0, 5, -1);
    let score = session.score();
    assert_eq!(
        keys(score, 1, 0),
        [Some(-1), None, Some(0), None, Some(-1), None]
    );
    assert_eq!(
        hidden_keys(score, 1, 0),
        [false, false, true, false, false, false]
    );
    // One chosen at a single bar holds up to the next change, which the drums
    // are not.
    set(&mut session, 1, 1, 3);
    let score = session.score();
    assert_eq!(
        keys(score, 1, 0),
        [Some(-1), Some(3), Some(0), None, Some(3), None]
    );
    assert_eq!(
        hidden_keys(score, 1, 0),
        [false, false, true, false, false, false]
    );
    session.undo().expect("a step");
    session.undo().expect("another");

    // A clef chosen over them leaves theirs.
    let range = bars_of(1, 0, 1, 5);
    let edit = session.change_bars(&range, BarChange::Clef(Clef::ALTO));
    session
        .apply(edit.expect("a clef").commands)
        .expect("applies");
    let score = session.score();
    let alto = Some(Clef::ALTO);
    assert_eq!(
        stated_clefs(score, 1, 0),
        [bass, alto, drum, None, alto, None]
    );
    assert_eq!(
        drum_bars(score, 1, 0),
        [false, false, true, true, false, false]
    );
}

#[test]
fn play_drums_comes_back_with_clef_and_key() {
    let font = font_or_skip!();
    let mut session = opened(band_with_timpani(), font);
    let whole_score = exact(session.score());
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::DrumSet));

    // Given back by the bars, the key that changed under the drums is there.
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::Timpani));
    assert_eq!(exact(session.score()), whole_score);

    // And by taking the change off.
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::DrumSet));
    let part = &session.score().parts[1];
    let off = PartEdit::DropSwitch {
        part: part.id,
        measure: part.staves[0].measures[2].id,
    };
    played_edit(&mut session, &off);
    assert_eq!(exact(session.score()), whole_score);

    // To another instrument than it had, which reads another clef.
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::Percussion));
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::ClarinetBFlat));
    let score = session.score();
    assert_eq!(drum_bars(score, 1, 0), [false; 6]);
    assert_eq!(
        keys(score, 1, 0),
        [Some(2), None, Some(4), Some(3), Some(1), None]
    );
    assert_eq!(hidden_keys(score, 1, 0), [false; 6]);
    let (bass, treble) = (Some(Clef::BASS), Some(Clef::TREBLE));
    assert_eq!(
        stated_clefs(score, 1, 0),
        [bass, None, treble, None, bass, None]
    );
}

#[test]
fn play_drums_from_the_first_bar_and_in_a_part_alone() {
    let font = font_or_skip!();
    // With no other part to tell it, the key after the drums is the one that
    // was in force there.
    let mut before = band_with_timpani();
    before.parts.remove(0);
    for bar in [0, 1] {
        before.parts[0].staves[0].measures[bar].voices[0].events = vec![rest()];
    }
    before.parts[0].staves[0].measures[2].voices[0].events = vec![whole(Step::A, 2)];
    before.assign_ids();
    let mut session = opened(before, font);
    played_edit(&mut session, &played_by(0, 0, 1, Instrument::DrumSet));
    let score = session.score();
    let held = &score.parts[0];
    assert_eq!(held.instrument, Some(Instrument::DrumSet));
    assert_eq!(held.name.as_deref(), Some("Drum Set"));
    assert_eq!(
        drum_bars(score, 0, 0),
        [true, true, false, false, false, false]
    );
    assert_eq!(
        keys(score, 0, 0),
        [Some(0), None, Some(2), Some(1), None, None]
    );
    assert!(hidden_keys(score, 0, 0)[0]);
    assert_eq!(
        held.switch_at(2).and_then(|at| at.instrument),
        Some(Instrument::Timpani)
    );

    // And back, to the key of the bar after.
    played_edit(&mut session, &played_by(0, 0, 1, Instrument::Timpani));
    let score = session.score();
    assert_eq!(drum_bars(score, 0, 0), [false; 6]);
    assert_eq!(
        keys(score, 0, 0),
        [Some(2), None, None, Some(1), None, None]
    );
}

#[test]
fn play_drums_on_both_staves_of_a_piano() {
    let font = font_or_skip!();
    // Notes around the empty bars, which would otherwise be gathered into one.
    let empty = |clef| {
        let bars = vec![whole(Step::C, 4), rest(), rest(), whole(Step::C, 4)];
        staff(clef, 1, bars)
    };
    let mut piano = part(Some("Piano"), vec![empty(Clef::TREBLE), empty(Clef::BASS)]);
    piano.instrument = Some(Instrument::Piano);
    let mut session = opened(scored(vec![piano]), font);
    let whole_score = exact(session.score());
    played_edit(&mut session, &played_by(0, 1, 2, Instrument::DrumSet));
    for staff in 0..2 {
        assert_eq!(
            drum_bars(session.score(), 0, staff),
            [false, true, true, false]
        );
    }
    played_edit(&mut session, &played_by(0, 1, 2, Instrument::Piano));
    assert_eq!(exact(session.score()), whole_score);
    // An instrument of one staff leaves the lower one its own clef.
    played_edit(&mut session, &played_by(0, 1, 2, Instrument::Percussion));
    played_edit(&mut session, &played_by(0, 1, 2, Instrument::Flute));
    let score = session.score();
    assert_eq!(drum_bars(score, 0, 1), [false; 4]);
    assert_eq!(
        stated_clefs(score, 0, 1),
        [Some(Clef::BASS), None, None, None]
    );
}

#[test]
fn play_drums_with_notes_is_refused() {
    let font = font_or_skip!();
    let mut session = opened(band_with_timpani(), font);
    let refused = |session: &mut Session, edit: &PartEdit| {
        let saved = bytes(session);
        let done = session.edit_parts(edit, NameLanguage::English);
        assert_eq!(done, Err(PartRefusal::Drums), "{edit:?}");
        assert_eq!(bytes(session), saved);
    };
    // Some bars, from one bar on, and all of them.
    refused(&mut session, &played_by(1, 1, 2, Instrument::DrumSet));
    refused(&mut session, &played_by(1, 3, 3, Instrument::DrumSet));
    refused(&mut session, &played_by(1, 0, 5, Instrument::DrumSet));
    let choice = played_by(1, 2, 3, Instrument::BassStaff);
    let done = session.edit_parts(&choice, NameLanguage::English);
    assert_eq!(done, Err(PartRefusal::Gone));
    assert!(!session.can_undo());

    // Drums with notes go to other drums, but not to pitches.
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::DrumSet));
    let snare = session.score().parts[1].staves[0].measures[2].voices[0].events[0].id();
    let mut keys = KeyEntry::default();
    keys.start(&session, &[snare], None, 0);
    let with = With {
        value: NoteValue::Quarter,
        voice: None,
        mode: EntryMode::Overwrite,
    };
    keys.key(&mut session, KeyEvent::Down(38), true, with)
        .expect("a good batch");
    let part = &session.score().parts[1];
    let (id, measure) = (part.id, part.staves[0].measures[2].id);
    for edit in [
        played_by(1, 2, 3, Instrument::Timpani),
        played_by(1, 0, 5, Instrument::Timpani),
        PartEdit::PlaySwitch {
            part: id,
            measure,
            instrument: Instrument::Flute,
        },
        PartEdit::DropSwitch { part: id, measure },
        PartEdit::Change {
            part: id,
            instrument: Instrument::DrumSet,
        },
    ] {
        refused(&mut session, &edit);
    }
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::Percussion));
}

#[test]
fn play_drums_keep_through_a_change_of_the_whole_part() {
    let font = font_or_skip!();
    let mut session = opened(band_with_timpani(), font);
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::DrumSet));
    // Another pitched instrument for the part leaves the drum bars as they are,
    // and a staff it adds is of drums where the first is.
    let part = session.score().parts[1].id;
    let change = |instrument| PartEdit::Change { part, instrument };
    played_edit(&mut session, &change(Instrument::Piano));
    let score = session.score();
    for staff in 0..2 {
        assert_eq!(
            drum_bars(score, 1, staff),
            [false, false, true, true, false, false]
        );
    }
    assert_eq!(keys(score, 1, 1), keys(score, 1, 0));
    session.undo().expect("a step");

    // One of drums turns every staff, which needs a part with no note.
    let done = session.edit_parts(&change(Instrument::DrumSet), NameLanguage::English);
    assert_eq!(done, Err(PartRefusal::Drums));
}

#[test]
fn play_drums_stay_on_a_staff_that_leaves_its_part() {
    let font = font_or_skip!();
    let held = |clef| {
        let bars = vec![whole(Step::C, 4), rest(), rest(), whole(Step::C, 4)];
        staff(clef, 1, bars)
    };
    let mut piano = part(Some("Piano"), vec![held(Clef::TREBLE), held(Clef::BASS)]);
    piano.instrument = Some(Instrument::Piano);
    let mut session = opened(scored(vec![piano]), font);
    played_edit(&mut session, &played_by(0, 1, 2, Instrument::DrumSet));
    let change = |session: &Session, at: usize, instrument| PartEdit::Change {
        part: part_id(session, at),
        instrument,
    };
    let edit = change(&session, 0, Instrument::Flute);
    played_edit(&mut session, &edit);
    let drums = [false, true, true, false];
    let score = session.score();
    assert_eq!(drum_bars(score, 1, 0), drums);
    let switched = score.parts[1].switch_at(1).and_then(|at| at.instrument);
    assert_eq!(switched, Some(Instrument::DrumSet));

    // Another instrument for the new part leaves them of drums.
    let edit = change(&session, 1, Instrument::ClarinetBFlat);
    played_edit(&mut session, &edit);
    assert_eq!(drum_bars(session.score(), 1, 0), drums);
}

#[test]
fn play_drums_end_on_a_staff_that_leaves_its_part() {
    let font = font_or_skip!();
    // Two staves of drums with two empty bars for the piano in the middle.
    let held = || {
        let struck = || {
            let mut chord =
                Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Whole));
            chord.notes[0].placement = NotePlacement::Unpitched {
                display: Some((Step::C, 5)),
                sound: Some(38),
            };
            Event::Chord(chord)
        };
        staff(
            Clef::PERCUSSION,
            1,
            vec![struck(), rest(), rest(), struck()],
        )
    };
    let mut drums = part(Some("Percussion"), vec![held(), held()]);
    drums.instrument = Some(Instrument::Percussion);
    let mut session = opened(scored(vec![drums]), font);
    played_edit(&mut session, &played_by(0, 1, 2, Instrument::Piano));
    let edit = PartEdit::Change {
        part: part_id(&session, 0),
        instrument: Instrument::DrumSet,
    };
    played_edit(&mut session, &edit);
    let score = session.score();
    assert_eq!(drum_bars(score, 1, 0), [true, false, false, true]);
    let stated = |bar: usize| {
        score.parts[1].staves[0].measures[bar]
            .attributes
            .switch
            .is_some()
    };
    assert_eq!([0, 1, 2, 3].map(stated), [false, true, false, true]);
}

#[test]
fn play_drums_without_a_change_keep_their_clef() {
    let font = font_or_skip!();
    // As a file may have it: a percussion clef inside a part and no change.
    let mut before = flute(3);
    let measures = &mut before.parts[0].staves[0].measures;
    measures[1].attributes.clef = Some(Clef::PERCUSSION);
    measures[2].attributes.clef = Some(Clef::TREBLE);
    let drum = NotePlacement::Unpitched {
        display: Some((Step::C, 5)),
        sound: Some(38),
    };
    chord_at(&mut before, 0, 0, 1).notes[0].placement = drum;
    before.assign_ids();
    let mut session = opened(before, font);
    let edit = PartEdit::Change {
        part: part_id(&session, 0),
        instrument: Instrument::Cello,
    };
    played_edit(&mut session, &edit);
    let score = session.score();
    assert_eq!(drum_bars(score, 0, 0), [false, true, false]);
    assert_eq!(
        chord_at(&mut score.clone(), 0, 0, 1).notes[0].placement,
        drum
    );
}

#[test]
fn play_drums_written_inside_a_bar_keep_their_clef() {
    let font = font_or_skip!();
    // As a file may have it: drums from the middle of the second bar on.
    let mut before = flute(4);
    let measures = &mut before.parts[0].staves[0].measures;
    let half = Duration::new(NoteValue::Half);
    let drum = |events: &mut Vec<Event>| {
        for event in events {
            let Event::Chord(chord) = event else {
                unreachable!("a note");
            };
            chord.notes[0].placement = NotePlacement::Unpitched {
                display: Some((Step::C, 5)),
                sound: Some(38),
            };
        }
    };
    let pitched = Event::Chord(Chord::single(Pitch::new(Step::D, 0, 5), half));
    let mut struck = vec![pitched.clone()];
    drum(&mut struck);
    *struck[0].clef_change_mut() = Some(Clef::PERCUSSION);
    measures[1].voices[0].events = vec![pitched, struck.remove(0)];
    drum(&mut measures[2].voices[0].events);
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    let edit = session.change_bars(&selected(0, 2), BarChange::Clef(Clef::ALTO));
    session
        .apply(edit.expect("a clef").commands)
        .expect("applies");
    let held = &session.score().parts[0].staves[0];
    let was = &before.parts[0].staves[0];
    assert_eq!(held.drum_notes(), was.drum_notes());
    assert_eq!(held.measures[0].attributes.clef, Some(Clef::ALTO));
}

#[test]
fn play_drums_survive_bars_taken_out() {
    let font = font_or_skip!();
    let mut session = opened(band_with_timpani(), font);
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::DrumSet));
    let take = |session: &mut Session, first, last| {
        let edit = session
            .remove_bars(&bars_of(0, 0, first, last))
            .expect("removed");
        session.apply(edit.commands).expect("applies");
    };
    // The second bar of the drums comes to head them.
    take(&mut session, 1, 2);
    let score = session.score();
    assert_eq!(drum_bars(score, 1, 0), [false, true, false, false]);
    assert_eq!(keys(score, 1, 0), [Some(2), Some(0), Some(1), None]);
    assert!(hidden_keys(score, 1, 0)[1]);
}

#[test]
fn play_dropped_switch_goes_to_the_one_before() {
    let font = font_or_skip!();
    let mut before = flute(8);
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    played_edit(&mut session, &given(2, 3, Instrument::Piccolo));
    played_edit(&mut session, &given(4, 5, Instrument::ClarinetBFlat));
    let before = session.score().clone();
    let off = dropped(&session, 4);
    let done = played_edit(&mut session, &off);
    let score = session.score();
    use Instrument::{Flute, Piccolo};
    assert_eq!(
        instruments(score, 0),
        [
            Flute, Flute, Piccolo, Piccolo, Piccolo, Piccolo, Flute, Flute
        ]
    );
    assert_eq!(done.instrument, Some(Piccolo));
    assert_sounds(&before, score, &[4, 5], done.octaves);
    assert_eq!(
        keys(score, 0, 0),
        [Some(2), None, None, None, None, None, None, None]
    );

    // A way back taken off: the other instrument goes on to where it ended.
    let before = session.score().clone();
    let off = dropped(&session, 6);
    let done = played_edit(&mut session, &off);
    let score = session.score();
    assert_eq!(
        instruments(score, 0),
        [
            Flute, Flute, Piccolo, Piccolo, Piccolo, Piccolo, Piccolo, Piccolo
        ]
    );
    assert_sounds(&before, score, &[6, 7], done.octaves);

    // A bar that states no change has none to take off.
    let saved = bytes(&session);
    let none = dropped(&session, 5);
    let done = session.edit_parts(&none, NameLanguage::English);
    assert_eq!(done, Err(PartRefusal::Gone));
    assert_eq!(bytes(&session), saved);
}

#[test]
fn play_is_one_undo_step() {
    let font = font_or_skip!();
    let mut before = flute(6);
    before.assign_ids();
    let mut session = opened(before, font);
    let saved = bytes(&session);
    edited(&mut session, given(2, 3, Instrument::Tuba));
    let second = retaken(&session, 2, Instrument::ClarinetBFlat);
    edited(&mut session, second);
    let third = dropped(&session, 2);
    edited(&mut session, third);
    for _ in 0..3 {
        session.undo().expect("a step each");
    }
    assert!(!session.can_undo());
    assert_eq!(bytes(&session), saved);
}

#[test]
fn play_comes_back_from_musicxml() {
    let font = font_or_skip!();
    let mut before = flute(6);
    before.parts[0].instrument = None;
    before.assign_ids();
    let mut session = opened(before, font);
    played_edit(&mut session, &given(2, 3, Instrument::ClarinetBFlat));
    let score = session.score();
    let xml = otofu_musicxml::write_score(score, &Default::default());
    let read = otofu_musicxml::parse_score(&xml).expect("what was written reads");
    assert_eq!(instruments(&read, 0), instruments(score, 0));
    assert_eq!(
        printed_by_bar(&read.parts[0]),
        printed_by_bar(&score.parts[0])
    );
    assert_eq!(heard(&read, 0), heard(score, 0));
    assert_eq!(keys(&read, 0, 0), keys(score, 0, 0));
}

/// A B flat clarinet told by its name alone, which takes the A for two bars,
/// as a file that states only the transpositions is read.
fn name_told_clarinet() -> Score {
    let mut score = flute(6);
    let held = &mut score.parts[0];
    held.name = Some("Clarinet".to_owned());
    held.abbreviation = Some("Cl.".to_owned());
    held.instrument = None;
    held.transpose = Instrument::ClarinetBFlat.row().transpose;
    // Concert C throughout.
    for (bar, instrument, fifths) in [
        (2, Instrument::ClarinetA, -3),
        (4, Instrument::ClarinetBFlat, 2),
    ] {
        let attributes = &mut held.staves[0].measures[bar].attributes;
        attributes.key = Some(Key::Fifths(fifths));
        attributes.switch = Some(InstrumentSwitch {
            instrument: None,
            transpose: instrument.row().transpose,
            short: None,
        });
    }
    score.assign_ids();
    score
}

/// What a switch of that file states once the name no longer tells it.
fn told(instrument: Instrument) -> InstrumentSwitch {
    InstrumentSwitch {
        short: Some("Cl.".to_owned()),
        ..switch(instrument)
    }
}

#[test]
fn play_from_the_first_bar_keeps_what_a_name_told() {
    let font = font_or_skip!();
    use Instrument::{ClarinetA, ClarinetBFlat, Flute, Oboe};
    let before = name_told_clarinet();
    let mut session = opened(before.clone(), font);
    played_edit(&mut session, &given(0, 1, Flute));
    let score = session.score();
    assert_eq!(score.parts[0].name.as_deref(), Some("Flute"));
    assert_eq!(
        instruments(score, 0),
        [
            Flute,
            Flute,
            ClarinetA,
            ClarinetA,
            ClarinetBFlat,
            ClarinetBFlat
        ]
    );
    assert_eq!(
        stated(score, 0, 0),
        [
            None,
            None,
            Some(told(ClarinetA)),
            None,
            Some(told(ClarinetBFlat)),
            None
        ]
    );
    assert_sounds(&before, score, &[], 0);
    assert_eq!(
        keys(score, 0, 0),
        [Some(0), None, Some(-3), None, Some(2), None]
    );

    // A change that is refused writes none of it.
    let mut score = before.clone();
    let refused = changed(&mut score, 0, Instrument::DrumSet);
    assert_eq!(refused, Err(PartRefusal::Drums));

    // The panel's change of the part says the same of the other stretch.
    let mut session = opened(before.clone(), font_or_skip!());
    let part = part_id(&session, 0);
    let edit = PartEdit::Change {
        part,
        instrument: Flute,
    };
    let done = played_edit(&mut session, &edit);
    let score = session.score();
    assert_eq!(
        instruments(score, 0),
        [Flute, Flute, ClarinetA, ClarinetA, Flute, Flute]
    );
    assert_eq!(stated(score, 0, 0)[2], Some(told(ClarinetA)));
    assert_eq!(stated(score, 0, 0)[4], Some(back(Flute)));
    assert_sounds(&before, score, &[0, 1, 4, 5], done.octaves);

    // What an unnamed part played is not known, and no name of the new
    // instrument is put on it, which the way back would then be read by.
    let mut before = flute(6);
    let held = &mut before.parts[0];
    held.name = None;
    held.abbreviation = None;
    held.instrument = None;
    before.assign_ids();
    let mut session = opened(before.clone(), font_or_skip!());
    played_edit(&mut session, &given(0, 1, Oboe));
    let score = session.score();
    assert_eq!(score.parts[0].name, None);
    assert_eq!(score.parts[0].abbreviation, None);
    let played: Vec<_> = (0..6).map(|bar| score.instrument_at(0, bar)).collect();
    assert_eq!(played, [Some(Oboe), Some(Oboe), None, None, None, None]);
    assert_sounds(&before, score, &[], 0);
    assert_eq!(keys(score, 0, 0), keys(&before, 0, 0));
}

#[test]
fn play_there_and_back_leaves_no_switch() {
    let font = font_or_skip!();
    use Instrument::{Flute, Piccolo};
    let numbered = |number: u8| {
        let bars = (0..6).map(|_| whole(Step::D, 5)).collect();
        let mut held = part(Some("Flute"), vec![staff(Clef::TREBLE, 1, bars)]);
        held.name = Some(format!("Flute {number}"));
        held.abbreviation = Some(format!("Fl. {number}"));
        held.instrument = Some(Flute);
        held
    };
    let mut before = scored(vec![numbered(1), numbered(2)]);
    before.assign_ids();
    let mut session = opened(before.clone(), font);
    let whole = exact(session.score());
    played_edit(&mut session, &given(0, 1, Piccolo));
    played_edit(&mut session, &given(0, 1, Flute));
    assert_eq!(exact(session.score()), whole);

    // An abbreviation of the file's own, which the table's takes over.
    let mut before = flute(6);
    before.parts[0].abbreviation = Some("Flt.".to_owned());
    before.assign_ids();
    for by_panel in [false, true] {
        let mut session = opened(before.clone(), font_or_skip!());
        played_edit(&mut session, &given(0, 1, Piccolo));
        let edit = if by_panel {
            PartEdit::Change {
                part: part_id(&session, 0),
                instrument: Flute,
            }
        } else {
            given(0, 1, Flute)
        };
        played_edit(&mut session, &edit);
        let score = session.score();
        assert!(!score.parts[0].switches(), "{:?}", stated(score, 0, 0));
        assert_eq!(score.parts[0].abbreviation.as_deref(), Some("Fl."));
        assert_eq!(instruments(score, 0), [Flute; 6]);
        assert_sounds(&before, score, &[], 0);
        assert_eq!(keys(score, 0, 0), keys(&before, 0, 0));
    }
}

#[test]
fn play_back_keeps_the_keys_spelling() {
    let _font = font_or_skip!();
    use Instrument::{AltoSax, ClarinetBFlat, Flute};
    let sharps = |fifths| {
        let mut score = flute(6);
        score.parts[0].staves[0].measures[0].attributes.key = Some(Key::Fifths(fifths));
        for (bar, step) in [Step::D, Step::G].into_iter().cycle().take(6).enumerate() {
            chord_at(&mut score, 0, 0, bar).notes[0].placement =
                NotePlacement::Pitched(Pitch::new(step, 1, 5));
        }
        score.assign_ids();
        score
    };
    for (fifths, other) in [(6, ClarinetBFlat), (5, AltoSax)] {
        let before = sharps(fifths);
        // There over two bars, then from the first, and back by each way.
        for (first, by_drop) in [(2, true), (2, false), (0, false)] {
            let mut session = opened(before.clone(), font_or_skip!());
            let whole = exact(session.score());
            let done = played_edit(&mut session, &given(first, first + 1, other));
            let back = if by_drop {
                dropped(&session, first)
            } else {
                given(first, first + 1, Flute)
            };
            let returned = played_edit(&mut session, &back);
            assert_eq!(
                keys(session.score(), 0, 0),
                [Some(fifths), None, None, None, None, None],
                "{other:?} {first}"
            );
            assert!(!session.score().parts[0].switches());
            // Nothing had to move, so the notes are as they were.
            assert_eq!((done.octaves, returned.octaves), (0, 0));
            assert_eq!(exact(session.score()), whole, "{other:?} {first}");
        }
    }

    // Six flats that turn to six sharps over the bars: the horn writes seven
    // sharps for those, which says that they were not the flats before.
    let mut before = sharps(6);
    let measures = &mut before.parts[0].staves[0].measures;
    measures[0].attributes.key = Some(Key::Fifths(-6));
    measures[2].attributes.key = Some(Key::Fifths(6));
    // Low enough for the horn, so that nothing moves by an octave.
    for (bar, step, alter) in [(0, Step::D, -1), (1, Step::G, -1), (2, Step::D, 1)] {
        chord_at(&mut before, 0, 0, bar).notes[0].placement =
            NotePlacement::Pitched(Pitch::new(step, alter, 4));
    }
    let mut session = opened(before.clone(), font_or_skip!());
    let whole = exact(session.score());
    played_edit(&mut session, &given(1, 2, Instrument::Horn));
    let back = dropped(&session, 1);
    played_edit(&mut session, &back);
    assert_eq!(
        keys(session.score(), 0, 0),
        [Some(-6), None, Some(6), None, None, None]
    );
    assert_eq!(exact(session.score()), whole);
}

/// [`opened`], with every bar of rest drawn by itself, so that a selection is
/// the bars it names.
fn ungathered(score: Score, font: SmuflFont) -> Session {
    let mut options = EngraveOptions::default();
    options.rests.consolidate = false;
    Session::open(Document::new(score, options), font, Box::new(NominalText))
}

/// Parts of one instrument each, resting for `bars` bars but for a whole note
/// in the first, in the concert key of `keys`, stated at the bars it names.
fn resting_parts(instruments: &[Instrument], bars: usize, stated_at: &[(usize, i8)]) -> Score {
    let parts = instruments
        .iter()
        .map(|&instrument| {
            let row = instrument.row();
            let mut events = vec![rest(); bars];
            if !instrument.is_drums() {
                events[0] = whole(Step::D, 4);
            }
            let mut held = part(
                Some(row.name(NameLanguage::English)),
                vec![staff(row.clefs[0], 1, events)],
            );
            held.instrument = Some(instrument);
            held.transpose = row.transpose;
            if !instrument.is_drums() {
                for &(bar, fifths) in stated_at {
                    held.staves[0].measures[bar].attributes.key = Some(Key::Fifths(fifths));
                }
            }
            held
        })
        .collect();
    scored(parts)
}

/// What each bar of a staff reads in.
fn read_in(score: &Score, part: usize) -> Vec<i8> {
    let mut running = 0;
    keys(score, part, 0)
        .into_iter()
        .map(|stated| {
            running = stated.unwrap_or(running);
            running
        })
        .collect()
}

#[test]
fn play_drums_back_to_pitches_keeps_the_key_where_no_part_tells_it() {
    let font = font_or_skip!();
    let before = resting_parts(&[Instrument::Flute, Instrument::DrumSet], 6, &[(0, -3)]);
    let mut session = ungathered(before, font);
    played_edit(&mut session, &played_by(0, 2, 3, Instrument::Percussion));
    // The flute is of drums where the drum set turns to the timpani.
    played_edit(&mut session, &played_by(1, 2, 3, Instrument::Timpani));
    assert_eq!(read_in(session.score(), 1)[2..4], [-3, -3]);
}

#[test]
fn play_drums_leave_the_key_to_the_parts_pitched_there() {
    let font = font_or_skip!();
    let instruments = [Instrument::Flute, Instrument::Cello];
    let before = resting_parts(&instruments, 9, &[(0, 0), (3, 3)]);
    let mut session = ungathered(before, font);
    played_edit(&mut session, &played_by(0, 2, 5, Instrument::DrumSet));
    played_edit(&mut session, &played_by(1, 6, 7, Instrument::Percussion));
    edited(&mut session, add_of(Instrument::Piano));
    let score = session.score();
    let piano = score
        .parts
        .iter()
        .position(|part| part.instrument == Some(Instrument::Piano))
        .expect("added");
    assert_eq!(read_in(score, piano), [0, 0, 0, 3, 3, 3, 3, 3, 3]);
}

#[test]
fn play_drums_end_in_a_stated_key_even_where_it_is_open() {
    let font = font_or_skip!();
    let before = resting_parts(&[Instrument::Flute], 9, &[(0, 2), (6, 0)]);
    let mut session = ungathered(before, font);
    played_edit(&mut session, &played_by(0, 2, 5, Instrument::DrumSet));
    assert_eq!(keys(session.score(), 0, 0)[6], Some(0));

    // A part that comes in reads the change to C.
    edited(&mut session, add_of(Instrument::Cello));
    let read = read_in(session.score(), 1);
    assert_eq!(read, [2, 2, 2, 2, 2, 2, 0, 0, 0]);
    session.undo().expect("a step");

    // A key chosen on one bar before the drums ends at it.
    let range = bars_of(0, 0, 1, 1);
    let edit = session.change_bars(&range, BarChange::Key(-3));
    session
        .apply(edit.expect("a key").commands)
        .expect("applies");
    let read = read_in(session.score(), 0);
    assert_eq!(read, [2, -3, 0, 0, 0, 0, 0, 0, 0]);
    session.undo().expect("a step");

    // The clarinet writes the two sharps of B flat there as no signature.
    let before = resting_parts(&[Instrument::Flute], 6, &[(0, -2)]);
    let mut session = ungathered(before, font_or_skip!());
    played_edit(&mut session, &played_by(0, 2, 3, Instrument::DrumSet));
    let part = part_id(&session, 0);
    let instrument = Instrument::ClarinetBFlat;
    played_edit(&mut session, &PartEdit::Change { part, instrument });
    assert_eq!(keys(session.score(), 0, 0)[4], Some(0));

    // And one chosen over the drums states it after them too.
    let range = bars_of(0, 0, 0, 5);
    let edit = session.change_bars(&range, BarChange::Key(0));
    session
        .apply(edit.expect("a key").commands)
        .expect("applies");
    assert_eq!(keys(session.score(), 0, 0)[4], Some(0));
}

#[test]
fn play_drums_of_a_file_keep_their_key_when_bars_go() {
    let font = font_or_skip!();
    // Two sharps, a percussion clef at the fourth bar and treble at the sixth,
    // with no key of their own and no change of instrument.
    let mut before = flute(8);
    let measures = &mut before.parts[0].staves[0].measures;
    measures[3].attributes.clef = Some(Clef::PERCUSSION);
    measures[5].attributes.clef = Some(Clef::TREBLE);
    before.assign_ids();
    let mut session = ungathered(before, font);
    let edit = session.remove_bars(&bars_of(0, 0, 2, 2)).expect("removed");
    session.apply(edit.commands).expect("applies");
    assert_eq!(read_in(session.score(), 0), [2; 7]);
}

#[test]
fn play_drums_over_every_bar_around_drums_with_notes() {
    let font = font_or_skip!();
    let before = resting_parts(&[Instrument::Flute], 6, &[(0, 0)]);
    let mut session = ungathered(before, font);
    let empty = |session: &Session| {
        let mut score = session.score().clone();
        score.parts[0].staves[0].measures[0].voices[0].events = vec![rest()];
        score
    };
    let mut held = empty(&session);
    held.assign_ids();
    session = ungathered(held, font_or_skip!());
    played_edit(&mut session, &played_by(0, 2, 3, Instrument::DrumSet));
    let rest_id = session.score().parts[0].staves[0].measures[2].voices[0].events[0].id();
    let mut keys = KeyEntry::default();
    keys.start(&session, &[rest_id], None, 0);
    let with = With {
        value: NoteValue::Quarter,
        voice: None,
        mode: EntryMode::Overwrite,
    };
    keys.key(&mut session, KeyEvent::Down(38), true, with)
        .expect("a good batch");

    // Every bar turns to drums but the two with the note, which are of them.
    played_edit(&mut session, &played_by(0, 0, 5, Instrument::DrumSet));
    let score = session.score();
    assert_eq!(drum_bars(score, 0, 0), [true; 6]);
    assert_eq!(score.parts[0].instrument, Some(Instrument::DrumSet));
    assert!(!score.parts[0].switches());
}

#[test]
fn play_drums_inside_a_bar_are_not_moved_with_the_pitches() {
    let font = font_or_skip!();
    // As a file may have it: a pitch written for a drum, from the middle of a
    // bar on.
    let mut before = flute(3);
    let half = Duration::new(NoteValue::Half);
    let pitched = Event::Chord(Chord::single(Pitch::new(Step::D, 0, 5), half));
    let mut struck = pitched.clone();
    *struck.clef_change_mut() = Some(Clef::PERCUSSION);
    let measures = &mut before.parts[0].staves[0].measures;
    measures[1].voices[0].events = vec![pitched, struck];
    measures[2].attributes.clef = Some(Clef::TREBLE);
    before.assign_ids();
    let mut session = ungathered(before, font);
    let part = part_id(&session, 0);
    let instrument = Instrument::ClarinetBFlat;
    played_edit(&mut session, &PartEdit::Change { part, instrument });
    let events = &session.score().parts[0].staves[0].measures[1].voices[0].events;
    let written: Vec<Pitch> = events
        .iter()
        .flat_map(|event| match event {
            Event::Chord(chord) => chord.notes.iter().filter_map(|note| note.pitch()),
            Event::Rest(_) => unreachable!("a note"),
        })
        .collect();
    assert_eq!(
        written,
        [Pitch::new(Step::E, 0, 5), Pitch::new(Step::D, 0, 5)]
    );
}
