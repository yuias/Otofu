//! Hidden notes and rests: grey and pickable on the screen, absent from print.

use otofu_document::Document;
use otofu_drawlist::{Ink, Item, Page, Point};
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Blank, Chord, Clef, Duration, Event, Id, Key, Note, NoteValue, Pitch, Rest, Score, Step,
    TimeSignature, Voice,
};
use otofu_session::Session;

const GREY: Ink = Ink::Rgb {
    r: 176,
    g: 176,
    b: 176,
};

fn font() -> Option<SmuflFont> {
    let Some(assets) = otofu_font::assets_dir() else {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return None;
    };
    Some(SmuflFont::load_bravura(&assets).expect("assets are there but unreadable"))
}

fn chord(steps: &[Step], value: NoteValue) -> Event {
    let mut chord = Chord::single(Pitch::new(steps[0], 0, 4), Duration::new(value));
    chord.notes.extend(
        steps[1..]
            .iter()
            .map(|&step| Note::new(Pitch::new(step, 0, 4))),
    );
    Event::Chord(chord)
}

fn rest(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

fn hidden_rest(value: NoteValue) -> Event {
    Event::Rest(Rest {
        spaced_when_hidden: true,
        ..Rest::spacer(Duration::new(value))
    })
}

fn hidden_chord(step: Step, value: NoteValue) -> Event {
    let mut event = chord(&[step], value);
    if let Event::Chord(chord) = &mut event {
        chord.notes[0].visible = false;
    }
    event
}

/// One 4/4 treble bar of the voices given.
fn opened(voices: Vec<Vec<Event>>, font: SmuflFont) -> Session {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        key: Key::C_MAJOR,
        time: TimeSignature::new(4, 4),
        measures: 1,
    });
    score.parts[0].staves[0].measures[0].voices = (1..)
        .zip(voices)
        .map(|(number, events)| Voice { number, events })
        .collect();
    score.assign_ids();
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

fn events(session: &Session, voice: usize) -> &[Event] {
    &session.score().parts[0].staves[0].measures[0].voices[voice].events
}

fn note_ids(event: &Event) -> Vec<Id> {
    let Event::Chord(chord) = event else {
        panic!("a chord")
    };
    chord.notes.iter().map(|note| note.id).collect()
}

fn items_of(page: &Page, id: Id) -> Vec<&Item> {
    page.items
        .iter()
        .filter(|item| item.source.is_some_and(|source| source.id == id.number()))
        .collect()
}

fn ink(item: &Item) -> Ink {
    match &item.draw {
        otofu_drawlist::DrawItem::Glyph(glyph) => glyph.ink,
        otofu_drawlist::DrawItem::Line(line) => line.ink,
        otofu_drawlist::DrawItem::Path { ink, .. } => *ink,
        otofu_drawlist::DrawItem::Text(text) => text.ink,
    }
}

/// `id` is grey on the screen, not printed, and picked at its place.
fn assert_faint(session: &Session, id: Id) {
    let shown = items_of(session.draw(0).expect("a page"), id);
    assert!(!shown.is_empty() && shown.iter().all(|item| ink(item) == GREY));
    assert!(items_of(&session.drawing().pages[0], id).is_empty());
    let (_, rect) = session.drawn_at(id).expect("drawn");
    let middle = Point::new(
        (rect.left + rect.right) * 0.5,
        (rect.top + rect.bottom) * 0.5,
    );
    let hit = session.hit(0, middle, 0.0).expect("picked");
    assert_eq!(hit.source.id, id);
}

#[test]
fn a_hidden_chord_is_grey_on_the_screen_and_picked_as_its_note() {
    let Some(font) = font() else { return };
    let session = opened(
        vec![vec![
            chord(&[Step::C], NoteValue::Half),
            hidden_chord(Step::A, NoteValue::Half),
        ]],
        font,
    );

    assert_faint(&session, note_ids(&events(&session, 0)[1])[0]);
}

#[test]
fn a_hidden_rest_is_picked_over_the_staff_line_behind_it() {
    let Some(font) = font() else { return };
    let session = opened(
        vec![vec![
            chord(&[Step::C], NoteValue::Quarter),
            hidden_rest(NoteValue::Quarter),
            chord(&[Step::C], NoteValue::Half),
        ]],
        font,
    );

    assert_faint(&session, events(&session, 0)[1].id());
}

#[test]
fn a_hidden_rest_has_its_own_mark_under_an_equal_rest_of_another_voice() {
    let Some(font) = font() else { return };
    let session = opened(
        vec![
            vec![rest(NoteValue::Quarter), rest(NoteValue::Quarter)],
            vec![hidden_rest(NoteValue::Quarter), rest(NoteValue::Quarter)],
        ],
        font,
    );
    let hidden = events(&session, 1)[0].id();

    assert_faint(&session, hidden);
    let other = session
        .drawn_at(events(&session, 0)[0].id())
        .expect("drawn");
    assert_ne!(session.drawn_at(hidden), Some(other));
}

#[test]
fn hiding_one_note_hides_its_chord_and_hiding_again_shows_it() {
    let Some(font) = font() else { return };
    let mut session = opened(
        vec![vec![chord(&[Step::C, Step::E], NoteValue::Whole)]],
        font,
    );
    let notes = note_ids(&events(&session, 0)[0]);
    let visible = |session: &Session| -> Vec<bool> {
        let Event::Chord(chord) = &events(session, 0)[0] else {
            panic!("a chord")
        };
        chord.notes.iter().map(|note| note.visible).collect()
    };

    let hide = session.hide_toggle(&notes[..1]).expect("something to hide");
    session.apply(hide).expect("applies");
    assert_eq!(visible(&session), [false, false]);
    assert!(session.marked(&notes[..1]).hidden);

    let show = session.hide_toggle(&notes[1..]).expect("something to show");
    session.apply(show).expect("applies");
    assert_eq!(visible(&session), [true, true]);
    assert!(!session.marked(&notes[1..]).hidden);
}

#[test]
fn hiding_and_showing_a_bar_leaves_the_gap_of_a_voice_unseen() {
    let Some(font) = font() else { return };
    let mut session = opened(
        vec![
            vec![rest(NoteValue::Half), rest(NoteValue::Half)],
            vec![
                Event::Rest(Rest::spacer(Duration::new(NoteValue::Half))),
                rest(NoteValue::Half),
            ],
        ],
        font,
    );
    let ids: Vec<Id> = [0, 1]
        .iter()
        .flat_map(|&voice| events(&session, voice))
        .map(Event::id)
        .collect();

    for _ in 0..2 {
        let commands = session.hide_toggle(&ids).expect("something to do");
        session.apply(commands).expect("applies");
    }

    let Event::Rest(gap) = &events(&session, 1)[0] else {
        panic!("a rest")
    };
    assert!(!gap.visible && !gap.spaced_when_hidden);
    assert!(items_of(session.draw(0).expect("a page"), gap.id).is_empty());
}

#[test]
fn a_change_of_grey_marks_alone_has_the_page_drawn_again() {
    let Some(font) = font() else { return };
    let mut session = opened(vec![vec![hidden_chord(Step::A, NoteValue::Whole)]], font);
    let note = note_ids(&events(&session, 0)[0])[0];
    let printed = session.drawing().clone();

    let commands = session.moving(&[note], 1).expect("a step up");
    let changed = session.apply(commands).expect("applies");

    assert_eq!(session.drawing(), &printed);
    assert_eq!(changed.redraw, [0]);
}
