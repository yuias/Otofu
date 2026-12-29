//! The signs an edit makes needed: a note that relied on an earlier one in its
//! bar prints its own once that one is gone, moved, or comes after it.

use std::collections::{BTreeMap, HashMap, HashSet};

use otofu_document::Document;
use otofu_drawlist::Point;
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::{Attached, MarkRole, Source};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Articulation, Beats, Blank, Chord, Clef, Command, Duration, Event, Grace, Hairpin,
    Id, Key, Note, NotePlacement, NoteValue, NoteheadShape, OrnamentKind, Pitch, QuarterForm, Rest,
    Score, ScoreInfo, Spanner, SpannerKind, Step, TimeSignature, TupletRatio, Voice,
};
use otofu_session::{
    BarAt, BarChange, BarRange, Caret, ChordMark, EntryMode, GripEnd, KeyEntry, KeyEvent, Leave,
    LineKind, MarkChange, RepeatSign, Session, TypeLine, With,
};

const SHARP: Option<Accidental> = Some(Accidental::Sharp);

/// An edit, planned on the score as the ones before left it.
type Plan<'a, T> = &'a dyn Fn(&Session) -> T;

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

/// One staff of four-four in C, each bar given as its voices, unsigned.
fn unsigned(clef: Clef, bars: Vec<Vec<Vec<Event>>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![clef],
        measures: bars.len() as u32,
        ..Blank::default()
    });
    for (measure, voices) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        for (index, events) in voices.into_iter().enumerate() {
            if index == 0 {
                measure.voices[0].events = events;
            } else {
                let mut voice = Voice::new(index as u8 + 1);
                voice.events = events;
                measure.voices.push(voice);
            }
        }
    }
    score.assign_ids();
    score
}

/// [`unsigned`], with every sign the notes need.
fn scored(bars: Vec<Vec<Vec<Event>>>) -> Score {
    let mut score = unsigned(Clef::TREBLE, bars);
    score.parts[0].staves[0].write_accidentals(&HashSet::new());
    score
}

fn value(value: NoteValue) -> Duration {
    Duration::new(value)
}

fn pitched(step: Step, alter: i8, octave: i8, length: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(step, alter, octave),
        value(length),
    ))
}

/// F sharp on the top line, the note whose sign the tests follow.
fn fis(length: NoteValue) -> Event {
    pitched(Step::F, 1, 5, length)
}

fn q(step: Step) -> Event {
    pitched(step, 0, 4, NoteValue::Quarter)
}

fn e(step: Step) -> Event {
    pitched(step, 0, 4, NoteValue::Eighth)
}

fn rest(length: NoteValue) -> Event {
    Event::Rest(Rest::new(value(length)))
}

fn grace(alter: i8) -> Grace {
    Grace::single(Pitch::new(Step::F, alter, 5), NoteValue::Eighth)
}

fn graced(mut event: Event, graces: Vec<Grace>) -> Event {
    if let Event::Chord(chord) = &mut event {
        chord.graces = graces;
    }
    event
}

fn chord(session: &Session, bar: usize, voice: usize, event: usize) -> &Chord {
    match &session.score().parts[0].staves[0].measures[bar].voices[voice].events[event] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn head(session: &Session, bar: usize, voice: usize, event: usize) -> Id {
    chord(session, bar, voice, event).notes[0].id
}

fn sign(session: &Session, note: Id) -> Option<Accidental> {
    session
        .score()
        .note(note)
        .expect("the note is there")
        .accidental
}

/// The score as data, curves in one order: an undo puts the ones it restores
/// at the end of the list.
fn written(session: &Session) -> String {
    let mut score = session.score().clone();
    for part in &mut score.parts {
        part.spanners.sort_by_key(|spanner| spanner.id);
    }
    serde_json::to_string(&score).expect("a score is plain data")
}

/// Applies a batch as one step, and holds it to one undo restoring the score.
fn edit(session: &mut Session, commands: Vec<Command>) {
    let before = written(session);
    session.apply(commands).expect("the batch applies");
    let after = written(session);
    session.undo().expect("one step to undo");
    assert_eq!(written(session), before);
    session.redo().expect("a step to redo");
    assert_eq!(written(session), after);
}

/// F sharp, the F sharp that relies on it, G, A.
fn pair() -> Vec<Vec<Event>> {
    use NoteValue::Quarter;
    vec![vec![fis(Quarter), fis(Quarter), q(Step::G), q(Step::A)]]
}

#[test]
fn deleting_a_note_leaves_the_next_one_its_sign() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![pair()]), font);
    let (first, second) = (head(&session, 0, 0, 0), head(&session, 0, 0, 1));
    assert_eq!(sign(&session, second), None);

    let commands = session.deletion(&[first]).expect("the note goes");
    edit(&mut session, commands);
    assert_eq!(sign(&session, second), SHARP);
}

#[test]
fn deleting_a_note_of_a_chord_leaves_the_next_one_its_sign() {
    let font = font_or_skip!();
    let mut held = fis(NoteValue::Quarter);
    if let Event::Chord(chord) = &mut held {
        chord.notes.insert(0, Note::new(Pitch::new(Step::C, 0, 5)));
    }
    let bar = vec![vec![held, fis(NoteValue::Quarter), q(Step::G), q(Step::A)]];
    let mut session = opened(scored(vec![bar]), font);
    let first = chord(&session, 0, 0, 0).notes[1].id;
    let second = head(&session, 0, 0, 1);

    let commands = session.deletion(&[first]).expect("the note goes");
    edit(&mut session, commands);
    assert_eq!(sign(&session, second), SHARP);
}

#[test]
fn deleting_a_grace_or_its_group_leaves_the_next_note_its_sign() {
    for group in [false, true] {
        // A single grace, or two of which the second relies on the first.
        let graces = if group {
            vec![grace(1)]
        } else {
            vec![grace(1), grace(1)]
        };
        let led = graced(q(Step::C), graces);
        let bar = vec![vec![led, fis(NoteValue::Quarter), q(Step::G), q(Step::A)]];
        let mut session = opened(scored(vec![bar]), font_or_skip!());
        let graces = &chord(&session, 0, 0, 0).graces;
        let picked = if group {
            graces[0].id
        } else {
            graces[0].notes[0].id
        };
        let next = if group {
            head(&session, 0, 0, 1)
        } else {
            graces[1].notes[0].id
        };
        assert_eq!(sign(&session, next), None);

        let commands = session.deletion(&[picked]).expect("the grace goes");
        edit(&mut session, commands);
        assert_eq!(sign(&session, next), SHARP);
    }
}

#[test]
fn moving_a_note_leaves_the_next_one_its_sign() {
    let font = font_or_skip!();
    // One step is an arrow key, more is a drag.
    let mut session = opened(scored(vec![pair()]), font);
    for steps in [1, -3] {
        let (first, second) = (head(&session, 0, 0, 0), head(&session, 0, 0, 1));
        let commands = session.moving(&[first], steps).expect("the note moves");
        edit(&mut session, commands);
        assert_eq!(sign(&session, second), SHARP, "{steps} steps");
        session.undo().expect("back to the pair");
        assert_eq!(sign(&session, second), None);
    }
}

#[test]
fn r_on_a_note_leaves_the_next_one_its_sign() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![pair()]), font);
    let (first, second) = (head(&session, 0, 0, 0), head(&session, 0, 0, 1));
    let commands = session.rest_toggle(&[first]).expect("a rest in its place");
    edit(&mut session, commands);
    assert_eq!(sign(&session, second), SHARP);
}

#[test]
fn writing_over_a_note_leaves_the_next_one_its_sign() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![pair()]), font);
    let second = head(&session, 0, 0, 1);
    let caret = Caret {
        part: 0,
        staff: 0,
        measure: 0,
        onset: Beats::default(),
    };
    let entry = session
        .entry_at(caret, None, q(Step::C), EntryMode::Overwrite)
        .expect("the note goes in");
    edit(&mut session, entry.commands);
    assert_eq!(sign(&session, second), SHARP);
}

/// The second voice's F sharp on beat two, where the first voice's is read
/// before it.
fn crossed() -> Score {
    use NoteValue::Quarter;
    scored(vec![vec![
        vec![q(Step::C), fis(Quarter), rest(Quarter), rest(Quarter)],
        vec![rest(Quarter), fis(Quarter), rest(NoteValue::Half)],
    ]])
}

#[test]
fn a_value_that_pushes_a_note_past_the_other_voice_signs_the_other() {
    let font = font_or_skip!();
    let mut session = opened(crossed(), font);
    let (first, other) = (head(&session, 0, 0, 0), head(&session, 0, 1, 1));
    assert_eq!(sign(&session, other), None);
    let commands = session
        .revaluing(&[first], NoteValue::Half)
        .expect("the bar takes it");
    edit(&mut session, commands);
    assert_eq!(sign(&session, other), SHARP);
}

#[test]
fn a_value_that_pulls_a_note_to_the_other_voices_moment_signs_it() {
    let font = font_or_skip!();
    use NoteValue::{Half, Quarter};
    let bar = vec![
        vec![pitched(Step::C, 0, 4, Half), fis(Quarter), rest(Quarter)],
        vec![rest(Quarter), fis(Quarter), rest(Half)],
    ];
    let mut session = opened(scored(vec![bar]), font);
    let (first, moved) = (head(&session, 0, 0, 0), head(&session, 0, 0, 1));
    assert_eq!(sign(&session, moved), None);
    let commands = session
        .revaluing(&[first], Quarter)
        .expect("the bar takes it");
    edit(&mut session, commands);
    assert_eq!(sign(&session, moved), SHARP);
}

#[test]
fn a_dot_that_pushes_a_note_past_the_other_voice_signs_the_other() {
    let font = font_or_skip!();
    let mut session = opened(crossed(), font);
    let (first, other) = (head(&session, 0, 0, 0), head(&session, 0, 1, 1));
    let commands = session.dot_toggle(&[first], 1).expect("the bar takes it");
    edit(&mut session, commands);
    assert_eq!(sign(&session, other), SHARP);
}

#[test]
fn making_a_tuplet_that_pulls_a_note_past_the_other_voice_signs_it() {
    let font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let bar = vec![
        vec![e(Step::C), e(Step::D), e(Step::E), fis(Eighth), rest(Half)],
        vec![rest(Quarter), fis(Quarter), rest(Half)],
    ];
    let mut session = opened(scored(vec![bar]), font);
    let moved = head(&session, 0, 0, 3);
    let ids = [0, 1, 2].map(|event| head(&session, 0, 0, event));
    // The other voice reads first at the start, so prints the sign.
    assert_eq!(sign(&session, moved), None);
    let commands = session
        .make_tuplet(&ids, TupletRatio::new(3, 2), None)
        .expect("a triplet");
    edit(&mut session, commands);
    assert_eq!(sign(&session, moved), SHARP);
}

#[test]
fn removing_a_tuplet_that_pushes_a_note_past_the_other_voice_signs_the_other() {
    let font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let mut triplet: Vec<Event> = [Step::C, Step::D, Step::E]
        .into_iter()
        .map(|step| {
            Event::Chord(Chord::single(
                Pitch::new(step, 0, 4),
                value(Eighth).with_tuplet(TupletRatio::new(3, 2)),
            ))
        })
        .collect();
    if let Event::Chord(first) = &mut triplet[0] {
        first.tuplet_start = true;
    }
    if let Event::Chord(last) = &mut triplet[2] {
        last.tuplet_stop = true;
    }
    triplet.extend([fis(Eighth), rest(Eighth), rest(Half)]);
    let bar = vec![triplet, vec![rest(Quarter), fis(Quarter), rest(Half)]];
    let mut session = opened(scored(vec![bar]), font);
    let (first, other) = (head(&session, 0, 0, 0), head(&session, 0, 1, 1));
    assert_eq!(sign(&session, other), None);
    let commands = session.take_tuplet(&[first]).expect("plain eighths");
    edit(&mut session, commands);
    assert_eq!(sign(&session, other), SHARP);
}

/// The grace is drawn left of both notes of its moment, so is read before the
/// first voice's.
#[test]
fn a_note_made_a_grace_of_the_other_voice_is_read_first() {
    let font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let bar = vec![
        vec![fis(Quarter), q(Step::D), rest(Half)],
        vec![fis(Eighth), e(Step::G), rest(Quarter), rest(Half)],
    ];
    let mut session = opened(scored(vec![bar]), font);
    let (first, turned) = (head(&session, 0, 0, 0), head(&session, 0, 1, 0));
    assert_eq!(sign(&session, turned), None);
    let entry = session.grace_toggle(&[turned]).expect("a grace of the G");
    edit(&mut session, entry.commands);
    let grace = chord(&session, 0, 1, 0).graces[0].notes[0].id;
    assert_eq!(sign(&session, grace), SHARP);
    assert_eq!(sign(&session, first), SHARP, "a sign already printed stays");
}

#[test]
fn an_octave_line_over_one_of_two_notes_signs_the_other() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![pair()]), font);
    let (first, second) = (head(&session, 0, 0, 0), head(&session, 0, 0, 1));
    let commands = session
        .line_toggle(&[Source::new(first)], LineKind::OctaveUp)
        .expect("a line over the first");
    edit(&mut session, commands);
    assert_eq!(sign(&session, second), SHARP);
}

#[test]
fn untying_and_tying_leave_every_struck_note_readable() {
    let font = font_or_skip!();
    use NoteValue::Quarter;
    let mut score = scored(vec![
        vec![vec![q(Step::C), q(Step::D), q(Step::E), fis(Quarter)]],
        vec![vec![fis(Quarter), fis(Quarter), q(Step::G), q(Step::A)]],
    ]);
    let measures = &score.parts[0].staves[0].measures;
    let note = |bar: usize, event: usize| match &measures[bar].voices[0].events[event] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!("expected a chord"),
    };
    let (from, to) = (note(0, 3), note(1, 0));
    let mut tie = Spanner::new(SpannerKind::Tie, from, to);
    tie.id = score.unminted().next().expect("an id");
    score.parts[0].spanners.push(tie);
    score.parts[0].staves[0].write_accidentals(&HashSet::from([to]));
    let mut session = opened(score, font);
    let after = head(&session, 1, 0, 1);
    assert_eq!((sign(&session, to), sign(&session, after)), (None, SHARP));

    let commands = session.tie_toggle(&[from]).expect("the tie comes off");
    edit(&mut session, commands);
    assert_eq!(sign(&session, to), SHARP);

    let commands = session.tie_toggle(&[from]).expect("the tie goes on");
    edit(&mut session, commands);
    assert_eq!(sign(&session, to), None);
    assert_eq!(sign(&session, after), SHARP, "a sign already printed stays");
}

/// Cut is a copy and then Delete on the selected bars.
#[test]
fn cutting_a_bar_signs_the_note_a_tie_led_to() {
    let font = font_or_skip!();
    use NoteValue::Whole;
    let mut score = unsigned(
        Clef::TREBLE,
        vec![vec![vec![fis(Whole)]], vec![vec![fis(Whole)]]],
    );
    let note = |score: &Score, bar: usize| match &score.parts[0].staves[0].measures[bar].voices[0]
        .events[0]
    {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!("expected a chord"),
    };
    let (from, to) = (note(&score, 0), note(&score, 1));
    let mut tie = Spanner::new(SpannerKind::Tie, from, to);
    tie.id = score.unminted().next().expect("an id");
    score.parts[0].spanners.push(tie);
    score.parts[0].staves[0].write_accidentals(&HashSet::from([to]));
    let mut session = opened(score, font);
    assert_eq!(sign(&session, to), None);

    let bar = BarRange::one(BarAt {
        part: 0,
        staff: 0,
        measure: 0,
    });
    let held = session.bars_held(&bar).expect("the bar is drawn").ids;
    assert!(session.copy_bars(&bar).is_some());
    let commands = session.deletion(&held).expect("the bar empties");
    edit(&mut session, commands);
    assert_eq!(sign(&session, to), SHARP);
}

#[test]
fn a_key_of_the_keyboard_writing_over_a_note_signs_the_next() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![pair()]), font);
    let (first, second) = (head(&session, 0, 0, 0), head(&session, 0, 0, 1));
    let mut keys = KeyEntry::default();
    // The caret goes after what is selected: nothing puts it on beat one.
    keys.start(&session, &[], None, 0);
    let with = With {
        value: NoteValue::Quarter,
        voice: None,
        mode: EntryMode::Overwrite,
    };
    keys.key(&mut session, KeyEvent::Down(60), true, with)
        .expect("a note goes in");
    assert!(session.score().note(first).is_none());
    assert_eq!(sign(&session, second), SHARP);
}

#[test]
fn a_drum_and_a_hidden_note_take_no_sign() {
    let font = font_or_skip!();
    // Some imports write a drum staff with pitched notes.
    let mut drums = unsigned(Clef::PERCUSSION, vec![pair()]);
    drums.parts[0].staves[0].write_accidentals(&HashSet::new());
    let mut session = opened(drums, font);
    let (first, second) = (head(&session, 0, 0, 0), head(&session, 0, 0, 1));
    let commands = session.deletion(&[first]).expect("the note goes");
    edit(&mut session, commands);
    assert_eq!(sign(&session, second), None);

    let mut score = scored(vec![pair()]);
    if let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[1] {
        chord.notes[0].visible = false;
    }
    let mut session = opened(score, font_or_skip!());
    let (first, second) = (head(&session, 0, 0, 0), head(&session, 0, 0, 1));
    let commands = session.deletion(&[first]).expect("the note goes");
    edit(&mut session, commands);
    assert_eq!(sign(&session, second), None);
}

/// A source that left a sign out keeps it out: an edit adds only what it made
/// needed.
#[test]
fn a_sign_the_source_left_out_is_not_put_in_by_an_edit() {
    let font = font_or_skip!();
    use NoteValue::Quarter;
    let bar = || {
        vec![vec![
            pitched(Step::C, 1, 5, Quarter),
            fis(Quarter),
            q(Step::G),
            q(Step::A),
        ]]
    };
    let mut session = opened(unsigned(Clef::TREBLE, vec![bar(), bar()]), font);
    let here = [head(&session, 0, 0, 0), head(&session, 0, 0, 1)];
    let there = [head(&session, 1, 0, 0), head(&session, 1, 0, 1)];
    let last = head(&session, 0, 0, 3);

    for commands in [session.moving(&[last], 1), session.moving(&[here[0]], 1)] {
        let commands = commands.expect("the note moves");
        edit(&mut session, commands);
        assert_eq!(sign(&session, here[1]), None);
        for note in there {
            assert_eq!(sign(&session, note), None);
        }
    }
    let caret = Caret {
        part: 0,
        staff: 0,
        measure: 0,
        onset: Beats::new(1, 2),
    };
    let entry = session
        .entry_at(caret, None, fis(Quarter), EntryMode::Overwrite)
        .expect("the note goes in");
    edit(&mut session, entry.commands);
    assert_eq!(sign(&session, here[1]), None);
    // The entered one is new, and relies on the unsigned one.
    assert_eq!(sign(&session, entry.entered[0]), None);
}

#[test]
fn inserting_and_removing_bars_and_changing_the_metre_leave_no_sign_missing() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![pair(), pair()]), font);
    let range = |measure| {
        BarRange::one(BarAt {
            part: 0,
            staff: 0,
            measure,
        })
    };
    let edits: [Plan<Vec<Command>>; 4] = [
        &|session| session.insert_bars(&range(0), true).unwrap().commands,
        &|session| session.remove_bars(&range(1)).unwrap().commands,
        &|session| {
            let change = BarChange::Time {
                beats: 2,
                unit: 4,
                symbol: None,
            };
            session.change_bars(&range(0), change).unwrap().commands
        },
        &|session| {
            let change = BarChange::Key(1);
            session.change_bars(&range(0), change).unwrap().commands
        },
    ];
    for plan in edits {
        let commands = plan(&session);
        edit(&mut session, commands);
        assert_eq!(lacking(session.score()), []);
    }
}

#[test]
fn a_pasted_bar_and_a_clef_change_leave_no_sign_missing() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![pair(), vec![vec![q(Step::C); 4]]]), font);
    let range = |measure| {
        BarRange::one(BarAt {
            part: 0,
            staff: 0,
            measure,
        })
    };
    let clip = session.copy_bars(&range(0)).expect("a clip");
    let commands = session.paste_bars(&range(1), &clip).unwrap().commands;
    edit(&mut session, commands);
    assert_eq!(lacking(session.score()), []);

    let id = head(&session, 0, 0, 1);
    let commands = session.change_clef_at(id, Clef::BASS).expect("a clef");
    edit(&mut session, commands);
    assert_eq!(lacking(session.score()), []);
}

#[test]
fn a_shift_click_that_adds_a_note_signs_the_next() {
    let font = font_or_skip!();
    use NoteValue::Quarter;
    let bar = vec![vec![fis(Quarter), q(Step::C), fis(Quarter), q(Step::A)]];
    let mut session = opened(scored(vec![bar]), font);
    let next = head(&session, 0, 0, 2);
    // The F of the top line, on the C: a natural after the F sharp, after
    // which the later F sharp has to be said again.
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let point = Point::new(staff.measures[0].columns[1].x + 0.3, staff.top);
    let entry = session.chording(0, point, None).expect("a free line");
    let added = entry.entered[0];
    edit(&mut session, entry.commands);
    assert_eq!(sign(&session, added), Some(Accidental::Natural));
    assert_eq!(sign(&session, next), SHARP);
}

#[test]
fn dragging_the_end_of_an_octave_line_signs_the_note_left_outside() {
    let font = font_or_skip!();
    use NoteValue::Quarter;
    let bar = vec![vec![fis(Quarter), q(Step::C), fis(Quarter), q(Step::A)]];
    let mut session = opened(scored(vec![bar]), font);
    let notes = [0, 1, 2].map(|event| head(&session, 0, 0, event));
    let commands = session
        .line_toggle(&notes.map(Source::new), LineKind::OctaveUp)
        .expect("a line");
    edit(&mut session, commands);
    assert_eq!(sign(&session, notes[2]), None);

    let staff = &session.layout().pages[0].systems[0].staves[0];
    let grip = (0..800)
        .flat_map(|x| {
            (-40..0).map(move |y| Point::new(x as f32 * 0.25, staff.top + y as f32 * 0.25))
        })
        .filter_map(|point| session.line_grip(0, point, 0.3))
        .find(|grip| grip.end == GripEnd::To)
        .expect("the line has a right end");
    let onto = Point::new(staff.measures[0].columns[0].x + 0.5, grip.at.y);
    let stop = session.line_stop(&grip, 0, onto).expect("the first note");
    let moved = session.line_move(&grip, &stop).expect("a shorter line");
    edit(&mut session, moved.commands);
    assert_eq!(sign(&session, notes[2]), SHARP);
}

/// The edits that move no note in its bar and change no pitch.
#[test]
fn marks_and_lines_add_no_sign() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![pair(), pair()]), font);
    let ids = [0, 1, 2].map(|event| head(&session, 0, 0, event));
    let held = ids.map(Source::new);
    let signs = |session: &Session| -> Vec<Option<Accidental>> {
        events(session.score())
            .into_iter()
            .flat_map(|(_, notes)| notes)
            .map(|id| sign(session, id))
            .collect()
    };
    let (first, grace_note) = (chord(&session, 0, 0, 0).id, head(&session, 1, 0, 0));
    let entry = session.grace_toggle(&[grace_note]);
    edit(&mut session, entry.expect("a grace").commands);
    let grace_note = chord(&session, 1, 0, 0).graces[0].notes[0].id;
    let info = session.score().info.id;
    let before_marks = signs(&session);
    let curves = |session: &Session| -> Vec<Id> {
        let spanners = &session.score().parts[0].spanners;
        spanners.iter().map(|spanner| spanner.id).collect()
    };
    let plans: [Plan<Option<Vec<Command>>>; 22] = [
        &|session| session.slur_toggle(&ids),
        &|session| session.hairpin_toggle(&held, Hairpin::Crescendo),
        &|session| session.line_toggle(&held, LineKind::Trill),
        &|session| session.line_toggle(&held, LineKind::Pedal),
        &|session| session.stem_flip(&ids),
        &|session| session.reheading(&ids, NoteheadShape::X),
        &|session| session.breath_toggle(&ids),
        &|session| session.articulation_toggle(&ids, Articulation::Staccato),
        &|session| session.chord_mark_toggle(&ids, ChordMark::Tremolo(2)),
        &|session| session.chord_mark_toggle(&ids, ChordMark::Ornament(OrnamentKind::Trill)),
        &|session| session.fermata_toggle(&ids),
        &|session| session.cue_toggle(&ids),
        &|session| session.refingering(&ids, Some(2)),
        &|session| session.dynamic_set(&held, Some("f")),
        &|session| session.curve_flip(&curves(session)),
        &|session| session.curve_auto(&curves(session)),
        &|session| session.stem_auto(&ids),
        &|session| session.grace_slash(&[grace_note]),
        &|session| {
            let ornament = Source::attached(first, Attached::Ornament, 0);
            session.ornament_sign(&[ornament], Accidental::Sharp)
        },
        &|session| session.mark_set(&held, &MarkChange::Repeat(RepeatSign::Segno)),
        &|session| session.rewording(info, ScoreInfo::TITLE, MarkRole::Heading, "A title"),
        &|session| {
            let at = session.type_start(&held, TypeLine::Lyrics)?;
            let typed = session.typed(&at, "", "la", Leave::Next).ok()?;
            Some(typed.commands)
        },
    ];
    for (index, plan) in plans.iter().enumerate() {
        let commands = plan(&session).unwrap_or_else(|| panic!("edit {index} planned"));
        assert!(!commands.is_empty(), "edit {index}");
        edit(&mut session, commands);
        assert_eq!(signs(&session), before_marks, "edit {index}");
    }
    let pick = Source::attached(first, Attached::Articulation, 0);
    let erasure = session.erasure(&[(pick, MarkRole::Articulation)]);
    let commands = erasure.expect("a mark to take off").commands;
    assert!(!commands.is_empty());
    edit(&mut session, commands);
    assert_eq!(signs(&session), before_marks);
}

/// The notes that writing the signs anew would give one, in score order.
fn lacking(score: &Score) -> Vec<Id> {
    let mut lacking = Vec::new();
    for part in &score.parts {
        let tied = part
            .spanners
            .iter()
            .filter(|spanner| spanner.kind == SpannerKind::Tie)
            .map(|spanner| spanner.to)
            .collect();
        for staff in &part.staves {
            let mut anew = staff.clone();
            anew.write_accidentals(&tied);
            let notes = |staff: &otofu_model::Staff| -> Vec<Note> {
                staff
                    .measures
                    .iter()
                    .flat_map(|measure| &measure.voices)
                    .flat_map(|voice| &voice.events)
                    .filter_map(|event| match event {
                        Event::Chord(chord) => Some(chord),
                        Event::Rest(_) => None,
                    })
                    .flat_map(|chord| {
                        let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
                        graces.chain(&chord.notes).cloned()
                    })
                    .collect()
            };
            lacking.extend(
                notes(staff)
                    .iter()
                    .zip(notes(&anew))
                    .filter(|(note, anew)| note.accidental.is_none() && anew.accidental.is_some())
                    .map(|(note, _)| note.id),
            );
        }
    }
    lacking
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % count.max(1) as u64) as usize
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    /// A note of a small compass, so that lines are shared, altered or not.
    fn chord(&mut self, length: NoteValue) -> Chord {
        let pitch = Pitch::new(
            self.pick(&[Step::C, Step::F, Step::G]),
            self.pick(&[-1, 0, 1]),
            5,
        );
        Chord::single(pitch, value(length))
    }

    /// A bar of four-four filled with notes, rests and graces.
    fn bar(&mut self) -> Vec<Event> {
        use NoteValue::{Eighth, Half, Quarter};
        let mut events = Vec::new();
        let mut left = 8;
        while left > 0 {
            let (length, eighths) = self.pick(&[(Eighth, 1), (Quarter, 2), (Half, 4)]);
            if eighths > left {
                continue;
            }
            left -= eighths;
            events.push(match self.below(5) {
                0 => rest(length),
                _ => {
                    let mut chord = self.chord(length);
                    if self.below(6) == 0 {
                        let grace = self.chord(Eighth).notes[0].pitch().expect("pitched");
                        chord.graces.push(Grace::single(grace, Eighth));
                    }
                    Event::Chord(chord)
                }
            });
        }
        events
    }
}

/// Every chord and rest with the notes of each, graces' included.
fn events(score: &Score) -> Vec<(Id, Vec<Id>)> {
    score.parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .map(|event| match event {
            Event::Chord(chord) => {
                let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
                let notes = graces.chain(&chord.notes).map(|note| note.id);
                (chord.id, notes.collect())
            }
            Event::Rest(rest) => (rest.id, Vec::new()),
        })
        .collect()
}

fn placements(score: &Score) -> HashMap<Id, NotePlacement> {
    events(score)
        .into_iter()
        .flat_map(|(_, notes)| notes)
        .map(|id| (id, score.note(id).expect("listed").placement))
        .collect()
}

fn has_lines(score: &Score) -> bool {
    score.parts[0]
        .spanners
        .iter()
        .any(|spanner| matches!(spanner.kind, SpannerKind::OctaveLine { .. }))
}

/// One random edit of `session`, and the notes whose pitch it is meant to
/// change. `None` where the draw was refused.
fn random_edit(session: &mut Session, rng: &mut Rng) -> Option<(&'static str, HashSet<Id>)> {
    let all = events(session.score());
    let at = rng.below(all.len());
    let count = 1 + rng.below(3);
    let mut ids: Vec<Id> = all
        .iter()
        .skip(at)
        .take(count)
        .flat_map(|(event, notes)| {
            if notes.is_empty() {
                vec![*event]
            } else {
                notes.clone()
            }
        })
        .collect();
    if rng.below(2) == 0 {
        ids = vec![ids[rng.below(ids.len())]];
    }
    let bars = session.score().parts[0].staves[0].measures.len();
    let bar = BarRange::one(BarAt {
        part: 0,
        staff: 0,
        measure: rng.below(bars),
    });
    let mut targets = HashSet::new();
    let mode = rng.pick(&[EntryMode::Insert, EntryMode::Overwrite]);
    let (name, commands) = match rng.below(15) {
        0 => ("delete", session.deletion(&ids)?),
        1 => {
            targets.extend(&ids);
            let steps = rng.pick(&[-2, -1, 1, 2]);
            ("move", session.moving(&ids, steps)?)
        }
        2 => ("rest", session.rest_toggle(&ids)?),
        3 => {
            let length = rng.pick(&[NoteValue::Eighth, NoteValue::Quarter, NoteValue::Half]);
            ("value", session.revaluing(&ids, length).ok()?)
        }
        4 => ("dot", session.dot_toggle(&ids, 1).ok()?),
        5 => {
            let ratio = TupletRatio::new(3, 2);
            ("tuplet", session.make_tuplet(&ids, ratio, Some(mode)).ok()?)
        }
        6 => {
            // A random event is rarely in a tuplet.
            let member = session.score().parts[0].staves[0]
                .measures
                .iter()
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
                .find(|event| event.duration().tuplet().is_some())?
                .id();
            ("untuplet", session.take_tuplet(&[member]).ok()?)
        }
        7 => ("tie", session.tie_toggle(&ids)?),
        8 => {
            let sign = rng.pick(&[Accidental::Sharp, Accidental::Flat, Accidental::Natural]);
            let commands = session.accidental_toggle(&ids, sign)?;
            targets.extend(commands.iter().filter_map(|command| match command {
                Command::SetPlacement { note, .. } => Some(*note),
                _ => None,
            }));
            ("sign", commands)
        }
        9 => ("grace", session.grace_toggle(&ids).ok()?.commands),
        10 => {
            let measure = bar.from.measure;
            let caret = Caret {
                part: 0,
                staff: 0,
                measure,
                onset: Beats::new(rng.below(8) as i64, 8),
            };
            let length = rng.pick(&[NoteValue::Eighth, NoteValue::Quarter, NoteValue::Half]);
            let chord = Event::Chord(rng.chord(length));
            let voices = session.score().parts[0].staves[0].measures[measure]
                .voices
                .len();
            let voice = 1 + rng.below(voices) as u8;
            (
                "enter",
                session.entry_at(caret, Some(voice), chord, mode)?.commands,
            )
        }
        11 => {
            let kind = rng.pick(&[LineKind::OctaveUp, LineKind::OctaveDown]);
            let held: Vec<Source> = ids.iter().map(|&id| Source::new(id)).collect();
            ("octave", session.line_toggle(&held, kind)?)
        }
        12 => {
            let clip = session.copy_bars(&bar)?;
            let onto = BarRange::one(BarAt {
                part: 0,
                staff: 0,
                measure: rng.below(bars),
            });
            ("paste", session.paste_bars(&onto, &clip).ok()?.commands)
        }
        13 if bars > 2 => ("remove bar", session.remove_bars(&bar).ok()?.commands),
        _ if bars < 6 => ("insert bar", session.insert_bars(&bar, true).ok()?.commands),
        _ => return None,
    };
    if commands.is_empty() {
        return None;
    }
    session.apply(commands).expect("the batch applies");
    Some((name, targets))
}

#[test]
fn random_edits_leave_no_sign_missing() {
    if font().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }
    let mut done: BTreeMap<&str, usize> = BTreeMap::new();
    for seed in 1..=60_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let voices = 1 + seed as usize % 2;
        let bars = (0..3)
            .map(|_| (0..voices).map(|_| rng.bar()).collect())
            .collect();
        let mut score = scored(bars);
        score.parts[0].staves[0].measures[0].attributes.key = Some(Key::Fifths(1));
        score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::new(4, 4));
        score.parts[0].staves[0].write_accidentals(&HashSet::new());
        let mut session = opened(score, font().expect("loaded once"));

        for step in 0..40 {
            let before = written(&session);
            let pitches = placements(session.score());
            let lined = has_lines(session.score());
            let revision = session.revision();
            let Some((name, targets)) = random_edit(&mut session, &mut rng) else {
                assert_eq!(written(&session), before);
                continue;
            };
            *done.entry(name).or_default() += 1;
            let context = format!("seed {seed} step {step}: {name}");
            assert_eq!(session.revision(), revision + 1, "{context}");
            assert_eq!(lacking(session.score()), [], "{context}");
            let lined = lined || has_lines(session.score());

            for (id, now) in placements(session.score()) {
                let Some(&was) = pitches.get(&id) else {
                    continue;
                };
                // An octave line moves what is under it, or comes to be or
                // ceases to be under it, by an octave.
                let octave = lined
                    && matches!((was, now), (NotePlacement::Pitched(was), NotePlacement::Pitched(now))
                        if was.step == now.step && was.alter_quarters == now.alter_quarters);
                assert!(
                    was == now || octave || targets.contains(&id),
                    "{context}: {id:?} {was:?} {now:?}"
                );
            }

            let after = written(&session);
            session.undo().expect("one step");
            assert_eq!(written(&session), before, "{context}");
            session.redo().expect("one step");
            assert_eq!(written(&session), after, "{context}");
        }
    }
    // Each kind of edit has to have been tried often enough to mean something.
    for name in [
        "delete",
        "move",
        "rest",
        "value",
        "dot",
        "tuplet",
        "untuplet",
        "tie",
        "sign",
        "grace",
        "enter",
        "octave",
        "paste",
        "remove bar",
        "insert bar",
    ] {
        assert!(done.get(name).is_some_and(|&count| count >= 10), "{done:?}");
    }
}

#[test]
fn quarter_sign_takes_the_preferred_form() {
    for (preferred, expected) in [
        (None, Accidental::QuarterSharp),
        (Some(QuarterForm::Arrows), Accidental::NaturalUp),
    ] {
        let mut session = opened(scored(vec![pair()]), font_or_skip!());
        if let Some(preferred) = preferred {
            session.set_quarter_form(preferred);
            assert_eq!(session.revision(), 0, "a preference is no edit");
        }
        // A pitch changed with no sign named, so the session writes one.
        let note = head(&session, 0, 0, 2);
        let placement = NotePlacement::Pitched(Pitch::altered(Step::G, 1, 5));
        edit(
            &mut session,
            vec![Command::SetPlacement { note, placement }],
        );
        assert_eq!(sign(&session, note), Some(expected));
    }
}
