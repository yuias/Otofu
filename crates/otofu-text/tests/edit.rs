//! A script carried out on a score that exists: what changes, and what stays.

use std::path::Path;

use otofu_document::Document;
use otofu_font::SmuflFont;
use otofu_model::{
    Accidental, Articulation, Event, GlissandoLine, Id, Instrument, InstrumentSwitch, Measure,
    Pitch, Score, Spanner, SpannerKind, StemDirection, Step,
};
use otofu_text::form::{self, Body, Statement, Token};
use otofu_text::{Finding, Outcome, check, edit_text, from_text, show};

fn font() -> Option<SmuflFont> {
    let assets = otofu_font::assets_dir()?;
    Some(SmuflFont::load_bravura(&assets).expect("assets are there but unreadable"))
}

macro_rules! font_or_skip {
    () => {
        if otofu_font::assets_dir().is_none() {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        }
    };
}

fn document(score: Score) -> Document {
    Document::new(score, Default::default())
}

fn built(text: &str) -> Document {
    let score = from_text(text).unwrap_or_else(|findings| panic!("{}\n{text}", said(&findings)));
    document(score)
}

fn said(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

fn tried(document: &Document, script: &str) -> Result<Outcome, Vec<Finding>> {
    edit_text(document.clone(), script, font().expect("assets"))
}

/// The outcome of a script that is sound, on a document that still opens.
fn edited(document: &Document, script: &str) -> Outcome {
    let outcome =
        tried(document, script).unwrap_or_else(|findings| panic!("{}\n{script}", said(&findings)));
    let problems = otofu_document::lint(&outcome.document.score);
    assert!(problems.is_empty(), "{problems:?}\n{script}");
    outcome
}

fn refused(document: &Document, script: &str) -> Vec<Finding> {
    match tried(document, script) {
        Ok(_) => panic!("not refused:\n{script}"),
        Err(findings) => findings,
    }
}

/// The runs of changed bars, each by its first index and the one after it.
fn runs(outcome: &Outcome) -> Vec<(usize, usize)> {
    outcome
        .changed
        .iter()
        .map(|run| (run.start, run.end))
        .collect()
}

fn shown(document: &Document) -> String {
    let score = &document.score;
    show(score, 0..score.measure_count(), &[])
}

/// The lines `show` writes under the bar line of the bar at `index`.
fn lines(document: &Document, index: usize) -> Vec<String> {
    show(&document.score, index..index + 1, &[])
        .lines()
        .skip_while(|line| !line.starts_with("bar "))
        .skip(1)
        .map(str::to_string)
        .collect()
}

/// The measure with its ids, which equality of music passes over.
fn exact(measure: &Measure) -> (Measure, Vec<Id>) {
    let ids = measure
        .voices
        .iter()
        .flat_map(|voice| &voice.events)
        .flat_map(Event::ids)
        .collect();
    (measure.clone(), ids)
}

/// The bars, by part, staff and bar, that are not as they were.
fn differing(before: &Document, after: &Document) -> Vec<(usize, usize, usize)> {
    let mut differing = Vec::new();
    for (part, (was, is)) in before
        .score
        .parts
        .iter()
        .zip(&after.score.parts)
        .enumerate()
    {
        for (staff, (was, is)) in was.staves.iter().zip(&is.staves).enumerate() {
            for (bar, (was, is)) in was.measures.iter().zip(&is.measures).enumerate() {
                if exact(was) != exact(is) {
                    differing.push((part, staff, bar));
                }
            }
        }
    }
    differing
}

const MINUET: &str = r#"title "Minuet in G"
part P1 "Piano" clefs=treble,bass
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
"#;

fn fixtures() -> Vec<(String, Score)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../otofu-musicxml/tests/fixtures");
    let mut fixtures: Vec<(String, Score)> = std::fs::read_dir(dir)
        .expect("the fixtures are there")
        .map(|entry| entry.expect("a readable entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "musicxml"))
        .map(|path| {
            let text = std::fs::read_to_string(&path).expect("a readable fixture");
            let score = otofu_musicxml::parse_score(&text).expect("the fixture reads");
            let name = path.file_stem().expect("a name").to_string_lossy();
            (name.into_owned(), score)
        })
        .collect();
    fixtures.sort_by(|a, b| a.0.cmp(&b.0));
    fixtures
}

#[test]
fn every_fixture_takes_its_own_text_unchanged() {
    font_or_skip!();
    let fixtures = fixtures();
    assert!(fixtures.len() > 50, "{} fixtures", fixtures.len());
    let mut wrong = Vec::new();
    for (name, score) in fixtures {
        let document = document(score);
        let bytes = document.to_file();
        let score = &document.score;
        for bar in 0..score.measure_count() {
            let whole = show(score, bar..bar + 1, &[]);
            // The bar line with each of its lines alone.
            let at = whole.find("\nbar ").map_or(0, |at| at + 1);
            let (head, body) = whole.split_at(at);
            let mut body = body.lines();
            let line = body.next().unwrap_or_default();
            let alone = body
                .filter(|held| !held.starts_with('%'))
                .map(|held| format!("{head}{line}\n{held}\n"));
            for script in std::iter::once(whole.clone()).chain(alone) {
                let same = match tried(&document, &script) {
                    Ok(outcome) => {
                        outcome.changed.is_empty() && outcome.document.to_file() == bytes
                    }
                    Err(findings) => {
                        wrong.push(format!("{name}:\n{script}{}", said(&findings)));
                        continue;
                    }
                };
                if !same {
                    wrong.push(format!("{name} changed:\n{script}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn one_voice_leaves_the_others() {
    font_or_skip!();
    let before = built(MINUET);
    let outcome = edited(&before, "bar 5\nP1.2: A3/4 E3 A2\n");
    assert_eq!(runs(&outcome), [(4, 5)]);
    let after = outcome.document.clone();
    assert_eq!(differing(&before, &after), [(0, 1, 4)]);
    assert!(outcome.notes.is_empty(), "{}", said(&outcome.notes));
    assert_eq!(
        shown(&after),
        shown(&before).replace("P1.2: A3/2.", "P1.2: A3/4 E3 A2")
    );

    // A second voice beside the first, and gone again.
    let two = edited(&after, "bar 2\nP1.1v2: B3/2.\n").document;
    assert_eq!(
        lines(&two, 1),
        [
            "P1.1: D5/4 G4!staccato G4!staccato",
            "P1.1v2: B3/2.",
            "P1.2: B3/2."
        ]
    );
    let one = edited(&two, "bar 2\nP1.1v2: -\n").document;
    assert_eq!(shown(&one), shown(&after));
    // A staff keeps its first voice.
    let rest = edited(&one, "bar 2\nP1.2: -\n").document;
    assert_eq!(lines(&rest, 1)[1], "P1.2: r/bar");
}

#[test]
fn a_changed_pitch_keeps_the_slur() {
    font_or_skip!();
    let before = built(MINUET);
    let slurs = before.score.parts[0].spanners.clone();
    // The notes the slur of bar 3 starts and ends on.
    for script in [
        "bar 3\nP1.1: E5/4 C5/8( D5 E5 G5)\n",
        "bar 3\nP1.1: E5/4 B4/8( D5 E5 F#5)\n",
    ] {
        let outcome = edited(&before, script);
        let after = &outcome.document.score.parts[0].spanners;
        assert_eq!(
            after.iter().map(|slur| slur.id).collect::<Vec<_>>(),
            slurs.iter().map(|slur| slur.id).collect::<Vec<_>>()
        );
        assert_ne!(after, &slurs);
        assert_eq!(
            lines(&outcome.document, 2)[0],
            script.lines().nth(1).expect("the line")
        );
        assert!(outcome.notes.is_empty(), "{}", said(&outcome.notes));
    }
}

#[test]
fn a_dashed_slur_stays_dashed() {
    font_or_skip!();
    let mut before = built("part P1\nbar 1\nP1: C4/4( D4 E4) F4\n");
    before.score.parts[0].spanners[0].dashed = true;

    // The slur's first note changes and its ends stay.
    let outcome = edited(&before, "bar 1\nP1: B3/4( D4 E4) F4\n");
    let spanners = &outcome.document.score.parts[0].spanners;
    assert_eq!(spanners.len(), 1);
    assert!(spanners[0].dashed);
}

#[test]
fn a_slur_from_the_bar_before_pairs_again() {
    font_or_skip!();
    let before =
        built("part P1\nbar 1\nP1: C4/4 D4( E4 F4\nbar 2\nP1: G4/4) A4 B4 C5\nbar 3\nP1: C5/1\n");
    let slur = before.score.parts[0].spanners[0];

    // The end moves to another note.
    let outcome = edited(&before, "bar 2\nP1: G4/4 F4) E4 D4\n");
    assert_eq!(lines(&outcome.document, 1), ["P1: G4/4 F4) E4 D4"]);
    let spanners = &outcome.document.score.parts[0].spanners;
    assert_eq!(spanners.len(), 1);
    assert_eq!(
        (spanners[0].id, spanners[0].from),
        (slur.id, slur.from),
        "the same slur"
    );
    assert!(outcome.notes.is_empty(), "{}", said(&outcome.notes));

    // Left out, it goes and is named.
    let outcome = edited(&before, "bar 2\nP1: G4/4 F4 E4 D4\n");
    assert!(outcome.document.score.parts[0].spanners.is_empty());
    assert_eq!(lines(&outcome.document, 0), ["P1: C4/4 D4 E4 F4"]);
    assert_eq!(
        said(&outcome.notes),
        "hint lost: bar 2 P1.1: the slur from bar 1"
    );

    // One that would be left open is an error.
    let findings = refused(&before, "bar 3\nP1: C5/1(\n");
    assert_eq!(findings[0].code, "slur-open", "{}", said(&findings));
}

#[test]
fn a_lost_glissando_is_named() {
    font_or_skip!();
    let mut before = built("part P1\nbar 1\nP1: C4/4 D4 G4 E4\nbar 2\nP1: C4/1\n");
    let score = &mut before.score;
    let notes: Vec<Id> = score.parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.notes[0].id,
            Event::Rest(rest) => rest.id,
        })
        .collect();
    let kind = SpannerKind::Glissando {
        line: GlissandoLine::Straight,
    };
    score.parts[0]
        .spanners
        .push(Spanner::new(kind, notes[1], notes[2]));
    score.assign_ids();
    assert!(shown(&before).contains("% P1 also has: a glissando"));

    // It stays with notes that stay.
    let outcome = edited(&before, "bar 1\nP1: B3/4 D4 G4 E4\n");
    assert_eq!(outcome.document.score.parts[0].spanners.len(), 1);
    assert!(outcome.notes.is_empty(), "{}", said(&outcome.notes));

    let outcome = edited(&before, "bar 1\nP1: C4/4 D4 A4 E4\n");
    assert!(outcome.document.score.parts[0].spanners.is_empty());
    assert_eq!(said(&outcome.notes), "hint lost: bar 1 P1.1: a glissando");
}

#[test]
fn tempo_survives_a_new_voice() {
    font_or_skip!();
    let before = built(
        "part P1\nbar 1 tempo=\"Allegro\" metronome=4:96 rehearsal=\"A\" sign=fine\n\
         P1: C4/4!p D4 E4 F4\n",
    );
    let after = edited(&before, "bar 1\nP1: G4/2!p A4\n").document;
    assert_eq!(
        shown(&after),
        shown(&before).replace("C4/4!p D4 E4 F4", "G4/2!p A4")
    );
}

#[test]
fn chord_names_stay_on_their_beat() {
    font_or_skip!();
    let before = built("part P1\nbar 1\nP1: C4/4 D4 E4 F4\nP1 chords: C@1 G7@3\n");
    let after = edited(&before, "bar 1\nP1: C4/1\n").document;
    assert_eq!(lines(&after, 0), ["P1: C4/1", "P1 chords: C@1 G7@3"]);

    let after = edited(&after, "bar 1\nP1 chords: F@1 G7@3 C@4\n").document;
    assert_eq!(lines(&after, 0), ["P1: C4/1", "P1 chords: F@1 G7@3 C@4"]);
    let after = edited(&after, "bar 1\nP1 chords: -\n").document;
    assert_eq!(lines(&after, 0), ["P1: C4/1"]);

    let findings = refused(&before, "bar 1\nP1 chords: H@1 C@9\n");
    let codes: Vec<&str> = findings.iter().map(|finding| finding.code).collect();
    assert_eq!(codes, ["chord-name", "beat-range"], "{}", said(&findings));
}

/// The printed signs of the first staff of the bar at `index`.
fn signs(document: &Document, index: usize) -> Vec<Option<Accidental>> {
    document.score.parts[0].staves[0].measures[index].voices[0]
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord.notes[0].accidental),
            Event::Rest(_) => None,
        })
        .collect()
}

#[test]
fn a_tie_over_the_barline_prints_no_sign() {
    font_or_skip!();
    let before = built("part P1\nbar 1\nP1: C4/2. F#4/4\nbar 2\nP1: F#4/2 G4\n");
    assert_eq!(signs(&before, 1), [Some(Accidental::Sharp), None]);
    let outcome = edited(&before, "bar 1\nP1: C4/2. F#4/4~\n");
    assert_eq!(signs(&outcome.document, 1), [None, None]);
    assert_eq!(runs(&outcome), [(0, 2)]);

    // Taken away again, the sign is back.
    let after = edited(&outcome.document, "bar 1\nP1: C4/2. F#4/4\n").document;
    assert_eq!(signs(&after, 1), [Some(Accidental::Sharp), None]);

    // A new first note of the second bar ends the tie, which is said.
    let outcome = edited(&outcome.document, "bar 2\nP1: E4/2 G4\n");
    assert!(outcome.document.score.parts[0].spanners.is_empty());
    assert_eq!(
        said(&outcome.notes),
        "hint lost: bar 2 P1.1: the tie from bar 1"
    );
    let findings = refused(&before, "bar 1\nP1: C4/2. G4/4~\n");
    assert_eq!(findings[0].code, "tie-pitch", "{}", said(&findings));
}

#[test]
fn a_tie_written_over_a_change_of_instrument_keeps_the_written_notes() {
    font_or_skip!();
    let mut before = built("part P1\nbar 1\nP1: D5/1\nbar 2\nP1: D5/1\n");
    let measures = &mut before.score.parts[0].staves[0].measures;
    measures[1].attributes.switch = Some(InstrumentSwitch {
        instrument: Some(Instrument::Piccolo),
        transpose: Instrument::Piccolo.row().transpose,
        short: None,
    });

    let after = edited(&before, "bar 1\nP1: C5/1~\nbar 2\nP1: C5/1\n").document;

    // The script writes each note for its bar, so neither is moved to sound as
    // the other does, and nobody holds one note over the change.
    let written: Vec<Option<Pitch>> = after.score.parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord.notes[0].pitch()),
            Event::Rest(_) => None,
        })
        .collect();
    assert_eq!(written, [Some(Pitch::new(Step::C, 0, 5)); 2]);
    assert!(after.score.parts[0].spanners.is_empty());
}

#[test]
fn switch_survives_an_edit_of_its_bar() {
    font_or_skip!();
    let mut before = built("part P1\nbar 1\nP1: D5/1\nbar 2\nP1: D5/1\n");
    let switch = InstrumentSwitch {
        instrument: Some(Instrument::Piccolo),
        transpose: Instrument::Piccolo.row().transpose,
        short: None,
    };
    before.score.parts[0].staves[0].measures[1]
        .attributes
        .switch = Some(switch.clone());

    let after = edited(&before, "bar 2\nP1: E5/2 F5\n");

    let measures = &after.document.score.parts[0].staves[0].measures;
    assert_eq!(measures[1].attributes.switch.as_ref(), Some(&switch));
    assert!(after.notes.is_empty(), "{}", said(&after.notes));
}

#[test]
fn a_bar_under_a_multi_bar_rest_splits_it() {
    font_or_skip!();
    let mut before = built("part P1\nbar 1\nbar 2\nbar 3\nbar 4\n");
    before.score.parts[0].staves[0].measures[0].multiple_rest = Some(4);
    let outcome = edited(&before, "bar 2\nP1: C4/1\n");
    let counts: Vec<Option<u32>> = outcome.document.score.parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| measure.multiple_rest)
        .collect();
    // A piece of one bar keeps its count.
    assert_eq!(counts, [Some(1), Some(1), Some(2), None]);
    assert!(outcome.notes.is_empty(), "{}", said(&outcome.notes));
}

#[test]
fn an_overfull_bar_takes_a_new_pitch_but_no_new_rhythm() {
    font_or_skip!();
    let mut before = built("part P1\nbar 1\nP1: C4/4 D4 E4 F4\n");
    let voice = &mut before.score.parts[0].staves[0].measures[0].voices[0];
    let mut fifth = voice.events[3].clone();
    if let Event::Chord(chord) = &mut fifth {
        chord.id = Id::UNASSIGNED;
        chord.notes[0].id = Id::UNASSIGNED;
    }
    voice.events.push(fifth);
    before.score.assign_ids();

    let after = edited(&before, "bar 1\nP1: G4/4 D4 E4 F4 F4\n").document;
    assert_eq!(lines(&after, 0), ["P1: G4/4 D4 E4 F4 F4"]);
    let findings = refused(&before, "bar 1\nP1: C4/4 D4 E4 F4 F4/8\n");
    assert_eq!(findings[0].code, "bar-long", "{}", said(&findings));
    // Put right, it is taken.
    edited(&before, "bar 1\nP1: C4/4 D4 E4 F4\n");
}

#[test]
fn one_error_changes_nothing() {
    font_or_skip!();
    let before = built(MINUET);
    let findings = refused(
        &before,
        "bar 1\nP1.1: C5/2.\nbar 2\nP1.2: B3/2\nbar 3\nP1.1: H5/4 D5 D5\nbar 9\nP1.1: r/bar\n",
    );
    let found: Vec<(&str, Option<usize>)> = findings
        .iter()
        .map(|finding| (finding.code, finding.line))
        .collect();
    assert_eq!(
        found,
        [
            ("bar-short", Some(4)),
            ("unknown-token", Some(6)),
            ("bar-unknown", Some(7)),
        ],
        "{}",
        said(&findings)
    );
    assert_eq!(
        findings[0].to_string(),
        "error bar-short: bar 2 P1.2 (line 4): 2 beats written, 3 needed; 1 beat is missing from \
         beat 3"
    );
}

#[test]
fn what_is_so_already_changes_nothing() {
    font_or_skip!();
    let before = built(MINUET);
    let outcome = edited(
        &before,
        "title \"Minuet in G\"\npart P1 \"Piano\"\nbar 2 key=G time=3/4 repeat=none line=regular\n",
    );
    assert!(outcome.changed.is_empty());
}

#[test]
fn a_bar_not_every_staff_has_is_refused() {
    font_or_skip!();
    let mut before = built("part A\npart B\nbar 1\nbar 2\nbar 3\n");
    before.score.parts[1].staves[0].measures.truncate(1);
    for script in ["bar 3\nA: C4/1\n", "bar 4\nA: C4/1\n"] {
        let findings = refused(&before, script);
        assert_eq!(findings[0].code, "refused", "{}", said(&findings));
    }
    edited(&before, "bar 1\nA: C4/1\n");
}

#[test]
fn bars_are_added_at_the_end() {
    font_or_skip!();
    let before = built(MINUET);
    let outcome = edited(&before, "bar 6\nP1.1: B4/2.\nbar 7\nbar 8\nP1.2: G3/2.\n");
    let after = &outcome.document;
    assert_eq!(after.score.measure_count(), 8);
    assert_eq!(runs(&outcome), [(4, 8)]);
    assert_eq!(lines(after, 5), ["P1.1: B4/2.", "P1.2: r/bar"]);
    assert_eq!(lines(after, 7), ["P1.1: r/bar", "P1.2: G3/2."]);
    assert!(shown(after).contains("bar 8 line=final\n"));
    // A gap is an error, and a short line of a new bar too.
    let findings = refused(&before, "bar 7\nP1.1: B4/2.\n");
    assert_eq!(findings[0].code, "bar-unknown", "{}", said(&findings));
    let findings = refused(&before, "bar 6\nP1.1: B4/2\n");
    assert_eq!(findings[0].code, "bar-short", "{}", said(&findings));
    let short = edited(&before, "bar 6 short\nP1.1: B4/4\n").document;
    assert_eq!(lines(&short, 5), ["P1.1: B4/4", "P1.2: r/4"]);
}

#[test]
fn lines_and_words_are_neither_doubled_nor_lost() {
    font_or_skip!();
    let before = built(
        "part P1\nbar 1\nP1: C4/4!p!cresc D4!ped E4 F4!8va\n\
         bar 2\nP1: G5/4!cresc-end!f A5!ped-change B5!8va-end C5!ped-end\n\
         bar 3\nP1: C4/4!dim!text\"dolce\" D4 E4!dim-end F4\n",
    );
    // Other notes, and another rhythm, under the same marks.
    for script in [
        "bar 2\nP1: E5/4!cresc-end!f F5!ped-change G5!8va-end C4!ped-end\n",
        "bar 2\nP1: G5/4!cresc-end!f A5!ped-change B5!8va-end C5/8!ped-end C5\n",
        "bar 3\nP1: A3/4!text\"dolce\"!dim B3 C4!dim-end D4\n",
    ] {
        let outcome = edited(&before, script);
        let bar = usize::from(script.starts_with("bar 3")) + 1;
        let line = script.lines().nth(1).expect("the line");
        let mut expected = [0, 1, 2].map(|at| lines(&before, at)[0].clone());
        expected[bar] = line.to_string();
        let now = [0, 1, 2].map(|at| lines(&outcome.document, at)[0].clone());
        assert_eq!(now, expected, "{script}");
        assert!(outcome.notes.is_empty(), "{script}{}", said(&outcome.notes));
    }

    // A mark left out goes, one written anew is there.
    let outcome = edited(&before, "bar 3\nP1: C4/4!mf D4 E4!cresc F4!cresc-end\n");
    assert_eq!(
        lines(&outcome.document, 2),
        ["P1: C4/4!mf D4 E4!cresc F4!cresc-end"]
    );
    // Lines that reach into a bar that no longer ends them go, and are named.
    let outcome = edited(&before, "bar 2\nP1: G5/4 A5 B5 C5\n");
    assert_eq!(lines(&outcome.document, 0), ["P1: C4/4!p D4 E4 F4"]);
    assert_eq!(lines(&outcome.document, 1), ["P1: G5/4 A5 B5 C5"]);
    let said = said(&outcome.notes);
    for lost in ["crescendo", "pedal", "octave line"] {
        assert!(said.contains(lost), "{said}");
    }
}

#[test]
fn lyrics_follow_their_notes() {
    font_or_skip!();
    let before = built(
        "part V\nbar 1\nV: C4/4 D4 E4 F4\nV lyrics: one two Twin- kle\n\
         bar 2\nV: G4/2 A4\nV lyrics: lit- tle\n",
    );
    // New pitches keep the words.
    let after = edited(&before, "bar 1\nV: D4/4 E4 F4 G4\n").document;
    assert_eq!(
        lines(&after, 0),
        ["V: D4/4 E4 F4 G4", "V lyrics: one two Twin- kle"]
    );
    // Words alone, with a syllable held over the barline.
    let after = edited(&before, "bar 1\nV lyrics: a b c d-\nbar 2\nV lyrics: e _\n").document;
    assert_eq!(lines(&after, 0)[1], "V lyrics: a b c d-");
    assert_eq!(lines(&after, 1)[1], "V lyrics: e _");
    // A note that goes takes its syllable, which is named.
    let outcome = edited(&before, "bar 1\nV: C4/2 E4/4 F4\n");
    assert_eq!(
        lines(&outcome.document, 0)[1],
        "V lyrics: one Twin- kle",
        "{}",
        said(&outcome.notes)
    );
    assert_eq!(
        said(&outcome.notes),
        "hint lost: bar 1 V.1: the syllable \"two\""
    );
    let findings = refused(&before, "bar 2\nV lyrics: one\n");
    assert_eq!(findings[0].code, "lyrics-count", "{}", said(&findings));
}

#[test]
fn clefs_graces_and_tuplets_are_rewritten() {
    font_or_skip!();
    let before = built("part P1 clefs=bass\nbar 1\nP1: C3/1\nbar 2\nP1: C3/4 D3 E3 F3\n");
    for line in [
        "P1: clef=treble C4/4 D4 E4 F4",
        "P1: C3/4 D3 clef=tenor E3 F3",
        "P1: grace{B2/8} C3/4 3{D3/8 E3 F3} E3?/4!trill G3=",
        "P1: [C3 E3]/2~ [C3 E3]/4( F3)",
    ] {
        let after = edited(&before, &format!("bar 2\n{line}\n")).document;
        assert_eq!(lines(&after, 1), [line], "{}", shown(&after));
        // And back, to what it was.
        let back = edited(&after, "bar 2\nP1: clef=bass C3/4 D3 E3 F3\n").document;
        assert_eq!(lines(&back, 1), ["P1: C3/4 D3 E3 F3"], "{line}");
    }
    let clefs = edited(&before, "bar 2\nP1: C3/4 D3 clef=tenor E3 F3\n").document;
    let after = edited(&clefs, "bar 2\nP1: C3/4 D3 clef=tenor G3 F3\n").document;
    assert_eq!(lines(&after, 1), ["P1: C3/4 D3 clef=tenor G3 F3"]);

    // A clef on the first bar is the one the part starts in.
    let after = edited(&before, "bar 1\nP1: clef=treble C5/1\n").document;
    assert!(shown(&after).contains("part P1 clefs=treble\n"));
}

/// The voice lines of the bar at `index`, as `show` writes them.
fn voice_lines(score: &Score, index: usize) -> Vec<form::Statement> {
    otofu_text::show::script(score, index..index + 1, &[])
        .lines
        .into_iter()
        .map(|line| line.statement)
        .filter(|statement| matches!(statement, Statement::Voice { .. }))
        .collect()
}

/// Moves the `pick`th head of the line a step up, and answers whether there
/// was one that no tie touches.
fn move_one(tokens: &mut [Token], pick: &mut usize, held: &mut bool) -> bool {
    for token in tokens {
        match token {
            Token::Tuplet { events, .. } => {
                if move_one(events, pick, held) {
                    return true;
                }
            }
            Token::Event(event) => {
                // A note a tie leads to has to stay as the tie says.
                let reached = *held;
                let tied = event.marks.contains(&form::Mark::Tie);
                *held = tied
                    || matches!(&event.body, Body::Notes(heads) if heads.iter().any(|head| head.tie));
                if let Body::Notes(heads) = &mut event.body {
                    for at in 0..heads.len() {
                        let head = &mut heads[at];
                        if *pick > 0 {
                            *pick -= 1;
                            continue;
                        }
                        if reached || tied || head.tie {
                            return false;
                        }
                        head.pitch = step_up(head.pitch);
                        // As `show` orders the heads of a chord.
                        heads.sort_by_key(|head| {
                            (head.pitch.diatonic_position(), head.pitch.alter_quarters)
                        });
                        return true;
                    }
                }
            }
            Token::Clef(_) => {}
        }
    }
    false
}

fn step_up(pitch: Pitch) -> Pitch {
    let steps = [
        Step::C,
        Step::D,
        Step::E,
        Step::F,
        Step::G,
        Step::A,
        Step::B,
    ];
    let next = steps
        .iter()
        .position(|&step| step == pitch.step)
        .unwrap_or(0)
        + 1;
    Pitch::altered(
        steps[next % 7],
        pitch.alter_quarters,
        pitch.octave + i8::from(next == 7),
    )
}

/// What a change of one pitch may touch in its bar, taken off.
fn settled(mut measure: Measure, voice: u8) -> Measure {
    for held in &mut measure.voices {
        for event in &mut held.events {
            if let Event::Chord(chord) = event {
                let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
                for note in graces.chain(&mut chord.notes) {
                    note.accidental = None;
                    note.accidental_parentheses = false;
                }
                if held.number == voice {
                    chord.stem = StemDirection::Automatic;
                }
            }
        }
    }
    measure
}

#[test]
fn a_random_note_changes_only_itself() {
    font_or_skip!();
    let mut seed = 1u64;
    let mut next = |bound: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % bound.max(1)
    };
    let mut sources = fixtures();
    sources.push(("minuet".to_string(), built(MINUET).score));
    let (mut changed, mut wrong) = (0, Vec::new());
    for (name, score) in &sources {
        let before = document(score.clone());
        let mut bars = before.score.parts.iter().flat_map(|part| &part.staves);
        let count = before.score.measure_count();
        // Refused, as `a_bar_not_every_staff_has_is_refused` has it.
        if bars.any(|staff| staff.measures.len() != count) {
            continue;
        }
        for _ in 0..6 {
            let bar = next(before.score.measure_count());
            let mut voices = voice_lines(&before.score, bar);
            if voices.is_empty() {
                continue;
            }
            let at = next(voices.len());
            let Statement::Voice { events, .. } = &mut voices[at] else {
                continue;
            };
            if !move_one(events, &mut next(6), &mut false) {
                continue;
            }
            let line = voices[at].to_string();
            let header = show(&before.score, bar..bar + 1, &[]);
            let bar_line = header
                .lines()
                .find(|held| held.starts_with("bar "))
                .expect("a bar line");
            let script = format!("{bar_line}\n{line}\n");
            let outcome = match tried(&before, &script) {
                Ok(outcome) => outcome,
                Err(findings) => {
                    wrong.push(format!("{name}:\n{script}{}", said(&findings)));
                    continue;
                }
            };
            changed += 1;
            let after = &outcome.document;
            let touched = differing(&before, after);
            let problems = otofu_document::lint(&after.score);
            let mut fault = String::new();
            if !problems.is_empty() && otofu_document::lint(&before.score).is_empty() {
                fault = format!("{problems:?}");
            }
            // A sign asked for where none was needed may be needed now.
            let unasked = |line: &str| {
                let mut said = String::new();
                for next in line.chars() {
                    if next != '=' || !said.ends_with(|last: char| last.is_ascii_digit()) {
                        said.push(next);
                    }
                }
                said
            };
            if unasked(&voice_lines(&after.score, bar)[at].to_string()) != unasked(&line) {
                fault = format!("reads {}", voice_lines(&after.score, bar)[at]);
            }
            for &(part, staff, index) in &touched {
                let was = &before.score.parts[part].staves[staff].measures[index];
                let is = &after.score.parts[part].staves[staff].measures[index];
                if index != bar {
                    // A tie that no longer leads here gives the next note its
                    // sign.
                    if settled(was.clone(), 0) != settled(is.clone(), 0) {
                        fault = format!("bar #{} changed", index + 1);
                    }
                    continue;
                }
                // One event of one voice, and no more than that.
                let differ: Vec<(u8, usize)> = was
                    .voices
                    .iter()
                    .zip(&is.voices)
                    .flat_map(|(was, is)| {
                        let number = was.number;
                        let a = settled(measure_of(was), number);
                        let b = settled(measure_of(is), number);
                        a.voices[0]
                            .events
                            .iter()
                            .zip(&b.voices[0].events)
                            .enumerate()
                            .filter(|(_, (was, is))| was != is || was.ids() != is.ids())
                            .map(|(at, _)| (number, at))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                if differ.len() > 1 || was.voices.len() != is.voices.len() {
                    fault = format!("events {differ:?} of bar #{} changed", index + 1);
                }
            }
            let ends = |document: &Document| -> Vec<Vec<(Id, SpannerKind)>> {
                document
                    .score
                    .parts
                    .iter()
                    .map(|part| {
                        part.spanners
                            .iter()
                            .map(|spanner| (spanner.id, spanner.kind))
                            .collect()
                    })
                    .collect()
            };
            if ends(&before) != ends(after) && outcome.notes.is_empty() {
                fault = "curves changed and nothing is said".to_string();
            }
            if !fault.is_empty() {
                wrong.push(format!("{name}:\n{script}{fault}"));
            }
        }
    }
    assert!(changed > 100, "{changed} notes changed");
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

fn measure_of(voice: &otofu_model::Voice) -> Measure {
    let mut measure = Measure::new(1);
    measure.voices.push(voice.clone());
    measure
}

/// How many directions of the score `wanted` picks.
fn directions(document: &Document, wanted: fn(&otofu_model::DirectionKind) -> bool) -> usize {
    document
        .score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(Event::directions)
        .filter(|direction| wanted(&direction.kind))
        .count()
}

#[test]
fn a_line_under_a_held_note_of_another_voice_is_shown_and_replaced() {
    font_or_skip!();
    let piece = built(
        "part P1 \"Piano\" clefs=treble,bass\nbar 1\nP1.1: C5/1\n\
         P1.1v2: E4/4!cresc F4 G4!cresc-end F4\nP1.2: C3/4!ped D3 E3!ped-end F3\n\
         P1.2v2: C2/1\n",
    );
    assert_eq!(
        lines(&piece, 0),
        [
            "P1.1: C5/1",
            "P1.1v2: E4/4!cresc F4 G4!cresc-end F4",
            "P1.2: C3/4!ped D3 E3!ped-end F3",
            "P1.2v2: C2/1",
        ]
    );
    // The hairpin written again takes the place of the one there.
    let after = edited(&piece, "bar 1\nP1.1v2: E4/4 F4!cresc G4 F4!cresc-end\n").document;
    let hairpins = |kind: &otofu_model::DirectionKind| {
        matches!(kind, otofu_model::DirectionKind::HairpinStart { .. })
    };
    assert_eq!(directions(&after, hairpins), 1);
    assert_eq!(lines(&after, 0)[1], "P1.1v2: E4/4 F4!cresc G4 F4!cresc-end");
}

#[test]
fn a_line_from_a_held_note_to_a_note_of_another_voice_is_shown() {
    let piece = built("part P1\nbar 1\nP1: C5/1!cresc\nP1v2: E4/4 F4 G4!cresc-end F4\n");
    assert_eq!(
        lines(&piece, 0),
        ["P1: C5/1!cresc", "P1v2: E4/4 F4 G4!cresc-end F4"]
    );
}

#[test]
fn a_pedal_is_not_put_down_while_it_is_down() {
    let text = "part P1\nbar 1\nP1: C5/4!ped D5 E5!ped-end F5\n\
                P1v2: C4/4 D4!ped E4 F4!ped-end\n";
    let findings = from_text(text).expect_err("two pedals at once");
    assert!(
        findings
            .iter()
            .any(|finding| finding.code == "line-open" && finding.message.contains("one pedal")),
        "{}",
        said(&findings)
    );

    font_or_skip!();
    // Whether the line sent has the pedal that starts first or the one that
    // starts later.
    let piece = built("part P1\nbar 1\nP1: C5/4 D5!ped E5!ped-end=after F5\nP1v2: C4/4 D4 E4 F4\n");
    for script in [
        "bar 1\nP1v2: C4/4!ped D4 E4!ped-end F4\n",
        "bar 1\nP1v2: C4/4 D4 E4!ped F4!ped-end=after\n",
    ] {
        let findings = refused(&piece, script);
        assert!(
            findings[0].message.contains("one pedal"),
            "{}",
            said(&findings)
        );
    }
    // One lifted where the next goes down, whichever voice says so first.
    let after = edited(&piece, "bar 1\nP1v2: C4/4!ped D4!ped-end E4 F4\n");
    assert_eq!(
        lines(&after.document, 0)[1],
        "P1v2: C4/4!ped D4!ped-end E4 F4"
    );
    edited(
        &built("part P1\nbar 1\nP1: C5/4 D5 E5!ped F5!ped-end=after\nP1v2: C4/4 D4 E4 F4\n"),
        "bar 1\nP1v2: C4/4!ped D4 E4!ped-end F4\n",
    );
}

/// Two bars of quarters in two voices.
fn two_voices() -> Document {
    built(
        "part P1\nbar 1\nP1: C5/4 D5 E5 F5\nP1v2: C4/4 D4 E4 F4\n\
         bar 2\nP1: C5/4 D5 E5 F5\nP1v2: C4/2 D4\n",
    )
}

/// What `show` writes of both bars, which says where each hairpin ends.
fn both(document: &Document) -> Vec<String> {
    [lines(document, 0), lines(document, 1)].concat()
}

#[test]
fn hairpins_that_run_at_once_keep_their_own_ends() {
    let text = "part P1\nbar 1\nP1: A4/2 G4/8!cresc G4/4!cresc-end A4/8\n\
                P1v2: G4/4 C4!dim F4/2!dim-end=after\n";
    assert_eq!(
        lines(&built(text), 0),
        [
            "P1: A4/2 G4/8!cresc G4/4!cresc-end A4/8",
            "P1v2: G4/4 C4!dim F4/2!dim-end=after",
        ]
    );

    font_or_skip!();
    // Two new ones of one script.
    let after = edited(
        &two_voices(),
        "bar 1\nP1: C5/4 D5!cresc E5!cresc-end F5\nP1v2: C4/4!dim D4 E4 F4!dim-end\n",
    )
    .document;
    assert_eq!(
        lines(&after, 0),
        [
            "P1: C5/4 D5!cresc E5!cresc-end F5",
            "P1v2: C4/4!dim D4 E4 F4!dim-end",
        ]
    );

    // One that started before the bar of the new one and still runs.
    let first = edited(
        &two_voices(),
        "bar 1\nP1: C5/4 D5!cresc E5 F5\nbar 2\nP1: C5/4 D5 E5 F5!cresc-end\n",
    )
    .document;
    let second = edited(&first, "bar 2\nP1v2: C4/2!dim D4!dim-end\n").document;
    assert_eq!(
        both(&second),
        [
            "P1: C5/4 D5!cresc E5 F5",
            "P1v2: C4/4 D4 E4 F4",
            "P1: C5/4 D5 E5 F5!cresc-end",
            "P1v2: C4/2!dim D4!dim-end",
        ]
    );
    // Taking the second out leaves the first, of a voice that is not sent.
    let back = edited(&second, "bar 2\nP1v2: C4/2 D4\n");
    assert_eq!(both(&back.document), both(&first));
    assert!(back.notes.is_empty(), "{:?}", back.notes);
}

/// Whether two hairpins of one number run at once on a staff of `document`, in
/// which case a reader of the file pairs their ends as it likes.
fn crossed(document: &Document) -> bool {
    let time = otofu_model::TimeSignature::new(4, 4);
    document
        .score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .any(|staff| {
            let mut ends = Vec::new();
            for (bar, measure) in staff.measures.iter().enumerate() {
                for voice in &measure.voices {
                    let mut onset = otofu_model::Beats::default();
                    for event in &voice.events {
                        for direction in event.directions() {
                            let (number, starts) = match direction.kind {
                                otofu_model::DirectionKind::HairpinStart { number, .. } => {
                                    (number, true)
                                }
                                otofu_model::DirectionKind::HairpinStop { number } => {
                                    (number, false)
                                }
                                _ => continue,
                            };
                            ends.push(((bar, onset + direction.offset), starts, number));
                        }
                        onset += event.whole_notes(&time);
                    }
                }
            }
            ends.sort();
            let mut running = Vec::new();
            ends.into_iter().any(|(_, starts, number)| {
                let held = running.contains(&number);
                match starts {
                    true => running.push(number),
                    false => running.retain(|&open| open != number),
                }
                starts && held
            })
        })
}

#[test]
fn a_hairpin_whose_end_moves_takes_another_number_where_it_must() {
    font_or_skip!();
    // Two that follow one another, and may share a number.
    let apart = edited(
        &two_voices(),
        "bar 1\nP1: C5/4!cresc D5 E5!cresc-end F5\n\
         bar 2\nP1v2: C4/2!dim D4!dim-end\n",
    )
    .document;
    // The first now runs into the second: by the line of either of its ends.
    let longer = edited(
        &apart,
        "bar 1\nP1: C5/4!cresc D5 E5 F5\nbar 2\nP1: C5/4 D5 E5 F5!cresc-end\n",
    )
    .document;
    assert!(!crossed(&longer));
    assert_eq!(
        both(&longer),
        [
            "P1: C5/4!cresc D5 E5 F5",
            "P1v2: C4/4 D4 E4 F4",
            "P1: C5/4 D5 E5 F5!cresc-end",
            "P1v2: C4/2!dim D4!dim-end",
        ]
    );
    // And the second starts where the first still runs.
    let earlier = edited(
        &longer,
        "bar 1\nP1v2: C4/4 D4!dim E4 F4\nbar 2\nP1v2: C4/2 D4!dim-end\n",
    );
    assert!(!crossed(&earlier.document));
    assert_eq!(
        both(&earlier.document),
        [
            "P1: C5/4!cresc D5 E5 F5",
            "P1v2: C4/4 D4!dim E4 F4",
            "P1: C5/4 D5 E5 F5!cresc-end",
            "P1v2: C4/2 D4!dim-end",
        ]
    );
}

#[test]
fn of_two_hairpins_that_start_together_the_one_sent_moves() {
    font_or_skip!();
    let piece = built(
        "part P1\nbar 1\nP1: C5/4!cresc D5!cresc-end E5 F5\n\
         P1v2: C4/4!cresc D4 E4 F4!cresc-end\n",
    );
    let after = edited(&piece, "bar 1\nP1v2: C4/4!cresc D4 E4!cresc-end F4\n").document;
    assert_eq!(
        lines(&after, 0),
        [
            "P1: C5/4!cresc D5!cresc-end E5 F5",
            "P1v2: C4/4!cresc D4 E4!cresc-end F4",
        ]
    );
}

#[test]
fn a_line_over_a_barline_is_changed_by_the_bar_that_is_sent() {
    font_or_skip!();
    let piece = edited(
        &two_voices(),
        "bar 1\nP1: C5/4 D5!cresc E5 F5\nP1v2: C4/4!ped D4 E4 F4\n\
         bar 2\nP1: C5/4 D5!cresc-end E5 F5\nP1v2: C4/2 D4!ped-end\n",
    )
    .document;
    // The second bar alone moves the ends.
    let after = edited(
        &piece,
        "bar 2\nP1: C5/4 D5 E5!cresc-end F5\nP1v2: C4/2!ped-end D4\n",
    );
    assert_eq!(
        both(&after.document),
        [
            "P1: C5/4 D5!cresc E5 F5",
            "P1v2: C4/4!ped D4 E4 F4",
            "P1: C5/4 D5 E5!cresc-end F5",
            "P1v2: C4/2!ped-end D4",
        ]
    );
    // The first bar alone moves the starts.
    let after = edited(
        &piece,
        "bar 1\nP1: C5/4!cresc D5 E5 F5\nP1v2: C4/4 D4!ped E4 F4\n",
    );
    assert_eq!(
        both(&after.document),
        [
            "P1: C5/4!cresc D5 E5 F5",
            "P1v2: C4/4 D4!ped E4 F4",
            "P1: C5/4 D5!cresc-end E5 F5",
            "P1v2: C4/2 D4!ped-end",
        ]
    );
}

#[test]
fn octave_lines_of_two_voices_keep_their_ends() {
    font_or_skip!();
    let piece =
        built("part P1\nbar 1\nP1: C6/4!8va D6 E6!8va-end F6\nP1v2: C4/4 D4!8vb E4 F4!8vb-end\n");
    let after = edited(&piece, "bar 1\nP1v2: C4/4 D4 E4 F4\n").document;
    assert_eq!(
        lines(&after, 0),
        ["P1: C6/4!8va D6 E6!8va-end F6", "P1v2: C4/4 D4 E4 F4"]
    );
    let again = edited(&after, "bar 1\nP1v2: C4/4!8va D4 E4!8va-end F4\n").document;
    assert_eq!(
        lines(&again, 0),
        [
            "P1: C6/4!8va D6 E6!8va-end F6",
            "P1v2: C4/4!8va D4 E4!8va-end F4",
        ]
    );
}

#[test]
fn a_tie_between_two_pitches_is_written_and_goes_with_its_mark() {
    font_or_skip!();
    let mut piece = built("part P1\nbar 1\nP1: F#5/2 G5\nbar 2\nP1: C5/1\n");
    // As only a file brings it.
    let measure = &piece.score.parts[0].staves[0].measures[0];
    let id = |event: usize| match &measure.voices[0].events[event] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("a note"),
    };
    let tie = Spanner::new(SpannerKind::Tie, id(0), id(1));
    piece.score.parts[0].spanners.push(tie);
    piece.score.assign_ids();
    let ties = |outcome: &Outcome| {
        outcome.document.score.parts[0]
            .spanners
            .iter()
            .filter(|spanner| spanner.kind == SpannerKind::Tie)
            .count()
    };
    assert_eq!(lines(&piece, 0), ["P1: F#5/2~ G5"]);

    // Sent back, or written still beside another change, it stays.
    let outcome = edited(&piece, &shown(&piece));
    assert!(outcome.changed.is_empty());
    assert!(outcome.document == piece);
    assert_eq!(ties(&edited(&piece, "bar 1\nP1: F#5/2~!f G5\n")), 1);

    for line in ["P1: F#5/2 G5", "P1: F#5/2( G5)"] {
        let outcome = edited(&piece, &format!("bar 1\n{line}\n"));
        assert_eq!(ties(&outcome), 0, "{line}");
        assert_eq!(lines(&outcome.document, 0), [line]);
        assert!(outcome.notes.is_empty(), "{}", said(&outcome.notes));
    }
}

#[test]
fn a_note_tied_from_another_spelling_keeps_its_sign() {
    font_or_skip!();
    let mut piece = built("part P1\nbar 1\nP1: F#4/2 Gb4\nbar 2\nP1: C5/1\n");
    let measure = &piece.score.parts[0].staves[0].measures[0];
    let id = |event: usize| match &measure.voices[0].events[event] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("a note"),
    };
    let tie = Spanner::new(SpannerKind::Tie, id(0), id(1));
    piece.score.parts[0].spanners.push(tie);
    piece.score.assign_ids();
    // A reminder in brackets is what a sign written anew would lose.
    let bracketed = |document: &Document| -> bool {
        let measure = &document.score.parts[0].staves[0].measures[0];
        match &measure.voices[0].events[1] {
            Event::Chord(chord) => chord.notes[0].accidental_parentheses,
            Event::Rest(_) => panic!("a note"),
        }
    };
    match &mut piece.score.parts[0].staves[0].measures[0].voices[0].events[1] {
        Event::Chord(chord) => chord.notes[0].accidental_parentheses = true,
        Event::Rest(_) => panic!("a note"),
    }
    let written = [Some(Accidental::Sharp), Some(Accidental::Flat)];
    assert_eq!(signs(&piece, 0), written);

    // `show` writes the brackets as `?`, which a line has to keep.
    assert_eq!(lines(&piece, 0)[0], "P1: F#4/2 Gb4?");
    for script in ["bar 2\nP1: D5/1\n", "bar 1\nP1: F#4/2!f Gb4?\n"] {
        let after = edited(&piece, script).document;
        assert_eq!(signs(&after, 0), written, "{script}");
        assert!(bracketed(&after), "{script}");
    }
}

#[test]
fn a_clef_is_written_on_the_first_voice() {
    let text = "part P1 clefs=bass\nbar 1\nP1: C3/2 D3\nP1v2: A2/4 clef=treble A4 B4 C5\n";
    let findings = from_text(text).expect_err("a clef of the second voice");
    assert_eq!(findings[0].code, "bad-mark", "{}", said(&findings));
    assert_eq!(findings[0].line, Some(4), "{}", said(&findings));
    // The second voice may say what the first says where it says it.
    built("part P1 clefs=bass\nbar 1\nP1: clef=treble C5/2 D5\nP1v2: clef=treble A4/1\n");
    // A staff with one voice in the bar has that voice for its first.
    built("part P1\nbar 1\nP1: C5/1\nP1v2: A4/1\nbar 2\nP1v2: clef=bass C3/1\n");

    font_or_skip!();
    let piece = built("part P1 clefs=bass\nbar 1\nP1: C3/2 D3\nP1v2: A2/1\nbar 2\n");
    for script in [
        "bar 1\nP1v2: A2/2 clef=treble A4\n",
        "bar 1\nP1v2: clef=treble A4/1\n",
    ] {
        let findings = refused(&piece, script);
        assert_eq!(findings[0].code, "bad-mark", "{}", said(&findings));
        assert!(
            findings[0].message.contains("first voice"),
            "{}",
            said(&findings)
        );
    }
    // On the first voice, or on both, it goes in and the second comes back
    // unchanged.
    let after = edited(
        &piece,
        "bar 1\nP1: C3/2 clef=treble D5\nP1v2: A2/2 clef=treble A4\n",
    )
    .document;
    let again = edited(&after, &shown(&after));
    assert!(again.changed.is_empty(), "{:?}", again.changed);
    let added = edited(
        &piece,
        "bar 2\nP1v2: clef=treble A4/1\nP1: clef=treble C5/1\n",
    );
    assert_eq!(lines(&added.document, 1)[0], "P1: clef=treble C5/1");
}

/// `text` built, with the stop of each tuplet of the bar at `index` taken off,
/// as a file may have it.
fn unstopped(text: &str, index: usize) -> Document {
    let mut document = built(text);
    let measure = &mut document.score.parts[0].staves[0].measures[index];
    for event in &mut measure.voices[0].events {
        match event {
            Event::Chord(chord) => chord.tuplet_stop = false,
            Event::Rest(rest) => rest.tuplet_stop = false,
        }
    }
    document
}

fn open_tuplets(document: &Document) -> usize {
    check(&document.score)
        .iter()
        .filter(|finding| finding.code == "tuplet-open")
        .count()
}

#[test]
fn a_line_sent_back_closes_an_open_tuplet() {
    font_or_skip!();
    let piece = unstopped(
        "part P1\nbar 1\nP1: C5/1\nbar 2\nP1: 3{E5/8 D5 C5} D5/4 E5 F5\n",
        1,
    );
    assert_eq!(open_tuplets(&piece), 1);
    let whole = shown(&piece);
    let outcome = edited(&piece, &whole);
    assert_eq!(runs(&outcome), [(1, 2)]);
    assert_eq!(open_tuplets(&outcome.document), 0);
    assert_eq!(shown(&outcome.document), whole);

    // A line that changes a note of the group closes it as well.
    let outcome = edited(&piece, "bar 2\nP1: 3{E5/8 D5 B4} D5/4 E5 F5\n");
    assert_eq!(open_tuplets(&outcome.document), 0);

    // Notes that do not make whole parts stay as the file has them.
    let mut short = piece.clone();
    short.score.parts[0].staves[0].measures[1].voices[0]
        .events
        .remove(2);
    let outcome = edited(&short, &shown(&short));
    assert!(outcome.changed.is_empty(), "{:?}", outcome.changed);
    assert!(outcome.document == short);
}

#[test]
fn a_bar_sent_as_it_was_is_told_with_its_errors() {
    font_or_skip!();
    let mut piece = built("part P1\nbar 1\nP1: C5/1\nbar 2\nP1: C5/1\nbar 3\nP1: E5/2 F5\n");
    // A tie between two pitches, which only a file brings.
    let measure = &piece.score.parts[0].staves[0].measures[2];
    let id = |event: usize| match &measure.voices[0].events[event] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("a note"),
    };
    let tie = Spanner::new(SpannerKind::Tie, id(0), id(1));
    piece.score.parts[0].spanners.push(tie);
    piece.score.assign_ids();

    let kept = |outcome: &Outcome| -> Vec<(usize, usize)> {
        let runs = outcome.unchanged.iter();
        runs.map(|run| (run.start, run.end)).collect()
    };

    let outcome = edited(&piece, "bar 2\nP1: D5/1\nbar 3\nP1: E5/2~ F5\n");
    assert_eq!(runs(&outcome), [(1, 2)]);
    assert_eq!(kept(&outcome), [(2, 3)]);
    let notes = said(&outcome.notes);
    assert!(
        notes.starts_with("error tie-pitch: bar 3 P1.1, beat 1:"),
        "{notes}"
    );

    // With nothing changed at all, and whatever bars a verb puts before it.
    let outcome = edited(&piece, "bar 3\nP1: E5/2~ F5\n");
    assert!(outcome.changed.is_empty());
    assert_eq!(kept(&outcome), [(2, 3)]);
    assert_eq!(outcome.notes.len(), 1);
    let outcome = edited(&piece, "bar 3\nP1: E5/2~ F5\ninsert 1 before 1\n");
    assert_eq!(kept(&outcome), [(3, 4)]);

    // A bar a verb only passes through was not sent.
    let outcome = edited(&piece, "transpose 3 +P8\n");
    assert!(outcome.unchanged.is_empty());
    let outcome = edited(&piece, "insert 1 after 1\n");
    assert!(outcome.unchanged.is_empty());
    assert!(outcome.notes.is_empty(), "{}", said(&outcome.notes));
}

/// A flute and a cello over five bars of one note each.
const DUO: &str = r#"part P1 "Flute" clefs=treble short="Fl."
part P2 "Cello" clefs=bass short="Vc."
bar 1 key=C time=4/4
P1: C5/1
P2: C3/1
bar 2
P1: D5/1
P2: D3/1
bar 3
P1: E5/1
P2: E3/1
bar 4
P1: F5/1
P2: F3/1
bar 5
P1: G5/1
P2: G3/1
"#;

/// The sounding keys of the part at `part`, one for each note.
fn heard(document: &Document, part: usize) -> Vec<i32> {
    let held = &document.score.parts[part];
    let measures = &held.staves[0].measures;
    measures
        .iter()
        .zip(held.transposes())
        .flat_map(|(measure, by)| {
            let events = measure.voices.iter().flat_map(|voice| &voice.events);
            events.filter_map(move |event| match event {
                Event::Chord(chord) => Some((by, chord.notes[0].pitch()?)),
                Event::Rest(_) => None,
            })
        })
        .map(|(by, pitch)| otofu_model::Transpose::sounding_quarters(by, pitch).div_euclid(2))
        .collect()
}

#[test]
fn switch_line_reaches_to_the_next_of_its_script() {
    font_or_skip!();
    let before = built(
        "part P1 instrument=\"Flute\"\nbar 1 time=4/4\nP1: E4/1\nbar 2\nP1: E4/1\nbar 3\nP1: E4/1\n",
    );
    let script = "bar 2\nP1 instrument: \"Piccolo\"\nbar 3\nP1 instrument: \"Flute\"\n";
    let after = edited(&before, script).document;
    let (was, is) = (heard(&before, 0), heard(&after, 0));
    // The piccolo cannot play the note, and the flute goes on as it was.
    assert_ne!(is[1], was[1]);
    assert_eq!((&is[0], &is[2]), (&was[0], &was[2]));
}

#[test]
fn switch_line_changes_the_music_there() {
    font_or_skip!();
    let before = built(DUO);
    let oboe = edited(&before, "bar 4\nP1 instrument: \"Oboe\"\n").document;

    // It holds to the part's next change, and no further.
    let outcome = edited(&oboe, "bar 2\nP1 instrument: \"Clarinet in Bb\"\n");
    // The bar after them states its key again, so it changes too.
    assert_eq!(runs(&outcome), [(1, 4)]);
    let after = outcome.document;
    assert_eq!(
        lines(&after, 1),
        ["P1 instrument: \"Clarinet in Bb\"", "P1: E5/1", "P2: D3/1"]
    );
    assert_eq!(lines(&after, 2), ["P1: F#5/1", "P2: E3/1"]);
    assert_eq!(
        lines(&after, 3)[..2],
        ["P1 instrument: \"Oboe\"", "P1: F5/1"]
    );
    assert_eq!(heard(&after, 0), heard(&before, 0));
    assert_eq!(after.score.parts[1], before.score.parts[1]);

    // The script's own text, whole or one line under its bar, changes nothing.
    for script in [
        shown(&after),
        "bar 2\nP1 instrument: \"Clarinet in Bb\"\n".to_string(),
        // Also where no change stands, and what is named plays there.
        "bar 3\nP1 instrument: \"Clarinet in Bb\"\n".to_string(),
    ] {
        let outcome = edited(&after, &script);
        assert!(outcome.changed.is_empty(), "{script}");
        assert_eq!(outcome.document.to_file(), after.to_file(), "{script}");
    }

    // Another short name leaves the music; another transposition writes it anew.
    let named = edited(
        &after,
        "bar 2\nP1 instrument: \"Clarinet in Bb\" short=\"\"\n",
    )
    .document;
    assert_eq!(
        lines(&named, 1)[0],
        "P1 instrument: \"Clarinet in Bb\" short=\"\""
    );
    assert_eq!(lines(&named, 2), lines(&after, 2));
    let sounded = edited(
        &after,
        "bar 2\nP1 instrument: \"Clarinet in Bb\" sounds=-m3\n",
    )
    .document;
    assert_eq!(
        lines(&sounded, 1)[..2],
        ["P1 instrument: \"Clarinet in Bb\" sounds=-m3", "P1: F5/1"]
    );
    assert_eq!(heard(&sounded, 0), heard(&before, 0));
    let nameless = edited(&after, "bar 2\nP1 instrument: sounds=-P5\n").document;
    assert_eq!(
        lines(&nameless, 1)[..2],
        ["P1 instrument: sounds=-P5", "P1: A5/1"]
    );
    assert_eq!(heard(&nameless, 0), heard(&before, 0));

    // Naming what a change without a name is read as states it, clef and all.
    let named = edited(&nameless, "bar 2\nP1 instrument: \"Flute\" sounds=-P5\n").document;
    assert_eq!(lines(&named, 1)[0], "P1 instrument: \"Flute\" sounds=-P5");

    // Lines act from the first bar on, whatever order the script has them in.
    let both = edited(
        &before,
        "bar 4\nP1 instrument: \"Flute\"\nbar 2\nP1 instrument: \"Oboe\"\n",
    )
    .document;
    assert_eq!(lines(&both, 1)[0], "P1 instrument: \"Oboe\"");
    assert_eq!(lines(&both, 3)[0], "P1 instrument: \"Flute\"");

    // What moved by octaves and the tie that went are told.
    let tied = edited(&before, "bar 1\nP1: C5/1~\nbar 2\nP1: C5/1\n").document;
    let outcome = edited(&tied, "bar 2\nP1 instrument: \"Double Bass\"\n");
    let notes = said(&outcome.notes);
    assert!(notes.contains("the tie from bar 1"), "{notes}");
    assert!(notes.contains("into the range of Double Bass"), "{notes}");
}

#[test]
fn switch_line_keeps_its_clef_after_a_clef_of_an_earlier_bar() {
    font_or_skip!();
    let before = built(DUO);
    let oboe = edited(&before, "bar 4\nP1 instrument: \"Oboe\"\n").document;

    // The oboe reads the clef the flute did, which the line of bar 2 changes.
    let after = edited(
        &before,
        "bar 2\nP1: clef=alto D4/1\nbar 4\nP1 instrument: \"Oboe\"\n",
    )
    .document;

    let clefs = |document: &Document| {
        let measures = &document.score.parts[0].staves[0].measures;
        measures[3].attributes.clef
    };
    assert_eq!(clefs(&oboe), None);
    assert_eq!(clefs(&after), Some(otofu_model::Clef::TREBLE));
    // A later bar of the script is read after that, so its own clef holds.
    let later = edited(
        &before,
        "bar 2\nP1: clef=alto D4/1\nbar 4\nP1 instrument: \"Oboe\"\nbar 5\nP1: clef=alto G4/1\n",
    )
    .document;
    assert_eq!(lines(&later, 4)[0], "P1: clef=alto G4/1");
}

#[test]
fn switch_line_goes_before_the_notes_of_its_bar() {
    font_or_skip!();
    let before = built(DUO);
    let outcome = edited(
        &before,
        "bar 2\nP1: D5/2 D5\nP1 instrument: \"Clarinet in Bb\"\n",
    );
    let after = outcome.document;
    // The line's notes are the clarinet's, and are not written anew.
    assert_eq!(lines(&after, 1)[1], "P1: D5/2 D5");
    assert_eq!(heard(&after, 0)[1..3], [72, 72]);
    // The bars it was not sent sound as before.
    assert_eq!(heard(&after, 0)[3..], heard(&before, 0)[2..]);
}

#[test]
fn switch_line_dash_takes_it_off() {
    font_or_skip!();
    let before = built(DUO);
    let changed = edited(&before, "bar 2\nP1 instrument: \"Clarinet in Bb\"\n").document;

    let after = edited(&changed, "bar 2\nP1 instrument: -\n").document;

    assert_eq!(shown(&after), shown(&before));
    assert_eq!(heard(&after, 0), heard(&before, 0));
    // Where no change stands, there is nothing to take off.
    let outcome = edited(&changed, "bar 3\nP1 instrument: -\n");
    assert!(outcome.changed.is_empty());
    assert_eq!(outcome.document.to_file(), changed.to_file());
}

#[test]
fn switch_line_takes_empty_bars_to_drums_and_back() {
    font_or_skip!();
    let before = built(
        "part P1 \"Timpani\" clefs=bass instrument=\"Timpani\"\nbar 1 key=1# time=4/4\n\
         P1: G2/1\nbar 2\nP1: r/1\nbar 3\nP1: G2/1\n",
    );
    let drums = edited(
        &before,
        "bar 2\nP1 instrument: \"Drum Set\"\nP1: sn/4 sn sn sn\nbar 3\nP1 instrument: \"Timpani\"\n",
    )
    .document;
    let part = &drums.score.parts[0];
    assert_eq!(part.staves[0].drum_bars(), [false, true, false]);
    assert!(part.staves[0].measures[1].attributes.key_hidden);
    assert_eq!(
        lines(&drums, 1),
        ["P1 instrument: \"Drum Set\"", "P1: sn/4 sn sn sn"]
    );

    // With notes in it the stretch does not turn back, until they are gone.
    let findings = refused(&drums, "bar 2\nP1 instrument: -\n");
    assert!(
        said(&findings).contains("bars with notes do not change to or from percussion"),
        "{}",
        said(&findings)
    );
    let emptied = edited(&drums, "bar 2\nP1: r/1\n").document;
    let back = edited(&emptied, "bar 2\nP1 instrument: -\n").document;
    assert_eq!(shown(&back), shown(&before));
}

#[test]
fn a_key_item_is_written_on_a_staff_pitched_in_its_bar() {
    font_or_skip!();
    // Each part is of drums in one bar, the upper one in the second.
    let before = built(
        "part P1 \"Flute\" clefs=treble\npart P2 \"Clarinet in Bb\" clefs=treble sounds=-M2\n\
         bar 1 key=C time=4/4\nbar 2\nP1 instrument: \"Drum Set\"\nbar 3\n\
         P1 instrument: \"Flute\"\nP2 instrument: \"Drum Set\"\nbar 4\n\
         P2 instrument: \"Clarinet in Bb\"\n",
    );
    let after = edited(&before, "bar 2 key=1#\n").document;
    let text = shown(&after);
    assert!(text.contains("bar 2 key=1#"), "{text}");
}

#[test]
fn switch_line_refusals_of_an_edit() {
    font_or_skip!();
    let before = built(DUO);
    for (script, message) in [
        (
            "bar 1\nP1 instrument: \"Oboe\"\n",
            "the first bar takes no instrument line",
        ),
        (
            "bar 1\nP1 instrument: -\n",
            "the first bar takes no instrument line",
        ),
        (
            "bar 2\nP1 instrument: \"Percussion\"\n",
            "bars with notes do not change to or from percussion",
        ),
        (
            "bar 2\nQ instrument: \"Oboe\"\n",
            "there is no part Q; the parts are: P1, P2",
        ),
        (
            "bar 2\nP1 instrument: \"Oboe\"\nP1 instrument: \"Flute\"\n",
            "already has a P1 instrument line",
        ),
    ] {
        let findings = refused(&before, script);
        assert!(
            said(&findings).contains(message),
            "{script}{}",
            said(&findings)
        );
        assert!(findings[0].line.is_some(), "{script}");
    }
}

/// Both forms, a reminder in brackets and one without, ties over a barline,
/// graces, a chord, two voices and a transposing part.
const QUARTERS: &str = "part P1\npart P2 sounds=-M2\nbar 1 time=4/4\n\
                        P1: Cq#5/4 Cq#5 Dn^5= grace{Env5/8} Dn^5?/4\nP1v2: Abv4/1\n\
                        P2: [Fqb4 A#^4]/1~\nbar 2\nP1: Cn^5/4 Cq#5 F#v5/2\n\
                        P2: [Fqb4 A#^4]/1\n";

/// The printed signs of the first voice of a bar of the first part, graces
/// first, each with whether it is in brackets.
fn printed(document: &Document, bar: usize) -> Vec<(Option<Accidental>, bool)> {
    document.score.parts[0].staves[0].measures[bar].voices[0]
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            graces.chain(&chord.notes)
        })
        .map(|note| (note.accidental, note.accidental_parentheses))
        .collect()
}

/// That each bar of `document`, sent back whole and line by line as `show`
/// writes it, leaves the file as it is.
fn takes_its_own_text(document: &Document) {
    let bytes = document.to_file();
    for bar in 0..document.score.measure_count() {
        let whole = lines(document, bar);
        let line = format!("bar {}", bar + 1);
        let alone = whole.iter().map(|held| format!("{line}\n{held}\n"));
        for script in std::iter::once(format!("{line}\n{}\n", whole.join("\n"))).chain(alone) {
            let outcome = edited(document, &script);
            assert!(outcome.changed.is_empty(), "{script}");
            assert_eq!(outcome.document.to_file(), bytes, "{script}");
        }
    }
}

#[test]
fn quarter_token_unchanged_changes_nothing() {
    font_or_skip!();
    let before = built(QUARTERS);
    takes_its_own_text(&before);

    // Signs that are missing, or that do not spell their notes, stay so.
    let mut score = before.score.clone();
    let mut wrong = [
        None,
        Some(Accidental::Natural),
        Some(Accidental::QuarterFlat),
    ]
    .into_iter()
    .cycle();
    for voice in &mut score.parts[0].staves[0].measures[0].voices {
        for event in &mut voice.events {
            if let Event::Chord(chord) = event {
                for note in &mut chord.notes {
                    note.accidental = wrong.next().expect("they go round");
                    note.accidental_parentheses = false;
                }
            }
        }
    }
    takes_its_own_text(&document(score));
}

#[test]
fn quarter_token_written_prints_only_the_signs_needed() {
    font_or_skip!();
    let before = built("part P1\nbar 1 time=4/4\nP1: C4/1\n");
    let after = edited(
        &before,
        "bar 1\nP1: Cn^4/4 Cn^4 grace{Cn^4/8} Cn^4/4 [Cn^4 Dbv4]/4\n",
    )
    .document;
    let up = (Some(Accidental::NaturalUp), false);
    let down = (Some(Accidental::FlatDown), false);
    let none = (None, false);
    assert_eq!(printed(&after, 0), [up, none, none, none, none, down]);

    // The same through a note that is kept, as its grace is.
    let graced = edited(
        &after,
        "bar 1\nP1: Cn^4/4 Cn^4 grace{Cn^4/8} Cn^4/4 grace{Dbv4/8 Dbv4} [Cn^4 Dbv4]/4\n",
    )
    .document;
    assert_eq!(
        printed(&graced, 0),
        [up, none, none, none, down, none, none, none]
    );
}

#[test]
fn quarter_token_of_a_kept_note_changes_its_sign() {
    font_or_skip!();
    let before = built(QUARTERS);
    // A printed sign takes the one named.
    let script = "bar 2\nP1: Cq#5/4 Cq#5 F#v5/2\n";
    let after = edited(&before, script).document;
    assert_eq!(
        printed(&after, 1)[0],
        (Some(Accidental::QuarterSharp), false)
    );
    // Where none is printed, the other name changes nothing.
    let outcome = edited(&before, "bar 2\nP1: Cn^5/4 Cn^5 F#v5/2\n");
    assert!(outcome.changed.is_empty(), "{}", shown(&outcome.document));
}

#[test]
fn quarter_token_keeps_its_arrow_under_a_reminder() {
    font_or_skip!();
    // Both forms are printed, so a sign written anew would be the default.
    let before = built("part P1\nbar 1 time=4/4\nP1: Cn^4/4 Cn^4 Dq#4/2\n");
    for (mark, brackets) in [("?", true), ("=", false)] {
        let script = format!("bar 1\nP1: Cn^4/4 Cn^4{mark} Dq#4/2\n");
        let asked = edited(&before, &script).document;
        let arrow = Some(Accidental::NaturalUp);
        assert_eq!(printed(&asked, 0)[1], (arrow, brackets));

        let first = format!("bar 1\nP1: Cn^4{mark}/4 Cn^4 Dq#4/2\n");
        let asked = edited(&before, &first).document;
        assert_eq!(printed(&asked, 0)[0], (arrow, brackets));
        let back = edited(&asked, "bar 1\nP1: Cn^4/4 Cn^4 Dq#4/2\n").document;
        assert_eq!(printed(&back, 0), printed(&before, 0));
    }
}

#[test]
fn quarter_token_without_a_sign_gets_one_when_the_bar_stops_saying_it() {
    font_or_skip!();
    let before = built("part P1\nbar 1 time=4/4\nP1: Cn^4/4 Cn^4 C4/2\n");
    assert_eq!(lines(&before, 0)[0], "P1: Cn^4/4 Cn^4 C4/2");
    let after = edited(&before, "bar 1\nP1: C4/4 Cn^4 C4/2\n").document;
    let none = (None, false);
    assert_eq!(
        printed(&after, 0),
        [
            none,
            (Some(Accidental::NaturalUp), false),
            (Some(Accidental::Natural), false),
        ]
    );
}

#[test]
fn quarter_token_stays_through_a_transposition_and_a_new_key() {
    font_or_skip!();
    let before = built("part P1\nbar 1 time=4/4\nP1: Cq#4/4 Dn^4 Eqb4 Fq#4\n");
    let up = edited(&before, "transpose all +M2\n").document;
    assert_eq!(lines(&up, 0)[0], "P1: Dq#4/4 En^4 Fq#4 Gq#4");
    takes_its_own_text(&up);
    let keyed = edited(&before, "bar 1 key=D\n").document;
    assert_eq!(lines(&keyed, 0)[0], "P1: Cq#4/4 Dn^4 Eqb4 Fq#4");
    takes_its_own_text(&keyed);
}

#[test]
fn playing_marks_are_put_on_and_taken_off_by_an_edit() {
    font_or_skip!();
    let before =
        built("part P1\nbar 1 time=4/4\nP1: C5/4 D5 [C4 E4] G4!staccato\nbar 2\nP1: C5/1\n");
    let plain = lines(&before, 0);
    for (name, mark) in form::ARTICULATIONS {
        if mark.follows_the_note() || name == "staccato" {
            continue;
        }
        let script = format!("bar 1\nP1: C5/4!{name} D5 [C4 E4]!{name} G4!staccato!{name}\n");
        let marked = edited(&before, &script);
        let held: Vec<Vec<Articulation>> = marked.document.score.parts[0].staves[0].measures[0]
            .voices[0]
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord.articulations.clone()),
                Event::Rest(_) => None,
            })
            .collect();
        assert_eq!(
            held,
            [
                vec![mark],
                Vec::new(),
                vec![mark],
                vec![Articulation::Staccato, mark]
            ],
            "{script}"
        );
        let own = shown(&marked.document);
        let again = edited(&marked.document, &own);
        assert!(again.changed.is_empty(), "{own}");
        assert_eq!(again.document.to_file(), marked.document.to_file(), "{own}");
        let off = edited(&marked.document, &format!("bar 1\n{}\n", plain[0]));
        assert_eq!(lines(&off.document, 0), plain, "{name}");
        // Notes replaced take their marks with them: the form writes each one,
        // so none is something it has no words for.
        let replaced = edited(&marked.document, "bar 1\nP1: r/1\n");
        assert_eq!(said(&replaced.notes), "", "{name}");
    }
}

#[test]
fn flat_beams_stay_when_a_pitch_is_rewritten() {
    font_or_skip!();
    let mut before = built("part P1\nbar 1\nP1: C5/8 D5 E5 F5 G5/2\n");
    for event in &mut before.score.parts[0].staves[0].measures[0].voices[0].events[..2] {
        if let Event::Chord(chord) = event {
            chord.flat_beam = true;
        }
    }
    let flat = |document: &Document| -> Vec<bool> {
        document.score.parts[0].staves[0].measures[0].voices[0]
            .events
            .iter()
            .map(|event| matches!(event, Event::Chord(chord) if chord.flat_beam))
            .collect()
    };
    // The second note is another one in the same slot; the first stays.
    let after = edited(&before, "bar 1\nP1: C5/8 A5 E5 F5 G5/2\n").document;
    assert_eq!(flat(&after), [true, true, false, false, false]);
}

#[test]
fn beam_over_rests_is_kept_when_notes_and_rests_change_places() {
    use otofu_model::BeamAction::{self, Begin, Continue, End};
    font_or_skip!();
    // Sixteenths under one written beam, the second of them a rest.
    let mut before = built("part P1\nbar 1\nP1: C5/16 r C5 C5 r/4 r/2\n");
    let events = &mut before.score.parts[0].staves[0].measures[0].voices[0].events;
    for (event, beams) in events
        .iter_mut()
        .filter(|event| matches!(event, Event::Chord(_)))
        .zip([[Begin, Begin], [Continue, Continue], [End, End]])
    {
        if let Event::Chord(chord) = event {
            chord.beams = beams.to_vec();
        }
    }
    let beams = |script: &str| -> Vec<Vec<BeamAction>> {
        edited(&before, script).document.score.parts[0].staves[0].measures[0].voices[0].events[..4]
            .iter()
            .map(|event| match event {
                Event::Chord(chord) => chord.beams.clone(),
                Event::Rest(_) => Vec::new(),
            })
            .collect()
    };
    // A note written onto the rest joins the beam over it.
    assert_eq!(
        beams("bar 1\nP1: C5/16 D5 C5 C5 r/4 r/2\n"),
        [
            vec![Begin, Begin],
            vec![Continue, Continue],
            vec![Continue, Continue],
            vec![End, End]
        ]
    );
    // A rest at an edge leaves the group, and one inside stays under it.
    assert_eq!(
        beams("bar 1\nP1: r/16 r C5 C5 r/4 r/2\n"),
        [vec![], vec![], vec![Begin, Begin], vec![End, End]]
    );
    assert_eq!(
        beams("bar 1\nP1: C5/16 r r C5 r/4 r/2\n"),
        [vec![Begin, Begin], vec![], vec![], vec![End, End]]
    );
}
