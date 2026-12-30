//! What the preview shows, held against what the click then engraves.

use otofu_document::Document;
use otofu_drawlist::{DrawItem, Glyph, Line, Point};
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::StaffLayout;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Beats, Blank, Chord, Clef, Duration, Event, Id, Key, Located, Note, NotePlacement,
    NoteValue, Pitch, Rest, Score, Spanner, SpannerKind, Step, TimeSignature, Transpose, Voice,
};
use otofu_session::{Aim, Entry, EntryMode, KeyEntry, Session, View, With};

fn font() -> Option<SmuflFont> {
    let assets = otofu_font::assets_dir()?;
    Some(SmuflFont::load_bravura(&assets).expect("assets are there but unreadable"))
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % bound
    }
}

fn chord(step: Step, octave: i8, value: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(step, 0, octave),
        Duration::new(value),
    ))
}

fn rest(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

fn blank(clefs: &[Clef], fifths: i8) -> Score {
    Score::blank(&Blank {
        clefs: clefs.to_vec(),
        key: Key::Fifths(fifths),
        time: TimeSignature::new(4, 4),
        measures: 4,
    })
}

/// Treble and bass in D, with a clef change inside a bar, two voices, ledger
/// notes, an octave line and a note with a sharp against the key.
fn piano() -> Score {
    let mut score = blank(&[Clef::TREBLE, Clef::BASS], 2);
    let staff = &mut score.parts[0].staves;
    staff[0].measures[0].voices[0].events = vec![
        chord(Step::F, 4, NoteValue::Quarter),
        chord(Step::A, 5, NoteValue::Eighth),
        chord(Step::C, 4, NoteValue::Eighth),
        rest(NoteValue::Half),
    ];
    // Naturals against the key, so that a note entered after one needs a sign.
    for event in &mut staff[0].measures[0].voices[0].events {
        if let Event::Chord(chord) = event {
            chord.notes[0].accidental = Some(Accidental::Natural);
        }
    }
    let mut changed = chord(Step::D, 5, NoteValue::Half);
    *changed.clef_change_mut() = Some(Clef::BASS);
    staff[0].measures[1].voices[0].events = vec![chord(Step::G, 4, NoteValue::Half), changed];
    staff[0].measures[2].voices[0].events = vec![
        chord(Step::E, 5, NoteValue::Half),
        chord(Step::D, 5, NoteValue::Quarter),
        rest(NoteValue::Quarter),
    ];
    staff[0].measures[2].voices.push(Voice {
        number: 2,
        events: vec![
            chord(Step::F, 4, NoteValue::Quarter),
            rest(NoteValue::Quarter),
            chord(Step::C, 5, NoteValue::Half),
        ],
    });
    staff[1].measures[0].voices[0].events = vec![
        chord(Step::D, 3, NoteValue::Half),
        chord(Step::C, 2, NoteValue::Quarter),
        rest(NoteValue::Quarter),
    ];
    score.assign_ids();
    let first = |bar: usize| score.parts[0].staves[0].measures[bar].voices[0].events[0].id();
    let (from, to) = (first(2), first(2));
    score.parts[0].spanners.push(Spanner::new(
        SpannerKind::OctaveLine { octaves: 1 },
        from,
        to,
    ));
    score.assign_ids();
    score
}

fn drums() -> Score {
    let mut score = blank(&[Clef::PERCUSSION], 0);
    score.parts[0].staves[0].measures[1].voices[0].events = [Step::F, Step::C, Step::G, Step::E]
        .map(|step| {
            Event::Chord(Chord {
                notes: vec![Note::placed(NotePlacement::Unpitched {
                    display: Some((step, 5)),
                    sound: None,
                })],
                ..Chord::single(Pitch::new(step, 0, 5), Duration::new(NoteValue::Quarter))
            })
        })
        .to_vec();
    score.assign_ids();
    score
}

/// A B flat instrument, whose written key has two sharps more than it sounds.
fn clarinet() -> Score {
    let mut score = blank(&[Clef::TREBLE], 1);
    score.parts[0].transpose = Some(Transpose {
        diatonic: -1,
        chromatic: -2,
        octave_change: 0,
    });
    score.parts[0].staves[0].measures[1].voices[0].events = vec![
        chord(Step::F, 4, NoteValue::Quarter),
        chord(Step::B, 4, NoteValue::Quarter),
        chord(Step::G, 4, NoteValue::Half),
    ];
    score.assign_ids();
    score
}

fn alto() -> Score {
    let mut score = blank(&[Clef::ALTO], -3);
    score.parts[0].staves[0].measures[0].voices[0].events = vec![
        chord(Step::C, 4, NoteValue::Eighth),
        chord(Step::D, 4, NoteValue::Eighth),
        chord(Step::E, 4, NoteValue::Quarter),
        rest(NoteValue::Half),
    ];
    score.assign_ids();
    score
}

/// Ten bars of quarters under an octave line and a tie across a barline, so
/// that an entry has bars after it that the preview does not read.
fn long() -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        key: Key::Fifths(1),
        time: TimeSignature::new(4, 4),
        measures: 10,
    });
    for (number, measure) in score.parts[0].staves[0].measures.iter_mut().enumerate() {
        measure.voices[0].events = [Step::G, Step::A, Step::B, Step::G]
            .map(|step| chord(step, 4, NoteValue::Quarter))
            .to_vec();
        // Room that takes a push.
        if number % 4 == 3 {
            measure.voices[0].events.truncate(2);
            measure.voices[0].events.push(rest(NoteValue::Half));
        }
    }
    let mut lower = rest(NoteValue::Half);
    *lower.clef_change_mut() = Some(Clef::TREBLE);
    score.parts[0].staves[1].measures[1].voices[0].events = vec![rest(NoteValue::Half), lower];
    score.assign_ids();
    let id = |bar: usize, event: usize| {
        score.parts[0].staves[0].measures[bar].voices[0].events[event].id()
    };
    let events = |bar: usize| &score.parts[0].staves[0].measures[bar].voices[0].events;
    // A tie joins notes, an octave line events.
    let head = |event: &Event| match event {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("a chord"),
    };
    let (from, to) = (id(1, 2), id(7, 1));
    let (tied, into) = (head(&events(4)[3]), head(&events(5)[0]));
    score.parts[0].spanners.push(Spanner::new(
        SpannerKind::OctaveLine { octaves: 1 },
        from,
        to,
    ));
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Tie, tied, into));
    score.assign_ids();
    score
}

/// Fourteen bars with no rest to take a push, under an octave line that starts
/// and ends far from most of them, with a sign against the key in each.
fn dense() -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        key: Key::Fifths(1),
        time: TimeSignature::new(4, 4),
        measures: 14,
    });
    for measure in &mut score.parts[0].staves[0].measures {
        measure.voices[0].events = [Step::F, Step::A, Step::C, Step::E]
            .map(|step| {
                let mut note = chord(step, 5, NoteValue::Quarter);
                if let Event::Chord(chord) = &mut note
                    && step == Step::F
                {
                    chord.notes[0].accidental = Some(Accidental::Natural);
                }
                note
            })
            .to_vec();
    }
    score.assign_ids();
    let id = |bar: usize| score.parts[0].staves[0].measures[bar].voices[0].events[0].id();
    let (from, to) = (id(1), id(12));
    score.parts[0].spanners.push(Spanner::new(
        SpannerKind::OctaveLine { octaves: 1 },
        from,
        to,
    ));
    score.assign_ids();
    score
}

/// [`dense`] with a closing clef on every bar but the last, which an entry
/// that appends bars minds in the last of all.
fn closed() -> Score {
    let mut score = dense();
    for measure in &mut score.parts[0].staves[0].measures[..13] {
        measure.closing_clef = Some(Clef::TREBLE);
    }
    score
}

/// Two parts, the second a B flat instrument, for a part view.
fn duo() -> Score {
    let mut score = long();
    let mut second = clarinet().parts.remove(0);
    let bars = score.measure_count();
    second.staves[0]
        .measures
        .resize_with(bars, Default::default);
    for measure in &mut second.staves[0].measures {
        if measure.voices.is_empty() {
            measure.voices = vec![Voice {
                number: 1,
                events: vec![rest(NoteValue::Whole)],
            }];
        }
    }
    // Ids of their own, past those of the first part.
    second.id = Id::UNASSIGNED;
    for staff in &mut second.staves {
        staff.id = Id::UNASSIGNED;
        for measure in &mut staff.measures {
            measure.id = Id::UNASSIGNED;
            for event in measure
                .voices
                .iter_mut()
                .flat_map(|voice| &mut voice.events)
            {
                match event {
                    Event::Rest(rest) => rest.id = Id::UNASSIGNED,
                    Event::Chord(chord) => {
                        chord.id = Id::UNASSIGNED;
                        for note in &mut chord.notes {
                            note.id = Id::UNASSIGNED;
                        }
                    }
                }
            }
        }
    }
    score.parts.push(second);
    score.assign_ids();
    score
}

/// Each bar opens with a sharpened chord, after which a note on one of its
/// lines needs a natural.
fn signed() -> Score {
    let mut score = blank(&[Clef::TREBLE], 0);
    for measure in &mut score.parts[0].staves[0].measures {
        let mut sharps =
            Chord::single(Pitch::new(Step::F, 0, 4), Duration::new(NoteValue::Quarter));
        sharps.notes = [(Step::F, 4), (Step::A, 4), (Step::C, 5), (Step::E, 5)]
            .map(|(step, octave)| {
                let mut note = Note::new(Pitch::altered(step, 1, octave));
                note.accidental = Some(Accidental::Sharp);
                note
            })
            .to_vec();
        measure.voices[0].events = vec![
            Event::Chord(sharps),
            rest(NoteValue::Quarter),
            rest(NoteValue::Half),
        ];
    }
    score.assign_ids();
    score
}

/// With its empty bars shown one by one, as a new score is.
fn opened(score: Score, font: SmuflFont) -> Session {
    let mut options = EngraveOptions::default();
    options.rests.consolidate = false;
    Session::open(Document::new(score, options), font, Box::new(NominalText))
}

/// The staff of the first page drawing `measure`.
fn staff_of(session: &Session, part: usize, staff: usize, measure: usize) -> &StaffLayout {
    session.layout().pages[0]
        .systems
        .iter()
        .flat_map(|system| &system.staves)
        .find(|drawn| {
            (drawn.part, drawn.staff) == (part, staff)
                && drawn.measures.iter().any(|held| held.index == measure)
        })
        .expect("the measure is drawn")
}

/// The ink of the engraved page that names `id`.
fn drawn(session: &Session, id: Id) -> Vec<DrawItem> {
    session
        .draw(0)
        .expect("a page")
        .items
        .iter()
        .filter(|item| {
            item.source
                .is_some_and(|source| source.id == id.number() && source.nth == 0)
        })
        .map(|item| item.draw.clone())
        .collect()
}

fn glyphs(items: &[DrawItem]) -> Vec<&Glyph> {
    items
        .iter()
        .filter_map(|item| match item {
            DrawItem::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .collect()
}

/// The stem of a chord's ink: the upright line, and whether it goes up.
fn stem_of(items: &[DrawItem]) -> Option<(&Line, bool)> {
    items.iter().find_map(|item| match item {
        DrawItem::Line(line) if line.from.x == line.to.x => Some((line, line.to.y < line.from.y)),
        _ => None,
    })
}

struct Trial {
    page_point: Point,
    aim: Aim,
}

fn random(rng: &mut Rng, session: &Session) -> Trial {
    let page = &session.layout().pages[0];
    let staves: Vec<&StaffLayout> = page
        .systems
        .iter()
        .flat_map(|system| &system.staves)
        .collect();
    let staff = staves[rng.below(staves.len())];
    let left = staff.measures.first().expect("a measure").left;
    let right = staff.measures.last().expect("a measure").right;
    let x = left + (right - left) * rng.below(1000) as f32 / 1000.0;
    // From four ledger lines above to four below.
    let y = staff.top - 4.0 + rng.below(25) as f32 * 0.5;
    let value = [
        NoteValue::Whole,
        NoteValue::Half,
        NoteValue::Quarter,
        NoteValue::Eighth,
        NoteValue::Sixteenth,
    ][rng.below(5)];
    let kind = rng.below(8);
    Trial {
        page_point: Point::new(x, y),
        aim: Aim {
            with: With {
                value: if kind >= 5 { NoteValue::Eighth } else { value },
                voice: [None, None, Some(1), Some(2)][rng.below(4)],
                mode: [EntryMode::Insert, EntryMode::Overwrite][rng.below(2)],
            },
            rest: kind == 3,
            gracing: kind >= 5,
            additive: kind == 4 || (kind >= 5 && rng.below(3) == 0),
        },
    }
}

/// The click itself, as the front ends make it.
fn click(keys: &KeyEntry, session: &mut Session, trial: &Trial) -> Option<Entry> {
    let Trial {
        page_point: point,
        aim,
    } = *trial;
    let With { value, voice, .. } = aim.with;
    let entry = if aim.gracing {
        session.gracing(0, point, value, voice, aim.additive).ok()
    } else if aim.additive {
        session.chording(0, point, voice)
    } else {
        keys.placing(session, 0, point, aim.with, aim.rest)
    };
    entry.filter(|entry| session.apply(entry.commands.clone()).is_ok())
}

#[derive(Default)]
struct Seen {
    notes: usize,
    rests: usize,
    joined: usize,
    graces: usize,
    accidentals: usize,
    ledgers: usize,
    flags: usize,
    nothing: usize,
}

fn run(score: fn() -> Score, seed: u64, trials: usize, seen: &mut Seen) {
    let Some(mut font) = font() else {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    };
    let mut rng = Rng(seed);
    for trial_number in 0..trials {
        let mut session = opened(score(), font);
        // A part on its own, on every other trial of a score with two.
        if let [_, second] = &session.score().parts[..]
            && trial_number % 2 == 1
        {
            let part = second.id;
            session
                .set_view(View::Part(part))
                .expect("the part is there");
        }
        let trial = random(&mut rng, &session);
        let keys = KeyEntry::default();
        let aim = trial.aim;
        let told = format!(
            "seed {seed} trial {trial_number} at {:?} {aim:?}",
            trial.page_point
        );

        let before = (session.revision(), session.score().clone());
        let preview = keys.preview(&mut session, 0, trial.page_point, aim);
        assert_eq!(
            (session.revision(), session.score().clone()),
            before,
            "the preview changed the score: {told}"
        );

        // What the page draws now, which the ghost's place is read against.
        let tops: Vec<(usize, usize, Vec<usize>, f32)> = session.layout().pages[0]
            .systems
            .iter()
            .flat_map(|system| &system.staves)
            .map(|staff| {
                let measures = staff.measures.iter().map(|held| held.index).collect();
                (staff.part, staff.staff, measures, staff.top)
            })
            .collect();
        let old = session.layout().clone();
        let bars = session.score().measure_count();

        let Some(entry) = click(&keys, &mut session, &trial) else {
            assert!(preview.is_empty(), "a preview and no entry: {told}");
            seen.nothing += 1;
            font = session.into_font();
            continue;
        };
        let score = session.score();
        let (id, at, grace) = entry
            .entered
            .iter()
            .find_map(|&id| match score.locate(id)? {
                Located::Note { event, .. } | Located::Rest(event) if !aim.gracing => {
                    Some((id, event, None))
                }
                Located::GraceNote { event, grace, .. } if aim.gracing => {
                    Some((id, event, Some(grace)))
                }
                _ => None,
            })
            .expect("the entry names what it entered");
        if at.measure >= bars {
            assert!(preview.is_empty(), "{told}");
            seen.nothing += 1;
            font = session.into_font();
            continue;
        }
        let event = score.event(at).expect("the event").clone();
        // A rest for a whole bar of a gathered rest changes nothing there.
        let mut starts: Vec<usize> = tops
            .iter()
            .flat_map(|(_, _, measures, _)| measures.iter().copied())
            .collect();
        starts.sort_unstable();
        starts.dedup();
        let held = *starts
            .iter()
            .rev()
            .find(|&&first| first <= at.measure)
            .expect("the bar was drawn");
        let gathered = starts
            .iter()
            .find(|&&first| first > held)
            .map_or(bars, |&next| next)
            > held + 1;
        if gathered && matches!(&event, Event::Rest(rest) if rest.duration == Duration::Measure) {
            assert!(preview.is_empty(), "a rest over a gathered one: {told}");
            seen.nothing += 1;
            font = session.into_font();
            continue;
        }
        let top_before = tops
            .iter()
            .find(|(part, staff, measures, _)| {
                (*part, *staff) == (at.part, at.staff) && measures.contains(&held)
            })
            .expect("the bar was drawn")
            .3;
        let top_after = staff_of(&session, at.part, at.staff, at.measure).top;
        let engraved = drawn(&session, id);
        // A rest two voices share is drawn once, for the first of them.
        if engraved.is_empty() {
            assert!(preview.is_empty(), "nothing engraved: {told}");
            font = session.into_font();
            continue;
        }
        assert!(!preview.is_empty(), "no preview of an entry: {told}");

        // Every glyph of the note or rest is in the preview, at its height.
        let ghost = glyphs(&preview);
        for glyph in glyphs(&engraved) {
            // A clef change the event carries is on the page already.
            if (0xE050..0xE080).contains(&u32::from(glyph.codepoint)) {
                continue;
            }
            let height = glyph.origin.y - top_after;
            assert!(
                ghost.iter().any(|held| held.codepoint == glyph.codepoint
                    && held.scale == glyph.scale
                    && (held.origin.y - top_before - height).abs() < 0.01),
                "{:?} at {height} is not previewed, {ghost:?}: {told}",
                glyph.codepoint
            );
        }

        // The head, or the rest, stands on the column of its moment.
        let measure = &score.parts[at.part].staves[at.staff].measures[at.measure];
        let time = TimeSignature::new(4, 4);
        let onset: Beats = measure.voices[at.voice].events[..at.event]
            .iter()
            .map(|held| held.whole_notes(&time))
            .sum();
        let drawn_before = old.pages[0]
            .systems
            .iter()
            .flat_map(|system| &system.staves)
            .filter(|staff| (staff.part, staff.staff) == (at.part, at.staff))
            .flat_map(|staff| &staff.measures)
            .find(|drawn| drawn.index == held)
            .expect("the bar was drawn");
        let first = ghost.first().copied();
        if let Some(head) = first {
            assert!(
                head.origin.x > drawn_before.left - 3.0 && head.origin.x < drawn_before.right + 1.0,
                "out of the bar: {told}"
            );
        }
        let column = drawn_before
            .columns
            .iter()
            .find(|column| column.onset == onset && onset < drawn_before.length);
        let one_voice = measure.voices.len() == 1;
        let new_note = !aim.gracing && !aim.additive && !aim.rest;
        if let (Some(column), Some(head), true) = (column, first, one_voice && new_note) {
            assert!(
                (head.origin.x - column.x).abs() < 0.01,
                "head at {} for the column at {}: {told}",
                head.origin.x,
                column.x
            );
        }

        match &event {
            Event::Rest(_) => seen.rests += 1,
            Event::Chord(chord) => {
                let engraved_chord = drawn(&session, chord.id);
                let ghost_ledgers = preview
                    .iter()
                    .filter(|item| matches!(item, DrawItem::Line(line) if line.from.y == line.to.y))
                    .count();
                seen.ledgers += usize::from(ghost_ledgers > 0);
                for item in &preview {
                    let DrawItem::Line(line) = item else { continue };
                    if line.from.y != line.to.y {
                        continue;
                    }
                    let height = line.from.y - top_before;
                    let under = chord
                        .graces
                        .iter()
                        .flat_map(|held| drawn(&session, held.id))
                        .chain(engraved_chord.clone());
                    assert!(
                        under.into_iter().any(|item| matches!(item,
                            DrawItem::Line(held) if held.from.y == held.to.y
                                && (held.from.y - top_after - height).abs() < 0.01)),
                        "no ledger line at {height}: {told}"
                    );
                }
                if grace.is_some() {
                    seen.graces += 1;
                } else if aim.additive {
                    seen.joined += 1;
                } else {
                    seen.notes += 1;
                    // The new note alone or with the graces it took.
                    let beamed = otofu_engrave::beam::groups(&measure.voices[at.voice], &time)
                        .iter()
                        .any(|group| group.events.contains(&at.event));
                    if let Some((_, up)) = stem_of(&engraved_chord) {
                        let (_, ghost_up) = stem_of(&preview).expect("a stem in the preview");
                        if !beamed {
                            assert_eq!(ghost_up, up, "stem: {told}");
                            let flags = |items: &[DrawItem]| -> Vec<char> {
                                glyphs(items)
                                    .iter()
                                    .filter(|glyph| {
                                        (0xE240..0xE260).contains(&u32::from(glyph.codepoint))
                                    })
                                    .map(|glyph| glyph.codepoint)
                                    .collect()
                            };
                            assert_eq!(flags(&preview), flags(&engraved_chord), "flag: {told}");
                            seen.flags += usize::from(!flags(&preview).is_empty());
                        }
                    }
                }
                seen.accidentals += usize::from(
                    glyphs(&preview)
                        .iter()
                        .any(|glyph| (0xE260..0xE270).contains(&u32::from(glyph.codepoint))),
                );
            }
        }
        font = session.into_font();
    }
}

#[test]
fn the_preview_shows_what_the_click_engraves() {
    let mut seen = Seen::default();
    type Run = (fn() -> Score, u64, usize);
    let scores: [Run; 9] = [
        (piano, 1, 600),
        (drums, 2, 150),
        (clarinet, 3, 200),
        (alto, 4, 200),
        (signed, 5, 300),
        (long, 6, 400),
        (duo, 7, 300),
        (dense, 8, 300),
        (closed, 9, 100),
    ];
    for (score, seed, trials) in scores {
        run(score, seed, trials, &mut seen);
    }
    if font().is_none() {
        return;
    }
    // The places are random, so that they reach each kind is checked.
    let Seen {
        notes,
        rests,
        joined,
        graces,
        accidentals,
        ledgers,
        flags,
        nothing,
    } = seen;
    eprintln!(
        "notes {notes} rests {rests} joined {joined} graces {graces} accidentals {accidentals} \
         ledgers {ledgers} flags {flags} nothing {nothing}"
    );
    assert!(notes > 100 && rests > 50 && joined > 30 && graces > 30);
    assert!(accidentals > 3 && ledgers > 50 && flags > 20 && nothing > 30);
}

#[test]
fn a_gathered_rest_takes_a_note_and_no_second_whole_rest() {
    let Some(font) = font() else {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    };
    let mut session = Session::open(
        Document::new(blank(&[Clef::TREBLE], 0), EngraveOptions::default()),
        font,
        Box::new(NominalText),
    );
    let staff = staff_of(&session, 0, 0, 0);
    let bar = staff.measures[0].clone();
    assert_eq!(staff.measures.len(), 1, "the bars are not gathered");
    let point = Point::new((bar.left + bar.right) * 0.5, staff.top + 2.0);
    let mut aim = Aim {
        with: With {
            value: NoteValue::Whole,
            voice: None,
            mode: EntryMode::Overwrite,
        },
        rest: true,
        gracing: false,
        additive: false,
    };
    assert!(
        KeyEntry::default()
            .preview(&mut session, 0, point, aim)
            .is_empty()
    );
    aim.rest = false;
    assert!(
        !KeyEntry::default()
            .preview(&mut session, 0, point, aim)
            .is_empty()
    );
}

#[test]
fn a_note_that_takes_a_waiting_grace_is_previewed() {
    let Some(font) = font() else {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    };
    let mut session = opened(blank(&[Clef::TREBLE], 0), font);
    let mut keys = KeyEntry::default();
    let staff = staff_of(&session, 0, 0, 0);
    let (x, top) = (staff.measures[0].columns[0].x + 0.5, staff.top);
    let with = |value| With {
        value,
        voice: None,
        mode: EntryMode::Overwrite,
    };
    let entry = keys
        .placing(
            &mut session,
            0,
            Point::new(x, top + 2.0),
            with(NoteValue::Eighth),
            false,
        )
        .expect("a note goes in");
    session.apply(entry.commands).expect("it applies");
    keys.entered(&session, &entry.entered);
    keys.grace(&mut session, &entry.entered, true)
        .expect("it waits");
    assert!(keys.grace_waits(&session, None));

    let staff = staff_of(&session, 0, 0, 0);
    let (point, top) = (
        Point::new(staff.measures[0].columns[0].x + 0.5, staff.top + 1.0),
        staff.top,
    );
    let aim = Aim {
        with: with(NoteValue::Half),
        rest: false,
        gracing: false,
        additive: false,
    };
    let before = session.score().clone();
    let preview = keys.preview(&mut session, 0, point, aim);
    assert_eq!(session.score(), &before);
    let entry = keys
        .placing(&mut session, 0, point, aim.with, false)
        .expect("the click enters");
    session.apply(entry.commands.clone()).expect("it applies");
    let main = entry
        .entered
        .iter()
        .find(|&&id| matches!(session.score().locate(id), Some(Located::Note { .. })))
        .copied()
        .expect("a main note");
    let height = |glyph: &Glyph, top: f32| glyph.origin.y - top;
    let new_top = staff_of(&session, 0, 0, 0).top;
    let engraved = drawn(&session, main);
    let [head] = glyphs(&engraved)[..] else {
        panic!("a head alone, {engraved:?}");
    };
    assert!(
        glyphs(&preview)
            .iter()
            .any(|ghost| ghost.codepoint == head.codepoint
                && ghost.scale == 1.0
                && (height(ghost, top) - height(head, new_top)).abs() < 0.01),
        "{preview:?}"
    );
}

#[test]
fn an_octave_line_that_spans_the_bars_read_still_counts() {
    let Some(font) = font() else {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    };
    let mut session = opened(dense(), font);
    // A bar in the middle of the line, far from both its ends.
    let bar = 6;
    let staff = staff_of(&session, 0, 0, bar);
    let held = staff
        .measures
        .iter()
        .find(|held| held.index == bar)
        .expect("the bar is drawn");
    // The third beat, on the line of the natural that opens the bar.
    let first = session.score().parts[0].staves[0].measures[bar].voices[0].events[0].clone();
    let Event::Chord(first) = first else {
        panic!("a chord");
    };
    let head = drawn(&session, first.notes[0].id);
    let height = glyphs(&head)
        .last()
        .expect("the head, after its sign")
        .origin
        .y;
    let point = Point::new(held.columns[2].x + 0.3, height);
    let preview = KeyEntry::default().preview(
        &mut session,
        0,
        point,
        Aim {
            with: With {
                value: NoteValue::Quarter,
                voice: None,
                mode: EntryMode::Overwrite,
            },
            rest: false,
            gracing: false,
            additive: false,
        },
    );
    // The F is F sharp by the key, and an octave up under the line, where the
    // natural before it was: the click prints the sharp.
    assert!(
        glyphs(&preview)
            .iter()
            .any(|glyph| glyph.codepoint == '\u{e262}'),
        "{preview:?}"
    );
}
