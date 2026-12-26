//! Chord names typed along the notes and beats, changed, and deleted.

use otofu_document::Document;
use otofu_drawlist::{Point, Rect, TextAlign};
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::{Attached, MarkKind, MarkRole, Source, StaffLayout};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Beats, Chord, ChordKind, Command, Degree, DegreeKind, Direction, DirectionKind, Duration,
    Event, Harmony, HarmonyNote, Id, Measure, NoteValue, Part, Pitch, Rest, Score, Staff, Step,
    TimeSignature, Transpose, Voice,
};
use otofu_session::{
    Leave, Session, TypeLine, TypePlace, TypeRefusal, TypeSpot, Typed, View, chord_name_paste,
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

fn pitched(step: Step, octave: i8, value: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(step, 0, octave),
        Duration::new(value),
    ))
}

fn note(value: NoteValue) -> Event {
    pitched(Step::B, 4, value)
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

/// One staff with these bars.
fn solo(bars: Vec<Vec<Event>>) -> Score {
    scored(vec![bars])
}

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

fn beat(numerator: i64, denominator: i64) -> Beats {
    Beats::new(numerator, denominator)
}

fn event(session: &Session, part: usize, bar: usize, index: usize) -> &Event {
    &session.score().parts[part].staves[0].measures[bar].voices[0].events[index]
}

fn event_mut(score: &mut Score, bar: usize, index: usize) -> &mut Event {
    &mut score.parts[0].staves[0].measures[bar].voices[0].events[index]
}

fn add(event: &mut Event, offset: Beats, kind: DirectionKind) {
    let direction = Direction {
        kind,
        placement: None,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    };
    match event {
        Event::Chord(chord) => chord.directions.push(direction),
        Event::Rest(rest) => rest.directions.push(direction),
    }
}

fn parsed(text: &str) -> DirectionKind {
    DirectionKind::Harmony(Harmony::parse(text).expect("a chord name"))
}

/// A name no typing makes: its text holds a space, and it hides a degree.
fn imported() -> Harmony {
    Harmony {
        root: HarmonyNote {
            step: Step::C,
            alter: 0,
        },
        kind: ChordKind::Major,
        text: Some("(add 9)".into()),
        bass: None,
        degrees: vec![Degree {
            value: 9,
            alter: 0,
            kind: DegreeKind::Add,
            printed: false,
        }],
    }
}

fn words(text: &str) -> DirectionKind {
    DirectionKind::Words {
        text: text.into(),
        italic: false,
        bold: true,
        size: None,
    }
}

fn metronome() -> DirectionKind {
    DirectionKind::Metronome {
        beat: NoteValue::Quarter,
        dots: 0,
        per_minute: "96".into(),
        parentheses: false,
    }
}

/// Every chord name of a part's staff: bar, moment and what typing gives it.
fn names(session: &Session, part: usize) -> Vec<(usize, Beats, String)> {
    let time = TimeSignature::new(4, 4);
    let mut names = Vec::new();
    for (bar, measure) in session.score().parts[part].staves[0]
        .measures
        .iter()
        .enumerate()
    {
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                for direction in event.directions() {
                    if let DirectionKind::Harmony(harmony) = &direction.kind {
                        names.push((bar, onset + direction.offset, harmony.typed()));
                    }
                }
                onset += event.whole_notes(&time);
            }
        }
    }
    names.sort();
    names
}

fn named(list: &[(usize, Beats, &str)]) -> Vec<(usize, Beats, String)> {
    list.iter()
        .map(|&(bar, onset, text)| (bar, onset, text.to_owned()))
        .collect()
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score serializes")
}

fn undo_all(session: &mut Session, steps: usize, before: &str) {
    for _ in 0..steps {
        session.undo().expect("a step");
    }
    assert_eq!(json(session), before);
    assert!(session.undo().is_none(), "there were only those steps");
}

fn place_of(session: &Session, part: usize, bar: usize, onset: Beats) -> TypePlace {
    TypePlace::ChordName {
        measure: session.score().parts[part].staves[0].measures[bar].id,
        onset,
    }
}

/// The bar and moment of a place on a part's staff.
fn moment(session: &Session, part: usize, at: TypePlace) -> (usize, Beats) {
    let TypePlace::ChordName { measure, onset } = at else {
        panic!("a place for a chord name");
    };
    let bar = session.score().parts[part].staves[0]
        .measures
        .iter()
        .position(|held| held.id == measure)
        .expect("a bar of the staff");
    (bar, onset)
}

/// Applies what a call takes, as one step, and checks that no event is sent
/// its directions twice.
fn apply(session: &mut Session, typed: &Typed) {
    let mut sent = HashSet::new();
    for command in &typed.commands {
        if let Command::SetDirections { event, .. } = command {
            assert!(sent.insert(*event), "two lists for one event");
        }
    }
    if !typed.commands.is_empty() {
        session
            .apply(typed.commands.clone())
            .expect("the edit applies");
    }
}

/// The field as a front end holds it.
struct Field {
    at: TypePlace,
    was: String,
}

impl Field {
    fn at(session: &Session, at: TypePlace) -> Field {
        let was = session.type_spot(&at).expect("the place is drawn").text;
        Field { at, was }
    }

    /// Changes the text, or leaves the field, and applies what that takes.
    fn send(
        &mut self,
        session: &mut Session,
        text: &str,
        leave: Leave,
    ) -> Result<Typed, TypeRefusal> {
        let typed = session.typed(&self.at, &self.was, text, leave)?;
        apply(session, &typed);
        if let Some(to) = typed.to {
            self.at = to;
            self.was = match &typed.text {
                Some(text) => text.clone(),
                None => session.type_spot(&to).expect("the place is drawn").text,
            };
        }
        Ok(typed)
    }

    /// Leaves the field as it is.
    fn go(&mut self, session: &mut Session, leave: Leave) -> Typed {
        let text = self.was.clone();
        self.send(session, &text, leave).expect("nothing to refuse")
    }
}

/// The places met by leaving the field over and over, the first one included.
fn walk(session: &mut Session, from: TypePlace, leave: Leave) -> Vec<(usize, Beats)> {
    let before = json(session);
    let mut field = Field::at(session, from);
    let mut met = vec![moment(session, 0, from)];
    loop {
        let last = field.at;
        let typed = field.go(session, leave);
        assert!(typed.commands.is_empty(), "walking changes nothing");
        if field.at == last {
            break;
        }
        met.push(moment(session, 0, field.at));
    }
    assert_eq!(json(session), before);
    met
}

fn top_staff(session: &Session) -> &StaffLayout {
    &session.layout().pages[0].systems[0].staves[0]
}

fn spot(session: &Session, at: TypePlace) -> TypeSpot {
    session.type_spot(&at).expect("the place is drawn")
}

/// Where the root of a name is drawn: its source, left edge and baseline.
fn inked(session: &Session, part: usize, bar: usize, onset: Beats) -> (Source, f32, f32) {
    let spot = spot(session, place_of(session, part, bar, onset));
    let source = spot.ink.expect("the name is drawn");
    let root = session
        .layout()
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| &system.staves)
        .flat_map(|staff| &staff.marks)
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if mark.source == Some(source) => Some(text.position),
            _ => None,
        })
        .expect("the name has a root");
    (source, root.x, root.y)
}

fn chord_ink(session: &Session) -> usize {
    session
        .layout()
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| &system.staves)
        .flat_map(|staff| &staff.marks)
        .filter(|mark| mark.role() == MarkRole::ChordSymbol)
        .count()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn chord_stops_are_notes_and_beats() {
    let mut score = solo(vec![
        vec![
            note(NoteValue::Quarter),
            note(NoteValue::Eighth),
            note(NoteValue::Eighth),
            note(NoteValue::Half),
        ],
        whole(),
        vec![note(NoteValue::Half)],
    ]);
    // A second voice adds its own starts, and an imported name its moment.
    let second = Voice {
        number: 2,
        events: vec![
            note(NoteValue::Eighth),
            note(NoteValue::Eighth),
            note(NoteValue::Half),
        ],
    };
    score.parts[0].staves[0].measures[1].voices.push(second);
    add(event_mut(&mut score, 1, 0), beat(5, 16), parsed("C"));
    score.parts[0].staves[0].measures[2].attributes.time = Some(TimeSignature::new(6, 8));
    score.assign_ids();
    let mut session = opened(score, font_or_skip!());

    let first = place_of(&session, 0, 0, beat(0, 1));
    let expected = [
        (0, beat(0, 1)),
        (0, beat(1, 4)),
        (0, beat(3, 8)),
        (0, beat(1, 2)),
        (0, beat(3, 4)),
        (1, beat(0, 1)),
        (1, beat(1, 8)),
        (1, beat(1, 4)),
        (1, beat(5, 16)),
        (1, beat(1, 2)),
        (1, beat(3, 4)),
        // Six-eight counts two beats, and the bar holds half of one more.
        (2, beat(0, 1)),
        (2, beat(3, 8)),
    ];
    assert_eq!(walk(&mut session, first, Leave::Next), expected);
    let last = place_of(&session, 0, 2, beat(3, 8));
    let mut back = walk(&mut session, last, Leave::Previous);
    back.reverse();
    assert_eq!(back, expected);
}

#[test]
fn chord_in_free_time_stops_at_notes() {
    let mut score = solo(vec![vec![note(NoteValue::Half), note(NoteValue::Whole)]]);
    score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    let mut session = opened(score, font_or_skip!());

    let first = place_of(&session, 0, 0, beat(0, 1));
    assert_eq!(
        walk(&mut session, first, Leave::Next),
        [(0, beat(0, 1)), (0, beat(1, 2))]
    );
}

#[test]
fn chord_over_a_whole_bar_rest() {
    // As a new document is: every silent bar is shown.
    let mut options = EngraveOptions::default();
    options.rests.consolidate = false;
    let mut session = Session::open(
        Document::new(solo(vec![silent(), silent()]), options),
        font_or_skip!(),
        Box::new(NominalText),
    );
    let before = json(&session);
    let rest = event(&session, 0, 0, 0).id();
    let start = session
        .type_start(&[Source::new(rest)], TypeLine::ChordNames)
        .expect("a rest takes chord names");
    assert_eq!(moment(&session, 0, start), (0, beat(0, 1)));
    assert_eq!(spot(&session, start).owner, rest);

    let mut field = Field::at(&session, start);
    field.send(&mut session, "C ", Leave::Stay).expect("a name");
    assert_eq!(moment(&session, 0, field.at), (0, beat(1, 4)));
    field.send(&mut session, "G7", Leave::End).expect("a name");
    assert_eq!(
        names(&session, 0),
        named(&[(0, beat(0, 1), "C"), (0, beat(1, 4), "G7")])
    );
    undo_all(&mut session, 2, &before);

    // Pasted, the names go into one list and are one step.
    let mut field = Field::at(&session, start);
    let typed = field
        .send(&mut session, "C G7\u{3000}Am F Dm", Leave::End)
        .expect("names");

    assert_eq!(typed.commands.len(), 2, "one list for each rest");
    assert_eq!(
        names(&session, 0),
        named(&[
            (0, beat(0, 1), "C"),
            (0, beat(1, 4), "G7"),
            (0, beat(1, 2), "Am"),
            (0, beat(3, 4), "F"),
            (1, beat(0, 1), "Dm"),
        ])
    );
    undo_all(&mut session, 1, &before);

    // What has no stop left is counted.
    let mut field = Field::at(&session, place_of(&session, 0, 1, beat(1, 2)));
    let typed = field
        .send(&mut session, "C F G Am", Leave::Stay)
        .expect("names");
    let last = place_of(&session, 0, 1, beat(3, 4));
    assert_eq!((typed.to, typed.left_over), (Some(last), Some(2)));
    assert_eq!(
        names(&session, 0),
        named(&[(1, beat(1, 2), "C"), (1, beat(3, 4), "F")])
    );
    undo_all(&mut session, 1, &before);
}

#[test]
fn chord_tab_goes_to_the_next_bar() {
    let mut session = opened(
        solo(vec![quarters(), quarters(), quarters()]),
        font_or_skip!(),
    );
    let before = json(&session);
    let mut field = Field::at(&session, place_of(&session, 0, 0, beat(1, 4)));

    field
        .send(&mut session, "C", Leave::NextBar)
        .expect("a name");
    assert_eq!(moment(&session, 0, field.at), (1, beat(0, 1)));
    field.go(&mut session, Leave::Next);
    field.go(&mut session, Leave::PreviousBar);
    assert_eq!(moment(&session, 0, field.at), (0, beat(0, 1)));
    // Where there is nowhere to go, the field stays.
    field.go(&mut session, Leave::PreviousBar);
    assert_eq!(moment(&session, 0, field.at), (0, beat(0, 1)));
    field.go(&mut session, Leave::Previous);
    assert_eq!(moment(&session, 0, field.at), (0, beat(0, 1)));
    field.at = place_of(&session, 0, 2, beat(1, 2));
    field.go(&mut session, Leave::NextBar);
    assert_eq!(moment(&session, 0, field.at), (2, beat(1, 2)));

    assert_eq!(names(&session, 0), named(&[(0, beat(1, 4), "C")]));
    undo_all(&mut session, 1, &before);
}

#[test]
fn chord_join_and_verses_do_nothing() {
    let session = opened(solo(vec![quarters()]), font_or_skip!());
    let at = place_of(&session, 0, 0, beat(1, 4));
    for leave in [Leave::Join, Leave::VerseDown, Leave::VerseUp] {
        let typed = session.typed(&at, "", "C G", leave).expect("nothing read");
        assert!(typed.commands.is_empty());
        assert_eq!((typed.to, typed.text.as_deref()), (Some(at), Some("C G")));
    }
}

#[test]
fn chord_changed_in_place_keeps_its_offset() {
    let mut score = solo(vec![whole()]);
    let host = event_mut(&mut score, 0, 0);
    add(host, beat(1, 2), parsed("G"));
    add(host, beat(0, 1), words("Allegro"));
    add(host, beat(0, 1), metronome());
    let Event::Chord(chord) = host else {
        unreachable!()
    };
    chord.directions[0].shift = 3;
    chord.directions[0].source_height = Some(8);
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);
    let had = event(&session, 0, 0, 0).directions().to_vec();
    let id = event(&session, 0, 0, 0).id();
    let pick = Source::attached(id, Attached::Direction, 0);

    let mut field = Field::at(&session, place_of(&session, 0, 0, beat(1, 2)));
    assert_eq!(field.was, "G");
    let typed = session
        .typed(&field.at, "G", "Gm7", Leave::End)
        .expect("a name");
    assert_eq!(session.still_picked(&[pick], &typed.commands), [pick]);
    field.send(&mut session, "Gm7", Leave::End).expect("a name");
    let directions = event(&session, 0, 0, 0).directions();
    assert_eq!(
        directions[0],
        Direction {
            kind: parsed("Gm7"),
            ..had[0].clone()
        }
    );
    assert_eq!(directions[1..], had[1..]);

    // A new one goes last, and leaves the words beside their metronome mark.
    let mut field = Field::at(&session, place_of(&session, 0, 0, beat(0, 1)));
    field.send(&mut session, "C", Leave::End).expect("a name");
    let directions = event(&session, 0, 0, 0).directions();
    assert_eq!(directions[1..3], had[1..]);
    assert_eq!(directions[3].kind, parsed("C"));
    assert_eq!(directions[3].offset, beat(0, 1));
    undo_all(&mut session, 2, &before);
}

#[test]
fn chord_unchanged_import_is_no_step() {
    let mut score = solo(vec![quarters()]);
    add(
        event_mut(&mut score, 0, 0),
        beat(0, 1),
        DirectionKind::Harmony(imported()),
    );
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);
    let at = place_of(&session, 0, 0, beat(0, 1));
    let written = spot(&session, at).text;
    assert_eq!(written, "C(add 9)");

    for leave in [Leave::Stay, Leave::Next, Leave::End] {
        let typed = session
            .typed(&at, &written, &written, leave)
            .expect("as written");
        assert!(typed.commands.is_empty(), "{leave:?}");
        if leave == Leave::Stay {
            assert_eq!(typed.text.as_deref(), Some("C(add 9)"));
        }
    }

    // Space only moves on, typed over the selected name or after it.
    for text in [" ", "C(add 9) ", "C(add 9)\u{3000}"] {
        let typed = session
            .typed(&at, &written, text, Leave::Stay)
            .expect("as written");
        assert!(typed.commands.is_empty(), "{text:?}");
        assert_eq!(
            moment(&session, 0, typed.to.expect("goes on")),
            (0, beat(1, 4))
        );
    }

    // An edit elsewhere in the name does not cut it at its space, one end
    // after the other either.
    let mut was = written.clone();
    for text in ["D(add 9)", "D(add 9)/E"] {
        let typed = session.typed(&at, &was, text, Leave::Stay).expect("kept");
        assert!(typed.commands.is_empty(), "{text}");
        assert_eq!((typed.to, typed.text.as_deref()), (Some(at), Some(text)));
        was = text.to_owned();
    }
    assert_eq!(json(&session), before);
    assert!(session.undo().is_none());
}

#[test]
fn chord_emptied_is_gone() {
    let mut score = solo(vec![quarters()]);
    add(event_mut(&mut score, 0, 0), beat(0, 1), words("Intro"));
    add(event_mut(&mut score, 0, 0), beat(0, 1), parsed("C"));
    add(event_mut(&mut score, 0, 0), beat(0, 1), metronome());
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);
    let had = event(&session, 0, 0, 0).directions().to_vec();

    let mut field = Field::at(&session, place_of(&session, 0, 0, beat(0, 1)));
    let typed = field.send(&mut session, "", Leave::Stay).expect("a blank");
    assert!(typed.commands.is_empty(), "not yet left");
    field.go(&mut session, Leave::Next);
    assert_eq!(
        event(&session, 0, 0, 0).directions(),
        [had[0].clone(), had[2].clone()]
    );
    assert_eq!(chord_ink(&session), 0);

    // Over nothing, a blank is no edit.
    let typed = field.go(&mut session, Leave::Next);
    assert!(typed.commands.is_empty());
    undo_all(&mut session, 1, &before);
}

#[test]
fn chord_refused_stays() {
    let mut session = opened(solo(vec![whole()]), font_or_skip!());
    let before = json(&session);
    let at = place_of(&session, 0, 0, beat(0, 1));

    for (text, leave) in [("x", Leave::Next), ("x", Leave::End), ("x ", Leave::Stay)] {
        assert_eq!(
            session.typed(&at, "x", text, leave),
            Err(TypeRefusal::NotAChordName),
            "{text:?} {leave:?}"
        );
    }
    let typed = session
        .typed(&at, "", "x", Leave::Stay)
        .expect("not yet read");
    assert_eq!((typed.to, typed.text.as_deref()), (Some(at), Some("x")));

    // What goes before a refused piece is applied, and the rest waits at it.
    let mut field = Field::at(&session, at);
    let typed = field
        .send(&mut session, "C xx Am", Leave::Stay)
        .expect("the first is a name");
    assert_eq!(moment(&session, 0, field.at), (0, beat(1, 4)));
    assert_eq!(typed.text.as_deref(), Some("xx Am"));
    assert_eq!(typed.left_over, None);
    assert_eq!(names(&session, 0), named(&[(0, beat(0, 1), "C")]));
    assert_eq!(
        field.send(&mut session, "xx Am", Leave::End),
        Err(TypeRefusal::NotAChordName)
    );
    // Put right, the rest is cut again.
    field
        .send(&mut session, "Dm Am", Leave::Stay)
        .expect("names");
    assert_eq!(field.was, "Am");
    assert_eq!(moment(&session, 0, field.at), (0, beat(1, 2)));
    assert_eq!(
        names(&session, 0),
        named(&[(0, beat(0, 1), "C"), (0, beat(1, 4), "Dm")])
    );
    undo_all(&mut session, 2, &before);

    // So too where the refused piece is the last of a text that is left.
    let mut field = Field::at(&session, at);
    let typed = field
        .send(&mut session, "C x", Leave::End)
        .expect("the first is a name");
    assert_eq!(typed.text.as_deref(), Some("x"));
    assert_eq!(moment(&session, 0, field.at), (0, beat(1, 4)));
    undo_all(&mut session, 1, &before);
}

#[test]
fn chord_name_past_its_event_is_found() {
    // As a name kept on its beat by an insert hangs, here from voice 2.
    let mut score = solo(vec![quarters()]);
    let mut low = note(NoteValue::Quarter);
    add(&mut low, beat(1, 2), parsed("F"));
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: vec![low],
    });
    score.assign_ids();
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);

    let mut field = Field::at(&session, place_of(&session, 0, 0, beat(1, 2)));
    assert_eq!(field.was, "F");
    let third = event(&session, 0, 0, 2);
    let Event::Chord(third) = third else {
        unreachable!()
    };
    assert_eq!(spot(&session, field.at).owner, third.notes[0].id);
    field.send(&mut session, "Fm", Leave::End).expect("a name");
    assert_eq!(
        session.score().parts[0].staves[0].measures[0].voices[1].events[0].directions()[0].kind,
        parsed("Fm")
    );
    undo_all(&mut session, 1, &before);
}

#[test]
fn chord_start_takes_the_earliest_held() {
    let mut score = scored(vec![
        vec![quarters(), quarters()],
        vec![quarters(), silent()],
    ]);
    add(event_mut(&mut score, 0, 1), beat(1, 8), parsed("C"));
    let session = opened(score, font_or_skip!());
    let note_of = |part, bar, index| match event(&session, part, bar, index) {
        Event::Chord(chord) => Source::new(chord.notes[0].id),
        Event::Rest(rest) => Source::new(rest.id),
    };
    let start = |held: &[Source]| {
        let at = session.type_start(held, TypeLine::ChordNames)?;
        let TypePlace::ChordName { measure, onset } = at else {
            panic!("a place for a chord name");
        };
        let part = session.score().parts.iter().position(|part| {
            part.staves[0]
                .measures
                .iter()
                .any(|held| held.id == measure)
        })?;
        Some((part, moment(&session, part, at).0, onset))
    };

    // The earliest, on whichever staff; the top one where two start together.
    assert_eq!(
        start(&[note_of(0, 0, 3), note_of(1, 0, 1)]),
        Some((1, 0, beat(1, 4)))
    );
    assert_eq!(
        start(&[note_of(1, 0, 0), note_of(0, 0, 0)]),
        Some((0, 0, beat(0, 1)))
    );
    // A selected name is its own place, but a held note goes before it.
    let name = Source::attached(event(&session, 0, 0, 1).id(), Attached::Direction, 0);
    assert_eq!(start(&[name]), Some((0, 0, beat(3, 8))));
    assert_eq!(start(&[name, note_of(0, 1, 0)]), Some((0, 1, beat(0, 1))));
    assert_eq!(
        session.type_at(name, MarkRole::ChordSymbol),
        Some(place_of(&session, 0, 0, beat(3, 8)))
    );
    assert_eq!(session.type_at(name, MarkRole::Direction), None);
    assert_eq!(start(&[]), None);
}

#[test]
fn chord_erased_by_delete() {
    let mut score = solo(vec![whole(), silent()]);
    add(event_mut(&mut score, 0, 0), beat(0, 1), words("Intro"));
    add(event_mut(&mut score, 0, 0), beat(0, 1), parsed("C#7(b9)"));
    add(event_mut(&mut score, 0, 0), beat(1, 2), parsed("G"));
    add(event_mut(&mut score, 1, 0), beat(0, 1), parsed("N.C."));
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);
    let had = event(&session, 0, 0, 0).directions().to_vec();

    let (source, ..) = inked(&session, 0, 0, beat(0, 1));
    // The accidental and the degrees are the name's as much as its root is.
    let inks = session
        .within(0, Rect::new(-1e4, -1e4, 1e4, 1e4))
        .into_iter()
        .filter(|target| target.source == source)
        .collect::<Vec<_>>();
    assert!(inks.len() > 2);
    for ink in &inks {
        let middle = Point::new(
            (ink.rect.left + ink.rect.right) / 2.0,
            (ink.rect.top + ink.rect.bottom) / 2.0,
        );
        let clicked = session.hit(0, middle, 0.0).expect("something is clicked");
        assert_eq!(
            (clicked.source, clicked.role),
            (source, MarkRole::ChordSymbol)
        );
    }

    let erasure = session
        .erasure(&[(source, MarkRole::ChordSymbol)])
        .expect("marks alone");
    let Event::Chord(held) = event(&session, 0, 0, 0) else {
        unreachable!()
    };
    assert_eq!(erasure.owners, [held.notes[0].id]);
    // The name after it moves up the list, and is not the one picked.
    assert!(
        session
            .still_picked(&[source], &erasure.commands)
            .is_empty()
    );
    session.apply(erasure.commands).expect("the edit applies");
    assert_eq!(
        event(&session, 0, 0, 0).directions(),
        [had[0].clone(), had[2].clone()]
    );
    undo_all(&mut session, 1, &before);

    // Several go in one step, one on a rest among them.
    let rest = event(&session, 0, 1, 0).id();
    let picks = [
        source,
        Source::attached(source.id, Attached::Direction, 2),
        Source::attached(rest, Attached::Direction, 0),
    ]
    .map(|source| (source, MarkRole::ChordSymbol));
    let erasure = session.erasure(&picks).expect("marks alone");
    assert_eq!(erasure.owners.last(), Some(&rest));
    session.apply(erasure.commands).expect("the edit applies");
    assert_eq!(names(&session, 0), []);
    assert_eq!(event(&session, 0, 0, 0).directions(), [had[0].clone()]);
    undo_all(&mut session, 1, &before);
}

#[test]
fn chord_on_a_transposing_staff_is_as_typed() {
    let mut score = scored(vec![vec![quarters()], vec![quarters()]]);
    score.parts[1].transpose = Some(Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    });
    let part = score.parts[1].id;
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);

    let at = place_of(&session, 1, 0, beat(0, 1));
    let mut field = Field::at(&session, at);
    field.send(&mut session, "C7", Leave::End).expect("a name");
    assert_eq!(names(&session, 1), named(&[(0, beat(0, 1), "C7")]));
    assert_eq!(spot(&session, at).text, "C7");
    session.set_view(View::Part(part)).expect("a part");
    assert_eq!(spot(&session, at).text, "C7");
    let drawn: String = session
        .layout()
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| &system.staves)
        .flat_map(|staff| &staff.marks)
        .filter_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::ChordSymbol => {
                Some(text.content.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(drawn, "C7");
    undo_all(&mut session, 1, &before);
}

#[test]
fn chord_is_not_shown_in_another_part() {
    let score = scored(vec![
        vec![quarters(), quarters(), quarters(), quarters()],
        vec![silent(), silent(), silent(), silent()],
    ]);
    let other = score.parts[1].id;
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);

    let mut field = Field::at(&session, place_of(&session, 0, 0, beat(0, 1)));
    field.send(&mut session, "C", Leave::End).expect("a name");
    assert_eq!(chord_ink(&session), 1);
    session.set_view(View::Part(other)).expect("a part");
    assert_eq!(chord_ink(&session), 0);
    assert_eq!(session.type_spot(&field.at), None, "not this part's staff");

    // In a gathered rest only the first bar has places, and a name inside it
    // divides it.
    let later = place_of(&session, 1, 1, beat(0, 1));
    assert_eq!(session.type_spot(&later), None);
    let first = place_of(&session, 1, 0, beat(1, 4));
    let forecast = spot(&session, first);
    assert_eq!(forecast.ink, None);
    let mut field = Field::at(&session, first);
    field.send(&mut session, "F", Leave::Stay).expect("a name");
    field.send(&mut session, "F ", Leave::Stay).expect("a name");
    assert_eq!(names(&session, 1), named(&[(0, beat(1, 4), "F")]));
    assert!(session.type_spot(&later).is_some());
    undo_all_shown(&mut session, 2, &before);
}

/// [`undo_all`] where a view switch stands among the edits and is no step.
fn undo_all_shown(session: &mut Session, steps: usize, before: &str) {
    session.set_view(View::Score).expect("the score");
    undo_all(session, steps, before);
}

#[test]
fn chord_spot_is_its_ink() {
    let mut score = solo(vec![quarters()]);
    add(event_mut(&mut score, 0, 0), beat(0, 1), parsed("Bb7(b9)/D"));
    add(event_mut(&mut score, 0, 2), beat(0, 1), parsed("N.C."));
    let mut session = opened(score, font_or_skip!());
    let before = json(&session);

    for onset in [beat(0, 1), beat(1, 2)] {
        let at = place_of(&session, 0, 0, onset);
        let found = spot(&session, at);
        let (source, x, baseline) = inked(&session, 0, 0, onset);
        assert_eq!(found.ink, Some(source));
        assert!(close(found.x, x) && close(found.baseline, baseline));
        assert_eq!((found.align, found.page), (TextAlign::Start, 0));
        assert_eq!(found.size, 1.7);
    }

    // A new name stands on the row the others are on.
    let at = place_of(&session, 0, 0, beat(3, 4));
    let forecast = spot(&session, at);
    assert_eq!((forecast.ink, forecast.text.as_str()), (None, ""));
    let mut field = Field::at(&session, at);
    field.send(&mut session, "C", Leave::End).expect("a name");
    let (_, _, baseline) = inked(&session, 0, 0, beat(3, 4));
    assert!(close(forecast.baseline, baseline));
    undo_all(&mut session, 1, &before);
}

#[test]
fn chord_spot_on_a_bare_staff_is_above_the_notes() {
    let high = vec![pitched(Step::C, 6, NoteValue::Whole)];
    for (events, above) in [(whole(), false), (high, true)] {
        let score = solo(vec![events]);
        let mut session = opened(score, font_or_skip!());
        let before = json(&session);
        let at = place_of(&session, 0, 0, beat(0, 1));

        let forecast = spot(&session, at);
        let top = top_staff(&session).top;
        // On the top staff the clef counts too, so a high note is told by
        // reaching higher than that.
        assert!(forecast.baseline < top - 1.0);
        assert_eq!(forecast.baseline < top - 3.0, above);
        let mut field = Field::at(&session, at);
        field.send(&mut session, "a", Leave::End).expect("a name");
        let (_, x, baseline) = inked(&session, 0, 0, beat(0, 1));
        let top_after = top_staff(&session).top;
        // The page may make room above the staff, so both are told from it.
        assert!(
            close(forecast.baseline - top, baseline - top_after),
            "{} against {}",
            forecast.baseline - top,
            baseline - top_after
        );
        assert!(close(forecast.x, x), "{} against {x}", forecast.x);
        undo_all(&mut session, 1, &before);
    }
}

#[test]
fn chord_spot_on_a_lower_staff_clears_only_what_is_under_it() {
    let high = vec![pitched(Step::C, 6, NoteValue::Whole)];
    let score = scored(vec![vec![whole(), whole()], vec![whole(), high]]);
    let mut session = opened(score, font_or_skip!());
    let top = |session: &Session| session.layout().pages[0].systems[0].staves[1].top;

    let at = place_of(&session, 1, 0, beat(0, 1));
    let forecast = spot(&session, at).baseline - top(&session);
    let mut field = Field::at(&session, at);
    field.send(&mut session, "a", Leave::End).expect("a name");
    let (_, _, baseline) = inked(&session, 1, 0, beat(0, 1));
    let applied = baseline - top(&session);
    assert!(close(forecast, applied), "{forecast} against {applied}");
}

#[test]
fn chord_comes_back_from_musicxml() {
    let mut session = opened(solo(vec![whole(), quarters()]), font_or_skip!());
    let before = json(&session);
    let mut field = Field::at(&session, place_of(&session, 0, 0, beat(0, 1)));
    field
        .send(&mut session, "F#m7b5/A C7(9) N.C. Bbmaj7 Dfoo", Leave::End)
        .expect("names");
    let written = names(&session, 0);
    assert_eq!(written.len(), 5);
    assert_eq!(written[1].1, beat(1, 4), "inside the whole note");

    let xml = otofu_musicxml::write_score(session.score(), &Default::default());
    let back = otofu_musicxml::parse_score(&xml).expect("what was written reads");
    let back = opened(back, font_or_skip!());
    assert_eq!(names(&back, 0), written);
    let harmonies = |session: &Session| {
        session.score().parts[0].staves[0]
            .measures
            .iter()
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .flat_map(Event::directions)
            .map(|direction| direction.kind.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(harmonies(&back), harmonies(&session));
    undo_all(&mut session, 1, &before);
}

#[test]
fn chord_place_that_is_gone_ends() {
    let session = opened(solo(vec![quarters()]), font_or_skip!());
    let at = TypePlace::ChordName {
        measure: Id::default(),
        onset: beat(0, 1),
    };
    let typed = session.typed(&at, "", "C", Leave::Next).expect("ended");
    assert_eq!((typed.to, typed.commands), (None, Vec::new()));
    assert_eq!(session.type_spot(&at), None);
}

#[test]
fn chord_paste_keeps_hyphens() {
    for (text, pasted) in [
        ("C  G7\r\nAm", "C G7 Am"),
        ("Cm7-5\t\u{3000}F\n", "Cm7-5 F "),
        ("C G7 | Am", "C G7 | Am"),
    ] {
        assert_eq!(chord_name_paste(text, false), pasted, "{text:?}");
    }
}

#[test]
fn chord_paste_over_the_whole_text_skips_no_beat() {
    for (text, pasted) in [
        ("\r\n C  G7", "C G7"),
        ("\u{3000}F\n", "F "),
        (" ", ""),
        ("-5", "-5"),
    ] {
        assert_eq!(chord_name_paste(text, true), pasted, "{text:?}");
    }
}
