//! Editing music where a chord of one staff is drawn on the other: its sign is
//! read by the key and the notes of the staff it is drawn on.

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Blank, Chord, Clef, Command, Duration, Event, Id, Key, NoteValue, Pitch, Rest,
    Score, Spanner, SpannerKind, Step, TimeSignature,
};
use otofu_session::{BarAt, BarChange, BarRange, Rewritten, Session};

const SHARP: Option<Accidental> = Some(Accidental::Sharp);

macro_rules! font_or_skip {
    () => {
        match otofu_font::assets_dir() {
            Some(assets) => {
                SmuflFont::load_bravura(&assets).expect("assets are there but unreadable")
            }
            None => {
                eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
                return;
            }
        }
    };
}

/// F sharp below middle C, on the bass staff, printed with `sign`.
fn fis(value: NoteValue, sign: Option<Accidental>) -> Event {
    let mut chord = Chord::single(Pitch::new(Step::F, 1, 3), Duration::new(value));
    chord.notes[0].accidental = sign;
    Event::Chord(chord)
}

/// The same, held by the upper staff and drawn on the lower one.
fn crossed(value: NoteValue, sign: Option<Accidental>) -> Event {
    let mut event = fis(value, sign);
    if let Event::Chord(chord) = &mut event {
        chord.staff_shift = 1;
    }
    event
}

fn rest(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

/// A piano in `key` and `beats` quarters, each bar given as the events of the
/// upper and of the lower staff.
fn piano(key: i8, beats: u8, bars: Vec<[Vec<Event>; 2]>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        measures: bars.len() as u32,
        ..Blank::default()
    });
    for (index, bar) in bars.into_iter().enumerate() {
        for (staff, events) in score.parts[0].staves.iter_mut().zip(bar) {
            let measure = &mut staff.measures[index];
            if index == 0 {
                measure.attributes.key = Some(Key::Fifths(key));
                measure.attributes.time = Some(TimeSignature::new(beats, 4));
            }
            measure.voices[0].events = events;
        }
    }
    score.assign_ids();
    score
}

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

/// The one chord of a bar of a staff.
fn chord(score: &Score, staff: usize, bar: usize) -> &Chord {
    score.parts[0].staves[staff].measures[bar]
        .voices
        .iter()
        .flat_map(|voice| &voice.events)
        .find_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .expect("a chord in the bar")
}

fn sign(session: &Session, staff: usize, bar: usize) -> Option<Accidental> {
    chord(session.score(), staff, bar).notes[0].accidental
}

fn head(session: &Session, staff: usize, bar: usize) -> Id {
    chord(session.score(), staff, bar).notes[0].id
}

fn apply(session: &mut Session, commands: Vec<Command>) {
    session.apply(commands).expect("the batch applies");
}

fn bar(measure: usize) -> BarRange {
    BarRange::one(BarAt {
        part: 0,
        staff: 0,
        measure,
    })
}

/// A quarter of the lower staff, then the crossed note a beat later.
fn one_after_another(lower: Option<Accidental>, upper: Option<Accidental>) -> [Vec<Event>; 2] {
    use NoteValue::{Half, Quarter};
    [
        vec![rest(Quarter), crossed(Quarter, upper), rest(Half)],
        vec![fis(Quarter, lower), rest(Quarter), rest(Half)],
    ]
}

#[test]
fn a_sign_taken_off_a_crossed_note_leaves_what_its_drawn_staff_reads() {
    let font = font_or_skip!();
    let mut session = opened(piano(0, 4, vec![one_after_another(SHARP, SHARP)]), font);
    let note = head(&session, 0, 0);
    let commands = session
        .accidental_toggle(&[note], Accidental::Sharp)
        .expect("the sign comes off");
    apply(&mut session, commands);

    assert_eq!(sign(&session, 0, 0), None);
    let pitch = chord(session.score(), 0, 0).notes[0].pitch();
    assert_eq!(pitch, Some(Pitch::new(Step::F, 1, 3)));
}

#[test]
fn a_key_change_puts_no_sign_on_a_crossed_note_already_read() {
    let font = font_or_skip!();
    let mut session = opened(piano(1, 4, vec![one_after_another(None, None)]), font);
    let commands = session
        .change_bars(&bar(0), BarChange::Key(0))
        .expect("a key")
        .commands;
    apply(&mut session, commands);

    assert_eq!((sign(&session, 1, 0), sign(&session, 0, 0)), (SHARP, None));
}

#[test]
fn a_rewritten_lower_staff_is_read_by_the_note_crossing_onto_it() {
    use NoteValue::{Half, Quarter};
    let font = font_or_skip!();
    let score = piano(
        0,
        4,
        vec![[
            vec![rest(Quarter), crossed(Quarter, SHARP), rest(Half)],
            vec![rest(Quarter), rest(Quarter), rest(Half)],
        ]],
    );
    let mut session = opened(score, font);
    let spanners = vec![session.score().parts[0].spanners.clone()];
    let commands = session.rewrite(
        &[Rewritten {
            part: 0,
            staff: 1,
            measure: 0,
            number: 1,
            events: vec![fis(Quarter, None), rest(Quarter), rest(Half)],
        }],
        spanners,
    );
    apply(&mut session, commands);

    assert_eq!((sign(&session, 1, 0), sign(&session, 0, 0)), (SHARP, None));
}

#[test]
fn untying_under_a_crossed_note_takes_off_the_sign_it_no_longer_needs() {
    use NoteValue::{Half, Quarter, Whole};
    let font = font_or_skip!();
    let mut score = piano(
        0,
        4,
        vec![
            [vec![rest(Whole)], vec![fis(Whole, SHARP)]],
            [
                vec![rest(Quarter), crossed(Quarter, SHARP), rest(Half)],
                vec![fis(Quarter, None), rest(Quarter), rest(Half)],
            ],
        ],
    );
    let from = chord(&score, 1, 0).notes[0].id;
    let to = chord(&score, 1, 1).notes[0].id;
    let mut tie = Spanner::new(SpannerKind::Tie, from, to);
    tie.id = score.unminted().next().expect("an id");
    score.parts[0].spanners.push(tie);
    let mut session = opened(score, font);

    let commands = session.tie_toggle(&[from]).expect("the tie comes off");
    apply(&mut session, commands);

    assert_eq!((sign(&session, 1, 1), sign(&session, 0, 1)), (SHARP, None));
}

#[test]
fn a_new_metre_that_joins_bars_reads_the_crossed_note_after_the_lower_staff() {
    use NoteValue::Half;
    let font = font_or_skip!();
    let score = piano(
        0,
        2,
        vec![
            [vec![rest(Half)], vec![fis(Half, SHARP)]],
            [vec![crossed(Half, SHARP)], vec![rest(Half)]],
        ],
    );
    let mut session = opened(score, font);
    let commands = session
        .change_bars(
            &bar(0),
            BarChange::Time {
                beats: 4,
                unit: 4,
                symbol: None,
            },
        )
        .expect("a metre")
        .commands;
    apply(&mut session, commands);

    assert_eq!((sign(&session, 1, 0), sign(&session, 0, 0)), (SHARP, None));
}

#[test]
fn a_bar_pasted_into_another_key_reads_the_crossed_note_on_its_drawn_staff() {
    use NoteValue::Whole;
    let font = font_or_skip!();
    let mut score = piano(
        1,
        4,
        vec![
            one_after_another(None, None),
            [vec![rest(Whole)], vec![rest(Whole)]],
        ],
    );
    for staff in &mut score.parts[0].staves {
        staff.measures[1].attributes.key = Some(Key::C_MAJOR);
    }
    let mut session = opened(score, font);
    let mut both = bar(0);
    both.to.staff = 1;
    let clip = session.copy_bars(&both).expect("a clip");
    let commands = session
        .paste_bars(&bar(1), &clip)
        .expect("the bar takes it")
        .commands;
    apply(&mut session, commands);

    assert_eq!((sign(&session, 1, 1), sign(&session, 0, 1)), (SHARP, None));
}

#[test]
fn a_note_goes_down_a_staff_and_back_with_the_signs_it_needs() {
    use NoteValue::{Half, Quarter};
    let font = font_or_skip!();
    let score = piano(
        0,
        4,
        vec![[
            vec![rest(Quarter), fis(Quarter, SHARP), rest(Half)],
            vec![fis(Quarter, SHARP), rest(Quarter), rest(Half)],
        ]],
    );
    let mut session = opened(score, font);
    let before = session.score().clone();
    let id = chord(session.score(), 0, 0).id;

    assert_eq!(session.cross_staff(&[id], false), None, "no staff above");
    let commands = session.cross_staff(&[id], true).expect("a staff below");
    apply(&mut session, commands);
    let moved = chord(session.score(), 0, 0);
    assert_eq!((moved.id, moved.staff_shift), (id, 1));
    // The lower staff has said the sharp already.
    assert_eq!((sign(&session, 1, 0), sign(&session, 0, 0)), (SHARP, None));
    let after = session.score().clone();
    session.undo().expect("one step");
    assert_eq!(session.score(), &before);
    session.redo().expect("one step");
    assert_eq!(session.score(), &after);

    assert_eq!(session.cross_staff(&[id], true), None, "no staff below");
    let commands = session.cross_staff(&[id], false).expect("its own staff");
    apply(&mut session, commands);
    assert_eq!(session.score(), &before);
}

#[test]
fn no_note_goes_onto_a_percussion_staff() {
    use NoteValue::Whole;
    let font = font_or_skip!();
    let mut score = piano(0, 4, vec![[vec![fis(Whole, SHARP)], vec![rest(Whole)]]]);
    let clef = &mut score.parts[0].staves[1].measures[0].attributes.clef;
    *clef = Some(Clef {
        shape: otofu_model::ClefShape::Percussion,
        line: 3,
        octave_change: 0,
    });
    let session = opened(score, font);
    let id = chord(session.score(), 0, 0).id;
    assert_eq!(session.cross_staff(&[id], true), None);
    assert!(!session.crosses_staff(&[id], true));
}
