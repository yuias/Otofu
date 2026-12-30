//! Editing a held document, and what each edit says to draw again.

use otofu_document::{Document, Sound};
use otofu_drawlist::{PathCommand, Point, Rect};
use otofu_engrave::layout::{Attached, MarkKind, MarkRole, Source};
use otofu_engrave::place::Spot;
use otofu_engrave::staffpos::MIDDLE_POSITION;
use otofu_engrave::{Clearance, EngraveOptions, HideEmptyStaves, Layout, Parts, SystemBreaks};
use otofu_font::{FontLibrary, NominalText, SmuflFont, TextFont};
use otofu_model::{
    Accidental, Arpeggio, Articulation, BarStyle, Barline, BeamAction, Beats, Blank, Break,
    BreathShape, CaesuraShape, Chord, ChordKind, Clef, Command, Direction, DirectionKind, Duration,
    Enclosure, Ensemble, Event, Fermata, FermataShape, Fingering, Grace, GroupSymbol, Hairpin,
    Harmony, HarmonyNote, Id, Instrument, InstrumentSwitch, Key, Located, Lyric, LyricAlign,
    Measure, NameLanguage, Note, NotePlacement, NoteValue, NoteheadShape, Ornament, OrnamentKind,
    Part, PartGroup, Pitch, Placement, Rest, Score, ScoreInfo, SlideLength, Spanner, SpannerKind,
    Staff, StemDirection, Step, Syllabic, TREMOLO_PAIR_RATIO, TimeSignature, Tremolo, TupletRatio,
    Voice, VoiceRef,
};
use otofu_session::parts::rules;
use otofu_session::{
    BarAt, BarChange, BarRange, BarsTaken, Caret, Changed, ChordMark, Entry, EntryMode, Erasure,
    Marked, NewDocument, PartView, Reading, RhythmRefusal, Session, Toward, View,
};
use std::collections::{BTreeMap, BTreeSet};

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

/// `opened`, with the layout options chosen rather than the default.
fn opened_with(score: Score, font: SmuflFont, options: EngraveOptions) -> Session {
    Session::open(Document::new(score, options), font, Box::new(NominalText))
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
fn the_whole_drawing_is_the_pages_drawn_one_at_a_time() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    let drawing = session.drawing();

    assert_eq!(drawing.pages.len(), session.page_count());
    assert_eq!(drawing.fonts, session.fonts());
    for (index, page) in drawing.pages.iter().enumerate() {
        assert_eq!(session.draw(index), Some(page));
    }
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

/// The staff a spot names, read back out of the score.
fn spot_of(session: &Session, x: f32, y: f32) -> Spot {
    session
        .spot(0, Point::new(x, y))
        .unwrap_or_else(|| panic!("nothing at ({x}, {y})"))
}

#[test]
fn a_point_on_a_moment_reads_back_as_that_moment() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    let measure = &session.layout().pages[0].systems[0].staves[0].measures[0];
    let second = measure.columns[1];

    let staff_top = session.layout().pages[0].systems[0].staves[0].top;
    let spot = spot_of(&session, second.x, staff_top + 2.0);
    assert_eq!(spot.measure, 0);
    // It opens the gap that follows, so what an editor works out from it is
    // the moment itself.
    assert_eq!(spot.before, second.onset);
    assert_eq!(spot.across, 0.0);
}

#[test]
fn a_point_between_two_moments_names_both() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    let measure = &session.layout().pages[0].systems[0].staves[0].measures[0];
    let (first, second) = (measure.columns[0], measure.columns[1]);
    let staff_top = session.layout().pages[0].systems[0].staves[0].top;

    let spot = spot_of(&session, 0.5 * (first.x + second.x), staff_top + 2.0);
    assert_eq!((spot.before, spot.after), (first.onset, second.onset));
    assert!(
        (spot.across - 0.5).abs() < 0.01,
        "half way across read as {}",
        spot.across
    );
}

#[test]
fn a_point_reads_the_nearest_line_or_space() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let x = staff.measures[0].columns[0].x;
    // Two spaces below the top line is the middle line of a five-line staff.
    let middle = staff.top + 2.0;

    assert_eq!(spot_of(&session, x, middle).position, MIDDLE_POSITION);
    // A step is half a space, so a point a fifth of a space under the line is
    // still nearer the line than the space beneath it.
    assert_eq!(spot_of(&session, x, middle + 0.2).position, MIDDLE_POSITION);
    // Past the halfway mark it is the space, which is the case that says the
    // reading rounds rather than cuts off: cutting off answers the line here.
    assert_eq!(
        spot_of(&session, x, middle + 0.3).position,
        MIDDLE_POSITION - 1
    );
}

#[test]
fn a_point_off_the_music_names_nothing() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    // Far above the staff, past the reach a ledger line would have.
    assert_eq!(
        session.spot(0, Point::new(staff.measures[0].left + 1.0, staff.top - 8.0)),
        None
    );
    // Left of the first measure, where the clef is drawn.
    assert_eq!(session.spot(0, Point::new(0.0, staff.top + 2.0)), None);
}

#[test]
fn a_spot_spells_its_pitch_under_the_key_in_force() {
    let font = font_or_skip!();
    let mut score = imported();
    // One sharp, so the F line sounds F sharp with nothing printed beside it.
    score.parts[0].staves[0].measures[0].attributes.clef = Some(Clef::TREBLE);
    score.parts[0].staves[0].measures[0].attributes.key = Some(Key::Fifths(1));
    let session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let x = staff.measures[0].columns[0].x;

    // The top line of a treble staff is F5.
    let top = spot_of(&session, x, staff.top);
    assert_eq!(top.position, otofu_engrave::staffpos::TOP_POSITION);
    assert_eq!(
        session.placement_at(top),
        Some(NotePlacement::Pitched(Pitch::new(Step::F, 1, 5))),
        "the signature was not applied"
    );

    // The middle line is B4, which one sharp leaves alone.
    let middle = spot_of(&session, x, staff.top + 2.0);
    assert_eq!(
        session.placement_at(middle),
        Some(NotePlacement::Pitched(Pitch::new(Step::B, 0, 4)))
    );
}

#[test]
fn a_spot_on_a_percussion_staff_spells_no_pitch() {
    let font = font_or_skip!();
    let session = opened(
        fixture(include_str!(
            "../../otofu-musicxml/tests/fixtures/percussion.musicxml"
        )),
        font,
    );
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let x = staff.measures[0].columns[0].x;

    // The middle line, which is where an unpitched note with nothing said
    // about its position is drawn, so the position round-trips.
    let middle = spot_of(&session, x, staff.top + 2.0);
    assert_eq!(middle.position, MIDDLE_POSITION);
    assert_eq!(
        session.placement_at(middle),
        Some(NotePlacement::Unpitched {
            display: Some((Step::B, 4)),
            sound: None
        })
    );
}

/// The score behind another fixture, for the two placements the slurred one
/// has none of.
fn fixture(source: &str) -> Score {
    otofu_musicxml::parse_score(source).expect("the fixture should be readable")
}

/// The id of one note of one event of the first measure.
fn note_id(score: &Score, event: usize, note: usize) -> Id {
    match &score.parts[0].staves[0].measures[0].voices[0].events[event] {
        Event::Chord(chord) => chord.notes[note].id,
        Event::Rest(_) => panic!("that event should be a chord"),
    }
}

#[test]
fn a_note_reads_back_as_what_it_is() {
    let font = font_or_skip!();
    let mut score = imported();
    let note = first_note(&score);
    // Something the placement does not say, so that the reading is not merely
    // the pitch under another name.
    score.parts[0].staves[0].measures[0].attributes.key = Some(Key::Fifths(0));
    let mut session = opened(score, font);
    session
        .apply(vec![sharpen(note)])
        .expect("a note takes one");

    let placement = session
        .score()
        .note(note)
        .expect("the id names a note")
        .placement;
    assert_eq!(
        session.read(note),
        Some(Reading::Note {
            chord: Some(chord_of(&session, note)),
            grace: None,
            placement,
            accidental: Some(Accidental::Sharp),
            head: Default::default(),
        })
    );
}

#[test]
fn a_chord_reads_back_as_what_a_stem_is_set_from() {
    let font = font_or_skip!();
    let score = imported();
    let note = first_note(&score);
    let session = opened(score, font);
    let chord = chord_of(&session, note);

    // A click on a stem or a beam names the chord, and a chord is a thing to
    // edit rather than merely a thing a note sits in.
    assert_eq!(
        session.read(chord),
        Some(Reading::Chord {
            duration: Duration::new(NoteValue::Quarter),
            stem: StemDirection::default(),
        })
    );
}

#[test]
fn a_box_gathers_only_what_it_holds_whole() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let columns = &staff.measures[0].columns;

    // A box around the first two notes and nothing else. The staff lines run
    // the width of the system and the slur runs over both notes, so a box that
    // merely met what it crossed would gather them too.
    let around = Rect::new(
        columns[0].x - 1.0,
        staff.top - 3.0,
        0.5 * (columns[1].x + columns[2].x),
        staff.top + 8.0,
    );
    let gathered = session.within(0, around);
    assert!(
        gathered
            .iter()
            .all(|target| target.role != MarkRole::StaffLine),
        "a staff line was gathered by a box narrower than it"
    );

    let noteheads: Vec<Id> = gathered
        .iter()
        .filter(|target| target.role == MarkRole::Notehead)
        .map(|target| target.source.id)
        .collect();
    let first_two: Vec<Id> = notes_on(session.score())[..2].to_vec();
    assert_eq!(noteheads, first_two);
}

#[test]
fn a_box_off_the_page_gathers_nothing() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    assert!(
        session
            .within(0, Rect::new(-20.0, -20.0, -10.0, -10.0))
            .is_empty()
    );
    // A page the score does not have answers the same way rather than refusing.
    assert!(
        session
            .within(9, Rect::new(0.0, 0.0, 100.0, 100.0))
            .is_empty()
    );
}

/// Every note of the first measure, in the order they are written.
fn notes_on(score: &Score) -> Vec<Id> {
    score.parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord.notes[0].id),
            Event::Rest(_) => None,
        })
        .collect()
}

#[test]
fn an_id_that_names_no_note_reads_nothing() {
    let font = font_or_skip!();
    let score = imported();
    let measure = score.parts[0].staves[0].measures[0].id;
    let session = opened(score, font);

    // A measure is drawn and so can be clicked on; it is not a note, and a
    // caller asking for one is told so by being told nothing.
    assert_eq!(session.read(measure), None);
    assert_eq!(session.stepped(measure, 1), None);
}

#[test]
fn a_note_steps_to_the_next_line_spelled_by_the_key() {
    let font = font_or_skip!();
    let mut score = imported();
    let note = first_note(&score);
    // One sharp, so the step above E sounds F sharp with nothing printed.
    score.parts[0].staves[0].measures[0].attributes.key = Some(Key::Fifths(1));
    match &mut score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => {
            chord.notes[0].placement = NotePlacement::Pitched(Pitch::new(Step::E, 0, 4))
        }
        Event::Rest(_) => panic!("the fixture should open on a chord"),
    }
    let session = opened(score, font);

    assert_eq!(
        session.stepped(note, 1),
        Some(NotePlacement::Pitched(Pitch::new(Step::F, 1, 4)))
    );
    // D is untouched by one sharp, and going down crosses no octave.
    assert_eq!(
        session.stepped(note, -1),
        Some(NotePlacement::Pitched(Pitch::new(Step::D, 0, 4)))
    );
    // Seven steps is an octave of the same letter.
    assert_eq!(
        session.stepped(note, 7),
        Some(NotePlacement::Pitched(Pitch::new(Step::E, 0, 5)))
    );
}

#[test]
fn an_unpitched_note_steps_from_where_it_is_read() {
    let font = font_or_skip!();
    let score = fixture(include_str!(
        "../../otofu-musicxml/tests/fixtures/percussion.musicxml"
    ));
    // The second note says no position at all, which is read as the middle
    // line of a treble staff. Moving it is what first writes one down.
    let bare = note_id(&score, 1, 0);
    let session = opened(score, font);

    assert_eq!(
        session.stepped(bare, 1),
        Some(NotePlacement::Unpitched {
            display: Some((Step::C, 5)),
            sound: None
        })
    );
    assert_eq!(
        session.stepped(bare, -2),
        Some(NotePlacement::Unpitched {
            display: Some((Step::G, 4)),
            sound: None
        })
    );
}

#[test]
fn a_grace_note_steps_like_any_other() {
    let font = font_or_skip!();
    let score = fixture(include_str!(
        "../../otofu-musicxml/tests/fixtures/grace_notes.musicxml"
    ));
    let (group, grace) = match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => (chord.graces[0].id, chord.graces[0].notes[0].id),
        Event::Rest(_) => panic!("the fixture should open on a chord"),
    };
    let session = opened(score, font);

    // A grace note names the group it is one of rather than a chord: the chord
    // it hangs off is not what was clicked, and the group is what carries the
    // value and the stem a reader sees.
    assert_eq!(
        session.read(grace),
        Some(Reading::Note {
            chord: None,
            grace: Some(group),
            placement: NotePlacement::Pitched(Pitch::new(Step::B, 0, 4)),
            accidental: None,
            head: Default::default(),
        })
    );
    assert_eq!(
        session.read(group),
        Some(Reading::Grace {
            value: NoteValue::Eighth,
            // An acciaccatura, which is what the fixture opens with.
            slash: true,
        })
    );
    // B4 in no sharps or flats, so the step above it is C5.
    assert_eq!(
        session.stepped(grace, 1),
        Some(NotePlacement::Pitched(Pitch::new(Step::C, 0, 5)))
    );
}

#[test]
fn a_point_in_an_empty_measure_falls_in_one_gap_the_measure_long() {
    let font = font_or_skip!();
    let mut score = imported();
    // Nothing at all in the measure, which is where a new score starts and so
    // the first thing a front end asks about.
    score.parts[0].staves[0].measures[0].voices.clear();
    let session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let measure = &staff.measures[0];
    // The bar is given a column at each end so that it has a width, and
    // nothing sounds at either: they are not moments a note can be put on.
    assert_eq!(measure.columns.len(), 2);
    assert_eq!(
        measure.columns.iter().map(|column| column.onset).max(),
        Some(measure.length)
    );

    let (start, end) = (measure.columns[0].x, measure.columns[1].x);
    let spot = spot_of(&session, 0.5 * (start + end), staff.top + 2.0);
    assert_eq!(
        (spot.before, spot.after),
        (Beats::default(), measure.length)
    );
    // An empty bar has no ink to have pushed anything anywhere, so half way
    // along it is half way through it.
    assert!(
        (spot.across - 0.5).abs() < 0.01,
        "half way across read as {}",
        spot.across
    );
}

/// The whole notes a fraction of a whole note stands for.
fn beats(numerator: i64, denominator: i64) -> Beats {
    Beats::new(numerator, denominator)
}

#[test]
fn an_empty_bar_takes_a_note_anywhere_in_it() {
    let font = font_or_skip!();
    let mut score = imported();
    // A bar with no voice at all, which is what an import leaves where a
    // source states a multi-measure rest.
    score.parts[0].staves[0].measures[0].voices.clear();
    let mut session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];

    // Half way between the bar's two columns, which is the third beat of four.
    // Measured from the columns rather than from the bar's edges, since the
    // clef and the key stand inside those.
    let (start, end) = (bar.columns[0].x, bar.columns[1].x);
    let spot = spot_of(&session, 0.5 * (start + end), staff.top + 2.0);
    let entry = session
        .entry(spot, None, quarter(), EntryMode::Overwrite)
        .expect("the point is on the staff");
    assert_eq!(entry.onset, beats(1, 2));
    session.apply(entry.commands).expect("the bar takes it");

    // The silence either side is written as rests, so the bar comes out its
    // metre's length rather than a quarter long.
    assert_eq!(
        written(&session, 0, 0),
        vec![
            Duration::new(NoteValue::Half),
            Duration::new(NoteValue::Quarter),
            Duration::new(NoteValue::Quarter),
        ]
    );
    let voice = &session.score().parts[0].staves[0].measures[0].voices[0];
    assert_eq!(voice.number, 1);
    assert!(matches!(voice.events[1], Event::Chord(_)));
    assert_eq!(
        voice.length(&TimeSignature::new(4, 4)),
        beats(1, 1),
        "the bar should come out its metre's length"
    );

    // One gesture, so one undo puts the empty bar back.
    session.undo().expect("undoable");
    assert!(
        session.score().parts[0].staves[0].measures[0]
            .voices
            .is_empty()
    );
}

#[test]
fn an_overwrite_entry_names_the_notes_it_enters() {
    let font = font_or_skip!();
    let mut score = imported();
    score.parts[0].staves[0].measures[0].voices.clear();
    let mut session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let spot = spot_of(
        &session,
        0.5 * (bar.columns[0].x + bar.columns[1].x),
        staff.top + 2.0,
    );

    // A chord with a grace, so that every kind of id the entry has to name
    // beforehand is present.
    let mut chord = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Quarter));
    chord.notes.push(Note::new(Pitch::new(Step::D, 0, 5)));
    chord
        .graces
        .push(Grace::single(Pitch::new(Step::A, 0, 4), NoteValue::Eighth));
    let entry = session
        .entry(spot, None, Event::Chord(chord), EntryMode::Overwrite)
        .expect("the point is on the staff");

    let inserted: Vec<&Event> = entry
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::InsertEvent { event, .. } => Some(event),
            _ => None,
        })
        .collect();
    // The rests either side of the chord are new too, and one unassigned
    // thing in the batch would be minted the number a named one carries.
    assert_eq!(inserted.len(), 3);
    assert!(
        inserted
            .iter()
            .flat_map(|event| event.ids())
            .all(Id::is_assigned),
        "something the batch inserts was left to be minted"
    );
    let chord_notes: Vec<Id> = inserted
        .iter()
        .find_map(|event| match event {
            Event::Chord(chord) => Some(chord.notes.iter().map(|note| note.id).collect()),
            Event::Rest(_) => None,
        })
        .expect("the batch inserts the chord");
    assert_eq!(entry.entered, chord_notes);
    assert_eq!(entry.entered.len(), 2);

    let unique = |score: &Score| {
        let ids: Vec<Id> = score.ids().collect();
        let distinct: BTreeSet<Id> = ids.iter().copied().collect();
        ids.len() == distinct.len()
    };
    session.apply(entry.commands).expect("the bar takes it");
    assert!(unique(session.score()));
    for id in &entry.entered {
        assert!(
            matches!(session.score().locate(*id), Some(Located::Note { .. })),
            "{id:?} should name a note of the entered chord"
        );
    }

    session.undo().expect("undoable");
    assert!(unique(session.score()));
    session.redo().expect("redoable");
    assert!(unique(session.score()));
    assert!(
        entry
            .entered
            .iter()
            .all(|id| session.score().locate(*id).is_some()),
        "redo should bring back the same notes"
    );
}

#[test]
fn a_note_entered_onto_rests_takes_their_time() {
    let font = font_or_skip!();
    let mut score = imported();
    // Four quarter rests, which is how an exporter often writes a silent bar.
    let mut voice = Voice::new(1);
    for _ in 0..4 {
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    }
    // A dynamic under the first of them, which must not be lost.
    let Event::Rest(first) = &mut voice.events[0] else {
        unreachable!("a rest was just put there")
    };
    first.directions.push(Direction {
        kind: DirectionKind::Dynamic("p".into()),
        placement: Some(Placement::Below),
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    score.parts[0].staves[0].measures[0].voices = vec![voice];
    // Built by hand, so nothing in it answers to anything yet.
    score.assign_ids();
    let mut session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];

    // The fourth column, which is the last beat of the bar.
    let spot = spot_of(&session, bar.columns[3].x, staff.top + 2.0);
    let entry = session
        .entry(spot, None, quarter(), EntryMode::Overwrite)
        .expect("the point is on the staff");
    assert_eq!(entry.onset, beats(3, 4));
    session.apply(entry.commands).expect("the rests give way");

    // Three beats of silence from the first beat is a half and then a quarter,
    // and the whole run of rests gave way rather than only the one landed in.
    assert_eq!(
        written(&session, 0, 0),
        vec![
            Duration::new(NoteValue::Half),
            Duration::new(NoteValue::Quarter),
            Duration::new(NoteValue::Quarter),
        ]
    );
    let voice = &session.score().parts[0].staves[0].measures[0].voices[0];
    assert!(matches!(voice.events[2], Event::Chord(_)));
    assert_eq!(
        voice.events[0].directions().len(),
        1,
        "the dynamic under the rests was dropped"
    );
}

#[test]
fn an_insertion_names_what_it_made() {
    let font = font_or_skip!();
    let mut score = imported();
    score.parts[0].staves[0].measures[0].voices.clear();
    let measure = score.parts[0].staves[0].measures[0].id;
    let mut session = opened(score, font);

    let mut chord = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Quarter));
    chord.notes.push(Note::new(Pitch::new(Step::D, 0, 5)));
    let changed = session
        .apply(vec![Command::InsertEvent {
            voice: VoiceRef { measure, number: 1 },
            after: None,
            event: Event::Chord(chord),
        }])
        .expect("an empty bar takes an event");

    // The chord, then the notes it holds: the ids are minted by the edit, so
    // nothing the caller sent could have named them.
    assert_eq!(changed.added.len(), 3, "{:?}", changed.added);
    assert!(matches!(
        session.read(changed.added[0]),
        Some(Reading::Chord { .. })
    ));
    for note in &changed.added[1..] {
        assert!(
            matches!(session.read(*note), Some(Reading::Note { .. })),
            "{note:?} should read as a note"
        );
    }

    // Undoing takes the chord away again, so there is nothing to select.
    assert_eq!(session.undo().expect("undoable").added, Vec::new());
    // Redoing puts it back, and names it again.
    assert_eq!(session.redo().expect("redoable").added, changed.added);
}

#[test]
fn a_bar_whose_voice_is_numbered_two_is_that_voice() {
    let font = font_or_skip!();
    let mut score = imported();
    // A source is free to number its only voice anything at all, and a new
    // event of that measure belongs to the voice that is there.
    score.parts[0].staves[0].measures[0].voices[0].number = 2;
    let session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let spot = spot_of(&session, staff.measures[0].columns[0].x, staff.top + 2.0);

    assert_eq!(
        session
            .entry(spot, None, quarter(), EntryMode::Overwrite)
            .map(|entry| voice_of(&entry).number),
        Some(2)
    );
}

#[test]
fn a_new_event_goes_in_the_voice_it_is_asked_for() {
    let font = font_or_skip!();
    let mut score = imported();
    let mut second = Voice::new(2);
    second.events.push(Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 4),
        Duration::new(NoteValue::Half),
    )));
    let half = second.events[0].id();
    score.parts[0].staves[0].measures[0].voices.push(second);
    let session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];

    // Past the half note, where the voice has written nothing: the rest of the
    // bar is silence, and the note lands on the grid its own value sets.
    let spot = spot_of(&session, bar.right - 1.0, staff.top + 2.0);
    let entry = session
        .entry(spot, Some(2), quarter(), EntryMode::Overwrite)
        .expect("the point is on the staff");
    assert_eq!(entry.onset, beats(3, 4));
    assert_eq!(voice_of(&entry).number, 2);
    // Nothing to remove: the silence past the last event was never written
    // down, so the half note is all the batch hangs off.
    assert!(
        entry
            .commands
            .iter()
            .all(|command| !matches!(command, Command::RemoveEvent { .. }))
    );
    assert!(entry.commands.iter().all(|command| matches!(
        command,
        Command::InsertEvent { after: Some(id), .. } if *id == half
    )));

    // Asked for a voice the measure has not got: inserting creates it, so the
    // whole bar is silence and nothing is removed.
    let entry = session
        .entry(spot, Some(3), quarter(), EntryMode::Overwrite)
        .expect("the point is on the staff");
    assert_eq!(entry.onset, beats(3, 4));
    assert_eq!(
        voice_of(&entry),
        VoiceRef {
            measure: bar_id(&session, 0),
            number: 3,
        }
    );

    // Nothing asked for is still the measure's first voice.
    assert_eq!(
        session
            .entry(spot, None, quarter(), EntryMode::Overwrite)
            .map(|entry| voice_of(&entry).number),
        Some(1)
    );
}

/// A score with one of every kind of written text in it, so that reading and
/// rewriting each can be asked the same question.
fn worded() -> Score {
    let mut score = imported();
    score.info.title = Some("Before".into());
    score.info.composer = Some("Nobody".into());
    score.parts[0].name = Some("Flute".into());
    score.parts[0].abbreviation = Some("Fl.".into());
    score.groups = vec![PartGroup {
        first: 0,
        end: 1,
        symbol: GroupSymbol::Bracket,
        name: Some("Winds".into()),
        abbreviation: Some("Ww.".into()),
        ..PartGroup::default()
    }];
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        panic!("the fixture should open on a chord")
    };
    chord.lyrics = vec![Lyric {
        number: 1,
        text: "sing".into(),
        syllabic: Syllabic::Single,
        extend: false,
        align: LyricAlign::Center,
    }];
    chord.directions = vec![
        Direction {
            kind: DirectionKind::Dynamic("mf".into()),
            placement: Some(Placement::Below),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        },
        Direction {
            kind: DirectionKind::Words {
                text: "dolce".into(),
                italic: true,
                bold: false,
                size: None,
            },
            placement: Some(Placement::Above),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        },
    ];
    score.assign_ids();
    score
}

/// Reads a piece of text, sets it to something else, and reads it back — then
/// undoes and reads it back again. What every arm has to do.
fn reworded(
    session: &mut Session,
    id: Id,
    nth: u16,
    role: MarkRole,
    to: &str,
) -> (String, String, String) {
    let was = session
        .wording(id, nth, role)
        .unwrap_or_default()
        .to_owned();
    let commands = session
        .rewording(id, nth, role, to)
        .unwrap_or_else(|| panic!("{role:?} at {nth} should be text"));
    session
        .apply(commands)
        .expect("the text should be settable");
    let now = session
        .wording(id, nth, role)
        .unwrap_or_default()
        .to_owned();
    session.undo().expect("undoable");
    let back = session
        .wording(id, nth, role)
        .unwrap_or_default()
        .to_owned();
    (was, now, back)
}

#[test]
fn every_piece_of_written_text_reads_back_and_can_be_rewritten() {
    let font = font_or_skip!();
    let score = worded();
    let info = score.info.id;
    let part = score.parts[0].id;
    let group = score.groups[0].id;
    let chord = match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => chord.id,
        Event::Rest(_) => panic!("the fixture should open on a chord"),
    };
    let mut session = opened(score, font);

    // One id names all six credits, and the nth is which.
    assert_eq!(
        reworded(
            &mut session,
            info,
            ScoreInfo::TITLE,
            MarkRole::Heading,
            "After"
        ),
        ("Before".into(), "After".into(), "Before".into())
    );
    // The rest of the block survives replacing it, which is what SetInfo does.
    assert_eq!(
        session.wording(info, ScoreInfo::COMPOSER, MarkRole::Heading),
        Some("Nobody")
    );

    assert_eq!(
        reworded(&mut session, part, Part::NAME, MarkRole::PartName, "Oboe"),
        ("Flute".into(), "Oboe".into(), "Flute".into())
    );
    assert_eq!(
        reworded(
            &mut session,
            part,
            Part::ABBREVIATION,
            MarkRole::PartName,
            "Ob."
        ),
        ("Fl.".into(), "Ob.".into(), "Fl.".into())
    );
    // Setting one name leaves the other alone, which is the trap in a command
    // that takes both.
    assert_eq!(
        session.wording(part, Part::NAME, MarkRole::PartName),
        Some("Flute")
    );

    assert_eq!(
        reworded(
            &mut session,
            group,
            PartGroup::NAME,
            MarkRole::GroupName,
            "Reeds"
        ),
        ("Winds".into(), "Reeds".into(), "Winds".into())
    );
    // The words are the second direction on the chord; the first is a dynamic.
    assert_eq!(
        reworded(
            &mut session,
            chord,
            Source::attached(chord, Attached::Direction, 1).nth,
            MarkRole::Direction,
            "cantabile"
        ),
        ("dolce".into(), "cantabile".into(), "dolce".into())
    );
}

#[test]
fn rewording_a_words_direction_keeps_its_size() {
    let font = font_or_skip!();
    let mut score = worded();
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        panic!("the fixture should open on a chord");
    };
    let id = chord.id;
    let DirectionKind::Words { size, .. } = &mut chord.directions[1].kind else {
        panic!("the words are the second direction on the chord");
    };
    *size = Some(975);
    let mut session = opened(score, font);

    let commands = session
        .rewording(
            id,
            Source::attached(id, Attached::Direction, 1).nth,
            MarkRole::Direction,
            "cantabile",
        )
        .expect("words are text");
    session
        .apply(commands)
        .expect("the text should be settable");

    assert_eq!(
        first_chord(&session).directions[1].kind,
        DirectionKind::Words {
            text: "cantabile".into(),
            italic: true,
            bold: false,
            size: Some(975),
        }
    );
}

#[test]
fn what_is_not_text_a_person_wrote_reads_nothing() {
    let font = font_or_skip!();
    let score = worded();
    let info = score.info.id;
    let chord = match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => chord.id,
        Event::Rest(_) => panic!("the fixture should open on a chord"),
    };
    let measure = score.parts[0].staves[0].measures[0].id;
    let session = opened(score, font);

    // A dynamic is drawn one glyph a letter out of the music font, so it is not
    // a string anybody typed even though its source looks like one.
    assert_eq!(
        session.wording(
            chord,
            Source::attached(chord, Attached::Direction, 0).nth,
            MarkRole::Direction
        ),
        None
    );
    // A measure number is a number.
    assert_eq!(session.wording(measure, 0, MarkRole::MeasureNumber), None);
    // Past the six credits.
    assert_eq!(session.wording(info, 9, MarkRole::Heading), None);
    // A notehead is not text at all.
    assert_eq!(session.wording(chord, 0, MarkRole::Notehead), None);
    assert_eq!(session.rewording(chord, 0, MarkRole::Notehead, "x"), None);
    // A lyric is typed along the notes, through `typed`.
    let syllable = Source::attached(chord, Attached::Lyric, 0).nth;
    assert_eq!(session.wording(chord, syllable, MarkRole::Lyric), None);
    assert_eq!(
        session.rewording(chord, syllable, MarkRole::Lyric, "x"),
        None
    );
}

#[test]
fn emptying_a_credit_takes_it_off_the_page() {
    let font = font_or_skip!();
    let score = worded();
    let info = score.info.id;
    let mut session = opened(score, font);
    let before = session_headings(&session);
    assert!(before > 0);

    let commands = session
        .rewording(info, ScoreInfo::TITLE, MarkRole::Heading, "")
        .expect("a title is text");
    session.apply(commands).expect("a title can be cleared");
    // An empty credit is no credit: nothing is drawn for it, so there is
    // nothing left on the page to click on either.
    assert_eq!(
        session.wording(info, ScoreInfo::TITLE, MarkRole::Heading),
        None
    );
    assert!(session_headings(&session) < before);
}

#[test]
fn info_reads_what_set_info_wrote_and_undo_restores_it() {
    let font = font_or_skip!();
    let score = worded();
    let before = score.clone();
    let mut session = opened(score, font);

    let mut info = session.info().clone();
    info.title = Some("After".into());
    info.subtitle = Some("A Movement".into());
    session
        .apply(vec![Command::SetInfo { info }])
        .expect("SetInfo should apply");

    assert_eq!(session.info().title.as_deref(), Some("After"));
    assert_eq!(session.info().subtitle.as_deref(), Some("A Movement"));
    // The rest of the block survives, since a dialog sends the whole thing
    // back rather than the one field it changed.
    assert_eq!(session.info().composer.as_deref(), Some("Nobody"));

    session.undo().expect("undoable");
    assert_eq!(session.info().title.as_deref(), Some("Before"));
    assert_restored(session.score(), &before);
}

/// How many headings a session draws, which is what says a cleared credit is
/// gone rather than blank.
fn session_headings(session: &Session) -> usize {
    session.layout().pages[0]
        .marks
        .iter()
        .filter(|mark| mark.role() == MarkRole::Heading)
        .count()
}

/// The id of one measure of the first staff, which a voice is named against.
fn bar_id(session: &Session, measure: usize) -> Id {
    session.score().parts[0].staves[0].measures[measure].id
}

/// A quarter note to put in, which is what most of these enter.
fn quarter() -> Event {
    Event::Chord(Chord::single(
        Pitch::new(Step::B, 0, 4),
        Duration::new(NoteValue::Quarter),
    ))
}

/// The events an entry writes over, in order.
fn replaced(entry: &Entry) -> Vec<Id> {
    entry
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::RemoveEvent { id } => Some(*id),
            _ => None,
        })
        .collect()
}

/// How long a voice of the first staff runs, read in 4/4.
fn voice_length(session: &Session, measure: usize, voice: usize) -> Beats {
    voice_events(session, measure, voice)
        .iter()
        .map(|event| event.whole_notes(&TimeSignature::new(4, 4)))
        .sum()
}

/// The voice every insertion of a batch names, which is one voice by
/// construction.
fn voice_of(entry: &Entry) -> VoiceRef {
    let mut named = entry.commands.iter().filter_map(|command| match command {
        Command::InsertEvent { voice, .. } => Some(*voice),
        _ => None,
    });
    let first = named.next().expect("a batch inserts something");
    assert!(named.all(|voice| voice == first));
    first
}

/// What each event of a measure is written as, which is what says whether the
/// silence around an entered note came out readable.
fn written(session: &Session, measure: usize, voice: usize) -> Vec<Duration> {
    session.score().parts[0].staves[0].measures[measure].voices[voice]
        .events
        .iter()
        .map(|event| event.duration())
        .collect()
}

#[test]
fn a_point_on_a_note_writes_over_the_nearest_event() {
    let font = font_or_skip!();
    let score = imported();
    let (first, second) = (event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 1));
    let mut session = opened(score.clone(), font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let columns = &staff.measures[0].columns;
    let (start, next) = (columns[0].x, columns[1].x);

    // Just past the first note is still the first note's own moment.
    let early = spot_of(&session, start + 0.1 * (next - start), staff.top + 2.0);
    let entry = session
        .entry(early, None, quarter(), EntryMode::Overwrite)
        .expect("on the staff");
    assert_eq!(entry.onset, Beats::default());
    assert_eq!(replaced(&entry), vec![first]);

    // A little to the left of the second note means the second note, which is
    // the whole reason a spot answers a gap rather than a beat.
    let late = spot_of(&session, start + 0.9 * (next - start), staff.top + 2.0);
    let entry = session
        .entry(late, None, quarter(), EntryMode::Overwrite)
        .expect("on the staff");
    assert_eq!(entry.onset, beats(1, 4));
    assert_eq!(replaced(&entry), vec![second]);

    // The slur starting on the first note comes off with it, since the model
    // would refuse to take the note out, and goes back on the note written.
    let entry = session
        .entry(early, None, quarter(), EntryMode::Overwrite)
        .expect("on the staff");
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(voice_events(&session, 0, 0).len(), 4);
    assert_eq!(voice_length(&session, 0, 0), beats(1, 1));
    let written = voice_events(&session, 0, 0)[0].id();
    let spanners = &session.score().parts[0].spanners;
    assert_eq!(spanners.len(), 2);
    assert!(spanners.iter().any(|spanner| spanner.from == written));
    session.undo().expect("undoable");
    assert_restored(session.score(), &score);
}

#[test]
fn a_point_past_the_last_note_of_a_full_bar_writes_over_it() {
    let font = font_or_skip!();
    let score = imported();
    let last_event = event_id(&score, 0, 0, 3);
    let mut session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let last = bar.columns.last().expect("the bar has notes in it").x;

    let spot = spot_of(&session, last + 0.95 * (bar.right - last), staff.top + 2.0);
    let entry = session
        .entry(spot, None, quarter(), EntryMode::Overwrite)
        .expect("the point is on the staff");
    // Four quarters fill the bar, so nothing starts at its end and the last
    // quarter is what the click means.
    assert_eq!(entry.onset, beats(3, 4));
    assert_eq!(replaced(&entry), vec![last_event]);
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(voice_length(&session, 0, 0), beats(1, 1));
}

#[test]
fn a_run_of_quarters_never_overfills_the_bar() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        rest_of(NoteValue::Quarter),
    ]]);
    let mut session = opened(score, font);
    let spot = |across| Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: beats(3, 4),
        after: beats(1, 1),
        across,
    };

    // Past the last event of the bar, the click falls on no rest and rounds
    // to the bar's end. It still takes the rest rather than adding a fifth
    // beat, and so does every click after it.
    for _ in 0..3 {
        let entry = session
            .entry(spot(1.5), None, quarter(), EntryMode::Overwrite)
            .expect("the point is on the staff");
        assert_eq!(entry.onset, beats(3, 4));
        session.apply(entry.commands).expect("the batch applies");
        assert_eq!(voice_events(&session, 0, 0).len(), 4);
        assert_eq!(voice_length(&session, 0, 0), beats(1, 1));
    }
}

#[test]
fn a_value_too_long_for_what_is_left_of_the_bar_takes_nothing() {
    let font = font_or_skip!();
    let session = opened(
        scored(vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            rest_of(NoteValue::Quarter),
        ]]),
        font,
    );
    let half = Event::Chord(Chord::single(
        Pitch::new(Step::B, 0, 4),
        Duration::new(NoteValue::Half),
    ));
    // On the rest a half note runs past the bar.
    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: beats(3, 4),
        after: beats(1, 1),
        across: 0.0,
    };
    assert_eq!(session.entry(spot, None, half, EntryMode::Overwrite), None);
}

#[test]
fn a_long_note_entered_on_a_rest_writes_over_the_note_after_it() {
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![vec![
            quarter_at(Step::C),
            rest_of(NoteValue::Quarter),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ]]),
        font,
    );
    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: beats(1, 4),
        after: beats(1, 2),
        across: 0.0,
    };
    let half = Event::Chord(Chord::single(
        Pitch::new(Step::B, 0, 4),
        Duration::new(NoteValue::Half),
    ));
    let entry = session
        .entry(spot, None, half, EntryMode::Overwrite)
        .expect("on the staff");
    session.apply(entry.commands).expect("the batch applies");
    assert_eq!(
        written(&session, 0, 0),
        vec![
            Duration::new(NoteValue::Quarter),
            Duration::new(NoteValue::Half),
            Duration::new(NoteValue::Quarter),
        ]
    );
}

#[test]
fn a_short_note_on_a_long_one_leaves_rests_for_the_rest_of_it() {
    let font = font_or_skip!();
    let half = |step| {
        Event::Chord(Chord::single(
            Pitch::new(step, 0, 4),
            Duration::new(NoteValue::Half),
        ))
    };
    let mut session = opened(scored(vec![vec![half(Step::C), half(Step::E)]]), font);
    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: Beats::default(),
        after: beats(1, 2),
        across: 0.0,
    };
    let entry = session
        .entry(spot, None, quarter(), EntryMode::Overwrite)
        .expect("on the staff");
    session.apply(entry.commands).expect("the batch applies");
    let events = voice_events(&session, 0, 0);
    assert!(matches!(events[0], Event::Chord(_)));
    assert!(matches!(events[1], Event::Rest(_)));
    assert_eq!(voice_length(&session, 0, 0), beats(1, 1));
}

#[test]
fn a_rest_carrying_a_clef_change_after_the_entered_note_stays() {
    let font = font_or_skip!();
    let mut change = rest_of(NoteValue::Quarter);
    *change.clef_change_mut() = Some(Clef::BASS);
    let mut session = opened(
        scored(vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            change,
            quarter_at(Step::F),
        ]]),
        font,
    );
    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: beats(1, 4),
        after: beats(1, 2),
        across: 0.0,
    };
    let entry = session
        .entry(spot, None, quarter(), EntryMode::Overwrite)
        .expect("on the staff");
    session.apply(entry.commands).expect("the batch applies");
    let events = voice_events(&session, 0, 0);
    assert_eq!(
        events[1].clef_change(),
        None,
        "the change did not move earlier"
    );
    assert_eq!(events[2].clef_change(), Some(Clef::BASS));
}

#[test]
fn entry_mode_insert_is_not_overwrite() {
    // On the second beat of `C D r r`, overwrite takes D's place and the rests
    // after it, where insert moves D on into the rests.
    let bar = || {
        scored(vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Quarter),
        ]])
    };
    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: beats(1, 4),
        after: beats(1, 2),
        across: 0.0,
    };
    let mut kinds = Vec::new();
    for mode in [EntryMode::Overwrite, EntryMode::Insert] {
        let font = font_or_skip!();
        let mut session = opened(bar(), font);
        let entry = session
            .entry(spot, None, quarter(), mode)
            .expect("both modes take a note on the second beat");
        session.apply(entry.commands).expect("the batch applies");
        kinds.push(
            voice_events(&session, 0, 0)
                .iter()
                .map(|event| (matches!(event, Event::Rest(_)), event.duration()))
                .collect::<Vec<_>>(),
        );
    }
    let (chord, rest) = (false, true);
    let (quarter, half) = (
        Duration::new(NoteValue::Quarter),
        Duration::new(NoteValue::Half),
    );
    assert_eq!(
        kinds[0],
        vec![(chord, quarter), (chord, quarter), (rest, half)],
        "overwrite"
    );
    assert_eq!(
        kinds[1],
        vec![
            (chord, quarter),
            (chord, quarter),
            (chord, quarter),
            (rest, quarter)
        ],
        "insert"
    );
}

#[test]
fn a_spot_naming_no_staff_takes_nothing() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    let mut spot = spot_of(
        &session,
        session.layout().pages[0].systems[0].staves[0].measures[0].columns[0].x,
        session.layout().pages[0].systems[0].staves[0].top,
    );
    spot.part = 9;

    assert_eq!(
        session.entry(spot, None, quarter(), EntryMode::Overwrite),
        None
    );
}

/// The chord a note belongs to, which is what an insertion names rather than
/// the note itself.
fn chord_of(session: &Session, note: Id) -> Id {
    let Some(otofu_model::Located::Note { event, .. }) = session.locate(note) else {
        panic!("that id should name a note");
    };
    match &session.score().parts[event.part].staves[event.staff].measures[event.measure].voices
        [event.voice]
        .events[event.event]
    {
        Event::Chord(chord) => chord.id,
        Event::Rest(rest) => rest.id,
    }
}

/// A text font from the asset directory, if there is one there.
///
/// Text fonts are not shipped, so a machine that has run `fetch-assets.sh` has
/// them and one that has not does not.
fn text_font() -> Option<TextFont> {
    let assets = otofu_font::assets_dir()?;
    otofu_font::text_fonts_in(&assets)
        .into_iter()
        .find(|font| !font.is_italic() && !font.is_bold() && font.family() != "Bravura")
}

/// Two notes under two long words, which is a measure whose width is decided
/// by the text rather than by the music: neighbouring syllables have to stand
/// clear of each other, so how wide they set is how wide the bar gets. A bar
/// of rest comes first, on a system of its own, so the sung bar ends the score
/// on a final system nothing stretches.
fn sung() -> Score {
    otofu_musicxml::parse_score(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Music</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes>
        <divisions>1</divisions>
        <time><beats>2</beats><beat-type>4</beat-type></time>
        <clef><sign>G</sign><line>2</line></clef>
      </attributes>
      <note><rest measure="yes"/><duration>2</duration><voice>1</voice></note>
    </measure>
    <measure number="2">
      <print new-system="yes"/>
      <note>
        <pitch><step>C</step><octave>4</octave></pitch>
        <duration>1</duration><voice>1</voice><type>quarter</type>
        <lyric><syllabic>single</syllabic><text>incomprehensibility</text></lyric>
      </note>
      <note>
        <pitch><step>D</step><octave>4</octave></pitch>
        <duration>1</duration><voice>1</voice><type>quarter</type>
        <lyric><syllabic>single</syllabic><text>incomprehensibility</text></lyric>
      </note>
    </measure>
  </part>
</score-partwise>"#,
    )
    .expect("the score should be readable")
}

/// A session measures text with whatever it was opened with, and what that
/// answers reaches the page.
///
/// `NominalText` gives every character half its cap height. A real face is
/// wider than that once the width is put in cap heights, since a capital
/// stands at about two thirds of an em. So the bar sets wider, and the staff
/// lines of a final system nothing stretches reach further right.
#[test]
fn text_is_measured_by_the_font_the_session_was_opened_with() {
    let font = font_or_skip!();
    let Some(text) = text_font() else {
        eprintln!("skipping: no text font assets; run scripts/fetch-assets.sh");
        return;
    };
    let mut library = FontLibrary::new();
    library.insert_text(text);

    // Pinned to pooled clearance: per-staff clearance clears the lyric line
    // on its own, which absorbs the gap this fixture measures between a
    // real face's text width and the nominal guess.
    let mut options = EngraveOptions::default();
    options.spacing.clearance = Clearance::AllStaves;
    // The rest bar has to stand on a system of its own whatever the notes
    // cost, or the sung bar would not end the score on a final system.
    options.system.breaks = SystemBreaks::Written;

    let guessed = Session::open(
        Document::new(sung(), options.clone()),
        font,
        Box::new(NominalText),
    );
    let measured = Session::open(
        Document::new(sung(), options),
        font_or_skip!(),
        Box::new(library),
    );

    assert!(
        right_edge(&measured) > right_edge(&guessed) + 1.0,
        "a real face sets the syllables wider than the guess: {} against {}",
        right_edge(&measured),
        right_edge(&guessed)
    );
}

/// How far right the lowest staff line on the first page reaches: the last
/// system's, where a score ends on a system nothing stretches.
fn right_edge(session: &Session) -> f32 {
    let page = session
        .draw(0)
        .expect("a score engraves to at least one page");
    let horizontal: Vec<&otofu_drawlist::Line> = page
        .items
        .iter()
        .filter_map(|item| match &item.draw {
            otofu_drawlist::DrawItem::Line(line) if line.from.y == line.to.y => Some(line),
            _ => None,
        })
        .collect();
    let lowest = horizontal
        .iter()
        .map(|line| line.from.y)
        .fold(f32::MIN, f32::max);
    horizontal
        .iter()
        .filter(|line| line.from.y == lowest)
        .map(|line| line.from.x.max(line.to.x))
        .fold(f32::MIN, f32::max)
}

/// `event` with one eighth grace of each step before it, in playing order.
fn graced(mut event: Event, steps: &[Step]) -> Event {
    let Event::Chord(chord) = &mut event else {
        panic!("only a chord takes graces")
    };
    for &step in steps {
        chord
            .graces
            .push(Grace::single(Pitch::new(step, 0, 4), NoteValue::Eighth));
    }
    event
}

/// The graces of the chord at a position.
fn graces_at(score: &Score, staff: usize, measure: usize, index: usize) -> &[Grace] {
    match &score.parts[0].staves[staff].measures[measure].voices[0].events[index] {
        Event::Chord(chord) => &chord.graces,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

/// `from` and everything one direction leads to from it, in order.
fn walked(session: &Session, from: Id, toward: Toward) -> Vec<Id> {
    std::iter::successors(Some(from), |&id| session.adjacent(id, toward)).collect()
}

#[test]
fn next_and_previous_step_onto_graces_and_over_spacers() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            graced(quarter_at(Step::D), &[Step::B, Step::A]),
            Event::Rest(Rest::spacer(Duration::new(NoteValue::Quarter))),
            quarter_at(Step::E),
        ],
        vec![quarter_at(Step::F), quarter_at(Step::G)],
    ]);

    let c = note_id_at(&score, 0, 0, 0, 0);
    let [first, second] = [0, 1].map(|grace| graces_at(&score, 0, 0, 1)[grace].notes[0].id);
    let d = note_id_at(&score, 0, 0, 1, 0);
    let e = note_id_at(&score, 0, 0, 3, 0);
    let f = note_id_at(&score, 1, 0, 0, 0);
    let g = note_id_at(&score, 1, 0, 1, 0);

    let session = opened(score, font);

    let mut order = vec![c, first, second, d, e, f, g];
    assert_eq!(walked(&session, c, Toward::Next), order);
    order.reverse();
    assert_eq!(walked(&session, g, Toward::Previous), order);
}

#[test]
fn arrow_goes_through_a_run_over_a_barline() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![quarter_at(Step::C), quarter_at(Step::D)],
        vec![
            graced(quarter_at(Step::E), &[Step::F, Step::G]),
            quarter_at(Step::A),
        ],
    ]);

    let d = note_id_at(&score, 0, 0, 1, 0);
    let graces = graces_at(&score, 0, 1, 0);
    let [first, second] = [0, 1].map(|grace| graces[grace].notes[0].id);
    let group = graces[0].id;
    let e = note_id_at(&score, 1, 0, 0, 0);
    let chord = event_id(&score, 1, 0, 0);

    let session = opened(score, font);

    assert_eq!(session.adjacent(d, Toward::Next), Some(first));
    assert_eq!(session.adjacent(first, Toward::Next), Some(second));
    assert_eq!(session.adjacent(second, Toward::Next), Some(e));
    assert_eq!(session.adjacent(e, Toward::Previous), Some(second));
    assert_eq!(session.adjacent(second, Toward::Previous), Some(first));
    assert_eq!(session.adjacent(first, Toward::Previous), Some(d));

    // A stem names the group, and a whole chord starts past its graces.
    assert_eq!(session.adjacent(group, Toward::Next), Some(second));
    assert_eq!(session.adjacent(group, Toward::Previous), Some(d));
    assert_eq!(session.adjacent(chord, Toward::Previous), Some(second));
}

#[test]
fn arrow_up_and_down_moves_within_a_grace_chord() {
    let font = font_or_skip!();
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        measures: 1,
        ..Blank::default()
    });
    // Listed from the top, so that the order comes from the staff positions.
    let grace_chord = |mut event: Event, octave: i8| {
        if let Event::Chord(chord) = &mut event {
            let mut grace = Grace::single(Pitch::new(Step::G, 0, octave), NoteValue::Eighth);
            grace.notes.push(Note::new(Pitch::new(Step::E, 0, octave)));
            chord.graces.push(grace);
        }
        event
    };
    score.parts[0].staves[0].measures[0].voices[0].events =
        vec![quarter_at(Step::C), grace_chord(quarter_at(Step::D), 4)];
    let low = |step| {
        Event::Chord(Chord::single(
            Pitch::new(step, 0, 3),
            Duration::new(NoteValue::Quarter),
        ))
    };
    score.parts[0].staves[1].measures[0].voices[0].events =
        vec![low(Step::C), grace_chord(low(Step::D), 3)];
    score.assign_ids();

    let pair = |staff: usize| {
        let grace = &graces_at(&score, staff, 0, 1)[0];
        (grace.id, grace.notes[0].id, grace.notes[1].id)
    };
    let (group, top, bottom) = pair(0);
    let (_, lower_top, lower_bottom) = pair(1);
    let upper_note = note_id_at(&score, 0, 0, 1, 0);
    let lower_note = match &score.parts[0].staves[1].measures[0].voices[0].events[1] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!("a chord was just built"),
    };

    let session = opened(score, font);

    assert_eq!(session.adjacent(top, Toward::Down), Some(bottom));
    assert_eq!(session.adjacent(bottom, Toward::Up), Some(top));
    assert_eq!(
        session.adjacent(group, Toward::Down),
        Some(bottom),
        "a whole grace chord moves as its highest note"
    );
    assert_eq!(session.adjacent(top, Toward::Up), None);
    assert_eq!(session.adjacent(bottom, Toward::Down), Some(lower_note));
    assert_eq!(session.adjacent(lower_top, Toward::Up), Some(upper_note));
    assert_eq!(session.adjacent(lower_bottom, Toward::Down), None);
}

#[test]
fn arrow_to_a_bar_lands_on_its_note() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![graced(quarter_at(Step::C), &[Step::B])],
        vec![graced(quarter_at(Step::E), &[Step::F, Step::G])],
        vec![quarter_at(Step::A)],
    ]);

    let c = note_id_at(&score, 0, 0, 0, 0);
    let before_c = graces_at(&score, 0, 0, 0)[0].notes[0].id;
    let e = note_id_at(&score, 1, 0, 0, 0);
    let before_e = graces_at(&score, 0, 1, 0)[1].notes[0].id;
    let a = note_id_at(&score, 2, 0, 0, 0);

    let session = opened(score, font);

    assert_eq!(session.adjacent(c, Toward::NextMeasure), Some(e));
    assert_eq!(session.adjacent(before_c, Toward::NextMeasure), Some(e));
    assert_eq!(session.adjacent(a, Toward::PreviousMeasure), Some(e));
    assert_eq!(session.adjacent(before_e, Toward::PreviousMeasure), Some(c));
}

#[test]
fn a_chord_answers_its_highest_note_and_up_down_walk_it_within() {
    let font = font_or_skip!();
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    chord.notes.push(Note::new(Pitch::new(Step::G, 0, 4)));
    let score = scored(vec![vec![quarter_at(Step::B), Event::Chord(chord)]]);

    let anchor = note_id_at(&score, 0, 0, 0, 0);
    let c = note_id_at(&score, 0, 0, 1, 0);
    let e = note_id_at(&score, 0, 0, 1, 1);
    let g = note_id_at(&score, 0, 0, 1, 2);

    let session = opened(score, font);

    assert_eq!(
        session.adjacent(anchor, Toward::Next),
        Some(g),
        "a chord answers its highest note"
    );
    assert_eq!(session.adjacent(g, Toward::Down), Some(e));
    assert_eq!(session.adjacent(e, Toward::Down), Some(c));
    assert_eq!(
        session.adjacent(c, Toward::Down),
        None,
        "the lowest note of the chord, on a score with one staff"
    );
    assert_eq!(session.adjacent(c, Toward::Up), Some(e));
    assert_eq!(session.adjacent(e, Toward::Up), Some(g));
    assert_eq!(
        session.adjacent(g, Toward::Up),
        None,
        "the highest note of the chord, on a score with one staff"
    );
}

#[test]
fn up_and_down_cross_staves_on_a_grand_staff() {
    let font = font_or_skip!();
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        measures: 1,
        ..Blank::default()
    });
    score.parts[0].staves[0].measures[0].voices[0].events =
        vec![quarter_at(Step::C), quarter_at(Step::D)];
    score.parts[0].staves[1].measures[0].voices[0].events = vec![Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 3),
        Duration::new(NoteValue::Half),
    ))];
    score.assign_ids();

    // The bass half note starts under the treble's first quarter and is still
    // sounding under its second.
    let treble_first = note_id_at(&score, 0, 0, 0, 0);
    let treble_second = note_id_at(&score, 0, 0, 1, 0);
    let bass_note = match &score.parts[0].staves[1].measures[0].voices[0].events[0] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!("a chord was just built"),
    };

    let session = opened(score, font);

    assert_eq!(
        session.adjacent(treble_second, Toward::Down),
        Some(bass_note),
        "the bass note started earlier and is still sounding at the treble note's onset"
    );
    assert_eq!(
        session.adjacent(bass_note, Toward::Up),
        Some(treble_first),
        "back on the staff above, at the bass note's own onset"
    );
    assert_eq!(
        session.adjacent(bass_note, Toward::Down),
        None,
        "no staff below the bottom one"
    );
    assert_eq!(
        session.adjacent(treble_first, Toward::Up),
        None,
        "no staff above the top one"
    );
}

#[test]
fn crossing_to_a_staff_with_no_voice_one_lands_on_its_lowest_voice_sounding_there() {
    let font = font_or_skip!();
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        measures: 1,
        ..Blank::default()
    });
    score.parts[0].staves[0].measures[0].voices[0].events =
        vec![quarter_at(Step::C), quarter_at(Step::D)];
    // As MusicXML numbers a piano's lower staff, and listed out of order.
    let voice = |number, events| Voice { number, events };
    score.parts[0].staves[1].measures[0].voices = vec![
        voice(6, vec![quarter_at(Step::E), quarter_at(Step::F)]),
        voice(5, vec![quarter_at(Step::G)]),
    ];
    score.assign_ids();
    let treble = [0, 1].map(|event| note_id_at(&score, 0, 0, event, 0));
    let bass = |voice: usize, event: usize| match &score.parts[0].staves[1].measures[0].voices
        [voice]
        .events[event]
    {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!("a chord was just built"),
    };
    let (fifth, sixth) = (bass(1, 0), bass(0, 1));

    let session = opened(score, font);

    assert_eq!(session.adjacent(treble[0], Toward::Down), Some(fifth));
    // Voice 5 has ended by then.
    assert_eq!(session.adjacent(treble[1], Toward::Down), Some(sixth));
    assert_eq!(session.adjacent(fifth, Toward::Up), Some(treble[0]));
}

#[test]
fn next_measure_and_previous_measure_land_on_the_first_event() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![quarter_at(Step::C), quarter_at(Step::D)],
        vec![quarter_at(Step::E), quarter_at(Step::F)],
    ]);

    let c = note_id_at(&score, 0, 0, 0, 0);
    let d = note_id_at(&score, 0, 0, 1, 0);
    let e = note_id_at(&score, 1, 0, 0, 0);

    let session = opened(score, font);

    assert_eq!(
        session.adjacent(d, Toward::NextMeasure),
        Some(e),
        "the first event of the next measure, not wherever d itself sits"
    );
    assert_eq!(
        session.adjacent(e, Toward::PreviousMeasure),
        Some(c),
        "the first event of the previous measure"
    );
    assert_eq!(
        session.adjacent(c, Toward::PreviousMeasure),
        None,
        "there is no measure before the first"
    );
    assert_eq!(
        session.adjacent(e, Toward::NextMeasure),
        None,
        "there is no measure after the last"
    );
}

#[test]
fn previous_measure_in_the_first_bar_goes_to_its_start() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        graced(quarter_at(Step::C), &[Step::B]),
        quarter_at(Step::D),
        quarter_at(Step::E),
    ]]);

    let c = note_id_at(&score, 0, 0, 0, 0);
    let before_c = graces_at(&score, 0, 0, 0)[0].notes[0].id;
    let e = note_id_at(&score, 0, 0, 2, 0);

    let session = opened(score, font);

    assert_eq!(session.adjacent(e, Toward::PreviousMeasure), Some(c));
    assert_eq!(session.adjacent(c, Toward::PreviousMeasure), None);
    // A grace note of the first chord is at the start already.
    assert_eq!(session.adjacent(before_c, Toward::PreviousMeasure), None);
}

#[test]
fn next_in_voice_two_continues_into_voice_two_or_falls_back_to_voice_one() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        vec![quarter_at(Step::C)],
        vec![quarter_at(Step::D)],
        // No voice 2 in the last bar, so voice 2 falls back to voice 1.
        vec![quarter_at(Step::E)],
    ]);

    let mut second_bar0 = Voice::new(2);
    second_bar0.events = vec![quarter_at(Step::G), quarter_at(Step::A)];
    score.parts[0].staves[0].measures[0]
        .voices
        .push(second_bar0);

    let mut second_bar1 = Voice::new(2);
    second_bar1.events = vec![quarter_at(Step::B)];
    score.parts[0].staves[0].measures[1]
        .voices
        .push(second_bar1);

    score.assign_ids();

    let last_of_voice2_bar0 = note_id_at(&score, 0, 1, 1, 0);
    let voice2_bar1_first = note_id_at(&score, 1, 1, 0, 0);
    let voice1_bar2_first = note_id_at(&score, 2, 0, 0, 0);

    let session = opened(score, font);

    assert_eq!(
        session.adjacent(last_of_voice2_bar0, Toward::Next),
        Some(voice2_bar1_first),
        "continues into voice 2 of the next bar"
    );
    assert_eq!(
        session.adjacent(voice2_bar1_first, Toward::Next),
        Some(voice1_bar2_first),
        "falls back to voice 1 where the next bar has none of that number"
    );
}

/// A score with one treble staff, one bar for each entry, holding whatever
/// events it is given rather than the blank bar `Score::blank` would fill in.
fn scored(bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        measures: bars.len().max(1) as u32,
        ..Blank::default()
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

/// `scored`, with the clef, key and time signature chosen rather than the
/// treble, C major, four-four `Blank::default` gives.
fn scored_full(clefs: Vec<Clef>, key: Key, time: TimeSignature, bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs,
        key,
        time,
        measures: bars.len().max(1) as u32,
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

/// A plain quarter-note chord, which is what most of these delete.
fn quarter_at(step: Step) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(step, 0, 4),
        Duration::new(NoteValue::Quarter),
    ))
}

fn rest_of(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

/// `event` with a dynamic appended to whatever it already carries.
fn directed(mut event: Event, dynamic: &str) -> Event {
    event.directions_mut().push(Direction {
        kind: DirectionKind::Dynamic(dynamic.to_owned()),
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    event
}

/// `event` with a plain C-major chord name appended, at the given offset from
/// its onset.
fn harmonized(mut event: Event, offset: Beats) -> Event {
    event.directions_mut().push(Direction {
        kind: DirectionKind::Harmony(Harmony {
            root: HarmonyNote {
                step: Step::C,
                alter: 0,
            },
            kind: ChordKind::Major,
            text: None,
            bass: None,
            degrees: Vec::new(),
        }),
        placement: None,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    });
    event
}

/// The id of the chord or rest at a position, for naming what to delete.
fn event_id(score: &Score, measure: usize, voice: usize, index: usize) -> Id {
    match &score.parts[0].staves[0].measures[measure].voices[voice].events[index] {
        Event::Chord(chord) => chord.id,
        Event::Rest(rest) => rest.id,
    }
}

/// The id of one note of a chord at a position.
fn note_id_at(score: &Score, measure: usize, voice: usize, index: usize, note: usize) -> Id {
    match &score.parts[0].staves[0].measures[measure].voices[voice].events[index] {
        Event::Chord(chord) => chord.notes[note].id,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn voice_events(session: &Session, measure: usize, voice: usize) -> &Vec<Event> {
    &session.score().parts[0].staves[0].measures[measure].voices[voice].events
}

/// Every id a score answers to: every event's, in performance order across
/// every voice, measure, staff and part, and every spanner's, as a set since
/// a curve's own order is not meaningful.
///
/// `Score`'s `PartialEq` treats the same music as equal whatever ids it
/// happens to carry (see `eq_ignoring_id` in `otofu_model::score`), which is
/// right for comparing two scores but wrong for checking that an undo put
/// back the very things a deletion removed rather than lookalikes with new
/// ids — a deletion that reinserts through a `RemoveEvent`'s inverse should
/// never need to, but a bug that quietly rebuilt instead of reusing would
/// pass every check that only asks whether the music reads the same.
fn identity(score: &Score) -> (Vec<Id>, BTreeSet<Id>) {
    let mut event_ids = Vec::new();
    let mut spanner_ids = BTreeSet::new();
    for part in &score.parts {
        spanner_ids.extend(part.spanners.iter().map(|spanner| spanner.id));
        for staff in &part.staves {
            for measure in &staff.measures {
                for voice in &measure.voices {
                    for event in &voice.events {
                        event_ids.extend(event.ids());
                    }
                }
            }
        }
    }
    (event_ids, spanner_ids)
}

/// Checks that an undo restored not just the same music but the same things:
/// every event, note, grace and spanner keeping the id it had before.
fn assert_restored(after: &Score, before: &Score) {
    assert_eq!(after, before, "the music differs");
    assert_eq!(identity(after), identity(before), "the ids drifted");
}

#[test]
fn deleting_a_middle_quarter_slides_later_notes_left() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]]);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font);

    let commands = session.deletion(&[target]).expect("a chord is deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 4);
    assert!(matches!(events[0], Event::Chord(_)));
    assert!(matches!(events[1], Event::Chord(_)), "E slid left");
    assert!(matches!(events[2], Event::Chord(_)), "F slid left");
    assert_eq!(events[3].duration(), Duration::new(NoteValue::Quarter));
    assert!(matches!(events[3], Event::Rest(_)));
    let time = TimeSignature::new(4, 4);
    assert_eq!(
        events.iter().map(|e| e.whole_notes(&time)).sum::<Beats>(),
        Beats::from_integer(1),
        "the bar kept its length"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn deleting_a_note_leaves_no_beam_marker_without_its_group() {
    let _ = font_or_skip!();
    use otofu_model::BeamAction::{Begin, Continue, End};
    // C D E F, beamed as one group by hand, in free time and in four-four.
    let beamed = |free: bool, marks: [Option<BeamAction>; 4]| {
        let mut score = scored(vec![
            [Step::C, Step::D, Step::E, Step::F]
                .map(quarter_at)
                .into_iter()
                .zip(marks)
                .map(|(mut event, mark)| {
                    if let (Event::Chord(chord), Some(mark)) = (&mut event, mark) {
                        chord.beams = vec![mark];
                    }
                    event
                })
                .collect(),
        ]);
        if free {
            score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
        }
        score
    };
    let deleting = |score: Score, indices: &[usize]| {
        let before = score.clone();
        let targets: Vec<Id> = indices
            .iter()
            .map(|&index| event_id(&score, 0, 0, index))
            .collect();
        let mut session = opened(score, font().expect("checked above"));
        let commands = session
            .deletion(&targets)
            .expect("the chords are deletable");
        session.apply(commands).expect("the batch applies");
        let marks: Vec<Option<BeamAction>> = voice_events(&session, 0, 0)
            .iter()
            .map(|event| match event {
                Event::Chord(chord) => chord.beams.first().copied(),
                Event::Rest(_) => None,
            })
            .collect();
        session.undo().expect("undoable");
        assert_restored(session.score(), &before);
        marks
    };
    let whole = [Some(Begin), Some(Continue), Some(Continue), Some(End)];

    // The end of a group goes: the one before it closes it.
    assert_eq!(
        deleting(beamed(true, whole), &[3]),
        [Some(Begin), Some(Continue), Some(End)]
    );
    // The start goes: the next one opens it.
    assert_eq!(
        deleting(beamed(true, whole), &[0]),
        [Some(Begin), Some(Continue), Some(End)]
    );
    // All but the last go: a note alone is no group.
    assert_eq!(deleting(beamed(true, whole), &[0, 1, 2]), [None]);
    // Taking out the middle leaves the group whole, and so changes nothing.
    assert_eq!(
        deleting(beamed(true, whole), &[1, 2]),
        [Some(Begin), Some(End)]
    );
    // Written beams are repaired in a bar with a metre too, where the rest
    // that refills the bar follows the notes.
    let pairs = [Some(Begin), Some(End), Some(Begin), Some(End)];
    assert_eq!(
        deleting(beamed(false, pairs), &[1]),
        [None, Some(Begin), Some(End), None]
    );

    // A note whose marker changes keeps no deeper beam level, which would
    // pair it with a neighbour it no longer has; one left alone has no beams.
    let mut score = beamed(true, whole);
    for (event, beams) in score.parts[0].staves[0].measures[0].voices[0]
        .events
        .iter_mut()
        .zip([[Begin, Begin], [Continue, End], [End, End], [End, End]])
    {
        if let Event::Chord(chord) = event {
            chord.beams = beams.to_vec();
        }
    }
    let targets = [event_id(&score, 0, 0, 2), event_id(&score, 0, 0, 3)];
    let mut session = opened(score, font().expect("checked above"));
    let commands = session
        .deletion(&targets)
        .expect("the chords are deletable");
    session.apply(commands).expect("the batch applies");
    let beams: Vec<Vec<BeamAction>> = voice_events(&session, 0, 0)
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.beams.clone(),
            Event::Rest(_) => Vec::new(),
        })
        .collect();
    assert_eq!(beams, [vec![Begin, Begin], vec![End]]);
}

#[test]
fn deleting_a_note_keeps_the_last_written_beam_of_a_bar_with_a_metre() {
    let _ = font_or_skip!();
    use otofu_model::BeamAction::{Begin, End};
    // A vocal line: one syllable pair beamed, the rest written flagged.
    let time = TimeSignature::new(2, 4);
    let eighth = |step: Step, beams: Vec<BeamAction>| {
        let mut chord = Chord::single(Pitch::new(step, 0, 4), Duration::new(NoteValue::Eighth));
        chord.beams = beams;
        Event::Chord(chord)
    };
    let score = scored_full(
        vec![Clef::TREBLE],
        Key::Fifths(0),
        time.clone(),
        vec![vec![
            eighth(Step::C, vec![Begin]),
            eighth(Step::D, vec![End]),
            eighth(Step::E, Vec::new()),
            eighth(Step::F, Vec::new()),
        ]],
    );
    let first = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font().expect("checked above"));
    let commands = session.deletion(&[first]).expect("the chord is deletable");
    session.apply(commands).expect("the batch applies");

    // The leftover End is what keeps the bar in written grouping; mending it
    // away would have the engraver beam the flagged eighths by the metre.
    let voice = &session.score().parts[0].staves[0].measures[0].voices[0];
    assert!(
        voice
            .events
            .iter()
            .any(|event| matches!(event, Event::Chord(chord) if !chord.beams.is_empty()))
    );
    assert!(otofu_engrave::beam::groups(voice, &time).is_empty());
}

#[test]
fn deleting_one_note_of_a_chord_removes_only_that_note() {
    let font = font_or_skip!();
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    let score = scored(vec![vec![Event::Chord(chord), quarter_at(Step::G)]]);
    let before = score.clone();
    let chord_id = event_id(&score, 0, 0, 0);
    let target = note_id_at(&score, 0, 0, 0, 1);
    let mut session = opened(score, font);

    let commands = session.deletion(&[target]).expect("a note is deletable");
    assert_eq!(
        commands,
        vec![Command::RemoveNote { id: target }],
        "nothing slides for a note taken out of a chord"
    );
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 2, "nothing slid");
    let Event::Chord(remaining) = &events[0] else {
        panic!("still a chord")
    };
    assert_eq!(remaining.id, chord_id, "the chord kept its id");
    assert_eq!(remaining.notes.len(), 1);
    assert_eq!(remaining.notes[0].pitch(), Some(Pitch::new(Step::C, 0, 4)));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn deleting_every_note_of_a_chord_deletes_the_chord() {
    let font = font_or_skip!();
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    let score = scored(vec![vec![
        Event::Chord(chord),
        quarter_at(Step::G),
        rest_of(NoteValue::Half),
    ]]);
    let before = score.clone();
    let chord_id = event_id(&score, 0, 0, 0);
    let notes = [
        note_id_at(&score, 0, 0, 0, 0),
        note_id_at(&score, 0, 0, 0, 1),
    ];
    let mut session = opened(score, font);

    let commands = session.deletion(&notes).expect("both notes are deletable");
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::RemoveEvent { id } if *id == chord_id)),
        "every note gone is the chord gone, not two RemoveNotes"
    );
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 3);
    let Event::Chord(g) = &events[0] else {
        panic!("G survives, first now")
    };
    assert_eq!(g.notes[0].pitch(), Some(Pitch::new(Step::G, 0, 4)));
    assert_eq!(events[1].duration(), Duration::new(NoteValue::Quarter));
    assert_eq!(events[2].duration(), Duration::new(NoteValue::Half));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_tied_note_and_a_slurred_chord_take_their_curve_with_them() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]]);
    let tie_from = note_id_at(&score, 0, 0, 0, 0);
    let tie_to = note_id_at(&score, 0, 0, 1, 0);
    let slur_from = event_id(&score, 0, 0, 2);
    let slur_to = event_id(&score, 0, 0, 3);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, tie_from, tie_to));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, slur_from, slur_to));
    score.assign_ids();
    let before = score.clone();
    let target_tied = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .deletion(&[target_tied, slur_from])
        .expect("the selection is deletable");
    session
        .apply(commands)
        .expect("the batch applies with its curves");

    assert!(
        session.score().parts[0].spanners.is_empty(),
        "both curves went with what they ended on"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
    assert_eq!(
        session.score().parts[0].spanners.len(),
        2,
        "undo brought the curves back too"
    );
}

#[test]
fn deleting_a_trill_line_end_shortens_the_line() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]]);
    let line_from = event_id(&score, 0, 0, 0);
    let line_to = event_id(&score, 0, 0, 3);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::TrillLine, line_from, line_to));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let commands = session
        .deletion(&[line_to])
        .expect("the stop chord is deletable");
    session
        .apply(commands)
        .expect("the batch applies with its line");

    let spanners = &session.score().parts[0].spanners;
    assert_eq!(spanners.len(), 1);
    assert_eq!(
        (spanners[0].from, spanners[0].to),
        (line_from, event_id(session.score(), 0, 0, 2)),
        "the line ends on the last chord it has left"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
    assert_eq!(
        session.score().parts[0].spanners.len(),
        1,
        "undo brought the line back too"
    );
}

#[test]
fn moving_the_first_note_of_a_tie_removes_it_and_undo_restores_it() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::C)]]);
    let tie_from = note_id_at(&score, 0, 0, 0, 0);
    let tie_to = note_id_at(&score, 0, 0, 1, 0);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, tie_from, tie_to));
    score.assign_ids();
    let before = score.clone();
    let tie_id = score.parts[0].spanners[0].id;
    let mut session = opened(score, font);

    let commands = session.moving(&[tie_from], 1).expect("the note is movable");
    assert_eq!(
        commands[0],
        Command::RemoveSpanner { id: tie_id },
        "the broken tie comes first in the batch"
    );
    session.apply(commands).expect("the batch applies");

    assert!(
        session.score().parts[0].spanners.is_empty(),
        "the tie no longer joins two different pitches"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn moving_the_second_note_of_a_tie_removes_it_too() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::C)]]);
    let tie_from = note_id_at(&score, 0, 0, 0, 0);
    let tie_to = note_id_at(&score, 0, 0, 1, 0);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, tie_from, tie_to));
    score.assign_ids();
    let mut session = opened(score, font);

    let commands = session.moving(&[tie_to], 1).expect("the note is movable");
    session.apply(commands).expect("the batch applies");

    assert!(
        session.score().parts[0].spanners.is_empty(),
        "the second end joining a different pitch breaks the tie the same as the first"
    );
}

#[test]
fn moving_both_ends_of_a_tie_together_keeps_it() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::C)]]);
    let tie_from = note_id_at(&score, 0, 0, 0, 0);
    let tie_to = note_id_at(&score, 0, 0, 1, 0);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, tie_from, tie_to));
    score.assign_ids();
    let tie_id = score.parts[0].spanners[0].id;
    let mut session = opened(score, font);

    let commands = session
        .moving(&[tie_from, tie_to], 2)
        .expect("both notes are movable");
    assert!(
        commands
            .iter()
            .all(|command| !matches!(command, Command::RemoveSpanner { .. })),
        "both ends moving the same distance still agree in pitch"
    );
    session.apply(commands).expect("the batch applies");

    assert_eq!(session.score().parts[0].spanners.len(), 1, "the tie stays");
    assert_eq!(session.score().parts[0].spanners[0].id, tie_id);
    assert_eq!(
        session.score().note(tie_from).unwrap().placement,
        NotePlacement::Pitched(Pitch::new(Step::E, 0, 4))
    );
    assert_eq!(
        session.score().note(tie_to).unwrap().placement,
        NotePlacement::Pitched(Pitch::new(Step::E, 0, 4)),
        "both ends land on the same pitch as each other"
    );
}

#[test]
fn a_slur_on_a_moved_note_stays() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]);
    let slur_from = event_id(&score, 0, 0, 0);
    let slur_to = event_id(&score, 0, 0, 1);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, slur_from, slur_to));
    score.assign_ids();
    let slur_id = score.parts[0].spanners[0].id;
    let note = note_id_at(&score, 0, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session.moving(&[note], 1).expect("the note is movable");
    assert!(
        commands
            .iter()
            .all(|command| !matches!(command, Command::RemoveSpanner { .. })),
        "a slur joins chords, not the note that moved"
    );
    session.apply(commands).expect("the batch applies");

    assert_eq!(session.score().parts[0].spanners.len(), 1, "the slur stays");
    assert_eq!(session.score().parts[0].spanners[0].id, slur_id);
}

#[test]
fn moving_by_no_steps_answers_nothing() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::C)]]);
    let note = note_id_at(&score, 0, 0, 0, 0);
    let session = opened(score, font);

    assert_eq!(session.moving(&[note], 0), None);
}

#[test]
fn a_dynamic_on_a_deleted_event_moves_to_the_next_survivor_or_the_refill() {
    let font = font_or_skip!();
    let mut first = quarter_at(Step::C);
    let Event::Chord(chord) = &mut first else {
        unreachable!()
    };
    chord.directions.push(Direction {
        kind: DirectionKind::Dynamic("p".into()),
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    let mut last = quarter_at(Step::F);
    let Event::Chord(chord) = &mut last else {
        unreachable!()
    };
    chord.directions.push(Direction {
        kind: DirectionKind::Dynamic("mf".into()),
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    let score = scored(vec![vec![
        first,
        quarter_at(Step::D),
        quarter_at(Step::E),
        last,
    ]]);
    let before = score.clone();
    let targets = [event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 3)];
    let mut session = opened(score, font);

    let commands = session
        .deletion(&targets)
        .expect("both chords are deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(second) = &events[0] else {
        panic!("D survives, first now")
    };
    assert_eq!(
        second.directions.len(),
        1,
        "the dynamic moved to the next surviving event"
    );
    assert!(matches!(
        &second.directions[0].kind,
        DirectionKind::Dynamic(text) if text == "p"
    ));

    let Event::Rest(refill) = events.last().expect("something refills the bar") else {
        panic!("the refill is a rest")
    };
    assert_eq!(
        refill.directions.len(),
        1,
        "the dynamic on the last event moved to the refill rest"
    );
    assert!(matches!(
        &refill.directions[0].kind,
        DirectionKind::Dynamic(text) if text == "mf"
    ));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_chord_name_moved_by_a_deletion_keeps_its_onset() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        harmonized(quarter_at(Step::D), Beats::default()),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]]);
    let before = score.clone();
    let targets = [event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 1)];
    let mut session = opened(score, font);

    let commands = session
        .deletion(&targets)
        .expect("both chords are deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(survivor) = &events[0] else {
        panic!("E survives, first now")
    };
    assert_eq!(
        survivor.directions.len(),
        1,
        "the chord name moved onto the next survivor"
    );
    assert!(matches!(
        survivor.directions[0].kind,
        DirectionKind::Harmony(_)
    ));
    // E is now the voice's first event, onset zero, so its onset plus the
    // moved offset must equal D's onset before the deletion (one quarter).
    assert_eq!(
        survivor.directions[0].offset,
        beats(1, 4),
        "onset (zero) plus offset must land on D's original onset"
    );

    session.undo().expect("undoable");
    let events = voice_events(&session, 0, 0);
    let Event::Chord(restored) = &events[1] else {
        panic!("D is back")
    };
    assert_eq!(restored.directions.len(), 1, "the chord name is back on D");
    assert!(matches!(
        restored.directions[0].kind,
        DirectionKind::Harmony(_)
    ));
    assert_eq!(
        restored.directions[0].offset,
        Beats::default(),
        "and its offset is undone too"
    );
    assert_restored(session.score(), &before);
}

#[test]
fn a_dynamic_moved_off_a_deleted_event_keeps_its_bar_position() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        directed(quarter_at(Step::D), "p"),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]]);
    let before = score.clone();
    let targets = [event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 1)];
    let mut session = opened(score, font);

    let commands = session
        .deletion(&targets)
        .expect("both chords are deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(survivor) = &events[0] else {
        panic!("E survives, first now")
    };
    assert_eq!(survivor.directions.len(), 1, "the dynamic moved onto E");
    // E is now the voice's first event, onset zero, so its onset plus the
    // moved offset must equal D's onset before the deletion (one quarter).
    assert_eq!(
        survivor.directions[0].offset,
        beats(1, 4),
        "onset (zero) plus offset must land on D's original onset"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_dynamic_under_rests_a_note_replaces_keeps_its_bar_position() {
    let font = font_or_skip!();
    let mut score = imported();
    let mut voice = Voice::new(1);
    for _ in 0..4 {
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    }
    voice.events[2] = directed(voice.events[2].clone(), "f");
    score.parts[0].staves[0].measures[0].voices = vec![voice];
    score.assign_ids();
    let mut session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];

    let spot = spot_of(&session, bar.columns[3].x, staff.top + 2.0);
    let entry = session
        .entry(spot, None, quarter(), EntryMode::Overwrite)
        .expect("the point is on the staff");
    session.apply(entry.commands).expect("the rests give way");

    // The rests give way to a half rest from the bar's start, and the dynamic
    // that sat on the third beat now hangs on it.
    let directions =
        session.score().parts[0].staves[0].measures[0].voices[0].events[0].directions();
    assert_eq!(directions.len(), 1);
    assert_eq!(directions[0].offset, beats(1, 2));
}

#[test]
fn a_chord_replaced_by_a_rest_keeps_its_chord_name() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        harmonized(quarter_at(Step::F), Beats::default()),
    ]]);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 3);
    let mut session = opened(score, font);

    let commands = session.deletion(&[target]).expect("F is deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Rest(refill) = events.last().expect("a refill rest was added") else {
        panic!("the refill is a rest")
    };
    assert_eq!(
        refill.directions.len(),
        1,
        "the chord name moved onto the rest that refills F's slot"
    );
    assert!(matches!(
        refill.directions[0].kind,
        DirectionKind::Harmony(_)
    ));
    assert_eq!(
        refill.directions[0].offset,
        Beats::default(),
        "nothing before F moved, so the rest lands exactly where F was"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn deleting_the_rest_that_ends_a_bar_changes_nothing() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Half),
        )),
        quarter_at(Step::D),
        rest_of(NoteValue::Quarter),
    ]]);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 2);
    let session = opened(score, font);

    // The rest is what refilling the bar would put back.
    if let Some(commands) = session.deletion(&[target]) {
        assert!(commands.is_empty(), "{commands:?}");
    }
    assert_restored(session.score(), &before);
}

#[test]
fn deleting_in_a_bar_in_free_time_shortens_it() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
    ]]);
    score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    let target = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font);

    let commands = session.deletion(&[target]).expect("a chord is deletable");
    session.apply(commands).expect("the batch applies");
    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 2, "no rest refills the bar");
    assert!(events.iter().all(|event| matches!(event, Event::Chord(_))));
}

#[test]
fn trailing_rests_merge_with_the_refill() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Half),
        )),
        quarter_at(Step::D),
        rest_of(NoteValue::Quarter),
    ]]);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font);

    let commands = session.deletion(&[target]).expect("a chord is deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(
        events.len(),
        2,
        "the freed quarter and the trailing quarter rest became one half rest"
    );
    assert!(matches!(events[0], Event::Chord(_)));
    assert_eq!(events[1].duration(), Duration::new(NoteValue::Half));
    assert!(matches!(events[1], Event::Rest(_)));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_tuplet_member_becomes_a_rest_in_place() {
    let font = font_or_skip!();
    let ratio = TupletRatio::new(3, 2);
    let triplet_duration = Duration::new(NoteValue::Eighth).with_tuplet(ratio);

    let mut first = Event::Chord(Chord::single(Pitch::new(Step::C, 0, 4), triplet_duration));
    let Event::Chord(chord) = &mut first else {
        unreachable!()
    };
    chord.tuplet_start = true;
    let middle = Event::Chord(Chord::single(Pitch::new(Step::D, 0, 4), triplet_duration));
    let mut last = Event::Chord(Chord::single(Pitch::new(Step::E, 0, 4), triplet_duration));
    let Event::Chord(chord) = &mut last else {
        unreachable!()
    };
    chord.tuplet_stop = true;

    let score = scored(vec![vec![first, middle, last, rest_of(NoteValue::Half)]]);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font);

    let commands = session
        .deletion(&[target])
        .expect("a tuplet member is deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(
        events.len(),
        4,
        "no sliding: the rest stands where the chord did"
    );
    assert!(matches!(events[0], Event::Chord(_)));
    let Event::Rest(rest) = &events[1] else {
        panic!("the middle became a rest")
    };
    assert_eq!(
        rest.duration, triplet_duration,
        "the tuplet ratio came with it"
    );
    assert!(!rest.tuplet_start && !rest.tuplet_stop);
    assert!(matches!(events[2], Event::Chord(_)));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn an_emptied_second_voice_disappears_and_the_first_becomes_a_whole_bar_rest() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]]);
    let mut second = Voice::new(2);
    second.events.push(quarter_at(Step::G));
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let before = score.clone();

    let mut targets: Vec<Id> = (0..4).map(|index| event_id(&score, 0, 0, index)).collect();
    targets.push(event_id(&score, 0, 1, 0));
    let mut session = opened(score, font);

    let commands = session
        .deletion(&targets)
        .expect("a whole measure is deletable");
    session.apply(commands).expect("the batch applies");

    let measure = &session.score().parts[0].staves[0].measures[0];
    assert_eq!(measure.voices.len(), 1, "the second voice disappeared");
    assert_eq!(measure.voices[0].number, 1);
    assert_eq!(measure.voices[0].events.len(), 1);
    assert_eq!(measure.voices[0].events[0].duration(), Duration::Measure);

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_selection_spanning_two_measures_applies_as_one_batch() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ],
        vec![
            quarter_at(Step::G),
            quarter_at(Step::A),
            quarter_at(Step::B),
            quarter_at(Step::C),
        ],
    ]);
    let before = score.clone();
    let targets = [event_id(&score, 0, 0, 1), event_id(&score, 1, 0, 2)];
    let mut session = opened(score, font);

    let commands = session
        .deletion(&targets)
        .expect("both chords are deletable");
    session
        .apply(commands)
        .expect("one batch reaches across both bars");

    assert!(matches!(
        voice_events(&session, 0, 0).last().unwrap(),
        Event::Rest(_)
    ));
    assert!(matches!(
        voice_events(&session, 1, 0).last().unwrap(),
        Event::Rest(_)
    ));

    session.undo().expect("one undo restores both bars");
    assert_restored(session.score(), &before);
}

#[test]
fn a_whole_measure_rest_in_voice_one_answers_none() {
    let font = font_or_skip!();
    let score = scored(vec![vec![Event::Rest(Rest::new(Duration::Measure))]]);
    let target = event_id(&score, 0, 0, 0);
    let session = opened(score, font);

    assert_eq!(session.deletion(&[target]), None);
}

#[test]
fn a_voice_emptied_by_a_folded_trailing_rest_disappears() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C)]]);
    let mut second = Voice::new(2);
    second.events = vec![
        quarter_at(Step::G),
        quarter_at(Step::A),
        rest_of(NoteValue::Half),
    ];
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let before = score.clone();
    let targets = [event_id(&score, 0, 1, 0), event_id(&score, 0, 1, 1)];
    let mut session = opened(score, font);

    let commands = session
        .deletion(&targets)
        .expect("emptying the second voice is deletable");
    session.apply(commands).expect("the batch applies");

    let measure = &session.score().parts[0].staves[0].measures[0];
    assert_eq!(
        measure.voices.len(),
        1,
        "the trailing half rest folded into the removal, so nothing survived \
         to keep the second voice around"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

/// Three eighths of a triplet: `F` opens the bracket, `A` closes it.
fn triplet_fga() -> (Event, Event, Event) {
    let ratio = TupletRatio::new(3, 2);
    let duration = Duration::new(NoteValue::Eighth).with_tuplet(ratio);
    let mut f = Event::Chord(Chord::single(Pitch::new(Step::F, 0, 4), duration));
    let Event::Chord(chord) = &mut f else {
        unreachable!()
    };
    chord.tuplet_start = true;
    let g = Event::Chord(Chord::single(Pitch::new(Step::G, 0, 4), duration));
    let mut a = Event::Chord(Chord::single(Pitch::new(Step::A, 0, 4), duration));
    let Event::Chord(chord) = &mut a else {
        unreachable!()
    };
    chord.tuplet_stop = true;
    (f, g, a)
}

#[test]
fn selecting_a_whole_voice_including_tuplet_members_refills_it() {
    let font = font_or_skip!();
    let (f, g, a) = triplet_fga();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        f,
        g,
        a,
    ]]);
    let before = score.clone();
    let targets: Vec<Id> = (0..6).map(|index| event_id(&score, 0, 0, index)).collect();
    let mut session = opened(score, font);

    let commands = session
        .deletion(&targets)
        .expect("the whole voice is deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(
        events.len(),
        1,
        "the emptied-voice rule wins over tuplet-in-place: one whole-bar \
         rest, not three tuplet rests and a refill"
    );
    assert_eq!(events[0].duration(), Duration::Measure);

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_second_voice_of_only_selected_tuplet_members_disappears() {
    let font = font_or_skip!();
    let (f, g, a) = triplet_fga();
    let mut score = scored(vec![vec![quarter_at(Step::C)]]);
    let mut second = Voice::new(2);
    second.events = vec![f, g, a];
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let before = score.clone();
    let targets: Vec<Id> = (0..3).map(|index| event_id(&score, 0, 1, index)).collect();
    let mut session = opened(score, font);

    let commands = session
        .deletion(&targets)
        .expect("a voice of only tuplet members is deletable");
    session.apply(commands).expect("the batch applies");

    assert_eq!(
        session.score().parts[0].staves[0].measures[0].voices.len(),
        1,
        "the second voice disappeared rather than becoming three tuplet rests"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn under_free_metre_directions_carry_forward_and_backward() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        directed(quarter_at(Step::D), "p"),
        quarter_at(Step::E),
        directed(quarter_at(Step::F), "q"),
    ]]);
    score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    let before = score.clone();
    let targets = [event_id(&score, 0, 0, 1), event_id(&score, 0, 0, 3)];
    let mut session = opened(score, font);

    let commands = session
        .deletion(&targets)
        .expect("both chords are deletable under Free");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 2, "Free removes without refilling");
    let Event::Chord(c) = &events[0] else {
        panic!("C survives")
    };
    assert!(c.directions.is_empty());
    let Event::Chord(e) = &events[1] else {
        panic!("E survives")
    };
    assert_eq!(
        e.directions
            .iter()
            .map(|direction| &direction.kind)
            .collect::<Vec<_>>(),
        vec![
            &DirectionKind::Dynamic("p".into()),
            &DirectionKind::Dynamic("q".into()),
        ],
        "the dynamic before E carried forward onto it, and the one after E \
         with nothing later than it carried back onto it"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn deleting_a_grace_note_takes_its_tie_with_it() {
    let font = font_or_skip!();
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord
        .graces
        .push(Grace::single(Pitch::new(Step::B, 0, 4), NoteValue::Eighth));
    let mut score = scored(vec![vec![Event::Chord(chord), quarter_at(Step::D)]]);
    let grace_note = match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => chord.graces[0].notes[0].id,
        Event::Rest(_) => unreachable!(),
    };
    let target_note = note_id_at(&score, 0, 0, 1, 0);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, grace_note, target_note));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let commands = session
        .deletion(&[grace_note])
        .expect("a grace note is deletable");
    session.apply(commands).expect("the batch applies");

    let Event::Chord(chord) = &voice_events(&session, 0, 0)[0] else {
        panic!("still a chord")
    };
    assert!(chord.graces.is_empty(), "the emptied group went with it");
    assert!(
        session.score().parts[0].spanners.is_empty(),
        "the tie went with the grace note it ended on"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn selecting_a_chords_note_and_its_own_id_together_removes_only_the_chord() {
    let font = font_or_skip!();
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    let score = scored(vec![vec![Event::Chord(chord), quarter_at(Step::G)]]);
    let before = score.clone();
    let chord_id = event_id(&score, 0, 0, 0);
    let a_note = note_id_at(&score, 0, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .deletion(&[chord_id, a_note])
        .expect("the chord is deletable");
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, Command::RemoveNote { .. })),
        "the redundant note selection did not add a RemoveNote: {commands:?}"
    );
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::RemoveEvent { id } if *id == chord_id)),
        "the chord itself was removed: {commands:?}"
    );
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert!(
        !events.iter().any(|event| event.id() == chord_id),
        "the chord is gone"
    );
    let Event::Chord(g) = &events[0] else {
        panic!("G survives, first now")
    };
    assert_eq!(g.notes[0].pitch(), Some(Pitch::new(Step::G, 0, 4)));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_direction_carried_onto_a_replaced_tuplet_member() {
    let font = font_or_skip!();
    let (f, g, a) = triplet_fga();
    let score = scored(vec![vec![directed(quarter_at(Step::C), "p"), f, g, a]]);
    let before = score.clone();
    let targets = [event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 1)];
    let mut session = opened(score, font);

    let commands = session.deletion(&targets).expect("both are deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Rest(rest) = &events[0] else {
        panic!("the first triplet member became a rest in C's old place")
    };
    assert_eq!(
        rest.directions
            .iter()
            .map(|direction| &direction.kind)
            .collect::<Vec<_>>(),
        vec![&DirectionKind::Dynamic("p".into())],
        "the dynamic from the removed quarter landed on the tuplet's replacement rest"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_tuplet_member_as_the_last_event_shares_its_slot_with_a_refill() {
    let font = font_or_skip!();
    let ratio = TupletRatio::new(3, 2);
    let triplet_duration = Duration::new(NoteValue::Eighth).with_tuplet(ratio);
    let last = Event::Chord(Chord::single(Pitch::new(Step::F, 0, 4), triplet_duration));

    let score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D), last]]);
    let before = score.clone();
    let targets = [event_id(&score, 0, 0, 1), event_id(&score, 0, 0, 2)];
    let mut session = opened(score, font);

    let commands = session.deletion(&targets).expect("both are deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 3);
    assert!(matches!(events[0], Event::Chord(_)), "C survives");
    let Event::Rest(rest) = &events[1] else {
        panic!("the tuplet member became a rest right after the survivor, not slid")
    };
    assert_eq!(rest.duration, triplet_duration);
    assert!(
        matches!(events[2], Event::Rest(_)),
        "the freed quarter refilled after the tuplet's rest, not before it"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_quarter_note_toggles_to_a_rest_and_back_to_a_note_on_the_middle_line() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::C)]]);
    let before = score.clone();
    let time = TimeSignature::new(4, 4);
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("a chord toggles to a rest");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 1);
    let Event::Rest(rest) = &events[0] else {
        panic!("the chord became a rest")
    };
    assert_eq!(rest.duration, Duration::new(NoteValue::Quarter));
    assert_eq!(
        events.iter().map(|e| e.whole_notes(&time)).sum::<Beats>(),
        Beats::new(1, 4),
        "the bar kept its length"
    );
    let rest_id = rest.id;

    let commands = session
        .rest_toggle(&[rest_id])
        .expect("the rest toggles back to a note");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(chord.duration, Duration::new(NoteValue::Quarter));
    assert_eq!(
        chord.notes[0].placement,
        NotePlacement::Pitched(Pitch::new(Step::B, 0, 4)),
        "the treble staff's middle line is B4"
    );

    session.undo().expect("undoable");
    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_rest_on_a_bass_staff_becomes_a_note_on_d3() {
    let font = font_or_skip!();
    let score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![rest_of(NoteValue::Quarter)]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session.rest_toggle(&[target]).expect("a rest toggles");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(
        chord.notes[0].placement,
        NotePlacement::Pitched(Pitch::new(Step::D, 0, 3)),
        "the bass staff's middle line is D3"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_toggled_rest_is_spelled_b_natural_in_g_major() {
    let font = font_or_skip!();
    let score = scored_full(
        vec![Clef::TREBLE],
        Key::Fifths(1),
        TimeSignature::new(4, 4),
        vec![vec![rest_of(NoteValue::Quarter)]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session.rest_toggle(&[target]).expect("a rest toggles");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(
        chord.notes[0].placement,
        NotePlacement::Pitched(Pitch::new(Step::B, 0, 4)),
        "G major sharps F, not B, so the middle line stays natural"
    );
    assert_eq!(chord.notes[0].accidental, None, "no accidental is printed");

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_toggled_rest_is_spelled_b_flat_in_f_major() {
    let font = font_or_skip!();
    let score = scored_full(
        vec![Clef::TREBLE],
        Key::Fifths(-1),
        TimeSignature::new(4, 4),
        vec![vec![rest_of(NoteValue::Quarter)]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session.rest_toggle(&[target]).expect("a rest toggles");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(
        chord.notes[0].placement,
        NotePlacement::Pitched(Pitch::new(Step::B, -1, 4)),
        "F major flats B, so the middle line sounds B flat"
    );
    assert_eq!(
        chord.notes[0].accidental, None,
        "the flat comes from the key, so nothing is printed beside the note"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn toggling_both_ends_of_a_curve_removes_it_once() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::C),
        quarter_at(Step::D),
    ]]);
    let chords: Vec<Id> = (0..3).map(|index| event_id(&score, 0, 0, index)).collect();
    let tie = Spanner::new(
        SpannerKind::Tie,
        note_id_at(&score, 0, 0, 0, 0),
        note_id_at(&score, 0, 0, 1, 0),
    );
    let slur = Spanner::new(SpannerKind::Slur, chords[0], chords[2]);
    score.parts[0].spanners.extend([tie, slur]);
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let commands = session.rest_toggle(&chords).expect("the chords toggle");
    session.apply(commands).expect("each curve goes once");
    assert!(session.score().parts[0].spanners.is_empty());
    assert!(
        voice_events(&session, 0, 0)[..3]
            .iter()
            .all(|event| matches!(event, Event::Rest(_)))
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn toggling_a_tied_chord_to_a_rest_takes_the_tie_with_it() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]);
    let tie_from = note_id_at(&score, 0, 0, 0, 0);
    let tie_to = note_id_at(&score, 0, 0, 1, 0);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, tie_from, tie_to));
    score.assign_ids();
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("a tied chord toggles");
    session
        .apply(commands)
        .expect("the batch applies with its tie");

    assert!(
        session.score().parts[0].spanners.is_empty(),
        "the tie went with the chord it ended on"
    );
    let events = voice_events(&session, 0, 0);
    assert!(matches!(events[0], Event::Rest(_)));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
    assert_eq!(
        session.score().parts[0].spanners.len(),
        1,
        "undo brought the tie back too"
    );
}

/// A quarter F sharp printing its sign, tied to an unsigned one over a
/// barline.
fn tied_over_the_barline() -> (Score, Id, Id) {
    let mut score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            signed_at(Step::F, 1, Some(Accidental::Sharp)),
        ],
        vec![signed_at(Step::F, 1, None)],
    ]);
    let first = chord_ids(&score, 0, 3).1[0];
    let second = chord_ids(&score, 1, 0).1[0];
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, first, second));
    score.assign_ids();
    (score, first, second)
}

#[test]
fn a_note_whose_tie_is_cut_prints_its_sign() {
    type Edit = fn(&Session, Id) -> Vec<Command>;
    let font = font_or_skip!();
    let edits: [(&str, Edit); 5] = [
        ("delete", |session, note| {
            session.deletion(&[note]).expect("deletes")
        }),
        ("rest", |session, note| {
            session.rest_toggle(&[note]).expect("toggles")
        }),
        ("move", |session, note| {
            session.moving(&[note], 1).expect("moves")
        }),
        ("overwrite", |session, _| {
            let caret = Caret {
                part: 0,
                staff: 0,
                measure: 0,
                onset: beats(3, 4),
            };
            session
                .entry_at(caret, None, quarter_at(Step::G), EntryMode::Overwrite)
                .expect("enters")
                .commands
        }),
        ("insert", |session, _| {
            let caret = Caret {
                part: 0,
                staff: 0,
                measure: 1,
                onset: beats(0, 1),
            };
            session
                .entry_at(caret, None, quarter_at(Step::G), EntryMode::Insert)
                .expect("enters")
                .commands
        }),
    ];

    let mut printed = Vec::new();
    for (name, edit) in edits {
        let (score, first, second) = tied_over_the_barline();
        let before = score.clone();
        let mut session = opened(score, font_or_skip!());
        let commands = edit(&session, first);
        session.apply(commands).expect("the edit applies");
        assert!(session.score().parts[0].spanners.is_empty(), "{name}");
        printed.push((name, spelling(&session, second)));
        session.undo().expect("undoable");
        assert_restored(session.score(), &before);
    }
    let sharp = (1, Some(Accidental::Sharp));
    assert_eq!(
        printed,
        [
            ("delete", sharp),
            ("rest", sharp),
            ("move", sharp),
            ("overwrite", sharp),
            ("insert", sharp),
        ]
    );

    // An earlier sharp of the same bar still carries to the freed note.
    let mut score = scored(vec![vec![
        signed_at(Step::F, 1, Some(Accidental::Sharp)),
        signed_at(Step::F, 1, None),
        signed_at(Step::F, 1, None),
    ]]);
    let middle = chord_ids(&score, 0, 1).1[0];
    let last = chord_ids(&score, 0, 2).1[0];
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, middle, last));
    score.assign_ids();
    let mut session = opened(score, font);
    let commands = session.deletion(&[middle]).expect("deletes");
    session.apply(commands).expect("the edit applies");
    assert_eq!(spelling(&session, last), (1, None));

    // A tie may lead to another staff, whose own bar is what gets the sign.
    for (from_staff, to_staff) in [(1, 0), (0, 1)] {
        let mut score = scored_full(
            vec![Clef::TREBLE, Clef::TREBLE],
            Key::default(),
            TimeSignature::new(4, 4),
            vec![vec![rest_of(NoteValue::Whole)]],
        );
        score.parts[0].staves[from_staff].measures[0].voices[0].events =
            vec![signed_at(Step::F, 1, Some(Accidental::Sharp))];
        score.parts[0].staves[to_staff].measures[0].voices[0].events =
            vec![rest_of(NoteValue::Quarter), signed_at(Step::F, 1, None)];
        score.assign_ids();
        let note = |staff: usize, event: usize| match &score.parts[0].staves[staff].measures[0]
            .voices[0]
            .events[event]
        {
            Event::Chord(chord) => chord.notes[0].id,
            Event::Rest(_) => panic!("a chord was written"),
        };
        let (from, to) = (note(from_staff, 0), note(to_staff, 1));
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
        score.assign_ids();
        let mut session = opened(score, font_or_skip!());
        let commands = session.deletion(&[from]).expect("deletes");
        session.apply(commands).expect("the edit applies");
        assert_eq!(spelling(&session, to), (1, Some(Accidental::Sharp)));
    }
}

#[test]
fn mending_a_tie_signs_only_the_freed_note_and_only_where_the_key_asks() {
    let font = font_or_skip!();
    // The G sharp was unsigned before the edit, and stays so.
    let (mut score, first, second) = tied_over_the_barline();
    score.parts[0].staves[0].measures[1].voices[0]
        .events
        .push(signed_at(Step::G, 1, None));
    score.assign_ids();
    let other = chord_ids(&score, 1, 1).1[0];
    let mut session = opened(score, font);
    let commands = session.deletion(&[first]).expect("deletes");
    session.apply(commands).expect("the edit applies");
    assert_eq!(spelling(&session, second), (1, Some(Accidental::Sharp)));
    assert_eq!(spelling(&session, other), (1, None));

    // In G major the freed F sharp is what the signature says.
    let (mut score, first, second) = tied_over_the_barline();
    score.parts[0].staves[0].measures[0].attributes.key = Some(Key::Fifths(1));
    let mut session = opened(score, font_or_skip!());
    let commands = session.deletion(&[first]).expect("deletes");
    session.apply(commands).expect("the edit applies");
    assert_eq!(spelling(&session, second), (1, None));
}

#[test]
fn an_edit_elsewhere_leaves_a_tie_across_staves() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::TREBLE, Clef::TREBLE],
        Key::default(),
        TimeSignature::new(4, 4),
        vec![vec![quarter_at(Step::F), quarter_at(Step::C)]],
    );
    score.parts[0].staves[1].measures[0].voices[0].events =
        vec![rest_of(NoteValue::Quarter), quarter_at(Step::F)];
    score.assign_ids();
    let Event::Chord(chord) = &score.parts[0].staves[1].measures[0].voices[0].events[1] else {
        panic!("a chord was written");
    };
    let to = chord.notes[0].id;
    let from = chord_ids(&score, 0, 0).1[0];
    let other = chord_ids(&score, 0, 1).1[0];
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    score.assign_ids();
    let mut session = opened(score, font);
    let commands = session.moving(&[other], 1).expect("moves");
    session.apply(commands).expect("the edit applies");
    assert_eq!(session.score().parts[0].spanners.len(), 1);
}

#[test]
fn an_entered_note_prints_the_sign_an_earlier_one_makes_needed() {
    for mode in [EntryMode::Insert, EntryMode::Overwrite] {
        let font = font_or_skip!();
        let score = scored(vec![vec![
            signed_at(Step::F, 1, Some(Accidental::Sharp)),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ]]);
        let mut session = opened(score, font);
        let caret = Caret {
            part: 0,
            staff: 0,
            measure: 0,
            onset: beats(1, 4),
        };
        let entry = session
            .entry_at(caret, None, quarter_at(Step::F), mode)
            .expect("enters");
        session.apply(entry.commands).expect("the edit applies");
        assert_eq!(
            spelling(&session, entry.entered[0]),
            (0, Some(Accidental::Natural))
        );
    }
}

#[test]
fn inserting_signs_what_it_pushes_over_the_barline() {
    let sharp = Some(Accidental::Sharp);
    let natural = Some(Accidental::Natural);
    let enter = |score: &Score, value: NoteValue| -> Option<Vec<(i8, Option<Accidental>)>> {
        let mut session = opened(score.clone(), font()?);
        let caret = Caret {
            part: 0,
            staff: 0,
            measure: 0,
            onset: beats(0, 1),
        };
        let event = Event::Chord(Chord::single(
            Pitch::new(Step::G, 0, 4),
            Duration::new(value),
        ));
        let entry = session
            .entry_at(caret, None, event, EntryMode::Insert)
            .expect("enters");
        session.apply(entry.commands).expect("the edit applies");
        let read = voice_events(&session, 1, 0)
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(spelling(&session, chord.notes[0].id)),
                Event::Rest(_) => None,
            })
            .collect();
        session.undo().expect("one step");
        assert_restored(session.score(), score);
        Some(read)
    };
    let plain = || quarter_at(Step::F);
    let sharpened = |sign| signed_at(Step::F, 1, sign);

    // The F sharp is split over the barline, before an F natural.
    let _ = font_or_skip!();
    let score = scored(vec![
        vec![plain(), plain(), plain(), sharpened(sharp)],
        vec![plain()],
    ]);
    let read = enter(&score, NoteValue::Eighth).expect("the font is there");
    assert_eq!(read, [(1, None), (0, natural)]);

    // The second of a tied pair is pushed over it, before another F sharp.
    let mut score = scored(vec![vec![
        plain(),
        sharpened(sharp),
        sharpened(None),
        sharpened(None),
    ]]);
    let (from, to) = (chord_ids(&score, 0, 1).1[0], chord_ids(&score, 0, 2).1[0]);
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    score.assign_ids();
    let read = enter(&score, NoteValue::Quarter).expect("the font is there");
    assert_eq!(read, [(1, sharp)], "one quarter goes over");
    let read = enter(&score, NoteValue::Half).expect("the font is there");
    assert_eq!(read, [(1, None), (1, sharp)]);
}

#[test]
fn a_tie_does_not_run_over_a_rest_an_edit_opens() {
    let font = font_or_skip!();
    // C D E F#~ | F#: losing the C pulls the F sharp away from the barline,
    // and so does giving the F sharp a shorter value.
    let mut outcomes = Vec::new();
    for shorten in [false, true] {
        let (score, first, second) = tied_over_the_barline();
        let earlier = chord_ids(&score, 0, 0).1[0];
        let before = score.clone();
        let mut session = opened(score, font_or_skip!());
        let commands = if shorten {
            session.revaluing(&[first], NoteValue::Eighth).ok()
        } else {
            session.deletion(&[earlier])
        }
        .expect("something changes");
        session.apply(commands).expect("the edit applies");
        outcomes.push((
            shorten,
            session.score().parts[0].spanners.len(),
            spelling(&session, second),
        ));
        session.undo().expect("undoable");
        assert_restored(session.score(), &before);
    }
    let sharp = (1, Some(Accidental::Sharp));
    assert_eq!(outcomes, [(false, 0, sharp), (true, 0, sharp)]);

    // Within a bar the two notes slide together, so the tie stays.
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        signed_at(Step::F, 1, Some(Accidental::Sharp)),
        signed_at(Step::F, 1, None),
    ]]);
    let earlier = chord_ids(&score, 0, 0).1[0];
    let from = chord_ids(&score, 0, 1).1[0];
    let to = chord_ids(&score, 0, 2).1[0];
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    score.assign_ids();
    let mut session = opened(score, font);
    let commands = session.deletion(&[earlier]).expect("deletes");
    session.apply(commands).expect("the edit applies");
    assert_eq!(session.score().parts[0].spanners.len(), 1);
    assert_eq!(spelling(&session, to), (1, None));
}

#[test]
fn a_dynamic_stays_on_the_replacement_through_both_toggles() {
    let font = font_or_skip!();
    let score = scored(vec![vec![directed(quarter_at(Step::C), "p")]]);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("a chord toggles to a rest");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Rest(rest) = &events[0] else {
        panic!("the chord became a rest")
    };
    assert_eq!(rest.directions.len(), 1, "the dynamic moved to the rest");
    let rest_id = rest.id;

    let commands = session
        .rest_toggle(&[rest_id])
        .expect("the rest toggles back to a note");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(
        chord.directions.len(),
        1,
        "the dynamic stayed through both toggles"
    );

    session.undo().expect("undoable");
    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_tuplet_member_keeps_its_tuplet_duration_through_both_toggles() {
    let font = font_or_skip!();
    let ratio = TupletRatio::new(3, 2);
    let triplet_duration = Duration::new(NoteValue::Eighth).with_tuplet(ratio);
    let chord = Event::Chord(Chord::single(Pitch::new(Step::C, 0, 4), triplet_duration));
    let score = scored(vec![vec![chord]]);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("a tuplet member toggles to a rest");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Rest(rest) = &events[0] else {
        panic!("the chord became a rest")
    };
    assert_eq!(
        rest.duration, triplet_duration,
        "the tuplet ratio came with it"
    );
    let rest_id = rest.id;

    let commands = session
        .rest_toggle(&[rest_id])
        .expect("the tuplet's rest toggles back to a note");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(
        chord.duration, triplet_duration,
        "the tuplet ratio survived both toggles"
    );

    session.undo().expect("undoable");
    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_whole_measure_rest_in_three_four_becomes_a_dotted_half() {
    let font = font_or_skip!();
    let score = scored_full(
        vec![Clef::TREBLE],
        Key::C_MAJOR,
        TimeSignature::new(3, 4),
        vec![vec![Event::Rest(Rest::new(Duration::Measure))]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("a whole-measure rest in 3/4 fills to a single dotted value");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(chord.duration, Duration::dotted(NoteValue::Half, 1));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_spacer_rest_answers_none() {
    let font = font_or_skip!();
    let score = scored(vec![vec![Event::Rest(Rest::spacer(Duration::new(
        NoteValue::Quarter,
    )))]]);
    let target = event_id(&score, 0, 0, 0);
    let session = opened(score, font);

    assert_eq!(session.rest_toggle(&[target]), None);
}

#[test]
fn a_mixed_selection_of_a_chord_and_a_rest_toggles_both_in_one_batch() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::C), rest_of(NoteValue::Quarter)]]);
    let before = score.clone();
    let chord_target = event_id(&score, 0, 0, 0);
    let rest_target = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[chord_target, rest_target])
        .expect("a mixed selection toggles");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert!(
        matches!(events[0], Event::Rest(_)),
        "the chord became a rest"
    );
    assert!(
        matches!(events[1], Event::Chord(_)),
        "the rest became a note"
    );

    session.undo().expect("one undo restores both");
    assert_restored(session.score(), &before);
}

#[test]
fn a_clef_change_stays_on_the_replacement_through_both_toggles() {
    let font = font_or_skip!();
    let mut chord = quarter_at(Step::E);
    *chord.clef_change_mut() = Some(Clef::TREBLE);
    let score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![chord]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("a chord toggles to a rest");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Rest(rest) = &events[0] else {
        panic!("the chord became a rest")
    };
    assert_eq!(
        rest.clef_change,
        Some(Clef::TREBLE),
        "the change moved to the rest"
    );
    let rest_id = rest.id;

    let commands = session
        .rest_toggle(&[rest_id])
        .expect("the rest toggles back to a note");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(
        chord.clef_change,
        Some(Clef::TREBLE),
        "the change stayed through both toggles"
    );

    session.undo().expect("undoable");
    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn entering_after_a_clef_change_spells_in_the_new_clef() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::E),
            quarter_at(Step::G),
            quarter_at(Step::A),
        ]],
    );
    // The change stands in voice 2 alone, at beat 3: a spot named in voice
    // 1's terms proves the change governs every voice of the staff rather
    // than only the one that carries it.
    let mut change = quarter_at(Step::B);
    *change.clef_change_mut() = Some(Clef::TREBLE);
    let mut second = Voice::new(2);
    second.events.push(rest_of(NoteValue::Half));
    second.events.push(change);
    second.events.push(quarter_at(Step::A));
    score.parts[0].staves[0].measures[0].voices.push(second);
    let session = opened(score, font);

    // Before the change, the middle line is still read under the bass clef.
    let before_change = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: Beats::new(1, 4),
        after: Beats::new(1, 2),
        across: 0.0,
    };
    assert_eq!(
        session.placement_at(before_change),
        Some(NotePlacement::Pitched(Pitch::new(Step::D, 0, 3))),
        "the bass clef's middle line is D3"
    );

    // From the change's own onset on, the same line reads under the treble
    // clef it introduces — at voice 1's third onset, where voice 1 itself
    // carries no change of its own.
    let after_change = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: Beats::new(1, 2),
        after: Beats::new(3, 4),
        across: 0.0,
    };
    assert_eq!(
        session.placement_at(after_change),
        Some(NotePlacement::Pitched(Pitch::new(Step::B, 0, 4))),
        "a change carried by voice 2 alone still governs voice 1's reading"
    );
}

#[test]
fn a_clef_change_left_in_force_carries_into_the_next_measure() {
    let font = font_or_skip!();
    let mut change = quarter_at(Step::E);
    *change.clef_change_mut() = Some(Clef::TREBLE);
    let score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![
            vec![
                quarter_at(Step::C),
                change,
                quarter_at(Step::G),
                quarter_at(Step::A),
            ],
            // No clef stated: it inherits whatever the first measure's
            // change left in force, exactly as the engraver reads it.
            vec![
                quarter_at(Step::A),
                rest_of(NoteValue::Half),
                rest_of(NoteValue::Quarter),
            ],
        ],
    );
    let session = opened(score, font);

    let start_of_bar_two = Spot {
        part: 0,
        staff: 0,
        measure: 1,
        position: MIDDLE_POSITION,
        before: Beats::default(),
        after: Beats::new(1, 4),
        across: 0.0,
    };
    assert_eq!(
        session.placement_at(start_of_bar_two),
        Some(NotePlacement::Pitched(Pitch::new(Step::B, 0, 4))),
        "the second bar opens in the clef the first bar's change left in force"
    );
}

#[test]
fn deleting_the_note_a_clef_change_stands_before_moves_it_to_the_next() {
    let font = font_or_skip!();
    let mut change = quarter_at(Step::E);
    *change.clef_change_mut() = Some(Clef::TREBLE);
    let score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            change,
            quarter_at(Step::G),
            quarter_at(Step::A),
        ]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 1);
    let next = event_id(&score, 0, 0, 2);
    let mut session = opened(score, font);

    let commands = session.deletion(&[target]).expect("a chord is deletable");
    assert!(
        commands.contains(&Command::SetClefChange {
            event: next,
            clef: Some(Clef::TREBLE)
        }),
        "the change moved onto the note that took the deleted one's place"
    );
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let total_changes = events
        .iter()
        .filter(|event| event.clef_change().is_some())
        .count();
    assert_eq!(total_changes, 1, "the change moved rather than doubling");
    assert_eq!(events[1].clef_change(), Some(Clef::TREBLE));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn deleting_a_clef_change_with_nothing_after_it_moves_to_the_refill_rest() {
    let font = font_or_skip!();
    let mut change = quarter_at(Step::E);
    *change.clef_change_mut() = Some(Clef::TREBLE);
    let score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![quarter_at(Step::C), quarter_at(Step::D), change]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 2);
    let mut session = opened(score, font);

    let commands = session.deletion(&[target]).expect("a chord is deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Rest(rest) = events.last().expect("a refill rest was added") else {
        panic!("the refill is a rest")
    };
    assert_eq!(
        rest.clef_change,
        Some(Clef::TREBLE),
        "the change moved onto the rest that refilled its place"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_click_under_an_octave_line_is_spelled_at_the_pitch_it_sounds() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::TREBLE],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ]],
    );
    let (first, second, last) = (
        event_id(&score, 0, 0, 0),
        event_id(&score, 0, 0, 1),
        event_id(&score, 0, 0, 2),
    );
    // A 15mb inside an 8va: the larger magnitude displaces, as the engraver
    // draws it, so the 15mb on the second beat wins there.
    score.parts[0].spanners.extend([
        Spanner::new(SpannerKind::OctaveLine { octaves: 1 }, first, last),
        Spanner::new(SpannerKind::OctaveLine { octaves: -2 }, second, second),
    ]);
    let session = opened(score, font);
    let at = |before: Beats| Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before,
        after: before,
        across: 0.0,
    };
    let pitch = |before| match session.placement_at(at(before)) {
        Some(NotePlacement::Pitched(pitch)) => pitch,
        other => panic!("a pitched staff spells a pitch, not {other:?}"),
    };
    assert_eq!(pitch(Beats::new(0, 1)), Pitch::new(Step::B, 0, 5), "8va");
    assert_eq!(pitch(Beats::new(1, 4)), Pitch::new(Step::B, 0, 2), "15mb");
    assert_eq!(
        pitch(Beats::new(1, 2)),
        Pitch::new(Step::B, 0, 5),
        "last chord"
    );
    assert_eq!(
        pitch(Beats::new(3, 4)),
        Pitch::new(Step::B, 0, 4),
        "past the line"
    );
}

#[test]
fn entering_on_a_clef_change_hands_it_to_the_entered_note() {
    let font = font_or_skip!();
    let mut change = quarter_at(Step::E);
    *change.clef_change_mut() = Some(Clef::TREBLE);
    let score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            change,
            quarter_at(Step::G),
            quarter_at(Step::A),
        ]],
    );
    let before = score.clone();
    let preceding = event_id(&score, 0, 0, 0);
    let change_id = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font);

    // A click right where the change stands writes over the note carrying
    // it, and the change has to stay at that moment on the entered note.
    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: Beats::new(1, 4),
        after: Beats::new(1, 2),
        across: 0.0,
    };
    let placement = session.placement_at(spot).expect("the spot names a staff");
    assert_eq!(
        placement,
        NotePlacement::Pitched(Pitch::new(Step::B, 0, 4)),
        "the click is spelled under the clef the change brings in"
    );
    let NotePlacement::Pitched(pitch) = placement else {
        panic!("a pitched staff spells a pitch")
    };
    let event = Event::Chord(Chord::single(pitch, Duration::new(NoteValue::Quarter)));

    let entry = session
        .entry(spot, None, event, EntryMode::Overwrite)
        .expect("the point is on the staff");
    assert_eq!(entry.onset, Beats::new(1, 4));

    assert_eq!(replaced(&entry), vec![change_id]);
    session.apply(entry.commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 4);
    assert_eq!(event_id(session.score(), 0, 0, 0), preceding);
    assert_eq!(events[1].clef_change(), Some(Clef::TREBLE));
    assert_eq!(
        events
            .iter()
            .filter(|event| event.clef_change().is_some())
            .count(),
        1,
        "the change moved rather than doubling"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn entering_over_a_refill_rest_keeps_the_change_it_carries() {
    let font = font_or_skip!();
    let mut change = quarter_at(Step::E);
    *change.clef_change_mut() = Some(Clef::TREBLE);
    let score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![quarter_at(Step::C), quarter_at(Step::D), change]],
    );
    let target = event_id(&score, 0, 0, 2);
    let mut session = opened(score, font);

    let commands = session.deletion(&[target]).expect("a chord is deletable");
    session.apply(commands).expect("the batch applies");
    assert_eq!(
        voice_events(&session, 0, 0)[2].clef_change(),
        Some(Clef::TREBLE),
        "the change moved onto the refill rest"
    );

    // Writing a quarter exactly over that refill rest is the same rewrite
    // `write_over` does for any note entered into silence.
    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: Beats::new(1, 2),
        after: Beats::new(3, 4),
        across: 0.0,
    };
    let entry = session
        .entry(
            spot,
            None,
            Event::Chord(Chord::single(
                Pitch::new(Step::B, 0, 4),
                Duration::new(NoteValue::Quarter),
            )),
            EntryMode::Overwrite,
        )
        .expect("the point is on the staff");
    session.apply(entry.commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 3);
    assert_eq!(
        events[2].clef_change(),
        Some(Clef::TREBLE),
        "the change carried by the rest survived onto the note that replaced it"
    );
}

#[test]
fn removing_a_whole_voice_moves_its_clef_change_onto_a_surviving_voice() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
        ]],
    );
    let mut change = quarter_at(Step::A);
    *change.clef_change_mut() = Some(Clef::TREBLE);
    let mut second = Voice::new(2);
    second.events.push(quarter_at(Step::G));
    second.events.push(change);
    second.events.push(quarter_at(Step::B));
    second.events.push(quarter_at(Step::A));
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let before = score.clone();

    let doomed: Vec<Id> = (0..4).map(|index| event_id(&score, 0, 1, index)).collect();
    // Voice 1's second event starts at the same onset the change does, and
    // carries none of its own: what the change should land on.
    let survivor_at_onset = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font);

    let commands = session
        .deletion(&doomed)
        .expect("a whole voice is deletable");
    assert!(
        commands.contains(&Command::SetClefChange {
            event: survivor_at_onset,
            clef: Some(Clef::TREBLE),
        }),
        "the change moved onto the other voice's note starting at the same onset"
    );
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events[1].clef_change(), Some(Clef::TREBLE));
    assert_eq!(
        session.score().parts[0].staves[0].measures[0].voices.len(),
        1,
        "the emptied second voice is gone"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_rest_standing_after_a_clef_change_toggles_to_a_note_in_the_new_clef() {
    let font = font_or_skip!();
    let mut change = quarter_at(Step::E);
    *change.clef_change_mut() = Some(Clef::TREBLE);
    let score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            change,
            rest_of(NoteValue::Quarter),
            quarter_at(Step::A),
        ]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 2);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("a visible rest toggles");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[2] else {
        panic!("the rest became a chord")
    };
    assert_eq!(
        chord.notes[0].placement,
        NotePlacement::Pitched(Pitch::new(Step::B, 0, 4)),
        "past the change the middle line is the treble clef's B4"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_survivor_with_its_own_change_keeps_it_over_one_carried_onto_it() {
    let font = font_or_skip!();
    let mut removed_change = quarter_at(Step::D);
    *removed_change.clef_change_mut() = Some(Clef::TREBLE);
    let mut own_change = quarter_at(Step::F);
    *own_change.clef_change_mut() = Some(Clef::ALTO);
    let score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            removed_change,
            own_change,
            quarter_at(Step::G),
        ]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 1);
    let survivor = event_id(&score, 0, 0, 2);
    let mut session = opened(score, font);

    let commands = session.deletion(&[target]).expect("a chord is deletable");
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            Command::SetClefChange { event, .. } if *event == survivor
        )),
        "a survivor already carrying a change is left alone"
    );
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(
        events[1].clef_change(),
        Some(Clef::ALTO),
        "its own change is unchanged"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn a_bars_own_clef_wins_over_an_earlier_bars_change() {
    let font = font_or_skip!();
    let mut change = quarter_at(Step::E);
    *change.clef_change_mut() = Some(Clef::TREBLE);
    let mut score = scored_full(
        vec![Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![
            vec![
                quarter_at(Step::C),
                change,
                quarter_at(Step::G),
                quarter_at(Step::A),
            ],
            vec![
                quarter_at(Step::A),
                rest_of(NoteValue::Half),
                rest_of(NoteValue::Quarter),
            ],
        ],
    );
    score.parts[0].staves[0].measures[1].attributes.clef = Some(Clef::ALTO);
    let session = opened(score, font);

    let start_of_bar_two = Spot {
        part: 0,
        staff: 0,
        measure: 1,
        position: MIDDLE_POSITION,
        before: Beats::default(),
        after: Beats::new(1, 4),
        across: 0.0,
    };
    assert_eq!(
        session.placement_at(start_of_bar_two),
        Some(NotePlacement::Pitched(Pitch::new(Step::C, 0, 4))),
        "the bar states its own clef, so it does not inherit the earlier change"
    );
}

#[test]
fn deleting_several_changes_at_once_the_last_one_wins() {
    let font = font_or_skip!();
    let mut first_change = quarter_at(Step::D);
    *first_change.clef_change_mut() = Some(Clef::TREBLE);
    let mut second_change = quarter_at(Step::E);
    *second_change.clef_change_mut() = Some(Clef::BASS);
    let score = scored_full(
        vec![Clef::TREBLE],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            first_change,
            second_change,
            quarter_at(Step::F),
        ]],
    );
    let before = score.clone();
    let removed: Vec<Id> = [1, 2]
        .into_iter()
        .map(|index| event_id(&score, 0, 0, index))
        .collect();
    let survivor = event_id(&score, 0, 0, 3);
    let mut session = opened(score, font);

    let commands = session
        .deletion(&removed)
        .expect("two chords are deletable");
    assert!(
        commands.contains(&Command::SetClefChange {
            event: survivor,
            clef: Some(Clef::BASS),
        }),
        "the change removed last, nearer the survivor, is what carries onto it"
    );
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events[1].clef_change(), Some(Clef::BASS));

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn toggling_a_rest_to_a_note_keeps_its_fermata() {
    let font = font_or_skip!();
    let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
    rest.fermata = Some(Fermata::default());
    let score = scored_full(
        vec![Clef::TREBLE],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![Event::Rest(rest)]],
    );
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("the rest toggles to a note");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(
        chord.fermata,
        Some(Fermata::default()),
        "the fermata moved onto the note"
    );
    let chord_id = chord.id;

    let commands = session
        .rest_toggle(&[chord_id])
        .expect("the note toggles back to a rest");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Rest(rest) = &events[0] else {
        panic!("the note became a rest")
    };
    assert_eq!(
        rest.fermata,
        Some(Fermata::default()),
        "the fermata stayed through both toggles"
    );

    session.undo().expect("undoable");
    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn entering_over_a_rest_takes_its_fermata() {
    let font = font_or_skip!();
    let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
    rest.fermata = Some(Fermata::default());
    let score = scored_full(
        vec![Clef::TREBLE],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            Event::Rest(rest),
        ]],
    );
    let mut session = opened(score, font);

    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: MIDDLE_POSITION,
        before: Beats::new(3, 4),
        after: Beats::new(1, 1),
        across: 0.0,
    };
    let entry = session
        .entry(
            spot,
            None,
            Event::Chord(Chord::single(
                Pitch::new(Step::B, 0, 4),
                Duration::new(NoteValue::Quarter),
            )),
            EntryMode::Overwrite,
        )
        .expect("the point is on the staff");
    session.apply(entry.commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    assert_eq!(events.len(), 4);
    assert_eq!(
        events[3].fermata(),
        Some(Fermata::default()),
        "the entered note took the fermata of the rest it replaced"
    );
}

#[test]
fn a_rolled_note_turned_into_a_rest_loses_the_roll() {
    let font = font_or_skip!();
    let mut chord = quarter_at(Step::E);
    let Event::Chord(chord_mut) = &mut chord else {
        unreachable!()
    };
    chord_mut.fermata = Some(Fermata::default());
    chord_mut.arpeggio = Some(Arpeggio::Rolled { direction: None });
    chord_mut.tremolo = Some(Tremolo::single(3));
    let score = scored_full(
        vec![Clef::TREBLE],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![chord]],
    );
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("the chord toggles to a rest");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Rest(rest) = &events[0] else {
        panic!("the chord became a rest")
    };
    assert_eq!(
        rest.fermata,
        Some(Fermata::default()),
        "the fermata is held over the onset, so it stays"
    );
    let rest_id = rest.id;

    let commands = session
        .rest_toggle(&[rest_id])
        .expect("the rest toggles back to a note");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let Event::Chord(chord) = &events[0] else {
        panic!("the rest became a chord")
    };
    assert_eq!(chord.arpeggio, None, "a rest has nowhere to hold a roll");
    assert_eq!(chord.tremolo, None, "a rest has nowhere to hold a tremolo");
}

/// A half-note tremolo pair (sounding a quarter each) followed by a half
/// rest, filling a 4/4 bar.
fn tremolo_pair_score(strokes: u8) -> Score {
    let paired = Duration::new(NoteValue::Half).with_tuplet(TREMOLO_PAIR_RATIO);
    let mut first = Chord::single(Pitch::new(Step::C, 0, 4), paired);
    first.tremolo = Some(Tremolo::alternating(strokes));
    let second = Chord::single(Pitch::new(Step::E, 0, 4), paired);
    scored(vec![vec![
        Event::Chord(first),
        Event::Chord(second),
        rest_of(NoteValue::Half),
    ]])
}

#[test]
fn deleting_the_second_chord_of_a_tremolo_pair_leaves_plain_notes() {
    let font = font_or_skip!();
    let score = tremolo_pair_score(3);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font);

    let commands = session
        .deletion(&[target])
        .expect("the second chord is deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let quarter = Duration::new(NoteValue::Quarter);
    let Event::Chord(chord) = &events[0] else {
        panic!("the first slot is still a chord")
    };
    assert_eq!(
        chord.duration, quarter,
        "the first slot drops to its sounding value"
    );
    assert_eq!(chord.tremolo, None, "the tremolo goes with the broken pair");
    let Event::Rest(rest) = &events[1] else {
        panic!("the second slot is now a plain rest")
    };
    assert_eq!(
        rest.duration, quarter,
        "the rest left behind holds only the sounding value"
    );
    let time = TimeSignature::new(4, 4);
    assert_eq!(
        events.iter().map(|e| e.whole_notes(&time)).sum::<Beats>(),
        Beats::from_integer(1),
        "the bar still sums to 4/4"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
    let voice = &session.score().parts[0].staves[0].measures[0].voices[0];
    assert_eq!(
        voice.tremolo_pair_of(0),
        Some((0, 1)),
        "the undo restored the pair exactly"
    );
    let Event::Chord(restored) = &voice.events[0] else {
        panic!("the first chord came back")
    };
    assert_eq!(restored.tremolo, Some(Tremolo::alternating(3)));
}

#[test]
fn deleting_the_first_chord_of_a_tremolo_pair_leaves_plain_notes() {
    let font = font_or_skip!();
    let score = tremolo_pair_score(2);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .deletion(&[target])
        .expect("the first chord is deletable");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let quarter = Duration::new(NoteValue::Quarter);
    let Event::Rest(rest) = &events[0] else {
        panic!("the first slot is now a plain rest")
    };
    assert_eq!(
        rest.duration, quarter,
        "the rest left behind holds only the sounding value"
    );
    let Event::Chord(chord) = &events[1] else {
        panic!("the second slot is still a chord")
    };
    assert_eq!(
        chord.duration, quarter,
        "the surviving chord drops to its sounding value too"
    );
    assert_eq!(
        chord.tremolo, None,
        "the second chord never carried the flag"
    );
    let time = TimeSignature::new(4, 4);
    assert_eq!(
        events.iter().map(|e| e.whole_notes(&time)).sum::<Beats>(),
        Beats::from_integer(1),
        "the bar still sums to 4/4"
    );

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn turning_a_tremolo_chord_into_a_rest_breaks_the_pair() {
    let font = font_or_skip!();
    let score = tremolo_pair_score(4);
    let before = score.clone();
    let target = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .rest_toggle(&[target])
        .expect("the first chord toggles to a rest");
    session.apply(commands).expect("the batch applies");

    let events = voice_events(&session, 0, 0);
    let quarter = Duration::new(NoteValue::Quarter);
    let Event::Rest(rest) = &events[0] else {
        panic!("the toggled chord became a rest")
    };
    assert_eq!(rest.duration, quarter, "it lands at its sounding value");
    let Event::Chord(chord) = &events[1] else {
        panic!("the partner is still a chord")
    };
    assert_eq!(
        chord.duration, quarter,
        "the surviving partner drops to its sounding value too"
    );
    assert_eq!(chord.tremolo, None, "it never carried the flag itself");

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

#[test]
fn changing_a_pitch_keeps_the_pair() {
    let font = font_or_skip!();
    let score = tremolo_pair_score(3);
    let note = note_id_at(&score, 0, 0, 0, 0);
    let mut session = opened(score, font);

    session
        .apply(vec![Command::SetPlacement {
            note,
            placement: NotePlacement::Pitched(Pitch::new(Step::D, 0, 4)),
        }])
        .expect("a pitch change applies");

    let voice = &session.score().parts[0].staves[0].measures[0].voices[0];
    assert_eq!(
        voice.tremolo_pair_of(0),
        Some((0, 1)),
        "the pair survives a pitch change"
    );
    let paired = Duration::new(NoteValue::Half).with_tuplet(TREMOLO_PAIR_RATIO);
    let Event::Chord(first) = &voice.events[0] else {
        panic!("the first slot is still a chord")
    };
    assert_eq!(first.duration, paired);
    assert_eq!(first.tremolo, Some(Tremolo::alternating(3)));
}

#[test]
fn entering_on_a_tremolo_pair_takes_nothing() {
    let font = font_or_skip!();
    let session = opened(tremolo_pair_score(5), font);

    // Writing over either chord would leave the other without its half.
    for across in [0.0, 0.99] {
        let spot = Spot {
            part: 0,
            staff: 0,
            measure: 0,
            position: MIDDLE_POSITION,
            before: Beats::default(),
            after: Beats::new(1, 4),
            across,
        };
        let eighth = Event::Chord(Chord::single(
            Pitch::new(Step::B, 0, 4),
            Duration::new(NoteValue::Eighth),
        ));
        assert_eq!(
            session.entry(spot, None, eighth, EntryMode::Overwrite),
            None
        );
    }
}

/// Two single-staff parts, `COUNT` bars of whole notes; part 2 rests after
/// its first bar, so under `Always` a later system leaves it out entirely.
fn hidden_staff_score() -> Score {
    const COUNT: u32 = 24;
    let note = || {
        Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Whole),
        ))
    };
    let measure = |number: u32, first: bool, event: Event| {
        let mut measure = Measure::new(number);
        if first {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == COUNT {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(event);
        measure.voices.push(voice);
        measure
    };
    let part1: Vec<Measure> = (1..=COUNT).map(|n| measure(n, n == 1, note())).collect();
    let part2: Vec<Measure> = (1..=COUNT)
        .map(|n| {
            measure(
                n,
                n == 1,
                if n == 1 {
                    note()
                } else {
                    Event::Rest(Rest::new(Duration::Measure))
                },
            )
        })
        .collect();
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![
            Part {
                source_id: "P1".into(),
                name: Some("Flute".into()),
                staves: vec![Staff::new(part1)],
                ..Part::default()
            },
            Part {
                source_id: "P2".into(),
                name: Some("Oboe".into()),
                staves: vec![Staff::new(part2)],
                ..Part::default()
            },
        ],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// The score-measure index (0-based) of a measure inside a system that
/// leaves the resting part out, for selecting an event with no drawn
/// position — the case a click can never produce, but the score can.
fn hidden_system_measure_index(layout: &Layout) -> usize {
    for page in &layout.pages {
        for system in &page.systems {
            if system.staves.len() < 2 {
                let number = system.staves[0].measures[0].number;
                return (number - 1) as usize;
            }
        }
    }
    panic!("expected a system where the resting part is left out")
}

#[test]
fn a_grid_of_points_over_a_score_with_a_hidden_staff_never_panics() {
    let font = font_or_skip!();
    let mut options = EngraveOptions::default();
    options.system.hide_empty = HideEmptyStaves::Always;
    let session = opened_with(hidden_staff_score(), font, options);
    let space = session.options().staff.space_mm;
    let width = session.options().page.size.width_mm / space;
    let height = session.options().page.size.height_mm / space;

    for page in 0..session.page_count() {
        let mut y = 0.0;
        while y < height {
            let mut x = 0.0;
            while x < width {
                let _ = session.hit(page, Point::new(x, y), 0.5);
                let _ = session.spot(page, Point::new(x, y));
                x += 4.0;
            }
            y += 4.0;
        }
    }
}

#[test]
fn caret_moves_and_an_edit_in_a_hidden_parts_measure_never_panic() {
    let font = font_or_skip!();
    let mut options = EngraveOptions::default();
    options.system.hide_empty = HideEmptyStaves::Always;
    let score = hidden_staff_score();
    let mut session = opened_with(score, font, options);

    // Selected through the score, not a click: the rest sits in a measure a
    // click could never land on, since the staff it belongs to is not drawn.
    let measure = hidden_system_measure_index(session.layout());
    let rest_id = match &session.score().parts[1].staves[0].measures[measure].voices[0].events[0] {
        Event::Rest(rest) => rest.id,
        Event::Chord(_) => panic!("expected the resting part to hold a rest"),
    };

    for toward in [Toward::Up, Toward::Down, Toward::Next, Toward::Previous] {
        let _ = session.adjacent(rest_id, toward);
    }

    let commands = session
        .rest_toggle(&[rest_id])
        .expect("a rest toggles to a note");
    session.apply(commands).expect("the edit applies");
    session.undo().expect("the edit undoes");
}

/// Moving by key follows what is drawn: the bars of a staff that
/// `HideEmptyStaves` leaves out of a system are passed over, not selected.
#[test]
fn moving_in_the_full_score_skips_the_bars_of_a_hidden_staff() {
    let font = font_or_skip!();
    let mut score = hidden_staff_score();
    // A last note after the rests, so there is something drawn to land on.
    let bars = &mut score.parts[1].staves[0].measures;
    let last = bars.last_mut().expect("bars");
    last.voices[0].events[0] = Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 4),
        Duration::new(NoteValue::Whole),
    ));
    score.assign_ids();
    let ids: Vec<Id> = score.parts[1].staves[0]
        .measures
        .iter()
        .map(|measure| match &measure.voices[0].events[0] {
            Event::Chord(chord) => chord.notes[0].id,
            Event::Rest(rest) => rest.id,
        })
        .collect();
    let mut options = EngraveOptions::default();
    options.system.hide_empty = HideEmptyStaves::Always;
    // Large enough staves for the 24 bars to need three systems or more.
    options.staff.space_mm = 3.0;
    let session = opened_with(score, font, options);

    let drawn: Vec<usize> = session
        .layout()
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| &system.staves)
        .filter(|staff| staff.part == 1)
        .flat_map(|staff| staff.measures.iter().map(|measure| measure.index))
        .collect();
    assert!(
        drawn.len() < ids.len() && drawn.last() == Some(&(ids.len() - 1)),
        "premise: some bars are left out and the last is drawn: {drawn:?}"
    );

    let (first, last) = (ids[0], ids[ids.len() - 1]);
    for (from, to, toward) in [(first, last, Toward::Next), (last, first, Toward::Previous)] {
        let mut path = vec![from];
        while let Some(next) = session.adjacent(*path.last().unwrap(), toward) {
            assert!(
                session.drawn_at(next).is_some(),
                "moved onto {:?}, which nothing drawn answers to",
                session.locate(next)
            );
            path.push(next);
        }
        assert_eq!(path.last(), Some(&to));
        assert_eq!(path.len(), drawn.len(), "one stop for each bar drawn");
    }
}

/// A chord of the given steps at the given value, one note per step.
fn chord_of_steps(steps: &[Step], duration: Duration) -> Event {
    let mut chord = Chord::single(Pitch::new(steps[0], 0, 4), duration);
    for step in &steps[1..] {
        chord.notes.push(Note::new(Pitch::new(*step, 0, 4)));
    }
    Event::Chord(chord)
}

/// The ids of the chord at `index` of the first voice of `measure`: the chord,
/// then its notes.
fn chord_ids(score: &Score, measure: usize, index: usize) -> (Id, Vec<Id>) {
    match &score.parts[0].staves[0].measures[measure].voices[0].events[index] {
        Event::Chord(chord) => (chord.id, chord.notes.iter().map(|note| note.id).collect()),
        Event::Rest(_) => panic!("that event should be a chord"),
    }
}

#[test]
fn held_names_chords_once_however_many_of_their_notes() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        chord_of_steps(&[Step::C, Step::E], Duration::new(NoteValue::Quarter)),
        rest_of(NoteValue::Quarter),
        quarter_at(Step::G),
        rest_of(NoteValue::Quarter),
    ]]);
    let (chord, notes) = chord_ids(&score, 0, 0);
    let rest = score.parts[0].staves[0].measures[0].voices[0].events[1].id();
    let (single, single_notes) = chord_ids(&score, 0, 2);
    let session = opened(score, font);

    let held = session.held(&[notes[1], notes[0], chord, rest, rest, Id::UNASSIGNED]);
    assert_eq!(held.notes, vec![notes[1], notes[0]]);
    assert_eq!(held.chords, vec![chord]);
    assert_eq!(held.rests, vec![rest]);
    assert!(held.graces.is_empty());

    // A chord selected by its own id and one of its notes selected as well are
    // still the one chord.
    let held = session.held(&[single, single_notes[0]]);
    assert_eq!(held.notes, single_notes);
    assert_eq!(held.chords, vec![single]);

    assert_eq!(session.held(&[]), Default::default());
}

#[test]
fn a_grace_note_is_held_as_its_group_and_never_as_a_chord() {
    let font = font_or_skip!();
    let score = fixture(include_str!(
        "../../otofu-musicxml/tests/fixtures/grace_notes.musicxml"
    ));
    let (host, group, grace) = match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => (chord.id, chord.graces[0].id, chord.graces[0].notes[0].id),
        Event::Rest(_) => panic!("the fixture should open on a chord"),
    };
    let session = opened(score, font);

    let held = session.held(&[grace, group]);
    assert_eq!(held.notes, vec![grace]);
    assert_eq!(held.graces, vec![group]);
    assert!(
        held.chords.is_empty(),
        "the host chord {host:?} was not held"
    );
}

#[test]
fn an_accidental_every_note_carries_comes_off() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        rest_of(NoteValue::Half),
    ]]);
    let (_, first) = chord_ids(&score, 0, 0);
    let (_, second) = chord_ids(&score, 0, 1);
    let both = [first[0], second[0]];
    let mut session = opened(score, font);

    let set = |note, accidental| Command::SetAccidental { note, accidental };
    let spell = |note, step, alter| Command::SetPlacement {
        note,
        placement: NotePlacement::Pitched(Pitch::new(step, alter, 4)),
    };
    let sharp = Some(Accidental::Sharp);

    // Nothing carries it, so every note takes it.
    let commands = session
        .accidental_toggle(&both, Accidental::Sharp)
        .expect("a sharp goes on");
    assert_eq!(
        commands,
        vec![
            spell(both[0], Step::C, 1),
            set(both[0], sharp),
            spell(both[1], Step::D, 1),
            set(both[1], sharp),
        ]
    );
    session.apply(commands).expect("the edit applies");

    // Every note carries it, so it comes off every one.
    let commands = session
        .accidental_toggle(&both, Accidental::Sharp)
        .expect("a sharp comes off");
    assert_eq!(
        commands,
        vec![
            spell(both[0], Step::C, 0),
            set(both[0], None),
            spell(both[1], Step::D, 0),
            set(both[1], None),
        ]
    );
    session.apply(commands).expect("the edit applies");

    // One of them carries something else, so the toggle is still a set.
    session
        .apply(vec![flatten(both[1])])
        .expect("the edit applies");
    assert_eq!(
        session.accidental_toggle(&both, Accidental::Sharp),
        Some(vec![
            spell(both[0], Step::C, 1),
            set(both[0], sharp),
            spell(both[1], Step::D, 1),
            set(both[1], sharp),
        ])
    );

    // Nothing held that carries one answers nothing.
    assert_eq!(session.accidental_toggle(&[], Accidental::Sharp), None);
}

/// A quarter at `alter` semitones from `step`, printing `sign`.
fn signed_at(step: Step, alter: i8, sign: Option<Accidental>) -> Event {
    let mut chord = Chord::single(
        Pitch::new(step, alter, 4),
        Duration::new(NoteValue::Quarter),
    );
    chord.notes[0].accidental = sign;
    Event::Chord(chord)
}

/// What a note sounds, in semitones from its step, and the sign it prints.
fn spelling(session: &Session, note: Id) -> (i8, Option<Accidental>) {
    let note = session.score().note(note).expect("the note is there");
    let pitch = note.pitch().expect("the note has a pitch");
    (pitch.alter_quarters / 2, note.accidental)
}

fn press(session: &mut Session, ids: &[Id], accidental: Accidental) {
    let commands = session
        .accidental_toggle(ids, accidental)
        .expect("something changes");
    session.apply(commands).expect("the edit applies");
}

#[test]
fn accidental_toggle_changes_the_pitch_and_the_sign() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::F)]]);
    let note = chord_ids(&score, 0, 0).1[0];
    let mut session = opened(score, font);

    press(&mut session, &[note], Accidental::Sharp);
    assert_eq!(spelling(&session, note), (1, Some(Accidental::Sharp)));
    press(&mut session, &[note], Accidental::Flat);
    assert_eq!(spelling(&session, note), (-1, Some(Accidental::Flat)));
}

#[test]
fn accidental_toggle_gives_a_later_note_the_natural_it_now_needs() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![quarter_at(Step::C), quarter_at(Step::C)],
        vec![quarter_at(Step::C)],
    ]);
    let first = chord_ids(&score, 0, 0).1[0];
    let later = chord_ids(&score, 0, 1).1[0];
    let next_bar = chord_ids(&score, 1, 0).1[0];
    let before = score.clone();
    let mut session = opened(score, font);

    press(&mut session, &[first], Accidental::Sharp);
    assert_eq!(spelling(&session, later), (0, Some(Accidental::Natural)));
    assert_eq!(spelling(&session, next_bar), (0, None));

    press(&mut session, &[first], Accidental::Sharp);
    assert_eq!(session.score(), &before);
}

#[test]
fn accidental_toggle_twice_brings_back_a_sign_it_made_redundant() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::F),
        signed_at(Step::F, 1, Some(Accidental::Sharp)),
    ]]);
    let first = chord_ids(&score, 0, 0).1[0];
    let later = chord_ids(&score, 0, 1).1[0];
    let before = score.clone();
    let mut session = opened(score, font);

    press(&mut session, &[first], Accidental::Sharp);
    assert_eq!(spelling(&session, later), (1, None));

    press(&mut session, &[first], Accidental::Sharp);
    assert_eq!(session.score(), &before);
}

#[test]
fn accidental_toggle_twice_restores_two_held_notes_of_one_line() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::F), quarter_at(Step::F)]]);
    let both = [chord_ids(&score, 0, 0).1[0], chord_ids(&score, 0, 1).1[0]];
    let before = score.clone();
    let mut session = opened(score, font);

    press(&mut session, &both, Accidental::Sharp);
    for note in both {
        assert_eq!(spelling(&session, note), (1, Some(Accidental::Sharp)));
    }
    // The second must not read the sharp that the first is losing.
    press(&mut session, &both, Accidental::Sharp);
    assert_eq!(session.score(), &before);
}

#[test]
fn accidental_toggle_leaves_a_courtesy_sign() {
    let font = font_or_skip!();
    let natural = Some(Accidental::Natural);
    let score = scored(vec![vec![
        signed_at(Step::F, 0, natural),
        quarter_at(Step::F),
        signed_at(Step::G, 0, natural),
    ]]);
    let earlier = chord_ids(&score, 0, 0).1[0];
    let held = chord_ids(&score, 0, 1).1[0];
    let other = chord_ids(&score, 0, 2).1[0];
    let before = score.clone();
    let mut session = opened(score, font);

    press(&mut session, &[held], Accidental::Sharp);
    assert_eq!(spelling(&session, earlier), (0, natural));
    assert_eq!(spelling(&session, other), (0, natural));

    press(&mut session, &[held], Accidental::Sharp);
    assert_eq!(session.score(), &before);
}

#[test]
fn accidental_toggle_off_reads_an_earlier_sign_in_the_bar() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        signed_at(Step::F, 1, Some(Accidental::Sharp)),
        signed_at(Step::F, 0, Some(Accidental::Natural)),
    ]]);
    let held = chord_ids(&score, 0, 1).1[0];
    let mut session = opened(score, font);

    press(&mut session, &[held], Accidental::Natural);
    assert_eq!(spelling(&session, held), (1, None));
}

#[test]
fn accidental_toggle_off_reads_the_key_signature() {
    let font = font_or_skip!();
    let score = scored_full(
        vec![Clef::TREBLE],
        Key::Fifths(1),
        TimeSignature::new(4, 4),
        vec![
            vec![quarter_at(Step::C)],
            vec![signed_at(Step::F, 0, Some(Accidental::Natural))],
        ],
    );
    let held = chord_ids(&score, 1, 0).1[0];
    let mut session = opened(score, font);

    press(&mut session, &[held], Accidental::Natural);
    assert_eq!(spelling(&session, held), (1, None));
}

#[test]
fn accidental_toggle_changes_a_tied_chain_as_one() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        vec![quarter_at(Step::F)],
        vec![quarter_at(Step::F), quarter_at(Step::F)],
    ]);
    let first = chord_ids(&score, 0, 0).1[0];
    let second = chord_ids(&score, 1, 0).1[0];
    let after = chord_ids(&score, 1, 1).1[0];
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, first, second));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    for held in [vec![first], vec![second], vec![second, first]] {
        press(&mut session, &held, Accidental::Sharp);
        assert_eq!(spelling(&session, first), (1, Some(Accidental::Sharp)));
        assert_eq!(spelling(&session, second), (1, None));
        assert_eq!(spelling(&session, after), (0, Some(Accidental::Natural)));
        assert_eq!(session.score().parts[0].spanners.len(), 1);

        press(&mut session, &held, Accidental::Sharp);
        assert_eq!(session.score(), &before);
    }
}

#[test]
fn accidental_toggle_off_reads_a_chain_where_it_begins_on_a_lower_staff() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::TREBLE, Clef::TREBLE],
        Key::default(),
        TimeSignature::new(4, 4),
        vec![vec![rest_of(NoteValue::Whole)], vec![quarter_at(Step::F)]],
    );
    score.parts[0].staves[1].measures[0].voices[0].events = vec![
        signed_at(Step::F, 1, Some(Accidental::Sharp)),
        signed_at(Step::F, 0, Some(Accidental::Natural)),
    ];
    score.assign_ids();
    let Event::Chord(chord) = &score.parts[0].staves[1].measures[0].voices[0].events[1] else {
        panic!("a chord was written");
    };
    let first = chord.notes[0].id;
    let second = chord_ids(&score, 1, 0).1[0];
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, first, second));
    score.assign_ids();
    let mut session = opened(score, font);

    press(&mut session, &[first], Accidental::Natural);
    assert_eq!(spelling(&session, first), (1, None));
    assert_eq!(spelling(&session, second), (1, None));
}

#[test]
fn accidental_toggle_gives_a_note_of_another_voice_its_natural() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::F)]]);
    let other = Voice {
        number: 2,
        events: vec![rest_of(NoteValue::Quarter), quarter_at(Step::F)],
    };
    score.parts[0].staves[0].measures[0].voices.push(other);
    score.assign_ids();
    let held = chord_ids(&score, 0, 0).1[0];
    let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[1].events[1] else {
        panic!("a chord was written");
    };
    let later = chord.notes[0].id;
    let mut session = opened(score, font);

    press(&mut session, &[held], Accidental::Sharp);
    assert_eq!(spelling(&session, later), (0, Some(Accidental::Natural)));
}

#[test]
fn accidental_toggle_acts_on_a_grace_note() {
    let font = font_or_skip!();
    let mut host = Chord::single(Pitch::new(Step::F, 0, 4), Duration::new(NoteValue::Quarter));
    host.graces
        .push(Grace::single(Pitch::new(Step::F, 0, 4), NoteValue::Eighth));
    let score = scored(vec![vec![Event::Chord(host)]]);
    let (grace, main) = match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => (chord.graces[0].notes[0].id, chord.notes[0].id),
        Event::Rest(_) => panic!("a chord was written"),
    };
    let before = score.clone();
    let mut session = opened(score, font);

    press(&mut session, &[grace], Accidental::Sharp);
    assert_eq!(spelling(&session, grace), (1, Some(Accidental::Sharp)));
    assert_eq!(spelling(&session, main), (0, Some(Accidental::Natural)));

    press(&mut session, &[grace], Accidental::Sharp);
    assert_eq!(session.score(), &before);
}

#[test]
fn accidental_toggle_gives_an_unpitched_note_the_sign_alone() {
    let font = font_or_skip!();
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord.notes = vec![Note::placed(NotePlacement::Unpitched {
        display: None,
        sound: None,
    })];
    let score = scored(vec![vec![Event::Chord(chord)]]);
    let note = chord_ids(&score, 0, 0).1[0];
    let before = score.clone();
    let mut session = opened(score, font);

    let commands = session
        .accidental_toggle(&[note], Accidental::Sharp)
        .expect("a sharp goes on");
    assert_eq!(
        commands,
        vec![Command::SetAccidental {
            note,
            accidental: Some(Accidental::Sharp),
        }]
    );
    session.apply(commands).expect("the edit applies");
    press(&mut session, &[note], Accidental::Sharp);
    assert_eq!(session.score(), &before);
}

#[test]
fn accidental_toggle_is_one_undo_step() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::F), quarter_at(Step::F)]]);
    let note = chord_ids(&score, 0, 0).1[0];
    let before = score.clone();
    let mut session = opened(score, font);

    press(&mut session, &[note], Accidental::Sharp);
    session.undo().expect("there is something to undo");
    assert_eq!(session.score(), &before);
    assert!(!session.can_undo());
}

/// The first bar's first voice as (is a rest, duration), which is what a
/// change of value rewrites.
fn rhythm(session: &Session) -> Vec<(bool, Duration)> {
    session.score().parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => (false, chord.duration),
            Event::Rest(rest) => (true, rest.duration),
        })
        .collect()
}

#[test]
fn a_dot_follows_the_first_chord() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            rest_of(NoteValue::Half),
        ],
        vec![Event::Chord(Chord::single(
            Pitch::new(Step::F, 0, 4),
            Duration::Measure,
        ))],
    ]);
    let ids: Vec<Id> = (0..2).map(|index| chord_ids(&score, 0, index).0).collect();
    let whole = chord_ids(&score, 1, 0).0;
    let mut session = opened(score, font);
    let quarter = Duration::new(NoteValue::Quarter);
    let dotted = Duration::dotted(NoteValue::Quarter, 1);

    // The first has no dot, so both take one, and the half rest after them
    // gives up the room.
    let commands = session
        .dot_toggle(&ids, 1)
        .expect("the quarters are dotted");
    session.apply(commands).expect("the edit applies");
    assert_eq!(
        rhythm(&session),
        vec![(false, dotted), (false, dotted), (true, quarter)]
    );

    // The first has one, so the dot comes off it alone; the second moves up
    // to meet it and the silence joins the rest at the end.
    let commands = session.dot_toggle(&ids[..1], 1).expect("the dot comes off");
    session.apply(commands).expect("the edit applies");
    assert_eq!(
        rhythm(&session),
        vec![
            (false, quarter),
            (false, dotted),
            (true, Duration::new(NoteValue::Eighth)),
            (true, quarter),
        ]
    );

    // A selection with no written value has nothing to dot.
    assert_eq!(session.dot_toggle(&[whole], 1), Ok(Vec::new()));
}

#[test]
fn double_dot_goes_on_and_off() {
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        rest_of(NoteValue::Half),
    ]]);
    let ids: Vec<Id> = (0..2).map(|index| chord_ids(&score, 0, index).0).collect();
    let mut session = opened(score, font_or_skip!());
    let quarter = Duration::new(NoteValue::Quarter);
    let two = Duration::dotted(NoteValue::Quarter, 2);
    let without = [
        (false, quarter),
        (false, quarter),
        (true, Duration::new(NoteValue::Half)),
    ];
    let with = [
        (false, two),
        (false, two),
        (true, Duration::new(NoteValue::Eighth)),
    ];
    assert!(!session.marked(&ids).double_dot);

    let change = session.dot_toggle(&ids, 2);
    rewrite(&mut session, change);
    assert_eq!(rhythm(&session), with);
    assert!(session.marked(&ids).double_dot);

    let change = session.dot_toggle(&ids, 2);
    rewrite(&mut session, change);
    assert_eq!(rhythm(&session), without);

    // The key takes both dots off.
    let change = session.dot_toggle(&ids, 2);
    rewrite(&mut session, change);
    let change = session.dot_toggle(&ids, 1);
    rewrite(&mut session, change);
    assert_eq!(rhythm(&session), without);

    // The tick needs two dots on every one, and a value to have them on.
    let change = session.dot_toggle(&ids[..1], 2);
    rewrite(&mut session, change);
    assert!(session.marked(&ids[..1]).double_dot);
    assert!(!session.marked(&ids).double_dot);
    assert!(!session.marked(&[]).double_dot);
}

#[test]
fn double_dot_replaces_one_dot() {
    let score = scored(vec![vec![
        Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::dotted(NoteValue::Quarter, 1),
        )),
        rest_of(NoteValue::Eighth),
        quarter_at(Step::D),
        rest_of(NoteValue::Quarter),
    ]]);
    let ids = [chord_ids(&score, 0, 0).0, chord_ids(&score, 0, 2).0];
    let mut session = opened(score, font_or_skip!());

    // One dot is not two, so both take two.
    assert!(!session.marked(&ids[..1]).double_dot);
    let change = session.dot_toggle(&ids, 2);
    rewrite(&mut session, change);

    let two = Duration::dotted(NoteValue::Quarter, 2);
    assert_eq!(
        rhythm(&session),
        vec![
            (false, two),
            (true, Duration::new(NoteValue::Sixteenth)),
            (false, two),
            (true, Duration::new(NoteValue::Sixteenth)),
        ]
    );
}

#[test]
fn double_dot_does_what_its_tick_says() {
    let two = Duration::dotted(NoteValue::Quarter, 2);
    let score = scored(vec![vec![
        Event::Chord(Chord::single(Pitch::new(Step::C, 0, 4), two)),
        rest_of(NoteValue::Sixteenth),
        quarter_at(Step::D),
        rest_of(NoteValue::Quarter),
    ]]);
    let (first, second) = (chord_ids(&score, 0, 0).0, chord_ids(&score, 0, 2).0);
    let rest = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font_or_skip!());

    // A rest beside a note takes no dots, so it has no say in the tick.
    assert!(session.marked(&[first, rest]).double_dot);
    // One note without them: no tick, and the other keeps its own.
    assert!(!session.marked(&[first, second]).double_dot);
    let change = session.dot_toggle(&[first, second], 2);
    rewrite(&mut session, change);

    assert_eq!(
        rhythm(&session),
        vec![
            (false, two),
            (true, Duration::new(NoteValue::Sixteenth)),
            (false, two),
            (true, Duration::new(NoteValue::Sixteenth)),
        ]
    );
    assert!(session.marked(&[first, second]).double_dot);
}

#[test]
fn double_dot_without_room_is_refused() {
    let eighth = Duration::new(NoteValue::Eighth);
    let score = scored(vec![vec![
        quarter_at(Step::C),
        rest_of(NoteValue::Eighth),
        quarter_at(Step::D),
        quarter_at(Step::E),
        Event::Chord(Chord::single(Pitch::new(Step::F, 0, 4), eighth)),
    ]]);
    let first = chord_ids(&score, 0, 0).0;
    let session = opened(score, font_or_skip!());

    // The eighth rest is room for one dot and not for two.
    assert!(session.dot_toggle(&[first], 1).is_ok());
    assert_eq!(session.dot_toggle(&[first], 2), Err(RhythmRefusal::NoRoom));
}

#[test]
fn double_dot_inside_a_tuplet() {
    let score = tuplet_bar(
        flagged(vec![
            member(Some(Step::C), NoteValue::Quarter),
            member(None, NoteValue::Quarter),
            member(None, NoteValue::Quarter),
        ]),
        vec![rest_of(NoteValue::Half)],
    );
    let first = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font_or_skip!());

    let change = session.dot_toggle(&[first], 2);
    rewrite(&mut session, change);
    let outside = (true, Duration::new(NoteValue::Half));
    assert_eq!(
        rhythm(&session),
        vec![
            (false, in_triplet(NoteValue::Quarter, 2)),
            (true, in_triplet(NoteValue::Sixteenth, 0)),
            (true, in_triplet(NoteValue::Quarter, 0)),
            outside,
        ]
    );
    assert!(session.marked(&[first]).double_dot);

    let change = session.dot_toggle(&[first], 2);
    rewrite(&mut session, change);
    let quarter_rest = (true, in_triplet(NoteValue::Quarter, 0));
    assert_eq!(
        rhythm(&session),
        vec![
            (false, in_triplet(NoteValue::Quarter, 0)),
            quarter_rest,
            quarter_rest,
            outside,
        ]
    );

    // With notes in the other two places there is none.
    let notes = [Step::C, Step::D, Step::E].map(|step| member(Some(step), NoteValue::Quarter));
    let score = tuplet_bar(flagged(notes.to_vec()), vec![rest_of(NoteValue::Half)]);
    let first = event_id(&score, 0, 0, 0);
    let session = opened(score, font_or_skip!());
    assert_eq!(
        session.dot_toggle(&[first], 2),
        Err(RhythmRefusal::NoRoomInTuplet)
    );
}

#[test]
fn dotted_rest_takes_room_from_the_rests_after_it() {
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ],
        vec![
            quarter_at(Step::D),
            quarter_at(Step::E),
            quarter_at(Step::F),
            rest_of(NoteValue::Quarter),
        ],
        vec![Event::Rest(Rest::new(Duration::Measure))],
    ]);
    let rest = event_id(&score, 0, 0, 1);
    let last = event_id(&score, 1, 0, 3);
    let whole = event_id(&score, 2, 0, 0);
    let mut session = opened(score, font_or_skip!());
    let note = (false, Duration::new(NoteValue::Quarter));
    let written = rhythm(&session);

    let change = session.dot_toggle(&[rest], 1);
    rewrite(&mut session, change);
    assert_eq!(
        rhythm(&session),
        vec![
            note,
            (true, Duration::dotted(NoteValue::Quarter, 1)),
            (true, Duration::new(NoteValue::Eighth)),
            (true, Duration::new(NoteValue::Quarter)),
        ]
    );
    let change = session.dot_toggle(&[rest], 1);
    rewrite(&mut session, change);
    assert_eq!(rhythm(&session), written);

    // The menu's two dots, ticked like a chord's.
    assert!(!session.marked(&[rest]).double_dot);
    let change = session.dot_toggle(&[rest], 2);
    rewrite(&mut session, change);
    assert_eq!(
        rhythm(&session)[1],
        (true, Duration::dotted(NoteValue::Quarter, 2))
    );
    assert!(session.marked(&[rest]).double_dot);
    let change = session.dot_toggle(&[rest], 2);
    rewrite(&mut session, change);
    assert_eq!(rhythm(&session), written);

    // Nothing is left after the last rest of a full bar.
    assert_eq!(session.dot_toggle(&[last], 1), Err(RhythmRefusal::NoRoom));
    // A whole-measure rest has no value to dot.
    assert_eq!(session.dot_toggle(&[whole], 1), Ok(Vec::new()));
    assert!(!session.marked(&[whole]).double_dot);
}

#[test]
fn dotted_rest_held_beside_another_keeps_its_dot() {
    let dotted = Duration::dotted(NoteValue::Quarter, 1);
    let score = scored(vec![vec![
        rest_of(NoteValue::Quarter),
        Event::Rest(Rest::new(dotted)),
        rest_of(NoteValue::Eighth),
        rest_of(NoteValue::Quarter),
    ]]);
    let ids = [event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 1)];
    let mut session = opened(score, font_or_skip!());

    // The first takes a dot, and the push passes over the second.
    let change = session.dot_toggle(&ids, 1);
    rewrite(&mut session, change);
    assert_eq!(
        rhythm(&session),
        vec![
            (true, dotted),
            (true, dotted),
            (true, Duration::new(NoteValue::Quarter)),
        ]
    );
    assert_eq!(event_id(session.score(), 0, 0, 1), ids[1]);
}

#[test]
fn dotted_rest_inside_a_tuplet() {
    let score = tuplet_bar(
        flagged(vec![
            member(Some(Step::C), NoteValue::Quarter),
            member(None, NoteValue::Quarter),
            member(None, NoteValue::Quarter),
        ]),
        vec![rest_of(NoteValue::Half)],
    );
    let middle = event_id(&score, 0, 0, 1);
    let last = event_id(&score, 0, 0, 2);
    let mut session = opened(score, font_or_skip!());
    let written = rhythm(&session);

    // Nothing inside follows the last member, and the half rest is outside.
    assert_eq!(
        session.dot_toggle(&[last], 1),
        Err(RhythmRefusal::NoRoomInTuplet)
    );

    let change = session.dot_toggle(&[middle], 1);
    rewrite(&mut session, change);
    assert_eq!(
        rhythm(&session),
        vec![
            (false, in_triplet(NoteValue::Quarter, 0)),
            (true, in_triplet(NoteValue::Quarter, 1)),
            (true, in_triplet(NoteValue::Eighth, 0)),
            (true, Duration::new(NoteValue::Half)),
        ]
    );
    let change = session.dot_toggle(&[middle], 1);
    rewrite(&mut session, change);
    assert_eq!(rhythm(&session), written);
}

#[test]
fn dotted_rest_is_left_alone_beside_a_selected_note() {
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ],
        vec![Event::Chord(Chord::single(
            Pitch::new(Step::F, 0, 4),
            Duration::Measure,
        ))],
    ]);
    let note = chord_ids(&score, 0, 0).0;
    let rest = event_id(&score, 0, 0, 1);
    let whole = chord_ids(&score, 1, 0).0;
    let mut session = opened(score, font_or_skip!());

    // A chord without a written value still keeps the rest out of it.
    assert_eq!(session.dot_toggle(&[whole, rest], 1), Ok(Vec::new()));

    let change = session.dot_toggle(&[rest, note], 1);
    rewrite(&mut session, change);
    assert_eq!(
        rhythm(&session),
        vec![
            (false, Duration::dotted(NoteValue::Quarter, 1)),
            (true, Duration::new(NoteValue::Eighth)),
            (true, Duration::new(NoteValue::Half)),
        ]
    );
}

/// `value`, `dots` times dotted, under a triplet's ratio.
fn in_triplet(value: NoteValue, dots: u8) -> Duration {
    Duration::dotted(value, dots).with_tuplet(TupletRatio::new(3, 2))
}

/// A member of a triplet: a note, or a rest where there is no step.
fn member(step: Option<Step>, value: NoteValue) -> Event {
    let duration = in_triplet(value, 0);
    match step {
        Some(step) => Event::Chord(Chord::single(Pitch::new(step, 0, 4), duration)),
        None => Event::Rest(Rest::new(duration)),
    }
}

/// `members` with the flags of one tuplet on its two ends.
fn flagged(mut members: Vec<Event>) -> Vec<Event> {
    match members.first_mut() {
        Some(Event::Chord(chord)) => chord.tuplet_start = true,
        Some(Event::Rest(rest)) => rest.tuplet_start = true,
        None => {}
    }
    match members.last_mut() {
        Some(Event::Chord(chord)) => chord.tuplet_stop = true,
        Some(Event::Rest(rest)) => rest.tuplet_stop = true,
        None => {}
    }
    members
}

/// One bar of four-four: the tuplet, then `after`.
fn tuplet_bar(tuplet: Vec<Event>, after: Vec<Event>) -> Score {
    scored(vec![tuplet.into_iter().chain(after).collect()])
}

/// Three flagged triplet eighths, a quarter and a half rest.
fn triplet_score() -> Score {
    let notes = [Step::C, Step::D, Step::E].map(|step| member(Some(step), NoteValue::Eighth));
    tuplet_bar(
        flagged(notes.to_vec()),
        vec![quarter_at(Step::F), rest_of(NoteValue::Half)],
    )
}

/// Applies a change that fits, holding it to the invariants.
fn rewrite(session: &mut Session, change: Result<Vec<Command>, RhythmRefusal>) {
    let commands = change.expect("there is room");
    kept(session, |session| {
        session.apply(commands).expect("the edit applies")
    });
}

#[test]
fn tuplet_member_keeps_its_ratio() {
    let score = triplet_score();
    let middle = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font_or_skip!());

    let change = session.revaluing(&[middle], NoteValue::Sixteenth);
    rewrite(&mut session, change);

    let eighth = in_triplet(NoteValue::Eighth, 0);
    let after = [
        (false, Duration::new(NoteValue::Quarter)),
        (true, Duration::new(NoteValue::Half)),
    ];
    let mut expected = vec![
        (false, eighth),
        (false, in_triplet(NoteValue::Sixteenth, 0)),
        (false, eighth),
        (true, in_triplet(NoteValue::Sixteenth, 0)),
    ];
    expected.extend(after);
    assert_eq!(rhythm(&session), expected);

    let change = session.dot_toggle(&[middle], 1);
    rewrite(&mut session, change);

    expected[1] = (false, in_triplet(NoteValue::Sixteenth, 1));
    expected[3] = (true, in_triplet(NoteValue::ThirtySecond, 0));
    assert_eq!(rhythm(&session), expected);
}

#[test]
fn tuplet_member_takes_room_from_the_rests_inside() {
    let quarter = in_triplet(NoteValue::Quarter, 0);
    let after = || vec![quarter_at(Step::F), rest_of(NoteValue::Half)];
    let plain = [
        (false, Duration::new(NoteValue::Quarter)),
        (true, Duration::new(NoteValue::Half)),
    ];

    // A rest between two notes gives up its place to the first.
    let score = tuplet_bar(
        flagged(vec![
            member(Some(Step::C), NoteValue::Eighth),
            member(None, NoteValue::Eighth),
            member(Some(Step::E), NoteValue::Eighth),
        ]),
        after(),
    );
    let first = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font_or_skip!());
    let change = session.revaluing(&[first], NoteValue::Quarter);
    rewrite(&mut session, change);
    let mut expected = vec![(false, quarter), (false, in_triplet(NoteValue::Eighth, 0))];
    expected.extend(plain);
    assert_eq!(rhythm(&session), expected);

    // The rest that closed the tuplet goes, and the note before it closes it.
    let score = tuplet_bar(
        flagged(vec![
            member(Some(Step::C), NoteValue::Eighth),
            member(Some(Step::D), NoteValue::Eighth),
            member(None, NoteValue::Eighth),
        ]),
        after(),
    );
    let second = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font_or_skip!());
    let change = session.revaluing(&[second], NoteValue::Quarter);
    rewrite(&mut session, change);
    let mut expected = vec![(false, in_triplet(NoteValue::Eighth, 0)), (false, quarter)];
    expected.extend(plain);
    assert_eq!(rhythm(&session), expected);

    // One note left alone in its tuplet opens and closes it.
    let score = tuplet_bar(
        flagged(vec![
            member(Some(Step::C), NoteValue::Quarter),
            member(None, NoteValue::Eighth),
        ]),
        after(),
    );
    let only = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font_or_skip!());
    let change = session.dot_toggle(&[only], 1);
    rewrite(&mut session, change);
    let mut expected = vec![(false, in_triplet(NoteValue::Quarter, 1))];
    expected.extend(plain);
    assert_eq!(rhythm(&session), expected);
    let chord = chord_at(&session, 0);
    assert!(chord.tuplet_start && chord.tuplet_stop);
}

#[test]
fn tuplet_member_shortened_leaves_a_rest_at_the_end() {
    let notes = [Step::C, Step::D, Step::E].map(|step| member(Some(step), NoteValue::Quarter));
    let score = tuplet_bar(flagged(notes.to_vec()), vec![rest_of(NoteValue::Half)]);
    let middle = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font_or_skip!());

    let change = session.revaluing(&[middle], NoteValue::Sixteenth);
    rewrite(&mut session, change);

    // The third note moves earlier, and the silence is spelled from where it
    // ends, counted from the start of the tuplet.
    let quarter = in_triplet(NoteValue::Quarter, 0);
    assert_eq!(
        rhythm(&session),
        vec![
            (false, quarter),
            (false, in_triplet(NoteValue::Sixteenth, 0)),
            (false, quarter),
            (true, in_triplet(NoteValue::Sixteenth, 0)),
            (true, in_triplet(NoteValue::Eighth, 0)),
            (true, Duration::new(NoteValue::Half)),
        ]
    );
}

#[test]
fn tuplet_member_keeps_a_rest_that_says_something() {
    let mut held = member(None, NoteValue::Eighth);
    *held.fermata_mut() = Some(Fermata::default());
    let dynamic = directed(member(None, NoteValue::Eighth), "p");
    let mut changing = member(None, NoteValue::Eighth);
    *changing.clef_change_mut() = Some(Clef::BASS);

    for silent in [held, dynamic, changing] {
        let score = tuplet_bar(
            flagged(vec![
                member(Some(Step::C), NoteValue::Eighth),
                silent.clone(),
                member(Some(Step::E), NoteValue::Eighth),
            ]),
            vec![quarter_at(Step::F), rest_of(NoteValue::Half)],
        );
        let (first, kept_rest) = (event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 1));
        let mut session = opened(score, font_or_skip!());

        assert_eq!(
            session.revaluing(&[first], NoteValue::Quarter),
            Err(RhythmRefusal::NoRoomInTuplet)
        );

        // It moves earlier with what follows, and keeps what it says.
        let change = session.revaluing(&[first], NoteValue::Sixteenth);
        rewrite(&mut session, change);
        let events = voice_events(&session, 0, 0);
        assert_eq!(events[1].id(), kept_rest);
        assert_eq!(events[1].fermata(), silent.fermata());
        assert_eq!(events[1].directions(), silent.directions());
        assert_eq!(events[1].clef_change(), silent.clef_change());
        assert_eq!(
            events[3].duration(),
            in_triplet(NoteValue::Sixteenth, 0),
            "the silence goes to the end of the tuplet"
        );
    }
}

#[test]
fn tuplet_member_changes_with_a_plain_chord_of_its_bar() {
    let half = || {
        Event::Chord(Chord::single(
            Pitch::new(Step::G, 0, 4),
            Duration::new(NoteValue::Half),
        ))
    };
    let bar = |third: Option<Step>| {
        let tuplet = flagged(vec![
            member(Some(Step::C), NoteValue::Eighth),
            member(Some(Step::D), NoteValue::Eighth),
            member(third, NoteValue::Eighth),
        ]);
        let mut events = vec![half()];
        events.extend(tuplet);
        events.push(rest_of(NoteValue::Quarter));
        scored(vec![events])
    };
    let eighth = in_triplet(NoteValue::Eighth, 0);

    // The bar's rests go after the tuplet, whose own last rest is taken up.
    let score = bar(None);
    let ids = [event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 2)];
    let mut session = opened(score, font_or_skip!());
    let change = session.revaluing(&ids, NoteValue::Quarter);
    rewrite(&mut session, change);
    assert_eq!(
        rhythm(&session),
        vec![
            (false, Duration::new(NoteValue::Quarter)),
            (false, eighth),
            (false, in_triplet(NoteValue::Quarter, 0)),
            (true, Duration::new(NoteValue::Half)),
        ]
    );

    // The tuplet's new rest stays ahead of the bar's, which follow one anchor.
    let score = bar(Some(Step::E));
    let ids = [event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 3)];
    let mut session = opened(score, font_or_skip!());
    let change = session.revaluing(&ids, NoteValue::Sixteenth);
    rewrite(&mut session, change);
    assert_eq!(
        rhythm(&session),
        vec![
            (false, Duration::new(NoteValue::Sixteenth)),
            (false, eighth),
            (false, eighth),
            (false, in_triplet(NoteValue::Sixteenth, 0)),
            (true, in_triplet(NoteValue::Sixteenth, 0)),
            (true, Duration::new(NoteValue::Sixteenth)),
            (true, Duration::new(NoteValue::Eighth)),
            (true, Duration::new(NoteValue::Half)),
        ]
    );
}

#[test]
fn tuplet_member_in_free_time_keeps_the_span() {
    let mut score = triplet_score();
    score.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    let middle = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font_or_skip!());

    assert_eq!(
        session.revaluing(&[middle], NoteValue::Quarter),
        Err(RhythmRefusal::NoRoomInTuplet)
    );
    let change = session.revaluing(&[middle], NoteValue::Sixteenth);
    rewrite(&mut session, change);

    assert_eq!(
        rhythm(&session)[3],
        (true, in_triplet(NoteValue::Sixteenth, 0))
    );
}

#[test]
fn tuplet_member_without_room_is_refused() {
    let no_room = Err(RhythmRefusal::NoRoomInTuplet);
    let score = triplet_score();
    let ids: Vec<Id> = (0..4).map(|index| event_id(&score, 0, 0, index)).collect();
    let session = opened(score, font_or_skip!());

    assert_eq!(session.revaluing(&ids[1..2], NoteValue::Quarter), no_room);
    assert_eq!(session.dot_toggle(&ids[1..2], 1), no_room);
    // The plain chord has room, but the batch is one.
    assert_eq!(session.revaluing(&ids[2..], NoteValue::Half), no_room);

    // A flag without a ratio says nothing about the room there is.
    let mut score = scored(vec![vec![quarter_at(Step::C), rest_of(NoteValue::Half)]]);
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        panic!("a chord")
    };
    chord.tuplet_start = true;
    let flag_only = chord.id;
    let session = opened(score, font_or_skip!());
    assert_eq!(session.revaluing(&[flag_only], NoteValue::Eighth), no_room);

    // Half of the shortest value is left, which no rest is.
    let shortest = NoteValue::TwoHundredFiftySixth;
    let score = tuplet_bar(
        flagged(vec![
            member(Some(Step::C), shortest),
            member(None, shortest),
            member(Some(Step::E), shortest),
        ]),
        Vec::new(),
    );
    let first = event_id(&score, 0, 0, 0);
    let session = opened(score, font_or_skip!());
    assert_eq!(session.dot_toggle(&[first], 1), no_room);
}

#[test]
fn tuplet_member_of_the_same_value_changes_nothing() {
    let score = triplet_score();
    let ids: Vec<Id> = (0..3).map(|index| event_id(&score, 0, 0, index)).collect();
    let session = opened(score, font_or_skip!());

    assert_eq!(session.revaluing(&ids, NoteValue::Eighth), Ok(Vec::new()));
}

#[test]
fn tuplet_member_without_flags_stays_without() {
    let notes = [Step::C, Step::D, Step::E].map(|step| member(Some(step), NoteValue::Eighth));
    let score = tuplet_bar(
        notes.to_vec(),
        vec![quarter_at(Step::F), rest_of(NoteValue::Half)],
    );
    let last = event_id(&score, 0, 0, 2);
    let mut session = opened(score, font_or_skip!());

    let change = session.revaluing(&[last], NoteValue::Sixteenth);
    rewrite(&mut session, change);

    let events = voice_events(&session, 0, 0);
    assert_eq!(events[3].duration(), in_triplet(NoteValue::Sixteenth, 0));
    let span: Beats = events[..4]
        .iter()
        .map(|event| event.whole_notes(&TimeSignature::new(4, 4)))
        .sum();
    assert_eq!(span, beats(1, 4));
    assert!(events.iter().all(|event| match event {
        Event::Chord(chord) => !chord.tuplet_start && !chord.tuplet_stop,
        Event::Rest(rest) => !rest.tuplet_start && !rest.tuplet_stop,
    }));
}

#[test]
fn tremolo_and_tuplet_member_refuse_apart() {
    let no_room = Err(RhythmRefusal::NoRoomInTuplet);
    // A tremolo pair and a triplet side by side are not one block.
    let mut events = tremolo_pair_score(3).parts[0].staves[0].measures[0].voices[0]
        .events
        .clone();
    events.pop();
    events.extend(flagged(
        [Step::F, Step::G, Step::A]
            .map(|step| member(Some(step), NoteValue::Eighth))
            .to_vec(),
    ));
    events.push(rest_of(NoteValue::Quarter));
    let score = scored(vec![events]);
    let pair = event_id(&score, 0, 0, 1);
    let triplet = event_id(&score, 0, 0, 2);
    let mut session = opened(score, font_or_skip!());

    assert_eq!(session.revaluing(&[pair], NoteValue::Quarter), no_room);
    assert_eq!(session.dot_toggle(&[pair], 1), no_room);
    // The value it is written in is no new one.
    assert_eq!(session.revaluing(&[pair], NoteValue::Half), Ok(Vec::new()));
    assert_eq!(
        session.revaluing(&[pair, triplet], NoteValue::Sixteenth),
        no_room
    );

    let before = voice_events(&session, 0, 0)[..2].to_vec();
    let change = session.revaluing(&[triplet], NoteValue::Sixteenth);
    rewrite(&mut session, change);
    assert_eq!(voice_events(&session, 0, 0)[..2], before);
}

#[test]
fn a_longer_value_does_not_overfill_a_bar() {
    let font = font_or_skip!();
    let full = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]]);
    let ids: Vec<Id> = (0..4).map(|index| chord_ids(&full, 0, index).0).collect();
    let mut session = opened(full, font);
    let quarter = Duration::new(NoteValue::Quarter);

    // Four quarters fill 4/4: nothing after any of them can give way.
    let no_room = Err(RhythmRefusal::NoRoom);
    assert_eq!(session.dot_toggle(&ids[..1], 1), no_room);
    assert_eq!(session.dot_toggle(&ids[3..], 1), no_room);
    assert_eq!(session.revaluing(&ids[1..2], NoteValue::Half), no_room);

    // A shorter value pulls what follows earlier, as deleting does, and the
    // bar is filled up again at its end.
    let commands = session
        .revaluing(&ids[..1], NoteValue::Eighth)
        .expect("an eighth fits");
    session.apply(commands).expect("the edit applies");
    let eighth = Duration::new(NoteValue::Eighth);
    assert_eq!(
        rhythm(&session),
        vec![
            (false, eighth),
            (false, quarter),
            (false, quarter),
            (false, quarter),
            (true, eighth),
        ]
    );

    // A rest in the middle of the bar takes up the push, and what follows it
    // stays where it was.
    let score = scored(vec![vec![
        quarter_at(Step::C),
        rest_of(NoteValue::Quarter),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]]);
    let first = chord_ids(&score, 0, 0).0;
    let mut session = opened(score, font_or_skip!());
    let commands = session.dot_toggle(&[first], 1).expect("the rest gives way");
    session.apply(commands).expect("the edit applies");
    assert_eq!(
        rhythm(&session),
        vec![
            (false, Duration::dotted(NoteValue::Quarter, 1)),
            (true, eighth),
            (false, quarter),
            (false, quarter),
        ]
    );
    // Taking the dot off gives the rest back where it was.
    let commands = session.dot_toggle(&[first], 1).expect("the dot comes off");
    session.apply(commands).expect("the edit applies");
    assert_eq!(
        rhythm(&session),
        vec![
            (false, quarter),
            (true, quarter),
            (false, quarter),
            (false, quarter)
        ]
    );
}

#[test]
fn a_change_needing_an_unwritable_rest_is_refused() {
    let font = font_or_skip!();
    // A lone triplet eighth leaves what follows off the grid, where no written
    // rest says what a change would free.
    let member = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
    let score = scored(vec![vec![
        Event::Chord(Chord::single(Pitch::new(Step::C, 0, 4), member)),
        quarter_at(Step::D),
        rest_of(NoteValue::Half),
    ]]);
    let note = chord_ids(&score, 0, 1).0;
    let session = opened(score, font);

    let no_room = Err(RhythmRefusal::NoRoom);
    assert_eq!(session.dot_toggle(&[note], 1), no_room);
    assert_eq!(session.revaluing(&[note], NoteValue::Eighth), no_room);
}

#[test]
fn an_automatic_stem_flips_away_from_how_it_is_drawn() {
    let font = font_or_skip!();
    let mut explicit = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    explicit.stem = StemDirection::Up;
    let mut none = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    none.stem = StemDirection::None;
    let score = scored(vec![vec![
        // Below the middle line, so the engraver draws the stem up.
        quarter_at(Step::C),
        // Above it, so down.
        Event::Chord(Chord::single(
            Pitch::new(Step::B, 0, 5),
            Duration::new(NoteValue::Quarter),
        )),
        Event::Chord(explicit),
        Event::Chord(none),
    ]]);
    let ids: Vec<Id> = (0..4).map(|index| chord_ids(&score, 0, index).0).collect();
    let session = opened(score, font);

    let stem = |chord, stem| Command::SetStem { chord, stem };
    assert_eq!(
        session.stem_flip(&ids[..1]),
        Some(vec![stem(ids[0], StemDirection::Down)])
    );
    assert_eq!(
        session.stem_flip(&ids[1..2]),
        Some(vec![stem(ids[1], StemDirection::Up)])
    );
    assert_eq!(
        session.stem_flip(&ids[2..3]),
        Some(vec![stem(ids[2], StemDirection::Down)])
    );

    // Every chord goes where the first leaves, rather than each from its own.
    assert_eq!(
        session.stem_flip(&ids[..2]),
        Some(vec![
            stem(ids[0], StemDirection::Down),
            stem(ids[1], StemDirection::Down)
        ])
    );

    // Nothing to flip where the first draws no stem.
    assert_eq!(session.stem_flip(&ids[3..]), None);
    assert_eq!(session.stem_flip(&[]), None);

    // Back to automatic, from wherever each stood, and not at all where it
    // already is.
    assert_eq!(
        session.stem_auto(&ids),
        Some(vec![
            stem(ids[2], StemDirection::Automatic),
            stem(ids[3], StemDirection::Automatic)
        ])
    );
    assert_eq!(session.stem_auto(&ids[..2]), None);
}

#[test]
fn a_whole_note_draws_no_stem_to_flip() {
    let font = font_or_skip!();
    let score = scored(vec![vec![Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 4),
        Duration::new(NoteValue::Whole),
    ))]]);
    let (chord, _) = chord_ids(&score, 0, 0);
    let session = opened(score, font);

    assert_eq!(session.stem_flip(&[chord]), None);
}

#[test]
fn a_head_is_set_on_every_held_note_that_differs() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        chord_of_steps(&[Step::C, Step::E], Duration::new(NoteValue::Quarter)),
        rest_of(NoteValue::Half),
    ]]);
    let (chord, notes) = chord_ids(&score, 0, 0);
    let mut session = opened(score, font);

    let head = |note, head| Command::SetNotehead { note, head };
    // A chord answers through its notes, and the rest is not a note.
    let commands = session
        .reheading(&[chord, notes[1]], NoteheadShape::X)
        .expect("the heads change");
    assert_eq!(commands, vec![head(notes[1], NoteheadShape::X)]);
    session.apply(commands).expect("the edit applies");
    assert_eq!(session.reheading(&notes[1..], NoteheadShape::X), None);
}

#[test]
fn another_head_on_a_drum_drops_the_sound_its_source_gave() {
    let font = font_or_skip!();
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::PERCUSSION],
        measures: 1,
        ..Blank::default()
    });
    let display = Some((Step::C, 5));
    let mut snare = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    snare.notes[0].placement = NotePlacement::Unpitched {
        display,
        sound: Some(38),
    };
    score.parts[0].staves[0].measures[0].voices[0].events = vec![Event::Chord(snare)];
    score.assign_ids();
    let note = note_id_at(&score, 0, 0, 0, 0);
    let mut session = opened(score, font);

    let commands = session
        .reheading(&[note], NoteheadShape::X)
        .expect("a normal head changes to an X");
    session.apply(commands).expect("the batch applies");
    let sound_of = |session: &Session| {
        let held = session.score().note(note).expect("the note is still there");
        (held.head, held.placement)
    };
    assert_eq!(
        sound_of(&session),
        (
            NoteheadShape::X,
            NotePlacement::Unpitched {
                display,
                sound: None
            }
        )
    );
    session.undo().expect("one step to undo");
    assert_eq!(
        sound_of(&session),
        (
            NoteheadShape::Normal,
            NotePlacement::Unpitched {
                display,
                sound: Some(38)
            }
        )
    );
}

#[test]
fn a_value_sets_chords_and_grace_groups_in_one_batch() {
    let font = font_or_skip!();
    let score = fixture(include_str!(
        "../../otofu-musicxml/tests/fixtures/grace_notes.musicxml"
    ));
    let (chord, group, grace) = match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => (chord.id, chord.graces[0].id, chord.graces[0].notes[0].id),
        Event::Rest(_) => panic!("the fixture should open on a chord"),
    };
    let mut session = opened(score, font);

    let commands = session
        .revaluing(&[chord, grace], NoteValue::Sixteenth)
        .expect("both change");
    // Rests that refill the bar come along; the two changes are what matter.
    assert!(commands.contains(&Command::SetDuration {
        event: chord,
        duration: Duration::new(NoteValue::Sixteenth)
    }));
    assert!(commands.contains(&Command::SetGraceValue {
        grace: group,
        value: NoteValue::Sixteenth
    }));
    let changed = session.apply(commands).expect("one batch applies");
    assert!(!changed.redraw.is_empty());
    assert_eq!(
        session.read(group),
        Some(Reading::Grace {
            value: NoteValue::Sixteenth,
            slash: true
        })
    );
    assert!(matches!(
        session.read(chord),
        Some(Reading::Chord { duration, .. }) if duration == Duration::new(NoteValue::Sixteenth)
    ));

    // One undo takes back the whole gesture.
    session.undo().expect("undoable");
    assert_eq!(
        session.read(group),
        Some(Reading::Grace {
            value: NoteValue::Eighth,
            slash: true
        })
    );

    // Already there, so nothing to do.
    assert_eq!(
        session.revaluing(&[group], NoteValue::Eighth),
        Ok(Vec::new())
    );
}

#[test]
fn a_click_in_entry_mode_places_a_note() {
    let font = font_or_skip!();
    let mut score = imported();
    score.parts[0].staves[0].measures[0].voices.clear();
    let mut session = opened(score, font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let point = Point::new(0.5 * (bar.columns[0].x + bar.columns[1].x), staff.top + 2.0);

    // What the click takes is what putting that chord at that spot takes.
    let spot = spot_of(&session, point.x, point.y);
    let placement = session.placement_at(spot).expect("the spot is on a staff");
    let entry = session
        .placing(
            0,
            point,
            NoteValue::Quarter,
            None,
            EntryMode::Overwrite,
            false,
        )
        .expect("the point is on the staff");
    assert_eq!(entry.onset, beats(1, 2));
    session.apply(entry.commands).expect("the bar takes it");

    let voice = &session.score().parts[0].staves[0].measures[0].voices[0];
    let Event::Chord(placed) = &voice.events[1] else {
        panic!("the note should stand where the click fell");
    };
    assert_eq!(placed.duration, Duration::new(NoteValue::Quarter));
    assert_eq!(placed.notes.len(), 1);
    assert_eq!(placed.notes[0].placement, placement);

    // Off every staff there is nowhere to put it, and so is a page that is not
    // there.
    assert_eq!(
        session.placing(
            0,
            Point::new(-50.0, -50.0),
            NoteValue::Quarter,
            None,
            EntryMode::Overwrite,
            false
        ),
        None
    );
    assert_eq!(
        session.placing(
            9,
            point,
            NoteValue::Quarter,
            None,
            EntryMode::Overwrite,
            false
        ),
        None
    );
}

/// The pitch a click `down` from the top line of the first staff enters, in
/// the middle of its first bar.
fn entered_at(session: &Session, down: f32) -> Option<(Step, i8)> {
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let point = Point::new(0.5 * (bar.left + bar.right), staff.top + down);
    let entry = session.placing(
        0,
        point,
        NoteValue::Quarter,
        None,
        EntryMode::Overwrite,
        false,
    )?;
    let mut score = session.score().clone();
    score
        .apply_all(entry.commands)
        .expect("the bar takes the note");
    let pitch = score.note(entry.entered[0])?.pitch()?;
    Some((pitch.step, pitch.octave))
}

#[test]
fn a_click_far_from_a_staff_enters_a_note_on_its_ledger_lines() {
    let session = opened(scored(vec![Vec::new()]), font_or_skip!());
    for (down, pitch) in [
        (-3.0, (Step::E, 6)),
        (-4.0, (Step::G, 6)),
        (-5.0, (Step::B, 6)),
        (-5.5, (Step::C, 7)),
        (6.0, (Step::A, 3)),
        (9.0, (Step::B, 2)),
        (9.5, (Step::A, 2)),
    ] {
        assert_eq!(entered_at(&session, down), Some(pitch), "{down}");
    }
    assert_eq!(entered_at(&session, -6.0), None);
    assert_eq!(entered_at(&session, 10.0), None);

    // Selecting takes no bar from paper off the staff.
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let above = Point::new(0.5 * (bar.left + bar.right), staff.top - 3.0);
    assert_eq!(session.bar_at(0, above), None);
    assert_eq!(session.hit(0, above, 0.5), None);
}

#[test]
fn a_click_on_a_heading_enters_no_note() {
    let font = font_or_skip!();
    let mut score = scored(vec![Vec::new(); 4]);
    score.info.title = Some("A title".into());
    score.info.composer = Some("A composer".into());
    score.info.arranger = Some("An arranger of some length".into());
    let session = opened(score, font);
    let page = &session.layout().pages[0];
    let staff = &page.systems[0].staves[0];
    let arranger = page
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content.starts_with("An arranger") => Some(text),
            _ => None,
        })
        .expect("the arranger is credited");
    // The lowest line of the heading stands within reach of the staff.
    let y = arranger.position.y - 0.5;
    assert!(staff.top - y < 5.5, "{y} above {}", staff.top);

    let on = Point::new(arranger.position.x - 2.0, y);
    assert_eq!(
        session.hit(0, on, 0.0).map(|target| target.role),
        Some(MarkRole::Heading)
    );
    assert_eq!(session.spot(0, on), None);
    // Level with it and clear of its letters, the staff is reached.
    let bar = &staff.measures[0];
    assert!(session.spot(0, Point::new(bar.left + 1.0, y)).is_some());
}

#[test]
fn a_note_is_found_on_the_page_it_is_drawn_on() {
    let font = font_or_skip!();
    let bar = vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ];
    let session = opened(scored(vec![bar; 300]), font);
    assert!(
        session.page_count() > 1,
        "the score stopped being long enough to prove this"
    );

    for page in [0, session.page_count() - 1] {
        let note = last_note_on(&session, page).expect("a note on the page");
        let (found, rect) = session.drawn_at(note).expect("a drawn note is found");
        assert_eq!(found, page);

        // Every box the id has on its page lies inside the answer, and the
        // notehead is one of them.
        let everything = Rect::new(-1e4, -1e4, 1e4, 1e4);
        let boxes: Vec<Rect> = session
            .within(page, everything)
            .into_iter()
            .filter(|target| target.source.id == note)
            .map(|target| target.rect)
            .collect();
        assert!(!boxes.is_empty());
        for each in boxes {
            assert!(
                rect.left <= each.left
                    && rect.top <= each.top
                    && rect.right >= each.right
                    && rect.bottom >= each.bottom,
                "{each:?} is outside {rect:?}"
            );
        }
    }

    // Nothing drawn answers to an id that names nothing.
    assert_eq!(session.drawn_at(Id::UNASSIGNED), None);
}

#[test]
fn a_rest_is_found_where_it_is_drawn() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::C), rest_of(NoteValue::Quarter)]]);
    let rest = score.parts[0].staves[0].measures[0].voices[0].events[1].id();
    let session = opened(score, font);

    let (page, rect) = session.drawn_at(rest).expect("a drawn rest is found");
    assert_eq!(page, 0);

    // A rest is one glyph, so the answer is that glyph's own box.
    let everything = Rect::new(-1e4, -1e4, 1e4, 1e4);
    let boxes: Vec<Rect> = session
        .within(0, everything)
        .into_iter()
        .filter(|target| target.source.id == rest)
        .map(|target| target.rect)
        .collect();
    assert_eq!(boxes, vec![rect]);
}

/// Every pick on the first page for `id` whose source is a mark of `kind`,
/// read from the engraved targets so that the encoding is exercised end to
/// end.
fn picks_of(session: &Session, id: Id, kind: Attached) -> Vec<(Source, MarkRole)> {
    session
        .within(0, Rect::new(-1e4, -1e4, 1e4, 1e4))
        .into_iter()
        .filter(|target| {
            target.source.id == id
                && target
                    .source
                    .attachment()
                    .is_some_and(|(found, _)| found == kind)
        })
        .map(|target| (target.source, target.role))
        .collect()
}

/// The picks of `id` drawn with `role`, whatever they are attached as.
fn picks_with(session: &Session, id: Id, role: MarkRole) -> Vec<(Source, MarkRole)> {
    session
        .within(0, Rect::new(-1e4, -1e4, 1e4, 1e4))
        .into_iter()
        .filter(|target| target.source.id == id && target.role == role)
        .map(|target| (target.source, target.role))
        .collect()
}

fn direction(kind: DirectionKind) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    }
}

/// A bar of one chord, whatever `mark` makes of it, and a quarter after it.
fn marked_bar(mark: impl FnOnce(&mut Chord)) -> Score {
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    mark(&mut chord);
    scored(vec![vec![Event::Chord(chord), quarter_at(Step::D)]])
}

fn first_chord(session: &Session) -> &Chord {
    match &voice_events(session, 0, 0)[0] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("the bar opens on a chord"),
    }
}

#[test]
fn erasure_of_two_articulations_is_one_command_and_selects_the_chord() {
    let font = font_or_skip!();
    let score = marked_bar(|chord| {
        chord.articulations = vec![
            Articulation::Staccato,
            Articulation::Accent,
            Articulation::BreathMark(BreathShape::Comma),
        ];
    });
    let chord = event_id(&score, 0, 0, 0);
    let notes = vec![
        note_id_at(&score, 0, 0, 0, 0),
        note_id_at(&score, 0, 0, 0, 1),
    ];
    let mut session = opened(score, font);

    let picks: Vec<_> = picks_of(&session, chord, Attached::Articulation)
        .into_iter()
        .filter(|(source, _)| source.attachment().is_some_and(|(_, index)| index != 1))
        .collect();
    assert_eq!(picks.len(), 2, "the staccato and the breath mark are drawn");

    let erasure = session.erasure(&picks).expect("marks are erasable");
    assert_eq!(
        erasure,
        Erasure {
            commands: vec![Command::SetArticulations {
                chord,
                articulations: vec![Articulation::Accent],
            }],
            owners: notes,
        }
    );
    session.apply(erasure.commands).expect("the batch applies");
    assert_eq!(
        first_chord(&session).articulations,
        vec![Articulation::Accent]
    );
    session.undo().expect("undoable");
    assert_eq!(first_chord(&session).articulations.len(), 3);
}

#[test]
fn erasure_takes_off_every_kind_of_mark() {
    type Setup = fn(&mut Chord);
    type Present = fn(&Chord) -> bool;
    let cases: Vec<(&str, Attached, Setup, Present)> = vec![
        (
            "bowing",
            Attached::Articulation,
            |chord| chord.articulations = vec![Articulation::DownBow],
            |chord| !chord.articulations.is_empty(),
        ),
        (
            "caesura",
            Attached::Articulation,
            |chord| chord.articulations = vec![Articulation::Caesura(CaesuraShape::Normal)],
            |chord| !chord.articulations.is_empty(),
        ),
        (
            "fermata",
            Attached::Fermata,
            |chord| chord.fermata = Some(Fermata::default()),
            |chord| chord.fermata.is_some(),
        ),
        (
            "ornament",
            Attached::Ornament,
            |chord| chord.ornament = Some(Ornament::new(OrnamentKind::Trill)),
            |chord| chord.ornament.is_some(),
        ),
        (
            "arpeggio",
            Attached::Arpeggio,
            |chord| chord.arpeggio = Some(Arpeggio::Rolled { direction: None }),
            |chord| chord.arpeggio.is_some(),
        ),
        (
            "tremolo",
            Attached::Tremolo,
            |chord| chord.tremolo = Some(Tremolo::single(3)),
            |chord| chord.tremolo.is_some(),
        ),
        (
            "dynamic",
            Attached::Direction,
            |chord| chord.directions = vec![direction(DirectionKind::Dynamic("mf".into()))],
            |chord| !chord.directions.is_empty(),
        ),
        (
            "words",
            Attached::Direction,
            |chord| {
                chord.directions = vec![direction(DirectionKind::Words {
                    text: "dolce".into(),
                    italic: true,
                    bold: false,
                    size: None,
                })]
            },
            |chord| !chord.directions.is_empty(),
        ),
    ];

    for (name, kind, setup, present) in cases {
        let score = marked_bar(setup);
        let chord = event_id(&score, 0, 0, 0);
        let notes = vec![
            note_id_at(&score, 0, 0, 0, 0),
            note_id_at(&score, 0, 0, 0, 1),
        ];
        let before = score.clone();
        let mut session = opened(score, font_or_skip!());

        let picks = picks_of(&session, chord, kind);
        assert!(!picks.is_empty(), "{name} is drawn");
        let erasure = session.erasure(&picks).expect("marks are erasable");
        assert_eq!(erasure.owners, notes, "{name}");
        session.apply(erasure.commands).expect("the batch applies");
        assert!(!present(first_chord(&session)), "{name} is still there");

        session.undo().expect("undoable");
        assert!(present(first_chord(&session)), "{name} did not come back");
        assert_eq!(session.score(), &before, "{name}");
    }

    // One curve beside a note goes alone, by the role it is drawn with.
    let held = [
        Articulation::Accent,
        Articulation::Scoop,
        Articulation::Falloff(SlideLength::Long),
    ];
    let score = marked_bar(|chord| chord.articulations = held.to_vec());
    let chord = event_id(&score, 0, 0, 0);
    let before = score.clone();
    let mut session = opened(score, font_or_skip!());
    let fall = (
        Source::attached(chord, Attached::Articulation, 2),
        MarkRole::Slide,
    );
    assert!(picks_of(&session, chord, Attached::Articulation).contains(&fall));
    let erasure = session.erasure(&[fall]).expect("a curve is erasable");
    session.apply(erasure.commands).expect("the batch applies");
    assert_eq!(first_chord(&session).articulations, held[..2]);
    session.undo().expect("undoable");
    assert_eq!(session.score(), &before);

    let score = marked_bar(|chord| {
        chord.notes[1].fingering = Some(Fingering {
            text: "3".into(),
            placement: None,
        });
    });
    let fingered = note_id_at(&score, 0, 0, 0, 1);
    let before = score.clone();
    let mut session = opened(score, font_or_skip!());
    let picks = picks_of(&session, fingered, Attached::Fingering);
    assert!(!picks.is_empty(), "the fingering is drawn");
    let erasure = session.erasure(&picks).expect("a fingering is erasable");
    assert_eq!(erasure.owners, vec![fingered], "its note, not the chord");
    session.apply(erasure.commands).expect("the batch applies");
    assert_eq!(first_chord(&session).notes[1].fingering, None);
    session.undo().expect("undoable");
    assert_eq!(session.score(), &before);
}

type Wanted = fn(&DirectionKind) -> bool;

/// The first event carrying a direction that `wanted` takes, and the
/// direction's place in its list.
fn placed(score: &Score, wanted: Wanted) -> (Id, u16) {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .find_map(|event| {
            let at = event
                .directions()
                .iter()
                .position(|direction| wanted(&direction.kind))?;
            let id = match event {
                Event::Chord(chord) => chord.id,
                Event::Rest(rest) => rest.id,
            };
            Some((id, at as u16))
        })
        .expect("the fixture has the mark")
}

/// The kinds of the directions on the event `id` names.
fn placed_kinds(session: &Session, id: Id) -> Vec<DirectionKind> {
    let score = session.score();
    let Some(Located::Chord(at) | Located::Rest(at)) = score.locate(id) else {
        panic!("the event is still there")
    };
    let directions = score.event(at).expect("located").directions();
    directions.iter().map(|d| d.kind.clone()).collect()
}

/// The pick a click on each piece of that direction's ink makes.
fn placed_pick(session: &Session, (id, at): (Id, u16)) -> (Source, MarkRole) {
    let source = Source::attached(id, Attached::Direction, usize::from(at));
    let ink: Vec<_> = session
        .within(0, Rect::new(-1e4, -1e4, 1e4, 1e4))
        .into_iter()
        .filter(|target| target.source == source)
        .collect();
    assert!(!ink.is_empty(), "the mark is drawn");
    for target in &ink {
        let centre = Point::new(
            (target.rect.left + target.rect.right) / 2.0,
            (target.rect.top + target.rect.bottom) / 2.0,
        );
        let hit = session.hit(0, centre, 0.0).expect("a click lands on it");
        assert_eq!((hit.source, hit.role), (source, MarkRole::Direction));
    }
    (source, MarkRole::Direction)
}

#[test]
fn placed_marks_are_hit_and_erased() {
    let cases: [(&str, &str, Wanted); 4] = [
        (
            "metronome",
            include_str!("../../otofu-musicxml/tests/fixtures/metronome.musicxml"),
            |kind| matches!(kind, DirectionKind::Metronome { .. }),
        ),
        (
            "rehearsal",
            include_str!("../../otofu-musicxml/tests/fixtures/rehearsal.musicxml"),
            |kind| matches!(kind, DirectionKind::Rehearsal { .. }),
        ),
        (
            "segno",
            include_str!("../../otofu-musicxml/tests/fixtures/segno_coda.musicxml"),
            |kind| matches!(kind, DirectionKind::Segno),
        ),
        (
            "coda",
            include_str!("../../otofu-musicxml/tests/fixtures/segno_coda.musicxml"),
            |kind| matches!(kind, DirectionKind::Coda),
        ),
    ];

    for (name, source, wanted) in cases {
        let mut session = opened(fixture(source), font_or_skip!());
        let before = serde_json::to_string(session.score()).unwrap();
        let mark = placed(session.score(), wanted);
        let held = placed_kinds(&session, mark.0);
        let notes: Vec<Id> = match session.score().locate(mark.0) {
            Some(Located::Chord(at)) => match session.score().event(at) {
                Some(Event::Chord(chord)) => chord.notes.iter().map(|note| note.id).collect(),
                _ => panic!("{name} stands on a note"),
            },
            _ => panic!("{name} stands on a note"),
        };

        let pick = placed_pick(&session, mark);
        let erasure = session.erasure(&[pick]).expect("marks are erasable");
        assert_eq!(erasure.owners, notes, "{name}");
        session.apply(erasure.commands).expect("the batch applies");
        let mut left = held;
        left.remove(usize::from(mark.1));
        assert_eq!(placed_kinds(&session, mark.0), left, "{name}");

        session.undo().expect("undoable");
        assert!(!session.can_undo(), "{name} is one step");
        assert_eq!(serde_json::to_string(session.score()).unwrap(), before);
    }
}

fn placed_words() -> DirectionKind {
    DirectionKind::Words {
        text: "Allegro".into(),
        italic: false,
        bold: true,
        size: None,
    }
}

#[test]
fn placed_metronome_goes_without_its_words() {
    let metronome = DirectionKind::Metronome {
        beat: NoteValue::Quarter,
        dots: 0,
        per_minute: "120".into(),
        parentheses: false,
    };
    let score = marked_bar(|chord| {
        chord.directions = vec![direction(placed_words()), direction(metronome.clone())];
    });
    let chord = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font_or_skip!());
    let before = serde_json::to_string(session.score()).unwrap();

    for (at, left) in [(1, placed_words()), (0, metronome)] {
        let pick = placed_pick(&session, (chord, at));
        let erasure = session.erasure(&[pick]).expect("marks are erasable");
        session.apply(erasure.commands).expect("the batch applies");
        assert_eq!(placed_kinds(&session, chord), [left]);
        session.undo().expect("undoable");
        assert_eq!(serde_json::to_string(session.score()).unwrap(), before);
    }
}

#[test]
fn placed_words_emptied_are_gone() {
    let dynamic = DirectionKind::Dynamic("mf".into());
    let score = marked_bar(|chord| {
        chord.directions = vec![direction(dynamic.clone()), direction(placed_words())];
    });
    let chord = event_id(&score, 0, 0, 0);
    let mut session = opened(score, font_or_skip!());
    let before = serde_json::to_string(session.score()).unwrap();
    let nth = Source::attached(chord, Attached::Direction, 1).nth;

    for blank in ["", "  "] {
        let commands = session
            .rewording(chord, nth, MarkRole::Direction, blank)
            .expect("words are text");
        session.apply(commands).expect("the batch applies");
        assert_eq!(
            placed_kinds(&session, chord),
            std::slice::from_ref(&dynamic)
        );
        session.undo().expect("undoable");
        assert!(!session.can_undo());
        assert_eq!(serde_json::to_string(session.score()).unwrap(), before);
    }
}

/// The imported fixture's first rehearsal mark, "A" in a square.
fn placed_rehearsal(font: SmuflFont) -> (Session, Id, u16) {
    let source = include_str!("../../otofu-musicxml/tests/fixtures/rehearsal.musicxml");
    let session = opened(fixture(source), font);
    let mark = placed(session.score(), |kind| {
        matches!(kind, DirectionKind::Rehearsal { .. })
    });
    let (source, _) = placed_pick(&session, mark);
    (session, mark.0, source.nth)
}

#[test]
fn placed_rehearsal_text_is_retyped() {
    let (mut session, event, nth) = placed_rehearsal(font_or_skip!());
    let before = serde_json::to_string(session.score()).unwrap();
    assert_eq!(session.wording(event, nth, MarkRole::Direction), Some("A"));

    let commands = session
        .rewording(event, nth, MarkRole::Direction, "Z")
        .expect("a rehearsal mark is text");
    session.apply(commands).expect("the batch applies");
    assert_eq!(
        placed_kinds(&session, event),
        [DirectionKind::Rehearsal {
            text: "Z".into(),
            enclosure: Enclosure::Rectangle,
        }]
    );
    session.undo().expect("undoable");
    assert!(!session.can_undo());
    assert_eq!(serde_json::to_string(session.score()).unwrap(), before);
}

#[test]
fn placed_rehearsal_emptied_is_gone() {
    let (mut session, event, nth) = placed_rehearsal(font_or_skip!());
    let before = serde_json::to_string(session.score()).unwrap();

    let commands = session
        .rewording(event, nth, MarkRole::Direction, "")
        .expect("a rehearsal mark is text");
    session.apply(commands).expect("the batch applies");
    assert_eq!(placed_kinds(&session, event), []);
    session.undo().expect("undoable");
    assert!(!session.can_undo());
    assert_eq!(serde_json::to_string(session.score()).unwrap(), before);
}

#[test]
fn erasure_of_a_two_chord_tremolo_gives_both_chords_their_own_value() {
    let font = font_or_skip!();
    let score = tremolo_pair_score(3);
    let before = score.clone();
    let first = event_id(&score, 0, 0, 0);
    let first_notes = vec![note_id_at(&score, 0, 0, 0, 0)];
    let mut session = opened(score, font);

    let picks = picks_of(&session, first, Attached::Tremolo);
    assert!(!picks.is_empty(), "the pair's bars carry the first chord");
    let erasure = session.erasure(&picks).expect("a tremolo is erasable");
    assert_eq!(erasure.owners, first_notes);
    session.apply(erasure.commands).expect("the batch applies");

    let quarter = Duration::new(NoteValue::Quarter);
    let events = voice_events(&session, 0, 0);
    for event in &events[..2] {
        let Event::Chord(chord) = event else {
            panic!("the pair is two chords")
        };
        assert_eq!(chord.duration, quarter);
        assert_eq!(chord.tremolo, None);
    }

    session.undo().expect("undoable");
    assert_eq!(session.score(), &before);
}

#[test]
fn erasure_of_a_fermata_on_a_rest_selects_the_rest() {
    let font = font_or_skip!();
    let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
    rest.fermata = Some(Fermata::default());
    let score = scored(vec![vec![quarter_at(Step::C), Event::Rest(rest)]]);
    let rest = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font);

    let picks = picks_of(&session, rest, Attached::Fermata);
    assert!(!picks.is_empty(), "the fermata is drawn over the rest");
    let erasure = session.erasure(&picks).expect("a fermata is erasable");
    assert_eq!(
        erasure,
        Erasure {
            commands: vec![Command::SetFermata {
                event: rest,
                fermata: None,
            }],
            owners: vec![rest],
        }
    );
    session.apply(erasure.commands).expect("the batch applies");
    let Event::Rest(held) = &voice_events(&session, 0, 0)[1] else {
        panic!("the second event is a rest")
    };
    assert_eq!(held.fermata, None);
}

#[test]
fn erasure_leaves_a_pick_of_the_note_itself_to_deletion() {
    let font = font_or_skip!();
    let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
    rest.fermata = Some(Fermata::default());
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord.articulations = vec![Articulation::Staccato];
    let score = scored(vec![vec![Event::Chord(chord), Event::Rest(rest)]]);
    let chord = event_id(&score, 0, 0, 0);
    let rest = event_id(&score, 0, 0, 1);
    let note = note_id_at(&score, 0, 0, 0, 0);
    let session = opened(score, font);

    let mark = picks_of(&session, chord, Attached::Articulation);
    assert!(!mark.is_empty(), "the staccato is drawn");
    let fermata = picks_of(&session, rest, Attached::Fermata);
    for (name, itself) in [
        ("notehead", picks_with(&session, note, MarkRole::Notehead)),
        ("stem", picks_with(&session, chord, MarkRole::Stem)),
        ("rest", picks_with(&session, rest, MarkRole::Rest)),
    ] {
        assert!(!itself.is_empty(), "the {name} is drawn");
        let picks: Vec<_> = mark
            .iter()
            .chain(&fermata)
            .chain(&itself)
            .copied()
            .collect();
        assert_eq!(session.erasure(&picks), None, "{name}");
    }
}

#[test]
fn erasure_takes_off_ties_and_slurs() {
    let font = font_or_skip!();
    let (mut score, _, second) = tied_over_the_barline();
    let tie = score.parts[0].spanners[0].id;
    let chords = [0, 1].map(|index| chord_ids(&score, 0, index).0);
    let kinds = [SpannerKind::Slur, SpannerKind::OctaveLine { octaves: 1 }];
    for kind in kinds {
        score.parts[0]
            .spanners
            .push(Spanner::new(kind, chords[0], chords[1]));
    }
    score.assign_ids();
    let [slur, octave] = [1, 2].map(|index| score.parts[0].spanners[index].id);
    let before = score.clone();
    let mut session = opened(score, font);

    let held = session.held(&[tie, slur, slur, octave]);
    assert_eq!(held.curves, [tie, slur]);
    assert_eq!(held.lines, [octave]);
    assert!(held.notes.is_empty() && held.chords.is_empty());

    // Drawn on two systems, the slur is picked twice.
    let pick = |id: Id, role: MarkRole| (Source::new(id), role);
    let picked = pick(slur, MarkRole::Slur);
    assert_eq!(
        session.erasure(&[picked, picked]),
        Some(Erasure {
            commands: vec![Command::RemoveSpanner { id: slur }],
            owners: Vec::new(),
        })
    );
    let lowered = [0, 1].map(|index| {
        let note = chord_ids(&before, 0, index).1[0];
        let mut pitch = before
            .note(note)
            .and_then(|note| note.pitch())
            .expect("pitched");
        pitch.octave -= 1;
        Command::SetPlacement {
            note,
            placement: NotePlacement::Pitched(pitch),
        }
    });
    assert_eq!(
        session.erasure(&[pick(octave, MarkRole::OctaveLine)]),
        Some(Erasure {
            commands: [Command::RemoveSpanner { id: octave }]
                .into_iter()
                .chain(lowered)
                .collect(),
            owners: Vec::new(),
        })
    );

    let erasure = session
        .erasure(&[pick(tie, MarkRole::Tie)])
        .expect("a tie is a mark");
    assert!(erasure.owners.is_empty());
    session.apply(erasure.commands).expect("the edit applies");
    assert!(curve_ends(&session, SpannerKind::Tie).is_empty());
    assert_eq!(spelling(&session, second), (1, Some(Accidental::Sharp)));
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn a_curve_taken_off_and_put_back_is_not_counted_as_added() {
    let font = font_or_skip!();
    let (score, _, _) = tied_over_the_barline();
    let tie = score.parts[0].spanners[0];
    let mut session = opened(score, font);
    let changed = session
        .apply(vec![
            Command::RemoveSpanner { id: tie.id },
            Command::AddSpanner { spanner: tie },
        ])
        .expect("the edit applies");
    assert!(changed.added.is_empty(), "{:?}", changed.added);
}

#[test]
fn tied_notes_move_to_one_pitch_across_a_change_of_key() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::C),
            quarter_at(Step::C),
            quarter_at(Step::E),
        ],
        vec![quarter_at(Step::E)],
        vec![quarter_at(Step::E)],
    ]);
    score.parts[0].staves[0].measures[1].attributes.key = Some(Key::Fifths(1));
    let notes = [(0, 3), (1, 0), (2, 0)].map(|(bar, at)| chord_ids(&score, bar, at).1[0]);
    // The later tie first: a part lists its curves in no order.
    for (from, to) in [(notes[1], notes[2]), (notes[0], notes[1])] {
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
    }
    score.assign_ids();
    let mut session = opened(score, font);

    let commands = session.moving(&notes, 1).expect("moves");
    session.apply(commands).expect("the edit applies");
    // The F the first is struck as, not the F sharp of the key after it.
    for note in notes {
        assert_eq!(spelling(&session, note), (0, None), "{note:?}");
    }
    assert_eq!(curve_ends(&session, SpannerKind::Tie).len(), 2);
}

fn chord_at(session: &Session, index: usize) -> &Chord {
    match &voice_events(session, 0, 0)[index] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn bar_ids(score: &Score, count: usize) -> Vec<Id> {
    (0..count)
        .map(|index| event_id(score, 0, 0, index))
        .collect()
}

#[test]
fn breath_toggle_adds_a_comma_then_takes_it_off() {
    let font = font_or_skip!();
    let mut bowed = Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Quarter));
    bowed.articulations = vec![Articulation::DownBow];
    let score = scored(vec![vec![
        quarter_at(Step::C),
        Event::Chord(bowed),
        quarter_at(Step::G),
    ]]);
    let before = score.clone();
    let ids = bar_ids(&score, 2);
    let mut session = opened(score, font);

    let commands = session.breath_toggle(&ids).expect("two chords to mark");
    assert_eq!(commands.len(), 2);
    session.apply(commands).expect("the batch applies");
    let comma = Articulation::BreathMark(BreathShape::Comma);
    assert_eq!(chord_at(&session, 0).articulations, vec![comma]);
    assert_eq!(
        chord_at(&session, 1).articulations,
        vec![Articulation::DownBow, comma],
        "appended to what was there"
    );

    // A chord without one makes the whole selection add again.
    let three = bar_ids(session.score(), 3);
    let commands = session.breath_toggle(&three).expect("the third needs one");
    assert_eq!(commands.len(), 1, "only the chord without a breath mark");
    session.apply(commands).expect("the batch applies");

    let commands = session.breath_toggle(&three).expect("all three have one");
    assert_eq!(commands.len(), 3);
    session.apply(commands).expect("the batch applies");
    assert!(chord_at(&session, 0).articulations.is_empty());
    assert_eq!(
        chord_at(&session, 1).articulations,
        vec![Articulation::DownBow],
        "the bowing stays"
    );
    assert!(chord_at(&session, 2).articulations.is_empty());

    // One undo per batch: three batches, and back to the start.
    for _ in 0..3 {
        session.undo().expect("undoable");
    }
    assert_eq!(session.score(), &before);
    assert_eq!(session.breath_toggle(&[]), None);
}

#[test]
fn breath_toggle_takes_the_place_of_a_caesura() {
    let font = font_or_skip!();
    let caesura = Articulation::Caesura(CaesuraShape::Normal);
    let mut stopped = Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Quarter));
    stopped.articulations = vec![Articulation::Staccato, caesura];
    let score = scored(vec![vec![quarter_at(Step::C), Event::Chord(stopped)]]);
    let ids = bar_ids(&score, 2);
    let before = serde_json::to_string(&score).expect("a score");
    let mut session = opened(score, font);

    let commands = session.breath_toggle(&ids).expect("both take a comma");
    assert_eq!(commands.len(), 2);
    session.apply(commands).expect("the batch applies");
    let comma = Articulation::BreathMark(BreathShape::Comma);
    assert_eq!(chord_at(&session, 0).articulations, [comma]);
    assert_eq!(
        chord_at(&session, 1).articulations,
        [Articulation::Staccato, comma]
    );

    // Taking the comma off does not bring the caesura back; undo does.
    let commands = session.breath_toggle(&ids).expect("both have one");
    session.apply(commands).expect("the batch applies");
    assert_eq!(
        chord_at(&session, 1).articulations,
        [Articulation::Staccato]
    );
    session.undo().expect("one step");
    session.undo().expect("one step");
    assert_eq!(
        serde_json::to_string(session.score()).expect("a score"),
        before
    );
}

#[test]
fn cue_toggle_sets_and_clears_chords_and_rests() {
    let font = font_or_skip!();
    let mut sounding = Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Quarter));
    sounding.cue = true;
    sounding.cue_sounds = true;
    let score = scored(vec![vec![
        quarter_at(Step::C),
        Event::Chord(sounding),
        rest_of(NoteValue::Quarter),
    ]]);
    let before = score.clone();
    let ids = bar_ids(&score, 3);
    let mut session = opened(score, font);

    let commands = session.cue_toggle(&ids).expect("two events to make cue");
    assert_eq!(
        commands.len(),
        2,
        "the imported cue already is one and is left alone"
    );
    assert!(commands.iter().all(|command| matches!(
        command,
        Command::SetCue {
            cue: true,
            sounds: false,
            ..
        }
    )));
    session.apply(commands).expect("the batch applies");
    assert!(chord_at(&session, 0).cue);
    assert!(chord_at(&session, 1).cue_sounds, "left as imported");
    let Event::Rest(rest) = &voice_events(&session, 0, 0)[2] else {
        panic!("a rest")
    };
    assert!(rest.cue);

    let commands = session.cue_toggle(&ids).expect("all three are cues");
    assert_eq!(commands.len(), 3);
    session.apply(commands).expect("the batch applies");
    assert!(!chord_at(&session, 0).cue);
    assert!(!chord_at(&session, 1).cue);
    assert!(!chord_at(&session, 1).cue_sounds);

    session.undo().expect("undoable");
    assert!(
        chord_at(&session, 1).cue_sounds,
        "undo restores the sounding cue"
    );
    assert!(chord_at(&session, 1).cue);
    session.undo().expect("undoable");
    assert_eq!(session.score(), &before);
    assert_eq!(session.cue_toggle(&[]), None);
}

#[test]
fn refingering_sets_one_finger_and_keeps_its_side() {
    let font = font_or_skip!();
    let score = marked_bar(|chord| {
        chord.notes[0].fingering = Some(Fingering {
            text: "3".into(),
            placement: Some(Placement::Below),
        });
        chord.notes[1].fingering = Some(Fingering {
            text: "2".into(),
            placement: None,
        });
    });
    let before = score.clone();
    let low = note_id_at(&score, 0, 0, 0, 0);
    let high = note_id_at(&score, 0, 0, 0, 1);
    let other = note_id_at(&score, 0, 0, 1, 0);
    let mut session = opened(score, font);

    let commands = session
        .refingering(&[low, high, other], Some(2))
        .expect("the first and the third change");
    assert_eq!(commands.len(), 2, "the second already has a 2");
    session.apply(commands).expect("the batch applies");
    let chord = first_chord(&session);
    assert_eq!(
        chord.notes[0].fingering,
        Some(Fingering {
            text: "2".into(),
            placement: Some(Placement::Below),
        }),
        "the side the source asked for stays"
    );
    assert_eq!(chord.notes[1].fingering.as_ref().unwrap().text, "2");
    assert_eq!(
        chord_at(&session, 1).notes[0].fingering,
        Some(Fingering {
            text: "2".into(),
            placement: None,
        })
    );
    assert_eq!(session.refingering(&[low, high, other], Some(2)), None);

    let commands = session
        .refingering(&[low, high, other], None)
        .expect("all three come off");
    session.apply(commands).expect("the batch applies");
    assert_eq!(first_chord(&session).notes[0].fingering, None);
    assert_eq!(first_chord(&session).notes[1].fingering, None);
    assert_eq!(chord_at(&session, 1).notes[0].fingering, None);
    assert_eq!(session.refingering(&[low], None), None);

    session.undo().expect("undoable");
    session.undo().expect("undoable");
    assert_eq!(session.score(), &before);
}

#[test]
fn refingering_skips_grace_notes() {
    let font = font_or_skip!();
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord
        .graces
        .push(Grace::single(Pitch::new(Step::B, 0, 3), NoteValue::Eighth));
    let score = scored(vec![vec![Event::Chord(chord)]]);
    let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        panic!("a chord")
    };
    let grace = chord.graces[0].notes[0].id;
    let principal = chord.notes[0].id;
    let session = opened(score, font);

    assert_eq!(session.refingering(&[grace], Some(1)), None);
    let commands = session
        .refingering(&[grace, principal], Some(1))
        .expect("the principal takes it");
    assert_eq!(
        commands,
        vec![Command::SetFingering {
            note: principal,
            fingering: Some(Fingering {
                text: "1".into(),
                placement: None,
            }),
        }]
    );
}

#[test]
fn marked_reports_what_the_menu_ticks() {
    let font = font_or_skip!();
    let mut second = Chord::single(Pitch::new(Step::D, 0, 4), Duration::new(NoteValue::Quarter));
    second.articulations = vec![Articulation::BreathMark(BreathShape::Tick)];
    second.cue = true;
    second.notes[0].fingering = Some(Fingering {
        text: "12".into(),
        placement: None,
    });
    let mut first = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    first.articulations = vec![Articulation::BreathMark(BreathShape::Comma)];
    first.cue = true;
    let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
    rest.cue = true;
    let score = scored(vec![vec![
        Event::Chord(first),
        Event::Chord(second),
        Event::Rest(rest),
        quarter_at(Step::E),
    ]]);
    let ids = bar_ids(&score, 4);
    let notes: Vec<Id> = (0..4)
        .filter(|&index| index != 2)
        .map(|index| note_id_at(&score, 0, 0, index, 0))
        .collect();
    let session = opened(score, font);

    assert_eq!(session.marked(&[]), Marked::default());
    assert_eq!(
        session.marked(&ids[..2]),
        Marked {
            breath: true,
            cue: true,
            tremolo_pair: true,
            ..Marked::default()
        },
        "a chord held by its own id has no first note's fingering"
    );
    assert_eq!(
        session.marked(&[notes[1], notes[0]]),
        Marked {
            breath: true,
            cue: true,
            fingering: Some("12".into()),
            tremolo_pair: true,
            ..Marked::default()
        },
        "the first held note's fingering, as written"
    );
    assert_eq!(
        session.marked(&ids[..3]),
        Marked {
            breath: true,
            cue: true,
            ..Marked::default()
        },
        "a rest counts for the cue and not for the breath mark"
    );
    assert_eq!(
        session.marked(&ids),
        Marked::default(),
        "one plain chord unticks both"
    );
    assert_eq!(
        session.marked(&ids[2..3]),
        Marked {
            breath: false,
            cue: true,
            ..Marked::default()
        },
        "a rest alone has no breath mark to tick"
    );
}

/// A clarinet in B flat and a cello, one bar each.
fn two_parts() -> Score {
    let mut score = fixture(include_str!(
        "../../otofu-musicxml/tests/fixtures/clarinet.musicxml"
    ));
    score.assign_ids();
    score
}

fn first_note_of(score: &Score, part: usize) -> Id {
    match &score.parts[part].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("the fixture should open on a chord"),
    }
}

#[test]
fn a_part_view_engraves_the_part_alone() {
    let font = font_or_skip!();
    let score = two_parts();
    let (clarinet, cello) = (score.parts[0].id, score.parts[1].id);
    let info = score.info.id;
    let mut session = opened(score, font);
    assert_eq!(
        session.part_views(),
        vec![
            PartView {
                id: clarinet,
                name: Some("Clarinet in B flat".into())
            },
            PartView {
                id: cello,
                name: Some("Cello".into())
            },
        ]
    );
    assert_eq!(session.view(), View::Score);
    assert!(
        session
            .layout()
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .all(|system| system.staves.len() == 2)
    );

    let document = session.document();
    let options = session.options().clone();
    assert!(session.set_view(View::Part(cello)).is_some());
    assert_eq!(session.view(), View::Part(cello));
    assert!(
        session
            .layout()
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .all(|system| system.staves.len() == 1)
    );
    assert_eq!(session.document(), document);
    assert_eq!(session.options(), &options);
    assert!(!session.can_undo());

    assert!(session.set_view(View::Part(info)).is_none());
    assert_eq!(session.view(), View::Part(cello));

    assert!(session.set_view(View::Score).is_some());
    assert!(
        session.layout().pages[0].systems[0].staves.len() == 2,
        "the full score brings back both staves"
    );
    assert_eq!(session.document(), document);
}

/// A part taken out on its own is named for the picker and the export file. A
/// part with no name stays unnamed whatever group it is in, so the front ends
/// label it by its place; one named only by its players' numbers takes its
/// group's name first.
#[test]
fn a_part_view_is_named_after_the_group_only_for_numbers() {
    let font = font_or_skip!();
    let mut score = fixture(include_str!(
        "../../otofu-musicxml/tests/fixtures/clarinet.musicxml"
    ));
    score.parts.push(score.parts[0].clone());
    score.parts.push(score.parts[0].clone());
    for part in &mut score.parts {
        part.id = Id::default();
    }
    score.assign_ids();
    score.parts[0].name = None;
    score.parts[1].name = None;
    score.parts[2].name = Some("1 2".into());
    score.parts[3].name = Some("Violin".into());
    score.groups = vec![PartGroup {
        first: 0,
        end: 4,
        name: Some("Piano".into()),
        ..PartGroup::default()
    }];
    let session = opened(score, font);
    let names: Vec<_> = session
        .part_views()
        .into_iter()
        .map(|part| part.name)
        .collect();
    assert_eq!(
        names,
        [None, None, Some("Piano 1 2".into()), Some("Violin".into())]
    );
}

#[test]
fn an_edit_in_a_part_view_changes_the_one_score() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let note = first_note_of(&score, 1);
    let mut session = opened(score, font);
    let accidental =
        |session: &Session| match session.score().event(match session.score().locate(note) {
            Some(Located::Note { event, .. }) => event,
            other => panic!("the note should be found, got {other:?}"),
        }) {
            Some(Event::Chord(chord)) => chord.notes[0].accidental,
            _ => panic!("the note should be in a chord"),
        };

    session.set_view(View::Part(cello)).expect("a part");
    session.apply(vec![flatten(note)]).expect("settable");
    assert_eq!(accidental(&session), Some(Accidental::Flat));

    session.set_view(View::Score).expect("the score");
    assert_eq!(accidental(&session), Some(Accidental::Flat));
    session.undo().expect("undoable");
    assert_eq!(accidental(&session), None);
}

#[test]
fn moving_across_staves_stays_in_the_part_shown() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let note = first_note_of(&score, 1);
    let mut session = opened(score, font);

    assert!(session.adjacent(note, Toward::Up).is_some());
    session.set_view(View::Part(cello)).expect("a part");
    assert_eq!(session.adjacent(note, Toward::Up), None);
    session.set_view(View::Score).expect("the score");
    assert!(session.adjacent(note, Toward::Up).is_some());
}

#[test]
fn a_click_in_a_part_view_enters_into_that_part() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let mut session = opened(score, font);
    session.set_view(View::Part(cello)).expect("a part");

    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let (start, end) = (bar.columns[0].x, bar.columns[1].x);
    let spot = spot_of(&session, 0.5 * (start + end), staff.top + 2.0);
    assert_eq!(spot.part, 1);

    let entry = session
        .entry(spot, None, quarter(), EntryMode::Overwrite)
        .expect("the point is on the staff");
    let entered = entry.entered[0];
    session.apply(entry.commands).expect("the bar takes it");
    assert!(matches!(
        session.score().locate(entered),
        Some(Located::Note { event, .. }) if event.part == 1
    ));
}

#[test]
fn the_part_name_at_the_head_of_a_part_is_editable_text() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let mut session = opened(score, font);
    session.set_view(View::Part(cello)).expect("a part");

    let mark = session.layout().pages[0]
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::PartName => Some((mark, text)),
            _ => None,
        })
        .expect("the part's name heads the page");
    assert_eq!(mark.0.source, Some(Source::nth(cello, Part::NAME)));
    // The baseline is the text's own position, so a point just above it is
    // inside the glyphs.
    let inside = Point::new(mark.1.position.x + 0.5, mark.1.position.y - 0.5);
    let target = session.hit(0, inside, 1.0).expect("the name is clickable");
    assert_eq!(target.source, Source::nth(cello, Part::NAME));
    assert_eq!(target.role, MarkRole::PartName);

    assert_eq!(
        session.wording(cello, Part::NAME, MarkRole::PartName),
        Some("Cello")
    );
    let commands = session
        .rewording(cello, Part::NAME, MarkRole::PartName, "Violoncello")
        .expect("a name is text");
    assert!(matches!(
        commands.as_slice(),
        [Command::SetPartLabel { part, label }]
            if *part == cello && label.name.as_deref() == Some("Violoncello")
    ));
}

/// The text drawn beside the staves of the first page.
fn part_labels(session: &Session) -> Vec<String> {
    session.layout().pages[0]
        .systems
        .iter()
        .flat_map(|system| &system.marks)
        .filter_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::PartName => Some(text.content.clone()),
            _ => None,
        })
        .collect()
}

/// Sets the full name of `part` to `text` as a field on the page does.
fn renamed(session: &mut Session, part: Id, text: &str) -> Changed {
    let commands = session
        .rewording(part, Part::NAME, MarkRole::PartName, text)
        .expect("a name is text");
    session.apply(commands).expect("accepted")
}

#[test]
fn renaming_a_part_with_a_printed_form_redraws_it() {
    let font = font_or_skip!();
    let mut score = two_parts();
    score.parts[0].name = Some("Flute".to_string());
    score.parts[0].name_display = Some("Flute\n(solo)".to_string());
    score.parts[0].abbreviation_display = Some("Fl. solo".to_string());
    let flute = score.parts[0].id;
    let mut session = opened(score, font);
    let before = format!("{:?}", session.score().parts);
    let labels = part_labels(&session);
    let wording = |session: &Session, nth| {
        let held = session.wording(flute, nth, MarkRole::PartName);
        held.map(str::to_owned)
    };
    // A field cannot hold two lines, so the name stands for them.
    assert_eq!(wording(&session, Part::NAME).as_deref(), Some("Flute"));
    assert_eq!(
        wording(&session, Part::ABBREVIATION).as_deref(),
        Some("Fl. solo")
    );

    let changed = renamed(&mut session, flute, "Piccolo");
    assert!(changed.redraw.contains(&0), "{changed:?}");
    assert!(
        part_labels(&session).contains(&"Piccolo".to_owned()),
        "{:?}",
        part_labels(&session)
    );
    let part = &session.score().parts[0];
    assert_eq!(part.name_display, None);
    // The other name keeps its own printed form.
    assert_eq!(part.abbreviation_display.as_deref(), Some("Fl. solo"));

    session.undo().expect("one step");
    assert_eq!(format!("{:?}", session.score().parts), before);
    assert_eq!(part_labels(&session), labels);
    assert!(!session.can_undo());
}

#[test]
fn renaming_keeps_the_instrument() {
    let font = font_or_skip!();
    let mut score = two_parts();
    score.parts[0].name = Some("Flute".to_string());
    score.parts[1].instrument = Some(Instrument::DoubleBass);
    let ids = [score.parts[0].id, score.parts[1].id];
    let mut session = opened(score, font);

    renamed(&mut session, ids[0], "Melody");
    let commands = session
        .rewording(ids[1], Part::ABBREVIATION, MarkRole::PartName, "Low")
        .expect("a name is text");
    session.apply(commands).expect("accepted");
    let held: Vec<_> = session
        .score()
        .parts
        .iter()
        .map(|part| part.instrument)
        .collect();
    // What the name said, and what the part stated already.
    assert_eq!(
        held,
        [Some(Instrument::Flute), Some(Instrument::DoubleBass)]
    );
    assert_eq!(session.score().instrument_of(0), Some(Instrument::Flute));
}

#[test]
fn renaming_a_bass_keeps_what_it_sounds_as() {
    // A "Bass" is the voice only where it has words to sing.
    for (sung, instrument, programs) in [
        (false, Instrument::DoubleBass, (32, 43)),
        (true, Instrument::Bass, (52, 52)),
    ] {
        let font = font_or_skip!();
        let mut score = two_parts();
        score.parts[1].name = Some("Bass".to_string());
        if sung {
            let Event::Chord(chord) = &mut score.parts[1].staves[0].measures[0].voices[0].events[0]
            else {
                panic!("the fixture should open on a chord");
            };
            chord.lyrics.push(Lyric {
                number: 1,
                text: "la".to_owned(),
                syllabic: Syllabic::Single,
                extend: false,
                align: LyricAlign::Center,
            });
        }
        let part = score.parts[1].id;
        let mut session = opened(score, font);
        let program = |session: &Session| otofu_playback::part_sound(session.score(), 1).program;
        assert_eq!(program(&session), programs.0);

        renamed(&mut session, part, "Low");
        assert_eq!(session.score().parts[1].instrument, Some(instrument));
        assert_eq!(program(&session), programs.1);
    }
}

#[test]
fn renaming_shows_a_hidden_name() {
    let font = font_or_skip!();
    let mut score = two_parts();
    score.parts[0].name = Some("Flute".to_string());
    score.parts[0].print_name = false;
    let flute = score.parts[0].id;
    let mut session = opened(score, font);
    assert!(!part_labels(&session).contains(&"Flute".to_owned()));

    renamed(&mut session, flute, "Piccolo");
    assert!(session.score().parts[0].print_name);
    assert!(part_labels(&session).contains(&"Piccolo".to_owned()));
}

#[test]
fn renaming_to_the_same_text_makes_no_step() {
    let font = font_or_skip!();
    let mut score = two_parts();
    score.parts[0].name = Some("Clarinet in Bb".to_string());
    score.parts[0].name_display = Some("Clarinet in B\u{266d}".to_string());
    let part = score.parts[0].id;
    let session = opened(score, font);
    for (nth, text) in [
        (Part::NAME, "Clarinet in B\u{266d}"),
        (Part::ABBREVIATION, ""),
    ] {
        assert_eq!(
            session.wording(part, nth, MarkRole::PartName).unwrap_or(""),
            text
        );
        assert_eq!(
            session.rewording(part, nth, MarkRole::PartName, text),
            Some(Vec::new())
        );
    }
}

#[test]
fn a_part_with_settings_of_its_own_is_engraved_with_them() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let mut own = EngraveOptions::default().for_part(cello);
    own.staff.space_mm = 2.5;
    let mut document = Document::new(score, EngraveOptions::default());
    document.part_layouts.push(own);
    let mut session = Session::open(document, font, Box::new(NominalText));

    session.set_view(View::Part(cello)).expect("a part");
    assert_eq!(session.view_options().staff.space_mm, 2.5);
    assert!(session.layout().pages[0].staff_space_mm > 2.0);
    assert_eq!(session.document().part_layouts.len(), 1);
    assert_eq!(session.document().part_layouts[0].staff.space_mm, 2.5);
}

/// A flute playing a whole note in each of `bars` bars over a cello that rests
/// through the bars numbered in `rests` and plays a whole note in the others.
fn cello_resting(bars: u32, rests: std::ops::RangeInclusive<u32>) -> Score {
    let bar = |number: u32, event: Event| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(event);
        measure.voices.push(voice);
        measure
    };
    let whole = |step: Step, octave: i8| {
        Event::Chord(Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Whole),
        ))
    };
    let mut flute: Vec<Measure> = (1..=bars).map(|n| bar(n, whole(Step::G, 4))).collect();
    flute[0].attributes.clef = Some(Clef::TREBLE);
    flute[0].attributes.key = Some(Key::C_MAJOR);
    flute[0].attributes.time = Some(TimeSignature::new(4, 4));
    let mut cello: Vec<Measure> = (1..=bars)
        .map(|n| match rests.contains(&n) {
            true => bar(n, Event::Rest(Rest::new(Duration::Measure))),
            false => bar(n, whole(Step::C, 3)),
        })
        .collect();
    cello[0].attributes.clef = Some(Clef::BASS);
    cello[0].attributes.key = Some(Key::C_MAJOR);
    cello[0].attributes.time = Some(TimeSignature::new(4, 4));
    let mut score = Score {
        parts: vec![
            Part {
                name: Some("Flute".into()),
                source_id: "P1".into(),
                staves: vec![Staff::new(flute)],
                ..Part::default()
            },
            Part {
                name: Some("Violoncello".into()),
                source_id: "P2".into(),
                staves: vec![Staff::new(cello)],
                ..Part::default()
            },
        ],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// The spec's own case: every cello bar rests, so the part is one gathered
/// rest, and an entry on it goes into its first bar. Passes today.
#[test]
fn an_entry_on_a_gathered_rest_goes_into_its_first_bar() {
    let font = font_or_skip!();
    let score = cello_resting(4, 1..=4);
    let cello = score.parts[1].id;
    let mut session = opened(score, font);
    session.set_view(View::Part(cello)).expect("a part");

    let staff = &session.layout().pages[0].systems[0].staves[0];
    assert_eq!(staff.measures.len(), 1, "the four bars are one rest");
    let bar = &staff.measures[0];
    let spot = spot_of(&session, 0.5 * (bar.left + bar.right), staff.top + 2.0);
    for mode in [EntryMode::Overwrite, EntryMode::Insert] {
        let entry = session
            .entry(spot, None, quarter(), mode)
            .expect("on the staff");
        let entered = entry.entered[0];
        session.apply(entry.commands).expect("the bar takes it");
        assert!(matches!(
            session.score().locate(entered),
            Some(Located::Note { event, .. })
                if session.score().parts[event.part].id == cello && event.measure == 0
        ));
        assert_eq!(session.score().measure_count(), 4);
        session.undo();
    }
}

/// A bar after a gathered rest is drawn at a smaller index than it has in the
/// score, so the click has to name the score's measure.
#[test]
fn an_entry_after_a_gathered_rest_lands_in_the_bar_clicked() {
    let font = font_or_skip!();
    let score = cello_resting(6, 1..=4);
    let cello = score.parts[1].id;
    let mut session = opened(score, font);
    session.set_view(View::Part(cello)).expect("a part");

    let staff = &session.layout().pages[0].systems[0].staves[0];
    let numbers: Vec<u32> = staff.measures.iter().map(|m| m.number).collect();
    assert_eq!(numbers, [1, 5, 6], "bars 1 to 4 are one rest");
    let bar = &staff.measures[1];
    let spot = spot_of(&session, bar.columns[0].x, staff.top + 2.0);
    assert_eq!(spot.measure, 4, "the bar printed 5 is the score's fifth");

    let entry = session
        .entry(spot, None, quarter(), EntryMode::Overwrite)
        .expect("on the staff");
    let entered = entry.entered[0];
    session.apply(entry.commands).expect("the bar takes it");
    assert!(matches!(
        session.score().locate(entered),
        Some(Located::Note { event, .. })
            if session.score().parts[event.part].id == cello && event.measure == 4
    ));
}

/// The same fault without any gathering: the second system's first bar is
/// read as the score's first.
#[test]
fn a_click_on_a_later_system_names_the_score_measure() {
    let font = font_or_skip!();
    let session = opened(cello_resting(24, 0..=0), font);
    let system = &session.layout().pages[0].systems[1];
    let staff = &system.staves[0];
    let bar = &staff.measures[0];
    let first = (bar.number - 1) as usize;
    assert!(first > 0, "the second system starts later than bar 1");
    let spot = spot_of(&session, 0.5 * (bar.left + bar.right), staff.top + 2.0);
    assert_eq!(spot.measure, first);
}

/// Moving by key over a gathered rest selects only what is drawn, and crosses
/// the stretch in one move each way.
#[test]
fn moving_over_a_gathered_rest_selects_what_is_drawn() {
    let font = font_or_skip!();
    let score = cello_resting(6, 2..=5);
    let cello = score.parts[1].id;
    let notes = &score.parts[1].staves[0].measures;
    let note_of = |measure: usize| match &notes[measure].voices[0].events[0] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!("the cello plays this bar"),
    };
    let rest = match &notes[1].voices[0].events[0] {
        Event::Rest(rest) => rest.id,
        Event::Chord(_) => unreachable!("the cello rests in bar 2"),
    };
    let (opening, closing) = (note_of(0), note_of(5));
    let mut session = opened(score, font);
    session.set_view(View::Part(cello)).expect("a part");

    for (toward_end, toward_start) in [
        (Toward::Next, Toward::Previous),
        (Toward::NextMeasure, Toward::PreviousMeasure),
    ] {
        let mut path = vec![opening];
        while let Some(next) = session.adjacent(*path.last().unwrap(), toward_end) {
            assert!(
                session.drawn_at(next).is_some(),
                "moved onto {:?}, which nothing drawn answers to",
                session.locate(next)
            );
            path.push(next);
        }
        assert_eq!(path, [opening, rest, closing]);
        assert_eq!(session.adjacent(closing, toward_start), Some(rest));
        assert_eq!(session.adjacent(rest, toward_start), Some(opening));
    }

    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[1];
    assert_eq!(bar.index, 1, "bars 2 to 5 are one rest");
    let middle = Point::new(0.5 * (bar.left + bar.right), staff.top + 2.0);
    let target = session.hit(0, middle, 0.0).expect("the rest is clickable");
    assert_eq!(target.source.id, rest);
}

#[test]
fn a_settings_change_is_one_undoable_step() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let mut session = opened(score, font);
    let before = session.view_options().clone();
    assert_eq!(before.staff.space_mm, 1.75);

    let mut changed = before.clone();
    changed.staff.space_mm = 2.0;
    assert!(session.set_options(changed.clone()).is_some());
    assert_eq!(session.view_options().staff.space_mm, 2.0);
    assert_eq!(session.document().options.staff.space_mm, 2.0);
    assert!(session.can_undo());

    assert!(session.undo().is_some());
    assert_eq!(session.view_options(), &before);
    assert_eq!(session.document().options, before);
    assert!(session.redo().is_some());
    assert_eq!(session.view_options().staff.space_mm, 2.0);

    assert_eq!(session.set_options(changed.clone()), None);
    assert!(session.undo().is_some());
    assert!(!session.can_undo(), "the repeat pushed nothing");

    changed.parts = Parts::Only(vec![cello]);
    assert!(session.set_options(changed).is_some());
    assert_eq!(session.options().parts, Parts::All);
    assert_eq!(session.view_options().parts, Parts::All);
}

#[test]
fn the_revision_counts_changes_to_the_document() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let note = first_note_of(&score, 0);
    let mut session = opened(score, font);
    assert_eq!(session.revision(), 0);

    session
        .apply(vec![flatten(note)])
        .expect("an accepted edit");
    assert_eq!(session.revision(), 1);
    assert!(session.apply(vec![flatten(Id::UNASSIGNED)]).is_err());
    assert_eq!(session.revision(), 1);

    assert!(session.undo().is_some());
    assert_eq!(session.revision(), 2);
    assert!(session.redo().is_some());
    assert_eq!(session.revision(), 3);

    session.set_view(View::Part(cello)).expect("a part");
    session.set_view(View::Score).expect("the score");
    assert_eq!(session.revision(), 3);

    assert!(
        session
            .set_options(session.view_options().clone())
            .is_none()
    );
    assert_eq!(session.revision(), 3);
    let mut larger = session.view_options().clone();
    larger.staff.space_mm = 2.0;
    assert!(session.set_options(larger).is_some());
    assert_eq!(session.revision(), 4);
}

#[test]
fn a_part_keeps_settings_changed_in_its_view() {
    let font = font_or_skip!();
    let score = two_parts();
    let (clarinet, cello) = (score.parts[0].id, score.parts[1].id);
    let mut session = opened(score, font);
    let score_options = session.options().clone();

    session.set_view(View::Part(cello)).expect("a part");
    let mut own = session.view_options().clone();
    own.staff.space_mm = 2.5;
    assert!(session.set_options(own).is_some());
    assert_eq!(session.view_options().staff.space_mm, 2.5);
    let document = session.document();
    assert_eq!(document.part_layouts.len(), 1);
    assert_eq!(document.part_layouts[0].parts, Parts::Only(vec![cello]));
    assert_eq!(document.options, score_options);

    session.set_view(View::Score).expect("the score");
    let mut landscape = session.view_options().clone();
    std::mem::swap(
        &mut landscape.page.size.width_mm,
        &mut landscape.page.size.height_mm,
    );
    assert!(session.set_options(landscape.clone()).is_some());
    session.set_view(View::Part(clarinet)).expect("a part");
    assert_eq!(session.view_options().page.size, landscape.page.size);
    session.set_view(View::Part(cello)).expect("a part");
    assert_eq!(session.view_options().page.size, score_options.page.size);
    session.set_view(View::Score).expect("the score");

    assert!(session.undo().is_some());
    assert_eq!(session.options(), &score_options);
    assert_eq!(session.document().part_layouts.len(), 1);
    assert!(session.undo().is_some());
    assert!(session.document().part_layouts.is_empty());
    assert_eq!(session.view(), View::Score);
}

#[test]
fn a_part_view_shows_the_part_alone_for_export() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let mut session = opened(score, font);
    assert_eq!(session.shown_score().parts.len(), 2);

    session.set_view(View::Part(cello)).expect("a part");
    let shown = session.shown_score();
    assert_eq!(shown.parts.len(), 1);
    assert_eq!(shown.parts[0].source_id, "P2");
}

/// A point on a staff line names the bar under it: the measure whose width
/// holds the point, with its box, and the range of that one bar draws it.
#[test]
fn a_point_on_a_staff_names_the_bar_under_it() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let second = staff
        .measures
        .last()
        .expect("premise: a measure on the line");
    let point = Point::new(0.5 * (second.left + second.right), staff.top + 1.0);

    let bar = session.bar_at(0, point).expect("a bar under a staff line");
    assert_eq!(
        (bar.part, bar.staff, bar.measure),
        (staff.part, staff.staff, second.index)
    );
    assert_eq!(bar.number, second.number);
    assert_eq!((bar.left, bar.right), (second.left, second.right));
    assert_eq!((bar.top, bar.bottom), (staff.top, staff.top + 4.0));
    assert!(bar.line > 0.0);
    assert_eq!(session.bars_in(0, &BarRange::one(bar.into())), [bar]);

    // Two spaces above the staff is off it.
    let above = Point::new(point.x, staff.top - 2.0);
    assert_eq!(session.bar_at(0, above), None);
}

fn bar_at(part: usize, measure: usize) -> BarAt {
    BarAt {
        part,
        staff: 0,
        measure,
    }
}

/// The measures of the notes and rests `range` holds, by part.
fn places(session: &Session, range: &BarRange) -> Vec<(usize, usize)> {
    let held = session.bars_held(range).expect("the range is drawn");
    held.ids
        .iter()
        .map(|&id| match session.score().locate(id) {
            Some(Located::Note { event, .. } | Located::Rest(event)) => (event.part, event.measure),
            found => panic!("neither a note nor a rest: {found:?}"),
        })
        .collect()
}

/// A range holds the same bars whichever corner it began at, runs on over a
/// system break, and takes every staff once it is a stack.
#[test]
fn a_range_of_bars_holds_what_lies_between_its_corners() {
    let font = font_or_skip!();
    let session = opened(cello_resting(60, 61..=61), font);
    let systems = &session.layout().pages[0].systems;
    let next = systems[1].staves[0].measures[0].index;
    assert!(next >= 2, "premise: a second system");

    let mut range = BarRange {
        from: bar_at(1, next + 1),
        to: bar_at(1, next - 2),
        stack: false,
    };
    let cello: Vec<_> = (next - 2..=next + 1).map(|at| (1, at)).collect();
    assert_eq!(places(&session, &range), cello);
    let held = session.bars_held(&range).expect("drawn");
    assert_eq!(
        (held.first, held.last),
        (next as u32 - 1, next as u32 + 2),
        "printed numbers"
    );
    let drawn = session.bars_in(0, &range);
    assert_eq!(
        drawn.iter().map(|bar| bar.measure).collect::<Vec<_>>(),
        (next - 2..=next + 1).collect::<Vec<_>>()
    );
    assert!(drawn[1].top < drawn[2].top, "one box in each system");

    let both: Vec<_> = (0..2)
        .flat_map(|part| (next - 2..=next + 1).map(move |at| (part, at)))
        .collect();
    range.stack = true;
    assert_eq!(places(&session, &range), both);
    range.stack = false;
    range.to.part = 0;
    assert_eq!(places(&session, &range), both);

    let gone = BarRange::one(bar_at(0, 60));
    assert_eq!(session.bars_held(&gone), None);
    assert!(session.bars_in(0, &gone).is_empty());
}

/// In a part's own view a stack is that part alone, and a gathered rest is all
/// the bars it stands for, whichever of them the range reaches.
#[test]
fn a_range_in_a_part_view_takes_a_gathered_rest_whole() {
    let font = font_or_skip!();
    let score = cello_resting(6, 1..=4);
    let cello = score.parts[1].id;
    let mut session = opened(score, font);
    session.set_view(View::Part(cello)).expect("a part");

    let range = BarRange {
        from: bar_at(1, 4),
        to: bar_at(1, 2),
        stack: true,
    };
    assert_eq!(
        places(&session, &range),
        (0..=4).map(|at| (1, at)).collect::<Vec<_>>()
    );
    let held = session.bars_held(&range).expect("drawn");
    assert_eq!((held.first, held.last), (1, 5));
    assert_eq!(session.bars_in(0, &range).len(), 2);
}

/// Clearing a bar leaves one whole-bar rest whatever it held: a second voice
/// goes, and so does a triplet with a rest in it.
#[test]
fn clearing_a_bar_leaves_one_whole_bar_rest() {
    let font = font_or_skip!();
    let (f, g, a) = triplet_fga();
    let Event::Chord(middle) = &g else {
        unreachable!()
    };
    let g = Event::Rest(Rest::new(middle.duration));
    let quarters = || [Step::C, Step::D, Step::E].map(quarter_at);
    let mut score = scored(vec![
        quarters().into_iter().chain([f, g, a]).collect(),
        quarters()
            .into_iter()
            .chain([quarter_at(Step::F)])
            .collect(),
    ]);
    let mut second = Voice::new(2);
    second.events = quarters()
        .into_iter()
        .chain([quarter_at(Step::F)])
        .collect();
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let held = session
        .bars_held(&BarRange::one(bar_at(0, 0)))
        .expect("drawn");
    let commands = session.deletion(&held.ids).expect("the bar is full");
    session.apply(commands).expect("the batch applies");

    let measures = &session.score().parts[0].staves[0].measures;
    assert_eq!(measures[0].voices.len(), 1);
    let events = &measures[0].voices[0].events;
    assert!(matches!(&events[..], [Event::Rest(_)]), "{events:?}");
    assert_eq!(events[0].duration(), Duration::Measure);
    assert_eq!(measures[1].voices[0].events.len(), 4, "the next bar stays");

    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
}

/// A staff whose voices are not numbered from 1, as MusicXML numbers a piano's
/// lower staff, keeps a rest in a cleared bar as any other does.
#[test]
fn clearing_a_bar_refills_its_lowest_numbered_voice() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        [Step::C, Step::D, Step::E, Step::F].map(quarter_at).into(),
    ]);
    let voices = &mut score.parts[0].staves[0].measures[0].voices;
    voices[0].number = 5;
    let mut second = voices[0].clone();
    second.number = 6;
    voices.push(second);
    for event in &mut voices[1].events {
        *event = quarter_at(Step::A);
    }
    score.assign_ids();
    let mut session = opened(score, font);

    let held = session
        .bars_held(&BarRange::one(bar_at(0, 0)))
        .expect("drawn");
    let commands = session.deletion(&held.ids).expect("the bar is full");
    session.apply(commands).expect("the batch applies");
    let voices = &session.score().parts[0].staves[0].measures[0].voices;
    assert_eq!(voices.iter().map(|v| v.number).collect::<Vec<_>>(), [5]);
    assert!(matches!(&voices[0].events[..], [Event::Rest(_)]));
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// A bar of quarter notes, four of them in the metre `scored` gives.
fn four_quarters() -> Vec<Event> {
    [Step::C, Step::D, Step::E, Step::F]
        .into_iter()
        .map(quarter_at)
        .collect()
}

#[test]
fn playhead_stands_at_its_column() {
    let font = font_or_skip!();
    let whole_rest = Event::Rest(Rest::new(Duration::Measure));
    let session = opened(scored(vec![four_quarters(), vec![whole_rest]]), font);
    let staff = &session.layout().pages[0].systems[0].staves[0];

    let bar = &staff.measures[0];
    let first = session.playhead(0, Beats::default()).expect("drawn");
    assert_eq!(first.page, 0);
    assert_eq!(first.x, bar.columns[0].x);
    assert!(
        first.x > bar.left + 3.0,
        "the music starts after the clef and the metre"
    );
    assert_eq!((first.top, first.bottom), (staff.top, staff.top + 4.0));
    let system = &session.layout().pages[0].systems[0];
    assert_eq!(
        (first.system.left, first.system.right),
        (system.left, system.right)
    );
    let middle = session.playhead(0, Beats::new(1, 2)).expect("drawn");
    assert_eq!(middle.x, bar.columns[2].x);

    // The rest's symbol stands in the middle of the bar, its moment at the
    // left of the music.
    let bar = &staff.measures[1];
    let symbol = bar
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::Rest => Some(glyph.position.x),
            _ => None,
        })
        .expect("a whole rest is drawn");
    let start = session.playhead(1, Beats::default()).expect("drawn");
    assert_eq!(start.x, bar.columns[0].x);
    assert!(start.x < symbol - 3.0, "{} against {symbol}", start.x);
}

#[test]
fn playhead_moves_between_columns() {
    let font = font_or_skip!();
    // The second bar is a pickup-like short one: a single quarter.
    let session = opened(
        scored(vec![four_quarters(), vec![quarter_at(Step::C)]]),
        font,
    );
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let at = |measure: usize, onset: Beats| session.playhead(measure, onset).expect("drawn").x;

    let bar = &staff.measures[0];
    let c = |nth: usize| bar.columns[nth].x;
    assert!(near(at(0, Beats::new(3, 8)), 0.5 * (c(1) + c(2))));
    assert!(near(at(0, Beats::new(1, 8)), 0.5 * (c(0) + c(1))));
    // After the last note the line runs on to the end of the bar, where the
    // column of the next note would stand.
    assert!(near(at(0, Beats::new(7, 8)), 0.5 * (c(3) + c(4))));
    assert_eq!(at(0, Beats::from_integer(1)), c(4));
    // Past the end it stays there rather than running into the next bar.
    assert_eq!(at(0, Beats::from_integer(3)), c(4));

    let short = &staff.measures[1];
    assert!(near(
        at(1, Beats::new(1, 8)),
        0.5 * (short.columns[0].x + short.columns[1].x)
    ));
    assert_eq!(at(1, Beats::new(1, 4)), short.columns[1].x);
}

#[test]
fn playhead_finds_system_and_page() {
    let font = font_or_skip!();
    let session = opened(cello_resting(120, 0..=0), font);
    let pages = &session.layout().pages;
    assert!(pages.len() >= 2, "premise: a second page");
    assert!(pages[0].systems.len() >= 2, "premise: a second system");

    let opening = |page: usize, system: usize| {
        let system = &pages[page].systems[system];
        let first = &system.staves[0].measures[0];
        let head = session
            .playhead(first.index, Beats::default())
            .expect("drawn");
        (system, first, head)
    };
    for (page, system) in [(0, 1), (1, 0)] {
        let (system, first, head) = opening(page, system);
        assert_eq!(head.page, page);
        assert_eq!(head.x, first.columns[0].x);
        assert!(head.x > first.left, "after the clef and key");
        let (top, last) = (&system.staves[0], system.staves.last().expect("a staff"));
        assert_eq!(head.top, top.top);
        assert_eq!(head.bottom, last.top + 4.0);
        assert_eq!(head.system.right, system.right);
    }
    // The last bar of the first system stays with it.
    let (_, second, _) = opening(0, 1);
    let before = session
        .playhead(second.index - 1, Beats::new(1, 2))
        .expect("drawn");
    assert_eq!(before.top, pages[0].systems[0].staves[0].top);

    assert!(session.playhead(119, Beats::default()).is_some());
    assert_eq!(session.playhead(120, Beats::default()), None);
    assert_eq!(session.playhead(usize::MAX, Beats::default()), None);

    // A system without the resting part has only the other staff to span.
    let mut options = EngraveOptions::default();
    options.system.hide_empty = HideEmptyStaves::Always;
    let session = opened_with(hidden_staff_score(), font_or_skip!(), options);
    let measure = hidden_system_measure_index(session.layout());
    let head = session.playhead(measure, Beats::default()).expect("drawn");
    let system = session
        .layout()
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .find(|system| system.staves[0].measures[0].index == measure)
        .expect("the system");
    assert_eq!(system.staves.len(), 1);
    assert_eq!(
        (head.top, head.bottom),
        (system.staves[0].top, system.staves[0].top + 4.0)
    );
}

#[test]
fn playhead_crosses_a_gathered_rest() {
    let font = font_or_skip!();
    let score = cello_resting(6, 1..=4);
    let cello = score.parts[1].id;
    let mut session = opened(score, font);
    session.set_view(View::Part(cello)).expect("a part");
    let staff = &session.layout().pages[0].systems[0].staves[0];
    assert_eq!(staff.measures.len(), 3, "bars 1 to 4 are one rest");
    let (start, end) = {
        let columns = &staff.measures[0].columns;
        (columns[0].x, columns[1].x)
    };
    let at = |measure: usize, onset: Beats| session.playhead(measure, onset).expect("drawn");

    assert_eq!(at(0, Beats::default()).x, start);
    let third = at(2, Beats::new(1, 2)).x;
    assert!(near(third, start + 0.625 * (end - start)), "{third}");
    assert!(near(at(3, Beats::from_integer(1)).x, end));
    // The staff of the cello alone is what the line spans.
    assert_eq!(at(2, Beats::default()).top, staff.top);
    assert_eq!(at(2, Beats::default()).bottom, staff.top + 4.0);

    // The bars after the rest are drawn at positions of their own.
    assert_eq!(at(4, Beats::default()).x, staff.measures[1].columns[0].x);
    assert_eq!(at(5, Beats::default()).x, staff.measures[2].columns[0].x);
}

#[test]
fn playhead_never_goes_back_within_a_bar() {
    let font = font_or_skip!();
    let mut graced = quarter_at(Step::D);
    let Event::Chord(chord) = &mut graced else {
        unreachable!()
    };
    chord
        .graces
        .push(Grace::single(Pitch::new(Step::C, 0, 5), NoteValue::Eighth));
    let mut changed = quarter_at(Step::E);
    *changed.clef_change_mut() = Some(Clef::BASS);
    let hidden_lead = Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)));
    let mut bars = vec![
        vec![quarter_at(Step::C), graced, changed, quarter_at(Step::F)],
        vec![
            hidden_lead,
            quarter_at(Step::A),
            Event::Rest(Rest::new(Duration::new(NoteValue::Half))),
        ],
        vec![Event::Rest(Rest::new(Duration::Measure))],
    ];
    // Enough bars for a second system, whose first bar has a clef and key
    // before its music.
    bars.extend((0..30).map(|_| four_quarters()));
    let session = opened(scored(bars), font);
    assert!(session.layout().pages[0].systems.len() >= 2, "premise");

    let sixty_fourths = (-4..=80).map(|step| Beats::new(step, 64));
    for system in &session.layout().pages[0].systems {
        for bar in &system.staves[0].measures {
            let mut before = f32::MIN;
            for onset in sixty_fourths.clone() {
                let x = session.playhead(bar.index, onset).expect("drawn").x;
                assert!(x >= before, "bar {} went back at {onset}", bar.index);
                assert!(
                    (bar.left..=bar.right).contains(&x),
                    "bar {} left its own width at {onset}: {x}",
                    bar.index
                );
                before = x;
            }
        }
    }
}

#[test]
fn moment_of_notes_graces_and_rests() {
    let font = font_or_skip!();
    let (f, g, a) = triplet_fga();
    let mut graced = quarter_at(Step::E);
    let Event::Chord(chord) = &mut graced else {
        unreachable!()
    };
    chord
        .graces
        .push(Grace::single(Pitch::new(Step::D, 0, 4), NoteValue::Eighth));
    let mut score = scored(vec![
        vec![
            quarter_at(Step::C),
            rest_of(NoteValue::Quarter),
            graced,
            quarter_at(Step::F),
        ],
        vec![f, g, a, rest_of(NoteValue::Half)],
    ]);
    let slur = (event_id(&score, 0, 0, 0), event_id(&score, 0, 0, 3));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, slur.0, slur.1));
    score.assign_ids();
    let session = opened(score, font);
    let score = session.score();
    let quarters = |n: i64| Beats::new(n, 4);

    let Event::Chord(first) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!()
    };
    assert_eq!(session.moment(first.notes[0].id), Some((0, quarters(0))));
    assert_eq!(session.moment(first.id), Some((0, quarters(0))));
    assert_eq!(
        session.moment(event_id(score, 0, 0, 1)),
        Some((0, quarters(1))),
        "a rest"
    );
    let Event::Chord(graced) = &score.parts[0].staves[0].measures[0].voices[0].events[2] else {
        unreachable!()
    };
    // The grace notes sound on the beat of the chord they hang off.
    for id in [graced.graces[0].id, graced.graces[0].notes[0].id] {
        assert_eq!(session.moment(id), Some((0, quarters(2))), "a grace");
    }
    assert_eq!(session.moment(graced.notes[0].id), Some((0, quarters(2))));
    assert_eq!(
        session.moment(note_id_at(score, 0, 0, 3, 0)),
        Some((0, quarters(3)))
    );

    // The second of a triplet of eighths: a quarter, and a twelfth.
    assert_eq!(
        session.moment(note_id_at(score, 1, 0, 1, 0)),
        Some((1, Beats::new(1, 12)))
    );
    assert_eq!(
        session.moment(event_id(score, 1, 0, 3)),
        Some((1, Beats::new(1, 4))),
        "after the triplet"
    );

    // A slur begins where its first chord does.
    let spanner = score.parts[0].spanners[0].id;
    assert_eq!(session.moment(spanner), Some((0, quarters(0))));
    let measure = score.parts[0].staves[0].measures[1].id;

    // What has no place in the music, and what is not in the score. A bar
    // names no onset: its clef and barlines would start a bar early or late.
    assert_eq!(session.moment(measure), None);
    assert_eq!(session.moment(score.parts[0].id), None);
    assert_eq!(session.moment(score.parts[0].staves[0].id), None);
    assert_eq!(session.moment(score.info.id), None);
    assert_eq!(session.moment(Id::UNASSIGNED), None);
}

#[test]
fn moment_in_a_second_voice() {
    let font = font_or_skip!();
    let mut score = scored(vec![four_quarters(), four_quarters()]);
    let mut second = Voice::new(2);
    second.events = vec![
        rest_of(NoteValue::Eighth),
        quarter_at(Step::A),
        quarter_at(Step::B),
        Event::Rest(Rest::new(Duration::new(NoteValue::Eighth))),
        rest_of(NoteValue::Quarter),
    ];
    score.parts[0].staves[0].measures[1].voices.push(second);
    score.assign_ids();
    let session = opened(score, font);
    let score = session.score();

    // Counted from the start of its own voice, not from the other's events.
    assert_eq!(
        session.moment(note_id_at(score, 1, 1, 1, 0)),
        Some((1, Beats::new(1, 8)))
    );
    assert_eq!(
        session.moment(note_id_at(score, 1, 1, 2, 0)),
        Some((1, Beats::new(3, 8)))
    );
    assert_eq!(
        session.moment(event_id(score, 1, 1, 4)),
        Some((1, Beats::new(3, 4)))
    );
    // The first voice of the same bar is unchanged.
    assert_eq!(
        session.moment(note_id_at(score, 1, 0, 2, 0)),
        Some((1, Beats::new(1, 2)))
    );
}

fn taken(measures: std::ops::Range<usize>, staves: &[(usize, usize)]) -> Option<BarsTaken> {
    Some(BarsTaken {
        measures,
        staves: staves.to_vec(),
    })
}

#[test]
fn bars_taken_follow_the_range_and_the_view() {
    let font = font_or_skip!();
    let mut score = scored(vec![four_quarters(); 4]);
    let mut lower = score.parts[0].staves[0].clone();
    lower.id = Id::UNASSIGNED;
    score.parts[0].staves.push(lower);
    let mut cello = score.parts[0].clone();
    cello.id = Id::UNASSIGNED;
    cello.staves.truncate(1);
    score.parts.push(cello);
    score.assign_ids();
    let mut session = opened(score, font);

    let at = |part: usize, staff: usize, measure: usize| BarAt {
        part,
        staff,
        measure,
    };
    let one = BarRange::one(at(0, 0, 1));
    assert_eq!(session.bars_taken(&one), taken(1..2, &[(0, 0)]));
    // Two bars of the top staff down to the second staff of the first part.
    let down = BarRange {
        from: at(0, 0, 2),
        to: at(0, 1, 1),
        stack: false,
    };
    assert_eq!(session.bars_taken(&down), taken(1..3, &[(0, 0), (0, 1)]));
    let stacked = BarRange { stack: true, ..one };
    assert_eq!(
        session.bars_taken(&stacked),
        taken(1..2, &[(0, 0), (0, 1), (1, 0)])
    );

    // A part view takes the staves of that part only.
    let cello = session.score().parts[1].id;
    session.set_view(View::Part(cello)).expect("a part");
    assert_eq!(
        session.bars_taken(&BarRange {
            from: at(1, 0, 0),
            to: at(1, 0, 0),
            stack: true,
        }),
        taken(0..1, &[(1, 0)])
    );
    // A bar that is gone is not taken.
    let gone = BarRange::one(at(0, 0, 40));
    assert_eq!(session.bars_taken(&gone), None);
}

/// A staff the layout leaves out of a system is still taken, as it is when
/// bars are copied: it plays rests, and the bars drawn are the measures.
#[test]
fn bars_taken_include_a_staff_left_out_of_the_system() {
    let font = font_or_skip!();
    let mut options = EngraveOptions::default();
    options.system.hide_empty = HideEmptyStaves::Always;
    let session = opened_with(hidden_staff_score(), font, options);
    let measure = hidden_system_measure_index(session.layout());
    let top = BarAt {
        part: 0,
        staff: 0,
        measure,
    };
    let range = BarRange {
        stack: true,
        ..BarRange::one(top)
    };
    let taken = session.bars_taken(&range).expect("drawn");
    assert!(taken.measures.contains(&measure));
    let parts = session.score().parts.len();
    assert_eq!(taken.staves.len(), parts, "{taken:?}");
}

/// A gathered rest is every bar it stands for, so playing it keeps its time.
#[test]
fn bars_taken_of_a_gathered_rest_are_all_its_measures() {
    let font = font_or_skip!();
    let score = cello_resting(6, 1..=4);
    let cello = score.parts[1].id;
    let mut session = opened(score, font);
    session.set_view(View::Part(cello)).expect("a part");
    let taken = session
        .bars_taken(&BarRange::one(BarAt {
            part: 1,
            staff: 0,
            measure: 2,
        }))
        .expect("drawn");
    assert_eq!(taken.measures, 0..4);
    assert_eq!(taken.staves, [(1, 0)]);
}

fn retitle(session: &Session, title: &str) -> Vec<Command> {
    let mut info = session.score().info.clone();
    info.title = Some(title.to_owned());
    vec![Command::SetInfo { info }]
}

#[test]
fn sounds_raise_the_revision_and_leave_undo() {
    let font = font_or_skip!();
    let score = two_parts();
    let (clarinet, cello) = (score.parts[0].id, score.parts[1].id);
    let mut session = opened(score, font);
    assert!(session.sounds().is_empty());

    session
        .apply(retitle(&session, "First"))
        .expect("an edit is accepted");
    let (revision, music) = (session.revision(), session.music_revision());
    let mut sound = Sound::new(cello);
    sound.program = Some(42);
    sound.gain_db = -4.0;
    assert!(session.set_sound(sound));
    assert_eq!(session.revision(), revision + 1);
    // What a performance or a page is made from is the same.
    assert_eq!(session.music_revision(), music);
    assert_eq!(session.sound(cello), sound);
    assert_eq!(session.sound(clarinet), Sound::new(clarinet));
    assert_eq!(session.sounds(), vec![sound]);
    assert_eq!(session.document().sounds, vec![sound]);

    // It is not on the undo stack: undo takes the edit before it and leaves it.
    assert!(session.undo().is_some());
    assert_eq!(session.score().info.title, None);
    assert!(!session.can_undo());
    assert_eq!(session.sound(cello), sound);
    // Undo and redo are changes of the music, as before.
    assert_eq!(session.music_revision(), music + 1);
    assert_eq!(session.revision(), revision + 2);

    // A redo that waits stays, and a sound does not end it.
    let mut louder = sound;
    louder.gain_db = 3.0;
    assert!(session.set_sound(louder));
    assert!(session.can_redo());
    assert!(session.redo().is_some());
    assert_eq!(session.score().info.title.as_deref(), Some("First"));
    assert_eq!(session.sound(cello), louder);
}

#[test]
fn sounds_that_change_nothing_do_not_count() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let mut session = opened(score, font);

    // The default of a part without an entry, and an id that is no part.
    assert!(!session.set_sound(Sound::new(cello)));
    let mut stranger = Sound::new(Id::default());
    stranger.program = Some(3);
    assert!(!session.set_sound(stranger));
    assert_eq!(session.revision(), 0);

    let mut sound = Sound::new(cello);
    sound.program = Some(3);
    assert!(session.set_sound(sound));
    assert!(!session.set_sound(sound));
    assert_eq!(session.revision(), 1);

    // Going back to the default removes the entry, which is a change.
    assert!(session.set_sound(Sound::new(cello)));
    assert!(session.sounds().is_empty());
    assert!(session.document().sounds.is_empty());
    assert_eq!(session.revision(), 2);
    assert_eq!(session.music_revision(), 0);
}

#[test]
fn sounds_are_held_to_the_range_when_set() {
    let font = font_or_skip!();
    let score = two_parts();
    let cello = score.parts[1].id;
    let mut session = opened(score, font);

    let mut sound = Sound::new(cello);
    sound.program = Some(250);
    sound.gain_db = 40.0;
    assert!(session.set_sound(sound));
    assert_eq!(session.sound(cello).program, None);
    assert_eq!(session.sound(cello).gain_db, Sound::MAX_GAIN_DB);
    sound.gain_db = f32::NAN;
    // 0 dB with no program is the default, which takes the entry away.
    assert!(session.set_sound(sound));
    assert!(session.sounds().is_empty());
}

#[test]
fn sounds_survive_open_and_save() {
    let font = font_or_skip!();
    let score = two_parts();
    let (clarinet, cello) = (score.parts[0].id, score.parts[1].id);
    let mut document = Document::new(score, EngraveOptions::default());
    let chosen = Sound {
        part: cello,
        program: Some(42),
        gain_db: -2.5,
    };
    // An entry for a part the score has not, and a second one for a part
    // that has one, come with a document built by hand.
    let stray = Sound {
        part: Id::default(),
        program: Some(1),
        gain_db: 0.0,
    };
    let again = Sound {
        part: cello,
        program: Some(7),
        gain_db: 0.0,
    };
    document.sounds = vec![chosen, stray, again];
    let mut session = Session::open(document, font, Box::new(NominalText));
    assert_eq!(session.sounds(), vec![chosen]);

    // What the web and the recovery copy do: write the file, read it, open it.
    let mut other = Sound::new(clarinet);
    other.gain_db = 1.5;
    assert!(session.set_sound(other));
    let file = session.document().to_file();
    let text = Document::file_text(&file).expect("the file decompresses");
    let read = Document::open(&text).expect("the file opens");
    assert_eq!(read.document.sounds, vec![chosen, other]);
    let font = font_or_skip!();
    let reopened = Session::open(read.document, font, Box::new(NominalText));
    assert_eq!(reopened.document().sounds, vec![chosen, other]);
    assert_eq!(reopened.revision(), 0);
}

/// The ends of every curve of a kind in the first part.
fn curve_ends(session: &Session, kind: SpannerKind) -> Vec<(Id, Id)> {
    session.score().parts[0]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == kind)
        .map(|spanner| (spanner.from, spanner.to))
        .collect()
}

fn press_tie(session: &mut Session, ids: &[Id]) {
    let commands = session.tie_toggle(ids).expect("something changes");
    session.apply(commands).expect("the edit applies");
}

fn press_slur(session: &mut Session, ids: &[Id]) {
    let commands = session.slur_toggle(ids).expect("something changes");
    session.apply(commands).expect("the edit applies");
}

/// The first note of the chord at `index` of the first voice of `measure`.
fn head_of(score: &Score, measure: usize, index: usize) -> Id {
    chord_ids(score, measure, index).1[0]
}

#[test]
fn tie_toggle_ties_one_note_forward_and_takes_it_off() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::C),
        quarter_at(Step::C),
    ]]);
    let [first, second] = [0, 1].map(|index| head_of(&score, 0, index));
    let before = score.clone();
    let mut session = opened(score, font);

    press_tie(&mut session, &[second]);
    let third = head_of(session.score(), 0, 2);
    assert_eq!(
        curve_ends(&session, SpannerKind::Tie),
        [(second, third)],
        "the next note, though the one before is equal too"
    );
    session.undo().expect("one step");
    assert_restored(session.score(), &before);

    press_tie(&mut session, &[first]);
    assert_eq!(curve_ends(&session, SpannerKind::Tie), [(first, second)]);
    let tied = session.score().clone();
    press_tie(&mut session, &[first]);
    assert_eq!(session.score(), &before);
    session.undo().expect("one step");
    assert_restored(session.score(), &tied);
}

#[test]
fn tie_toggle_reaches_over_a_barline() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            quarter_at(Step::D),
            quarter_at(Step::D),
            quarter_at(Step::D),
            quarter_at(Step::C),
        ],
        vec![quarter_at(Step::C)],
    ]);
    let (last, next) = (head_of(&score, 0, 3), head_of(&score, 1, 0));
    let before = score.clone();
    let mut session = opened(score, font);

    press_tie(&mut session, &[last]);
    assert_eq!(curve_ends(&session, SpannerKind::Tie), [(last, next)]);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn tie_toggle_reaches_back_when_nothing_follows() {
    for after in [None, Some(rest_of(NoteValue::Quarter))] {
        let mut events = vec![quarter_at(Step::C), quarter_at(Step::C)];
        events.extend(after);
        let score = scored(vec![events]);
        let [first, second] = [0, 1].map(|index| head_of(&score, 0, index));
        let before = score.clone();
        let mut session = opened(score, font_or_skip!());

        press_tie(&mut session, &[second]);
        assert_eq!(curve_ends(&session, SpannerKind::Tie), [(first, second)]);
        press_tie(&mut session, &[second]);
        assert_eq!(session.score(), &before);
    }
}

#[test]
fn tie_toggle_ties_only_the_held_notes_to_each_other() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::C),
        quarter_at(Step::C),
    ]]);
    let [first, second, third] = [0, 1, 2].map(|index| head_of(&score, 0, index));
    let mut session = opened(score, font);

    assert_eq!(
        session.tie_toggle(&[first, third]),
        None,
        "two held chords that are not neighbours reach nowhere"
    );
    press_tie(&mut session, &[second, first, second]);
    assert_eq!(curve_ends(&session, SpannerKind::Tie), [(first, second)]);
}

#[test]
fn tie_toggle_ties_the_matching_note_of_a_chord() {
    let font = font_or_skip!();
    let quarter = Duration::new(NoteValue::Quarter);
    let score = scored(vec![vec![
        chord_of_steps(&[Step::C, Step::E, Step::G], quarter),
        chord_of_steps(&[Step::D, Step::E, Step::A], quarter),
    ]]);
    let (first, from) = chord_ids(&score, 0, 0);
    let (_, to) = chord_ids(&score, 0, 1);
    let mut session = opened(score, font);

    press_tie(&mut session, &[first]);
    assert_eq!(curve_ends(&session, SpannerKind::Tie), [(from[1], to[1])]);
    assert_eq!(session.tie_toggle(&[from[0]]), None);
}

#[test]
fn tie_toggle_takes_a_chord_by_its_stem() {
    let font = font_or_skip!();
    let quarter = Duration::new(NoteValue::Quarter);
    let score = scored(vec![vec![
        chord_of_steps(&[Step::C, Step::E], quarter),
        chord_of_steps(&[Step::C, Step::E], quarter),
    ]]);
    let (first, from) = chord_ids(&score, 0, 0);
    let (_, to) = chord_ids(&score, 0, 1);
    let mut session = opened(score, font);

    // One note of the chord ties that note alone, its stem all of them.
    press_tie(&mut session, &[from[1]]);
    assert_eq!(curve_ends(&session, SpannerKind::Tie), [(from[1], to[1])]);
    press_tie(&mut session, &[first, from[1]]);
    assert_eq!(
        curve_ends(&session, SpannerKind::Tie),
        [(from[1], to[1]), (from[0], to[0])]
    );
    press_tie(&mut session, &[first]);
    assert!(curve_ends(&session, SpannerKind::Tie).is_empty());
}

#[test]
fn tie_toggle_adds_where_missing_and_then_takes_all_off() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::C),
        quarter_at(Step::C),
    ]]);
    let notes = [0, 1, 2].map(|index| head_of(&score, 0, index));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, notes[0], notes[1]));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    press_tie(&mut session, &notes);
    assert_eq!(
        curve_ends(&session, SpannerKind::Tie),
        [(notes[0], notes[1]), (notes[1], notes[2])],
        "no second tie beside the one there"
    );
    let tied = session.score().clone();
    press_tie(&mut session, &notes);
    assert!(curve_ends(&session, SpannerKind::Tie).is_empty());
    session.undo().expect("one step");
    assert_restored(session.score(), &tied);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn tie_toggle_keeps_to_each_voice() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C)], vec![quarter_at(Step::C)]]);
    for measure in &mut score.parts[0].staves[0].measures {
        let mut second = Voice::new(2);
        second.events = vec![quarter_at(Step::C)];
        measure.voices.push(second);
    }
    score.assign_ids();
    let note = |measure: usize, voice: usize| match &score.parts[0].staves[0].measures[measure]
        .voices[voice]
        .events[0]
    {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("a chord was written"),
    };
    let all = [note(0, 0), note(0, 1), note(1, 0), note(1, 1)];
    let mut session = opened(score, font);

    press_tie(&mut session, &all);
    assert_eq!(
        curve_ends(&session, SpannerKind::Tie),
        [(all[0], all[2]), (all[1], all[3])]
    );
}

#[test]
fn tie_toggle_needs_a_partner() {
    let font = font_or_skip!();
    let mut graced = quarter_at(Step::E);
    let Event::Chord(chord) = &mut graced else {
        panic!("a chord was written");
    };
    chord
        .graces
        .push(Grace::single(Pitch::new(Step::C, 0, 4), NoteValue::Eighth));
    let score = scored(vec![vec![
        quarter_at(Step::C),
        rest_of(NoteValue::Quarter),
        quarter_at(Step::D),
        signed_at(Step::D, 1, Some(Accidental::Sharp)),
        graced,
    ]]);
    let before_a_rest = head_of(&score, 0, 0);
    let before_another_pitch = head_of(&score, 0, 2);
    let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[4] else {
        panic!("a chord was written");
    };
    let grace = chord.graces[0].notes[0].id;
    let rest = score.parts[0].staves[0].measures[0].voices[0].events[1].id();
    let session = opened(score, font);

    for held in [before_a_rest, before_another_pitch, grace, rest] {
        assert_eq!(session.tie_toggle(&[held]), None);
    }
}

#[test]
fn tie_toggle_takes_the_later_sign_and_gives_it_back() {
    let font = font_or_skip!();
    let sharp = Some(Accidental::Sharp);
    let score = scored(vec![
        vec![signed_at(Step::F, 1, sharp)],
        vec![signed_at(Step::F, 1, sharp)],
    ]);
    let (first, second) = (head_of(&score, 0, 0), head_of(&score, 1, 0));
    let before = score.clone();
    let mut session = opened(score, font);

    press_tie(&mut session, &[first]);
    assert_eq!(spelling(&session, second), (1, None));
    let tied = session.score().clone();
    press_tie(&mut session, &[first]);
    assert_eq!(session.score(), &before);
    session.undo().expect("one step");
    assert_restored(session.score(), &tied);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn tie_toggle_leaves_no_second_tie_beside_one_across_staves() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::TREBLE, Clef::TREBLE],
        Key::default(),
        TimeSignature::new(4, 4),
        vec![vec![quarter_at(Step::F), quarter_at(Step::F)]],
    );
    score.parts[0].staves[1].measures[0].voices[0].events =
        vec![rest_of(NoteValue::Quarter), quarter_at(Step::F)];
    score.assign_ids();
    let Event::Chord(chord) = &score.parts[0].staves[1].measures[0].voices[0].events[1] else {
        panic!("a chord was written");
    };
    let across = chord.notes[0].id;
    let [first, second] = [0, 1].map(|index| head_of(&score, 0, index));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, first, across));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    assert_eq!(session.tie_toggle(&[first, second]), None);
    // Met from both ends, the one tie comes off once.
    for held in [vec![first], vec![across], vec![first, across]] {
        press_tie(&mut session, &held);
        assert!(curve_ends(&session, SpannerKind::Tie).is_empty());
        session.undo().expect("one step");
        assert_restored(session.score(), &before);
    }
}

#[test]
fn tie_toggle_over_a_barline_signs_the_next_note_struck() {
    let sharp = Some(Accidental::Sharp);
    let natural = Some(Accidental::Natural);
    // The note after the tied one, as written before and after the tie.
    for (after, before, now) in [(1, None, sharp), (0, natural, natural)] {
        let font = font_or_skip!();
        let score = scored(vec![
            vec![signed_at(Step::F, 1, sharp)],
            vec![
                signed_at(Step::F, 1, sharp),
                signed_at(Step::F, after, before),
                signed_at(Step::F, after, None),
            ],
        ]);
        let first = head_of(&score, 0, 0);
        let [tied, next, last] = [0, 1, 2].map(|index| head_of(&score, 1, index));
        let original = score.clone();
        let mut session = opened(score, font);

        press_tie(&mut session, &[first]);
        assert_eq!(spelling(&session, tied), (1, None));
        assert_eq!(spelling(&session, next), (after, now));
        assert_eq!(spelling(&session, last), (after, None));

        press_tie(&mut session, &[first]);
        assert_eq!(session.score(), &original);
    }
}

#[test]
fn accidental_toggle_signs_the_next_note_after_a_tie_over_a_barline() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        vec![quarter_at(Step::F)],
        vec![
            quarter_at(Step::F),
            signed_at(Step::F, 1, Some(Accidental::Sharp)),
        ],
    ]);
    let first = head_of(&score, 0, 0);
    let [tied, next] = [0, 1].map(|index| head_of(&score, 1, index));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, first, tied));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    let sharp = Some(Accidental::Sharp);
    press(&mut session, &[first], Accidental::Sharp);
    assert_eq!(spelling(&session, next), (1, sharp));
    press(&mut session, &[first], Accidental::Sharp);
    assert_eq!(session.score(), &before);
    // With the tied sharp covering its own note alone, the next one struck
    // says what it is, a natural included.
    press(&mut session, &[first], Accidental::Sharp);
    press(&mut session, &[next], Accidental::Sharp);
    assert_eq!(spelling(&session, next), (0, Some(Accidental::Natural)));
    assert!(
        session
            .accidental_toggle(&[next], Accidental::Natural)
            .is_none()
    );
}

#[test]
fn tie_toggle_gives_a_note_one_tie_at_each_end() {
    // Two unisons and one note, whichever side the two are on.
    for doubled in [0, 1] {
        let mut score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::C)]]);
        let Event::Chord(chord) =
            &mut score.parts[0].staves[0].measures[0].voices[0].events[doubled]
        else {
            panic!("a chord was written");
        };
        chord
            .notes
            .push(Note::placed(NotePlacement::Pitched(Pitch::new(
                Step::C,
                0,
                4,
            ))));
        score.assign_ids();
        let chords = [0, 1].map(|index| chord_ids(&score, 0, index).0);
        for held in [vec![chords[0]], chords.to_vec(), vec![chords[1]]] {
            let mut session = opened(score.clone(), font_or_skip!());
            press_tie(&mut session, &held);
            assert_eq!(curve_ends(&session, SpannerKind::Tie).len(), 1);
        }
    }

    // A note that a tie from the other staff reaches takes no second one.
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::TREBLE, Clef::TREBLE],
        Key::default(),
        TimeSignature::new(4, 4),
        vec![vec![quarter_at(Step::F), quarter_at(Step::F)]],
    );
    score.parts[0].staves[1].measures[0].voices[0].events = vec![quarter_at(Step::F)];
    score.assign_ids();
    let Event::Chord(chord) = &score.parts[0].staves[1].measures[0].voices[0].events[0] else {
        panic!("a chord was written");
    };
    let across = chord.notes[0].id;
    let [first, second] = [0, 1].map(|index| head_of(&score, 0, index));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, across, second));
    score.assign_ids();
    let session = opened(score, font);
    assert_eq!(session.tie_toggle(&[first]), None);
    assert_eq!(session.tie_toggle(&[first, second]), None);
}

#[test]
fn slur_toggle_slurs_a_selected_bar_range() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![quarter_at(Step::C), quarter_at(Step::D)],
        vec![quarter_at(Step::E), rest_of(NoteValue::Quarter)],
    ]);
    let first = chord_ids(&score, 0, 0).0;
    let last = chord_ids(&score, 1, 0).0;
    let before = score.clone();
    let mut session = opened(score, font);
    let held = session
        .bars_held(&BarRange {
            from: bar_at(0, 0),
            to: bar_at(0, 1),
            stack: false,
        })
        .expect("the bars are drawn");

    press_slur(&mut session, &held.ids);
    assert_eq!(curve_ends(&session, SpannerKind::Slur), [(first, last)]);
    let slurred = session.score().clone();
    press_slur(&mut session, &held.ids);
    assert_eq!(session.score(), &before);
    session.undo().expect("one step");
    assert_restored(session.score(), &slurred);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn slur_toggle_takes_off_the_exact_slur_and_leaves_a_nested_one() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]]);
    let chords = [0, 1, 2, 3].map(|index| chord_ids(&score, 0, index).0);
    score.parts[0].spanners.extend([
        Spanner::new(SpannerKind::Slur, chords[0], chords[3]),
        Spanner::new(SpannerKind::Slur, chords[1], chords[2]),
    ]);
    score.assign_ids();
    let mut session = opened(score, font);

    press_slur(&mut session, &chords);
    assert_eq!(
        curve_ends(&session, SpannerKind::Slur),
        [(chords[1], chords[2])]
    );
    // Ends inside another slur are not that slur's.
    press_slur(&mut session, &chords[..3]);
    assert_eq!(
        curve_ends(&session, SpannerKind::Slur),
        [(chords[1], chords[2]), (chords[0], chords[2])]
    );
    // Another slur from the same chord is not this one, nor is another line
    // over the same two.
    press_slur(&mut session, &chords);
    assert_eq!(
        curve_ends(&session, SpannerKind::Slur),
        [
            (chords[1], chords[2]),
            (chords[0], chords[2]),
            (chords[0], chords[3])
        ]
    );
}

#[test]
fn slur_toggle_counts_only_slurs() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]);
    let chords = [0, 1].map(|index| chord_ids(&score, 0, index).0);
    score.parts[0].spanners.push(Spanner::new(
        SpannerKind::OctaveLine { octaves: 1 },
        chords[0],
        chords[1],
    ));
    score.assign_ids();
    let mut session = opened(score, font);
    press_slur(&mut session, &chords);
    assert_eq!(
        curve_ends(&session, SpannerKind::Slur),
        [(chords[0], chords[1])]
    );
}

#[test]
fn slur_toggle_finds_a_voice_by_its_number() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C)], vec![quarter_at(Step::D)]]);
    for (measure, place) in [(0, 1), (1, 0)] {
        let mut other = Voice::new(2);
        other.events = vec![quarter_at(Step::A)];
        score.parts[0].staves[0].measures[measure]
            .voices
            .insert(place, other);
    }
    score.assign_ids();
    let chord = |measure: usize, voice: usize| {
        score.parts[0].staves[0].measures[measure].voices[voice].events[0].id()
    };
    let (upper, lower) = ((chord(0, 0), chord(1, 1)), (chord(0, 1), chord(1, 0)));
    let mut session = opened(score, font);
    press_slur(&mut session, &[upper.0, upper.1, lower.0, lower.1]);
    assert_eq!(curve_ends(&session, SpannerKind::Slur), [upper, lower]);
}

#[test]
fn slur_toggle_reaches_from_one_note() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            rest_of(NoteValue::Quarter),
            quarter_at(Step::E),
        ],
        vec![rest_of(NoteValue::Quarter)],
    ]);
    let [first, second, alone] = [0, 1, 3].map(|index| chord_ids(&score, 0, index).0);
    let note = head_of(&score, 0, 0);
    let before = score.clone();
    let mut session = opened(score, font);

    press_slur(&mut session, &[note]);
    assert_eq!(curve_ends(&session, SpannerKind::Slur), [(first, second)]);
    // A rest follows the second, so it reaches back to the slur just made.
    press_slur(&mut session, &[second]);
    assert_eq!(session.score(), &before);
    assert_eq!(session.slur_toggle(&[alone]), None);
}

#[test]
fn slur_toggle_slurs_each_staff_by_itself() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::TREBLE, Clef::TREBLE],
        Key::default(),
        TimeSignature::new(4, 4),
        vec![vec![quarter_at(Step::C), quarter_at(Step::D)]],
    );
    score.parts[0].staves[1].measures[0].voices[0].events =
        vec![quarter_at(Step::E), quarter_at(Step::F)];
    score.assign_ids();
    let chords: Vec<Id> = score.parts[0]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures[0].voices[0].events)
        .map(Event::id)
        .collect();
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, chords[0], chords[1]));
    score.assign_ids();
    let before = score.clone();
    let mut session = opened(score, font);

    press_slur(&mut session, &chords);
    assert_eq!(
        curve_ends(&session, SpannerKind::Slur),
        [(chords[0], chords[1]), (chords[2], chords[3])]
    );
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

/// Where a click lands at staff `position`, `along` the way from the moment
/// `column` of a bar of the top staff to the next one.
fn clicked(session: &Session, measure: usize, column: usize, along: f32, position: i32) -> Point {
    let (top, held) = session.layout().pages[0]
        .systems
        .iter()
        .find_map(|system| {
            let staff = &system.staves[0];
            let held = staff.measures.iter().find(|held| held.index == measure)?;
            Some((staff.top, held))
        })
        .expect("the bar is on the first page");
    let x = held.columns.get(column).map_or(held.left + 1.0, |from| {
        let to = held.columns.get(column + 1).map_or(from.x, |to| to.x);
        from.x + along * (to - from.x)
    });
    Point::new(x, top + otofu_engrave::staffpos::offset(position))
}

fn chord_of_pitches(value: NoteValue, pitches: &[Pitch]) -> Event {
    let mut chord = Chord::single(pitches[0], Duration::new(value));
    chord.notes = pitches.iter().map(|&pitch| Note::new(pitch)).collect();
    Event::Chord(chord)
}

/// The pitches and printed signs of the chord at `index` of a voice.
fn heads(
    session: &Session,
    measure: usize,
    voice: usize,
    index: usize,
) -> Vec<(Pitch, Option<Accidental>)> {
    match &voice_events(session, measure, voice)[index] {
        Event::Chord(chord) => chord
            .notes
            .iter()
            .map(|note| (note.pitch().expect("pitched"), note.accidental))
            .collect(),
        Event::Rest(_) => panic!("expected a chord"),
    }
}

#[test]
fn chording_adds_above_below_and_between_in_staff_order() {
    let font = font_or_skip!();
    let (e, b) = (Pitch::new(Step::E, 0, 4), Pitch::new(Step::B, 0, 4));
    let score = scored(vec![vec![
        chord_of_pitches(NoteValue::Quarter, &[e, b]),
        quarter_at(Step::D),
    ]]);
    let before = score.clone();
    let mut session = opened(score, font);

    for (position, pitch, index) in [
        (6, Pitch::new(Step::D, 0, 5), 2),
        (-2, Pitch::new(Step::C, 0, 4), 0),
        (2, Pitch::new(Step::G, 0, 4), 1),
    ] {
        let point = clicked(&session, 0, 0, 0.0, position);
        let entry = session.chording(0, point, None).expect("a free line");
        assert_eq!(entry.onset, beats(0, 1));
        session.apply(entry.commands).expect("the edit applies");

        let mut wanted = vec![(e, None), (b, None)];
        wanted.insert(index, (pitch, None));
        assert_eq!(heads(&session, 0, 0, 0), wanted);
        assert_eq!(entry.entered, [note_id_at(session.score(), 0, 0, 0, index)]);

        session.undo().expect("one step");
        assert_restored(session.score(), &before);
        session.redo().expect("redoable");
        assert_eq!(entry.entered, [note_id_at(session.score(), 0, 0, 0, index)]);
        session.undo().expect("one step");
    }
}

#[test]
fn chording_refuses_a_rest_an_empty_bar_and_a_used_line() {
    let font = font_or_skip!();
    let mut score = scored(vec![
        vec![
            chord_of_pitches(NoteValue::Quarter, &[Pitch::new(Step::F, 1, 4)]),
            rest_of(NoteValue::Quarter),
        ],
        vec![Event::Rest(Rest::new(Duration::Measure))],
        vec![],
    ]);
    score.parts[0].staves[0].measures[2].voices.clear();
    let session = opened(score, font);

    // The F line is taken by the F sharp, whatever a click there would spell.
    for (measure, column, position) in [(0, 0, 1), (0, 1, 3), (1, 0, 3), (2, 0, 3)] {
        let point = clicked(&session, measure, column, 0.0, position);
        assert!(session.spot(0, point).is_some(), "on the staff");
        assert_eq!(session.chording(0, point, None), None, "bar {measure}");
    }
    assert_eq!(session.chording(0, Point::new(0.0, 0.0), None), None);
    let free = clicked(&session, 0, 0, 0.0, 3);
    assert!(session.chording(0, free, None).is_some());
}

#[test]
fn chording_leaves_a_chord_drawn_on_another_staff_alone() {
    let mut shifted = Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Quarter));
    shifted.staff_shift = 1;
    let mut score = scored(vec![vec![Event::Chord(shifted), quarter_at(Step::D)]]);
    let mut below = score.parts[0].staves[0].clone();
    below.id = Id::default();
    for measure in &mut below.measures {
        measure.id = Id::default();
        measure.voices[0].events = vec![Event::Rest(Rest::new(Duration::Measure))];
    }
    score.parts[0].staves.push(below);
    score.assign_ids();
    let session = opened(score, font_or_skip!());

    let on_shifted = clicked(&session, 0, 0, 0.0, 6);
    assert_eq!(session.chording(0, on_shifted, None), None);
    let on_other = clicked(&session, 0, 1, 0.0, 6);
    assert!(session.chording(0, on_other, None).is_some());
}

#[test]
fn chording_takes_the_chord_whose_start_is_nearest() {
    let font = font_or_skip!();
    let session = opened(
        scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]),
        font,
    );

    for (along, onset) in [(0.4, beats(0, 1)), (0.6, beats(1, 4))] {
        let point = clicked(&session, 0, 0, along, 6);
        let entry = session.chording(0, point, None).expect("a free line");
        assert_eq!(entry.onset, onset);
    }
}

#[test]
fn chording_adds_in_the_voice_asked_for() {
    let font = font_or_skip!();
    let (high, low) = (Pitch::new(Step::C, 0, 5), Pitch::new(Step::E, 0, 4));
    let mut score = scored(vec![vec![chord_of_pitches(NoteValue::Quarter, &[high])]]);
    let mut second = Voice::new(2);
    second
        .events
        .push(chord_of_pitches(NoteValue::Quarter, &[low]));
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let mut session = opened(score, font);

    let point = clicked(&session, 0, 0, 0.0, 2);
    assert_eq!(session.chording(0, point, Some(3)), None);
    let added = (Pitch::new(Step::G, 0, 4), None);
    for (voice, index, wanted) in [
        (None, 0, vec![added, (high, None)]),
        (Some(2), 1, vec![(low, None), added]),
    ] {
        let entry = session.chording(0, point, voice).expect("a free line");
        session.apply(entry.commands).expect("the edit applies");
        assert_eq!(heads(&session, 0, index, 0), wanted);
        session.undo().expect("one step");
    }
}

#[test]
fn chording_a_tied_chord_adds_the_note_to_it_alone() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C)], vec![quarter_at(Step::C)]]);
    let ties = [(head_of(&score, 0, 0), head_of(&score, 1, 0))];
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, ties[0].0, ties[0].1));
    score.assign_ids();
    let mut session = opened(score, font);

    let point = clicked(&session, 0, 0, 0.0, 2);
    let entry = session.chording(0, point, None).expect("a free line");
    session.apply(entry.commands).expect("the edit applies");

    assert_eq!(heads(&session, 0, 0, 0).len(), 2);
    assert_eq!(heads(&session, 1, 0, 0).len(), 1);
    assert_eq!(curve_ends(&session, SpannerKind::Tie), ties);
}

#[test]
fn chording_prints_the_sign_the_note_needs() {
    let f_sharp = Pitch::new(Step::F, 1, 4);
    let mut signed = chord_of_pitches(NoteValue::Quarter, &[f_sharp]);
    let Event::Chord(chord) = &mut signed else {
        unreachable!("built as a chord");
    };
    chord.notes[0].accidental = Some(Accidental::Sharp);
    let natural = (Pitch::new(Step::F, 0, 4), Some(Accidental::Natural));
    let tied = chord_of_pitches(NoteValue::Quarter, &[f_sharp]);

    // After a sign earlier in the bar, after a note tied over the barline, and
    // under a signature that already says it.
    let after_a_sign = scored(vec![vec![signed.clone(), quarter_at(Step::G)]]);
    let mut after_a_tie = scored(vec![vec![signed], vec![tied, quarter_at(Step::G)]]);
    let (from, to) = (head_of(&after_a_tie, 0, 0), head_of(&after_a_tie, 1, 0));
    after_a_tie.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, from, to));
    after_a_tie.assign_ids();
    let in_g = scored_full(
        vec![Clef::TREBLE],
        Key::Fifths(1),
        TimeSignature::new(4, 4),
        vec![vec![quarter_at(Step::G), quarter_at(Step::G)]],
    );

    for (score, measure, wanted) in [
        (after_a_sign, 0, natural),
        (after_a_tie, 1, natural),
        (in_g, 0, (f_sharp, None)),
    ] {
        let font = font_or_skip!();
        let mut session = opened(score, font);
        let point = clicked(&session, measure, 1, 0.0, 1);
        let entry = session.chording(0, point, None).expect("a free line");
        session.apply(entry.commands).expect("the edit applies");
        assert_eq!(heads(&session, measure, 0, 1)[0], wanted);
    }
}

#[test]
fn chording_reads_the_clef_at_the_chord() {
    let font = font_or_skip!();
    let mut low = chord_of_pitches(NoteValue::Quarter, &[Pitch::new(Step::E, 0, 3)]);
    *low.clef_change_mut() = Some(Clef::BASS);
    let mut session = opened(scored(vec![vec![quarter_at(Step::C), low]]), font);

    // Short of the second chord the treble clef is still in force, but the
    // note joins that chord, which the bass clef draws.
    let point = clicked(&session, 0, 0, 0.8, 2);
    let entry = session.chording(0, point, None).expect("a free line");
    session.apply(entry.commands).expect("the edit applies");

    assert_eq!(
        heads(&session, 0, 0, 1)[0],
        (Pitch::new(Step::B, 0, 2), None)
    );
}

#[test]
fn chording_adds_an_unpitched_note_on_a_percussion_staff() {
    let font = font_or_skip!();
    let mut session = opened(
        fixture(include_str!(
            "../../otofu-musicxml/tests/fixtures/percussion.musicxml"
        )),
        font,
    );

    // The first note is a cross on the C space, the second says no position
    // and so stands on the middle line.
    for (column, position) in [(0, 5), (1, 4)] {
        let point = clicked(&session, 0, column, 0.0, position);
        assert_eq!(session.chording(0, point, None), None);
    }
    let point = clicked(&session, 0, 1, 0.0, 5);
    let entry = session.chording(0, point, None).expect("a free line");
    session.apply(entry.commands).expect("the edit applies");

    let note = session.score().note(entry.entered[0]).expect("added");
    assert_eq!(
        note.placement,
        NotePlacement::Unpitched {
            display: Some((Step::C, 5)),
            sound: None
        }
    );
}

/// A hairpin end as it sits in the score: staff, bar, voice and event, then
/// what it says and its offset.
type HairpinEnd = ((usize, usize, usize, usize), DirectionKind, Beats);

fn hairpin_ends(session: &Session) -> Vec<HairpinEnd> {
    let mut ends = Vec::new();
    for (staff, held) in session.score().parts[0].staves.iter().enumerate() {
        for (measure, held) in held.measures.iter().enumerate() {
            for (voice, held) in held.voices.iter().enumerate() {
                for (event, held) in held.events.iter().enumerate() {
                    ends.extend(
                        held.directions()
                            .iter()
                            .filter(|direction| {
                                matches!(
                                    direction.kind,
                                    DirectionKind::HairpinStart { .. }
                                        | DirectionKind::HairpinStop { .. }
                                )
                            })
                            .map(|direction| {
                                (
                                    (staff, measure, voice, event),
                                    direction.kind.clone(),
                                    direction.offset,
                                )
                            }),
                    );
                }
            }
        }
    }
    ends
}

fn opens(number: u8, shape: Hairpin) -> DirectionKind {
    DirectionKind::HairpinStart { number, shape }
}

fn closes(number: u8) -> DirectionKind {
    DirectionKind::HairpinStop { number }
}

/// Applies the commands, which must rewrite each event at most once.
fn apply_once_each(session: &mut Session, commands: Vec<Command>) {
    let events: Vec<Id> = commands
        .iter()
        .filter_map(|command| match command {
            Command::SetDirections { event, .. } => Some(*event),
            _ => None,
        })
        .collect();
    assert_eq!(
        events.len(),
        events.iter().collect::<BTreeSet<_>>().len(),
        "one SetDirections per event: {commands:?}"
    );
    session.apply(commands).expect("the edit applies");
}

fn press_hairpin(session: &mut Session, ids: &[Id], shape: Hairpin) {
    let sources: Vec<Source> = ids.iter().copied().map(Source::new).collect();
    let commands = session
        .hairpin_toggle(&sources, shape)
        .expect("something changes");
    apply_once_each(session, commands);
}

fn two_bars_of_quarters() -> Score {
    let bar = || {
        [Step::C, Step::D, Step::E, Step::F]
            .map(quarter_at)
            .to_vec()
    };
    scored(vec![bar(), bar()])
}

#[test]
fn hairpin_runs_from_the_first_held_note_to_the_start_of_the_last() {
    let font = font_or_skip!();
    let score = two_bars_of_quarters();
    let held: Vec<Id> = [(0, 1), (0, 2), (0, 3), (1, 0), (1, 1)]
        .map(|(measure, index)| note_id_at(&score, measure, 0, index, 0))
        .to_vec();
    let before = score.clone();
    let mut session = opened(score, font);

    press_hairpin(&mut session, &held, Hairpin::Crescendo);
    let zero = Beats::from_integer(0);
    assert_eq!(
        hairpin_ends(&session),
        [
            ((0, 0, 0, 1), opens(1, Hairpin::Crescendo), zero),
            ((0, 1, 0, 1), closes(1), zero),
        ]
    );
    session.undo().expect("one step");
    assert_restored(session.score(), &before);

    press_hairpin(&mut session, &held, Hairpin::Crescendo);
    press_hairpin(&mut session, &held, Hairpin::Crescendo);
    assert_restored(session.score(), &before);
}

#[test]
fn hairpin_over_one_chord_lasts_its_length() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        directed(
            chord_of_steps(&[Step::C, Step::E], Duration::new(NoteValue::Half)),
            "p",
        ),
        rest_of(NoteValue::Half),
    ]]);
    let (chord, notes) = chord_ids(&score, 0, 0);
    let before = score.clone();
    let mut session = opened(score, font);

    press_hairpin(&mut session, &notes, Hairpin::Diminuendo);
    assert_eq!(
        hairpin_ends(&session),
        [
            (
                (0, 0, 0, 0),
                opens(1, Hairpin::Diminuendo),
                Beats::from_integer(0)
            ),
            ((0, 0, 0, 0), closes(1), beats(1, 2)),
        ]
    );
    assert!(
        !picks_with(&session, chord, MarkRole::Hairpin).is_empty(),
        "the wedge is drawn"
    );

    press_hairpin(&mut session, &notes, Hairpin::Diminuendo);
    assert_restored(session.score(), &before);
}

#[test]
fn hairpin_over_a_piano_goes_once_on_the_upper_staff() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::TREBLE, Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![quarter_at(Step::C), quarter_at(Step::D)]],
    );
    score.parts[0].staves[1].measures[0].voices[0].events =
        vec![quarter_at(Step::E), quarter_at(Step::F)];
    score.assign_ids();
    let held: Vec<Id> = score.parts[0]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures[0].voices[0].events)
        .map(Event::id)
        .collect();
    let mut session = opened(score, font);

    press_hairpin(&mut session, &held, Hairpin::Crescendo);
    let zero = Beats::from_integer(0);
    assert_eq!(
        hairpin_ends(&session),
        [
            ((0, 0, 0, 0), opens(1, Hairpin::Crescendo), zero),
            ((0, 0, 0, 1), closes(1), zero),
        ]
    );
}

#[test]
fn hairpin_goes_from_the_first_chord_of_the_lowest_voice_past_rests() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![
        rest_of(NoteValue::Quarter),
        quarter_at(Step::C),
        quarter_at(Step::D),
        rest_of(NoteValue::Quarter),
    ]]);
    let mut second = Voice::new(2);
    second.events = vec![quarter_at(Step::A), quarter_at(Step::B)];
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let held: Vec<Id> = score.parts[0].staves[0].measures[0]
        .voices
        .iter()
        .flat_map(|voice| &voice.events)
        .map(Event::id)
        .collect();
    let rests = [held[0], held[3]];
    let before = score.clone();
    let mut session = opened(score, font);

    let zero = Beats::from_integer(0);
    press_hairpin(&mut session, &held, Hairpin::Crescendo);
    assert_eq!(
        hairpin_ends(&session),
        [
            ((0, 0, 0, 1), opens(1, Hairpin::Crescendo), zero),
            ((0, 0, 0, 2), closes(1), zero),
        ]
    );
    session.undo().expect("one step");

    press_hairpin(&mut session, &rests, Hairpin::Crescendo);
    assert_eq!(
        hairpin_ends(&session),
        [
            ((0, 0, 0, 0), opens(1, Hairpin::Crescendo), zero),
            ((0, 0, 0, 3), closes(1), zero),
        ]
    );
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn hairpin_other_key_turns_it_round() {
    let font = font_or_skip!();
    let score = two_bars_of_quarters();
    let held = bar_ids(&score, 3);
    let mut session = opened(score, font);

    press_hairpin(&mut session, &held, Hairpin::Crescendo);
    press_hairpin(&mut session, &held, Hairpin::Diminuendo);
    let zero = Beats::from_integer(0);
    assert_eq!(
        hairpin_ends(&session),
        [
            ((0, 0, 0, 0), opens(1, Hairpin::Diminuendo), zero),
            ((0, 0, 0, 2), closes(1), zero),
        ]
    );
}

#[test]
fn hairpin_replaces_an_overlapping_one_and_keeps_an_adjoining_one() {
    let font = font_or_skip!();
    let score = two_bars_of_quarters();
    let held = bar_ids(&score, 4);
    let mut session = opened(score, font);
    let zero = Beats::from_integer(0);

    press_hairpin(&mut session, &held[0..3], Hairpin::Crescendo);
    press_hairpin(&mut session, &held[1..3], Hairpin::Diminuendo);
    let replaced = [
        ((0, 0, 0, 1), opens(1, Hairpin::Diminuendo), zero),
        ((0, 0, 0, 2), closes(1), zero),
    ];
    assert_eq!(hairpin_ends(&session), replaced);

    press_hairpin(&mut session, &held[2..4], Hairpin::Crescendo);
    assert_eq!(
        hairpin_ends(&session),
        [
            replaced[0].clone(),
            replaced[1].clone(),
            ((0, 0, 0, 2), opens(2, Hairpin::Crescendo), zero),
            ((0, 0, 0, 3), closes(2), zero),
        ]
    );
}

#[test]
fn hairpin_takes_a_number_of_its_own_over_its_bars() {
    let font = font_or_skip!();
    let mut score = two_bars_of_quarters();
    let mut second = Voice::new(2);
    second.events = vec![quarter_at(Step::A), quarter_at(Step::B)];
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let upper = bar_ids(&score, 4);
    let lower: Vec<Id> = score.parts[0].staves[0].measures[0].voices[1]
        .events
        .iter()
        .map(Event::id)
        .collect();
    let later: Vec<Id> = (0..3).map(|index| event_id(&score, 1, 0, index)).collect();
    let third_to_fifth = [upper[2], upper[3], later[0]];
    let mut session = opened(score, font);
    let zero = Beats::from_integer(0);

    press_hairpin(&mut session, &third_to_fifth, Hairpin::Diminuendo);
    // Adjoins the first: its start would follow that stop on the third note.
    press_hairpin(&mut session, &upper[0..3], Hairpin::Crescendo);
    press_hairpin(&mut session, &lower, Hairpin::Crescendo);
    press_hairpin(&mut session, &later[1..3], Hairpin::Crescendo);
    assert_eq!(
        hairpin_ends(&session),
        [
            ((0, 0, 0, 0), opens(2, Hairpin::Crescendo), zero),
            ((0, 0, 0, 2), opens(1, Hairpin::Diminuendo), zero),
            ((0, 0, 0, 2), closes(2), zero),
            ((0, 0, 1, 0), opens(3, Hairpin::Crescendo), zero),
            ((0, 0, 1, 1), closes(3), zero),
            ((0, 1, 0, 0), closes(1), zero),
            ((0, 1, 0, 1), opens(2, Hairpin::Crescendo), zero),
            ((0, 1, 0, 2), closes(2), zero),
        ]
    );
}

#[test]
fn hairpin_number_skips_a_stop_left_alone_in_its_bars() {
    let font = font_or_skip!();
    let mut stray = quarter_at(Step::E);
    stray.directions_mut().push(direction(closes(1)));
    let score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D), stray]]);
    let held = bar_ids(&score, 2);
    let mut session = opened(score, font);
    let zero = Beats::from_integer(0);

    press_hairpin(&mut session, &held, Hairpin::Crescendo);
    assert_eq!(
        hairpin_ends(&session),
        [
            ((0, 0, 0, 0), opens(2, Hairpin::Crescendo), zero),
            ((0, 0, 0, 1), closes(2), zero),
            ((0, 0, 0, 2), closes(1), zero),
        ]
    );
}

fn words(text: &str) -> DirectionKind {
    DirectionKind::Words {
        text: text.to_owned(),
        italic: true,
        bold: false,
        size: None,
    }
}

/// A crescendo over three quarters, with a dynamic before its start and words
/// after it.
fn marked_hairpin() -> Score {
    let mut first = quarter_at(Step::C);
    first.directions_mut().extend([
        direction(DirectionKind::Dynamic("p".into())),
        direction(opens(1, Hairpin::Crescendo)),
        direction(words("dolce")),
    ]);
    let mut last = quarter_at(Step::E);
    last.directions_mut().push(direction(closes(1)));
    scored(vec![vec![first, quarter_at(Step::D), last]])
}

fn kinds_at(session: &Session, index: usize) -> Vec<DirectionKind> {
    voice_events(session, 0, 0)[index]
        .directions()
        .iter()
        .map(|direction| direction.kind.clone())
        .collect()
}

#[test]
fn hairpin_picked_is_turned_round_or_taken_off_in_place() {
    let font = font_or_skip!();
    let score = marked_hairpin();
    let first = event_id(&score, 0, 0, 0);
    let before = score.clone();
    let mut session = opened(score, font);
    let press = |session: &mut Session, shape: Hairpin| {
        let sources: Vec<Source> = picks_with(session, first, MarkRole::Hairpin)
            .into_iter()
            .map(|(source, _)| source)
            .collect();
        assert!(!sources.is_empty(), "the hairpin is drawn");
        let commands = session
            .hairpin_toggle(&sources, shape)
            .expect("something changes");
        apply_once_each(session, commands);
    };
    let dynamic = DirectionKind::Dynamic("p".into());

    press(&mut session, Hairpin::Diminuendo);
    assert_eq!(
        kinds_at(&session, 0),
        [
            dynamic.clone(),
            opens(1, Hairpin::Diminuendo),
            words("dolce")
        ]
    );
    assert_eq!(kinds_at(&session, 2), [closes(1)]);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);

    press(&mut session, Hairpin::Crescendo);
    assert_eq!(kinds_at(&session, 0), [dynamic, words("dolce")]);
    assert_eq!(kinds_at(&session, 2), []);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn hairpin_stop_left_alone_has_no_shape_to_change() {
    let font = font_or_skip!();
    let mut stray = quarter_at(Step::C);
    stray.directions_mut().push(direction(closes(1)));
    let score = scored(vec![vec![stray, quarter_at(Step::D)]]);
    let stray = event_id(&score, 0, 0, 0);
    let session = opened(score, font);

    let source = Source::attached(stray, Attached::Direction, 0);
    assert_eq!(session.hairpin_toggle(&[source], Hairpin::Crescendo), None);
    let erasure = session
        .erasure(&[(source, MarkRole::Hairpin)])
        .expect("a hairpin end is a mark");
    assert_eq!(
        erasure.commands,
        [Command::SetDirections {
            event: stray,
            directions: Vec::new(),
        }]
    );
    assert!(erasure.owners.is_empty());
}

#[test]
fn hairpin_delete_takes_both_ends_by_either_one() {
    let font = font_or_skip!();
    let score = marked_hairpin();
    let first = event_id(&score, 0, 0, 0);
    let last = event_id(&score, 0, 0, 2);
    let notes = chord_ids(&score, 0, 0).1;
    let before = score.clone();
    let mut session = opened(score, font);
    let dynamic = DirectionKind::Dynamic("p".into());

    let start = (
        Source::attached(first, Attached::Direction, 1),
        MarkRole::Hairpin,
    );
    let stop = (
        Source::attached(last, Attached::Direction, 0),
        MarkRole::Hairpin,
    );
    assert!(picks_with(&session, first, MarkRole::Hairpin).contains(&start));
    for picks in [vec![start, start], vec![stop], vec![start, stop]] {
        let erasure = session.erasure(&picks).expect("a hairpin is a mark");
        assert_eq!(erasure.commands.len(), 2);
        assert!(erasure.owners.is_empty());
        apply_once_each(&mut session, erasure.commands);
        assert_eq!(kinds_at(&session, 0), [dynamic.clone(), words("dolce")]);
        assert_eq!(kinds_at(&session, 2), []);
        session.undo().expect("one step");
        assert_restored(session.score(), &before);
    }

    // With the dynamic too, the two share a command, and the note it was on
    // is selected for it.
    let mark = (
        Source::attached(first, Attached::Direction, 0),
        MarkRole::Direction,
    );
    let erasure = session.erasure(&[mark, stop]).expect("both are marks");
    assert_eq!(erasure.commands.len(), 2);
    assert_eq!(erasure.owners, notes);
    apply_once_each(&mut session, erasure.commands);
    assert_eq!(kinds_at(&session, 0), [words("dolce")]);
    assert_eq!(kinds_at(&session, 2), []);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn hairpin_runs_between_two_picked_dynamics() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        directed(quarter_at(Step::C), "p"),
        quarter_at(Step::D),
        directed(quarter_at(Step::E), "f"),
    ]]);
    let held =
        [0, 2].map(|index| Source::attached(event_id(&score, 0, 0, index), Attached::Direction, 0));
    let mut session = opened(score, font);

    let commands = session
        .hairpin_toggle(&held, Hairpin::Crescendo)
        .expect("a hairpin to draw");
    apply_once_each(&mut session, commands);
    let zero = Beats::from_integer(0);
    assert_eq!(
        hairpin_ends(&session),
        [
            ((0, 0, 0, 0), opens(1, Hairpin::Crescendo), zero),
            ((0, 0, 0, 2), closes(1), zero),
        ]
    );
}

#[test]
fn hairpin_keys_leave_the_other_directions_of_an_event_as_they_are() {
    let font = font_or_skip!();
    let score = marked_hairpin();
    let held = bar_ids(&score, 3);
    let mut session = opened(score, font);
    let dynamic = DirectionKind::Dynamic("p".into());

    press_hairpin(&mut session, &held, Hairpin::Crescendo);
    assert_eq!(kinds_at(&session, 0), [dynamic.clone(), words("dolce")]);
    assert_eq!(kinds_at(&session, 2), []);

    press_hairpin(&mut session, &held, Hairpin::Diminuendo);
    assert_eq!(
        kinds_at(&session, 0),
        [dynamic, words("dolce"), opens(1, Hairpin::Diminuendo)]
    );
    assert_eq!(kinds_at(&session, 2), [closes(1)]);
}

fn sources(ids: &[Id]) -> Vec<Source> {
    ids.iter().copied().map(Source::new).collect()
}

fn press_dynamic(session: &mut Session, held: &[Source], text: Option<&str>) {
    let commands = session.dynamic_set(held, text).expect("something changes");
    apply_once_each(session, commands);
}

fn dynamic(text: &str) -> DirectionKind {
    DirectionKind::Dynamic(text.to_owned())
}

/// The dynamics of a part, each with the staff, bar, voice and event it is on.
fn dynamics_of(session: &Session, part: usize) -> Vec<((usize, usize, usize, usize), String)> {
    let mut found = Vec::new();
    for (staff, held) in session.score().parts[part].staves.iter().enumerate() {
        for (measure, held) in held.measures.iter().enumerate() {
            for (voice, held) in held.voices.iter().enumerate() {
                for (event, held) in held.events.iter().enumerate() {
                    for direction in held.directions() {
                        if let DirectionKind::Dynamic(text) = &direction.kind {
                            found.push(((staff, measure, voice, event), text.clone()));
                        }
                    }
                }
            }
        }
    }
    found
}

#[test]
fn dynamic_set_goes_on_the_first_held_chord_after_a_rest() {
    let font = font_or_skip!();
    let score = scored(vec![
        vec![
            rest_of(NoteValue::Quarter),
            quarter_at(Step::C),
            quarter_at(Step::D),
        ],
        vec![quarter_at(Step::E)],
    ]);
    let mut held = bar_ids(&score, 3);
    held.push(event_id(&score, 1, 0, 0));
    held.reverse();
    let rest = event_id(&score, 0, 0, 0);
    let before = score.clone();
    let mut session = opened(score, font);

    assert_eq!(session.marked(&held).dynamic, None);
    press_dynamic(&mut session, &sources(&held), Some("mf"));
    assert_eq!(dynamics_of(&session, 0), [((0, 0, 0, 1), "mf".into())]);
    assert_eq!(session.marked(&held).dynamic.as_deref(), Some("mf"));
    session.undo().expect("one step");
    assert_restored(session.score(), &before);

    press_dynamic(&mut session, &sources(&[rest]), Some("p"));
    assert_eq!(dynamics_of(&session, 0), [((0, 0, 0, 0), "p".into())]);
}

#[test]
fn dynamic_set_replaces_the_dynamic_there_and_keeps_the_rest_of_it() {
    let font = font_or_skip!();
    let mut score = marked_hairpin();
    let below = |event: &mut Event| event.directions_mut()[0].placement = Some(Placement::Below);
    below(&mut score.parts[0].staves[0].measures[0].voices[0].events[0]);
    let held = bar_ids(&score, 3);
    let before = score.clone();
    let mut session = opened(score, font);

    assert_eq!(session.marked(&held).dynamic.as_deref(), Some("p"));
    assert_eq!(session.dynamic_set(&sources(&held), Some("p")), None);

    press_dynamic(&mut session, &sources(&held), Some("sfz"));
    let first = &voice_events(&session, 0, 0)[0];
    assert_eq!(first.directions()[0].placement, Some(Placement::Below));
    assert_eq!(
        kinds_at(&session, 0),
        [dynamic("sfz"), opens(1, Hairpin::Crescendo), words("dolce")]
    );
    assert_eq!(kinds_at(&session, 2), [closes(1)]);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn dynamic_set_writes_a_piano_once_on_the_upper_staff() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::TREBLE, Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![quarter_at(Step::C), quarter_at(Step::D)]],
    );
    score.parts[0].staves[1].measures[0].voices[0].events =
        vec![directed(quarter_at(Step::E), "f"), quarter_at(Step::F)];
    score.assign_ids();
    let held: Vec<Id> = score.parts[0]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures[0].voices[0].events)
        .map(Event::id)
        .collect();
    let mut session = opened(score, font);

    assert_eq!(
        session.marked(&held).dynamic,
        None,
        "the lower staff's dynamic is not what a choice replaces"
    );
    press_dynamic(&mut session, &sources(&held), Some("p"));
    assert_eq!(
        dynamics_of(&session, 0),
        [((0, 0, 0, 0), "p".into()), ((1, 0, 0, 0), "f".into())]
    );
}

#[test]
fn dynamic_set_writes_each_part_once() {
    let font = font_or_skip!();
    let score = two_parts();
    let held: Vec<Id> = (0..2).map(|part| first_note_of(&score, part)).collect();
    let mut session = opened(score, font);
    assert_eq!(dynamics_of(&session, 0), []);
    assert_eq!(dynamics_of(&session, 1), []);

    press_dynamic(&mut session, &sources(&held[1..]), Some("f"));
    assert_eq!(
        session.marked(&held).dynamic.as_deref(),
        Some("f"),
        "only the second part has one to replace"
    );
    press_dynamic(&mut session, &sources(&held), Some("pp"));
    assert_eq!(dynamics_of(&session, 0), [((0, 0, 0, 0), "pp".into())]);
    assert_eq!(dynamics_of(&session, 1), [((0, 0, 0, 0), "pp".into())]);
}

#[test]
fn dynamic_set_takes_the_earliest_of_two_voices_then_one_with_a_dynamic() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D)]]);
    let mut second = Voice::new(2);
    second.events = vec![directed(quarter_at(Step::A), "f"), quarter_at(Step::B)];
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let upper = bar_ids(&score, 2);
    let lower: Vec<Id> = score.parts[0].staves[0].measures[0].voices[1]
        .events
        .iter()
        .map(Event::id)
        .collect();
    let before = score.clone();
    let mut session = opened(score, font);

    press_dynamic(&mut session, &sources(&[upper[0], lower[0]]), Some("p"));
    assert_eq!(dynamics_of(&session, 0), [((0, 0, 1, 0), "p".into())]);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);

    press_dynamic(&mut session, &sources(&[upper[1], lower[1]]), Some("p"));
    assert_eq!(dynamics_of(&session, 0)[0], ((0, 0, 0, 1), "p".into()));
    session.undo().expect("one step");

    // The second voice starts first here.
    press_dynamic(&mut session, &sources(&[upper[1], lower[0]]), Some("mp"));
    assert_eq!(dynamics_of(&session, 0), [((0, 0, 1, 0), "mp".into())]);
}

#[test]
fn dynamic_set_to_none_clears_every_held_event() {
    let font = font_or_skip!();
    let mut score = scored_full(
        vec![Clef::TREBLE, Clef::BASS],
        Key::C_MAJOR,
        TimeSignature::new(4, 4),
        vec![vec![
            directed(quarter_at(Step::C), "p"),
            directed(rest_of(NoteValue::Quarter), "f"),
        ]],
    );
    let mut low = directed(quarter_at(Step::E), "ff");
    low.directions_mut().push(direction(words("dolce")));
    score.parts[0].staves[1].measures[0].voices[0].events = vec![low];
    score.assign_ids();
    let held: Vec<Id> = score.parts[0]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures[0].voices[0].events)
        .map(Event::id)
        .collect();
    let before = score.clone();
    let mut session = opened(score, font);

    press_dynamic(&mut session, &sources(&held), None);
    assert_eq!(dynamics_of(&session, 0), []);
    assert_eq!(
        session.score().parts[0].staves[1].measures[0].voices[0].events[0].directions(),
        [direction(words("dolce"))]
    );
    assert_eq!(session.dynamic_set(&sources(&held), None), None);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

#[test]
fn dynamic_set_changes_the_picked_dynamics_together() {
    let font = font_or_skip!();
    let mut first = directed(directed(quarter_at(Step::C), "p"), "f");
    first.directions_mut().insert(1, direction(words("dolce")));
    let score = scored(vec![vec![
        first,
        directed(quarter_at(Step::D), "mf"),
        directed(quarter_at(Step::E), "pp"),
    ]]);
    let ids = bar_ids(&score, 3);
    let pick = |event: usize, index| Source::attached(ids[event], Attached::Direction, index);
    // The words and a repeated pick change nothing.
    let held = [pick(0, 0), pick(0, 1), pick(0, 2), pick(1, 0), pick(1, 0)];
    let before = score.clone();
    let mut session = opened(score, font);

    press_dynamic(&mut session, &held, Some("ff"));
    assert_eq!(
        kinds_at(&session, 0),
        [dynamic("ff"), words("dolce"), dynamic("ff")]
    );
    assert_eq!(kinds_at(&session, 1), [dynamic("ff")]);
    assert_eq!(kinds_at(&session, 2), [dynamic("pp")]);
    assert_eq!(session.dynamic_set(&held, Some("ff")), None);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);

    press_dynamic(&mut session, &held, None);
    assert_eq!(kinds_at(&session, 0), [words("dolce")]);
    assert_eq!(kinds_at(&session, 1), []);
    assert_eq!(kinds_at(&session, 2), [dynamic("pp")]);
    session.undo().expect("one step");
    assert_restored(session.score(), &before);
}

fn press_articulation(session: &mut Session, ids: &[Id], mark: Articulation) {
    let commands = session
        .articulation_toggle(ids, mark)
        .expect("something changes");
    session.apply(commands).expect("the edit applies");
}

fn press_fermata(session: &mut Session, ids: &[Id]) {
    let commands = session.fermata_toggle(ids).expect("something changes");
    session.apply(commands).expect("the edit applies");
}

fn articulations_at(session: &Session, index: usize) -> &[Articulation] {
    &chord_at(session, index).articulations
}

/// A quarter carrying `marks`.
fn articulated(step: Step, marks: &[Articulation]) -> Event {
    let mut event = quarter_at(step);
    let Event::Chord(chord) = &mut event else {
        panic!("a chord")
    };
    chord.articulations = marks.to_vec();
    event
}

#[test]
fn articulation_toggle_adds_where_missing_then_takes_off_every_one() {
    let font = font_or_skip!();
    let score = scored(vec![vec![
        articulated(Step::C, &[Articulation::Tenuto]),
        rest_of(NoteValue::Quarter),
        quarter_at(Step::D),
    ]]);
    let ids = bar_ids(&score, 3);
    let before = score.clone();
    let mut session = opened(score, font);

    let commands = session
        .articulation_toggle(&ids, Articulation::Tenuto)
        .expect("one chord lacks it");
    assert_eq!(
        commands,
        [Command::SetArticulations {
            chord: ids[2],
            articulations: vec![Articulation::Tenuto],
        }]
    );
    session.apply(commands).expect("the edit applies");
    assert_eq!(
        session.marked(&ids).articulations,
        [Articulation::Tenuto],
        "a rest has no marks to share"
    );

    press_articulation(&mut session, &ids, Articulation::Tenuto);
    assert_eq!(articulations_at(&session, 0), []);
    assert_eq!(articulations_at(&session, 2), []);
    assert_eq!(session.marked(&ids).articulations, []);
    session.undo().expect("one step");
    session.undo().expect("one step");
    assert_restored(session.score(), &before);

    assert_eq!(
        session.articulation_toggle(&ids[1..2], Articulation::Tenuto),
        None
    );
    assert_eq!(session.articulation_toggle(&[], Articulation::Tenuto), None);
    press_articulation(&mut session, &ids[2..], Articulation::Accent);
    press_articulation(&mut session, &ids[2..], Articulation::Accent);
    assert_restored(session.score(), &before);
}

#[test]
fn articulation_toggle_orders_marks_from_the_note_outwards() {
    let font = font_or_skip!();
    let breath = Articulation::BreathMark(BreathShape::Comma);
    let score = scored(vec![vec![articulated(Step::C, &[breath])]]);
    let ids = bar_ids(&score, 1);
    let mut session = opened(score, font);

    for mark in [
        Articulation::UpBow,
        Articulation::Tenuto,
        Articulation::Accent,
        Articulation::Staccato,
    ] {
        press_articulation(&mut session, &ids, mark);
    }
    assert_eq!(
        articulations_at(&session, 0),
        [
            Articulation::Staccato,
            Articulation::Tenuto,
            Articulation::Accent,
            Articulation::UpBow,
            breath,
        ]
    );
}

#[test]
fn articulation_toggle_leaves_the_order_of_marks_already_there() {
    let font = font_or_skip!();
    let score = scored(vec![vec![articulated(
        Step::C,
        &[Articulation::Accent, Articulation::Staccato],
    )]]);
    let ids = bar_ids(&score, 1);
    let mut session = opened(score, font);

    press_articulation(&mut session, &ids, Articulation::Tenuto);
    assert_eq!(
        articulations_at(&session, 0),
        [
            Articulation::Tenuto,
            Articulation::Accent,
            Articulation::Staccato,
        ]
    );
}

#[test]
fn still_picked_keeps_a_mark_whose_neighbour_was_replaced() {
    let font = font_or_skip!();
    let score = scored(vec![vec![articulated(
        Step::C,
        &[Articulation::Staccato, Articulation::UpBow],
    )]]);
    let ids = bar_ids(&score, 1);
    let session = opened(score, font);
    let picks = [0, 1].map(|at| Source::attached(ids[0], Attached::Articulation, at));

    for (mark, kept) in [
        // In the staccato's place.
        (Articulation::Staccatissimo, &picks[1..]),
        // Before the up-bow, which moves.
        (Articulation::Tenuto, &picks[..1]),
        // The up-bow moves down into the place of the staccato.
        (Articulation::Staccato, &[]),
    ] {
        let commands = session
            .articulation_toggle(&ids, mark)
            .expect("something to do");
        assert_eq!(session.still_picked(&picks, &commands), kept, "{mark:?}");
    }
}

#[test]
fn articulation_toggle_replaces_the_mark_it_cannot_stand_with() {
    let font = font_or_skip!();
    let score = scored(vec![vec![articulated(
        Step::C,
        &[
            Articulation::Staccato,
            Articulation::Tenuto,
            Articulation::Accent,
            Articulation::UpBow,
        ],
    )]]);
    let ids = bar_ids(&score, 1);
    let mut session = opened(score, font);

    for (mark, expected) in [
        (Articulation::Staccatissimo, Articulation::Staccato),
        (Articulation::Marcato, Articulation::Accent),
        (Articulation::DownBow, Articulation::UpBow),
    ] {
        press_articulation(&mut session, &ids, mark);
        assert!(!articulations_at(&session, 0).contains(&expected));
    }
    assert_eq!(
        articulations_at(&session, 0),
        [
            Articulation::Staccatissimo,
            Articulation::Tenuto,
            Articulation::Marcato,
            Articulation::DownBow,
        ]
    );
    for (mark, gone) in [
        (Articulation::Staccato, Articulation::Staccatissimo),
        (Articulation::Accent, Articulation::Marcato),
        (Articulation::UpBow, Articulation::DownBow),
    ] {
        press_articulation(&mut session, &ids, mark);
        assert!(!articulations_at(&session, 0).contains(&gone));
    }
}

#[test]
fn playing_marks_replace_those_of_their_set() {
    use Articulation as A;
    let font = font_or_skip!();
    let score = scored(vec![vec![
        quarter_at(Step::C),
        rest_of(NoteValue::Quarter),
        quarter_at(Step::D),
    ]]);
    let ids = bar_ids(&score, 3);
    let mut session = opened(score, font);

    let sets: [&[A]; 6] = [
        &[A::Staccato, A::Staccatissimo, A::Spiccato],
        &[A::Accent, A::Marcato, A::SoftAccent],
        &[A::Stress, A::Unstress],
        &[A::UpBow, A::DownBow],
        &[A::Stopped, A::HalfStopped, A::Open],
        &[A::DoubleTongue, A::TripleTongue],
    ];
    // The marks of no set, which stand with any other.
    let free = [
        A::Tenuto,
        A::Harmonic,
        A::OpenString,
        A::ThumbPosition,
        A::SnapPizzicato,
        A::Fingernails,
    ];
    for mark in free {
        press_articulation(&mut session, &ids, mark);
    }
    for set in sets {
        // Round to the first again, so that each member is replaced once.
        for &mark in set.iter().chain(set.first()) {
            press_articulation(&mut session, &ids, mark);
            for at in [0, 2] {
                let of_set: Vec<A> = articulations_at(&session, at)
                    .iter()
                    .copied()
                    .filter(|held| set.contains(held))
                    .collect();
                assert_eq!(of_set, [mark]);
            }
        }
    }
    // One mark of each set, beside all the free ones.
    for at in [0, 2] {
        let held = articulations_at(&session, at);
        assert_eq!(held.len(), sets.len() + free.len(), "{held:?}");
        assert!(free.iter().all(|mark| held.contains(mark)), "{held:?}");
    }

    // The last member of a set replaces the first as well.
    press_articulation(&mut session, &ids, A::Open);
    press_articulation(&mut session, &ids, A::Stopped);
    assert!(!articulations_at(&session, 0).contains(&A::Open));

    // Chords that hold different marks of a set all take the pressed one, and
    // the next press takes it off them all.
    press_articulation(&mut session, &ids[2..], A::HalfStopped);
    let commands = session
        .articulation_toggle(&ids, A::HalfStopped)
        .expect("one chord lacks it");
    assert_eq!(commands.len(), 1, "the chord that has it is left as it is");
    session.apply(commands).expect("the edit applies");
    for at in [0, 2] {
        let held = articulations_at(&session, at);
        assert!(held.contains(&A::HalfStopped) && !held.contains(&A::Stopped));
    }
    press_articulation(&mut session, &ids, A::HalfStopped);
    for at in [0, 2] {
        assert!(!articulations_at(&session, at).contains(&A::HalfStopped));
    }
}

#[test]
fn playing_marks_stand_between_accent_and_bow() {
    use Articulation as A;
    let font = font_or_skip!();
    let breath = A::BreathMark(BreathShape::Comma);
    let score = scored(vec![vec![
        articulated(Step::C, &[A::Accent, A::UpBow]),
        articulated(Step::D, &[breath]),
    ]]);
    let ids = bar_ids(&score, 2);
    let mut session = opened(score, font);

    for mark in [
        A::Harmonic,
        A::OpenString,
        A::ThumbPosition,
        A::SnapPizzicato,
        A::Fingernails,
        A::Stopped,
        A::HalfStopped,
        A::Open,
        A::DoubleTongue,
        A::TripleTongue,
    ] {
        press_articulation(&mut session, &ids[..1], mark);
        assert_eq!(articulations_at(&session, 0), [A::Accent, mark, A::UpBow]);
        press_articulation(&mut session, &ids[..1], mark);
    }

    // Spiccato is stored where a staccato is, and soft accent, stress and
    // unstress where an accent is, wherever each is drawn.
    for mark in [A::DownBow, A::Harmonic, A::Stress, A::Tenuto, A::Spiccato] {
        press_articulation(&mut session, &ids[1..], mark);
    }
    assert_eq!(
        articulations_at(&session, 1),
        [
            A::Spiccato,
            A::Tenuto,
            A::Stress,
            A::Harmonic,
            A::DownBow,
            breath,
        ]
    );
    for mark in [A::SoftAccent, A::Unstress] {
        press_articulation(&mut session, &ids[1..], mark);
    }
    assert_eq!(
        articulations_at(&session, 1),
        [
            A::Spiccato,
            A::Tenuto,
            A::SoftAccent,
            A::Unstress,
            A::Harmonic,
            A::DownBow,
            breath,
        ]
    );
}

#[test]
fn playing_marks_undo_gives_the_document_back() {
    use Articulation as A;
    let font = font_or_skip!();
    let score = scored(vec![vec![
        articulated(Step::C, &[A::Staccato, A::UpBow]),
        rest_of(NoteValue::Quarter),
        quarter_at(Step::D),
    ]]);
    let ids = bar_ids(&score, 3);
    let mut session = opened(score, font);
    let before = serde_json::to_string(session.score()).expect("a score");

    let marks = [
        A::Harmonic,
        A::Spiccato,
        A::Stopped,
        A::Open,
        A::Open,
        A::Stress,
    ];
    for mark in marks {
        press_articulation(&mut session, &ids, mark);
    }
    for _ in marks {
        session.undo().expect("one step");
    }
    assert_eq!(
        serde_json::to_string(session.score()).expect("a score"),
        before
    );
}

#[test]
fn playing_marks_stay_on_the_first_piece_of_a_cut_note() {
    use Articulation as A;
    let font = font_or_skip!();
    let marks = [A::Stress, A::Harmonic, A::SnapPizzicato];
    let breath = A::BreathMark(BreathShape::Comma);
    let score = scored(vec![
        vec![
            quarter_at(Step::C),
            quarter_at(Step::D),
            quarter_at(Step::E),
            articulated(Step::F, &[marks[0], marks[1], marks[2], breath]),
        ],
        vec![quarter_at(Step::G)],
    ]);
    let marked = event_id(&score, 0, 0, 3);
    let mut session = opened(score, font);

    // An eighth inserted before it pushes half of the note over the barline.
    let caret = Caret {
        part: 0,
        staff: 0,
        measure: 0,
        onset: beats(0, 1),
    };
    let eighth = Event::Chord(Chord::single(
        Pitch::new(Step::B, 0, 4),
        Duration::new(NoteValue::Eighth),
    ));
    let entry = session
        .entry_at(caret, None, eighth, EntryMode::Insert)
        .expect("enters");
    session.apply(entry.commands).expect("the edit applies");

    let Some(Event::Chord(head)) = voice_events(&session, 0, 0).last() else {
        panic!("a chord ends the bar")
    };
    let Event::Chord(tail) = &voice_events(&session, 1, 0)[0] else {
        panic!("a chord opens the next")
    };
    assert_eq!(head.id, marked);
    assert_eq!(head.articulations, marks);
    // The breath goes to the end of the note, which shows it was cut.
    assert_eq!(tail.articulations, [breath]);
}

#[test]
fn fermata_toggle_takes_rests_and_leaves_an_imported_shape() {
    let font = font_or_skip!();
    let square = Fermata {
        shape: FermataShape::Long,
        placement: Some(Placement::Below),
    };
    let mut first = quarter_at(Step::C);
    *first.fermata_mut() = Some(square);
    let score = scored(vec![vec![
        first,
        rest_of(NoteValue::Quarter),
        quarter_at(Step::D),
    ]]);
    let ids = bar_ids(&score, 3);
    let before = score.clone();
    let mut session = opened(score, font);
    let fermatas = |session: &Session| -> Vec<Option<Fermata>> {
        voice_events(session, 0, 0)
            .iter()
            .map(Event::fermata)
            .collect()
    };

    assert!(!session.marked(&ids).fermata);
    press_fermata(&mut session, &ids);
    let plain = Some(Fermata::default());
    assert_eq!(fermatas(&session), [Some(square), plain, plain]);
    assert!(session.marked(&ids).fermata);

    press_fermata(&mut session, &ids);
    assert_eq!(fermatas(&session), [None, None, None]);
    session.undo().expect("one step");
    session.undo().expect("one step");
    assert_restored(session.score(), &before);

    press_fermata(&mut session, &ids[1..]);
    press_fermata(&mut session, &ids[1..]);
    assert_restored(session.score(), &before);
    assert_eq!(session.fermata_toggle(&[]), None);
    assert!(!session.marked(&[]).fermata);
}

/// Part, staff, bar and voice number.
type Place = (usize, usize, usize, u8);

/// Whether the bar is in free time, what its metre holds and how long the
/// voice runs.
type Length = (bool, Beats, Beats);

fn bar_lengths(score: &Score) -> BTreeMap<Place, Length> {
    let mut lengths = BTreeMap::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            let mut time = TimeSignature::new(4, 4);
            for (bar, measure) in held.measures.iter().enumerate() {
                if let Some(stated) = &measure.attributes.time {
                    time = stated.clone();
                }
                for voice in &measure.voices {
                    lengths.insert(
                        (part, staff, bar, voice.number),
                        (
                            matches!(time, TimeSignature::Free),
                            time.measure_length(),
                            voice.length(&time),
                        ),
                    );
                }
            }
        }
    }
    lengths
}

/// The span of each tuplet by part, staff and voice number, in score order,
/// asserting that the flags stand at its two ends. One imported without flags
/// has none to assert.
fn tuplet_spans(score: &Score) -> BTreeMap<(usize, usize, u8), Vec<Beats>> {
    let mut spans: BTreeMap<_, Vec<Beats>> = BTreeMap::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            let mut time = TimeSignature::new(4, 4);
            for measure in &held.measures {
                if let Some(stated) = &measure.attributes.time {
                    time = stated.clone();
                }
                for voice in &measure.voices {
                    let mut open: Option<Beats> = None;
                    for event in &voice.events {
                        let (start, stop) = match event {
                            Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop),
                            Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop),
                        };
                        if start {
                            assert_eq!(open, None, "a tuplet starts inside another");
                            open = Some(Beats::default());
                        }
                        let Some(span) = &mut open else {
                            assert!(!stop, "a tuplet stops without a start");
                            continue;
                        };
                        assert!(event.duration().tuplet().is_some(), "a tuplet is cut");
                        *span += event.whole_notes(&time);
                        if stop {
                            spans
                                .entry((part, staff, voice.number))
                                .or_default()
                                .extend(open.take());
                        }
                    }
                    assert_eq!(open, None, "a tuplet is left open");
                }
            }
        }
    }
    spans
}

/// Runs one edit and holds it to what entry must keep: each bar as long as it
/// was or filled to its metre, each tuplet whole, and one undo to take it
/// back. The edit is redone for the caller to look at.
fn kept<T>(session: &mut Session, edit: impl FnOnce(&mut Session) -> T) -> T {
    let json = |session: &Session| serde_json::to_string(session.score()).expect("a score");
    let (before, lengths) = (json(session), bar_lengths(session.score()));
    let spans = tuplet_spans(session.score());

    let made = edit(session);

    let after = bar_lengths(session.score());
    for (place, &(free, metre, length)) in &after {
        let held = lengths.get(place).map(|&(_, _, length)| length);
        assert!(
            free || length == metre || held == Some(length),
            "{place:?} runs {length}, not {held:?} or {metre}"
        );
    }
    assert!(lengths.keys().all(|place| after.contains_key(place)));
    assert_eq!(tuplet_spans(session.score()), spans);

    let edited = json(session);
    session.undo().expect("one step to undo");
    assert_eq!(json(session), before);
    session.redo().expect("a step to redo");
    assert_eq!(json(session), edited);
    made
}

/// A point on the first staff of the first system, on the moment of a column.
fn on_column(session: &Session, measure: usize, column: usize) -> Point {
    let staff = &session.layout().pages[0].systems[0].staves[0];
    Point::new(staff.measures[measure].columns[column].x, staff.top + 2.0)
}

/// Clicks a rest in, holding the edit to the invariants.
fn click_rest(session: &mut Session, point: Point, value: NoteValue, mode: EntryMode) -> Entry {
    let entry = session
        .placing(0, point, value, None, mode, true)
        .expect("the point is on the staff");
    kept(session, |session| {
        session
            .apply(entry.commands.clone())
            .expect("the bar takes it")
    });
    entry
}

#[test]
fn rest_entered_by_a_click() {
    let font = font_or_skip!();
    let steps = [Step::C, Step::D, Step::E, Step::F];
    let score = scored(vec![steps.map(quarter_at).to_vec()]);
    for (mode, expected) in [
        (EntryMode::Overwrite, [Some(Step::C), None, Some(Step::E)]),
        (EntryMode::Insert, [Some(Step::C), None, Some(Step::D)]),
    ] {
        let Some(font) = self::font() else { return };
        let mut session = opened(score.clone(), font);
        let point = on_column(&session, 0, 1);

        let entry = click_rest(&mut session, point, NoteValue::Quarter, mode);

        assert_eq!(entry.onset, beats(1, 4), "{mode:?}");
        let events = voice_events(&session, 0, 0);
        assert_eq!(entry.entered, [events[1].id()], "{mode:?}");
        assert_eq!(
            events[1].duration(),
            Duration::new(NoteValue::Quarter),
            "{mode:?}"
        );
        let drawn: Vec<Option<Step>> = events[..3]
            .iter()
            .map(|event| match event {
                Event::Chord(chord) => chord.notes[0].pitch().map(|pitch| pitch.step),
                Event::Rest(_) => None,
            })
            .collect();
        assert_eq!(drawn, expected, "{mode:?}");
    }

    // Off every staff there is nowhere to put a rest either.
    let session = opened(score, font);
    assert_eq!(
        session.placing(
            0,
            Point::new(-50.0, -50.0),
            NoteValue::Quarter,
            None,
            EntryMode::Overwrite,
            true
        ),
        None
    );
}

#[test]
fn rest_entered_over_a_whole_bar_is_a_measure_rest() {
    let font = font_or_skip!();
    let steps = [Step::C, Step::D, Step::E, Step::F];
    let full = scored(vec![steps.map(quarter_at).to_vec()]);
    for mode in [EntryMode::Overwrite, EntryMode::Insert] {
        let Some(font) = self::font() else { return };
        let mut session = opened(full.clone(), font);
        let point = on_column(&session, 0, 0);

        click_rest(&mut session, point, NoteValue::Whole, mode);

        assert_eq!(written(&session, 0, 0), [Duration::Measure], "{mode:?}");
    }

    // Half the bar is not the bar.
    let mut session = opened(full, font);
    let point = on_column(&session, 0, 0);
    click_rest(&mut session, point, NoteValue::Half, EntryMode::Overwrite);
    assert_eq!(written(&session, 0, 0)[0], Duration::new(NoteValue::Half));

    // An overfull voice is not filled by a rest of the metre, and a bar in
    // free time has no length for one to fill.
    let mut over = scored(vec![vec![
        quarter_at(Step::C),
        quarter_at(Step::D),
        quarter_at(Step::E),
        quarter_at(Step::F),
        quarter_at(Step::G),
    ]]);
    let mut free = over.clone();
    free.parts[0].staves[0].measures[0].attributes.time = Some(TimeSignature::Free);
    over.assign_ids();
    free.assign_ids();
    for score in [over, free] {
        let Some(font) = self::font() else { return };
        let mut session = opened(score, font);
        let point = on_column(&session, 0, 0);

        click_rest(&mut session, point, NoteValue::Whole, EntryMode::Overwrite);

        assert_eq!(written(&session, 0, 0)[0], Duration::new(NoteValue::Whole));
    }
}

/// Whether a slur or tie is drawn bulging downwards: the side of the line
/// between its ends that the outer control points are on.
fn bulges_down(session: &Session, curve: Id) -> bool {
    let source = Some(Source::new(curve));
    let path = session
        .layout()
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .filter(|mark| mark.source == source)
        .find_map(|mark| match &mark.kind {
            MarkKind::Path(shape) => Some(&shape.path),
            _ => None,
        })
        .expect("the curve is drawn");
    let [
        PathCommand::MoveTo(from),
        PathCommand::CubicTo {
            control1,
            control2,
            to,
        },
        ..,
    ] = path.commands[..]
    else {
        panic!("a curve opens with a cubic: {path:?}");
    };
    control1.y + control2.y > from.y + to.y
}

fn side_set(session: &Session, curve: Id) -> Option<Placement> {
    session.score().parts[0]
        .spanners
        .iter()
        .find(|spanner| spanner.id == curve)
        .expect("the curve is there")
        .placement
}

fn flipped(session: &mut Session, curves: &[Id]) {
    let commands = session
        .curve_flip(curves)
        .expect("there is a side to turn to");
    session.apply(commands).expect("the batch applies");
}

/// A tie on a low note, which arches below, a slur from a low note to a much
/// higher one, which arches above and steeply, and a slur over high notes.
fn curved() -> (Score, [Id; 3]) {
    let chord = |step, octave| {
        Event::Chord(Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Quarter),
        ))
    };
    let mut score = scored(vec![
        vec![
            chord(Step::F, 4),
            chord(Step::F, 4),
            chord(Step::C, 4),
            chord(Step::C, 6),
        ],
        vec![
            chord(Step::F, 5),
            chord(Step::G, 5),
            chord(Step::F, 5),
            chord(Step::E, 5),
        ],
    ]);
    let notes = [0, 1].map(|index| note_id_at(&score, 0, 0, index, 0));
    let rising = [2, 3].map(|index| chord_ids(&score, 0, index).0);
    let high = [0, 3].map(|index| chord_ids(&score, 1, index).0);
    let spanners = &mut score.parts[0].spanners;
    spanners.push(Spanner::new(SpannerKind::Tie, notes[0], notes[1]));
    spanners.push(Spanner::new(SpannerKind::Slur, rising[0], rising[1]));
    spanners.push(Spanner::new(SpannerKind::Slur, high[0], high[1]));
    score.assign_ids();
    let ids = [0, 1, 2].map(|index| score.parts[0].spanners[index].id);
    (score, ids)
}

#[test]
fn curve_flip_leaves_the_drawn_side() {
    let font = font_or_skip!();
    let (score, curves) = curved();
    let before = serde_json::to_string(&score).expect("a score");
    let mut session = opened(score, font);

    for curve in curves {
        assert_eq!(side_set(&session, curve), None);
        let down = bulges_down(&session, curve);
        let (there, back) = if down {
            (Placement::Above, Placement::Below)
        } else {
            (Placement::Below, Placement::Above)
        };
        flipped(&mut session, &[curve]);
        assert_eq!(side_set(&session, curve), Some(there));
        assert_eq!(bulges_down(&session, curve), !down);
        flipped(&mut session, &[curve]);
        assert_eq!(side_set(&session, curve), Some(back));
        assert_eq!(bulges_down(&session, curve), down);
        session.undo().expect("one step");
        session.undo().expect("one step");
    }
    assert_eq!(
        serde_json::to_string(session.score()).expect("a score"),
        before
    );

    let note = note_id_at(session.score(), 0, 0, 0, 0);
    assert_eq!(session.curve_flip(&[note]), None);
}

#[test]
fn curve_flip_turns_all_to_one_side() {
    let font = font_or_skip!();
    let (score, curves) = curved();
    let before = serde_json::to_string(&score).expect("a score");
    let mut session = opened(score, font);
    let [tie, rising, high] = curves;
    assert!(bulges_down(&session, tie));
    assert!(!bulges_down(&session, rising) && !bulges_down(&session, high));

    // The first held is the tie, drawn below, so all go above.
    flipped(&mut session, &curves);
    for curve in curves {
        assert_eq!(side_set(&session, curve), Some(Placement::Above));
        assert!(!bulges_down(&session, curve));
    }
    session.undo().expect("one step for all three");
    assert_eq!(
        serde_json::to_string(session.score()).expect("a score"),
        before
    );

    // With a slur drawn above held first, all go below.
    flipped(&mut session, &[high, tie, rising]);
    for curve in curves {
        assert_eq!(side_set(&session, curve), Some(Placement::Below));
        assert!(bulges_down(&session, curve));
    }
    // A side that is set is read before the drawing.
    flipped(&mut session, &[tie]);
    let commands = session
        .curve_flip(&[rising, tie, high])
        .expect("the slurs turn");
    assert_eq!(
        commands,
        [rising, high].map(|spanner| Command::SetSpannerPlacement {
            spanner,
            placement: Some(Placement::Above),
        })
    );
}

#[test]
fn curve_flip_auto_clears() {
    let font = font_or_skip!();
    let (score, curves) = curved();
    let mut session = opened(score, font);
    let sides = curves.map(|curve| bulges_down(&session, curve));
    assert_eq!(session.curve_auto(&curves), None);

    flipped(&mut session, &curves);
    let flipped_score = serde_json::to_string(session.score()).expect("a score");
    let commands = session.curve_auto(&curves).expect("three have a side set");
    assert_eq!(commands.len(), 3);
    session.apply(commands).expect("the batch applies");
    for (curve, down) in curves.into_iter().zip(sides) {
        assert_eq!(side_set(&session, curve), None);
        assert_eq!(bulges_down(&session, curve), down);
    }
    assert_eq!(session.curve_auto(&curves), None);
    session.undo().expect("one step");
    assert_eq!(
        serde_json::to_string(session.score()).expect("a score"),
        flipped_score
    );
}

/// A bar of C, then D led into by B and a slashed A, then E and F.
fn graced_bar() -> Score {
    let mut d = graced(quarter_at(Step::D), &[Step::B, Step::A]);
    if let Event::Chord(chord) = &mut d {
        chord.graces[1].slash = true;
    }
    scored(vec![vec![
        quarter_at(Step::C),
        d,
        quarter_at(Step::E),
        quarter_at(Step::F),
    ]])
}

/// Writes `event` over what stands `onset` into the first bar, and checks that
/// ids stay unique and that undo restores the score exactly.
fn overwritten(session: &mut Session, onset: Beats, event: Event) -> Entry {
    let before = session.score().clone();
    let caret = Caret {
        part: 0,
        staff: 0,
        measure: 0,
        onset,
    };
    let entry = session
        .entry_at(caret, None, event, EntryMode::Overwrite)
        .expect("the bar takes it");
    let unique = |score: &Score| {
        let ids: Vec<Id> = score.ids().collect();
        ids.len() == ids.iter().collect::<BTreeSet<_>>().len()
    };

    session.apply(entry.commands.clone()).expect("a good batch");
    assert!(unique(session.score()), "an id is used twice");
    let after = session.score().clone();
    session.undo().expect("undoable");
    assert_restored(session.score(), &before);
    session.redo().expect("redoable");
    assert_restored(session.score(), &after);
    entry
}

/// The graces anywhere in the first bar.
fn graces_left(session: &Session) -> usize {
    voice_events(session, 0, 0)
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.graces.len(),
            Event::Rest(_) => 0,
        })
        .sum()
}

#[test]
fn overwrite_graces_stay_at_the_same_start() {
    for value in [NoteValue::Eighth, NoteValue::Quarter, NoteValue::Half] {
        let score = graced_bar();
        let had = graces_at(&score, 0, 0, 1).to_vec();
        let mut session = opened(score, font_or_skip!());
        let g = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(value));

        let entry = overwritten(&mut session, beats(1, 4), Event::Chord(g));

        let Event::Chord(chord) = &voice_events(&session, 0, 0)[1] else {
            panic!("the entered chord stands second")
        };
        assert_eq!(chord.duration, Duration::new(value));
        assert_eq!(chord.graces, had, "{value:?}");
        for (kept, old) in chord.graces.iter().zip(&had) {
            assert_ne!(kept.id, old.id);
            assert_ne!(kept.notes[0].id, old.notes[0].id);
        }
        assert_eq!(
            entry.entered,
            [chord.notes[0].id],
            "only the note written is entered"
        );
    }
}

#[test]
fn overwrite_graces_go_with_a_note_covered_later() {
    let font = font_or_skip!();
    let mut session = opened(graced_bar(), font);
    let half = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Half));

    overwritten(&mut session, Beats::default(), Event::Chord(half));

    assert_eq!(graces_left(&session), 0);
}

#[test]
fn overwrite_graces_are_not_given_to_a_rest() {
    let font = font_or_skip!();
    let mut session = opened(graced_bar(), font);

    overwritten(&mut session, beats(1, 4), rest_of(NoteValue::Quarter));

    assert!(matches!(voice_events(&session, 0, 0)[1], Event::Rest(_)));
    assert_eq!(graces_left(&session), 0);
}

#[test]
fn overwrite_graces_in_a_tuplet() {
    let font = font_or_skip!();
    let mut score = triplet_score();
    let d = &mut score.parts[0].staves[0].measures[0].voices[0].events[1];
    *d = graced(d.clone(), &[Step::B]);
    score.assign_ids();
    let had = graces_at(&score, 0, 0, 1).to_vec();
    let mut session = opened(score, font);
    let g = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Eighth));

    overwritten(&mut session, beats(1, 12), Event::Chord(g));

    let Event::Chord(chord) = &voice_events(&session, 0, 0)[1] else {
        panic!("the entered chord stands second")
    };
    assert_eq!(chord.notes[0].pitch(), Some(Pitch::new(Step::G, 0, 4)));
    assert_eq!(chord.duration, in_triplet(NoteValue::Eighth, 0));
    assert_eq!(chord.graces, had);
}

#[test]
fn overwrite_graces_stay_where_they_stood_under_an_octave_line() {
    // Over the whole bar, up to the note written over, and over that note alone.
    for (from, to) in [(0, 3), (0, 1), (1, 1)] {
        let mut score = graced_bar();
        let line = Spanner::new(
            SpannerKind::OctaveLine { octaves: 1 },
            event_id(&score, 0, 0, from),
            event_id(&score, 0, 0, to),
        );
        score.parts[0].spanners.push(line);
        score.assign_ids();
        let had = graces_at(&score, 0, 0, 1).to_vec();
        let mut session = opened(score, font_or_skip!());
        let g = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));

        overwritten(&mut session, beats(1, 4), Event::Chord(g));

        // The pitches stay, and so does the line over them.
        let score = session.score();
        assert_eq!(graces_at(score, 0, 0, 1), had, "{from}..{to}");
        let lines: Vec<(Id, Id)> = score.parts[0]
            .spanners
            .iter()
            .map(|line| (line.from, line.to))
            .collect();
        assert_eq!(
            lines,
            [(event_id(score, 0, 0, from), event_id(score, 0, 0, to))],
            "{from}..{to}"
        );
    }
}

/// The first bar of one staff as whether each event is a rest, and its value.
fn first_bar(session: &Session) -> Vec<(bool, Duration)> {
    session.score().parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .map(|event| (matches!(event, Event::Rest(_)), event.duration()))
        .collect()
}

/// A bar of four-four: a quarter, a quarter rest, a quarter and a quarter rest.
fn rested(second: Event) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        measures: 1,
        ..Blank::default()
    });
    score.parts[0].staves[0].measures[0].voices[0].events = vec![
        quarter(),
        second,
        quarter(),
        Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))),
    ];
    score.assign_ids();
    score
}

fn quarter_rest() -> Event {
    Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)))
}

fn written_as(value: NoteValue) -> (bool, Duration) {
    (false, Duration::new(value))
}

fn silent_for(value: NoteValue) -> (bool, Duration) {
    (true, Duration::new(value))
}

#[test]
fn digit_on_a_rest_makes_it_longer() {
    let score = rested(quarter_rest());
    let held = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font_or_skip!());
    let change = session.revaluing(&[held], NoteValue::Half);
    rewrite(&mut session, change);
    assert_eq!(
        first_bar(&session),
        [
            written_as(NoteValue::Quarter),
            silent_for(NoteValue::Half),
            written_as(NoteValue::Quarter),
        ]
    );
}

#[test]
fn digit_on_a_rest_makes_it_shorter() {
    let score = rested(quarter_rest());
    let held = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font_or_skip!());
    let change = session.revaluing(&[held], NoteValue::Eighth);
    rewrite(&mut session, change);
    assert_eq!(
        first_bar(&session),
        [
            written_as(NoteValue::Quarter),
            silent_for(NoteValue::Eighth),
            written_as(NoteValue::Quarter),
            silent_for(NoteValue::Eighth),
            silent_for(NoteValue::Quarter),
        ]
    );
}

#[test]
fn digit_on_a_rest_without_room_is_refused() {
    let score = rested(quarter_rest());
    let held = event_id(&score, 0, 0, 1);
    let session = opened(score, font_or_skip!());
    assert_eq!(
        session.revaluing(&[held], NoteValue::Whole),
        Err(RhythmRefusal::NoRoom)
    );
    // A selected rest gives the other no room.
    let other = event_id(session.score(), 0, 0, 3);
    assert_eq!(
        session.revaluing(&[held, other], NoteValue::Half),
        Err(RhythmRefusal::NoRoom)
    );
}

#[test]
fn digit_on_a_rest_of_a_tuplet_stays_inside() {
    let score = tuplet_bar(
        flagged(vec![
            member(Some(Step::C), NoteValue::Eighth),
            member(None, NoteValue::Eighth),
            member(Some(Step::E), NoteValue::Eighth),
        ]),
        vec![quarter_at(Step::F), rest_of(NoteValue::Half)],
    );
    let held = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font_or_skip!());
    let change = session.revaluing(&[held], NoteValue::Sixteenth);
    rewrite(&mut session, change);
    assert_eq!(
        rhythm(&session)[..4],
        [
            (false, in_triplet(NoteValue::Eighth, 0)),
            (true, in_triplet(NoteValue::Sixteenth, 0)),
            (false, in_triplet(NoteValue::Eighth, 0)),
            (true, in_triplet(NoteValue::Sixteenth, 0)),
        ]
    );
}

#[test]
fn digit_on_a_rest_beside_a_chord_leaves_the_rest() {
    let score = rested(quarter_rest());
    let chord = event_id(&score, 0, 0, 2);
    let held = event_id(&score, 0, 0, 1);
    let mut session = opened(score, font_or_skip!());
    let change = session.revaluing(&[held, chord], NoteValue::Eighth);
    rewrite(&mut session, change);
    assert_eq!(
        first_bar(&session)[..3],
        [
            written_as(NoteValue::Quarter),
            silent_for(NoteValue::Quarter),
            written_as(NoteValue::Eighth),
        ]
    );
}

#[test]
fn digit_on_a_rest_of_a_whole_bar_does_nothing() {
    let mut score = rested(quarter_rest());
    score.parts[0].staves[0].measures[0].voices[0].events =
        vec![Event::Rest(Rest::new(Duration::Measure))];
    score.assign_ids();
    let held = event_id(&score, 0, 0, 0);
    let session = opened(score, font_or_skip!());
    assert_eq!(
        session.revaluing(&[held], NoteValue::Quarter),
        Ok(Vec::new())
    );
}

/// A new score of the instruments, opened as the front ends open it: from the
/// text of its file, which is checked on the way.
fn new_session(settings: &NewDocument, font: SmuflFont) -> Session {
    let written = settings.document().to_json();
    let read = Document::from_json(&written).expect("a new document is a readable one");
    Session::open(read, font, Box::new(NominalText))
}

fn part_names(score: &Score) -> Vec<&str> {
    score
        .parts
        .iter()
        .map(|part| part.name.as_deref().unwrap_or("?"))
        .collect()
}

#[test]
fn new_ensembles_open_and_draw() {
    let mut font = font_or_skip!();
    assert_eq!(Ensemble::all().len(), 13);
    assert_eq!(Ensemble::all()[0].instruments, [Instrument::Piano]);
    for ensemble in Ensemble::all() {
        for names in NameLanguage::ALL {
            let settings = NewDocument {
                instruments: ensemble.instruments.to_vec(),
                names,
                fifths: -3,
                ..NewDocument::default()
            };
            let session = new_session(&settings, font);
            let what = format!("{} {names:?}", ensemble.names[0]);
            assert!(session.page_count() >= 1, "{what}");
            let parts = &session.score().parts;
            assert_eq!(parts.len(), ensemble.instruments.len(), "{what}");
            for (at, (part, &instrument)) in parts.iter().zip(ensemble.instruments).enumerate() {
                assert_eq!(part.instrument, Some(instrument), "{what}");
                assert_eq!(part.source_id, format!("P{}", at + 1), "{what}");
                let row = instrument.row();
                assert_eq!(part.transpose, row.transpose, "{what}");
                let players: Vec<usize> = (0..parts.len())
                    .filter(|&other| ensemble.instruments[other] == instrument)
                    .collect();
                let number = players.iter().position(|&other| other == at).unwrap() + 1;
                let named = |text: &str| match players.len() {
                    1 => text.to_owned(),
                    _ => instrument.numbered(text, number),
                };
                assert_eq!(part.name, Some(named(row.name(names))), "{what}");
                assert_eq!(
                    part.abbreviation,
                    Some(named(row.short_name(names))),
                    "{what}"
                );
            }
            font = session.into_font();
        }
    }

    // A drum first, a transposing part first and no list at all: every part
    // reads the key as its own.
    use Instrument::*;
    for instruments in [
        vec![DrumSet, ClarinetBFlat, AltoSax, Piano],
        vec![TrumpetBFlat, Horn, Tuba],
        vec![TrebleStaff, BassStaff, Horn],
        Vec::new(),
    ] {
        let settings = NewDocument {
            instruments: instruments.clone(),
            fifths: -3,
            ..NewDocument::default()
        };
        let session = new_session(&settings, font);
        let parts = &session.score().parts;
        assert_eq!(parts.len(), instruments.len().max(1));
        for part in parts {
            let written = part.staves[0].measures[0].attributes.key.clone();
            let concert = written.map(|key| {
                part.transpose
                    .map_or_else(|| key.clone(), |by| by.concert_key(&key))
            });
            let drum = part.instrument == Some(DrumSet);
            let expected = (!drum).then_some(Key::Fifths(-3));
            assert_eq!(concert, expected, "{instruments:?} {:?}", part.instrument);
        }
        font = session.into_font();
    }
}

#[test]
fn new_ensembles_have_the_rules_brackets() {
    for ensemble in Ensemble::all() {
        let settings = NewDocument {
            instruments: ensemble.instruments.to_vec(),
            ..NewDocument::default()
        };
        let score = settings.document().score;
        let shape = |groups: &[PartGroup]| -> Vec<(usize, usize, bool)> {
            groups
                .iter()
                .map(|group| (group.first, group.end, group.barline))
                .collect()
        };
        assert_eq!(
            shape(&score.groups),
            shape(&rules::brackets(&score)),
            "{}",
            ensemble.names[0]
        );
        let expected: Option<&[(usize, usize, bool)]> = match ensemble.names[0] {
            "Piano" | "Voice and Piano" | "Flute and Piano" | "Pop Band" => Some(&[]),
            "String Quartet" => Some(&[(0, 4, true), (0, 2, true)]),
            "Choir and Piano" => Some(&[(0, 4, false)]),
            _ => None,
        };
        if let Some(expected) = expected {
            assert_eq!(shape(&score.groups), expected, "{}", ensemble.names[0]);
        }
    }
}

#[test]
fn new_orchestra_fits_its_page() {
    let orchestra = Ensemble::all()
        .iter()
        .find(|ensemble| ensemble.names[0] == "Orchestra")
        .expect("there is one");
    let settings = NewDocument {
        instruments: orchestra.instruments.to_vec(),
        ..NewDocument::default()
    };
    let session = new_session(&settings, font_or_skip!());
    let page = &session.layout().pages[0];
    let height = page.size.height_mm / page.staff_space_mm;
    // All the staves of a system, on one page of those that hold the bars.
    let staves: usize = orchestra
        .instruments
        .iter()
        .map(|instrument| instrument.row().clefs.len())
        .sum();
    for system in &page.systems {
        assert_eq!(system.staves.len(), staves);
        for staff in &system.staves {
            assert!(staff.top > 0.0 && staff.top + 4.0 < height, "{}", staff.top);
        }
    }
    assert_eq!(session.page_count(), 1);
}

#[test]
fn new_default_draws_as_a_nameless_piano() {
    let settings = NewDocument::default();
    let made = settings.document();
    assert_eq!(part_names(&made.score), ["Piano"]);
    let nameless = Document::new(
        Score::blank(&Blank::of(Instrument::Piano)),
        made.options.clone(),
    );
    let mut font = font_or_skip!();
    let mut drawn = Vec::new();
    for document in [made, nameless] {
        let session = Session::open(document, font, Box::new(NominalText));
        // What is painted, without the ids it is drawn from.
        let pages: Vec<_> = session
            .drawing()
            .pages
            .iter()
            .map(|page| {
                let painted: Vec<_> = page.items.iter().map(|item| item.draw.clone()).collect();
                (page.size, page.staff_space_mm, painted)
            })
            .collect();
        drawn.push(pages);
        font = session.into_font();
    }
    assert_eq!(drawn[0], drawn[1]);
}

#[test]
fn new_names_come_in_the_language_asked() {
    for (names, expected) in [
        (NameLanguage::English, ["Violin I", "Violin II", "Cello"]),
        (
            NameLanguage::Japanese,
            ["ヴァイオリン I", "ヴァイオリン II", "チェロ"],
        ),
        (
            NameLanguage::Italian,
            ["Violino I", "Violino II", "Violoncello"],
        ),
    ] {
        let settings = NewDocument {
            instruments: vec![Instrument::Violin, Instrument::Violin, Instrument::Cello],
            names,
            ..NewDocument::default()
        };
        assert_eq!(part_names(&settings.document().score), expected);
    }
}

#[test]
fn a_switchs_short_name_is_retyped_alone() {
    let font = font_or_skip!();
    let mut score = two_parts();
    score.parts[0].abbreviation = Some("Cl.".to_owned());
    score.parts[1].abbreviation = Some("Vc.".to_owned());
    // Three bars, a system to each, and a second staff for the first part.
    let resting = |number: u32| {
        let mut measure = Measure::new(number);
        measure.system_break = (number > 1).then_some(Break::System);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
        measure.voices.push(voice);
        measure
    };
    for staff in score.parts.iter_mut().flat_map(|part| &mut part.staves) {
        staff.measures.extend((2..=3).map(resting));
    }
    score.parts[0]
        .staves
        .push(Staff::new((1..=3).map(resting).collect()));
    // Another instrument from the second bar, and one without a short name of
    // its own from the third.
    for staff in &mut score.parts[0].staves {
        for (bar, short) in [(1, Some("A Cl.")), (2, None)] {
            staff.measures[bar].attributes.switch = Some(InstrumentSwitch {
                short: short.map(str::to_owned),
                ..InstrumentSwitch::default()
            });
        }
    }
    score.parts[0].staves[1].measures[1].attributes.clef = Some(Clef::BASS);
    score.assign_ids();
    let clarinet = score.parts[0].id;
    let stated = score.parts[0].staves[0].measures[1].id;
    let unnamed = score.parts[0].staves[0].measures[2].id;
    let mut session = opened(score, font);
    let before = serde_json::to_string(session.score()).unwrap();

    // The names beside each system.
    let names = |session: &Session| -> Vec<Vec<String>> {
        session
            .layout()
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .map(|system| {
                system
                    .marks
                    .iter()
                    .filter_map(|mark| match &mark.kind {
                        MarkKind::Text(text) if text.role == MarkRole::PartName => {
                            Some(text.content.clone())
                        }
                        _ => None,
                    })
                    .collect()
            })
            .collect()
    };
    let later = |session: &Session| names(session)[1..].concat();
    assert_eq!(later(&session), ["A Cl.", "Vc.", "Cl.", "Vc."]);

    // A click on the name answers for the measure that states the change.
    let (mark, text) = session.layout().pages[0].systems[1]
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content == "A Cl." => Some((mark, text)),
            _ => None,
        })
        .expect("the name is drawn");
    let source = Source::nth(stated, Part::ABBREVIATION);
    assert_eq!(mark.source, Some(source));
    let inside = Point::new(text.position.x - 0.5, text.position.y - 0.5);
    let target = session.hit(0, inside, 1.0).expect("the name is clickable");
    assert_eq!((target.source, target.role), (source, MarkRole::PartName));
    // It is a name, not the bar it belongs to.
    assert_eq!(session.type_at(source, MarkRole::PartName), None);
    assert_eq!(session.held(&[stated]), Default::default());
    assert!(
        session
            .erasure(&[(source, MarkRole::PartName)])
            .is_none_or(|erasure| erasure.commands.is_empty())
    );

    let wording = |session: &Session, id| {
        let held = session.wording(id, Part::ABBREVIATION, MarkRole::PartName);
        held.map(str::to_owned)
    };
    let retype = |session: &Session, id, text| {
        session
            .rewording(id, Part::ABBREVIATION, MarkRole::PartName, text)
            .expect("a name is text")
    };
    assert_eq!(wording(&session, stated).as_deref(), Some("A Cl."));
    assert_eq!(retype(&session, stated, "A Cl."), Vec::new());
    // Without a name of its own, the part's is what stands there.
    let third = session.layout().pages[0].systems[2]
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content == "Cl." => mark.source,
            _ => None,
        });
    assert_eq!(third, Some(Source::nth(unnamed, Part::ABBREVIATION)));
    assert_eq!(wording(&session, unnamed).as_deref(), Some("Cl."));
    assert_eq!(retype(&session, unnamed, "Cl."), Vec::new());
    let commands = retype(&session, unnamed, "C.");
    session.apply(commands).expect("accepted");
    assert_eq!(later(&session), ["A Cl.", "Vc.", "C.", "Vc."]);
    assert_eq!(
        session.score().parts[0].abbreviation.as_deref(),
        Some("Cl.")
    );
    session.undo().expect("one step");
    assert_eq!(serde_json::to_string(session.score()).unwrap(), before);

    let commands = retype(&session, stated, "Basset");
    session.apply(commands).expect("accepted");
    assert_eq!(later(&session), ["Basset", "Vc.", "Cl.", "Vc."]);
    let part = &session.score().parts[0];
    assert_eq!(part.abbreviation.as_deref(), Some("Cl."));
    for staff in &part.staves {
        let shorts: Vec<_> = staff.measures[1..]
            .iter()
            .map(|measure| measure.attributes.switch.as_ref().unwrap().short.as_deref())
            .collect();
        assert_eq!(shorts, [Some("Basset"), None]);
    }
    assert_eq!(part.staves[1].measures[1].attributes.clef, Some(Clef::BASS));
    assert_eq!(part.staves[0].measures[1].attributes.clef, None);
    assert_eq!(part.id, clarinet);
    session.undo().expect("one step");
    assert_eq!(serde_json::to_string(session.score()).unwrap(), before);

    // Emptied, it is no longer drawn, as with the part's own.
    let commands = retype(&session, stated, "");
    session.apply(commands).expect("accepted");
    assert_eq!(later(&session), ["Vc.", "Cl.", "Vc."]);
    session.undo().expect("one step");
    assert_eq!(serde_json::to_string(session.score()).unwrap(), before);
}

/// What a slide test cuts: a note with a mark of each end, and one that stays
/// with the attack.
const SLID: [Articulation; 4] = [
    Articulation::Accent,
    Articulation::Scoop,
    Articulation::Falloff(SlideLength::Long),
    Articulation::BreathMark(BreathShape::Comma),
];

/// Each way the program cuts a note at a barline, done to a note carrying
/// [`SLID`]: the marks of the first and of the last piece, after one Undo has
/// given the score back.
fn slid_and_cut() -> Vec<(&'static str, Vec<Articulation>, Vec<Articulation>)> {
    type Cut = fn(&mut Session, Id);
    // The marked note ends the bar, except where a change of metre is to cut
    // it in two.
    let last = |marked| {
        let score = scored(vec![
            vec![
                quarter_at(Step::C),
                quarter_at(Step::D),
                quarter_at(Step::E),
                articulated(Step::F, marked),
            ],
            vec![rest_of(NoteValue::Whole)],
        ]);
        let note = event_id(&score, 0, 0, 3);
        (score, note)
    };
    let across = |marked| {
        let mut half = articulated(Step::F, marked);
        let Event::Chord(chord) = &mut half else {
            panic!("a chord")
        };
        chord.duration = Duration::new(NoteValue::Half);
        let score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D), half]]);
        let note = event_id(&score, 0, 0, 2);
        (score, note)
    };
    let insert: Cut = |session, _| {
        let caret = Caret {
            part: 0,
            staff: 0,
            measure: 0,
            onset: beats(0, 1),
        };
        let eighth = Event::Chord(Chord::single(
            Pitch::new(Step::B, 0, 4),
            Duration::new(NoteValue::Eighth),
        ));
        let entry = session
            .entry_at(caret, None, eighth, EntryMode::Insert)
            .expect("enters");
        session.apply(entry.commands).expect("the edit applies");
    };
    let length: Cut = |session, note| {
        let moved = session
            .relength(&[note], Duration::new(NoteValue::Half), None)
            .expect("there is room");
        session.apply(moved.commands).expect("the edit applies");
    };
    let dot: Cut = |session, note| {
        let moved = session
            .relength(&[note], Duration::dotted(NoteValue::Quarter, 1), None)
            .expect("there is room");
        session.apply(moved.commands).expect("the edit applies");
    };
    let metre: Cut = |session, _| {
        let edit = session
            .change_metre(&BarRange::one(bar_at(0, 0)), &TimeSignature::new(3, 4))
            .expect("the bar can be divided");
        session.apply(edit.commands).expect("the edit applies");
    };

    [
        ("insert", last(&SLID), insert),
        ("length", last(&SLID), length),
        ("dot", last(&SLID), dot),
        ("metre", across(&SLID), metre),
    ]
    .into_iter()
    .map(|(name, (score, note), cut)| {
        let mut session = opened(score, font().expect("the caller found it"));
        let before = serde_json::to_string(session.score()).expect("a score");
        cut(&mut session, note);
        let pieces: Vec<Chord> = (0..2)
            .flat_map(|measure| voice_events(&session, measure, 0))
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord.clone()),
                Event::Rest(_) => None,
            })
            .filter(|chord| chord.notes[0].pitch().is_some_and(|p| p.step == Step::F))
            .collect();
        assert_eq!(pieces.len(), 2, "{name} cuts the note");
        assert_eq!(pieces[0].id, note, "{name}");
        session.undo().expect("one step");
        assert_eq!(
            serde_json::to_string(session.score()).expect("a score"),
            before,
            "{name}"
        );
        (
            name,
            pieces[0].articulations.clone(),
            pieces[1].articulations.clone(),
        )
    })
    .collect()
}

#[test]
fn slide_out_goes_to_the_last_piece_of_a_cut_note() {
    let _ = font_or_skip!();
    for (name, _, tail) in slid_and_cut() {
        assert_eq!(tail, [SLID[2], SLID[3]], "{name}");
    }
}

#[test]
fn slide_in_stays_on_the_first() {
    let _ = font_or_skip!();
    for (name, head, _) in slid_and_cut() {
        assert_eq!(head, [SLID[0], SLID[1]], "{name}");
    }
}

#[test]
fn slide_out_comes_back_when_the_pieces_are_joined() {
    let metre = |session: &mut Session, beats| {
        let edit = session
            .change_metre(&BarRange::one(bar_at(0, 0)), &TimeSignature::new(beats, 4))
            .expect("the bar can be divided");
        session.apply(edit.commands).expect("the edit applies");
    };

    // Cut by a barline that a second change of metre takes away again.
    let mut half = articulated(Step::F, &SLID);
    let Event::Chord(chord) = &mut half else {
        panic!("a chord")
    };
    chord.duration = Duration::new(NoteValue::Half);
    let score = scored(vec![vec![quarter_at(Step::C), quarter_at(Step::D), half]]);
    let note = event_id(&score, 0, 0, 2);
    let mut session = opened(score, font_or_skip!());
    metre(&mut session, 3);
    metre(&mut session, 4);
    let joined = chord_at(&session, 2);
    assert_eq!(joined.id, note);
    assert_eq!(joined.duration, Duration::new(NoteValue::Half));
    assert_eq!(joined.articulations, SLID);

    // A note tied over a barline, given a length that fits in one bar.
    let tied = |first: &[Articulation], second: &[Articulation]| {
        let mut score = scored(vec![
            vec![
                quarter_at(Step::C),
                quarter_at(Step::D),
                quarter_at(Step::E),
                articulated(Step::F, first),
            ],
            vec![articulated(Step::F, second), rest_of(NoteValue::Half)],
        ]);
        let ids = [
            note_id_at(&score, 0, 0, 3, 0),
            note_id_at(&score, 1, 0, 0, 0),
        ];
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, ids[0], ids[1]));
        score.assign_ids();
        score
    };
    let score = tied(&SLID[..2], &SLID[2..]);
    let first = event_id(&score, 0, 0, 3);
    let mut session = opened(score, font_or_skip!());
    let moved = session
        .relength(&[first], Duration::new(NoteValue::Quarter), None)
        .expect("there is room");
    session.apply(moved.commands).expect("the edit applies");
    let joined = chord_at(&session, 3);
    assert_eq!(joined.duration, Duration::new(NoteValue::Quarter));
    assert_eq!(joined.articulations, SLID);

    // A fall a file put on the first of a tied chain is left there, and the
    // chain is not made one note, which would move it to the end.
    let fall = [Articulation::Falloff(SlideLength::Short)];
    let mut session = opened(tied(&fall, &[]), font_or_skip!());
    metre(&mut session, 5);
    let held: Vec<&Chord> = voice_events(&session, 0, 0)
        .iter()
        .filter_map(chord_of_note)
        .filter(|chord| chord.notes[0].pitch().is_some_and(|p| p.step == Step::F))
        .collect();
    assert_eq!(held.len(), 2, "not joined");
    assert_eq!(held[0].articulations, fall);
    assert_eq!(held[1].articulations, []);
}

#[test]
fn slide_replaces_the_other_of_its_side_in_any_length() {
    use Articulation as A;
    use SlideLength::{Long, Medium, Short};
    let font = font_or_skip!();
    let score = scored(vec![vec![
        articulated(Step::C, &[A::Accent]),
        rest_of(NoteValue::Quarter),
        quarter_at(Step::D),
    ]]);
    let ids = bar_ids(&score, 3);
    let mut session = opened(score, font);
    let before = serde_json::to_string(session.score()).expect("a score");
    let breath = A::BreathMark(BreathShape::Comma);
    let commands = session.breath_toggle(&ids).expect("something changes");
    session.apply(commands).expect("the edit applies");

    // The way out, pressed first, is stored after the way in all the same.
    let mut edits = 1;
    for (mark, held) in [
        (A::Doit(Short), vec![A::Doit(Short)]),
        (A::Scoop, vec![A::Scoop, A::Doit(Short)]),
        (A::Falloff(Long), vec![A::Scoop, A::Falloff(Long)]),
        (A::Falloff(Short), vec![A::Scoop, A::Falloff(Short)]),
        (A::Doit(Medium), vec![A::Scoop, A::Doit(Medium)]),
        (A::Plop, vec![A::Plop, A::Doit(Medium)]),
        (A::Doit(Long), vec![A::Plop, A::Doit(Long)]),
        (A::Falloff(Medium), vec![A::Plop, A::Falloff(Medium)]),
    ] {
        press_articulation(&mut session, &ids, mark);
        edits += 1;
        for (at, accent) in [(0, Some(A::Accent)), (2, None)] {
            let expected: Vec<A> = accent
                .into_iter()
                .chain(held.iter().copied())
                .chain([breath])
                .collect();
            assert_eq!(articulations_at(&session, at), expected, "after {mark:?}");
        }
    }

    // A breath mark or caesura put on leaves the curves, and the other way
    // round.
    let commands = session.breath_toggle(&ids).expect("something changes");
    session.apply(commands).expect("the edit applies");
    let commands = session
        .chord_mark_toggle(&ids, ChordMark::Caesura)
        .expect("something changes");
    session.apply(commands).expect("the edit applies");
    edits += 2;
    assert_eq!(
        articulations_at(&session, 2),
        [
            A::Plop,
            A::Falloff(Medium),
            A::Caesura(CaesuraShape::Normal)
        ]
    );

    for _ in 0..edits {
        session.undo().expect("one step");
    }
    assert_eq!(
        serde_json::to_string(session.score()).expect("a score"),
        before
    );
}

fn chord_of_note(event: &Event) -> Option<&Chord> {
    match event {
        Event::Chord(chord) => Some(chord),
        Event::Rest(_) => None,
    }
}

/// The first bar of the top staff put in slashes, as the page menu does it.
fn slashed(score: Score, font: SmuflFont) -> Session {
    let mut session = opened(score, font);
    let bar = BarAt {
        part: 0,
        staff: 0,
        measure: 0,
    };
    let range = BarRange {
        from: bar,
        to: bar,
        stack: false,
    };
    let edit = session
        .change_bars(&range, BarChange::Slashes(BarStyle::Slashes))
        .expect("the bar is drawn");
    session.apply(edit.commands).expect("the batch applies");
    session
}

/// Where the first notehead drawn under `id` starts, on its middle.
fn first_head(session: &Session, id: Id) -> Point {
    Layout::page_marks(&session.layout().pages[0])
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(head) if head.role == MarkRole::Notehead => mark
                .source
                .is_some_and(|source| source.id == id)
                .then_some(head.position),
            _ => None,
        })
        .expect("the head is drawn")
}

#[test]
fn a_click_on_a_slash_picks_the_staff_under_it() {
    let font = font_or_skip!();
    let score = scored(vec![vec![quarter_at(Step::C); 4]]);
    let staff = score.parts[0].staves[0].id;
    let bar = score.parts[0].staves[0].measures[0].id;
    let session = slashed(score, font);

    let slash = first_head(&session, bar);
    let hit = session
        .hit(0, Point::new(slash.x + 0.3, slash.y), 0.0)
        .expect("the click is on a slash");
    assert_eq!(
        (hit.role, hit.source),
        (MarkRole::StaffLine, Source::new(staff))
    );
    let everything = Rect::new(-1e4, -1e4, 1e4, 1e4);
    let gathered = session.within(0, everything);
    assert!(
        gathered
            .iter()
            .all(|target| target.role != MarkRole::Notehead)
    );
}

#[test]
fn a_note_beside_a_slash_is_picked_rather_than_its_bar() {
    let font = font_or_skip!();
    let mut score = scored(vec![vec![quarter_at(Step::C); 4]]);
    // A second voice just under the slashes, as the kick of a drum chart is.
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: vec![quarter_at(Step::F); 4],
    });
    score.assign_ids();
    let measure = &score.parts[0].staves[0].measures[0];
    let bar = measure.id;
    let Event::Chord(kick) = &measure.voices[1].events[0] else {
        panic!("a chord");
    };
    let note = kick.notes[0].id;
    let session = slashed(score, font);

    // The upper part of its head, which the slack gives to the slash too.
    let head = first_head(&session, note);
    let on = Point::new(head.x + 0.5, head.y - 0.4);
    let slash = first_head(&session, bar);
    assert!((slash.x - head.x).abs() < 0.5 && on.y - slash.y < 1.5);
    let hit = session.hit(0, on, 0.5).expect("the click is on the note");
    assert_eq!((hit.role, hit.source.id), (MarkRole::Notehead, note));
}

/// One 4/4 bar of the voices given, on a staff in `clef`.
fn voiced_bar(clef: Clef, voices: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![clef],
        measures: 1,
        ..Blank::default()
    });
    score.parts[0].staves[0].measures[0].voices = (1..)
        .zip(voices)
        .map(|(number, events)| Voice { number, events })
        .collect();
    score.assign_ids();
    score
}

/// A voice that opens on a quarter rest.
fn resting_voice() -> Vec<Event> {
    vec![
        Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))),
        quarter_at(Step::C),
    ]
}

fn first_rest(session: &Session, voice: usize) -> &Rest {
    let Event::Rest(rest) = &session.score().parts[0].staves[0].measures[0].voices[voice].events[0]
    else {
        panic!("a rest")
    };
    rest
}

fn drawn_top(session: &Session, id: Id) -> f32 {
    session.drawn_at(id).expect("drawn").1.top
}

fn move_rest(session: &mut Session, rest: Id, steps: i32) {
    let commands = session.rest_moving(&[rest], steps).expect("it moves");
    session.apply(commands).expect("applies");
}

#[test]
fn a_step_moves_a_rest_half_a_space_from_where_it_is_drawn() {
    let upper = || vec![quarter_at(Step::G), quarter_at(Step::G)];
    let whole = vec![Event::Rest(Rest::new(Duration::Measure))];
    // The staff, its voices, which of them rests, and what the rest then states.
    let cases = [
        (
            Clef::TREBLE,
            vec![upper(), resting_voice()],
            1,
            (Step::A, 4),
        ),
        (Clef::BASS, vec![upper(), resting_voice()], 1, (Step::C, 3)),
        (
            Clef::PERCUSSION,
            vec![upper(), resting_voice()],
            1,
            (Step::A, 4),
        ),
        (Clef::TREBLE, vec![whole], 0, (Step::E, 5)),
    ];
    for (clef, voices, voice, stated) in cases {
        let font = font_or_skip!();
        let mut session = opened(voiced_bar(clef, voices), font);
        let id = first_rest(&session, voice).id;
        let before = drawn_top(&session, id);

        move_rest(&mut session, id, 1);

        assert_eq!(
            first_rest(&session, voice).position,
            Some(stated),
            "{clef:?}"
        );
        let rise = before - drawn_top(&session, id);
        assert!((rise - 0.5).abs() < 1e-3, "{clef:?}: rose {rise}");
    }
}

#[test]
fn a_moved_rest_goes_back_to_the_place_of_its_voice() {
    let font = font_or_skip!();
    let voices = vec![vec![quarter_at(Step::G)], resting_voice()];
    let mut session = opened(voiced_bar(Clef::TREBLE, voices), font);
    let id = first_rest(&session, 1).id;
    let before = drawn_top(&session, id);
    move_rest(&mut session, id, 7);

    let back = session.rest_auto(&[id]).expect("a place to clear");
    session.apply(back).expect("applies");

    assert_eq!(drawn_top(&session, id), before);
    assert_eq!(session.rest_auto(&[id]), None);
}

#[test]
fn rests_drawn_as_one_move_as_one() {
    let font = font_or_skip!();
    let voices = vec![resting_voice(), resting_voice()];
    let mut session = opened(voiced_bar(Clef::TREBLE, voices), font);
    let (first, second) = (first_rest(&session, 0).id, first_rest(&session, 1).id);
    let before = drawn_top(&session, first);

    // The second voice's rest, which has no mark of its own.
    move_rest(&mut session, second, 1);

    assert!((before - drawn_top(&session, first) - 0.5).abs() < 1e-3);
}

#[test]
fn putting_back_rests_drawn_as_one_clears_the_place_of_each() {
    let font = font_or_skip!();
    let voices = vec![resting_voice(), resting_voice()];
    let mut session = opened(voiced_bar(Clef::TREBLE, voices), font);
    let (first, second) = (first_rest(&session, 0).id, first_rest(&session, 1).id);
    // Only the other voice states a place, as a file may, and the mark follows.
    session
        .apply(vec![Command::SetRestPosition {
            rest: second,
            position: Some((Step::D, 5)),
        }])
        .expect("applies");

    let back = session.rest_auto(&[first]).expect("a place to clear");
    session.apply(back).expect("applies");

    assert_eq!(first_rest(&session, 1).position, None);
}

#[test]
fn a_rest_stops_fourteen_steps_from_the_middle_line() {
    let font = font_or_skip!();
    let mut session = opened(voiced_bar(Clef::TREBLE, vec![resting_voice()]), font);
    let id = first_rest(&session, 0).id;
    move_rest(&mut session, id, 14);

    assert_eq!(session.rest_moving(&[id], 1), None);
    assert!(session.rest_moving(&[id], -1).is_some());
}

#[test]
fn a_gathered_rest_does_not_move() {
    let font = font_or_skip!();
    let silent = || vec![Event::Rest(Rest::new(Duration::Measure))];
    let session = opened(scored(vec![silent(), silent(), silent()]), font);
    let id = first_rest(&session, 0).id;
    let staff = &session.layout().pages[0].systems[0].staves[0];
    assert_eq!(staff.measures.len(), 1, "the bars are gathered");

    assert_eq!(session.rest_moving(&[id], 1), None);
}

#[test]
fn a_hidden_rest_moves_from_its_grey_mark() {
    let font = font_or_skip!();
    let hidden = Event::Rest(Rest {
        spaced_when_hidden: true,
        ..Rest::spacer(Duration::new(NoteValue::Quarter))
    });
    let voices = vec![vec![quarter_at(Step::G)], vec![hidden, quarter_at(Step::C)]];
    let mut session = opened(voiced_bar(Clef::TREBLE, voices), font);
    let id = first_rest(&session, 1).id;
    let before = drawn_top(&session, id);

    move_rest(&mut session, id, 1);

    assert!((before - drawn_top(&session, id) - 0.5).abs() < 1e-3);
}

#[test]
fn a_rest_under_slashes_moves_from_there() {
    let font = font_or_skip!();
    // The first voice's equal rest is not printed in such a bar, so the second
    // voice's carries the mark.
    let mut score = voiced_bar(Clef::TREBLE, vec![resting_voice(), resting_voice()]);
    score.parts[0].staves[0].measures[0].style = Some(BarStyle::Slashes);
    let mut session = opened(score, font);
    let id = first_rest(&session, 1).id;
    let before = drawn_top(&session, id);

    move_rest(&mut session, id, 1);

    assert!((before - drawn_top(&session, id) - 0.5).abs() < 1e-3);
}
