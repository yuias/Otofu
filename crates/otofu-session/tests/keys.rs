//! Entry from a keyboard: what its messages say, and where the next key goes.

use otofu_document::Document;
use otofu_drawlist::{Point, Rect};
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::{MarkRole, Source};
use otofu_engrave::place::Spot;
use otofu_engrave::staffpos::MIDDLE_POSITION;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{Accidental, Beats, Grace, Note, NotePlacement, NoteValue, NoteheadShape};
use otofu_model::{
    Blank, Chord, Clef, Command, Duration, Event, Id, InstrumentSwitch, Key, Measure, Part, Pitch,
    Rest, Score, SpannerKind, Staff, Step, TimeSignature, Transpose, TupletRatio, Voice,
};
use otofu_session::{
    BarAt, BarRange, Caret, Entry, EntryMode, GraceRefusal, Graced, KeyEntry, KeyEvent, KeyedEntry,
    LineKind, NewDocument, Pressed, Session, Toward, View, With,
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

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

fn beats(numerator: i64, denominator: i64) -> Beats {
    Beats::new(numerator, denominator)
}

fn at(measure: usize, onset: Beats) -> Option<Caret> {
    on(0, 0, measure, onset)
}

fn on(part: usize, staff: usize, measure: usize, onset: Beats) -> Option<Caret> {
    Some(Caret {
        part,
        staff,
        measure,
        onset,
    })
}

fn zero() -> Beats {
    Beats::default()
}

fn note(step: Step, value: NoteValue) -> Event {
    Event::Chord(Chord::single(Pitch::new(step, 0, 4), Duration::new(value)))
}

fn rest_of(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

/// A score of one part with a staff for each clef, every bar a whole-bar rest.
fn blank(clefs: Vec<Clef>, time: TimeSignature, bars: u32) -> Score {
    Score::blank(&Blank {
        clefs,
        time,
        measures: bars,
        ..Blank::default()
    })
}

fn treble(bars: u32) -> Score {
    blank(vec![Clef::TREBLE], TimeSignature::new(4, 4), bars)
}

/// Writes `events` as the first voice of a bar.
fn write(score: &mut Score, staff: usize, measure: usize, events: Vec<Event>) {
    score.parts[0].staves[staff].measures[measure].voices[0].events = events;
    score.assign_ids();
}

fn events(session: &Session, staff: usize, measure: usize) -> &[Event] {
    &session.score().parts[0].staves[staff].measures[measure].voices[0].events
}

/// The id a selection names an event by: its note's, or the rest's own.
fn pick(event: &Event) -> Id {
    match event {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(rest) => rest.id,
    }
}

fn picked(session: &Session, staff: usize, measure: usize, index: usize) -> Id {
    pick(&events(session, staff, measure)[index])
}

/// Enters a note where the next key would go, as a key does.
fn enter(
    session: &mut Session,
    keys: &mut KeyEntry,
    value: NoteValue,
    voice: Option<u8>,
    mode: EntryMode,
) -> Vec<Id> {
    let caret = keys.caret(session, voice).expect("a caret");
    let entry = session
        .entry_at(caret, voice, note(Step::B, value), mode)
        .expect("the entry should be taken");
    session.apply(entry.commands).expect("a good batch");
    keys.entered(session, &entry.entered);
    entry.entered
}

fn quarter(session: &mut Session, keys: &mut KeyEntry) -> Vec<Id> {
    enter(
        session,
        keys,
        NoteValue::Quarter,
        None,
        EntryMode::Overwrite,
    )
}

fn started(session: &Session) -> KeyEntry {
    let mut keys = KeyEntry::default();
    keys.start(session, &[], None, 0);
    keys
}

#[test]
fn decoding_reads_note_on_and_off_on_every_channel() {
    for channel in [0, 1, 9, 15] {
        assert_eq!(
            KeyEvent::from_midi1(&[0x90 | channel, 60, 1]),
            Some(KeyEvent::Down(60))
        );
        assert_eq!(
            KeyEvent::from_midi1(&[0x90 | channel, 60, 0]),
            Some(KeyEvent::Up(60))
        );
        assert_eq!(
            KeyEvent::from_midi1(&[0x80 | channel, 127, 64]),
            Some(KeyEvent::Up(127))
        );
    }
}

#[test]
fn decoding_drops_every_other_message() {
    let others: [&[u8]; 9] = [
        &[0xF8],            // clock
        &[0xFE],            // active sensing
        &[0xB0, 64, 127],   // controller
        &[0xE0, 0, 64],     // pitch bend
        &[],                // nothing
        &[0x90, 60],        // incomplete
        &[0x90, 60, 64, 0], // more than one message
        &[0x90, 0x80, 64],  // a status byte where the key goes
        &[0x90, 60, 0x80],  // and where the velocity goes
    ];
    for message in others {
        assert_eq!(KeyEvent::from_midi1(message), None, "{message:02X?}");
    }
}

#[test]
fn decoding_reads_only_midi1_channel_voice_words() {
    for group in [0, 7, 15_u32] {
        let word = |status: u32, velocity: u32| {
            [0x2000_0000 | group << 24 | status << 16 | 60 << 8 | velocity]
        };
        assert_eq!(
            KeyEvent::from_ump(&word(0x93, 100)),
            Some(KeyEvent::Down(60))
        );
        assert_eq!(KeyEvent::from_ump(&word(0x93, 0)), Some(KeyEvent::Up(60)));
        assert_eq!(KeyEvent::from_ump(&word(0x83, 100)), Some(KeyEvent::Up(60)));
        assert_eq!(KeyEvent::from_ump(&word(0xB3, 100)), None);
    }
    // A MIDI 2.0 note on, a system message, and a word cut off or run on.
    assert_eq!(KeyEvent::from_ump(&[0x4090_3C00, 0xFFFF_0000]), None);
    assert_eq!(KeyEvent::from_ump(&[0x4090_3C40]), None);
    assert_eq!(KeyEvent::from_ump(&[0x10F8_0000]), None);
    assert_eq!(KeyEvent::from_ump(&[]), None);
    assert_eq!(KeyEvent::from_ump(&[0x2090_3C40, 0x2090_3C40]), None);
}

#[test]
fn start_with_nothing_selected_takes_the_first_bar_of_the_page_shown() {
    let font = font_or_skip!();
    let document = NewDocument {
        measures: 200,
        ..NewDocument::default()
    }
    .document();
    let session = Session::open(document, font, Box::new(NominalText));
    assert!(session.page_count() > 1);
    let first_on =
        |page: usize| session.layout().pages[page].systems[0].staves[0].measures[0].index;
    assert!(first_on(1) > 0);

    let mut keys = KeyEntry::default();
    assert_eq!(keys.caret(&session, None), None);
    keys.start(&session, &[], None, 1);
    assert_eq!(keys.caret(&session, None), at(first_on(1), zero()));

    // A page that has gone leaves the last one.
    keys.start(&session, &[], None, 999);
    let last = first_on(session.page_count() - 1);
    assert_eq!(keys.caret(&session, None), at(last, zero()));
}

#[test]
fn start_stays_after_the_last_entered_event_while_it_is_selected() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    let first = quarter(&mut session, &mut keys);
    let second = quarter(&mut session, &mut keys);

    keys.start(&session, &second, None, 0);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));

    // An earlier entry is a selection like any other.
    keys.start(&session, &first, None, 0);
    assert_eq!(keys.caret(&session, None), at(0, zero()));

    // More than the last entry is not "just what was entered".
    let first = quarter(&mut session, &mut keys);
    let second = quarter(&mut session, &mut keys);
    keys.start(&session, &[first[0], second[0]], None, 0);
    assert_eq!(keys.caret(&session, None), at(0, zero()));

    // Nothing selected forgets the entries.
    quarter(&mut session, &mut keys);
    keys.start(&session, &[], None, 0);
    assert_eq!(keys.caret(&session, None), at(0, zero()));
}

#[test]
fn start_takes_the_last_entry_that_still_exists() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    let first = quarter(&mut session, &mut keys);
    quarter(&mut session, &mut keys);
    session.undo().expect("an entry to undo");

    keys.start(&session, &first, None, 0);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
}

#[test]
fn start_on_a_selection_takes_the_earliest_event_of_the_upper_staff() {
    let font = font_or_skip!();
    let mut score = blank(vec![Clef::TREBLE, Clef::BASS], TimeSignature::new(4, 4), 2);
    for staff in 0..2 {
        for measure in 0..2 {
            write(
                &mut score,
                staff,
                measure,
                vec![
                    note(Step::C, NoteValue::Quarter),
                    note(Step::D, NoteValue::Quarter),
                    rest_of(NoteValue::Half),
                ],
            );
        }
    }
    let part = score.parts[0].id;
    let session = opened(score, font);
    let mut keys = KeyEntry::default();

    let selected = [
        picked(&session, 0, 1, 0),
        picked(&session, 1, 0, 1),
        part,
        picked(&session, 0, 0, 1),
    ];
    keys.start(&session, &selected, None, 0);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));

    keys.start(
        &session,
        &[picked(&session, 0, 0, 1), picked(&session, 1, 0, 0)],
        None,
        0,
    );
    assert_eq!(keys.caret(&session, None), on(0, 1, 0, zero()));

    // What has no place in the music is passed over.
    keys.start(&session, &[part], None, 0);
    assert_eq!(keys.caret(&session, None), at(0, zero()));
}

#[test]
fn start_on_selected_bars_takes_the_first_bar_of_the_top_staff() {
    let font = font_or_skip!();
    let mut score = blank(vec![Clef::TREBLE, Clef::BASS], TimeSignature::new(4, 4), 4);
    // Bars of nothing but rest are drawn as one, which is selected as one.
    for measure in 0..4 {
        write(
            &mut score,
            0,
            measure,
            vec![note(Step::C, NoteValue::Whole)],
        );
    }
    let mut session = opened(score, font);
    let mut keys = started(&session);
    let bar = |staff: usize, measure: usize| BarAt {
        part: 0,
        staff,
        measure,
    };

    let range = BarRange {
        from: bar(1, 2),
        to: bar(0, 1),
        stack: false,
    };
    keys.start(&session, &[], Some(&range), 0);
    assert_eq!(keys.caret(&session, None), at(1, zero()));

    let lower = BarRange::one(bar(1, 3));
    keys.start(&session, &[], Some(&lower), 0);
    assert_eq!(keys.caret(&session, None), on(0, 1, 3, zero()));

    // The bar holding just the last entry is still taken from its start.
    keys.start(&session, &[], None, 0);
    let entered = quarter(&mut session, &mut keys);
    let range = BarRange::one(bar(0, 0));
    keys.start(&session, &entered, Some(&range), 0);
    assert_eq!(keys.caret(&session, None), at(0, zero()));
}

#[test]
fn the_caret_follows_a_click_entry_undo_and_redo() {
    let font = font_or_skip!();
    let mut session = opened(treble(4), font);
    let mut keys = started(&session);
    let caret = |keys: &KeyEntry, session: &Session| keys.caret(session, None);

    quarter(&mut session, &mut keys);
    assert_eq!(caret(&keys, &session), at(0, beats(1, 4)));
    // A click elsewhere takes the caret with it.
    let spot = Spot {
        part: 0,
        staff: 0,
        measure: 2,
        position: MIDDLE_POSITION,
        before: beats(1, 2),
        after: beats(1, 1),
        across: 0.0,
    };
    let click = session
        .entry(
            spot,
            None,
            note(Step::E, NoteValue::Quarter),
            EntryMode::Overwrite,
        )
        .expect("the entry should be taken");
    session.apply(click.commands).expect("a good batch");
    keys.entered(&session, &click.entered);
    assert_eq!(caret(&keys, &session), at(2, beats(3, 4)));

    for expected in [at(0, beats(1, 4)), at(0, zero())] {
        session.undo().expect("an entry to undo");
        keys.refresh(&session, 0);
        assert_eq!(caret(&keys, &session), expected);
    }
    for expected in [at(0, beats(1, 4)), at(2, beats(3, 4))] {
        session.redo().expect("an entry to redo");
        keys.refresh(&session, 0);
        assert_eq!(caret(&keys, &session), expected);
    }
}

#[test]
fn the_caret_stays_past_the_tied_pieces_of_a_chord_a_click_adds_to() {
    let mut score = treble(2);
    for bar in 0..2 {
        write(
            &mut score,
            0,
            bar,
            vec![note(Step::C, NoteValue::Quarter); 4],
        );
    }
    score.assign_ids();
    let mut session = opened(score, font_or_skip!());
    let mut keys = started(&session);
    keys.start(&session, &[picked(&session, 0, 0, 3)], None, 0);
    // A half on the last beat is split over the barline.
    let pieces = enter(
        &mut session,
        &mut keys,
        NoteValue::Half,
        None,
        EntryMode::Insert,
    );
    assert_eq!(pieces.len(), 2);
    let after = at(1, beats(1, 4));
    assert_eq!(keys.caret(&session, None), after);

    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let point = Point::new(
        bar.columns[3].x,
        staff.top + otofu_engrave::staffpos::offset(5),
    );
    let added = session.chording(0, point, None).expect("a free space");
    session.apply(added.commands).expect("the note is added");
    keys.entered(&session, &added.entered);
    assert_eq!(keys.caret(&session, None), after);

    let ties = session.score().parts[0].spanners.clone();
    tap(
        &mut session,
        &mut keys,
        72,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    );
    assert_eq!(session.score().parts[0].spanners, ties, "nothing is cut");
}

#[test]
fn the_caret_goes_back_when_the_last_entry_is_deleted() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    let first = quarter(&mut session, &mut keys);
    let second = quarter(&mut session, &mut keys);

    for (ids, onset) in [(second, beats(1, 4)), (first, zero())] {
        let commands = session.deletion(&ids).expect("something to delete");
        session.apply(commands).expect("a good batch");
        keys.refresh(&session, 0);
        assert_eq!(keys.caret(&session, None), at(0, onset));
    }
}

#[test]
fn the_caret_moves_with_a_dot_and_a_new_value() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    let entered = quarter(&mut session, &mut keys);

    let dot = session.dot_toggle(&entered, 1).expect("a chord to dot");
    session.apply(dot).expect("a good batch");
    assert_eq!(keys.caret(&session, None), at(0, beats(3, 8)));

    let half = session
        .revaluing(&entered, NoteValue::Half)
        .expect("room for a half");
    session.apply(half).expect("a good batch");
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));
}

#[test]
fn the_caret_stands_after_a_toggled_rest() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    quarter(&mut session, &mut keys);
    let second = quarter(&mut session, &mut keys);
    let toggle = |session: &mut Session, keys: &mut KeyEntry, id: Id| {
        let commands = session.rest_toggle(&[id]).expect("something to toggle");
        let changed = session.apply(commands).expect("a good batch");
        keys.entered(session, &changed.added);
    };

    toggle(&mut session, &mut keys, second[0]);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));

    // The half rest after them turns into a note that fills the bar.
    let rest = picked(&session, 0, 0, 2);
    toggle(&mut session, &mut keys, rest);
    assert_eq!(keys.caret(&session, None), at(1, zero()));

    session.undo().expect("a toggle to undo");
    keys.refresh(&session, 0);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));
    session.redo().expect("a toggle to redo");
    keys.refresh(&session, 0);
    assert_eq!(keys.caret(&session, None), at(1, zero()));
}

#[test]
fn the_caret_crosses_a_barline_and_stays_at_the_end_of_the_score() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    for _ in 0..4 {
        quarter(&mut session, &mut keys);
    }
    assert_eq!(keys.caret(&session, None), at(1, zero()));

    for _ in 0..4 {
        quarter(&mut session, &mut keys);
    }
    // There is no bar to cross into until something adds one.
    assert_eq!(keys.caret(&session, None), at(1, beats(1, 1)));
}

#[test]
fn a_full_pickup_bar_is_left_beside_a_resting_staff() {
    let font = font_or_skip!();
    let mut score = blank(vec![Clef::TREBLE, Clef::BASS], TimeSignature::new(4, 4), 2);
    write(&mut score, 0, 0, vec![rest_of(NoteValue::Quarter)]);
    let mut session = opened(score, font);
    let mut keys = started(&session);
    assert_eq!(keys.caret(&session, None), at(0, zero()));

    quarter(&mut session, &mut keys);
    assert_eq!(keys.caret(&session, None), at(1, zero()));
}

#[test]
fn a_free_bar_keeps_the_caret() {
    let font = font_or_skip!();
    let mut score = blank(vec![Clef::TREBLE], TimeSignature::Free, 2);
    write(&mut score, 0, 0, Vec::new());
    let mut session = opened(score, font);
    let mut keys = started(&session);

    for onset in [beats(1, 4), beats(1, 2)] {
        enter(
            &mut session,
            &mut keys,
            NoteValue::Quarter,
            None,
            EntryMode::Insert,
        );
        assert_eq!(keys.caret(&session, None), at(0, onset));
    }
}

#[test]
fn a_voice_change_inside_a_longer_note_moves_the_caret_to_its_start() {
    let font = font_or_skip!();
    let mut score = treble(1);
    write(
        &mut score,
        0,
        0,
        vec![note(Step::C, NoteValue::Half), rest_of(NoteValue::Half)],
    );
    let measure = &mut score.parts[0].staves[0].measures[0];
    let mut second = Voice::new(2);
    second.events = vec![
        note(Step::A, NoteValue::Eighth),
        rest_of(NoteValue::Eighth),
        rest_of(NoteValue::Quarter),
        rest_of(NoteValue::Half),
    ];
    measure.voices.push(second);
    score.assign_ids();
    let eighth = pick(&score.parts[0].staves[0].measures[0].voices[1].events[0]);
    let session = opened(score, font);
    let mut keys = started(&session);
    keys.entered(&session, &[eighth]);

    assert_eq!(keys.caret(&session, Some(2)), at(0, beats(1, 8)));
    assert_eq!(keys.caret(&session, Some(1)), at(0, zero()));
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    // A voice the bar has not got has nothing to be inside.
    assert_eq!(keys.caret(&session, Some(3)), at(0, beats(1, 8)));
}

#[test]
fn the_caret_moves_to_the_start_of_a_tuplet_rest_it_falls_in() {
    let font = font_or_skip!();
    let triplet = Duration::Written {
        value: NoteValue::Eighth,
        dots: 0,
        tuplet: Some(TupletRatio::new(3, 2)),
    };
    let mut score = treble(2);
    write(
        &mut score,
        0,
        0,
        vec![
            Event::Rest(Rest::new(triplet)),
            Event::Rest(Rest::new(triplet)),
            Event::Rest(Rest::new(triplet)),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ],
    );
    let mut second = Voice::new(2);
    second.events = vec![note(Step::A, NoteValue::Eighth)];
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let eighth = pick(&score.parts[0].staves[0].measures[0].voices[1].events[0]);
    let session = opened(score, font);
    let mut keys = started(&session);
    keys.entered(&session, &[eighth]);

    assert_eq!(keys.caret(&session, Some(1)), at(0, beats(1, 12)));
    assert_eq!(keys.caret(&session, Some(2)), at(0, beats(1, 8)));
}

/// Two staves of two bars: quarters C and D with a half rest above, half
/// notes below.
fn two_staves() -> Score {
    let mut score = blank(vec![Clef::TREBLE, Clef::BASS], TimeSignature::new(4, 4), 2);
    for measure in 0..2 {
        write(
            &mut score,
            0,
            measure,
            vec![
                note(Step::C, NoteValue::Quarter),
                note(Step::D, NoteValue::Quarter),
                rest_of(NoteValue::Half),
            ],
        );
        write(
            &mut score,
            1,
            measure,
            vec![
                note(Step::G, NoteValue::Half),
                note(Step::A, NoteValue::Half),
            ],
        );
    }
    score
}

#[test]
fn each_arrow_from_a_selection_takes_the_caret_to_what_it_selects() {
    let font = font_or_skip!();
    let session = opened(two_staves(), font);
    let upper = |measure, index| picked(&session, 0, measure, index);
    let lower = |measure, index| picked(&session, 1, measure, index);
    let mut keys = started(&session);

    for (from, toward, to, caret) in [
        (upper(0, 1), Toward::Next, upper(0, 2), at(0, beats(1, 2))),
        (upper(0, 1), Toward::Previous, upper(0, 0), at(0, zero())),
        (upper(0, 1), Toward::NextMeasure, upper(1, 0), at(1, zero())),
        (
            upper(1, 1),
            Toward::PreviousMeasure,
            upper(0, 0),
            at(0, zero()),
        ),
        (upper(1, 1), Toward::Down, lower(1, 0), on(0, 1, 1, zero())),
        (lower(1, 1), Toward::Up, upper(1, 2), at(1, beats(1, 2))),
    ] {
        // An entry made before the arrow must not outrank where it goes.
        keys.entered(&session, &[upper(1, 0)]);
        assert_eq!(
            keys.step(&session, Some(from), toward, None),
            Some(to),
            "{toward:?}"
        );
        assert_eq!(keys.caret(&session, None), caret, "{toward:?}");
    }

    // With nowhere to go, the selection and the caret stay.
    for toward in [Toward::Previous, Toward::PreviousMeasure, Toward::Up] {
        assert_eq!(
            keys.step(&session, Some(upper(0, 0)), toward, None),
            None,
            "{toward:?}"
        );
        assert_eq!(keys.caret(&session, None), at(1, beats(1, 2)), "{toward:?}");
    }
}

#[test]
fn each_arrow_with_nothing_selected_starts_from_the_caret() {
    let font = font_or_skip!();
    let session = opened(two_staves(), font);
    let upper = |measure, index| picked(&session, 0, measure, index);
    let lower = |measure, index| picked(&session, 1, measure, index);
    let mut keys = KeyEntry::default();

    // The caret stands on the second bar's D.
    for (toward, to) in [
        (Toward::Next, upper(1, 2)),
        (Toward::Previous, upper(1, 0)),
        (Toward::PreviousMeasure, upper(0, 0)),
        (Toward::Down, lower(1, 0)),
    ] {
        keys.start(&session, &[upper(1, 1)], None, 0);
        assert_eq!(
            keys.step(&session, None, toward, None),
            Some(to),
            "{toward:?}"
        );
    }
    keys.start(&session, &[upper(0, 1)], None, 0);
    assert_eq!(
        keys.step(&session, None, Toward::NextMeasure, None),
        Some(upper(1, 0))
    );
    keys.start(&session, &[lower(0, 1)], None, 0);
    assert_eq!(
        keys.step(&session, None, Toward::Up, None),
        Some(upper(0, 2))
    );

    // A voice the bar has not got steps through the bar's first.
    keys.start(&session, &[upper(0, 1)], None, 0);
    assert_eq!(
        keys.step(&session, None, Toward::Previous, Some(2)),
        Some(upper(0, 0))
    );
}

#[test]
fn right_at_the_end_puts_the_caret_after_the_last_event() {
    let font = font_or_skip!();
    let mut score = treble(1);
    write(
        &mut score,
        0,
        0,
        vec![
            note(Step::C, NoteValue::Half),
            note(Step::D, NoteValue::Half),
        ],
    );
    let session = opened(score, font);
    let first = picked(&session, 0, 0, 0);
    let last = picked(&session, 0, 0, 1);
    let mut keys = KeyEntry::default();
    keys.start(&session, &[first], None, 0);

    assert_eq!(keys.step(&session, None, Toward::Next, None), Some(last));
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));
    assert_eq!(keys.step(&session, Some(last), Toward::Next, None), None);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 1)));

    // Left from there goes back onto the last note, not over it.
    assert_eq!(
        keys.step(&session, None, Toward::Previous, None),
        Some(last)
    );
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));

    // The caret after the first note stands on the last, which has nothing
    // to its right.
    keys.entered(&session, &[first]);
    assert_eq!(keys.step(&session, None, Toward::Next, None), None);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 1)));
}

#[test]
fn arrow_onto_a_grace_puts_the_caret_at_its_note() {
    let font = font_or_skip!();
    let mut score = treble(1);
    let mut graced = note(Step::D, NoteValue::Quarter);
    if let Event::Chord(chord) = &mut graced {
        for step in [Step::F, Step::E] {
            chord
                .graces
                .push(Grace::single(Pitch::new(step, 0, 4), NoteValue::Eighth));
        }
    }
    write(
        &mut score,
        0,
        0,
        vec![
            note(Step::C, NoteValue::Quarter),
            graced,
            rest_of(NoteValue::Half),
        ],
    );
    let session = opened(score, font);
    let c = picked(&session, 0, 0, 0);
    let d = picked(&session, 0, 0, 1);
    let Event::Chord(chord) = &events(&session, 0, 0)[1] else {
        panic!("the second event is a chord")
    };
    let [first, second] = [0, 1].map(|grace| chord.graces[grace].notes[0].id);
    let mut keys = started(&session);

    for (from, toward, to, caret) in [
        (c, Toward::Next, first, beats(1, 4)),
        (first, Toward::Next, second, beats(1, 4)),
        (second, Toward::Next, d, beats(1, 4)),
        (d, Toward::Previous, second, beats(1, 4)),
        (first, Toward::Previous, c, zero()),
    ] {
        assert_eq!(keys.step(&session, Some(from), toward, None), Some(to));
        assert_eq!(keys.caret(&session, None), at(0, caret), "{toward:?}");
    }
}

/// Two parts of one treble staff and two bars of rest each.
fn two_parts() -> Score {
    let part = |source: &str| {
        let measures = (1..=2)
            .map(|number| {
                let mut measure = Measure::new(number);
                let mut voice = Voice::new(1);
                voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
                measure.voices.push(voice);
                measure
            })
            .collect();
        Part {
            source_id: source.into(),
            staves: vec![Staff::new(measures)],
            ..Part::default()
        }
    };
    let mut score = Score {
        parts: vec![part("P1"), part("P2")],
        ..Score::default()
    };
    score.assign_ids();
    score
}

#[test]
fn a_part_view_keeps_the_caret_of_its_part_and_moves_any_other() {
    let font = font_or_skip!();
    let score = two_parts();
    let (first, second) = (score.parts[0].id, score.parts[1].id);
    let rest = score.parts[1].staves[0].measures[1].voices[0].events[0].id();
    let mut session = opened(score, font);
    let mut keys = KeyEntry::default();
    keys.start(&session, &[rest], None, 0);
    assert_eq!(keys.caret(&session, None), on(1, 0, 1, zero()));

    session.set_view(View::Part(second)).expect("a part");
    keys.refresh(&session, 0);
    assert_eq!(keys.caret(&session, None), on(1, 0, 1, zero()));

    session.set_view(View::Part(first)).expect("a part");
    keys.refresh(&session, 0);
    assert_eq!(keys.caret(&session, None), at(0, zero()));
}

#[test]
fn an_undone_bar_sends_the_caret_to_the_top_of_the_page() {
    let font = font_or_skip!();
    let mut score = treble(1);
    write(&mut score, 0, 0, vec![note(Step::C, NoteValue::Whole)]);
    let mut session = opened(score, font);
    let append = session
        .entry_at(
            at(0, beats(1, 1)).unwrap(),
            None,
            note(Step::D, NoteValue::Quarter),
            EntryMode::Insert,
        )
        .expect("a bar is appended");
    session.apply(append.commands).expect("a good batch");
    let mut keys = KeyEntry::default();
    keys.start(&session, &append.entered, None, 0);
    assert_eq!(keys.caret(&session, None), at(1, zero()));

    session.undo().expect("an entry to undo");
    assert_eq!(keys.caret(&session, None), None);
    keys.refresh(&session, 0);
    assert_eq!(keys.caret(&session, None), at(0, zero()));
}

#[test]
fn caret_line_is_as_high_as_its_own_staff() {
    let font = font_or_skip!();
    let session = opened(two_staves(), font);
    let system = &session.layout().pages[0].systems[0];

    for (staff, drawn) in system.staves.iter().enumerate() {
        for (measure, onset) in [(0, zero()), (1, beats(3, 8)), (1, beats(1, 1))] {
            let caret = on(0, staff, measure, onset).unwrap();
            let line = session.caret_line(&caret).expect("drawn");
            let head = session.playhead(measure, onset).expect("drawn");

            assert_eq!((line.page, line.x), (head.page, head.x));
            assert_eq!((line.top, line.bottom), (drawn.top, drawn.top + 4.0));
        }
    }

    // The end of the last bar is at its right, past its last note.
    let bar = system.staves[0].measures.last().expect("a bar");
    let onset = |onset| session.caret_line(&on(0, 0, bar.index, onset).unwrap());
    let end = onset(beats(1, 1)).expect("drawn").x;
    assert!(end > onset(beats(3, 4)).expect("drawn").x && end <= bar.right);
}

#[test]
fn caret_line_crosses_a_gathered_rest_and_is_none_for_a_hidden_part() {
    let font = font_or_skip!();
    let score = two_parts();
    let (first, bars) = (score.parts[0].id, 2);
    let mut session = opened(score, font);
    session.set_view(View::Part(first)).expect("a part");
    let drawn = &session.layout().pages[0].systems[0].staves[0].measures;
    assert_eq!(drawn.len(), 1, "premise: the {bars} bars are one rest");
    let (left, right) = (drawn[0].left, drawn[0].right);

    let line = session
        .caret_line(&on(0, 0, 1, zero()).unwrap())
        .expect("drawn");

    assert!(left < line.x && line.x < right);
    assert_eq!(session.caret_line(&on(1, 0, 0, zero()).unwrap()), None);
}

fn with(value: NoteValue, mode: EntryMode) -> With {
    With {
        value,
        voice: None,
        mode,
    }
}

fn down(session: &mut Session, keys: &mut KeyEntry, key: u8, with: With) -> Pressed {
    keys.key(session, KeyEvent::Down(key), true, with)
        .expect("a good batch")
}

/// Presses a key and lets it go, so that the next press does not join it.
fn tap(session: &mut Session, keys: &mut KeyEntry, key: u8, with: With) -> Pressed {
    let pressed = down(session, keys, key, with);
    keys.key(session, KeyEvent::Up(key), true, with)
        .expect("a release edits nothing");
    pressed
}

fn entered(pressed: Pressed) -> KeyedEntry {
    match pressed {
        Pressed::Entered(entry) => entry,
        other => panic!("not entered: {other:?}"),
    }
}

/// The pitches of a bar's first voice, `None` for a rest.
fn pitches(session: &Session, part: usize, measure: usize) -> Vec<Option<Pitch>> {
    session.score().parts[part].staves[0].measures[measure].voices[0]
        .events
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.notes[0].pitch(),
            Event::Rest(_) => None,
        })
        .collect()
}

fn natural(step: Step, octave: i8) -> Option<Pitch> {
    Some(Pitch::new(step, 0, octave))
}

/// A one-part score of four-four bars under a signature and a transposition.
fn keyed_score(fifths: i8, transpose: Option<Transpose>) -> Score {
    let mut score = treble(4);
    score.parts[0].staves[0].measures[0].attributes.key = Some(Key::Fifths(fifths));
    score.parts[0].transpose = transpose;
    score
}

#[test]
fn pressing_eighths_runs_over_barlines_and_adds_a_bar_at_the_end() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    let eighth = with(NoteValue::Eighth, EntryMode::Overwrite);

    for index in 0..17 {
        let entry = entered(tap(&mut session, &mut keys, 72, eighth));

        assert_eq!(entry.onset, beats(index % 8, 8), "key {index}");
        let bar = index as usize / 8;
        let note = picked(&session, 0, bar, index as usize % 8);
        assert_eq!(entry.entered, [note], "key {index}");
        assert_eq!(entry.heard, [note], "key {index}");
        assert_eq!(entry.changed.pages, session.page_count());
    }

    let score = session.score();
    assert_eq!(score.parts[0].staves[0].measures.len(), 3);
    for bar in 0..2 {
        assert_eq!(pitches(&session, 0, bar), [natural(Step::C, 5); 8]);
    }
    assert_eq!(pitches(&session, 0, 2)[0], natural(Step::C, 5));
    assert_eq!(keys.caret(&session, None), at(2, beats(1, 8)));
}

#[test]
fn pressing_a_quarter_after_an_eighth_starts_it_there_in_both_modes() {
    for mode in [EntryMode::Overwrite, EntryMode::Insert] {
        let font = font_or_skip!();
        let mut session = opened(treble(1), font);
        let mut keys = started(&session);
        tap(&mut session, &mut keys, 60, with(NoteValue::Eighth, mode));

        let second = entered(tap(
            &mut session,
            &mut keys,
            62,
            with(NoteValue::Quarter, mode),
        ));

        assert_eq!(second.onset, beats(1, 8), "{mode:?}");
        assert_eq!(
            pitches(&session, 0, 0)[..2],
            [natural(Step::C, 4), natural(Step::D, 4)],
            "{mode:?}"
        );
        assert_eq!(keys.caret(&session, None), at(0, beats(3, 8)), "{mode:?}");
    }
}

#[test]
fn pressing_across_a_barline_ties_in_insert_and_is_refused_in_overwrite() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    for _ in 0..7 {
        tap(
            &mut session,
            &mut keys,
            60,
            with(NoteValue::Eighth, EntryMode::Overwrite),
        );
    }
    let before = session.score().clone();
    let revision = session.revision();

    let refused = tap(
        &mut session,
        &mut keys,
        62,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    );

    assert_eq!(refused, Pressed::Refused);
    assert_eq!(session.score(), &before);
    assert_eq!(session.revision(), revision);
    assert_eq!(keys.caret(&session, None), at(0, beats(7, 8)));

    let tied = entered(tap(
        &mut session,
        &mut keys,
        62,
        with(NoteValue::Quarter, EntryMode::Insert),
    ));

    let pieces = [picked(&session, 0, 0, 7), picked(&session, 0, 1, 0)];
    assert_eq!(tied.onset, beats(7, 8));
    assert_eq!(tied.entered, pieces);
    assert_eq!(tied.heard, pieces[..1]);
    assert!(session.score().parts[0].spanners.iter().any(|spanner| {
        spanner.kind == SpannerKind::Tie && [spanner.from, spanner.to] == pieces
    }));
    assert_eq!(pitches(&session, 0, 1)[0], natural(Step::D, 4));
    assert_eq!(keys.caret(&session, None), at(1, beats(1, 8)));
}

#[test]
fn pressing_makes_one_undo_step_for_each_key() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    let empty = session.score().clone();
    let half = with(NoteValue::Half, EntryMode::Insert);
    tap(
        &mut session,
        &mut keys,
        60,
        with(NoteValue::Quarter, EntryMode::Insert),
    );
    let one = session.score().clone();
    tap(&mut session, &mut keys, 62, half);
    let two = session.score().clone();
    // Over the barline: two pieces and a tie, still one step.
    tap(&mut session, &mut keys, 64, half);

    for expected in [two, one, empty] {
        session.undo().expect("a key to undo");
        assert_eq!(session.score(), &expected);
    }
    assert!(!session.can_undo());
}

#[test]
fn pressing_without_accept_or_a_caret_changes_nothing() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let quarter = with(NoteValue::Quarter, EntryMode::Overwrite);

    let mut unstarted = KeyEntry::default();
    assert_eq!(
        down(&mut session, &mut unstarted, 60, quarter),
        Pressed::Ignored
    );

    let mut keys = started(&session);
    for event in [KeyEvent::Down(60), KeyEvent::Up(60)] {
        let pressed = keys.key(&mut session, event, false, quarter);
        assert_eq!(pressed.expect("nothing to fail"), Pressed::Ignored);
    }
    assert_eq!(session.revision(), 0);
    assert_eq!(keys.caret(&session, None), at(0, zero()));
}

#[test]
fn pressing_spells_a_key_by_the_signature() {
    for (fifths, key, step, alter, octave) in [
        (2, 61, Step::C, 1, 4),   // D major
        (-1, 61, Step::C, 1, 4),  // D minor
        (0, 61, Step::C, 1, 4),   // C major
        (-2, 61, Step::D, -1, 4), // B flat major
        (0, 63, Step::E, -1, 4),
        (1, 63, Step::D, 1, 4),  // E minor
        (-2, 66, Step::F, 1, 4), // G minor
        (6, 65, Step::E, 1, 4),  // F sharp major
        // A white key the signature has no note for is its natural.
        (-1, 71, Step::B, 0, 4),
        // The written octave is the letter's, not the key's.
        (7, 60, Step::B, 1, 3),
        (-7, 71, Step::C, -1, 5),
    ] {
        let font = font_or_skip!();
        let mut session = opened(keyed_score(fifths, None), font);
        let mut keys = started(&session);

        entered(tap(
            &mut session,
            &mut keys,
            key,
            with(NoteValue::Quarter, EntryMode::Overwrite),
        ));

        assert_eq!(
            pitches(&session, 0, 0)[0],
            Some(Pitch::new(step, alter, octave)),
            "key {key} under {fifths} fifths"
        );
    }
}

#[test]
fn pressing_in_a_transposing_part_writes_what_sounds_the_key() {
    let clarinet = Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    };
    let octave_lower = Transpose {
        chromatic: 0,
        diatonic: 0,
        octave_change: -1,
    };
    for (transpose, middle_c) in [
        (clarinet, natural(Step::D, 4)),
        (octave_lower, natural(Step::C, 5)),
    ] {
        let font = font_or_skip!();
        let mut session = opened(keyed_score(0, Some(transpose)), font);
        let mut keys = started(&session);
        let quarter = with(NoteValue::Quarter, EntryMode::Overwrite);

        for key in 60..72 {
            entered(tap(&mut session, &mut keys, key, quarter));
        }

        let part = &session.score().parts[0];
        let written: Vec<Pitch> = (0..3)
            .flat_map(|bar| pitches(&session, 0, bar))
            .map(|pitch| pitch.expect("a note"))
            .collect();
        assert_eq!(Some(written[0]), middle_c);
        let sounded: Vec<i32> = written
            .iter()
            .map(|&pitch| Transpose::sounding_quarters(part.transpose, pitch).div_euclid(2))
            .collect();
        assert_eq!(sounded, (60..72).collect::<Vec<i32>>(), "{transpose:?}");
    }
}

#[test]
fn a_key_after_a_switch_is_written_for_it() {
    let font = font_or_skip!();
    let clarinet = Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    };
    let mut score = keyed_score(0, Some(clarinet));
    let measures = &mut score.parts[0].staves[0].measures;
    // To an instrument at concert pitch from the second bar, and from the last
    // to one that sounds an octave lower.
    measures[1].attributes.switch = Some(InstrumentSwitch::default());
    measures[3].attributes.switch = Some(InstrumentSwitch {
        transpose: Some(Transpose {
            octave_change: -1,
            ..Transpose::default()
        }),
        ..InstrumentSwitch::default()
    });
    let mut session = opened(score, font);
    let mut keys = started(&session);
    let whole = with(NoteValue::Whole, EntryMode::Overwrite);

    for _ in 0..4 {
        entered(tap(&mut session, &mut keys, 60, whole));
    }

    let written: Vec<Option<Pitch>> = (0..4).flat_map(|bar| pitches(&session, 0, bar)).collect();
    assert_eq!(
        written,
        [
            natural(Step::D, 4),
            natural(Step::C, 4),
            natural(Step::C, 4),
            natural(Step::C, 5),
        ]
    );
}

#[test]
fn pressing_past_the_written_range_is_refused() {
    let font = font_or_skip!();
    let clarinet = Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    };
    let mut session = opened(keyed_score(0, Some(clarinet)), font);
    let mut keys = started(&session);

    let pressed = tap(
        &mut session,
        &mut keys,
        127,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    );

    assert_eq!(pressed, Pressed::Refused);
    assert_eq!(session.revision(), 0);
}

#[test]
fn pressing_enters_in_the_voice_asked_for() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let second = With {
        voice: Some(2),
        ..with(NoteValue::Quarter, EntryMode::Overwrite)
    };

    entered(tap(&mut session, &mut keys, 60, second));

    let voices = &session.score().parts[0].staves[0].measures[0].voices;
    let added = voices.iter().find(|voice| voice.number == 2);
    assert!(matches!(
        added.expect("a second voice").events[0],
        Event::Chord(_)
    ));
}

#[test]
fn pressing_in_a_part_view_writes_the_shown_part() {
    let font = font_or_skip!();
    let score = two_parts();
    let second = score.parts[1].id;
    let mut session = opened(score, font);
    session.set_view(View::Part(second)).expect("a part");
    let mut keys = started(&session);

    entered(tap(
        &mut session,
        &mut keys,
        60,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    ));

    assert_eq!(pitches(&session, 1, 0)[0], natural(Step::C, 4));
    assert_eq!(pitches(&session, 0, 0), [None]);
}

const F: u8 = 65;
const F_SHARP: u8 = 66;

/// The signs printed in a bar of the first voice, `None` for a rest too.
fn signs(session: &Session, measure: usize) -> Vec<Option<Accidental>> {
    events(session, 0, measure)
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.notes[0].accidental,
            Event::Rest(_) => None,
        })
        .collect()
}

/// A quarter rest, an F natural with `accidental` printed, and a half rest.
fn f_on_the_second_beat(accidental: Option<Accidental>) -> Score {
    let mut f = Chord::single(Pitch::new(Step::F, 0, 4), Duration::new(NoteValue::Quarter));
    f.notes[0].accidental = accidental;
    let mut score = treble(2);
    write(
        &mut score,
        0,
        0,
        vec![
            rest_of(NoteValue::Quarter),
            Event::Chord(f),
            rest_of(NoteValue::Half),
        ],
    );
    score
}

#[test]
fn signs_are_printed_where_a_note_would_be_misread() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    let quarter = with(NoteValue::Quarter, EntryMode::Overwrite);

    for key in [F_SHARP, F_SHARP, F, F] {
        entered(tap(&mut session, &mut keys, key, quarter));
    }
    // The barline puts the signature back in force.
    for key in [F, F_SHARP] {
        entered(tap(&mut session, &mut keys, key, quarter));
    }

    assert_eq!(
        signs(&session, 0),
        [
            Some(Accidental::Sharp),
            None,
            Some(Accidental::Natural),
            None
        ]
    );
    assert_eq!(signs(&session, 1)[..2], [None, Some(Accidental::Sharp)]);
}

#[test]
fn signs_follow_the_signature_of_an_earlier_bar_into_an_appended_one() {
    let font = font_or_skip!();
    // G major, stated in the first bar alone.
    let mut score = keyed_score(1, None);
    score.parts[0].staves[0].measures.truncate(1);
    let mut session = opened(score, font);
    let mut keys = started(&session);
    tap(
        &mut session,
        &mut keys,
        F_SHARP,
        with(NoteValue::Whole, EntryMode::Overwrite),
    );
    let half = with(NoteValue::Half, EntryMode::Overwrite);

    tap(&mut session, &mut keys, F, half);
    tap(&mut session, &mut keys, F_SHARP, half);

    assert_eq!(signs(&session, 0), [None]);
    assert_eq!(
        signs(&session, 1),
        [Some(Accidental::Natural), Some(Accidental::Sharp)]
    );
}

#[test]
fn signs_are_added_to_a_later_note_and_undone_with_the_entry() {
    let font = font_or_skip!();
    let mut session = opened(f_on_the_second_beat(None), font);
    let mut keys = started(&session);
    let before = session.score().clone();

    entered(tap(
        &mut session,
        &mut keys,
        F_SHARP,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    ));

    assert_eq!(
        signs(&session, 0)[..2],
        [Some(Accidental::Sharp), Some(Accidental::Natural)]
    );
    session.undo().expect("a key to undo");
    assert_eq!(session.score(), &before);
    assert!(!session.can_undo());
}

#[test]
fn signs_a_tied_piece_in_the_next_bar_prints_none() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    for _ in 0..3 {
        tap(
            &mut session,
            &mut keys,
            60,
            with(NoteValue::Quarter, EntryMode::Insert),
        );
    }

    let tied = entered(tap(
        &mut session,
        &mut keys,
        F_SHARP,
        with(NoteValue::Half, EntryMode::Insert),
    ));

    assert_eq!(tied.entered.len(), 2);
    assert_eq!(signs(&session, 0)[3], Some(Accidental::Sharp));
    assert_eq!(signs(&session, 1)[0], None);

    // Written over, the second piece loses the tie that excused it.
    let mut keys = KeyEntry::default();
    keys.start(&session, &tied.entered[1..], None, 0);
    entered(tap(
        &mut session,
        &mut keys,
        F_SHARP,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    ));
    assert!(session.score().parts[0].spanners.is_empty());
    assert_eq!(signs(&session, 1)[0], Some(Accidental::Sharp));
}

#[test]
fn signs_already_there_stay() {
    let font = font_or_skip!();
    // A reminder the usual rule would not print.
    let score = f_on_the_second_beat(Some(Accidental::Natural));
    let mut session = opened(score, font);
    let mut keys = started(&session);

    // An E flat leaves the F as it reads, and prints its own sign.
    entered(tap(
        &mut session,
        &mut keys,
        63,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    ));

    assert_eq!(
        signs(&session, 0)[..2],
        [Some(Accidental::Flat), Some(Accidental::Natural)]
    );
}

/// Presses a key and keeps it down.
fn hold(session: &mut Session, keys: &mut KeyEntry, key: u8) -> Pressed {
    down(
        session,
        keys,
        key,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    )
}

fn lift(session: &mut Session, keys: &mut KeyEntry, key: u8) {
    keys.key(
        session,
        KeyEvent::Up(key),
        true,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    )
    .expect("a release edits nothing");
}

/// Every note of each event of a bar of the first voice, a rest as none.
fn chords(session: &Session, measure: usize) -> Vec<Vec<Option<Pitch>>> {
    events(session, 0, measure)
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.notes.iter().map(|note| note.pitch()).collect(),
            Event::Rest(_) => Vec::new(),
        })
        .collect()
}

/// The ids of the notes of an event of the first voice.
fn note_ids(session: &Session, measure: usize, index: usize) -> Vec<Id> {
    match &events(session, 0, measure)[index] {
        Event::Chord(chord) => chord.notes.iter().map(|note| note.id).collect(),
        Event::Rest(_) => Vec::new(),
    }
}

#[test]
fn chord_of_held_keys_is_written_low_to_high_at_one_place() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);

    for (key, place) in [(64, 0), (60, 0), (67, 2)] {
        let entry = entered(hold(&mut session, &mut keys, key));

        assert_eq!(entry.onset, zero(), "key {key}");
        assert_eq!(entry.entered, note_ids(&session, 0, 0), "key {key}");
        assert_eq!(entry.heard, [entry.entered[place]], "key {key}");
        assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
    }

    assert_eq!(
        chords(&session, 0)[0],
        [
            natural(Step::C, 4),
            natural(Step::E, 4),
            natural(Step::G, 4)
        ]
    );
}

#[test]
fn chord_takes_keys_until_all_of_them_are_lifted() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    for key in [60, 64, 67] {
        hold(&mut session, &mut keys, key);
    }
    lift(&mut session, &mut keys, 60);
    lift(&mut session, &mut keys, 64);

    hold(&mut session, &mut keys, 72);
    assert_eq!(chords(&session, 0)[0].len(), 4);

    lift(&mut session, &mut keys, 67);
    lift(&mut session, &mut keys, 72);
    let next = entered(hold(&mut session, &mut keys, 62));

    assert_eq!(next.onset, beats(1, 4));
    assert_eq!(chords(&session, 0)[1], [natural(Step::D, 4)]);
}

#[test]
fn chord_ignores_a_key_it_has_and_counts_it_as_held() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    hold(&mut session, &mut keys, 60);
    hold(&mut session, &mut keys, 64);
    let revision = session.revision();

    assert_eq!(hold(&mut session, &mut keys, 60), Pressed::Ignored);
    lift(&mut session, &mut keys, 60);
    assert_eq!(hold(&mut session, &mut keys, 60), Pressed::Ignored);
    assert_eq!(session.revision(), revision);

    // The key that added nothing is the only one still down.
    lift(&mut session, &mut keys, 64);
    hold(&mut session, &mut keys, 67);
    assert_eq!(chords(&session, 0)[0].len(), 3);
}

#[test]
fn chord_tied_over_a_barline_takes_the_note_and_its_tie_in_each_piece() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    for _ in 0..3 {
        tap(
            &mut session,
            &mut keys,
            60,
            with(NoteValue::Quarter, EntryMode::Insert),
        );
    }
    let half = with(NoteValue::Half, EntryMode::Insert);
    down(&mut session, &mut keys, 60, half);
    let before = session.score().clone();

    let joined = entered(down(&mut session, &mut keys, F_SHARP, half));

    let pieces = [note_ids(&session, 0, 3), note_ids(&session, 1, 0)];
    assert_eq!(joined.entered, pieces.concat());
    assert_eq!(joined.heard, [pieces[0][1]]);
    assert_eq!(joined.onset, beats(3, 4));
    assert_eq!(keys.caret(&session, None), at(1, beats(1, 4)));
    let ties: Vec<[Id; 2]> = session.score().parts[0]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Tie)
        .map(|spanner| [spanner.from, spanner.to])
        .collect();
    assert_eq!(ties.len(), 2);
    assert!(ties.contains(&[pieces[0][1], pieces[1][1]]));
    let sign = |id| session.score().note(id).expect("a note").accidental;
    assert_eq!(sign(pieces[0][1]), Some(Accidental::Sharp));
    assert_eq!(sign(pieces[1][1]), None);

    session.undo().expect("a join to undo");
    assert_eq!(session.score(), &before);
}

#[test]
fn chord_joined_after_a_rest_came_between_its_pieces_gets_no_tie() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    for _ in 0..3 {
        tap(
            &mut session,
            &mut keys,
            60,
            with(NoteValue::Quarter, EntryMode::Insert),
        );
    }
    let half = with(NoteValue::Half, EntryMode::Insert);
    down(&mut session, &mut keys, 60, half);
    // With the key still down, the first piece is made shorter.
    let first = note_ids(&session, 0, 3);
    let shorter = session
        .revaluing(&first, NoteValue::Eighth)
        .expect("a shorter value fits");
    session.apply(shorter).expect("the batch applies");

    entered(down(&mut session, &mut keys, F_SHARP, half));

    let spanners = &session.score().parts[0].spanners;
    assert!(spanners.iter().all(|line| line.kind != SpannerKind::Tie));
}

#[test]
fn chord_is_written_under_the_signature_of_its_own_bar() {
    let font = font_or_skip!();
    let mut score = treble(2);
    // B flat major from the second bar, where the caret already stands.
    score.parts[0].staves[0].measures[1].attributes.key = Some(Key::Fifths(-2));
    let mut session = opened(score, font);
    let mut keys = started(&session);
    for _ in 0..3 {
        tap(
            &mut session,
            &mut keys,
            60,
            with(NoteValue::Quarter, EntryMode::Overwrite),
        );
    }
    hold(&mut session, &mut keys, 64);
    assert_eq!(keys.caret(&session, None), at(1, zero()));

    hold(&mut session, &mut keys, 61);

    assert_eq!(
        chords(&session, 0)[3],
        [Some(Pitch::new(Step::C, 1, 4)), natural(Step::E, 4)]
    );
}

#[test]
fn chord_is_not_joined_after_its_undo() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    hold(&mut session, &mut keys, 60);
    session.undo().expect("a key to undo");

    let next = entered(hold(&mut session, &mut keys, 64));

    assert_eq!(next.onset, zero());
    assert_eq!(chords(&session, 0)[0], [natural(Step::E, 4)]);

    // The new event is the chord a further key joins.
    hold(&mut session, &mut keys, 67);
    assert_eq!(chords(&session, 0)[0].len(), 2);
}

#[test]
fn chord_is_closed_by_a_click_an_arrow_and_release_all() {
    type Close = fn(&mut Session, &mut KeyEntry);
    let click: Close = |session, keys| {
        quarter(session, keys);
    };
    // Left from the first note goes nowhere, so the caret stays.
    let arrow: Close = |session, keys| {
        let first = picked(session, 0, 0, 0);
        keys.step(session, Some(first), Toward::Previous, None);
    };
    let release: Close = |_, keys| keys.release_all();

    for (name, close) in [("click", click), ("arrow", arrow), ("release", release)] {
        let font = font_or_skip!();
        let mut session = opened(treble(1), font);
        let mut keys = started(&session);
        hold(&mut session, &mut keys, 60);
        close(&mut session, &mut keys);

        entered(hold(&mut session, &mut keys, 64));

        let bar = chords(&session, 0);
        assert_eq!(bar[0], [natural(Step::C, 4)], "{name}");
        assert!(bar.iter().all(|notes| notes.len() <= 1), "{name}");
    }
}

#[test]
fn chord_does_not_count_a_refused_key_as_held() {
    let font = font_or_skip!();
    let clarinet = Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    };
    let mut session = opened(keyed_score(0, Some(clarinet)), font);
    let mut keys = started(&session);
    hold(&mut session, &mut keys, 60);

    assert_eq!(hold(&mut session, &mut keys, 127), Pressed::Refused);
    lift(&mut session, &mut keys, 60);
    hold(&mut session, &mut keys, 64);

    assert_eq!(chords(&session, 0)[0].len(), 1);
    assert_eq!(chords(&session, 0)[1].len(), 1);
}

#[test]
fn chord_makes_one_undo_step_for_each_key() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let mut steps = vec![session.score().clone()];
    for key in [60, 64, 67] {
        hold(&mut session, &mut keys, key);
        steps.push(session.score().clone());
    }
    steps.pop();

    while let Some(expected) = steps.pop() {
        session.undo().expect("a key to undo");
        assert_eq!(session.score(), &expected);
    }
    assert!(!session.can_undo());
}

fn drums() -> Score {
    blank(vec![Clef::PERCUSSION], TimeSignature::new(4, 4), 2)
}

fn struck(display: (Step, i8), sound: u8) -> NotePlacement {
    NotePlacement::Unpitched {
        display: Some(display),
        sound: Some(sound),
    }
}

/// The place and head of every note of an event.
fn drawn(event: &Event) -> Vec<(NotePlacement, NoteheadShape)> {
    match event {
        Event::Chord(chord) => chord
            .notes
            .iter()
            .map(|note| (note.placement, note.head))
            .collect(),
        Event::Rest(_) => Vec::new(),
    }
}

#[test]
fn drum_goes_where_the_table_puts_it() {
    let font = font_or_skip!();
    let mut session = opened(drums(), font);
    let mut keys = started(&session);
    let quarter = with(NoteValue::Quarter, EntryMode::Overwrite);

    entered(tap(&mut session, &mut keys, 38, quarter));

    assert_eq!(
        drawn(&events(&session, 0, 0)[0]),
        [(struck((Step::C, 5), 38), NoteheadShape::Normal)]
    );
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
}

#[test]
fn drum_goes_where_the_part_already_writes_it() {
    let font = font_or_skip!();
    let mut score = drums();
    let place = struck((Step::A, 4), 38);
    let mut snare = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Whole));
    snare.notes = vec![Note::placed(place)];
    snare.notes[0].head = NoteheadShape::Diamond;
    write(&mut score, 0, 1, vec![Event::Chord(snare)]);
    let mut session = opened(score, font);
    let mut keys = started(&session);

    entered(tap(
        &mut session,
        &mut keys,
        38,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    ));

    assert_eq!(
        drawn(&events(&session, 0, 0)[0]),
        [(place, NoteheadShape::Diamond)]
    );
}

#[test]
fn drum_keys_held_together_make_a_chord() {
    let font = font_or_skip!();
    let mut session = opened(drums(), font);
    let mut keys = started(&session);
    let quarter = with(NoteValue::Quarter, EntryMode::Overwrite);

    entered(down(&mut session, &mut keys, 42, quarter));
    entered(down(&mut session, &mut keys, 36, quarter));
    // The other bass drum is written just as the one already there.
    assert_eq!(down(&mut session, &mut keys, 35, quarter), Pressed::Ignored);

    assert_eq!(
        drawn(&events(&session, 0, 0)[0]),
        [
            (struck((Step::F, 4), 36), NoteheadShape::Normal),
            (struck((Step::G, 5), 42), NoteheadShape::X),
        ]
    );
}

#[test]
fn drum_key_no_instrument_has_is_refused() {
    let font = font_or_skip!();
    let mut session = opened(drums(), font);
    let mut keys = started(&session);

    let pressed = tap(
        &mut session,
        &mut keys,
        20,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    );

    assert_eq!(pressed, Pressed::Refused);
    assert_eq!(session.revision(), 0);
    assert_eq!(keys.caret(&session, None), at(0, zero()));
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

/// Presses the rest key, holding the edit to the invariants.
fn rest(session: &mut Session, keys: &mut KeyEntry, with: With) -> KeyedEntry {
    let pressed = kept(session, |session| {
        keys.rest(session, with).expect("a good batch")
    });
    entered(pressed)
}

/// What each event of a bar of the first voice is written as.
fn values(session: &Session, measure: usize) -> Vec<Duration> {
    events(session, 0, measure)
        .iter()
        .map(Event::duration)
        .collect()
}

#[test]
fn rest_at_the_caret_moves_it_on() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    let eighth = with(NoteValue::Eighth, EntryMode::Overwrite);

    for index in 0..2 {
        let entry = rest(&mut session, &mut keys, eighth);

        assert_eq!(entry.onset, beats(index, 8));
        assert_eq!(keys.caret(&session, None), at(0, beats(index + 1, 8)));
        // What was entered is found by its own id, the rest of a silent bar
        // having been spelled again around it.
        let found = events(&session, 0, 0)
            .iter()
            .find(|event| entry.entered == [pick(event)])
            .expect("the rest is in the bar");
        assert_eq!(found.duration(), Duration::new(NoteValue::Eighth));
        assert!(matches!(found, Event::Rest(_)));
        assert!(entry.heard.is_empty());
    }
}

#[test]
fn rest_at_the_caret_pushes_in_insert() {
    let font = font_or_skip!();
    let triplet = |start, stop| {
        let mut chord = Chord::single(
            Pitch::new(Step::E, 0, 4),
            Duration::Written {
                value: NoteValue::Eighth,
                dots: 0,
                tuplet: Some(TupletRatio::new(3, 2)),
            },
        );
        chord.tuplet_start = start;
        chord.tuplet_stop = stop;
        Event::Chord(chord)
    };
    let mut score = treble(2);
    write(
        &mut score,
        0,
        0,
        vec![
            note(Step::C, NoteValue::Quarter),
            triplet(true, false),
            triplet(false, false),
            triplet(false, true),
            rest_of(NoteValue::Half),
        ],
    );
    let mut session = opened(score, font);
    let mut keys = started(&session);

    let entry = rest(
        &mut session,
        &mut keys,
        with(NoteValue::Quarter, EntryMode::Insert),
    );

    assert_eq!(entry.onset, zero());
    assert_eq!(entry.entered, [picked(&session, 0, 0, 0)]);
    let e = natural(Step::E, 4);
    assert_eq!(
        pitches(&session, 0, 0),
        [None, natural(Step::C, 4), e, e, e, None]
    );
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
}

#[test]
fn rest_at_the_caret_replaces_in_overwrite() {
    let font = font_or_skip!();
    let mut score = treble(1);
    write(
        &mut score,
        0,
        0,
        vec![
            note(Step::C, NoteValue::Quarter),
            note(Step::D, NoteValue::Quarter),
            note(Step::E, NoteValue::Half),
        ],
    );
    let mut session = opened(score, font);
    let mut keys = started(&session);
    let quarter = with(NoteValue::Quarter, EntryMode::Overwrite);

    rest(&mut session, &mut keys, quarter);
    assert_eq!(
        pitches(&session, 0, 0),
        [None, natural(Step::D, 4), natural(Step::E, 4)]
    );
    let second = rest(&mut session, &mut keys, quarter);

    assert_eq!(second.entered, [picked(&session, 0, 0, 1)]);
    assert_eq!(pitches(&session, 0, 0), [None, None, natural(Step::E, 4)]);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));
}

#[test]
fn rest_at_the_caret_crosses_a_barline() {
    let font = font_or_skip!();
    let mut score = treble(2);
    write(
        &mut score,
        0,
        0,
        vec![
            note(Step::C, NoteValue::Half),
            note(Step::D, NoteValue::Quarter),
            note(Step::E, NoteValue::Eighth),
            rest_of(NoteValue::Eighth),
        ],
    );
    let mut session = opened(score, font);
    let mut keys = started(&session);
    let last = picked(&session, 0, 0, 2);
    keys.entered(&session, &[last]);
    let before = serde_json::to_string(session.score()).expect("a score");

    let refused = keys
        .rest(&mut session, with(NoteValue::Quarter, EntryMode::Overwrite))
        .expect("nothing to apply");

    assert_eq!(refused, Pressed::Refused);
    assert_eq!(
        serde_json::to_string(session.score()).expect("a score"),
        before
    );
    assert_eq!(keys.caret(&session, None), at(0, beats(7, 8)));

    let split = rest(
        &mut session,
        &mut keys,
        with(NoteValue::Quarter, EntryMode::Insert),
    );

    assert_eq!(split.onset, beats(7, 8));
    assert_eq!(
        split.entered,
        [picked(&session, 0, 0, 3), picked(&session, 0, 1, 0)]
    );
    assert_eq!(values(&session, 1)[0], Duration::new(NoteValue::Eighth));
    assert_eq!(keys.caret(&session, None), at(1, beats(1, 8)));
}

#[test]
fn rest_at_the_caret_over_an_equal_rest_still_moves_on() {
    let font = font_or_skip!();
    let mut score = treble(2);
    write(
        &mut score,
        0,
        0,
        vec![rest_of(NoteValue::Half), rest_of(NoteValue::Half)],
    );
    let mut session = opened(score, font);
    let mut keys = started(&session);
    let half = with(NoteValue::Half, EntryMode::Overwrite);

    rest(&mut session, &mut keys, half);

    assert_eq!(values(&session, 0), [Duration::new(NoteValue::Half); 2]);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));
    assert!(session.can_undo());

    // And a whole-bar rest over the whole-bar rest of a silent bar.
    rest(&mut session, &mut keys, half);
    let whole = with(NoteValue::Whole, EntryMode::Overwrite);
    rest(&mut session, &mut keys, whole);

    assert_eq!(values(&session, 1), [Duration::Measure]);
    assert_eq!(keys.caret(&session, None), at(1, beats(1, 1)));
}

#[test]
fn rest_at_the_caret_ends_a_held_chord() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let quarter = with(NoteValue::Quarter, EntryMode::Overwrite);
    hold(&mut session, &mut keys, 72);

    rest(&mut session, &mut keys, quarter);
    entered(hold(&mut session, &mut keys, 76));

    assert_eq!(
        pitches(&session, 0, 0),
        [natural(Step::C, 5), None, natural(Step::E, 5), None]
    );
    assert_eq!(chords(&session, 0)[0].len(), 1);
}

#[test]
fn rest_at_the_caret_comes_back_with_undo() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let quarter_note = quarter(&mut session, &mut keys);

    rest(
        &mut session,
        &mut keys,
        with(NoteValue::Quarter, EntryMode::Overwrite),
    );
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));

    session.undo().expect("the rest to undo");
    assert_eq!(picked(&session, 0, 0, 0), quarter_note[0]);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
    session.redo().expect("the rest to redo");
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));
}

#[test]
fn rest_at_the_caret_past_the_last_bar_is_a_measure_rest() {
    for mode in [EntryMode::Insert, EntryMode::Overwrite] {
        let font = font_or_skip!();
        let mut session = opened(treble(1), font);
        let mut keys = started(&session);
        let whole = with(NoteValue::Whole, mode);

        for bar in 0..3 {
            rest(&mut session, &mut keys, whole);
            assert_eq!(values(&session, bar), [Duration::Measure]);
            assert_eq!(keys.caret(&session, None), at(bar, beats(1, 1)));
        }
    }
}

#[test]
fn rest_at_the_caret_stays_as_entered_before_the_next_entry() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let eighth = with(NoteValue::Eighth, EntryMode::Overwrite);

    let entry = rest(&mut session, &mut keys, eighth);
    let dots = session.dot_toggle(&entry.entered, 1).expect("room for it");
    session.apply(dots).expect("a good batch");
    let sixteenth = with(NoteValue::Sixteenth, EntryMode::Overwrite);
    rest(&mut session, &mut keys, sixteenth);
    rest(&mut session, &mut keys, eighth);
    rest(&mut session, &mut keys, eighth);
    quarter(&mut session, &mut keys);

    assert_eq!(
        values(&session, 0)[..5],
        [
            Duration::dotted(NoteValue::Eighth, 1),
            Duration::new(NoteValue::Sixteenth),
            Duration::new(NoteValue::Eighth),
            Duration::new(NoteValue::Eighth),
            Duration::new(NoteValue::Quarter),
        ]
    );
}

// A note that becomes a grace of the next one.

const C: u8 = 60;
const D: u8 = 62;
const E: u8 = 64;
const G: u8 = 67;

const MODES: [EntryMode; 2] = [EntryMode::Insert, EntryMode::Overwrite];

fn quarters(mode: EntryMode) -> With {
    with(NoteValue::Quarter, mode)
}

fn overwriting() -> With {
    quarters(EntryMode::Overwrite)
}

/// The score as saved, with the curves and lines in one order: an undo adds
/// those it puts back at the end of the list.
fn saved(session: &Session) -> String {
    let mut score = session.score().clone();
    for part in &mut score.parts {
        part.spanners.sort_by_key(|spanner| spanner.id);
    }
    serde_json::to_string(&score).expect("a score is plain data")
}

/// The saved score with every grace taken out.
fn without_graces(session: &Session) -> Score {
    let mut score = session.score().clone();
    for part in &mut score.parts {
        for staff in &mut part.staves {
            for voice in staff.measures.iter_mut().flat_map(|held| &mut held.voices) {
                for event in &mut voice.events {
                    if let Event::Chord(chord) = event {
                        chord.graces.clear();
                    }
                }
            }
        }
    }
    score
}

fn assert_ids_unique(session: &Session) {
    let ids: Vec<Id> = session.score().ids().collect();
    let unique: BTreeSet<Id> = ids.iter().copied().collect();
    assert_eq!(ids.len(), unique.len(), "an id names two things");
}

/// Undoes the last step to `before` and redoes it, the ids unique throughout.
fn one_step(session: &mut Session, before: &str) {
    let after = saved(session);
    assert_ids_unique(session);
    session.undo().expect("one step to undo");
    assert_eq!(saved(session), before);
    assert_ids_unique(session);
    session.redo().expect("a step to redo");
    assert_eq!(saved(session), after);
    assert_ids_unique(session);
}

fn alt_g(session: &mut Session, keys: &mut KeyEntry, ids: &[Id]) -> Graced {
    keys.grace(session, ids, true).expect("a good batch")
}

/// [`alt_g`] that has to make a note wait, which edits nothing.
fn wait(session: &mut Session, keys: &mut KeyEntry, ids: &[Id]) {
    let (before, revision) = (saved(session), session.revision());
    assert_eq!(alt_g(session, keys, ids), Graced::Waiting);
    assert_eq!(saved(session), before);
    assert_eq!(session.revision(), revision);
}

/// Taps `key` and answers what it selects.
fn tapped(session: &mut Session, keys: &mut KeyEntry, key: u8, with: With) -> Vec<Id> {
    entered(tap(session, keys, key, with)).entered
}

fn chord(session: &Session, measure: usize, index: usize) -> &Chord {
    match &events(session, 0, measure)[index] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("event {index} of bar {measure} is a rest"),
    }
}

/// The graces of a chord: the pitches, value and stroke of each.
fn run(chord: &Chord) -> Vec<(Vec<Option<Pitch>>, NoteValue, bool)> {
    chord
        .graces
        .iter()
        .map(|grace| {
            let pitches = grace.notes.iter().map(Note::pitch).collect();
            (pitches, grace.value, grace.slash)
        })
        .collect()
}

fn slashed(step: Step) -> (Vec<Option<Pitch>>, NoteValue, bool) {
    (vec![natural(step, 4)], NoteValue::Eighth, true)
}

fn beamed(step: Step, octave: i8) -> (Vec<Option<Pitch>>, NoteValue, bool) {
    (vec![natural(step, octave)], NoteValue::Eighth, false)
}

/// Each event of a bar: its first pitch, or none for a rest, and its value.
fn shape(session: &Session, measure: usize) -> Vec<(Option<Pitch>, Duration)> {
    events(session, 0, measure)
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => (chord.notes[0].pitch(), chord.duration),
            Event::Rest(rest) => (None, rest.duration),
        })
        .collect()
}

fn pitched(step: Step, value: NoteValue) -> (Option<Pitch>, Duration) {
    (natural(step, 4), Duration::new(value))
}

fn silent(value: NoteValue) -> (Option<Pitch>, Duration) {
    (None, Duration::new(value))
}

fn written(steps: &[Step]) -> Vec<Event> {
    steps
        .iter()
        .map(|&step| note(step, NoteValue::Quarter))
        .collect()
}

/// The middle of what is drawn for `id`.
fn point_of(session: &Session, id: Id) -> Point {
    let (_, rect) = session.drawn_at(id).expect("drawn");
    Point::new(
        (rect.left + rect.right) / 2.0,
        (rect.top + rect.bottom) / 2.0,
    )
}

/// How far below the top of its staff the head of `id` is drawn.
fn height(session: &Session, keys: &KeyEntry, id: Id) -> f32 {
    let caret = keys.caret(session, None).expect("a caret");
    let staff = session.caret_line(&caret).expect("drawn").top;
    let everywhere = Rect::new(0.0, 0.0, 1000.0, 1000.0);
    let head = session
        .within(0, everywhere)
        .into_iter()
        .find(|target| target.source.id == id && target.role == MarkRole::Notehead)
        .expect("the head is drawn");
    (head.rect.top + head.rect.bottom) / 2.0 - staff
}

/// Clicks as a front end in entry mode does, and answers what went in.
fn click(session: &mut Session, keys: &mut KeyEntry, point: Point, with: With) -> Entry {
    let entry = keys
        .placing(session, 0, point, with, false)
        .expect("the click is taken");
    session.apply(entry.commands.clone()).expect("a good batch");
    keys.entered(session, &entry.entered);
    entry
}

#[test]
fn waiting_note_becomes_a_grace_of_the_next_key() {
    let font = font_or_skip!();
    let mut score = treble(1);
    let mut bar = vec![rest_of(NoteValue::Quarter), rest_of(NoteValue::Quarter)];
    bar.extend(written(&[Step::G, Step::A]));
    write(&mut score, 0, 0, bar);

    for mode in MODES {
        let mut session = opened(score.clone(), font_or_skip!());
        let mut keys = started(&session);
        let c = tapped(&mut session, &mut keys, C, quarters(mode));
        wait(&mut session, &mut keys, &c);

        let before = saved(&session);
        let d = entered(tap(&mut session, &mut keys, D, quarters(mode)));

        assert_eq!(d.onset, zero(), "{mode:?}");
        assert_eq!(
            shape(&session, 0),
            [
                pitched(Step::D, NoteValue::Quarter),
                silent(NoteValue::Quarter),
                pitched(Step::G, NoteValue::Quarter),
                pitched(Step::A, NoteValue::Quarter),
            ],
            "{mode:?}"
        );
        assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
        assert_eq!(chord(&session, 0, 0).graces[0].notes[0].id, c[0]);
        assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
        one_step(&mut session, &before);
    }

    // An empty bar.
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);
    let d = entered(tap(&mut session, &mut keys, D, overwriting()));
    assert_eq!(d.onset, zero());
    assert_eq!(d.heard, d.entered);
    assert_eq!(
        shape(&session, 0),
        [
            pitched(Step::D, NoteValue::Quarter),
            silent(NoteValue::Quarter),
            silent(NoteValue::Half),
        ]
    );
    assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
}

#[test]
fn waiting_notes_make_a_run() {
    for mode in MODES {
        let mut session = opened(treble(1), font_or_skip!());
        let mut keys = started(&session);
        let c = tapped(&mut session, &mut keys, C, quarters(mode));
        wait(&mut session, &mut keys, &c);
        let d = tapped(&mut session, &mut keys, D, quarters(mode));
        wait(&mut session, &mut keys, &d);
        assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
        let before = saved(&session);

        tapped(&mut session, &mut keys, E, quarters(mode));

        assert_eq!(shape(&session, 0)[0], pitched(Step::E, NoteValue::Quarter));
        assert_eq!(
            run(chord(&session, 0, 0)),
            [beamed(Step::C, 4), beamed(Step::D, 4)],
            "{mode:?}"
        );
        one_step(&mut session, &before);
    }
}

#[test]
fn waiting_chord_of_held_keys() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    hold(&mut session, &mut keys, C);
    let both = entered(hold(&mut session, &mut keys, E)).entered;
    wait(&mut session, &mut keys, &both);
    let before = saved(&session);

    // C and E are still down: the next key starts the main note all the same.
    let d = entered(hold(&mut session, &mut keys, D));
    assert_eq!(d.entered.len(), 1);
    one_step(&mut session, &before);
    hold(&mut session, &mut keys, F);

    assert_eq!(
        chords(&session, 0)[0],
        [natural(Step::D, 4), natural(Step::F, 4)]
    );
    assert_eq!(
        run(chord(&session, 0, 0)),
        [(
            vec![natural(Step::C, 4), natural(Step::E, 4)],
            NoteValue::Eighth,
            true
        )]
    );
    assert_ids_unique(&session);
}

#[test]
fn waiting_on_the_last_beat_stays_in_its_bar() {
    for mode in MODES {
        let mut session = opened(treble(2), font_or_skip!());
        let mut keys = started(&session);
        for key in [C, D, E] {
            tap(&mut session, &mut keys, key, quarters(mode));
        }
        let f = tapped(&mut session, &mut keys, F, quarters(mode));
        wait(&mut session, &mut keys, &f);
        let before = saved(&session);

        let g = entered(tap(&mut session, &mut keys, G, quarters(mode)));

        assert_eq!(g.onset, beats(3, 4), "{mode:?}");
        assert_eq!(shape(&session, 0)[3], pitched(Step::G, NoteValue::Quarter));
        assert_eq!(run(chord(&session, 0, 3)), [slashed(Step::F)]);
        assert_eq!(session.score().parts[0].staves[0].measures.len(), 2);
        assert_eq!(events(&session, 0, 1).len(), 1, "the next bar is as it was");
        one_step(&mut session, &before);
    }
}

#[test]
fn waiting_puts_the_caret_at_its_start() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    tap(&mut session, &mut keys, C, overwriting());
    let d = tapped(&mut session, &mut keys, D, overwriting());
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));

    wait(&mut session, &mut keys, &d);

    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
    assert_eq!(keys.caret(&session, Some(1)), at(0, beats(1, 4)));
    // Another voice goes on as usual.
    assert_eq!(keys.caret(&session, Some(2)), at(0, beats(1, 2)));
}

#[test]
fn waiting_ends_when_asked_again() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());

    // While selecting nothing waits.
    assert_eq!(
        keys.grace(&mut session, &c, false),
        Ok(Graced::Refused(GraceRefusal::NoNote))
    );
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));

    wait(&mut session, &mut keys, &c);
    assert_eq!(alt_g(&mut session, &mut keys, &c), Graced::Dropped);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
    tap(&mut session, &mut keys, D, overwriting());
    assert_eq!(
        shape(&session, 0)[..2],
        [
            pitched(Step::C, NoteValue::Quarter),
            pitched(Step::D, NoteValue::Quarter),
        ]
    );
    assert!(chord(&session, 0, 1).graces.is_empty());

    // C is no longer the last entry.
    assert_eq!(
        alt_g(&mut session, &mut keys, &[]),
        Graced::Refused(GraceRefusal::NoPlace)
    );
}

#[test]
fn waiting_ends_with_a_rest_and_an_arrow() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);

    keys.rest(&mut session, overwriting())
        .expect("a good batch");
    assert_eq!(
        shape(&session, 0)[..2],
        [
            pitched(Step::C, NoteValue::Quarter),
            silent(NoteValue::Quarter),
        ],
        "the rest goes in after it"
    );
    let d = tapped(&mut session, &mut keys, D, overwriting());
    assert!(chord(&session, 0, 2).graces.is_empty());

    wait(&mut session, &mut keys, &d);
    keys.step(&session, Some(d[0]), Toward::Next, None);
    tap(&mut session, &mut keys, E, overwriting());
    assert_eq!(shape(&session, 0)[3], pitched(Step::E, NoteValue::Quarter));
    assert!(chord(&session, 0, 3).graces.is_empty());

    // Switching entry on again ends it too.
    let mut session = opened(treble(1), font_or_skip!());
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);
    keys.start(&session, &c, None, 0);
    tap(&mut session, &mut keys, D, overwriting());
    assert!(chord(&session, 0, 0).graces.is_empty());
    assert_eq!(shape(&session, 0)[1], pitched(Step::D, NoteValue::Quarter));
}

#[test]
fn waiting_outlives_a_change_of_pitch() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);

    let up = session.moving(&c, 1).expect("a note moves");
    session.apply(up).expect("a good batch");
    let shorter = session
        .revaluing(&c, NoteValue::Sixteenth)
        .expect("a new value");
    session.apply(shorter).expect("a good batch");
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    tap(&mut session, &mut keys, E, overwriting());

    assert_eq!(
        run(chord(&session, 0, 0)),
        [(vec![natural(Step::D, 4)], NoteValue::Sixteenth, true)]
    );
    assert_eq!(shape(&session, 0)[0], pitched(Step::E, NoteValue::Quarter));
    assert_ids_unique(&session);
}

#[test]
fn waiting_is_joined_by_a_click_beside_it_only() {
    for mode in MODES {
        let mut score = treble(1);
        let mut bar = vec![
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Quarter),
        ];
        bar.extend(written(&[Step::A]));
        write(&mut score, 0, 0, bar);
        let mut session = opened(score, font_or_skip!());
        let mut keys = started(&session);
        let c = tapped(&mut session, &mut keys, C, quarters(mode));
        wait(&mut session, &mut keys, &c);

        let head = point_of(&session, c[0]);
        let line = |session: &Session, index: usize| {
            let x = point_of(session, events(session, 0, 0)[index].id()).x;
            Point::new(x, head.y)
        };
        let (beside, away) = (line(&session, 1), line(&session, 2));
        let ordinary = |session: &Session, point, rest| {
            session.placing(0, point, NoteValue::Quarter, None, mode, rest)
        };
        assert_eq!(
            ordinary(&session, beside, false).expect("taken").onset,
            beats(1, 4)
        );

        assert_eq!(
            keys.placing(&mut session, 0, away, quarters(mode), false),
            ordinary(&session, away, false),
            "{mode:?}: further off"
        );
        assert_eq!(
            keys.placing(&mut session, 0, beside, quarters(mode), true),
            ordinary(&session, beside, true),
            "{mode:?}: a rest"
        );
        let second = With {
            voice: Some(2),
            ..quarters(mode)
        };
        assert_eq!(
            keys.placing(&mut session, 0, beside, second, false),
            session.placing(0, beside, NoteValue::Quarter, Some(2), mode, false),
            "{mode:?}: another voice"
        );

        for point in [head, beside] {
            let before = saved(&session);
            // A step of the staff above the waiting note.
            let above = Point::new(point.x, head.y - 0.5);
            let entry = click(&mut session, &mut keys, above, quarters(mode));

            assert_eq!(entry.onset, zero(), "{mode:?}");
            assert_eq!(
                shape(&session, 0),
                [
                    pitched(Step::D, NoteValue::Quarter),
                    silent(NoteValue::Quarter),
                    silent(NoteValue::Quarter),
                    pitched(Step::A, NoteValue::Quarter),
                ],
                "{mode:?}"
            );
            assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
            one_step(&mut session, &before);

            // Back to the waiting note, which the undo leaves to be entered
            // afresh.
            session.undo().expect("the click");
            session.undo().expect("the note");
            keys = started(&session);
            let again = tapped(&mut session, &mut keys, C, quarters(mode));
            wait(&mut session, &mut keys, &again);
        }
    }
}

#[test]
fn waiting_in_another_voice_stays_a_note() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);

    let second = With {
        voice: Some(2),
        ..overwriting()
    };
    let d = entered(tap(&mut session, &mut keys, D, second));

    assert_eq!(d.onset, beats(1, 4));
    assert_eq!(shape(&session, 0)[0], pitched(Step::C, NoteValue::Quarter));
    assert!(chord(&session, 0, 0).graces.is_empty());
    tap(&mut session, &mut keys, E, overwriting());
    assert!(chord(&session, 0, 0).graces.is_empty());
}

#[test]
fn waiting_survives_a_refused_key() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    for key in [C, D, E] {
        tap(&mut session, &mut keys, key, overwriting());
    }
    let f = tapped(&mut session, &mut keys, F, overwriting());
    wait(&mut session, &mut keys, &f);
    let (before, revision) = (saved(&session), session.revision());

    let half = with(NoteValue::Half, EntryMode::Overwrite);
    assert_eq!(tap(&mut session, &mut keys, G, half), Pressed::Refused);
    assert_eq!(saved(&session), before);
    assert_eq!(session.revision(), revision);
    assert_eq!(keys.caret(&session, None), at(0, beats(3, 4)));

    tap(&mut session, &mut keys, G, overwriting());
    assert_eq!(run(chord(&session, 0, 3)), [slashed(Step::F)]);
}

#[test]
fn waiting_makes_one_undo_step() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);

    // Without the note there is nothing to wait, until it is back.
    session.undo().expect("the note");
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    session.redo().expect("the note");
    assert_eq!(keys.caret(&session, None), at(0, zero()));

    let before = saved(&session);
    tap(&mut session, &mut keys, D, overwriting());
    one_step(&mut session, &before);

    // Undoing the main note brings the full-size one back, waiting again.
    session.undo().expect("the main note");
    assert_eq!(saved(&session), before);
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    session.undo().expect("the waiting note");
    assert!(!session.can_undo());
}

#[test]
fn waiting_again_after_the_main_note_of_a_key_is_undone() {
    for mode in MODES {
        let mut session = opened(treble(1), font_or_skip!());
        let mut keys = started(&session);
        let c = tapped(&mut session, &mut keys, C, quarters(mode));
        wait(&mut session, &mut keys, &c);
        tap(&mut session, &mut keys, D, quarters(mode));

        session.undo().expect("the main note");
        assert_eq!(keys.caret(&session, None), at(0, zero()), "{mode:?}");
        session.redo().expect("the main note");
        assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
        assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);

        session.undo().expect("the main note");
        // Asked again it no longer waits, as before the main note went in.
        assert_eq!(alt_g(&mut session, &mut keys, &c), Graced::Dropped);
        wait(&mut session, &mut keys, &c);
        tap(&mut session, &mut keys, E, quarters(mode));
        assert_eq!(shape(&session, 0)[0], pitched(Step::E, NoteValue::Quarter));
        assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
        assert_ids_unique(&session);
    }
}

#[test]
fn waiting_again_after_a_clicked_main_note_is_undone() {
    for mode in MODES {
        let mut session = opened(treble(1), font_or_skip!());
        let mut keys = started(&session);
        let c = tapped(&mut session, &mut keys, C, quarters(mode));
        wait(&mut session, &mut keys, &c);
        let head = point_of(&session, c[0]);
        let beside = Point::new(head.x + 2.0, head.y);
        click(&mut session, &mut keys, beside, quarters(mode));
        assert_eq!(chord(&session, 0, 0).graces.len(), 1, "{mode:?}");

        session.undo().expect("the main note");

        assert_eq!(keys.caret(&session, None), at(0, zero()), "{mode:?}");
        let head = point_of(&session, c[0]);
        click(
            &mut session,
            &mut keys,
            Point::new(head.x + 2.0, head.y),
            quarters(mode),
        );
        assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)], "{mode:?}");
    }
}

#[test]
fn waiting_again_one_note_of_a_run_at_a_time() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let empty = saved(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);
    let d = tapped(&mut session, &mut keys, D, overwriting());
    wait(&mut session, &mut keys, &d);
    tap(&mut session, &mut keys, E, overwriting());

    // D waits with C before it.
    session.undo().expect("E");
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
    assert_eq!(alt_g(&mut session, &mut keys, &d), Graced::Dropped);
    wait(&mut session, &mut keys, &d);
    // Then C.
    session.undo().expect("D");
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    assert_eq!(chord(&session, 0, 0).notes[0].id, c[0]);
    assert!(chord(&session, 0, 0).graces.is_empty());
    session.undo().expect("C");
    assert_eq!(saved(&session), empty);
    assert_eq!(keys.caret(&session, None), at(0, zero()));

    // And back: C, then D with C before it, then E with both.
    session.redo().expect("C");
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    session.redo().expect("D");
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    session.redo().expect("E");
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
    assert_eq!(
        run(chord(&session, 0, 0)),
        [beamed(Step::C, 4), beamed(Step::D, 4)]
    );
}

#[test]
fn waiting_again_after_a_change_of_pitch() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);
    let up = session.moving(&c, 1).expect("a note moves");
    session.apply(up).expect("a good batch");
    let d = tapped(&mut session, &mut keys, E, overwriting());
    let up = session.moving(&d, 1).expect("a note moves");
    session.apply(up).expect("a good batch");

    session.undo().expect("the main note's pitch");
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
    session.undo().expect("the main note");
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    assert_eq!(shape(&session, 0)[0], pitched(Step::D, NoteValue::Quarter));
}

#[test]
fn waiting_again_after_its_note_is_made_a_rest_and_undone() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);
    let commands = session.rest_toggle(&c).expect("a rest");
    let changed = session.apply(commands).expect("a good batch");
    keys.entered(&session, &changed.added);

    session.undo().expect("the rest");

    assert_eq!(keys.caret(&session, None), at(0, zero()));
}

#[test]
fn waiting_stays_ended_by_what_did_not_take_the_note() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());

    // A rest, a note in another voice, and switching entry on again.
    wait(&mut session, &mut keys, &c);
    keys.rest(&mut session, overwriting())
        .expect("a good batch");
    session.undo().expect("the rest");
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));

    wait(&mut session, &mut keys, &c);
    let second = With {
        voice: Some(2),
        ..overwriting()
    };
    tap(&mut session, &mut keys, E, second);
    session.undo().expect("the other voice");
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));

    wait(&mut session, &mut keys, &c);
    tap(&mut session, &mut keys, D, overwriting());
    keys.start(&session, &[], None, 0);
    session.undo().expect("the main note");
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    tap(&mut session, &mut keys, D, overwriting());
    assert!(chord(&session, 0, 0).graces.is_empty());

    // With the main note still selected, which keeps the entries.
    let mut session = opened(treble(1), font_or_skip!());
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);
    let d = tapped(&mut session, &mut keys, D, overwriting());
    keys.start(&session, &d, None, 0);
    session.undo().expect("the main note");
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
}

#[test]
fn waiting_can_be_asked_of_the_note_an_undo_comes_back_to() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    tap(&mut session, &mut keys, D, overwriting());
    session.undo().expect("D");

    wait(&mut session, &mut keys, &c);

    tap(&mut session, &mut keys, E, overwriting());
    assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
}

/// An undo, or a redo, of the entry mode with `ids` selected.
fn history(
    session: &mut Session,
    keys: &mut KeyEntry,
    redo: bool,
    ids: &[Id],
) -> (Vec<Id>, Vec<Id>, bool) {
    let history = keys
        .history(session, redo, ids, true)
        .expect("a step to take");
    (history.gone, history.select, history.waiting)
}

#[test]
fn history_selects_a_note_that_waits_again_and_the_one_that_takes_it() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    assert_eq!(keys.history(&mut session, false, &[], true), None);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);
    let d = tapped(&mut session, &mut keys, D, overwriting());

    assert_eq!(
        history(&mut session, &mut keys, false, &d),
        (d.clone(), c.clone(), true)
    );
    // C's id lives on as the grace note's, but D is what took it.
    assert_eq!(
        history(&mut session, &mut keys, true, &c),
        (vec![], d.clone(), false)
    );
    history(&mut session, &mut keys, false, &d);
    assert_eq!(
        history(&mut session, &mut keys, false, &c),
        (c.clone(), vec![], false)
    );
    assert_eq!(
        history(&mut session, &mut keys, true, &[]),
        (vec![], c.clone(), true)
    );
}

#[test]
fn history_selects_the_entry_standing_only_where_the_selection_went() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    let d = tapped(&mut session, &mut keys, D, overwriting());

    assert_eq!(
        history(&mut session, &mut keys, false, &d),
        (d.clone(), c.clone(), false)
    );
    assert_eq!(
        history(&mut session, &mut keys, true, &c),
        (vec![], vec![], false)
    );
    // Part of the selection is left.
    let both = [c.clone(), d.clone()].concat();
    assert_eq!(
        history(&mut session, &mut keys, false, &both),
        (d.clone(), vec![], false)
    );
    // Nothing was selected to lose.
    assert_eq!(
        history(&mut session, &mut keys, true, &[]),
        (vec![], vec![], false)
    );
}

#[test]
fn history_while_selecting_only_names_what_it_removed() {
    let font = font_or_skip!();
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);
    let d = tapped(&mut session, &mut keys, D, overwriting());

    let history = keys
        .history(&mut session, false, &d, false)
        .expect("a step to undo");

    assert_eq!(history.gone, d);
    assert!(history.select.is_empty());
    assert!(!history.waiting);
}

#[test]
fn waiting_in_a_triplet() {
    let triplet = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
    let mut bar: Vec<Event> = (0..3)
        .map(|index| {
            let mut rest = Rest::new(triplet);
            rest.tuplet_start = index == 0;
            rest.tuplet_stop = index == 2;
            Event::Rest(rest)
        })
        .collect();
    bar.extend([rest_of(NoteValue::Quarter), rest_of(NoteValue::Half)]);
    let mut score = treble(1);
    write(&mut score, 0, 0, bar);

    for mode in MODES {
        let mut session = opened(score.clone(), font_or_skip!());
        let mut keys = started(&session);
        let eighth = with(NoteValue::Eighth, mode);
        let c = tapped(&mut session, &mut keys, C, eighth);
        wait(&mut session, &mut keys, &c);
        let before = saved(&session);

        tap(&mut session, &mut keys, D, eighth);

        assert_eq!(
            shape(&session, 0)[..3],
            [
                (natural(Step::D, 4), triplet),
                (None, triplet),
                (None, triplet),
            ],
            "{mode:?}"
        );
        assert!(chord(&session, 0, 0).tuplet_start);
        assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
        assert_eq!(events(&session, 0, 0).len(), 5);
        one_step(&mut session, &before);
    }
}

/// Draws an 8va over the notes `ids`, which leaves them where they stand.
fn octave_line(session: &mut Session, ids: &[Id]) {
    let held: Vec<Source> = ids.iter().copied().map(Source::new).collect();
    let line = session
        .line_toggle(&held, LineKind::OctaveUp)
        .expect("a line can go there");
    session.apply(line).expect("a good batch");
}

#[test]
fn waiting_under_an_octave_line_stays_where_it_stood() {
    let font = font_or_skip!();
    // A line over the waiting note alone goes with it.
    let mut session = opened(treble(1), font);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    octave_line(&mut session, &c);
    assert_eq!(chord(&session, 0, 0).notes[0].pitch(), natural(Step::C, 5));
    let stood = height(&session, &keys, c[0]);
    wait(&mut session, &mut keys, &c);
    let before = saved(&session);

    tap(&mut session, &mut keys, D, overwriting());

    assert!(session.score().parts[0].spanners.is_empty());
    assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
    assert!((height(&session, &keys, c[0]) - stood).abs() < 0.01);
    one_step(&mut session, &before);

    // By a click too, and the note clicked stands where it was clicked.
    session.undo().expect("the key");
    keys = started(&session);
    // The line is still over C, which now has to be the last entry again.
    keys.entered(&session, &c);
    wait(&mut session, &mut keys, &c);
    let head = point_of(&session, c[0]);
    let entry = click(&mut session, &mut keys, head, overwriting());
    assert_eq!(run(chord(&session, 0, 0)), [slashed(Step::C)]);
    assert!((height(&session, &keys, c[0]) - stood).abs() < 0.01);
    assert!((height(&session, &keys, entry.entered[0]) - stood).abs() < 0.6);
    assert_eq!(chord(&session, 0, 0).notes[0].pitch(), natural(Step::C, 4));

    // A line that goes on under the main note changes nothing.
    let mut score = treble(1);
    let mut bar = written(&[Step::E]);
    bar.extend([rest_of(NoteValue::Quarter), rest_of(NoteValue::Quarter)]);
    bar.extend(written(&[Step::G]));
    write(&mut score, 0, 0, bar);
    let mut session = opened(score, font_or_skip!());
    let (e, g) = (picked(&session, 0, 0, 0), picked(&session, 0, 0, 3));
    octave_line(&mut session, &[e, g]);
    let mut keys = started(&session);
    keys.step(&session, Some(e), Toward::Next, None);
    let under = shape(&session, 0)[0].0;
    let c = tapped(&mut session, &mut keys, C, overwriting());
    let pitch = chord(&session, 0, 1).notes[0].pitch();
    wait(&mut session, &mut keys, &c);
    let before = saved(&session);

    tap(&mut session, &mut keys, D, overwriting());

    assert_eq!(run(chord(&session, 0, 1))[0].0, [pitch]);
    assert_eq!(shape(&session, 0)[0].0, under);
    assert_eq!(session.score().parts[0].spanners.len(), 1);
    one_step(&mut session, &before);
}

#[test]
fn instead_of_an_entry_in_a_full_bar_the_melody_is_as_it_was() {
    let font = font_or_skip!();
    let mut score = treble(2);
    write(
        &mut score,
        0,
        0,
        written(&[Step::C, Step::D, Step::E, Step::F]),
    );
    write(
        &mut score,
        0,
        1,
        written(&[Step::G, Step::A, Step::B, Step::C]),
    );
    let mut session = opened(score, font);
    let mut keys = KeyEntry::default();
    let e = picked(&session, 0, 0, 2);
    let original = session.score().clone();
    let point = point_of(&session, e);
    let at_e = Point::new(point.x, point.y - 0.5);

    let x = click(&mut session, &mut keys, at_e, quarters(EntryMode::Insert));
    assert_eq!(x.onset, beats(1, 2));
    assert_eq!(session.score().parts[0].staves[0].measures.len(), 3);
    let clicked = saved(&session);

    let graced = alt_g(&mut session, &mut keys, &x.entered);

    let Graced::Entered(graced) = graced else {
        panic!("{graced:?}");
    };
    assert_eq!(graced.entered, x.entered);
    assert_eq!(graced.onset, beats(1, 2));
    assert!(graced.heard.is_empty());
    assert_eq!(session.score().parts[0].staves[0].measures.len(), 2);
    assert_eq!(without_graces(&session), original);
    assert_eq!(run(chord(&session, 0, 2)).len(), 1);
    assert_eq!(chord(&session, 0, 2).graces[0].notes[0].id, x.entered[0]);
    assert!(chord(&session, 0, 2).graces[0].slash);
    assert_eq!(keys.caret(&session, None), at(0, beats(3, 4)));
    one_step(&mut session, &clicked);
}

#[test]
fn instead_of_an_entry_in_a_rest_before_a_note() {
    let mut score = treble(1);
    write(
        &mut score,
        0,
        0,
        vec![
            note(Step::C, NoteValue::Quarter),
            rest_of(NoteValue::Quarter),
            note(Step::E, NoteValue::Half),
        ],
    );
    for mode in MODES {
        let mut session = opened(score.clone(), font_or_skip!());
        let mut keys = started(&session);
        let c = picked(&session, 0, 0, 0);
        keys.step(&session, Some(c), Toward::Next, None);
        let original = session.score().clone();
        let d = tapped(&mut session, &mut keys, D, quarters(mode));
        let typed = saved(&session);

        assert!(matches!(
            alt_g(&mut session, &mut keys, &d),
            Graced::Entered(_)
        ));

        assert_eq!(without_graces(&session), original, "{mode:?}");
        assert_eq!(run(chord(&session, 0, 2)), [slashed(Step::D)]);
        one_step(&mut session, &typed);
    }
}

#[test]
fn instead_of_an_overwritten_note_it_comes_back() {
    let mut score = treble(1);
    let mut bar = written(&[Step::C, Step::D, Step::E, Step::F]);
    if let Event::Chord(chord) = &mut bar[1] {
        chord.graces = vec![Grace::single(Pitch::new(Step::B, 0, 4), NoteValue::Eighth)];
    }
    write(&mut score, 0, 0, bar);

    for (value, main) in [(NoteValue::Quarter, 2), (NoteValue::Half, 3)] {
        let mut session = opened(score.clone(), font_or_skip!());
        let mut keys = started(&session);
        let c = picked(&session, 0, 0, 0);
        keys.step(&session, Some(c), Toward::Next, None);
        let original = session.score().clone();
        let g = tapped(
            &mut session,
            &mut keys,
            G,
            with(value, EntryMode::Overwrite),
        );
        assert_eq!(chord(&session, 0, 1).graces.len(), 1, "handed on");
        let typed = saved(&session);

        assert!(matches!(
            alt_g(&mut session, &mut keys, &g),
            Graced::Entered(_)
        ));

        assert_eq!(shape(&session, 0).len(), 4);
        assert_eq!(run(chord(&session, 0, 1)).len(), 1, "its own again");
        assert_eq!(run(chord(&session, 0, main)), [slashed(Step::G)]);
        let mut plain = without_graces(&session);
        plain.parts[0].staves[0].measures[0].voices[0].events[1] =
            original.parts[0].staves[0].measures[0].voices[0].events[1].clone();
        assert_eq!(plain, original);
        one_step(&mut session, &typed);
    }
}

#[test]
fn instead_undone_the_full_note_is_back_and_does_not_wait() {
    let font = font_or_skip!();
    let mut score = treble(1);
    write(
        &mut score,
        0,
        0,
        vec![
            note(Step::C, NoteValue::Quarter),
            rest_of(NoteValue::Quarter),
            note(Step::E, NoteValue::Half),
        ],
    );
    let mut session = opened(score, font);
    let mut keys = started(&session);
    let c = picked(&session, 0, 0, 0);
    keys.step(&session, Some(c), Toward::Next, None);
    let d = tapped(&mut session, &mut keys, D, overwriting());
    let typed = saved(&session);
    alt_g(&mut session, &mut keys, &d);
    let after_e = at(0, beats(1, 1));
    assert_eq!(keys.caret(&session, None), after_e);

    session.undo().expect("the one step");

    assert_eq!(saved(&session), typed);
    // After the note, as before Alt+G, not at its start and not after E.
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));
    session.redo().expect("the one step");
    assert_eq!(keys.caret(&session, None), after_e);
}

#[test]
fn instead_of_a_chord_of_held_keys() {
    let font = font_or_skip!();
    let mut score = treble(1);
    let mut bar = vec![rest_of(NoteValue::Quarter)];
    bar.extend([note(Step::A, NoteValue::Quarter), rest_of(NoteValue::Half)]);
    write(&mut score, 0, 0, bar);
    let mut session = opened(score, font);
    let mut keys = started(&session);
    let original = session.score().clone();
    hold(&mut session, &mut keys, C);
    hold(&mut session, &mut keys, E);
    let all = entered(hold(&mut session, &mut keys, G)).entered;
    let held = saved(&session);

    assert!(matches!(
        alt_g(&mut session, &mut keys, &all),
        Graced::Entered(_)
    ));

    assert_eq!(without_graces(&session), original);
    let graces = &chord(&session, 0, 1).graces;
    assert_eq!(graces.len(), 1);
    assert_eq!(
        graces[0].notes.iter().map(|n| n.id).collect::<Vec<_>>(),
        all
    );
    one_step(&mut session, &held);
}

#[test]
fn instead_of_an_entry_that_took_in_a_waiting_note() {
    let font = font_or_skip!();
    let mut score = treble(1);
    let mut bar = vec![rest_of(NoteValue::Quarter), rest_of(NoteValue::Quarter)];
    bar.push(note(Step::A, NoteValue::Half));
    write(&mut score, 0, 0, bar);
    let mut session = opened(score, font);
    let mut keys = started(&session);
    let original = session.score().clone();
    let c = tapped(&mut session, &mut keys, C, overwriting());
    wait(&mut session, &mut keys, &c);
    let half = with(NoteValue::Half, EntryMode::Overwrite);
    let d = tapped(&mut session, &mut keys, D, half);
    let typed = saved(&session);

    assert!(matches!(
        alt_g(&mut session, &mut keys, &d),
        Graced::Entered(_)
    ));

    assert_eq!(without_graces(&session), original);
    assert_eq!(
        run(chord(&session, 0, 2)),
        [beamed(Step::C, 4), beamed(Step::D, 4)]
    );
    one_step(&mut session, &typed);

    // The first undo gives D back with C, and the next takes D out as any
    // main note.
    session.undo().expect("Alt+G");
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 2)));
    session.undo().expect("D");
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    assert_eq!(alt_g(&mut session, &mut keys, &c), Graced::Dropped);
}

#[test]
fn instead_of_an_entry_with_graces_they_go_with_it() {
    let font = font_or_skip!();
    let mut score = treble(1);
    let mut bar = vec![rest_of(NoteValue::Quarter)];
    bar.extend([note(Step::A, NoteValue::Quarter), rest_of(NoteValue::Half)]);
    write(&mut score, 0, 0, bar);
    let mut session = opened(score, font);
    let mut keys = started(&session);
    // As a paste does: a chord with a grace of its own.
    let mut pasted = Chord::single(Pitch::new(Step::D, 0, 4), Duration::new(NoteValue::Quarter));
    pasted.graces = vec![Grace::single(Pitch::new(Step::B, 0, 4), NoteValue::Eighth)];
    let entry = session
        .entry_at(
            at(0, zero()).expect("a place"),
            None,
            Event::Chord(pasted),
            EntryMode::Overwrite,
        )
        .expect("taken");
    session.apply(entry.commands).expect("a good batch");
    keys.entered(&session, &entry.entered);

    assert!(matches!(
        alt_g(&mut session, &mut keys, &entry.entered),
        Graced::Entered(_)
    ));

    assert_eq!(
        run(chord(&session, 0, 1)),
        [beamed(Step::B, 4), beamed(Step::D, 4)]
    );
    assert_ids_unique(&session);
}

#[test]
fn instead_after_another_edit_is_as_delete() {
    let mut score = treble(1);
    write(
        &mut score,
        0,
        0,
        written(&[Step::C, Step::D, Step::E, Step::F]),
    );

    // A pitch changed, and a note added to the chord by Shift-click.
    for by_shift_click in [false, true] {
        let mut session = opened(score.clone(), font_or_skip!());
        let mut keys = KeyEntry::default();
        let point = point_of(&session, picked(&session, 0, 0, 2));
        let at_e = Point::new(point.x, point.y - 0.5);
        let x = click(&mut session, &mut keys, at_e, quarters(EntryMode::Insert));
        let held = if by_shift_click {
            let above = Point::new(point_of(&session, x.entered[0]).x, point.y - 2.0);
            let added = session.chording(0, above, None).expect("a third note");
            session.apply(added.commands).expect("a good batch");
            keys.entered(&session, &added.entered);
            added.entered
        } else {
            let up = session.moving(&x.entered, 1).expect("a note moves");
            session.apply(up).expect("a good batch");
            x.entered.clone()
        };
        let edited = saved(&session);
        let as_delete = session.grace_toggle(&held).expect("taken").commands;

        assert!(matches!(
            alt_g(&mut session, &mut keys, &held),
            Graced::Entered(_)
        ));

        let after = saved(&session);
        assert_eq!(
            session.score().parts[0].staves[0].measures.len(),
            2,
            "the bar the push added stays"
        );
        one_step(&mut session, &edited);
        session.undo().expect("the gesture");
        session.apply(as_delete).expect("a good batch");
        assert_eq!(saved(&session), after);
    }
}

#[test]
fn instead_makes_one_undo_step() {
    let font = font_or_skip!();
    let mut score = treble(1);
    write(
        &mut score,
        0,
        0,
        written(&[Step::C, Step::D, Step::E, Step::F]),
    );
    let mut session = opened(score, font);
    let mut keys = KeyEntry::default();
    let original = saved(&session);
    let point = point_of(&session, picked(&session, 0, 0, 2));
    let at_e = Point::new(point.x, point.y - 0.5);
    let x = click(&mut session, &mut keys, at_e, quarters(EntryMode::Insert));
    let clicked = saved(&session);
    alt_g(&mut session, &mut keys, &x.entered);
    let graced = saved(&session);

    // The first undo gives the note back at full size, the second takes it out.
    session.undo().expect("the grace");
    assert_eq!(saved(&session), clicked);
    session.undo().expect("the note");
    assert_eq!(saved(&session), original);
    session.redo().expect("the note");
    session.redo().expect("the grace");
    assert_eq!(saved(&session), graced);
    assert_ids_unique(&session);
}

#[test]
fn instead_under_an_octave_line_stays_where_it_stood() {
    let font = font_or_skip!();
    // The main note is under a line that the entered one is not.
    let mut score = treble(1);
    let mut bar = vec![rest_of(NoteValue::Quarter)];
    bar.extend([note(Step::A, NoteValue::Quarter), rest_of(NoteValue::Half)]);
    write(&mut score, 0, 0, bar);
    let mut session = opened(score, font);
    let a = picked(&session, 0, 0, 1);
    octave_line(&mut session, &[a]);
    let mut keys = started(&session);
    let c = tapped(&mut session, &mut keys, C, overwriting());
    let stood = height(&session, &keys, c[0]);
    let typed = saved(&session);

    alt_g(&mut session, &mut keys, &c);

    assert_eq!(run(chord(&session, 0, 1))[0].0, [natural(Step::C, 5)]);
    assert!((height(&session, &keys, c[0]) - stood).abs() < 0.01);
    one_step(&mut session, &typed);

    // The entered note is under a line that the main one is not: it wrote over
    // the last note of one.
    let mut score = treble(1);
    write(
        &mut score,
        0,
        0,
        written(&[Step::C, Step::D, Step::E, Step::F]),
    );
    let mut session = opened(score, font_or_skip!());
    let (c, d) = (picked(&session, 0, 0, 0), picked(&session, 0, 0, 1));
    octave_line(&mut session, &[c, d]);
    let mut keys = started(&session);
    keys.step(&session, Some(c), Toward::Next, None);
    let g = tapped(&mut session, &mut keys, G, overwriting());
    assert_eq!(chord(&session, 0, 1).notes[0].pitch(), natural(Step::G, 4));
    let stood = height(&session, &keys, g[0]);
    let typed = saved(&session);

    alt_g(&mut session, &mut keys, &g);

    assert_eq!(run(chord(&session, 0, 2))[0].0, [natural(Step::G, 3)]);
    assert!((height(&session, &keys, g[0]) - stood).abs() < 0.01);
    one_step(&mut session, &typed);
}

/// The pitch and length of each event of a bar of the first voice.
fn timed(session: &Session, measure: usize) -> Vec<(Option<Pitch>, Beats)> {
    let time = session.score().parts[0].staves[0].measures[0]
        .attributes
        .time
        .clone()
        .expect("the first bar states its metre");
    events(session, 0, measure)
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => (chord.notes[0].pitch(), event.whole_notes(&time)),
            Event::Rest(_) => (None, event.whole_notes(&time)),
        })
        .collect()
}

fn dot(session: &mut Session, keys: &mut KeyEntry, ids: &[Id], mode: EntryMode) -> Pressed {
    keys.dot(session, ids, mode).expect("a good batch")
}

/// Two bars of four-four, the first full of quarters, the caret at its start.
fn full_bar(font: SmuflFont) -> (Session, KeyEntry) {
    let mut score = treble(2);
    write(
        &mut score,
        0,
        0,
        [Step::C, Step::D, Step::E, Step::F]
            .map(|step| note(step, NoteValue::Quarter))
            .into(),
    );
    let session = opened(score, font);
    let mut keys = KeyEntry::default();
    keys.start(&session, &[picked(&session, 0, 0, 0)], None, 0);
    (session, keys)
}

/// The A above middle C.
const A_KEY: u8 = 69;

#[test]
fn dotted_in_a_full_bar_pushes_in_insert() {
    let (mut session, mut keys) = full_bar(font_or_skip!());
    let quarter = with(NoteValue::Quarter, EntryMode::Insert);
    let first = entered(tap(&mut session, &mut keys, A_KEY, quarter));

    let dotted = entered(dot(
        &mut session,
        &mut keys,
        &first.entered,
        EntryMode::Insert,
    ));

    let (a, c, d, e, f) = (
        natural(Step::A, 4),
        natural(Step::C, 4),
        natural(Step::D, 4),
        natural(Step::E, 4),
        natural(Step::F, 4),
    );
    assert_eq!(dotted.entered, first.entered, "the same note");
    assert_eq!(dotted.onset, zero());
    assert_eq!(
        timed(&session, 0),
        [
            (a, beats(3, 8)),
            (c, beats(1, 4)),
            (d, beats(1, 4)),
            (e, beats(1, 8))
        ]
    );
    assert_eq!(
        timed(&session, 1)[..2],
        [(e, beats(1, 8)), (f, beats(1, 4))]
    );
    assert_eq!(keys.caret(&session, None), at(0, beats(3, 8)));
}

#[test]
fn dotted_in_a_full_bar_replaces_in_overwrite() {
    let (mut session, mut keys) = full_bar(font_or_skip!());
    let quarter = with(NoteValue::Quarter, EntryMode::Overwrite);
    let first = entered(tap(&mut session, &mut keys, A_KEY, quarter));

    entered(dot(
        &mut session,
        &mut keys,
        &first.entered,
        EntryMode::Overwrite,
    ));

    assert_eq!(
        timed(&session, 0),
        [
            (natural(Step::A, 4), beats(3, 8)),
            (None, beats(1, 8)),
            (natural(Step::E, 4), beats(1, 4)),
            (natural(Step::F, 4), beats(1, 4))
        ]
    );
    assert_eq!(keys.caret(&session, None), at(0, beats(3, 8)));
}

#[test]
fn dotted_over_a_barline_ties_in_insert_and_is_refused_in_overwrite() {
    let font = font_or_skip!();
    let mut score = treble(2);
    write(
        &mut score,
        0,
        0,
        vec![
            note(Step::C, NoteValue::Half),
            note(Step::D, NoteValue::Quarter),
            rest_of(NoteValue::Quarter),
        ],
    );
    let mut session = opened(score, font);
    let mut keys = KeyEntry::default();
    keys.start(&session, &[picked(&session, 0, 0, 2)], None, 0);
    let quarter = with(NoteValue::Quarter, EntryMode::Overwrite);
    let first = entered(tap(&mut session, &mut keys, A_KEY, quarter));
    let before = session.score().clone();
    let revision = session.revision();

    let refused = dot(
        &mut session,
        &mut keys,
        &first.entered,
        EntryMode::Overwrite,
    );

    assert_eq!(refused, Pressed::Refused);
    assert_eq!(session.score(), &before);
    assert_eq!(session.revision(), revision);

    let tied = entered(dot(
        &mut session,
        &mut keys,
        &first.entered,
        EntryMode::Insert,
    ));

    let pieces = [picked(&session, 0, 0, 2), picked(&session, 0, 1, 0)];
    assert_eq!(tied.entered, pieces);
    assert_eq!(pieces[..1], first.entered);
    assert!(session.score().parts[0].spanners.iter().any(|spanner| {
        spanner.kind == SpannerKind::Tie && [spanner.from, spanner.to] == pieces
    }));
    assert_eq!(timed(&session, 1)[0].1, beats(1, 8));
    assert_eq!(keys.caret(&session, None), at(1, beats(1, 8)));

    // The dot comes off both pieces, and an undo brings back both, with the
    // caret past the second.
    let plain = entered(dot(
        &mut session,
        &mut keys,
        &tied.entered,
        EntryMode::Insert,
    ));

    assert_eq!(plain.entered, first.entered);
    assert!(session.score().parts[0].spanners.is_empty());
    assert_eq!(timed(&session, 0)[2].1, beats(1, 4));
    assert_eq!(keys.caret(&session, None), at(1, zero()));
    session.undo().expect("a dot to undo");
    assert_eq!(keys.caret(&session, None), at(1, beats(1, 8)));
}

#[test]
fn dotted_twice_is_as_before() {
    let (mut session, mut keys) = full_bar(font_or_skip!());
    let quarter = with(NoteValue::Quarter, EntryMode::Insert);
    let first = entered(tap(&mut session, &mut keys, A_KEY, quarter));
    let plain = [timed(&session, 0), timed(&session, 1)];

    for _ in 0..2 {
        let dotted = entered(dot(
            &mut session,
            &mut keys,
            &first.entered,
            EntryMode::Insert,
        ));
        let back = entered(dot(
            &mut session,
            &mut keys,
            &dotted.entered,
            EntryMode::Insert,
        ));

        assert_eq!(back.entered, first.entered);
        assert_eq!([timed(&session, 0), timed(&session, 1)], plain);
        assert_eq!(session.score().parts[0].staves[0].measures.len(), 2);
    }
}

#[test]
fn dotted_rest() {
    let font = font_or_skip!();
    let score = blank(vec![Clef::TREBLE], TimeSignature::new(3, 4), 2);
    let mut session = opened(score, font);
    let mut keys = started(&session);
    let half = with(NoteValue::Half, EntryMode::Overwrite);
    let rest = entered(keys.rest(&mut session, half).expect("a good batch"));

    // The dotted half fills the bar, so it is written as a whole-bar rest.
    let dotted = entered(dot(
        &mut session,
        &mut keys,
        &rest.entered,
        EntryMode::Overwrite,
    ));

    assert_eq!(dotted.entered, rest.entered);
    assert!(matches!(
        events(&session, 0, 0),
        [Event::Rest(rest)] if rest.duration == Duration::Measure
    ));

    let back = entered(dot(
        &mut session,
        &mut keys,
        &dotted.entered,
        EntryMode::Overwrite,
    ));

    assert_eq!(back.entered, rest.entered);
    assert_eq!(
        timed(&session, 0),
        [(None, beats(1, 2)), (None, beats(1, 4))]
    );
}

#[test]
fn dotted_chord_of_held_keys() {
    let (mut session, mut keys) = full_bar(font_or_skip!());
    hold(&mut session, &mut keys, 60);
    let chord = entered(hold(&mut session, &mut keys, 64));
    let ids = note_ids(&session, 0, 0);

    let dotted = entered(dot(
        &mut session,
        &mut keys,
        &chord.entered,
        EntryMode::Overwrite,
    ));

    assert_eq!(dotted.entered, ids);
    assert_eq!(
        chords(&session, 0)[0],
        [natural(Step::C, 4), natural(Step::E, 4)]
    );
    assert_eq!(timed(&session, 0)[0].1, beats(3, 8));
    assert_eq!(timed(&session, 0)[1].1, beats(1, 8));
}

#[test]
fn dotted_in_an_added_bar() {
    for mode in [EntryMode::Overwrite, EntryMode::Insert] {
        let font = font_or_skip!();
        let mut session = opened(treble(1), font);
        let mut keys = started(&session);
        let quarter = with(NoteValue::Quarter, mode);
        for _ in 0..4 {
            tap(&mut session, &mut keys, 60, quarter);
        }
        let added = entered(tap(&mut session, &mut keys, A_KEY, quarter));
        assert_eq!(session.score().parts[0].staves[0].measures.len(), 2);

        let dotted = entered(dot(&mut session, &mut keys, &added.entered, mode));

        assert_eq!(dotted.entered, added.entered, "{mode:?}");
        assert_eq!(session.score().parts[0].staves[0].measures.len(), 2);
        assert_eq!(
            timed(&session, 1)[0],
            (natural(Step::A, 4), beats(3, 8)),
            "{mode:?}"
        );
        assert_eq!(keys.caret(&session, None), at(1, beats(3, 8)), "{mode:?}");
    }
}

#[test]
fn dotted_after_another_edit_is_as_while_selecting() {
    let font = font_or_skip!();
    let quarter = with(NoteValue::Quarter, EntryMode::Insert);
    let ignored = |session: &mut Session, keys: &mut KeyEntry, ids: &[Id], why: &str| {
        let before = session.score().clone();
        assert_eq!(
            dot(session, keys, ids, EntryMode::Insert),
            Pressed::Ignored,
            "{why}"
        );
        assert_eq!(session.score(), &before, "{why}");
    };

    let (mut session, mut keys) = full_bar(font);
    let first = entered(tap(&mut session, &mut keys, A_KEY, quarter)).entered;
    let other = picked(&session, 0, 0, 1);
    ignored(&mut session, &mut keys, &[other], "another note selected");
    let commands = session.rest_toggle(&first).expect("a note to silence");
    let changed = session.apply(commands).expect("a good batch");
    ignored(&mut session, &mut keys, &first, "edited since");
    // The rest made of the note is not one that was entered.
    keys.rewritten(&session, &changed.added);
    ignored(&mut session, &mut keys, &changed.added, "a toggled rest");

    // A note added to a chord that stood before is no entry of the chord.
    let (mut session, mut keys) = full_bar(font_or_skip!());
    let held = note_ids(&session, 0, 0);
    let Event::Chord(chord) = events(&session, 0, 0)[0].clone() else {
        unreachable!("the bar is full of notes")
    };
    session
        .apply(vec![Command::InsertNote {
            chord: chord.id,
            index: 1,
            note: Note::new(Pitch::new(Step::G, 0, 4)),
        }])
        .expect("a good batch");
    keys.entered(&session, &held);
    ignored(&mut session, &mut keys, &held, "a note added to a chord");

    let (mut session, mut keys) = full_bar(font_or_skip!());
    let first = entered(tap(&mut session, &mut keys, A_KEY, quarter)).entered;
    keys.step(&session, Some(first[0]), Toward::Next, None);
    keys.step(&session, None, Toward::Previous, None);
    ignored(&mut session, &mut keys, &first, "an arrow since");
}

#[test]
fn dotted_makes_one_undo_step() {
    let (mut session, mut keys) = full_bar(font_or_skip!());
    let quarter = with(NoteValue::Quarter, EntryMode::Insert);
    let first = entered(tap(&mut session, &mut keys, A_KEY, quarter));
    let plain = session.score().clone();
    entered(dot(
        &mut session,
        &mut keys,
        &first.entered,
        EntryMode::Insert,
    ));
    let dotted = session.score().clone();

    session.undo().expect("a dot to undo");
    assert_eq!(session.score(), &plain);
    assert_eq!(keys.caret(&session, None), at(0, beats(1, 4)));
    session.redo().expect("a dot to redo");
    assert_eq!(session.score(), &dotted);
    assert_eq!(keys.caret(&session, None), at(0, beats(3, 8)));
    for _ in 0..2 {
        session.undo().expect("the dot, then the key");
    }
    assert!(!session.can_undo());
}

#[test]
fn previous_measure_takes_the_caret_to_the_first_note() {
    let font = font_or_skip!();
    let mut session = opened(treble(2), font);
    let mut keys = started(&session);
    for key in [60, 62, 64] {
        tap(
            &mut session,
            &mut keys,
            key,
            with(NoteValue::Quarter, EntryMode::Insert),
        );
    }
    let first = picked(&session, 0, 0, 0);
    let third = picked(&session, 0, 0, 2);
    assert_eq!(keys.caret(&session, None), at(0, beats(3, 4)));

    let found = keys.step(&session, Some(third), Toward::PreviousMeasure, None);

    assert_eq!(found, Some(first));
    assert_eq!(keys.caret(&session, None), at(0, zero()));
    assert_eq!(
        keys.step(&session, Some(first), Toward::PreviousMeasure, None),
        None
    );
    assert_eq!(keys.caret(&session, None), at(0, zero()));
}

/// Two staves in 3/4 whose first bar is a quarter long: a note on the upper
/// one, and a whole-bar rest on the lower, as files often write a pickup.
fn with_pickup() -> Score {
    let mut score = blank(
        vec![Clef::TREBLE, Clef::TREBLE],
        TimeSignature::new(3, 4),
        3,
    );
    score.parts[0].staves[0].measures[0].voices[0].events = vec![note(Step::C, NoteValue::Quarter)];
    score.assign_ids();
    score
}

/// How long each voice of a bar of a staff runs, a whole-bar rest left out.
fn voices_run(session: &Session, staff: usize, measure: usize) -> Vec<(u8, Beats)> {
    let time = TimeSignature::new(3, 4);
    session.score().parts[0].staves[staff].measures[measure]
        .voices
        .iter()
        .filter(|voice| {
            !matches!(voice.events.as_slice(), [Event::Rest(rest)] if rest.duration == Duration::Measure)
        })
        .map(|voice| (voice.number, voice.length(&time)))
        .collect()
}

/// A click at `onset` of a bar, as the pointer makes it.
fn put_at(
    session: &Session,
    staff: usize,
    measure: usize,
    onset: Beats,
    voice: u8,
    value: NoteValue,
    mode: EntryMode,
) -> Option<Entry> {
    let spot = Spot {
        part: 0,
        staff,
        measure,
        position: MIDDLE_POSITION,
        before: onset,
        after: onset,
        across: 0.0,
    };
    session.entry(spot, Some(voice), note(Step::E, value), mode)
}

/// The places a voice may be entered into the pickup: a second voice beside the
/// note, and the staff that holds a whole-bar rest.
const BESIDE_A_PICKUP: [(usize, u8); 2] = [(0, 2), (1, 1)];

#[test]
fn short_bar_takes_keys_up_to_its_own_length() {
    let _font = font_or_skip!();
    use NoteValue::Quarter;
    for mode in [EntryMode::Insert, EntryMode::Overwrite] {
        for (staff, voice) in BESIDE_A_PICKUP {
            let mut session = opened(with_pickup(), font_or_skip!());
            let start = pick(&events(&session, staff, 0)[0]);
            let mut keys = KeyEntry::default();
            keys.start(&session, &[start], None, 0);
            let with = With {
                value: Quarter,
                voice: Some(voice),
                mode,
            };
            for key in [62, 64, 65] {
                entered(tap(&mut session, &mut keys, key, with));
            }

            let what = format!("{mode:?} staff {staff}");
            let held = |bar| {
                voices_run(&session, staff, bar)
                    .into_iter()
                    .find(|held| held.0 == voice)
            };
            assert_eq!(held(0), Some((voice, beats(1, 4))), "{what}");
            assert_eq!(held(1), Some((voice, beats(3, 4))), "{what}");
        }
    }
}

#[test]
fn short_bar_takes_clicks_up_to_its_own_length() {
    let _font = font_or_skip!();
    use NoteValue::{Half, Quarter};
    for mode in [EntryMode::Insert, EntryMode::Overwrite] {
        for (staff, voice) in BESIDE_A_PICKUP {
            let what = format!("{mode:?} staff {staff}");
            let mut session = opened(with_pickup(), font_or_skip!());
            let entry = put_at(&session, staff, 0, zero(), voice, Quarter, mode).expect("room");
            session.apply(entry.commands).expect("a good batch");
            let held = voices_run(&session, staff, 0);
            assert!(held.contains(&(voice, beats(1, 4))), "{what}: {held:?}");

            // Longer than the bar: cut and tied into the next, or refused.
            let session = opened(with_pickup(), font_or_skip!());
            let entry = put_at(&session, staff, 0, zero(), voice, Half, mode);
            assert_eq!(entry.is_some(), mode == EntryMode::Insert, "{what}");
        }
    }
}

#[test]
fn short_bar_is_not_lengthened_by_insert_or_a_dot() {
    let _font = font_or_skip!();
    use NoteValue::Quarter;
    for before in [zero(), beats(1, 4)] {
        let mut session = opened(with_pickup(), font_or_skip!());
        let entry = session
            .entry_at(
                at(0, before).expect("a place"),
                Some(1),
                note(Step::D, Quarter),
                EntryMode::Insert,
            )
            .expect("room in the next bar");
        session.apply(entry.commands).expect("a good batch");
        assert_eq!(voices_run(&session, 0, 0), [(1, beats(1, 4))]);
        assert_eq!(voices_run(&session, 0, 1), [(1, beats(3, 4))]);
    }

    for mode in [EntryMode::Insert, EntryMode::Overwrite] {
        for (staff, voice) in BESIDE_A_PICKUP {
            let mut session = opened(with_pickup(), font_or_skip!());
            let mut keys = KeyEntry::default();
            keys.start(&session, &[pick(&events(&session, staff, 0)[0])], None, 0);
            let with = With {
                value: Quarter,
                voice: Some(voice),
                mode,
            };
            let ids = entered(tap(&mut session, &mut keys, 62, with)).entered;
            let pressed = keys.dot(&mut session, &ids, mode).expect("a good batch");

            let what = format!("{mode:?} staff {staff}");
            assert_eq!(
                matches!(pressed, Pressed::Entered(_)),
                mode == EntryMode::Insert,
                "{what}: {pressed:?}"
            );
            let held = voices_run(&session, staff, 0);
            assert!(held.contains(&(voice, beats(1, 4))), "{what}: {held:?}");
        }
    }
}

#[test]
fn short_bar_in_the_middle_is_not_filled_by_a_push() {
    let _font = font_or_skip!();
    use NoteValue::{Half, Quarter};
    // A bar split at a repeat: two quarters, then one.
    let mut score = blank(vec![Clef::TREBLE], TimeSignature::new(3, 4), 3);
    write(
        &mut score,
        0,
        0,
        vec![note(Step::C, Half), note(Step::D, Quarter)],
    );
    write(
        &mut score,
        0,
        1,
        vec![note(Step::E, Quarter), note(Step::F, Quarter)],
    );
    write(
        &mut score,
        0,
        2,
        vec![note(Step::G, Quarter), rest_of(Half)],
    );
    let mut session = opened(score, font_or_skip!());

    let entry = session
        .entry_at(
            at(0, zero()).expect("a place"),
            Some(1),
            note(Step::A, Quarter),
            EntryMode::Insert,
        )
        .expect("room in the last bar");
    session.apply(entry.commands).expect("a good batch");

    assert_eq!(voices_run(&session, 0, 0), [(1, beats(3, 4))]);
    assert_eq!(voices_run(&session, 0, 1), [(1, beats(1, 2))]);
    assert_eq!(voices_run(&session, 0, 2), [(1, beats(3, 4))]);
}
