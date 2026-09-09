//! Editing a held document, and what each edit says to draw again.

use otofu_document::Document;
use otofu_engrave::{EngraveOptions, Layout};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{Accidental, Command, Event, Id, Score};
use otofu_session::Session;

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

/// A real score, read from the importer's own fixture, so that what is edited
/// is the shape the rest of the program produces.
fn imported() -> Score {
    otofu_musicxml::parse_score(include_str!(
        "../../otofu-musicxml/tests/fixtures/slurs.musicxml"
    ))
    .expect("the fixture should be readable")
}

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

/// The first note of a score, which is what the edits below move.
fn first_note(score: &Score) -> Id {
    match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("the fixture should open on a chord"),
    }
}

fn flatten(note: Id) -> Command {
    Command::SetAccidental {
        note,
        accidental: Some(Accidental::Flat),
    }
}

fn sharpen(note: Id) -> Command {
    Command::SetAccidental {
        note,
        accidental: Some(Accidental::Sharp),
    }
}

#[test]
fn an_edit_says_which_pages_to_draw_again() {
    let font = font_or_skip!();
    let mut session = opened(imported(), font);
    let note = first_note(session.score());

    let changed = session
        .apply(vec![flatten(note)])
        .expect("a note should take an accidental");
    assert_eq!(changed.pages, session.page_count());
    assert_eq!(
        changed.redraw,
        vec![0],
        "the accidental is on the first page and the score is one page long"
    );
}

#[test]
fn undoing_puts_the_pages_back_exactly() {
    let font = font_or_skip!();
    let mut session = opened(imported(), font);
    let note = first_note(session.score());
    let before = session.layout().clone();

    session
        .apply(vec![flatten(note)])
        .expect("the edit applies");
    let edited: Layout = session.layout().clone();
    assert_ne!(edited, before, "the edit changed nothing to compare");

    session.undo().expect("there is something to undo");
    assert_eq!(session.layout(), &before);

    session.redo().expect("there is something to redo");
    assert_eq!(session.layout(), &edited);
}

#[test]
fn a_fresh_edit_is_a_new_branch() {
    let font = font_or_skip!();
    let mut session = opened(imported(), font);
    let note = first_note(session.score());

    session
        .apply(vec![flatten(note)])
        .expect("the edit applies");
    session.undo().expect("there is something to undo");
    assert!(session.can_redo());

    // What was undone is no longer reachable once the score has gone another
    // way, which is what every editor does and what nothing else here says.
    session
        .apply(vec![sharpen(note)])
        .expect("the second edit applies");
    assert!(!session.can_redo());
    assert_eq!(session.redo(), None);
}

#[test]
fn a_refused_edit_leaves_everything_where_it_was() {
    let font = font_or_skip!();
    let mut session = opened(imported(), font);
    let before = session.layout().clone();

    let missing = Id::UNASSIGNED;
    assert!(session.apply(vec![flatten(missing)]).is_err());
    assert_eq!(session.layout(), &before);
    assert!(
        !session.can_undo(),
        "a refused edit took a place on the undo stack"
    );
}

#[test]
fn an_edit_late_in_a_long_score_leaves_the_earlier_pages_alone() {
    let font = font_or_skip!();
    let mut score = imported();
    // Long enough to run over several pages, by repeating what the fixture has.
    let measures = score.parts[0].staves[0].measures.clone();
    for _ in 0..200 {
        score.parts[0].staves[0]
            .measures
            .extend(measures.iter().cloned());
    }
    for (number, measure) in score.parts[0].staves[0].measures.iter_mut().enumerate() {
        measure.number = number as u32 + 1;
    }
    // The copies carry the originals' ids, which is a file to refuse; minting
    // fresh ones is what adopting them means.
    for measure in score.parts[0].staves[0]
        .measures
        .iter_mut()
        .skip(measures.len())
    {
        measure.id = Id::UNASSIGNED;
        for voice in &mut measure.voices {
            for event in &mut voice.events {
                match event {
                    Event::Chord(chord) => {
                        chord.id = Id::UNASSIGNED;
                        for note in &mut chord.notes {
                            note.id = Id::UNASSIGNED;
                        }
                    }
                    Event::Rest(rest) => rest.id = Id::UNASSIGNED,
                }
            }
        }
    }
    score.parts[0].spanners.clear();
    score.assign_ids();

    let mut session = opened(score, font);
    assert!(
        session.page_count() > 1,
        "the fixture stopped being long enough to prove this"
    );

    // A note on the last page, so that nothing before it can move.
    let last = session.page_count() - 1;
    let target = last_note_on(&session, last).expect("a note on the last page");
    let changed = session
        .apply(vec![flatten(target)])
        .expect("the edit applies");
    assert_eq!(
        changed.redraw,
        vec![last],
        "an accidental on the last page moved an earlier one"
    );
}

/// The id of a note drawn on `page`, found through the marks rather than
/// through the score, which is how a click would have found it.
fn last_note_on(session: &Session, page: usize) -> Option<Id> {
    use otofu_engrave::layout::MarkRole;
    let page = session.layout().pages.get(page)?;
    Layout::page_marks(page)
        .filter(|mark| mark.role() == MarkRole::Notehead)
        .filter_map(|mark| mark.source)
        .map(|source| source.id)
        .last()
}

#[test]
fn slack_is_what_makes_a_thin_mark_reachable() {
    use otofu_drawlist::Point;
    use otofu_engrave::layout::MarkRole;

    let font = font_or_skip!();
    let session = opened(imported(), font);
    let page = &session.layout().pages[0];
    let stem = Layout::page_marks(page)
        .find(|mark| mark.role() == MarkRole::Stem)
        .expect("the fixture has a stemmed note");
    let (from, to) = match &stem.kind {
        otofu_engrave::layout::MarkKind::Line(line) => (line.from, line.to),
        _ => panic!("a stem is a line"),
    };

    // Just off the side of the stem, by a tenth of a staff space. Nothing else
    // is drawn there, so with no slack the click reaches nothing.
    let beside = Point::new(from.x + 0.1, 0.5 * (from.y + to.y));
    assert_eq!(session.hit(0, beside, 0.0), None);

    let found = session
        .hit(0, beside, 0.2)
        .expect("a tenth of a space out, with two tenths allowed");
    assert_eq!(found.role, MarkRole::Stem);
}
