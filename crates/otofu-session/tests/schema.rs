//! What the boundary carries, written out and read back.
//!
//! The wasm layer is a shell: JSON in, a session call, JSON out. So the shape
//! of that JSON is the contract with whatever draws the pages, and it can be
//! pinned here rather than in a browser.

use otofu_document::Document;
use otofu_drawlist::{DrawItem, Page, Point};
use otofu_engrave::hit::Target;
use otofu_engrave::layout::Source;
use otofu_engrave::{EngraveOptions, Layout};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Arpeggio, Articulation, BarStyle, Barline, Beats, Chord, Clef, Command, Duration,
    Event, GroupSymbol, Id, Instrument, Key, Measure, NotePlacement, NoteValue, OrnamentKind, Part,
    Pitch, RollDirection, Score, Staff, Step, TimeSignature, TimeSymbol, Voice,
};
use otofu_session::{
    BarAt, BarChange, BarEdit, BarMarks, BarRange, BarRefusal, BreakKind, BreakSign, CaretLine,
    Changed, ChordMark, Entry, GraceRefusal, Graced, GripEnd, Held, HeldBars, KeyedEntry, Leave,
    LengthKey, LengthRefusal, LengthStep, LineGrip, LineKind, LineMove, LineStop, MarkChange,
    Marked, NewDocument, PartEdit, PartRefusal, PartRow, PartView, PartsDone, PlaceMarks, Pressed,
    Reading, RehearsalStyle, RepeatSign, RhythmRefusal, Session, StaffBracket, StaffText,
    SwitchRow, TempoText, TextKind, TypeLine, TypePlace, TypeRefusal, Typed, View,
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

#[test]
fn a_command_crosses_as_the_model_names_it() {
    // Externally tagged, which is what serde does when nothing says otherwise
    // and therefore what the front end has to send. Written down here because
    // it is a contract now, not an implementation detail.
    let command = Command::SetAccidental {
        note: Id::UNASSIGNED,
        accidental: Some(Accidental::Flat),
    };
    let json = serde_json::to_string(&command).expect("a command is writable");
    assert_eq!(json, r#"{"SetAccidental":{"note":0,"accidental":"Flat"}}"#);
    assert_eq!(
        serde_json::from_str::<Command>(&json).expect("and readable"),
        command
    );
}

#[test]
fn what_a_group_of_graces_is_crosses_as_the_model_names_it() {
    let reading = Reading::Grace {
        value: NoteValue::Eighth,
        slash: true,
    };
    let json = serde_json::to_string(&reading).expect("a reading is writable");
    assert_eq!(json, r#"{"Grace":{"value":"Eighth","slash":true}}"#);
    assert_eq!(
        serde_json::from_str::<Reading>(&json).expect("and readable"),
        reading
    );

    // A grace takes no dots and joins no tuplet, so its own command carries a
    // value and not a duration.
    let command = Command::SetGraceValue {
        grace: Id::UNASSIGNED,
        value: NoteValue::Sixteenth,
    };
    let json = serde_json::to_string(&command).expect("a command is writable");
    assert_eq!(json, r#"{"SetGraceValue":{"grace":0,"value":"Sixteenth"}}"#);
    assert_eq!(
        serde_json::from_str::<Command>(&json).expect("and readable"),
        command
    );
}

#[test]
fn what_a_selection_holds_crosses_whole() {
    let held = Held {
        notes: vec![Id::UNASSIGNED],
        chords: vec![Id::UNASSIGNED],
        graces: Vec::new(),
        rests: Vec::new(),
        curves: vec![Id::UNASSIGNED],
        lines: vec![Id::UNASSIGNED],
    };
    let json = serde_json::to_string(&held).expect("a selection is writable");
    assert_eq!(
        json,
        r#"{"notes":[0],"chords":[0],"graces":[],"rests":[],"curves":[0],"lines":[0]}"#
    );
    assert_eq!(
        serde_json::from_str::<Held>(&json).expect("and readable"),
        held
    );
}

#[test]
fn a_line_kind_crosses_by_name() {
    let kinds = [
        LineKind::OctaveUp,
        LineKind::PedalLine,
        LineKind::DashedSlur,
        LineKind::Line,
        LineKind::DashedLine,
        LineKind::Bracket,
        LineKind::DashedBracket,
    ];
    let json = serde_json::to_string(&kinds).expect("writable");
    assert_eq!(
        json,
        r#"["OctaveUp","PedalLine","DashedSlur","Line","DashedLine","Bracket","DashedBracket"]"#
    );
    assert_eq!(
        serde_json::from_str::<[LineKind; 7]>(&json).expect("and readable"),
        kinds
    );
}

#[test]
fn a_dragged_end_crosses_whole() {
    let line = Source::nth(Id::UNASSIGNED, 8192);
    let grip = LineGrip {
        line,
        end: GripEnd::To,
        at: Point::new(1.5, 2.0),
    };
    let json = serde_json::to_string(&grip).expect("writable");
    assert_eq!(
        json,
        r#"{"line":{"id":0,"nth":8192},"end":"To","at":{"x":1.5,"y":2.0}}"#
    );
    assert_eq!(
        serde_json::from_str::<LineGrip>(&json).expect("and readable"),
        grip
    );

    let stop = LineStop {
        measure: Id::UNASSIGNED,
        onset: Beats::new(3, 4),
        drawn: CaretLine {
            page: 1,
            x: 12.5,
            top: 8.0,
            bottom: 12.0,
        },
    };
    let json = serde_json::to_string(&stop).expect("writable");
    assert_eq!(
        json,
        concat!(
            r#"{"measure":0,"onset":[3,4],"#,
            r#""drawn":{"page":1,"x":12.5,"top":8.0,"bottom":12.0}}"#
        )
    );
    assert_eq!(
        serde_json::from_str::<LineStop>(&json).expect("and readable"),
        stop
    );

    let moved = LineMove {
        commands: vec![Command::RemoveSpanner { id: Id::UNASSIGNED }],
        line,
    };
    let json = serde_json::to_string(&moved).expect("writable");
    assert_eq!(
        json,
        r#"{"commands":[{"RemoveSpanner":{"id":0}}],"line":{"id":0,"nth":8192}}"#
    );
    assert_eq!(
        serde_json::from_str::<LineMove>(&json).expect("and readable"),
        moved
    );
}

#[test]
fn what_the_menu_ticks_crosses_whole() {
    let marked = Marked {
        articulations: vec![Articulation::Staccato],
        fermata: true,
        hidden: true,
        double_dot: true,
        tuplet: true,
        dynamic: Some("mf".into()),
        ..Marked::default()
    };
    let json = serde_json::to_string(&marked).expect("serialisable");
    assert!(
        json.contains(r#""articulations":["Staccato"],"fermata":true"#),
        "{json}"
    );
    assert!(json.contains(r#""hidden":true"#), "{json}");
    assert!(json.contains(r#""double_dot":true"#), "{json}");
    assert!(json.contains(r#""tuplet":true"#), "{json}");
    assert!(json.contains(r#""dynamic":"mf""#), "{json}");
    assert_eq!(
        serde_json::from_str::<Marked>(&json).expect("and readable"),
        marked
    );
}

#[test]
fn a_chord_mark_crosses() {
    let rolled = |direction| ChordMark::Arpeggio(Arpeggio::Rolled { direction });
    let marks = [
        (ChordMark::Caesura, r#""Caesura""#),
        (
            ChordMark::Ornament(OrnamentKind::Trill),
            r#"{"Ornament":"Trill"}"#,
        ),
        (
            ChordMark::Ornament(OrnamentKind::InvertedMordent),
            r#"{"Ornament":"InvertedMordent"}"#,
        ),
        (
            ChordMark::Ornament(OrnamentKind::Mordent),
            r#"{"Ornament":"Mordent"}"#,
        ),
        (
            ChordMark::Ornament(OrnamentKind::Turn),
            r#"{"Ornament":"Turn"}"#,
        ),
        (
            ChordMark::Ornament(OrnamentKind::InvertedTurn),
            r#"{"Ornament":"InvertedTurn"}"#,
        ),
        (
            ChordMark::Ornament(OrnamentKind::DelayedTurn),
            r#"{"Ornament":"DelayedTurn"}"#,
        ),
        (
            rolled(None),
            r#"{"Arpeggio":{"Rolled":{"direction":null}}}"#,
        ),
        (
            rolled(Some(RollDirection::Up)),
            r#"{"Arpeggio":{"Rolled":{"direction":"Up"}}}"#,
        ),
        (
            rolled(Some(RollDirection::Down)),
            r#"{"Arpeggio":{"Rolled":{"direction":"Down"}}}"#,
        ),
        (
            ChordMark::Arpeggio(Arpeggio::Together),
            r#"{"Arpeggio":"Together"}"#,
        ),
        (ChordMark::Tremolo(3), r#"{"Tremolo":3}"#),
    ];
    for (mark, written) in marks {
        assert_eq!(serde_json::to_string(&mark).expect("writable"), written);
        assert_eq!(
            serde_json::from_str::<ChordMark>(written).expect("readable"),
            mark
        );
    }

    let marked = Marked {
        chord_marks: vec![ChordMark::Caesura, ChordMark::Tremolo(1)],
        arpeggio: true,
        ..Marked::default()
    };
    let json = serde_json::to_string(&marked).expect("serialisable");
    assert!(
        json.contains(r#""chord_marks":["Caesura",{"Tremolo":1}],"arpeggio":true"#),
        "{json}"
    );
    assert_eq!(
        serde_json::from_str::<Marked>(&json).expect("and readable"),
        marked
    );
}

#[test]
fn an_id_crosses_as_a_number() {
    // Not as a string and not as anything a JavaScript caller has to unwrap: a
    // click hands back an id and the next call takes it straight back.
    let json = serde_json::to_string(&Id::UNASSIGNED).expect("an id is writable");
    assert_eq!(json, "0");
}

#[test]
fn what_changed_crosses_both_ways() {
    let changed = Changed {
        pages: 3,
        redraw: vec![1, 2],
        added: vec![Id::UNASSIGNED],
        parts: true,
    };
    let json = serde_json::to_string(&changed).expect("writable");
    assert_eq!(
        json,
        r#"{"pages":3,"redraw":[1,2],"added":[0],"parts":true}"#
    );
    assert_eq!(
        serde_json::from_str::<Changed>(&json).expect("readable"),
        changed
    );
}

#[test]
fn a_change_of_the_parts_and_its_answer_cross_as_serde_writes_them() {
    let part = Id::UNASSIGNED;
    for (edit, json) in [
        (
            PartEdit::Add {
                instrument: Instrument::Cello,
                below: None,
            },
            r#"{"Add":{"instrument":"Cello","below":null}}"#,
        ),
        (PartEdit::Remove { part }, r#"{"Remove":{"part":0}}"#),
        (
            PartEdit::Move { part, to: 2 },
            r#"{"Move":{"part":0,"to":2}}"#,
        ),
        (
            PartEdit::Change {
                part,
                instrument: Instrument::ClarinetBFlat,
            },
            r#"{"Change":{"part":0,"instrument":"ClarinetBFlat"}}"#,
        ),
        (
            PartEdit::Rename {
                part,
                name: Some("Solo".to_owned()),
                short: None,
            },
            r#"{"Rename":{"part":0,"name":"Solo","short":null}}"#,
        ),
        (
            PartEdit::Print { part, short: true },
            r#"{"Print":{"part":0,"short":true}}"#,
        ),
        (
            PartEdit::PlayBars {
                bars: BarRange::one(BarAt {
                    part: 0,
                    staff: 0,
                    measure: 2,
                }),
                instrument: Instrument::Piccolo,
            },
            concat!(
                r#"{"PlayBars":{"bars":{"from":{"part":0,"staff":0,"measure":2},"#,
                r#""to":{"part":0,"staff":0,"measure":2},"stack":false},"#,
                r#""instrument":"Piccolo"}}"#
            ),
        ),
        (
            PartEdit::PlaySwitch {
                part,
                measure: part,
                instrument: Instrument::Flute,
            },
            r#"{"PlaySwitch":{"part":0,"measure":0,"instrument":"Flute"}}"#,
        ),
        (
            PartEdit::DropSwitch {
                part,
                measure: part,
            },
            r#"{"DropSwitch":{"part":0,"measure":0}}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&edit).expect("writable"), json);
        assert_eq!(
            serde_json::from_str::<PartEdit>(json).expect("readable"),
            edit
        );
    }
    let done = PartsDone {
        changed: Changed {
            pages: 1,
            redraw: vec![0],
            added: Vec::new(),
            parts: true,
        },
        part: Some(part),
        octaves: -2,
        instrument: Some(Instrument::Piccolo),
        parted: false,
        homeless: vec![3],
    };
    assert_eq!(
        serde_json::to_string(&done).expect("writable"),
        concat!(
            r#"{"changed":{"pages":1,"redraw":[0],"added":[],"parts":true},"#,
            r#""part":0,"octaves":-2,"instrument":"Piccolo","parted":false,"homeless":[3]}"#
        )
    );
    let row = PartRow {
        id: part,
        label: "Cello".to_owned(),
        name: Some("Cello".to_owned()),
        short: None,
        instrument: Some(Instrument::Cello),
        switches: vec![SwitchRow {
            measure: part,
            number: 17,
            instrument: Some(Instrument::Piccolo),
        }],
    };
    let json = serde_json::to_string(&row).expect("writable");
    assert_eq!(
        json,
        concat!(
            r#"{"id":0,"label":"Cello","name":"Cello","short":null,"instrument":"Cello","#,
            r#""switches":[{"measure":0,"number":17,"instrument":"Piccolo"}]}"#
        )
    );
    assert_eq!(
        serde_json::from_str::<PartRow>(&json).expect("readable"),
        row
    );
    for (refusal, json) in [
        (PartRefusal::LastPart, r#""LastPart""#),
        (PartRefusal::Drums, r#""Drums""#),
        (PartRefusal::Gone, r#""Gone""#),
    ] {
        assert_eq!(serde_json::to_string(&refusal).expect("writable"), json);
    }
    let held = HeldBars {
        first: 1,
        last: 2,
        ids: Vec::new(),
        staves: (Id::UNASSIGNED, Id::UNASSIGNED),
    };
    assert_eq!(
        serde_json::to_string(&held).expect("writable"),
        r#"{"first":1,"last":2,"ids":[],"staves":[0,0]}"#
    );
}

#[test]
fn what_a_new_document_asks_for_crosses_both_ways() {
    let settings = NewDocument::default();
    let json = serde_json::to_string(&settings).expect("writable");
    assert_eq!(
        json,
        r#"{"instruments":["Piano"],"names":"English","fifths":0,"time":[4,4],"symbol":"Numeric","measures":8,"page":{"width_mm":210.0,"height_mm":297.0}}"#
    );
    assert_eq!(
        serde_json::from_str::<NewDocument>(&json).expect("readable"),
        settings
    );
    // A caller that names no sign gets the numbers.
    let unsigned = json.replace(r#""symbol":"Numeric","#, "");
    assert_ne!(unsigned, json);
    assert_eq!(
        serde_json::from_str::<NewDocument>(&unsigned).expect("readable"),
        settings
    );
}

#[test]
fn a_new_document_is_one_the_engine_will_open() {
    let font = font_or_skip!();
    let document = NewDocument {
        instruments: vec![Instrument::TrebleStaff],
        fifths: -2,
        time: (6, 8),
        measures: 3,
        ..NewDocument::default()
    }
    .document();
    // Round-tripped through the file, since that is how the front end takes
    // it: made here, saved, and opened by the same path a file off disk is.
    let written = document.to_json();
    let read = Document::from_json(&written).expect("a new document is a readable one");
    let session = Session::open(read, font, Box::new(NominalText));
    assert_eq!(session.page_count(), 1);
    assert_eq!(session.score().parts[0].staves.len(), 1);
    assert_eq!(session.score().measure_count(), 3);
}

#[test]
fn a_new_document_in_common_or_cut_time_is_drawn_with_its_sign() {
    let font = font_or_skip!();
    let glyph = |name| font.codepoint(name).expect("a SMuFL name");
    // The piano's two staves and the violin's one each print the metre.
    let drawn = |time, symbol| {
        let document = NewDocument {
            instruments: vec![Instrument::Violin, Instrument::Piano],
            time,
            symbol,
            ..NewDocument::default()
        }
        .document();
        let opened = self::font().expect("loaded above");
        let session = Session::open(document, opened, Box::new(NominalText));
        let count = |code| {
            session
                .draw(0)
                .expect("a first page")
                .items
                .iter()
                .filter(
                    |item| matches!(&item.draw, DrawItem::Glyph(glyph) if glyph.codepoint == code),
                )
                .count()
        };
        (
            count(glyph("timeSigCommon")),
            count(glyph("timeSigCutCommon")),
            count(glyph("timeSig2")) + count(glyph("timeSig3")) + count(glyph("timeSig4")),
        )
    };
    assert_eq!(drawn((4, 4), TimeSymbol::Common), (3, 0, 0));
    assert_eq!(drawn((2, 2), TimeSymbol::Cut), (0, 3, 0));
    assert_eq!(drawn((4, 4), TimeSymbol::Numeric), (0, 0, 6));
    // A sign asked for another metre leaves the numbers, two to a staff.
    for (time, symbol) in [
        ((3, 4), TimeSymbol::Common),
        ((4, 4), TimeSymbol::Cut),
        ((2, 2), TimeSymbol::Common),
        ((2, 4), TimeSymbol::Cut),
    ] {
        assert_eq!(drawn(time, symbol), (0, 0, 6), "{time:?} {symbol:?}");
    }
}

#[test]
fn what_a_note_is_crosses_as_the_model_names_it() {
    let reading = Reading::Note {
        chord: Some(Id::UNASSIGNED),
        grace: None,
        placement: NotePlacement::Pitched(Pitch::new(Step::F, 1, 5)),
        accidental: Some(Accidental::Sharp),
        head: Default::default(),
    };
    let json = serde_json::to_string(&reading).expect("a reading is writable");
    assert_eq!(
        json,
        r#"{"Note":{"chord":0,"grace":null,"placement":{"Pitched":{"step":"F","alter_quarters":2,"octave":5}},"accidental":"Sharp","head":"Normal"}}"#
    );
    assert_eq!(
        serde_json::from_str::<Reading>(&json).expect("and readable"),
        reading
    );
}

/// What [`otofu_session::Session::stepped`] answers is what goes straight back
/// in a command, so the two spell a placement the same way or the round trip
/// the front end makes is not one.
#[test]
fn a_placement_crosses_out_and_back_in_unchanged() {
    let placement = NotePlacement::Unpitched {
        display: Some((Step::C, 5)),
        sound: None,
    };
    let json = serde_json::to_string(&placement).expect("a placement is writable");
    assert_eq!(json, r#"{"Unpitched":{"display":["C",5]}}"#);

    let command = Command::SetPlacement {
        note: Id::UNASSIGNED,
        placement,
    };
    assert_eq!(
        serde_json::to_string(&command).expect("writable"),
        format!(r#"{{"SetPlacement":{{"note":0,"placement":{json}}}}}"#)
    );
}

#[test]
fn where_a_new_event_goes_crosses_whole() {
    let entry = Entry {
        onset: Beats::new(3, 4),
        commands: vec![Command::RemoveEvent { id: Id::UNASSIGNED }],
        entered: vec![Id::UNASSIGNED],
    };
    let json = serde_json::to_string(&entry).expect("writable");
    // A length crosses as its two halves, exact both ways: a third of a bar is
    // not a number a front end could round-trip. The commands cross as
    // commands do, since they go straight back unread.
    assert_eq!(
        json,
        r#"{"onset":[3,4],"commands":[{"RemoveEvent":{"id":0}}],"entered":[0]}"#
    );
    assert_eq!(
        serde_json::from_str::<Entry>(&json).expect("readable"),
        entry
    );
}

/// The front end builds the event it inserts, so the fields it may leave out
/// are as much a contract as the ones it must write.
#[test]
fn a_new_chord_needs_only_a_duration_and_a_note() {
    let json = r#"{"InsertEvent":{"voice":{"measure":1,"number":1},"after":null,"event":{"Chord":{"duration":{"Written":{"value":"Quarter"}},"notes":[{"placement":{"Pitched":{"step":"C","octave":5}}}]}}}}"#;
    let Command::InsertEvent { event, .. } =
        serde_json::from_str::<Command>(json).expect("readable")
    else {
        panic!("that is an insertion");
    };
    let Event::Chord(chord) = event else {
        panic!("that is a chord");
    };
    assert_eq!(chord.duration, Duration::new(NoteValue::Quarter));
    assert_eq!(chord.notes.len(), 1);
    assert_eq!(
        chord.notes[0].placement,
        NotePlacement::Pitched(Pitch::new(Step::C, 0, 5))
    );
    // No id was written, and the score mints one when the event goes in.
    assert!(!chord.id.is_assigned());
}

#[test]
fn a_page_of_drawing_crosses_whole() {
    let font = font_or_skip!();
    let session = opened(imported(), font);
    let page = session.draw(0).expect("the score has a first page");

    let json = serde_json::to_string(page).expect("a page is writable");
    let read: Page = serde_json::from_str(&json).expect("and readable");
    assert_eq!(&read, page, "a page did not survive the round trip");

    // The fonts its items refer to travel once for the whole document rather
    // than with every page.
    let fonts = serde_json::to_string(session.fonts()).expect("writable");
    assert!(
        fonts.contains("Bravura"),
        "the music font is not named: {fonts}"
    );
}

#[test]
fn what_a_click_hit_crosses_whole() {
    let font = font_or_skip!();
    // A second copy to measure with: the session takes the first.
    let measuring = font_or_skip!();
    let session = opened(imported(), font);
    let page = &session.layout().pages[0];
    let notehead = Layout::page_marks(page)
        .find(|mark| mark.role() == otofu_engrave::layout::MarkRole::Notehead)
        .and_then(|mark| mark.source)
        .expect("the fixture has a note");

    let found = session
        .hit(0, first_notehead_point(&session, &measuring), 0.0)
        .expect("a click on a notehead lands on it");
    assert_eq!(found.source, notehead);

    let json = serde_json::to_string(&found).expect("writable");
    let read: Target = serde_json::from_str(&json).expect("readable");
    assert_eq!(read, found);
}

/// The middle of the first notehead drawn on the first page, which is where a
/// click aimed at it would be.
fn first_notehead_point(session: &Session, font: &SmuflFont) -> Point {
    use otofu_engrave::layout::MarkRole;
    use otofu_engrave::metrics::Metrics;
    let page = &session.layout().pages[0];
    let head = Layout::page_marks(page)
        .find(|mark| mark.role() == MarkRole::Notehead)
        .expect("the fixture has a note");
    let rect = otofu_engrave::bounds(head, &Metrics::new(font, &NominalText));
    Point::new(
        0.5 * (rect.left + rect.right),
        0.5 * (rect.top + rect.bottom),
    )
}

#[test]
#[ignore = "a measurement, not a check: point OTOFU_SAMPLE at a MusicXML file"]
fn how_large_a_page_of_drawing_is() {
    let font = font_or_skip!();
    let Some(path) = std::env::var_os("OTOFU_SAMPLE") else {
        eprintln!("set OTOFU_SAMPLE to a MusicXML file to measure a real score");
        return;
    };
    let source = std::fs::read_to_string(&path).expect("the sample should be readable");
    let score = otofu_musicxml::parse_score(&source).expect("the sample should import");
    let session = opened(score, font);
    let mut total = 0;
    for page in 0..session.page_count() {
        let drawn = session.draw(page).expect("a page");
        let json = serde_json::to_string(drawn).expect("writable");
        total += json.len();
        eprintln!(
            "page {page}: {} items, {} bytes",
            drawn.items.len(),
            json.len()
        );
    }
    eprintln!("{} pages, {total} bytes in all", session.page_count());
}

#[test]
fn a_view_crosses_as_the_model_names_it() {
    let mut score = Score::new();
    let (first, second) = (score.mint(), score.mint());
    let (first_number, second_number) = (first.number(), second.number());

    assert_eq!(serde_json::to_string(&View::Score).unwrap(), r#""Score""#);
    let part = serde_json::to_string(&View::Part(first)).expect("a view is writable");
    assert_eq!(part, format!(r#"{{"Part":{first_number}}}"#));
    assert_eq!(
        serde_json::from_str::<View>(&part).expect("and readable"),
        View::Part(first)
    );

    let parts = vec![
        PartView {
            id: first,
            name: Some("Flute".into()),
        },
        PartView {
            id: second,
            name: None,
        },
    ];
    let json = serde_json::to_string(&parts).expect("the parts are writable");
    assert_eq!(
        json,
        format!(r#"[{{"id":{first_number},"name":"Flute"}},{{"id":{second_number},"name":null}}]"#)
    );
    assert_eq!(
        serde_json::from_str::<Vec<PartView>>(&json).expect("and readable"),
        parts
    );
}

#[test]
fn a_bar_edit_crosses_as_ok() {
    let at = |measure| BarAt {
        part: 0,
        staff: 1,
        measure,
    };
    let edit = BarEdit {
        commands: vec![Command::SetAccidental {
            note: Id::UNASSIGNED,
            accidental: None,
        }],
        select: Some(BarRange {
            from: at(2),
            to: at(3),
            stack: false,
        }),
    };
    // The answer is a `Result`, which is how a refusal reaches the browser as
    // data rather than as an exception.
    let json = serde_json::to_string(&Ok::<_, BarRefusal>(edit)).expect("an edit is writable");
    assert_eq!(
        json,
        concat!(
            r#"{"Ok":{"commands":[{"SetAccidental":{"note":0,"accidental":null}}],"#,
            r#""select":{"from":{"part":0,"staff":1,"measure":2},"#,
            r#""to":{"part":0,"staff":1,"measure":3},"stack":false}}}"#
        )
    );

    let nothing = BarEdit {
        commands: Vec::new(),
        select: None,
    };
    let json = serde_json::to_string(&Ok::<_, BarRefusal>(nothing)).expect("writable");
    assert_eq!(json, r#"{"Ok":{"commands":[],"select":null}}"#);
}

#[test]
fn a_rhythm_refusal_crosses_as_err() {
    for (refusal, name) in [
        (RhythmRefusal::NoRoom, "NoRoom"),
        (RhythmRefusal::NoRoomInTuplet, "NoRoomInTuplet"),
        (RhythmRefusal::NotATuplet, "NotATuplet"),
    ] {
        let json = serde_json::to_string(&Err::<Vec<Command>, _>(refusal)).expect("writable");
        assert_eq!(json, format!(r#"{{"Err":"{name}"}}"#));
    }
}

#[test]
fn a_grace_crosses_as_ok_or_err() {
    for (refusal, name) in [
        (GraceRefusal::NoNote, "NoNote"),
        (GraceRefusal::NoPlace, "NoPlace"),
    ] {
        let json = serde_json::to_string(&Err::<Entry, _>(refusal)).expect("writable");
        assert_eq!(json, format!(r#"{{"Err":"{name}"}}"#));
    }
    let entry = Entry {
        onset: Beats::default(),
        commands: Vec::new(),
        entered: Vec::new(),
    };
    let json = serde_json::to_string(&Ok::<_, GraceRefusal>(entry)).expect("writable");
    assert_eq!(json, r#"{"Ok":{"onset":[0,1],"commands":[],"entered":[]}}"#);

    let marked = Marked {
        grace_slash: true,
        tremolo_pair: true,
        tremolo_pair_strokes: Some(2),
        ..Marked::default()
    };
    let json = serde_json::to_string(&marked).expect("serialisable");
    assert!(json.contains(r#""grace_slash":true"#), "{json}");
    assert_eq!(
        serde_json::from_str::<Marked>(&json).expect("and readable"),
        marked
    );
}

#[test]
fn a_bar_refusal_crosses_as_err() {
    let json = serde_json::to_string(&Err::<BarEdit, _>(BarRefusal::EveryBar))
        .expect("a refusal is writable");
    assert_eq!(json, r#"{"Err":"EveryBar"}"#);
    for (refusal, name) in [
        (BarRefusal::Uneven, "Uneven"),
        (BarRefusal::NotBars, "NotBars"),
        (BarRefusal::Metre, "Metre"),
        (BarRefusal::Gone, "Gone"),
        (BarRefusal::NoFirstEnding, "NoFirstEnding"),
        (BarRefusal::EndingNumbers, "EndingNumbers"),
        (BarRefusal::HasNotes, "HasNotes"),
    ] {
        let json = serde_json::to_string(&Err::<BarEdit, _>(refusal)).expect("writable");
        assert_eq!(json, format!(r#"{{"Err":"{name}"}}"#));
    }
    // The one that names a measure is an object, which the shell tells apart.
    let crosses = BarRefusal::Crosses { number: 12 };
    let json = serde_json::to_string(&Err::<BarEdit, _>(crosses)).expect("writable");
    assert_eq!(json, r#"{"Err":{"Crosses":{"number":12}}}"#);
    let no_room = BarRefusal::NoRoom { number: 9 };
    let json = serde_json::to_string(&Err::<BarEdit, _>(no_room)).expect("writable");
    assert_eq!(json, r#"{"Err":{"NoRoom":{"number":9}}}"#);
}

#[test]
fn a_break_sign_crosses() {
    for (kind, name) in [
        (BreakKind::System, "System"),
        (BreakKind::Page, "Page"),
        (BreakKind::Kept, "Kept"),
    ] {
        let at = Point::new(1.5, 2.0);
        let json = serde_json::to_string(&BreakSign { kind, at }).expect("writable");
        assert_eq!(
            json,
            format!(r#"{{"kind":"{name}","at":{{"x":1.5,"y":2.0}}}}"#)
        );
    }
}

#[test]
fn a_bar_change_crosses() {
    for (change, written) in [
        (
            BarChange::Barline(Barline::Double),
            r#"{"Barline":"Double"}"#,
        ),
        (BarChange::Repeat, r#""Repeat""#),
        (BarChange::Times(3), r#"{"Times":3}"#),
        (BarChange::FirstEnding, r#""FirstEnding""#),
        (BarChange::NextEnding, r#""NextEnding""#),
        (
            BarChange::Clef(Clef::BASS),
            r#"{"Clef":{"shape":"F","line":4,"octave_change":0}}"#,
        ),
        (BarChange::Key(-3), r#"{"Key":-3}"#),
        (
            BarChange::Pickup(Some((NoteValue::Quarter, 1))),
            r#"{"Pickup":["Quarter",1]}"#,
        ),
        (BarChange::Pickup(None), r#"{"Pickup":null}"#),
        (BarChange::SystemBreak, r#""SystemBreak""#),
        (BarChange::PageBreak, r#""PageBreak""#),
        (BarChange::ClearBreaks, r#""ClearBreaks""#),
        (BarChange::Previous, r#""Previous""#),
        (BarChange::Next, r#""Next""#),
        (BarChange::OneSystem, r#""OneSystem""#),
        (BarChange::PerSystem(4), r#"{"PerSystem":4}"#),
        (
            BarChange::Slashes(BarStyle::Slashes),
            r#"{"Slashes":"Slashes"}"#,
        ),
        (
            BarChange::Slashes(BarStyle::Rhythm),
            r#"{"Slashes":"Rhythm"}"#,
        ),
        (
            BarChange::StaffBracket(GroupSymbol::Brace),
            r#"{"StaffBracket":"Brace"}"#,
        ),
        (BarChange::BarlinesThrough, r#""BarlinesThrough""#),
        (BarChange::AutoBrackets, r#""AutoBrackets""#),
    ] {
        assert_eq!(serde_json::to_string(&change).expect("writable"), written);
        assert_eq!(
            serde_json::from_str::<BarChange>(written).expect("readable"),
            change
        );
    }
}

#[test]
fn bar_marks_cross() {
    let marks = BarMarks {
        barline: Barline::RepeatEnd,
        repeat: true,
        first_ending: true,
        next_ending: false,
        next_number: 2,
        ending: Some(vec![1, 2]),
        times: Some(3),
        clef: Some(Clef::TREBLE),
        takes_clef: true,
        key: Some(Key::Fifths(-3)),
        time: TimeSignature::new(3, 4),
        takes_pickup: true,
        pickup: Some((NoteValue::Quarter, 0)),
        system_break: true,
        page_break: false,
        takes_break: true,
        clears_breaks: true,
        takes_previous: true,
        takes_next: false,
        one_system: true,
        instrument: Some(Instrument::Flute),
        takes_instrument: true,
        style: Some(BarStyle::Rhythm),
        staff_bracket: Some(StaffBracket {
            symbol: Some(GroupSymbol::Bracket),
            through: Some(true),
            automatic: false,
        }),
    };
    let json = serde_json::to_string(&marks).expect("writable");
    assert_eq!(
        json,
        concat!(
            r#"{"barline":"RepeatEnd","repeat":true,"#,
            r#""first_ending":true,"next_ending":false,"next_number":2,"ending":[1,2],"times":3,"#,
            r#""clef":{"shape":"G","line":2,"octave_change":0},"takes_clef":true,"#,
            r#""key":{"Fifths":-3},"#,
            r#""time":{"Measured":{"groups":[3],"beat_type":4,"symbol":"Numeric"}},"#,
            r#""takes_pickup":true,"pickup":["Quarter",0],"#,
            r#""system_break":true,"page_break":false,"#,
            r#""takes_break":true,"clears_breaks":true,"#,
            r#""takes_previous":true,"takes_next":false,"one_system":true,"#,
            r#""instrument":"Flute","takes_instrument":true,"style":"Rhythm","#,
            r#""staff_bracket":{"symbol":"Bracket","through":true,"automatic":false}}"#
        )
    );
    assert_eq!(
        serde_json::from_str::<BarMarks>(&json).expect("readable"),
        marks
    );
    let plain = BarMarks {
        barline: Barline::Regular,
        repeat: false,
        first_ending: false,
        next_ending: false,
        next_number: 2,
        ending: None,
        times: None,
        clef: None,
        takes_clef: false,
        key: None,
        time: TimeSignature::new(4, 4),
        takes_pickup: false,
        pickup: None,
        system_break: false,
        page_break: false,
        takes_break: false,
        clears_breaks: false,
        takes_previous: false,
        takes_next: false,
        one_system: false,
        instrument: None,
        takes_instrument: false,
        style: None,
        staff_bracket: None,
    };
    assert_eq!(
        serde_json::to_string(&plain).expect("writable"),
        concat!(
            r#"{"barline":"Regular","repeat":false,"#,
            r#""first_ending":false,"next_ending":false,"next_number":2,"ending":null,"times":null,"#,
            r#""clef":null,"takes_clef":false,"key":null,"#,
            r#""time":{"Measured":{"groups":[4],"beat_type":4,"symbol":"Numeric"}},"#,
            r#""takes_pickup":false,"pickup":null,"#,
            r#""system_break":false,"page_break":false,"#,
            r#""takes_break":false,"clears_breaks":false,"#,
            r#""takes_previous":false,"takes_next":false,"one_system":false,"#,
            r#""instrument":null,"takes_instrument":false,"style":null,"staff_bracket":null}"#
        )
    );
}

#[test]
fn what_a_key_did_crosses_as_serde_writes_it() {
    let json = |pressed: &Pressed| serde_json::to_string(pressed).expect("writable");
    assert_eq!(json(&Pressed::Ignored), r#""Ignored""#);
    assert_eq!(json(&Pressed::Refused), r#""Refused""#);
    let entry = KeyedEntry {
        changed: Changed {
            pages: 2,
            redraw: vec![1],
            added: vec![Id::UNASSIGNED],
            parts: false,
        },
        entered: vec![Id::UNASSIGNED],
        onset: Beats::new(3, 8),
        heard: vec![Id::UNASSIGNED],
    };
    assert_eq!(
        json(&Pressed::Entered(entry)),
        concat!(
            r#"{"Entered":{"changed":{"pages":2,"redraw":[1],"added":[0],"parts":false},"#,
            r#""entered":[0],"onset":[3,8],"heard":[0]}}"#
        )
    );
}

#[test]
fn a_length_key_and_what_it_did_cross_as_serde_writes_them() {
    for (key, json) in [
        (
            LengthKey::Value(NoteValue::Quarter),
            r#"{"Value":"Quarter"}"#,
        ),
        (LengthKey::Dot, r#""Dot""#),
        (LengthKey::Previous, r#""Previous""#),
    ] {
        assert_eq!(serde_json::to_string(&key).expect("writable"), json);
        assert_eq!(
            serde_json::from_str::<LengthKey>(json).expect("readable"),
            key
        );
    }
    let json = |step: &LengthStep| serde_json::to_string(step).expect("writable");
    assert_eq!(json(&LengthStep::Ignored), r#""Ignored""#);
    assert_eq!(
        json(&LengthStep::Refused(LengthRefusal::NoTie)),
        r#"{"Refused":"NoTie"}"#
    );
    assert_eq!(
        json(&LengthStep::Refused(LengthRefusal::Crosses { number: 3 })),
        r#"{"Refused":{"Crosses":{"number":3}}}"#
    );
    let done = LengthStep::Done {
        changed: None,
        select: vec![Id::UNASSIGNED],
        heard: Vec::new(),
    };
    assert_eq!(
        json(&done),
        r#"{"Done":{"changed":null,"select":[0],"heard":[]}}"#
    );
}

#[test]
fn what_alt_g_did_crosses_as_serde_writes_it() {
    let json = |graced: &Graced| serde_json::to_string(graced).expect("writable");
    assert_eq!(json(&Graced::Waiting), r#""Waiting""#);
    assert_eq!(json(&Graced::Dropped), r#""Dropped""#);
    assert_eq!(
        json(&Graced::Refused(GraceRefusal::NoNote)),
        r#"{"Refused":"NoNote"}"#
    );
    let entry = KeyedEntry {
        changed: Changed {
            pages: 1,
            redraw: vec![0],
            added: Vec::new(),
            parts: false,
        },
        entered: vec![Id::UNASSIGNED],
        onset: Beats::new(1, 4),
        heard: Vec::new(),
    };
    assert_eq!(
        json(&Graced::Entered(entry)),
        concat!(
            r#"{"Entered":{"changed":{"pages":1,"redraw":[0],"added":[],"parts":false},"#,
            r#""entered":[0],"onset":[1,4],"heard":[]}}"#
        )
    );
}

#[test]
fn where_the_caret_of_keys_is_drawn_crosses_whole() {
    let line = CaretLine {
        page: 1,
        x: 12.5,
        top: 8.0,
        bottom: 12.0,
    };
    let json = serde_json::to_string(&line).expect("writable");
    assert_eq!(json, r#"{"page":1,"x":12.5,"top":8.0,"bottom":12.0}"#);
}

/// One staff of `count` bars, each a whole note, in one part.
fn whole_note_bars(count: u32) -> Score {
    let bars = (1..=count)
        .map(|number| {
            let mut measure = Measure::new(number);
            let mut voice = Voice::new(1);
            voice.events.push(Event::Chord(Chord::single(
                Pitch::new(Step::C, 0, 4),
                Duration::new(NoteValue::Whole),
            )));
            measure.voices.push(voice);
            measure
        })
        .collect();
    let mut score = Score {
        parts: vec![Part {
            source_id: "P1".into(),
            staves: vec![Staff::new(bars)],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A range of one staff, as the page sends it.
fn range_json(first: usize, last: usize) -> String {
    let at = |measure| format!(r#"{{"part":0,"staff":0,"measure":{measure}}}"#);
    format!(
        r#"{{"from":{},"to":{},"stack":false}}"#,
        at(first),
        at(last)
    )
}

#[test]
fn clip_text_pastes_after_crossing() {
    let mut session = opened(whole_note_bars(5), font_or_skip!());

    // What the shell does: the range arrives as JSON and the text as a string
    // that went through the clipboard.
    let copied: BarRange = serde_json::from_str(&range_json(0, 1)).expect("a range reads");
    let text = session.copy_bars(&copied).expect("the bars are drawn");
    let text: String =
        serde_json::from_str(&serde_json::to_string(&text).expect("text is writable"))
            .expect("and readable");

    let target: BarRange = serde_json::from_str(&range_json(3, 3)).expect("a range reads");
    let answer = serde_json::to_string(&session.paste_bars(&target, &text)).expect("writable");
    let answer: serde_json::Value = serde_json::from_str(&answer).expect("the answer is JSON");
    let edit = &answer["Ok"];
    assert!(edit["commands"].as_array().is_some_and(|c| !c.is_empty()));
    // The two copied bars are put in from the selected one, and selected.
    assert_eq!(edit["select"]["from"]["measure"], 3);
    assert_eq!(edit["select"]["to"]["measure"], 4);
    assert_eq!(edit["select"]["stack"], false);

    // The commands cross back as the batch `apply` takes.
    let commands: Vec<Command> =
        serde_json::from_value(edit["commands"].clone()).expect("the batch reads");
    session.apply(commands).expect("the batch applies");
}

#[test]
fn other_text_is_no_clip() {
    let session = opened(whole_note_bars(2), font_or_skip!());
    let target: BarRange = serde_json::from_str(&range_json(0, 0)).expect("a range reads");
    // Text of any other kind: empty, words, JSON that is not a clip.
    for text in ["", "a line of words", r#"{"parts":[]}"#] {
        let answer = serde_json::to_string(&session.paste_bars(&target, text)).expect("writable");
        assert_eq!(answer, r#"{"Err":"NotBars"}"#, "for {text:?}");
    }
}

#[test]
fn a_mark_change_and_place_marks_cross() {
    let changes = [
        (
            MarkChange::Text(StaffText {
                text: "dolce".into(),
                kind: TextKind::Expressive,
            }),
            r#"{"Text":{"text":"dolce","kind":"Expressive"}}"#,
        ),
        (
            MarkChange::Tempo(TempoText {
                text: "Allegro".into(),
                beat: NoteValue::Quarter,
                dots: 1,
                per_minute: "c. 120".into(),
                parentheses: true,
            }),
            r#"{"Tempo":{"text":"Allegro","beat":"Quarter","dots":1,"per_minute":"c. 120","parentheses":true}}"#,
        ),
        (
            MarkChange::Rehearsal(RehearsalStyle::Measure),
            r#"{"Rehearsal":"Measure"}"#,
        ),
        (
            MarkChange::Repeat(RepeatSign::DsAlCoda),
            r#"{"Repeat":"DsAlCoda"}"#,
        ),
        (
            MarkChange::Text(StaffText {
                text: "più f".into(),
                kind: TextKind::Dynamic,
            }),
            r#"{"Text":{"text":"più f","kind":"Dynamic"}}"#,
        ),
    ];
    for (change, json) in &changes {
        assert_eq!(serde_json::to_string(change).expect("writable"), *json);
        assert_eq!(
            &serde_json::from_str::<MarkChange>(json).expect("and readable"),
            change
        );
    }

    // What the shell does: the picks arrive as JSON and the answer goes back
    // as it.
    let mut session = opened(whole_note_bars(2), font_or_skip!());
    let id = session.score().parts[0].staves[0].measures[1].voices[0].events[0].id();
    let held: Vec<Source> = serde_json::from_str(&format!(r#"[{{"id":{},"nth":0}}]"#, id.number()))
        .expect("picks read");
    let commands = session
        .mark_set(&held, &MarkChange::Repeat(RepeatSign::Segno))
        .expect("a sign goes on");
    let saved = |session: &Session| serde_json::to_string(session.score()).expect("writable");
    let before = saved(&session);
    session.apply(commands).expect("the batch applies");
    session.undo().expect("there is something to undo");
    assert_eq!(saved(&session), before);
    session.redo().expect("there is something to redo");

    let place = session.place_marks(&held).expect("offered");
    let json = serde_json::to_string(&place).expect("writable");
    assert_eq!(
        json,
        r#"{"text":{"text":"","kind":"Expressive"},"tempo":{"text":"","beat":"Quarter","dots":0,"per_minute":"","parentheses":false},"rehearsal":null,"repeats":["Segno"],"metronome":false,"dynamic":false}"#
    );
    assert_eq!(
        serde_json::from_str::<PlaceMarks>(&json).expect("and readable"),
        place
    );

    for change in &changes[..2] {
        let commands = session.mark_set(&held, &change.0).expect("words go on");
        let before = saved(&session);
        session.apply(commands).expect("the batch applies");
        session.undo().expect("there is something to undo");
        assert_eq!(saved(&session), before);
        session.redo().expect("there is something to redo");
    }
    let place = session.place_marks(&held).expect("offered");
    assert_eq!(place.tempo.text, "Allegro");
    assert_eq!(place.tempo.per_minute, "c. 120");
}

#[test]
fn a_typing_place_and_answer_cross() {
    fn crosses<T>(value: T, json: &str)
    where
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        assert_eq!(serde_json::to_string(&value).expect("writable"), json);
        assert_eq!(
            serde_json::from_str::<T>(json).expect("and readable"),
            value
        );
    }

    let place = TypePlace::Syllable {
        chord: Id::UNASSIGNED,
        verse: 2,
    };
    crosses(place, r#"{"Syllable":{"chord":0,"verse":2}}"#);
    crosses(
        TypePlace::ChordName {
            measure: Id::UNASSIGNED,
            onset: Beats::new(1, 4),
        },
        r#"{"ChordName":{"measure":0,"onset":[1,4]}}"#,
    );
    crosses(TypeLine::Lyrics, r#""Lyrics""#);
    crosses(Leave::VerseDown, r#""VerseDown""#);
    crosses(TypeRefusal::NotAChordName, r#""NotAChordName""#);
    crosses(
        Typed {
            commands: Vec::new(),
            to: Some(place),
            text: None,
            left_over: Some(0),
        },
        r#"{"commands":[],"to":{"Syllable":{"chord":0,"verse":2}},"text":null,"left_over":0}"#,
    );
}
