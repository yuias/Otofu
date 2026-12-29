//! Edits of a score with quarter tones: each note keeps its sound, and the
//! signs on the page go on saying it. Every edit here is also taken back and
//! made again.

use std::collections::BTreeMap;

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::Source;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Blank, Chord, Clef, Duration, Event, Id, Instrument, NameLanguage, NoteValue,
    Pitch, QuarterForm, Score, Spanner, SpannerKind, Step, Transpose,
};
use otofu_session::{BarAt, BarChange, BarRange, LineKind, PartEdit, Session};

use Accidental::{
    FlatUp, Natural, NaturalUp, QuarterFlat, QuarterSharp, SharpDown, ThreeQuarterFlat,
    ThreeQuarterSharp,
};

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

/// A note on the treble staff: its step, its alteration in quarter tones, its
/// octave.
fn note(step: Step, quarters: i8, value: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::altered(step, quarters, 4),
        Duration::new(value),
    ))
}

fn q(step: Step, quarters: i8) -> Event {
    note(step, quarters, NoteValue::Quarter)
}

fn w(step: Step, quarters: i8) -> Event {
    note(step, quarters, NoteValue::Whole)
}

/// Four quarters, C to F, none altered.
fn plain() -> Vec<Event> {
    [Step::C, Step::D, Step::E, Step::F]
        .map(|step| q(step, 0))
        .to_vec()
}

/// One staff of four-four in C, a voice to each bar, with no signs.
fn unsigned(bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        measures: bars.len() as u32,
        ..Blank::default()
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

/// [`unsigned`], with every sign the notes need, in Stein-Zimmermann forms.
fn scored(bars: Vec<Vec<Event>>) -> Score {
    let mut score = unsigned(bars);
    score.read_signs(QuarterForm::Stein, |note, sign| note.accidental = sign);
    score
}

/// The id of the first note at `event` of a bar.
fn id(score: &Score, part: usize, bar: usize, event: usize) -> Id {
    match &score.parts[part].staves[0].measures[bar].voices[0].events[event] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn set(score: &mut Score, at: (usize, usize), sign: Option<Accidental>) {
    match &mut score.parts[0].staves[0].measures[at.0].voices[0].events[at.1] {
        Event::Chord(chord) => chord.notes[0].accidental = sign,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn bracket(score: &mut Score, at: (usize, usize)) {
    match &mut score.parts[0].staves[0].measures[at.0].voices[0].events[at.1] {
        Event::Chord(chord) => chord.notes[0].accidental_parentheses = true,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn tie(score: &mut Score, from: (usize, usize), to: (usize, usize)) {
    let tie = Spanner::new(
        SpannerKind::Tie,
        id(score, 0, from.0, from.1),
        id(score, 0, to.0, to.1),
    );
    score.parts[0].spanners.push(tie);
    score.assign_ids();
}

fn sign(session: &Session, part: usize, bar: usize, event: usize) -> Option<Accidental> {
    let note = id(session.score(), part, bar, event);
    session
        .score()
        .note(note)
        .expect("the note is there")
        .accidental
}

fn signs(session: &Session, part: usize, bar: usize) -> Vec<Option<Accidental>> {
    let count = session.score().parts[part].staves[0].measures[bar].voices[0]
        .events
        .len();
    (0..count)
        .map(|event| sign(session, part, bar, event))
        .collect()
}

/// What every pitched note sounds, in quarter tones.
fn sounding(session: &Session) -> BTreeMap<Id, i32> {
    let mut heard = BTreeMap::new();
    for part in &session.score().parts {
        let transposes = part.transposes();
        for staff in &part.staves {
            for (measure, &by) in staff.measures.iter().zip(&transposes) {
                let events = measure.voices.iter().flat_map(|voice| &voice.events);
                for event in events {
                    let Event::Chord(chord) = event else { continue };
                    let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
                    for note in graces.chain(&chord.notes) {
                        if let Some(pitch) = note.pitch() {
                            heard.insert(note.id, Transpose::sounding_quarters(by, pitch));
                        }
                    }
                }
            }
        }
    }
    heard
}

/// The same, in the order of the bar.
fn bar_sounds(session: &Session, part: usize, bar: usize) -> Vec<i32> {
    let heard = sounding(session);
    session.score().parts[part].staves[0].measures[bar].voices[0]
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(heard[&chord.notes[0].id]),
            Event::Rest(_) => None,
        })
        .collect()
}

/// The document as data, curves in one order: an undo puts the ones it
/// restores at the end of the list.
fn written(session: &Session) -> String {
    let mut document = session.document();
    for part in &mut document.score.parts {
        part.spanners.sort_by_key(|spanner| spanner.id);
    }
    serde_json::to_string(&document).expect("a document is plain data")
}

/// Makes one edit, holds it to keeping what each note there before sounds, but
/// those of `moved`, which are given with what they rise by, and to one Undo
/// and Redo.
fn edit(session: &mut Session, moved: &[(Id, i32)], change: impl FnOnce(&mut Session)) {
    let before = written(session);
    let mut heard = sounding(session);
    change(session);
    let after = written(session);
    for &(note, by) in moved {
        *heard.get_mut(&note).expect("a note of the score") += by;
    }
    let now = sounding(session);
    for (note, quarters) in &heard {
        if let Some(sounds) = now.get(note) {
            assert_eq!(sounds, quarters, "note {note:?}");
        }
    }
    session.undo().expect("one step to undo");
    assert_eq!(written(session), before);
    session.redo().expect("a step to redo");
    assert_eq!(written(session), after);
}

fn toggle(session: &mut Session, moved: &[(Id, i32)], note: Id, sign: Accidental) {
    edit(session, moved, |session| {
        let commands = session
            .accidental_toggle(&[note], sign)
            .expect("something to change");
        session.apply(commands).expect("the batch applies");
    });
}

fn bar(part: usize, measure: usize) -> BarRange {
    BarRange::one(BarAt {
        part,
        staff: 0,
        measure,
    })
}

fn parts(session: &mut Session, change: PartEdit) {
    edit(session, &[], |session| {
        session
            .edit_parts(&change, NameLanguage::English)
            .expect("the parts change")
            .expect("something changed");
    });
}

fn to_instrument(session: &mut Session, instrument: Instrument) {
    let part = session.score().parts[0].id;
    parts(session, PartEdit::Change { part, instrument });
}

#[test]
fn toggle_sets_pitch_and_sign_and_takes_them_off() {
    let mut session = opened(scored(vec![plain()]), font_or_skip!());
    let note = id(session.score(), 0, 0, 0);
    let was = sounding(&session);
    for (asked, by) in [(QuarterSharp, 1), (NaturalUp, 1), (ThreeQuarterFlat, -3)] {
        toggle(&mut session, &[(note, by)], note, asked);
        assert_eq!(signs(&session, 0, 0), [Some(asked), None, None, None]);
        toggle(&mut session, &[(note, -by)], note, asked);
        assert_eq!(signs(&session, 0, 0), [None, None, None, None]);
        assert_eq!(sounding(&session), was);
    }
}

#[test]
fn toggle_moves_a_tied_chain() {
    let mut score = scored(vec![vec![w(Step::C, 0)], vec![w(Step::C, 0)]]);
    tie(&mut score, (0, 0), (1, 0));
    let mut session = opened(score, font_or_skip!());
    let (first, second) = (id(session.score(), 0, 0, 0), id(session.score(), 0, 1, 0));

    let down = [(first, -3), (second, -3)];
    toggle(&mut session, &down, second, ThreeQuarterFlat);
    assert_eq!(sign(&session, 0, 0, 0), Some(ThreeQuarterFlat));
    assert_eq!(sign(&session, 0, 1, 0), None);

    let up = [(first, 3), (second, 3)];
    toggle(&mut session, &up, second, ThreeQuarterFlat);
    assert_eq!(sign(&session, 0, 0, 0), None);
    assert_eq!(sign(&session, 0, 1, 0), None);
}

/// Three whole notes tied over two barlines, the first printing `source`.
fn tied_over(quarters: i8, source: Accidental) -> Score {
    let held = || vec![w(Step::C, quarters)];
    // The last bar prints the other form, so that the score prints both and
    // the preference, which is left at Stein-Zimmermann, would not give an
    // arrow.
    let other = vec![w(Step::G, 1)];
    let mut score = scored(vec![held(), held(), held(), other]);
    set(&mut score, (0, 0), Some(source));
    set(&mut score, (1, 0), None);
    set(&mut score, (2, 0), None);
    tie(&mut score, (0, 0), (1, 0));
    tie(&mut score, (1, 0), (2, 0));
    score
}

fn insert_after(session: &mut Session, measure: usize) {
    edit(session, &[], |session| {
        let commands = session
            .insert_bars(&bar(0, measure), true)
            .expect("bars go in")
            .commands;
        session.apply(commands).expect("the batch applies");
    });
}

#[test]
fn a_cut_tie_prints_the_sign_it_carried() {
    // A sharp with a down arrow is no form's own sign for a quarter sharp, so
    // only the note the tie came from can give it.
    let mut session = opened(tied_over(1, SharpDown), font_or_skip!());
    // The second tie, whose own start prints nothing.
    insert_after(&mut session, 1);
    assert_eq!(sign(&session, 0, 1, 0), None);
    assert_eq!(sign(&session, 0, 3, 0), Some(SharpDown));
}

#[test]
fn a_cut_tie_without_a_sign_to_carry_takes_the_scores_form() {
    // The tie starts from a note that reads as the one before it in its bar.
    let half = || note(Step::C, 1, NoteValue::Half);
    let mut score = scored(vec![vec![half(), half()], vec![w(Step::C, 1)]]);
    set(&mut score, (0, 0), Some(NaturalUp));
    set(&mut score, (1, 0), None);
    tie(&mut score, (0, 1), (1, 0));
    let mut session = opened(score, font_or_skip!());
    insert_after(&mut session, 0);
    assert_eq!(sign(&session, 0, 2, 0), Some(NaturalUp));
}

#[test]
fn a_copied_cut_tie_prints_its_sign_where_it_is_pasted() {
    let mut session = opened(tied_over(1, SharpDown), font_or_skip!());
    let clip = session.copy_bars(&bar(0, 1)).expect("a clip");
    edit(&mut session, &[], |session| {
        let commands = session.paste_bars(&bar(0, 3), &clip).unwrap().commands;
        session.apply(commands).expect("the batch applies");
    });
    assert_eq!(sign(&session, 0, 3, 0), Some(SharpDown));
}

#[test]
fn a_new_key_writes_them_again() {
    let events = vec![q(Step::F, 2), q(Step::F, 1), q(Step::F, 0), q(Step::B, -1)];
    let mut session = opened(scored(vec![events]), font_or_skip!());
    // The sharp goes and comes with the key; the quarter tones and the natural
    // that follows one are signed under either.
    for (fifths, first) in [(1, None), (-1, Some(Accidental::Sharp))] {
        edit(&mut session, &[], |session| {
            let commands = session
                .change_bars(&bar(0, 0), BarChange::Key(fifths))
                .expect("the key changes")
                .commands;
            session.apply(commands).expect("the batch applies");
        });
        assert_eq!(
            signs(&session, 0, 0),
            [first, Some(QuarterSharp), Some(Natural), Some(QuarterFlat)],
            "{fifths} fifths"
        );
    }
}

/// What the first part's quarter tones come to on a B-flat clarinet: an E a
/// quarter sharp is written an F sharp a quarter sharp.
fn melody() -> Vec<Event> {
    vec![q(Step::E, 1), q(Step::C, 1), q(Step::D, -3), q(Step::G, 0)]
}

#[test]
fn a_paste_over_a_transposing_part_keeps_the_sound() {
    let mut score = scored(vec![melody()]);
    set(&mut score, (0, 1), Some(NaturalUp));
    let mut session = opened(score, font_or_skip!());
    let add = PartEdit::Add {
        instrument: Instrument::ClarinetBFlat,
        below: Some(session.score().parts[0].id),
    };
    session.edit_parts(&add, NameLanguage::English).unwrap();
    let clip = session.copy_bars(&bar(0, 0)).expect("a clip");
    edit(&mut session, &[], |session| {
        let commands = session.paste_bars(&bar(1, 0), &clip).unwrap().commands;
        session.apply(commands).expect("the batch applies");
    });
    assert_eq!(bar_sounds(&session, 1, 0), bar_sounds(&session, 0, 0));
    // Written a tone higher: the arrow stays one, and an amount that changes
    // takes the score's form, which prints both and so is the preferred one.
    assert_eq!(
        signs(&session, 1, 0),
        [
            Some(ThreeQuarterSharp),
            Some(NaturalUp),
            Some(ThreeQuarterFlat),
            None
        ]
    );
}

#[test]
fn a_change_of_instrument_keeps_the_sound() {
    let mut score = scored(vec![melody(), melody()]);
    set(&mut score, (0, 1), Some(NaturalUp));
    let mut session = opened(score, font_or_skip!());
    let was = sounding(&session);

    to_instrument(&mut session, Instrument::ClarinetBFlat);
    assert_eq!(sounding(&session), was);
    assert_eq!(
        signs(&session, 0, 0),
        [
            Some(ThreeQuarterSharp),
            Some(NaturalUp),
            Some(ThreeQuarterFlat),
            None
        ]
    );
    // The same bar again, without the arrow of the one before.
    assert_eq!(
        signs(&session, 0, 1),
        [
            Some(ThreeQuarterSharp),
            Some(QuarterSharp),
            Some(ThreeQuarterFlat),
            None
        ]
    );

    // Some bars of another transposition within the part, and back.
    let part = session.score().parts[0].id;
    parts(
        &mut session,
        PartEdit::PlayBars {
            bars: bar(0, 1),
            instrument: Instrument::AltoSax,
        },
    );
    assert_eq!(sounding(&session), was);
    let measure = session.score().parts[0].staves[0].measures[1].id;
    parts(&mut session, PartEdit::DropSwitch { part, measure });
    assert_eq!(sounding(&session), was);
    assert!(signs(&session, 0, 1)[..3].iter().all(Option::is_some));
}

#[test]
fn a_change_of_instrument_takes_the_preferred_form() {
    // As a file without signs opens: the score prints neither form.
    let mut session = opened(unsigned(vec![melody()]), font_or_skip!());
    session.set_quarter_form(QuarterForm::Arrows);
    to_instrument(&mut session, Instrument::ClarinetBFlat);
    assert_eq!(
        signs(&session, 0, 0),
        [
            Some(Accidental::SharpUp),
            Some(NaturalUp),
            Some(Accidental::FlatDown),
            None
        ]
    );
}

#[test]
fn a_courtesy_sign_stays_through_a_change_of_instrument() {
    let events = vec![q(Step::E, 1), q(Step::E, 1), q(Step::C, 1), q(Step::C, 1)];
    let mut score = scored(vec![events]);
    set(&mut score, (0, 1), Some(QuarterSharp));
    set(&mut score, (0, 2), Some(NaturalUp));
    set(&mut score, (0, 3), Some(NaturalUp));
    bracket(&mut score, (0, 1));
    bracket(&mut score, (0, 3));
    let mut session = opened(score, font_or_skip!());
    to_instrument(&mut session, Instrument::ClarinetBFlat);
    assert_eq!(
        signs(&session, 0, 0),
        [
            Some(ThreeQuarterSharp),
            Some(ThreeQuarterSharp),
            Some(NaturalUp),
            Some(NaturalUp)
        ]
    );
    let bracketed: Vec<bool> = (0..4)
        .map(|event| {
            let note = id(session.score(), 0, 0, event);
            session.score().note(note).unwrap().accidental_parentheses
        })
        .collect();
    assert_eq!(bracketed, [false, true, false, true]);
}

/// The piccolo sounds an octave up, so the written pitch keeps its alteration
/// and the reminder has no reason to take another sign.
#[test]
fn a_courtesy_sign_stays_where_it_still_names_the_pitch() {
    for (step, quarters, given) in [(Step::D, 1, SharpDown), (Step::E, -1, FlatUp)] {
        let mut score = scored(vec![vec![q(step, quarters), q(step, quarters)]]);
        score.parts[0].instrument = Some(Instrument::Flute);
        set(&mut score, (0, 0), Some(given));
        set(&mut score, (0, 1), Some(given));
        let mut session = opened(score, font_or_skip!());
        let octave_up: Vec<(Id, i32)> = sounding(&session).keys().map(|&id| (id, 24)).collect();
        let part = session.score().parts[0].id;
        let change = PartEdit::Change {
            part,
            instrument: Instrument::Piccolo,
        };
        edit(&mut session, &octave_up, |session| {
            session
                .edit_parts(&change, NameLanguage::English)
                .expect("the parts change")
                .expect("something changed");
        });
        assert_eq!(signs(&session, 0, 0), [Some(given), Some(given)]);
    }
}

#[test]
fn an_octave_line_keeps_the_sign() {
    let mut score = scored(vec![melody()]);
    set(&mut score, (0, 1), Some(NaturalUp));
    let mut session = opened(score, font_or_skip!());
    let held = [id(session.score(), 0, 0, 0), id(session.score(), 0, 0, 3)];
    let was = signs(&session, 0, 0);
    let notes: Vec<Id> = sounding(&session).into_keys().collect();
    // On, and off again: the notes stay where they are and sound an octave,
    // 24 quarter tones, apart.
    for by in [24, -24] {
        let moved: Vec<(Id, i32)> = notes.iter().map(|&note| (note, by)).collect();
        edit(&mut session, &moved, |session| {
            let commands = session
                .line_toggle(&held.map(Source::new), LineKind::OctaveUp)
                .expect("a line");
            session.apply(commands).expect("the batch applies");
        });
        assert_eq!(signs(&session, 0, 0), was);
    }
}

#[test]
fn a_second_arrow_leaves_unsigned_notes_alone() {
    // Quarter tones without signs, as an older file has them.
    let score = unsigned(vec![plain(), vec![w(Step::G, 1)], vec![w(Step::A, -1)]]);
    let mut session = opened(score, font_or_skip!());
    let (first, second) = (id(session.score(), 0, 0, 0), id(session.score(), 0, 0, 1));
    // The first arrow changes the score's form, the second finds it changed.
    for note in [first, second] {
        toggle(&mut session, &[(note, 1)], note, NaturalUp);
        assert_eq!(sign(&session, 0, 1, 0), None);
        assert_eq!(sign(&session, 0, 2, 0), None);
    }
    assert_eq!(sign(&session, 0, 0, 0), Some(NaturalUp));
    assert_eq!(sign(&session, 0, 0, 1), Some(NaturalUp));
}

#[test]
fn deleting_the_only_arrow_keeps_the_form() {
    let events = vec![q(Step::C, 1), q(Step::C, 1), q(Step::D, 0), q(Step::E, 0)];
    let mut score = scored(vec![events]);
    set(&mut score, (0, 0), Some(NaturalUp));
    let mut session = opened(score, font_or_skip!());
    let (first, second) = (id(session.score(), 0, 0, 0), id(session.score(), 0, 0, 1));
    edit(&mut session, &[], |session| {
        let commands = session.deletion(&[first]).expect("the note goes");
        session.apply(commands).expect("the batch applies");
    });
    let second = session.score().note(second).expect("the note stays");
    assert_eq!(second.accidental, Some(NaturalUp));
}
