//! A click that puts in a grace note.

use otofu_document::Document;
use otofu_drawlist::{Point, Rect};
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::MarkRole;
use otofu_engrave::staffpos;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Beats, Blank, Chord, Clef, Command, Duration, Event, Grace, Id, Key, Note,
    NotePlacement, NoteValue, NoteheadShape, Pitch, Rest, Score, Spanner, SpannerKind, Step,
    TimeSignature, Voice,
};
use otofu_session::{Entry, GraceRefusal, Session};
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

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

/// One treble staff of four-four in `key`, one bar for each entry.
fn keyed(key: Key, bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        key,
        time: TimeSignature::new(4, 4),
        measures: bars.len() as u32,
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

fn scored(bars: Vec<Vec<Event>>) -> Score {
    keyed(Key::default(), bars)
}

fn chord_of(step: Step, value: NoteValue) -> Chord {
    Chord::single(Pitch::new(step, 0, 4), Duration::new(value))
}

fn quarter(step: Step) -> Event {
    Event::Chord(chord_of(step, NoteValue::Quarter))
}

/// Four quarters C D E F, a full bar.
fn four() -> Vec<Event> {
    [Step::C, Step::D, Step::E, Step::F].map(quarter).to_vec()
}

fn rest_of(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

fn grace(step: Step) -> Grace {
    Grace::single(Pitch::new(step, 0, 4), NoteValue::Eighth)
}

/// A quarter led to by `graces`.
fn graced(step: Step, graces: Vec<Grace>) -> Event {
    let mut chord = chord_of(step, NoteValue::Quarter);
    chord.graces = graces;
    Event::Chord(chord)
}

fn chord_in(session: &Session, bar: usize, voice: usize, index: usize) -> &Chord {
    match &session.score().parts[0].staves[0].measures[bar].voices[voice].events[index] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("event {index} of bar {bar} is a rest"),
    }
}

fn chord(session: &Session, index: usize) -> &Chord {
    chord_in(session, 0, 0, index)
}

fn pitch(note: &Note) -> Pitch {
    note.pitch().expect("a pitched note")
}

/// The graces of a chord: the step and octave of each one's lowest note, and
/// the stroke.
fn graces(chord: &Chord) -> Vec<(Step, i8, bool)> {
    chord
        .graces
        .iter()
        .map(|grace| {
            let pitch = pitch(&grace.notes[0]);
            (pitch.step, pitch.octave, grace.slash)
        })
        .collect()
}

/// The box of the head of `note`.
fn head(session: &Session, note: Id) -> Rect {
    session
        .within(0, Rect::new(-1e6, -1e6, 1e6, 1e6))
        .into_iter()
        .find(|target| target.role == MarkRole::Notehead && target.source.id == note)
        .expect("the head is drawn")
        .rect
}

fn main_head(session: &Session, index: usize) -> Rect {
    head(session, chord(session, index).notes[0].id)
}

fn grace_head(session: &Session, index: usize, grace: usize) -> Rect {
    head(session, chord(session, index).graces[grace].notes[0].id)
}

fn middle(rect: Rect) -> f32 {
    (rect.left + rect.right) * 0.5
}

/// The point at `x` and staff `position` of the top staff.
fn at(session: &Session, x: f32, position: i32) -> Point {
    let top = session.layout().pages[0].systems[0].staves[0].top;
    Point::new(x, top + staffpos::offset(position))
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is plain data")
}

fn assert_ids_unique(score: &Score) {
    let ids: Vec<Id> = score.ids().collect();
    let unique: BTreeSet<Id> = ids.iter().copied().collect();
    assert_eq!(ids.len(), unique.len(), "an id names two things");
}

/// Applies a planned batch, then holds it to one exact undo and redo.
fn applied(session: &mut Session, commands: Vec<Command>) {
    let before = json(session);
    session.apply(commands).expect("the batch applies");
    assert_ids_unique(session.score());
    let after = json(session);
    session.undo().expect("one step to undo");
    assert_eq!(json(session), before);
    session.redo().expect("a step to redo");
    assert_eq!(json(session), after);
}

/// [`Session::gracing`] at `point`, applied.
fn click_with(session: &mut Session, point: Point, voice: Option<u8>, join: bool) -> Entry {
    let entry = session
        .gracing(0, point, NoteValue::Eighth, voice, join)
        .expect("the click is taken");
    applied(session, entry.commands.clone());
    entry
}

fn click(session: &mut Session, x: f32, position: i32) -> Entry {
    let point = at(session, x, position);
    click_with(session, point, None, false)
}

fn join(session: &mut Session, x: f32, position: i32) -> Entry {
    let point = at(session, x, position);
    click_with(session, point, None, true)
}

fn refusal(session: &Session, point: Point, voice: Option<u8>, join: bool) -> GraceRefusal {
    session
        .gracing(0, point, NoteValue::Eighth, voice, join)
        .expect_err("the click is refused")
}

#[test]
fn click_goes_to_the_note_on_its_right() {
    let font = font_or_skip!();
    let mut events: Vec<Event> = [Step::C, Step::D, Step::E, Step::F]
        .map(|step| Event::Chord(chord_of(step, NoteValue::Sixteenth)))
        .to_vec();
    events.extend([rest_of(NoteValue::Quarter), rest_of(NoteValue::Half)]);
    let mut session = opened(scored(vec![events]), font);
    let (c, d) = (main_head(&session, 0), main_head(&session, 1));
    let x = c.right + 0.1;
    assert!(x - c.right < d.left - x, "nearer the one before");

    let entry = click(&mut session, x, 4);

    assert_eq!(entry.onset, Beats::new(1, 16));
    assert_eq!(graces(chord(&session, 1)), [(Step::B, 4, true)]);
    assert_eq!(entry.entered, [chord(&session, 1).graces[0].notes[0].id]);
    assert_eq!(chord(&session, 1).graces[0].value, NoteValue::Eighth);
    assert!(chord(&session, 0).graces.is_empty());
}

#[test]
fn click_on_the_head_counts_for_it() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![four()]), font);
    let d = main_head(&session, 1);

    click(&mut session, d.right - 0.05, 4);
    assert_eq!(graces(chord(&session, 1)), [(Step::B, 4, true)]);

    // On the head of a note that has graces, the new one is the last of them.
    let d = main_head(&session, 1);
    click(&mut session, middle(d), 5);
    assert_eq!(
        graces(chord(&session, 1)),
        [(Step::B, 4, false), (Step::C, 5, false)]
    );
    assert!(chord(&session, 2).graces.is_empty());
}

#[test]
fn click_goes_between_the_graces_there() {
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![vec![
            quarter(Step::C),
            graced(Step::D, vec![grace(Step::C), grace(Step::E)]),
        ]]),
        font,
    );

    let x = (grace_head(&session, 1, 0).right + grace_head(&session, 1, 1).left) * 0.5;
    click(&mut session, x, 4);
    assert_eq!(
        graces(chord(&session, 1)),
        [
            (Step::C, 4, false),
            (Step::B, 4, false),
            (Step::E, 4, false)
        ]
    );

    // Left of the first, and on the head of the one in the middle.
    let x = grace_head(&session, 1, 0).left - 0.2;
    click(&mut session, x, 5);
    let x = middle(grace_head(&session, 1, 2));
    click(&mut session, x, 6);
    assert_eq!(
        graces(chord(&session, 1)),
        [
            (Step::C, 5, false),
            (Step::C, 4, false),
            (Step::D, 5, false),
            (Step::B, 4, false),
            (Step::E, 4, false),
        ]
    );
}

#[test]
fn click_after_click_makes_a_run() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![four()]), font);

    let x = main_head(&session, 1).left - 0.3;
    click(&mut session, x, 3);
    assert_eq!(graces(chord(&session, 1)), [(Step::A, 4, true)]);

    for (count, position) in [(1, 6), (2, 4)] {
        let last = grace_head(&session, 1, count - 1);
        let x = (last.right + main_head(&session, 1).left) * 0.5;
        click(&mut session, x, position);
    }

    assert_eq!(
        graces(chord(&session, 1)),
        [
            (Step::A, 4, false),
            (Step::D, 5, false),
            (Step::B, 4, false)
        ]
    );
}

#[test]
fn click_past_the_last_note_is_refused() {
    let font = font_or_skip!();
    let session = opened(
        scored(vec![
            vec![quarter(Step::C), rest_of(NoteValue::Quarter)],
            vec![Event::Rest(Rest::new(Duration::Measure))],
            vec![quarter(Step::D)],
        ]),
        font,
    );
    let c = main_head(&session, 0);

    let past = at(&session, c.right + 0.2, 4);
    assert_eq!(refusal(&session, past, None, false), GraceRefusal::NoNote);
    let bar = &session.layout().pages[0].systems[0].staves[0].measures[1];
    let empty = at(&session, (bar.left + bar.right) * 0.5, 4);
    assert_eq!(refusal(&session, empty, None, false), GraceRefusal::NoNote);
    // No grace to join either.
    let near = at(&session, c.left, 4);
    assert_eq!(refusal(&session, near, None, true), GraceRefusal::NoNote);
    let off = Point::new(0.0, 0.0);
    assert_eq!(refusal(&session, off, None, false), GraceRefusal::NoPlace);
}

#[test]
fn click_reaches_the_ledger_lines_and_not_past_them() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![four()]), font);
    let x = main_head(&session, 0).left;

    // Five ledger lines above, and one step short of a sixth.
    let beyond = at(&session, x, 20);
    assert_eq!(
        refusal(&session, beyond, None, false),
        GraceRefusal::NoPlace
    );
    click(&mut session, x, 18);
    assert_eq!(graces(chord(&session, 0)), [(Step::B, 6, true)]);
}

#[test]
fn click_on_a_heading_puts_in_nothing() {
    let font = font_or_skip!();
    let mut score = scored(vec![Vec::new(); 4]);
    score.info.title = Some("A title".to_owned());
    score.info.composer = Some("A composer".to_owned());
    score.info.arranger = Some("An arranger of some length".to_owned());
    let session = opened(score, font);
    // The lowest line of the heading stands within reach of the staff.
    let info = session.score().info.id;
    let credit = session
        .within(0, Rect::new(-1e6, -1e6, 1e6, 1e6))
        .into_iter()
        .filter(|target| target.source.id == info && target.role == MarkRole::Heading)
        .max_by(|a, b| a.rect.bottom.total_cmp(&b.rect.bottom))
        .expect("the arranger is credited")
        .rect;
    let letters = Point::new(middle(credit), credit.bottom - 0.8);
    assert!(
        otofu_engrave::place::spot(&session.layout().pages[0], letters).is_some(),
        "within reach of the staff"
    );

    assert_eq!(
        refusal(&session, letters, None, false),
        GraceRefusal::NoPlace
    );
}

#[test]
fn click_leaves_a_chord_drawn_on_another_staff_alone() {
    let mut shifted = chord_of(Step::E, NoteValue::Quarter);
    shifted.staff_shift = 1;
    shifted.graces = vec![grace(Step::D)];
    let mut score = scored(vec![vec![Event::Chord(shifted), quarter(Step::D)]]);
    let mut below = score.parts[0].staves[0].clone();
    below.id = Id::default();
    for measure in &mut below.measures {
        measure.id = Id::default();
        measure.voices[0].events = vec![Event::Rest(Rest::new(Duration::Measure))];
    }
    score.parts[0].staves.push(below);
    score.assign_ids();
    let session = opened(score, font_or_skip!());

    let x = session.layout().pages[0].systems[0].staves[0].measures[0].columns[0].x;
    let point = at(&session, x, 6);
    for join in [false, true] {
        assert_eq!(refusal(&session, point, None, join), GraceRefusal::NoPlace);
    }
}

#[test]
fn click_takes_the_voice_asked_for() {
    let font = font_or_skip!();
    let mut score = scored(vec![four()]);
    let mut second = Voice::new(2);
    second.events = vec![
        rest_of(NoteValue::Quarter),
        Event::Chord(chord_of(Step::C, NoteValue::Quarter)),
    ];
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let mut session = opened(score, font);

    let x = main_head(&session, 0).left - 0.2;
    let point = at(&session, x, 4);
    assert_eq!(
        refusal(&session, point, Some(3), false),
        GraceRefusal::NoNote
    );

    let entry = click_with(&mut session, point, Some(2), false);
    assert_eq!(entry.onset, Beats::new(1, 4));
    assert_eq!(chord_in(&session, 0, 1, 1).graces.len(), 1);
    assert!(chord(&session, 0).graces.is_empty());

    // Nothing of voice two reaches the third beat.
    let x = main_head(&session, 2).left;
    let third = at(&session, x, 4);
    assert_eq!(
        refusal(&session, third, Some(2), false),
        GraceRefusal::NoNote
    );
    click_with(&mut session, third, None, false);
    assert_eq!(chord(&session, 2).graces.len(), 1);
}

#[test]
fn click_stands_where_it_was_made_under_an_octave_line() {
    // Between the second note and the third, with a line starting at the third
    // and then with one ending at the second.
    for (from, to, octave) in [(2, 3, 5), (0, 1, 4)] {
        let mut score = scored(vec![four()]);
        let held = &score.parts[0].staves[0].measures[0].voices[0].events;
        let line = Spanner::new(
            SpannerKind::OctaveLine { octaves: 1 },
            held[from].id(),
            held[to].id(),
        );
        score.parts[0].spanners.push(line);
        score.assign_ids();
        let mut session = opened(score, font_or_skip!());

        let x = (main_head(&session, 1).right + main_head(&session, 2).left) * 0.5;
        let point = at(&session, x, 4);
        click_with(&mut session, point, None, false);

        assert_eq!(graces(chord(&session, 2)), [(Step::B, octave, true)]);
        let drawn = grace_head(&session, 2, 0);
        let height = (drawn.top + drawn.bottom) * 0.5;
        assert!((height - point.y).abs() < 0.2, "{} then {height}", point.y);
    }
}

#[test]
fn click_prints_the_signs_it_makes_needed() {
    let font = font_or_skip!();
    let mut sharp = Chord::single(Pitch::new(Step::F, 1, 4), Duration::new(NoteValue::Quarter));
    sharp.notes[0].accidental = Some(Accidental::Sharp);
    let carried = Chord::single(Pitch::new(Step::F, 1, 4), Duration::new(NoteValue::Quarter));
    let mut session = opened(
        scored(vec![vec![
            Event::Chord(sharp),
            quarter(Step::D),
            Event::Chord(carried),
        ]]),
        font,
    );

    // The F of the key, after an F sharp: it takes a natural, and the sharp
    // later in the bar, carried until now, has to be printed again.
    let x = main_head(&session, 1).left - 0.2;
    click(&mut session, x, 1);

    let made = &chord(&session, 1).graces[0].notes[0];
    assert_eq!(pitch(made), Pitch::new(Step::F, 0, 4));
    assert_eq!(made.accidental, Some(Accidental::Natural));
    assert_eq!(
        chord(&session, 2).notes[0].accidental,
        Some(Accidental::Sharp)
    );

    // Under a signature that already says it there is none.
    let score = keyed(Key::Fifths(1), vec![vec![quarter(Step::G)]]);
    let mut session = opened(score, font_or_skip!());
    let x = main_head(&session, 0).left - 0.2;
    click(&mut session, x, 1);
    let made = &chord(&session, 0).graces[0].notes[0];
    assert_eq!(pitch(made), Pitch::new(Step::F, 1, 4));
    assert_eq!(made.accidental, None);
}

#[test]
fn click_on_a_drum_staff() {
    let font = font_or_skip!();
    let score = otofu_musicxml::parse_score(include_str!(
        "../../otofu-musicxml/tests/fixtures/percussion.musicxml"
    ))
    .expect("the fixture should be readable");
    let mut session = opened(score, font);
    let unpitched = |step, octave| NotePlacement::Unpitched {
        display: Some((step, octave)),
        sound: None,
    };

    let x = main_head(&session, 1).left - 0.2;
    click(&mut session, x, 5);
    let made = &chord(&session, 1).graces[0].notes[0];
    assert_eq!(made.placement, unpitched(Step::C, 5));

    // The grace of the crossed head before the first note stays crossed with a
    // note under its first one, whose head draws them all.
    let x = main_head(&session, 0).left - 0.2;
    click(&mut session, x, 5);
    let mut crossed = chord(&session, 0).graces.clone();
    crossed[0].notes[0].head = NoteheadShape::X;
    let led_to = chord(&session, 0).id;
    session
        .apply(vec![Command::SetGraces {
            chord: led_to,
            graces: crossed,
        }])
        .expect("the edit applies");
    let x = middle(grace_head(&session, 0, 0));
    join(&mut session, x, 3);

    let notes = &chord(&session, 0).graces[0].notes;
    assert_eq!(notes[0].placement, unpitched(Step::A, 4));
    assert_eq!(notes[0].head, NoteheadShape::X);
}

#[test]
fn click_joins_the_nearest_grace_as_a_chord() {
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![vec![
            graced(Step::C, vec![grace(Step::A)]),
            graced(Step::D, vec![grace(Step::C), grace(Step::E)]),
        ]]),
        font,
    );
    let steps = |session: &Session, index: usize, grace: usize| -> Vec<(Step, i8)> {
        chord(session, index).graces[grace]
            .notes
            .iter()
            .map(|note| (pitch(note).step, pitch(note).octave))
            .collect()
    };

    let x = grace_head(&session, 1, 1).right + 0.1;
    let entry = join(&mut session, x, 6);

    assert_eq!(steps(&session, 1, 1), [(Step::E, 4), (Step::D, 5)]);
    assert_eq!(entry.entered, [chord(&session, 1).graces[1].notes[1].id]);
    assert_eq!(entry.onset, Beats::new(1, 4));
    assert_eq!(steps(&session, 1, 0), [(Step::C, 4)]);
    assert_eq!(chord(&session, 1).graces.len(), 2);

    // Below, in the grace of the other note, which stays slashed.
    let x = middle(grace_head(&session, 0, 0));
    join(&mut session, x, 1);
    assert_eq!(steps(&session, 0, 0), [(Step::F, 4), (Step::A, 4)]);

    // A line the grace already has.
    let x = middle(grace_head(&session, 1, 1));
    let used = at(&session, x, 6);
    assert_eq!(refusal(&session, used, None, true), GraceRefusal::NoPlace);
}

#[test]
fn click_makes_one_undo_step() {
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![vec![graced(Step::D, vec![grace(Step::C)])]]),
        font,
    );
    let x = main_head(&session, 0).left - 0.1;
    let point = at(&session, x, 4);
    let before = json(&session);

    let entry = session
        .gracing(0, point, NoteValue::Sixteenth, None, false)
        .expect("the click is taken");
    assert_eq!(json(&session), before, "planning leaves the score");
    assert!(!session.can_undo());

    applied(&mut session, entry.commands);

    let made = &chord(&session, 0).graces[1];
    assert_eq!(made.value, NoteValue::Sixteenth);
    assert_eq!(entry.entered, [made.notes[0].id]);
    session.undo().expect("one step");
    assert_eq!(json(&session), before);
    assert!(!session.can_undo());
}
