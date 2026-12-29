//! `transpose`: notes and chord names moved by an interval, with and without
//! the key.

use otofu_document::Document;
use otofu_font::SmuflFont;
use otofu_model::{
    Accidental, Clef, DirectionKind, Event, Harmony, Instrument, InstrumentSwitch, Key, Note,
    NotePlacement, Pitch, Score, Step, Transpose,
};
use otofu_text::{Finding, Outcome, check, edit_text, from_text, show};

macro_rules! font_or_skip {
    () => {
        if otofu_font::assets_dir().is_none() {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        }
    };
}

fn built(text: &str) -> Document {
    let score = from_text(text).unwrap_or_else(|findings| panic!("{}\n{text}", said(&findings)));
    Document::new(score, Default::default())
}

fn said(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

fn tried(document: &Document, script: &str) -> Result<Outcome, Vec<Finding>> {
    let assets = otofu_font::assets_dir().expect("assets");
    let font = SmuflFont::load_bravura(&assets).expect("assets are there but unreadable");
    edit_text(document.clone(), script, font)
}

/// The outcome of a script that is sound, on a score that has no error.
fn edited(document: &Document, script: &str) -> Outcome {
    let outcome =
        tried(document, script).unwrap_or_else(|findings| panic!("{}\n{script}", said(&findings)));
    let score = &outcome.document.score;
    let problems = otofu_document::lint(score);
    assert!(problems.is_empty(), "{problems:?}\n{script}");
    let errors: Vec<Finding> = check(score)
        .into_iter()
        .filter(|finding| finding.to_string().starts_with("error"))
        .collect();
    assert!(errors.is_empty(), "{}\n{script}", said(&errors));
    outcome
}

fn refused(document: &Document, script: &str) -> Vec<Finding> {
    match tried(document, script) {
        Ok(_) => panic!("not refused:\n{script}"),
        Err(findings) => findings,
    }
}

/// The bar line `show` writes for the bar at `index`, and the lines under it.
fn bar(document: &Document, index: usize) -> (String, Vec<String>) {
    let text = show(&document.score, index..index + 1, &[]);
    let mut lines = text.lines().skip_while(|line| !line.starts_with("bar "));
    let head = lines.next().unwrap_or_default().to_string();
    (head, lines.map(str::to_string).collect())
}

fn head(document: &Document, index: usize) -> String {
    bar(document, index).0
}

fn lines(document: &Document, index: usize) -> Vec<String> {
    bar(document, index).1
}

fn whole(document: &Document) -> String {
    show(&document.score, 0..document.score.measure_count(), &[])
}

/// The notes of one bar of a staff, graces first, in the order of the voices.
fn notes(score: &Score, part: usize, staff: usize, bar: usize) -> Vec<&Note> {
    score.parts[part].staves[staff].measures[bar]
        .voices
        .iter()
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            graces.chain(&chord.notes)
        })
        .collect()
}

fn signs(score: &Score, part: usize, staff: usize, bar: usize) -> Vec<Option<Accidental>> {
    notes(score, part, staff, bar)
        .iter()
        .map(|note| note.accidental)
        .collect()
}

/// What every note sounds, in the order of the score.
fn sounding(score: &Score) -> Vec<i32> {
    let mut sounds = Vec::new();
    for (part, held) in score.parts.iter().enumerate() {
        let transposes = held.transposes();
        for staff in 0..held.staves.len() {
            for (bar, &by) in transposes.iter().enumerate() {
                sounds.extend(
                    notes(score, part, staff, bar)
                        .iter()
                        .filter_map(|note| note.pitch())
                        .map(|pitch| Transpose::sounding_quarters(by, pitch).div_euclid(2)),
                );
            }
        }
    }
    sounds
}

fn moved_by(before: &Document, after: &Document, semitones: i32) {
    let wanted: Vec<i32> = sounding(&before.score)
        .iter()
        .map(|sound| sound + semitones)
        .collect();
    assert_eq!(sounding(&after.score), wanted);
}

/// What `edit` says went with a change.
fn lost(outcome: &Outcome) -> Vec<String> {
    outcome
        .notes
        .iter()
        .filter(|finding| finding.code == "lost")
        .map(|finding| format!("bar {}: {}", finding.bar.unwrap_or(0), finding.message))
        .collect()
}

const MINUET: &str = r#"part P1 "Piano" clefs=treble,bass
bar 1 key=G time=3/4
P1.1: D5/4!mf G4/8( A4 B4 C5)
P1.2: [G3 B3 D4]/2 A3/4
bar 2
P1.1: D5/4 G4!staccato G4!staccato
P1.2: B3/2.
bar 3
P1.1: E5/4 C5/8( D5 E5 F#5)
P1.2: C4/2.
bar 4
P1.1: G5/4 G4!staccato G4!staccato
P1.2: B3/2.
bar 5
P1.1: C5/4 D5/8( C5 B4 A4)
P1.2: A3/2.
bar 6
P1.1: B4/4 C5/8( B4 A4 G4)
P1.2: G3/2.
bar 7
P1.1: F#4/4 G4/8( A4 B4 G4)
P1.2: D4/4 B3 G3
bar 8
P1.1: A4/2.
P1.2: D4/4 D3/8 C4 B3 A3
"#;

#[test]
fn transpose_with_key() {
    font_or_skip!();
    let before = built(MINUET);
    let outcome = edited(&before, "transpose all -M2 with-key\n");
    let after = &outcome.document;
    assert_eq!(head(after, 0), "bar 1 key=1b time=3/4");
    assert!(
        lines(after, 0)[0].starts_with("P1.1: C5/4"),
        "{}",
        whole(after)
    );
    assert_eq!(lines(after, 2)[0], "P1.1: D5/4 Bb4/8( C5 D5 E5)");
    for staff in 0..2 {
        for bar in 0..8 {
            let signs = signs(&after.score, 0, staff, bar);
            assert!(signs.iter().all(Option::is_none), "bar {bar}: {signs:?}");
        }
    }
    moved_by(&before, after, -2);
    assert_eq!(lost(&outcome), Vec::<String>::new());

    // An octave leaves every signature, and the text of the bar lines.
    let after = edited(&before, "transpose all +P8 with-key\n").document;
    assert_eq!(head(&after, 0), "bar 1 key=1# time=3/4");
    assert!(lines(&after, 0)[0].starts_with("P1.1: D6/4"));
    moved_by(&before, &after, 12);

    // A passage takes the new key, and the old one is back after it. A change
    // of key inside it moves along.
    let script = "part P1 \"Flute\"\nbar 1 key=C time=4/4\nP1: C5/1\nbar 2\nP1: D5/1\n\
                  bar 3 key=F\nP1: Bb4/1\nbar 4\nP1: C5/1\nbar 5\nP1: F5/1\n";
    let before = built(script);
    let after = edited(&before, "transpose 2-3 +M2 with-key\n").document;
    let heads: Vec<String> = (0..5).map(|bar| head(&after, bar)).collect();
    assert_eq!(
        heads,
        [
            "bar 1 key=C time=4/4",
            "bar 2 key=2#",
            "bar 3 key=1#",
            "bar 4 key=1b",
            "bar 5 line=final",
        ],
        "{}",
        whole(&after)
    );
    let held: Vec<String> = (0..5).map(|bar| lines(&after, bar)[0].clone()).collect();
    assert_eq!(
        held,
        ["P1: C5/1", "P1: E5/1", "P1: C5/1", "P1: C5/1", "P1: F5/1"]
    );
    // The key after the passage is the one that was in force there, F.
    assert_eq!(
        after.score.parts[0].staves[0].measures[3].attributes.key,
        Some(Key::Fifths(-1))
    );
    assert_eq!(signs(&after.score, 0, 0, 3), [None]);

    // Past seven sharps the key is taken as its twin, and the letters with it:
    // no E or B is sharpened.
    let before = built("part P1\nbar 1 key=6# time=4/4\nP1: F#4/4 A#4 C#5 E#5\n");
    let after = edited(&before, "transpose all +M2 with-key\n").document;
    assert_eq!(head(&after, 0), "bar 1 key=4b time=4/4 line=final");
    assert_eq!(lines(&after, 0), ["P1: Ab4/4 C5 Eb5 G5"]);
    assert_eq!(signs(&after.score, 0, 0, 0), [None; 4]);
    moved_by(&before, &after, 2);

    // Each part in its own signature. A clarinet in B flat writes eight sharps
    // here, which it takes as four flats while the flute has six sharps.
    let before = built(
        "part Fl \"Flute\"\npart Cl \"Clarinet\" sounds=-M2\nbar 1 key=E time=4/4\n\
         Fl: E5/4 G#5 B4 D#5\nCl: F#4/4 A#4 C#5 E#5\n",
    );
    assert_eq!(
        before.score.parts[1].staves[0].measures[0].attributes.key,
        Some(Key::Fifths(6))
    );
    let after = edited(&before, "transpose all +M2 with-key\n").document;
    let written: Vec<Option<Key>> = after
        .score
        .parts
        .iter()
        .map(|part| part.staves[0].measures[0].attributes.key.clone())
        .collect();
    assert_eq!(written, [Some(Key::Fifths(6)), Some(Key::Fifths(-4))]);
    assert_eq!(
        lines(&after, 0),
        ["Fl: F#5/4 A#5 C#5 E#5", "Cl: Ab4/4 C5 Eb5 G5"]
    );
    assert_eq!(signs(&after.score, 1, 0, 0), [None; 4]);
    assert!(!whole(&after).contains('%'), "{}", whole(&after));
    moved_by(&before, &after, 2);

    // A signature of its own has no place to move from.
    let mut own = built(MINUET);
    for staff in &mut own.score.parts[0].staves {
        staff.measures[0].attributes.key = Some(Key::Custom(vec![(Step::F, Accidental::Sharp)]));
    }
    let findings = refused(&own, "transpose all +M2 with-key\n");
    assert!(
        findings[0].message.contains("its own"),
        "{}",
        said(&findings)
    );
}

#[test]
fn transpose_a_passage_writes_signs() {
    font_or_skip!();
    let before = built(
        "part P1 \"Piano\" clefs=treble,bass\nbar 1 key=C time=4/4\nP1.1: C5/2 E4~\n\
         P1.2: C3/1\nbar 2\nP1.1: E4/2 B4~\nP1.2: C3/1\nbar 3\nP1.1: B4/2 F4~\n\
         P1.2: C3/1\nbar 4\nP1.1: F4/2 F4\nP1.2: C3/1\n",
    );
    let outcome = edited(&before, "transpose 2-3 P1.1 +M2\n");
    let after = &outcome.document;
    let held: Vec<String> = (0..4).map(|bar| lines(after, bar)[0].clone()).collect();
    assert_eq!(
        held,
        [
            "P1.1: C5/2 E4",
            "P1.1: F#4/2 C#5~",
            "P1.1: C#5/2 G4",
            "P1.1: F4/2 F4",
        ]
    );
    // The key stays, so the signs are written; the one held over a barline
    // says nothing again.
    use Accidental::Sharp;
    assert_eq!(signs(&after.score, 0, 0, 1), [Some(Sharp), Some(Sharp)]);
    assert_eq!(signs(&after.score, 0, 0, 2), [None, None]);
    assert_eq!(signs(&after.score, 0, 0, 3), [None, None]);
    for bar in 0..4 {
        assert_eq!(lines(after, bar)[1], "P1.2: C3/1");
    }
    // The ties into the passage and out of it go.
    assert_eq!(
        lost(&outcome),
        ["bar 2: the tie from bar 1", "bar 4: the tie from bar 3"]
    );
    assert_eq!(after.score.parts[0].spanners.len(), 1);
    assert_eq!(
        outcome
            .changed
            .iter()
            .map(|run| (run.start, run.end))
            .collect::<Vec<_>>(),
        [(0, 4)]
    );

    // A courtesy sign stays where it still names its note; graces move, and
    // the pitches under an octave line, which stays.
    let before = built(
        "part P1\nbar 1 key=C time=4/4\nP1: F#4/4 G4 A4 B4\nbar 2\n\
         P1: F4=/4 grace{D5/8} C5/4 E5!8va F5!8va-end\n",
    );
    let after = edited(&before, "transpose 2 +M2\n").document;
    assert_eq!(
        lines(&after, 1),
        ["P1: G4=/4 grace{E5/8} D5 F#5!8va G5!8va-end"]
    );
    let after = edited(&before, "transpose 2 +m2\n").document;
    assert_eq!(
        lines(&after, 1),
        ["P1: Gb4/4 grace{Eb5/8} Db5 F5!8va Gb5!8va-end"]
    );

    // A courtesy sign is one still where the key moves too, and in brackets if
    // it was.
    let before =
        built("part P1\nbar 1 key=C time=4/4\nP1: F#4/4 G4 C#5 B4\nbar 2\nP1: F4=/4 C5? r/2\n");
    use Accidental::{Flat, Natural};
    for (script, line, sign) in [
        ("transpose all +M2 with-key\n", "P1: G4=/4 D5? r/2", Natural),
        ("transpose all -M2 with-key\n", "P1: Eb4=/4 Bb4? r/2", Flat),
        ("transpose all +P5 with-key\n", "P1: C5=/4 G5? r/2", Natural),
    ] {
        let after = edited(&before, script).document;
        assert_eq!(lines(&after, 1), [line], "{script}");
        assert_eq!(signs(&after.score, 0, 0, 1)[0], Some(sign), "{script}");
    }

    // The signs of a trill name its neighbours, which move too.
    let mut trilled = built("part P1\nbar 1 key=C time=4/4\nP1: E5/1!trill\n");
    let measure = &mut trilled.score.parts[0].staves[0].measures[0];
    let Event::Chord(chord) = &mut measure.voices[0].events[0] else {
        panic!("a note");
    };
    chord.ornament.as_mut().expect("a trill").accidental_above = Some(Natural);
    let after = edited(&trilled, "transpose all +M2\n").document;
    let Event::Chord(chord) = &after.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        panic!("a note");
    };
    // F over E goes to G over F sharp.
    assert_eq!(
        chord.ornament.expect("a trill").accidental_above,
        Some(Natural)
    );
    let after = edited(&trilled, "transpose all -M2\n").document;
    let Event::Chord(chord) = &after.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        panic!("a note");
    };
    assert_eq!(
        chord.ornament.expect("a trill").accidental_above,
        Some(Flat)
    );

    // A part without a staff, named alone, is not every staff.
    let mut bare = built("part P1\npart P2\nbar 1 key=C time=4/4\nP1: C5/1\n");
    bare.score.parts[1].staves.clear();
    let outcome = tried(&bare, "transpose all P2 +M2\n").expect("nothing to move");
    assert!(outcome.changed.is_empty());

    // Staves come before the interval, and `with-key` moves every staff.
    let before = built(MINUET);
    for (script, code, what) in [
        ("transpose 2 +M2 P1\n", "bad-verb", "transpose all"),
        ("transpose +M2\n", "bad-verb", "transpose all"),
        ("transpose all +P3\n", "bad-verb", "there is no P3"),
        ("transpose all P7 +M2\n", "part-unknown", "P7"),
        ("transpose all P1.3 +M2\n", "staff-unknown", "P1.3"),
        ("transpose 40 +M2\n", "bar-unknown", "40"),
        (
            "transpose all P1 +M2 with-key\n",
            "refused",
            "name no staff",
        ),
        (
            "transpose all +P15\ntranspose all +P15\ntranspose all +P15\n",
            "refused",
            "octaves",
        ),
    ] {
        let findings = refused(&before, script);
        assert_eq!(findings[0].code, code, "{script}{}", said(&findings));
        assert!(
            findings[0].message.contains(what),
            "{script}{}",
            said(&findings)
        );
    }
    let outcome = edited(&before, "transpose all +P1\n");
    assert!(outcome.changed.is_empty());
}

#[test]
fn transpose_and_back_is_the_same() {
    font_or_skip!();
    let ensemble = "part Fl \"Flute\"\npart Cl \"Clarinet\" sounds=-M2\n\
                    part P \"Piano\" clefs=treble,bass\nbar 1 key=A time=4/4\n\
                    Fl: C#5/4( E5) A5/2~\nCl: B4/4 D#5 F#5/2\nCl chords: B7/D#@1\n\
                    P.1: [A4 C#5 E5]/1~\nP.2: A2/1\nbar 2 key=Eb\n\
                    Fl: A5/4 G5 F5 Eb5\nCl: grace{G4/8} F4/1!trill\n\
                    P.1: [A4 C#5 E5]/1\nP.2: Eb2/1\n";
    for (text, there, back) in [
        (MINUET, "all +M2", "all -M2"),
        (MINUET, "all -m3 with-key", "all +m3 with-key"),
        (MINUET, "3-5 +P4 with-key", "3-5 -P4 with-key"),
        (MINUET, "2-4 P1.2 -P8", "2-4 P1.2 +P8"),
        (ensemble, "all +M2", "all -M2"),
        (ensemble, "all -M2 with-key", "all +M2 with-key"),
    ] {
        let before = built(text);
        let away = edited(&before, &format!("transpose {there}\n"));
        assert!(!away.changed.is_empty(), "{there}");
        let again = edited(&away.document, &format!("transpose {back}\n"));
        assert_eq!(lost(&again), Vec::<String>::new(), "{there}");
        assert_eq!(whole(&again.document), whole(&before), "{there}");
        assert_eq!(again.document.to_file(), before.to_file(), "{there}");
    }
}

fn names(score: &Score, part: usize, bar: usize) -> Vec<String> {
    score.parts[part].staves[0].measures[bar]
        .voices
        .iter()
        .flat_map(|voice| &voice.events)
        .flat_map(Event::directions)
        .filter_map(|direction| match &direction.kind {
            DirectionKind::Harmony(harmony) => Some(harmony.typed()),
            _ => None,
        })
        .collect()
}

#[test]
fn transpose_moves_chord_names() {
    font_or_skip!();
    let before = built(
        "part V \"Voice\"\npart G \"Guitar\"\nbar 1 key=C time=4/4\nV: C5/1\nV chords: C@1 G7/B@3\n\
         G: r/2 r\nG chords: F#m7b5@1 N.C.@3\nbar 2\nV: D5/1\nV chords: Bb/D@1\nG: r/bar\n",
    );
    let after = edited(&before, "transpose all -M2\n").document;
    assert_eq!(names(&after.score, 0, 0), ["Bb", "F7/A"]);
    assert_eq!(names(&after.score, 1, 0), ["Em7(b5)", "N.C."]);
    assert_eq!(names(&after.score, 0, 1), ["Ab/C"]);

    // Those of the staff and the bars named.
    let after = edited(&before, "transpose 1 V +M3\n").document;
    assert_eq!(names(&after.score, 0, 0), ["E", "B7/D#"]);
    assert_eq!(names(&after.score, 1, 0), names(&before.score, 1, 0));
    assert_eq!(names(&after.score, 0, 1), ["Bb/D"]);

    // With the key past seven sharps, they are spelled as the notes are.
    let after = edited(
        &before,
        "transpose all +A4 with-key\ntranspose all +M2 with-key\n",
    );
    let after = after.document;
    assert_eq!(head(&after, 0), "bar 1 key=4b time=4/4");
    assert_eq!(names(&after.score, 0, 0), ["Ab", "Eb7/G"]);
    assert_eq!(lines(&after, 0)[0], "V: Ab5/1");

    // A root that no double sharp reaches takes the name the key gives.
    let mut far = before.clone();
    let measure = &mut far.score.parts[0].staves[0].measures[1];
    for direction in measure.voices[0].events[0].directions_mut() {
        if let DirectionKind::Harmony(harmony) = &mut direction.kind {
            *harmony = Harmony::parse("B##").expect("a chord name");
        }
    }
    let after = edited(&far, "transpose 2 +A1\n").document;
    assert_eq!(names(&after.score, 0, 1), ["D"]);
}

#[test]
fn transpose_leaves_drums() {
    font_or_skip!();
    let mut before = built(
        "part P1 \"Flute\"\npart D \"Drums\" clefs=bass\nbar 1 key=G time=4/4\n\
         P1: G4/1\nD: C3/2 D3\nD chords: G@1\nbar 2\nP1: A4/1\nD: E3/1\n",
    );
    // A drum staff as a file has it: unpitched notes, and here and there a
    // pitched one, which only says which line the drum is on.
    let drums = &mut before.score.parts[1].staves[0];
    drums.measures[0].attributes.clef = Some(Clef::PERCUSSION);
    drums.measures[0].attributes.key = None;
    for measure in &mut drums.measures {
        for voice in &mut measure.voices {
            if let Event::Chord(chord) = &mut voice.events[0] {
                chord.notes[0].placement = NotePlacement::Unpitched {
                    display: Some((Step::C, 5)),
                    sound: Some(38),
                };
            }
        }
    }
    let after = edited(&before, "transpose all +M2 with-key\n").document;
    assert_eq!(head(&after, 0), "bar 1 key=3# time=4/4");
    for bar in 0..2 {
        let placements = |score: &Score| -> Vec<NotePlacement> {
            notes(score, 1, 0, bar)
                .iter()
                .map(|note| note.placement)
                .collect()
        };
        assert_eq!(placements(&after.score), placements(&before.score));
        assert_eq!(
            after.score.parts[1].staves[0].measures[bar].attributes.key,
            None
        );
    }
    // The chord names over it name the harmony, not a drum.
    assert_eq!(names(&after.score, 1, 0), ["A"]);
    assert_eq!(
        notes(&after.score, 0, 0, 0)[0].pitch(),
        Some(Pitch::new(Step::A, 0, 4))
    );

    let outcome = edited(&before, "transpose 2 D +M2\n");
    assert!(outcome.changed.is_empty());
}

/// Has the clarinet in B flat at `part` take the one in A from the third bar
/// on, where it writes the key of `fifths`.
fn switched_to_a(document: &mut Document, part: usize, fifths: i8) {
    let measures = &mut document.score.parts[part].staves[0].measures;
    measures[2].attributes.switch = Some(InstrumentSwitch {
        instrument: Some(Instrument::ClarinetA),
        transpose: Instrument::ClarinetA.row().transpose,
        short: None,
    });
    measures[2].attributes.key = Some(Key::Fifths(fifths));
}

/// The key signatures a part states, bar by bar.
fn stated(document: &Document, part: usize) -> Vec<Option<i8>> {
    document.score.parts[part].staves[0]
        .measures
        .iter()
        .map(|measure| measure.attributes.key.as_ref().and_then(Key::fifths))
        .collect()
}

/// A flute and a clarinet in B flat with the same four bars, the clarinet on
/// the one in A from the third on.
fn flute_and_clarinet(key: &str, notes: &str, in_a: i8) -> Document {
    let mut text = "part Fl \"Flute\"\npart Cl \"Clarinet\" sounds=-M2\n".to_string();
    for bar in 1..=4 {
        let key = match bar {
            1 => format!(" key={key} time=4/4"),
            _ => String::new(),
        };
        text.push_str(&format!("bar {bar}{key}\nFl: {notes}\nCl: {notes}\n"));
    }
    let mut document = built(&text);
    switched_to_a(&mut document, 1, in_a);
    document
}

#[test]
fn switch_takes_a_transposed_key() {
    font_or_skip!();
    let before = flute_and_clarinet("C", "G4/4 D5 G4 D5", -3);
    let after = edited(&before, "transpose all +M2 with-key\n").document;
    assert_eq!(stated(&after, 0), [Some(2), None, None, None]);
    assert_eq!(stated(&after, 1), [Some(4), None, Some(-1), None]);
    assert_eq!(head(&after, 2), "bar 3");
    assert!(!whole(&after).contains("a key signature of its own"));
    moved_by(&before, &after, 2);

    // Without with-key the signatures stay, and the notes of both clarinets
    // move alike.
    let kept = edited(&before, "transpose all +M2\n").document;
    assert_eq!(stated(&kept, 1), [Some(2), None, Some(-3), None]);
    moved_by(&before, &kept, 2);

    // B flat writes C sharp major where the music comes to sound in it, which
    // it takes as E flat, and the letters with it. A has no need to.
    let before = flute_and_clarinet("B", "F#4/4 C#5 F#4 C#5", 2);
    let after = edited(&before, "transpose all +M2 with-key\n").document;
    assert_eq!(stated(&after, 0), [Some(7), None, None, None]);
    assert_eq!(stated(&after, 1), [Some(-3), None, Some(4), None]);
    assert_eq!(lines(&after, 0)[1], "Cl: Ab4/4 Eb5 Ab4 Eb5");
    // Under the line of the change.
    assert_eq!(lines(&after, 2)[2], "Cl: G#4/4 D#5 G#4 D#5");
    for bar in 0..4 {
        assert_eq!(signs(&after.score, 1, 0, bar), [None; 4], "bar {bar}");
    }
    moved_by(&before, &after, 2);

    // A clarinet in A goes on writing what it makes of the concert key, here C
    // flat major for A flat, not the B major its signature would move to.
    let before = flute_and_clarinet("6#", "C#5/1", 3);
    let after = edited(&before, "transpose all +M2 with-key\n").document;
    assert_eq!(stated(&after, 0), [Some(-4), None, None, None]);
    assert_eq!(stated(&after, 1), [Some(-2), None, Some(-7), None]);
    moved_by(&before, &after, 2);
}

#[test]
fn switch_takes_a_key_item() {
    font_or_skip!();
    // A key chosen before the switch holds over it, each clarinet writing it
    // its own way.
    let before = flute_and_clarinet("C", "G4/4 D5 G4 D5", -3);
    let after = edited(&before, "bar 2 key=F\n").document;
    assert_eq!(stated(&after, 0), [Some(0), Some(-1), None, None]);
    assert_eq!(stated(&after, 1), [Some(2), Some(1), Some(-4), None]);
    moved_by(&before, &after, 0);

    // Alone, the clarinet is what the concert key is read from, and the bar
    // named says which of the two writes it.
    let text = "part Cl \"Clarinet\" sounds=-M2\nbar 1 key=C time=4/4\nCl: G4/1\n\
                bar 2\nCl: G4/1\nbar 3\nCl: G4/1\n";
    let mut before = built(text);
    switched_to_a(&mut before, 0, -3);
    let after = edited(&before, "bar 3 key=G\n").document;
    assert_eq!(stated(&after, 0), [Some(2), None, Some(-2)]);
    assert_eq!(head(&after, 2), "bar 3 key=1# line=final");
    moved_by(&before, &after, 0);
}

#[test]
fn transpose_with_the_key_leaves_bars_of_drums_open() {
    font_or_skip!();
    let before = built(
        "part P1 \"Flute\" clefs=treble\nbar 1 key=2# time=4/4\nP1: D5/1\nbar 2\n\
         P1 instrument: \"Drum Set\"\nP1: sn/1\nbar 3\nP1 instrument: \"Flute\"\nP1: D5/1\n",
    );
    let after = edited(&before, "transpose all -M2 with-key\n").document;
    let held = &after.score.parts[0].staves[0];
    let keys: Vec<(Option<Key>, bool)> = held
        .measures
        .iter()
        .map(|measure| {
            let attributes = &measure.attributes;
            (attributes.key.clone(), attributes.key_hidden)
        })
        .collect();
    let written = (Some(Key::Fifths(0)), false);
    let open = (Some(Key::Fifths(0)), true);
    assert_eq!(keys, [written.clone(), open, written]);
    assert_eq!(held.drum_bars(), [false, true, false]);
    assert_eq!(lines(&after, 1)[1], "P1: sn/1");

    let after = edited(&before, "transpose all +M2 with-key\n").document;
    let keys: Vec<Option<Key>> = after.score.parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| measure.attributes.key.clone())
        .collect();
    let written = |fifths| Some(Key::Fifths(fifths));
    assert_eq!(keys, [written(4), written(0), written(4)]);
}

#[test]
fn quarter_tone_reminder_moves_with_a_transposition() {
    font_or_skip!();
    // The second E repeats the sign of the first in brackets.
    for (printed, moved) in [
        (Accidental::QuarterSharp, Accidental::ThreeQuarterSharp),
        (Accidental::NaturalUp, Accidental::SharpUp),
    ] {
        let mut before = built("part P1 \"Flute\"\nbar 1 key=C time=4/4\nP1: E4/4 E4 r/2\n");
        let measure = &mut before.score.parts[0].staves[0].measures[0];
        for (event, bracketed) in measure.voices[0].events.iter_mut().zip([false, true]) {
            let Event::Chord(chord) = event else { continue };
            chord.notes[0].placement = NotePlacement::Pitched(Pitch::altered(Step::E, 1, 4));
            chord.notes[0].accidental = Some(printed);
            chord.notes[0].accidental_parentheses = bracketed;
        }

        // Up a tone, an E a quarter sharp is an F sharp a quarter sharp.
        let after = edited(&before, "transpose all +M2\n").document;
        assert_eq!(
            signs(&after.score, 0, 0, 0),
            [Some(moved), Some(moved)],
            "{printed:?}"
        );
        let bracketed: Vec<bool> = notes(&after.score, 0, 0, 0)
            .iter()
            .map(|note| note.accidental_parentheses)
            .collect();
        assert_eq!(bracketed, [false, true]);
    }
}
