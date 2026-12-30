//! Bar items, and bars put in, taken out, copied and divided again.

use otofu_document::Document;
use otofu_font::SmuflFont;
use otofu_model::{
    Accidental, Barline, Beats, Break, Duration, EndingStop, Event, Key, Measure, TimeSignature,
};
use otofu_text::{Finding, Outcome, edit_text, from_text, show};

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

/// The outcome of a script that is sound, on a document that still opens and
/// has as many bars on every staff.
fn edited(document: &Document, script: &str) -> Outcome {
    let outcome =
        tried(document, script).unwrap_or_else(|findings| panic!("{}\n{script}", said(&findings)));
    let score = &outcome.document.score;
    let problems = otofu_document::lint(score);
    assert!(problems.is_empty(), "{problems:?}\n{script}");
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        assert_eq!(staff.measures.len(), score.measure_count(), "{script}");
    }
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

fn count(document: &Document) -> usize {
    document.score.measure_count()
}

/// The measures of one bar, a staff at a time.
fn measures(document: &Document, index: usize) -> impl Iterator<Item = &Measure> {
    document
        .score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .map(move |staff| &staff.measures[index])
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

#[test]
fn later_lines_see_new_numbers() {
    font_or_skip!();
    let before = built(MINUET);
    let outcome = edited(&before, "insert 2 after 4\nbar 5\nP1.1: C5/2.\n");
    let after = &outcome.document;
    assert_eq!(count(after), 7);
    assert_eq!(lines(after, 4), ["P1.1: C5/2.", "P1.2: r/bar"]);
    assert_eq!(lines(after, 5), ["P1.1: r/bar", "P1.2: r/bar"]);
    assert_eq!(lines(after, 6), lines(&before, 4));
    assert_eq!(head(after, 6), "bar 7 line=final");
    // Bars that are only numbered anew have not changed.
    let runs: Vec<_> = outcome
        .changed
        .iter()
        .map(|run| (run.start, run.end))
        .collect();
    assert_eq!(runs, [(4, 6)]);

    let script = "delete 2\nbar 2\nP1.1: E5/2.\ninsert 1 before 1\nbar 1\nP1.2: G3/2.\n";
    let after = edited(&before, script).document;
    assert_eq!(count(&after), 5);
    assert_eq!(lines(&after, 0), ["P1.1: r/bar", "P1.2: G3/2."]);
    assert_eq!(head(&after, 0), "bar 1 key=1# time=3/4");
    assert_eq!(lines(&after, 1), lines(&before, 0));
    // What was bar 3, and then bar 2, took the line.
    assert_eq!(lines(&after, 2), ["P1.1: E5/2.", "P1.2: C4/2."]);

    // Many at once, and a number that is no longer there.
    let after = edited(&before, "insert 40 after 2\n").document;
    assert_eq!(count(&after), 45);
    assert_eq!(lines(&after, 42), lines(&before, 2));
    let findings = refused(&before, "delete 5\nbar 9\nP1.1: E5/2.\n");
    assert_eq!(findings[0].code, "bar-unknown", "{}", said(&findings));

    // A line after a verb needs its bar said again.
    let findings = refused(&before, "bar 2\ndelete 1\nP1.1: E5/2.\n");
    assert_eq!(findings[0].code, "bar-order", "{}", said(&findings));
}

#[test]
fn key_reaches_transposing_parts() {
    font_or_skip!();
    let before = built(
        "part Cl \"Clarinet\" sounds=-M2\npart P \"Piano\" clefs=treble,bass\n\
         bar 1 key=C\nbar 2\nCl: F4/1\nP.1: F4/1\nbar 3\n",
    );
    let after = edited(&before, "bar 2 key=G\n").document;
    assert_eq!(head(&after, 1), "bar 2 key=1#");
    // The clarinet writes a tone higher.
    let keys: Vec<_> = measures(&after, 1)
        .map(|measure| measure.attributes.key.clone())
        .collect();
    assert_eq!(keys, [3, 1, 1].map(|fifths| Some(Key::Fifths(fifths))));
    // Every note stays and says its sign anew.
    assert_eq!(lines(&after, 1), lines(&before, 1));
    let signs: Vec<_> = measures(&after, 1)
        .take(2)
        .map(|measure| match &measure.voices[0].events[0] {
            Event::Chord(chord) => chord.notes[0].accidental,
            Event::Rest(_) => None,
        })
        .collect();
    assert_eq!(signs, [Some(Accidental::Natural); 2]);

    // The next change ends it, and what is so already changes nothing.
    let after = edited(&before, "bar 3 key=Eb\nbar 1 key=D\n").document;
    assert_eq!(head(&after, 0), "bar 1 key=2# time=4/4");
    assert_eq!(head(&after, 2), "bar 3 key=3b line=final");
    assert!(edited(&before, "bar 2 key=C\n").changed.is_empty());
}

#[test]
fn time_that_later_bars_do_not_fit_names_rebar() {
    font_or_skip!();
    let before = built(MINUET);
    let findings = refused(&before, "bar 2 time=2/4\n");
    let first = &findings[0];
    assert_eq!(
        (first.code, first.bar, first.line),
        ("bar-long", Some(2), Some(1)),
        "{}",
        said(&findings)
    );
    assert!(
        first.message.contains("3 beats written, 2 needed"),
        "{first}"
    );
    assert!(first.message.contains("`rebar 2-5 2/4`"), "{first}");

    let findings = refused(&before, "bar 2 time=4/4\n");
    assert_eq!(findings[0].code, "bar-short", "{}", said(&findings));

    // Bars written anew to the new metre fit it, up to the old one.
    let script = "bar 2 time=2/4\nP1.1: D5/2\nP1.2: B3/2\nbar 3 time=3/4\n";
    let after = edited(&before, script).document;
    assert_eq!(head(&after, 1), "bar 2 time=2/4");
    assert_eq!(head(&after, 2), "bar 3 time=3/4");
    assert_eq!(lines(&after, 1), ["P1.1: D5/2", "P1.2: B3/2"]);
    assert_eq!(lines(&after, 3), lines(&before, 3));

    // A bar of rests is as long as its metre.
    let empty = built("part P\nbar 1\nbar 2\n");
    let after = edited(&empty, "bar 1 time=5/8\n").document;
    assert_eq!(head(&after, 0), "bar 1 key=C time=5/8");
}

#[test]
fn time_changed_and_changed_back_in_one_script() {
    font_or_skip!();
    let before = built(MINUET);
    for script in [
        "bar 2 time=2/4\nbar 2 time=3/4\n",
        "bar 1 time=4/4\nbar 1 time=3/4\n",
        "bar 3 time=6/8\ninsert 1 after 5\nbar 3 time=3/4\ndelete 6\n",
    ] {
        let outcome = edited(&before, script);
        assert!(outcome.changed.is_empty(), "{script}{:?}", outcome.changed);
        assert_eq!(outcome.document.to_file(), before.to_file(), "{script}");
    }
}

#[test]
fn rebar_takes_beats_in_groups() {
    font_or_skip!();
    let before = built("part P\nbar 1 time=5/8\nP: C4/8 D4/8 E4/8 F4/8 G4/8\n");
    let after = edited(&before, "rebar 1 3+2/8\n").document;
    assert_eq!(head(&after, 0), "bar 1 key=C time=3+2/8 line=final");
}

#[test]
fn rebar_divides_the_music() {
    font_or_skip!();
    let before = built(
        "part P\nbar 1 time=2/4\nP: C4/4 D4\nbar 2\nP: E4/4 F4\nbar 3\nP: G4/2\nbar 4\nP: A4/2\n",
    );
    let after = edited(&before, "rebar 1-4 4/4\n").document;
    assert_eq!(count(&after), 2);
    assert_eq!(lines(&after, 0), ["P: C4/4 D4 E4 F4"]);
    assert_eq!(lines(&after, 1), ["P: G4/2 A4"]);

    // Later lines count the bars there are now.
    let after = edited(&before, "rebar 1-4 4/4\nbar 2\nP: B4/1\n").document;
    assert_eq!(lines(&after, 1), ["P: B4/1"]);

    // And back.
    let there = edited(&before, "rebar 1-4 4/4\n").document;
    let back = edited(&there, "rebar 1-2 2/4\n").document;
    for index in 0..4 {
        assert_eq!(lines(&back, index), lines(&before, index));
    }

    // Three quarters are not a whole number of half bars, unless the score ends
    // there, where the last is filled out.
    let waltz = built(MINUET);
    let findings = refused(&waltz, "bar 1\nrebar 1-3 2/2\n");
    assert_eq!(
        (findings[0].code, findings[0].bar, findings[0].line),
        ("refused", Some(1), Some(2)),
        "{}",
        said(&findings)
    );
    assert!(
        findings[0].message.contains("whole number of 2/2"),
        "{}",
        said(&findings)
    );
    assert_eq!(count(&edited(&waltz, "rebar 1-5 2/4\n").document), 8);

    // A bar that stops short of its metre is not copied into the middle.
    let pickup = built("part P\nbar 0 short\nP: C4/4\nbar 1\nP: C4/1\nbar 2\nbar 3\n");
    let findings = refused(&pickup, "copy 0 to 2\n");
    assert!(
        findings[0].message.contains("wrong length"),
        "{}",
        said(&findings)
    );
    assert_eq!((findings[0].bar, findings[0].line), (Some(2), Some(1)));
    edited(&pickup, "copy 1 to 2\n");

    // Nor a full one onto a single staff of a bar that is short.
    let pickup = built("part A\npart B\nbar 0 short\nA: C4/4\nB: E4/4\nbar 1\nA: C4/1\nbar 2\n");
    let findings = refused(&pickup, "copy 1 A to 0 A\n");
    assert!(
        findings[0].message.contains("(B: 1 beat written"),
        "{}",
        said(&findings)
    );

    // Nor onto a staff the source hid, or into a gathered rest, where `lint`
    // does not look.
    let mut unseen = built("part A\npart B\nbar 0 short\nA: C4/4\nbar 1\nbar 2\nbar 3\n");
    for measure in &mut unseen.score.parts[1].staves[0].measures {
        measure.hidden_in_source = true;
    }
    let findings = refused(&unseen, "copy 0 A to 2 B\n");
    assert!(
        findings[0].message.contains("wrong length"),
        "{}",
        said(&findings)
    );
    for staff in unseen
        .score
        .parts
        .iter_mut()
        .flat_map(|part| &mut part.staves)
    {
        staff.measures[2].multiple_rest = Some(2);
    }
    let findings = refused(&unseen, "copy 0 A to 2 B\n");
    assert!(
        findings[0].message.contains("wrong length"),
        "{}",
        said(&findings)
    );

    let free = built("part P\nbar 1 time=free\nP: C4/4\n");
    let findings = refused(&free, "rebar 1 3/4\n");
    assert_eq!((findings[0].code, findings[0].bar), ("refused", Some(1)));
    assert!(
        findings[0].message.contains("free time"),
        "{}",
        said(&findings)
    );
}

#[test]
fn endings_and_repeat_from_items() {
    font_or_skip!();
    let before = built(MINUET);
    let script = "bar 1 repeat=start\nbar 3 ending=1\nbar 4 ending=1 repeat=end times=3\n\
                  bar 5 ending=2\n";
    let after = edited(&before, script).document;
    assert_eq!(head(&after, 0), "bar 1 key=1# time=3/4 repeat=start");
    assert_eq!(head(&after, 2), "bar 3 ending=1");
    assert_eq!(head(&after, 3), "bar 4 repeat=end times=3 ending=1");
    assert_eq!(head(&after, 4), "bar 5 ending=2 line=final");
    // Every staff has the signs, and the brackets one start and one stop.
    for measure in measures(&after, 2) {
        assert_eq!(measure.ending_start, Some(vec![1]));
        assert_eq!(measure.ending_stop, None);
    }
    for measure in measures(&after, 3) {
        assert_eq!(measure.ending_start, None);
        assert_eq!(measure.ending_stop, Some(EndingStop::Hooked));
        assert_eq!(measure.right_barline, Barline::RepeatEnd);
    }
    for measure in measures(&after, 4) {
        assert_eq!(measure.ending_start, Some(vec![2]));
        assert_eq!(measure.ending_stop, Some(EndingStop::Open));
    }
    // What the edit wrote is taken back unchanged.
    let text = show(&after.score, 0..count(&after), &[]);
    assert!(edited(&after, &text).changed.is_empty());

    let off = "bar 1 repeat=none\nbar 3 ending=none\nbar 4 ending=none repeat=none\n\
               bar 5 ending=none\n";
    let plain = edited(&after, off).document;
    assert!(plain.score == before.score);

    let findings = refused(&before, "bar 2 times=3\n");
    assert!(
        findings[0].message.contains("repeat=end"),
        "{}",
        said(&findings)
    );
    let findings = refused(&before, "bar 2 repeat=end line=double\n");
    assert!(
        findings[0].message.contains("repeat"),
        "{}",
        said(&findings)
    );
}

#[test]
fn a_tempo_is_replaced_and_taken_off() {
    font_or_skip!();
    let before = built(
        "part P\nbar 1 tempo=\"Allegro\" metronome=4:96 rehearsal=\"A\"\nP: C4/2 D4\nbar 2\n\
         P: E4/2 F4\n",
    );
    let after = edited(&before, "bar 1 tempo=\"Largo\"\n").document;
    assert_eq!(
        head(&after, 0),
        "bar 1 key=C time=4/4 tempo=\"Largo\" metronome=4:96 rehearsal=\"A\""
    );
    let after = edited(&after, "bar 1 metronome=2:48 tempo=none rehearsal=none\n").document;
    assert_eq!(head(&after, 0), "bar 1 key=C time=4/4 metronome=2:48");
    let after = edited(&after, "bar 1 tempo=\"Lento\"\n").document;
    assert_eq!(
        head(&after, 0),
        "bar 1 key=C time=4/4 tempo=\"Lento\" metronome=2:48"
    );

    // One on a later beat, beside the lines of the same bar.
    let script = "bar 2 tempo-change@3=\"rit.\" sign=fine\nP: E4/4 E4 F4/2\n";
    let after = edited(&before, script).document;
    assert_eq!(
        head(&after, 1),
        "bar 2 tempo-change@3=\"rit.\" line=final sign@5=fine"
    );
    assert_eq!(lines(&after, 1), ["P: E4/4 E4 F4/2"]);
    let off = edited(&after, "bar 2 tempo-change=none sign=none\n").document;
    assert_eq!(head(&off, 1), "bar 2 line=final");
    // A beat that has none keeps the one elsewhere.
    assert!(
        edited(&after, "bar 2 tempo-change@2=none\n")
            .changed
            .is_empty()
    );

    let findings = refused(&before, "bar 2 tempo@9=\"x\"\n");
    assert_eq!(findings[0].code, "beat-range", "{}", said(&findings));
}

#[test]
fn copy_over_the_end_adds_bars() {
    font_or_skip!();
    let before = built(MINUET);
    let outcome = edited(&before, "copy 1-2 to 5\n");
    let after = &outcome.document;
    assert_eq!(count(after), 6);
    assert_eq!(lines(after, 4), lines(&before, 0));
    assert_eq!(lines(after, 5), lines(&before, 1));
    assert_eq!(head(after, 5), "bar 6 line=final");

    // From the number after the last, as a bar line adds one.
    let after = edited(&before, "copy 1-3 to 6\n").document;
    assert_eq!(count(&after), 8);
    assert_eq!(lines(&after, 7), lines(&before, 2));
    let findings = refused(&before, "copy 1 to 8\n");
    assert_eq!(findings[0].code, "bar-unknown", "{}", said(&findings));

    // One staff, on another one.
    let after = edited(&before, "copy 2 P1.1 to 4 P1.2\n").document;
    assert_eq!(lines(&after, 3)[0], lines(&before, 3)[0]);
    assert_eq!(lines(&after, 3)[1], "P1.2: D5/4 G4!staccato G4!staccato");

    // A part that transposes otherwise keeps the sound.
    let parts = built("part Cl sounds=-M2\npart Fl\nbar 1\nCl: D4/1\nbar 2\n");
    let after = edited(&parts, "copy 1 Cl to 2 Fl\n").document;
    assert_eq!(lines(&after, 1), ["Cl: r/bar", "Fl: C4/1"]);
}

#[test]
fn delete_every_bar_is_refused() {
    font_or_skip!();
    let before = built(MINUET);
    for script in ["delete 1-5\n", "delete 1-2\ndelete 1-3\n"] {
        let findings = refused(&before, script);
        let line = script.lines().count();
        assert_eq!(
            (findings[0].code, findings[0].line),
            ("refused", Some(line)),
            "{}",
            said(&findings)
        );
        assert!(
            findings[0].message.contains("every bar"),
            "{}",
            said(&findings)
        );
    }
}

#[test]
fn a_refusal_names_the_bar() {
    font_or_skip!();
    let before = built("part P\nbar 1 time=2/4\nbar 2\nbar 3 time=3/4\nbar 4\n");
    // All or nothing: the lines before the refused one go too.
    let findings = refused(&before, "insert 1 after 4\nbar 1\nP: C4/2\ncopy 2 to 3\n");
    assert_eq!(
        findings[0].to_string(),
        "error refused: bar 3 (line 4): bar 2 is in 2/4 and bar 3 in 3/4: a copy goes into bars \
         as long; rebar one of them first"
    );
    let findings = refused(&before, "bar 2 times=3\n");
    assert_eq!(
        (findings[0].bar, findings[0].line),
        (Some(2), Some(1)),
        "{}",
        said(&findings)
    );
    // A verb that cannot be read, and what is after it left alone.
    let findings = refused(&before, "bar 1\nP: C4/2\ninsert after 2\nbar 9\nP: C4/2\n");
    assert_eq!(findings.len(), 1, "{}", said(&findings));
    assert_eq!((findings[0].code, findings[0].line), ("bad-verb", Some(3)));
}

#[test]
fn what_a_verb_cuts_is_named() {
    font_or_skip!();
    let before = built("part P\nbar 1\nP: C4/2 D4(!cresc\nbar 2\nP: E4/2) F4!cresc-end\nbar 3\n");
    let notes = said(&edited(&before, "delete 2\n").notes);
    assert!(notes.contains("the slur from bar 1"), "{notes}");
    assert!(notes.contains("a hairpin"), "{notes}");
    let tied = built("part P\nbar 1\nP: C#4/1~\nbar 2\nP: C#4/1\n");
    let notes = said(&edited(&tied, "insert 1 after 1\n").notes);
    assert!(notes.contains("the tie from bar 1"), "{notes}");
}

#[test]
fn verbs_pass_over_a_part_without_staves() {
    font_or_skip!();
    let mut before = built("part A\npart B\nbar 1\nB: C4/1\nbar 2\nbar 3\n");
    before.score.parts[0].staves.clear();
    let assets = otofu_font::assets_dir().expect("assets");
    for script in [
        "delete 2\n",
        "insert 1 before 1\n",
        "copy 1 to 3\n",
        "rebar 1-3 3/4\n",
    ] {
        let font = SmuflFont::load_bravura(&assets).expect("assets are there but unreadable");
        let outcome = edit_text(before.clone(), script, font);
        assert!(outcome.is_ok(), "{script}{:?}", outcome.err());
    }
}

/// Verbs in a fixed random order on several staves, with a gathered rest and a
/// part the source hid. No bar is ever too long or too short, and the document
/// still opens.
#[test]
fn random_verbs_keep_every_bar_whole() {
    font_or_skip!();
    let mut script = String::from(
        "part Cl \"Clarinet\" sounds=-M2\npart P \"Piano\" clefs=treble,bass\nbar 1 key=G\n",
    );
    script.push_str("Cl: A4/4( B4 C#5 D5~\nP.1: D5/2 E5/4. F#5/8\nP.2: G2/1~\n");
    script.push_str("bar 2\nCl: D5/2) r\nP.1: 3{G5/4 F#5 E5} D5/2\nP.2: G2/2 D3\n");
    script.push_str("bar 3 repeat=start\nCl: E5/8 F#5 G5 A5 B5/2\nP.1: C5/1~\nP.2: C3/2. C3/4\n");
    script.push_str("bar 4 repeat=end\nP.1: C5/4 r r/2\nP.1v2: E4/1\nP.2: r/1\n");
    // Rests in every part, which are gathered.
    script.push_str("bar 5\nbar 6\nbar 7\nbar 8\nCl: G4/1\nP.1: B4/1\nP.2: G3/1\n");
    let mut document = built(&script);
    for staff in document
        .score
        .parts
        .iter_mut()
        .flat_map(|part| &mut part.staves)
    {
        staff.measures[4].multiple_rest = Some(3);
    }
    for measure in &mut document.score.parts[0].staves[0].measures {
        measure.hidden_in_source = true;
    }

    // Every voice measured, since `lint` passes over hidden and gathered bars.
    let wrong = |document: &Document| -> Vec<(usize, Beats, Beats)> {
        let mut wrong = Vec::new();
        for staff in document.score.parts.iter().flat_map(|part| &part.staves) {
            let mut time = TimeSignature::new(4, 4);
            for (index, measure) in staff.measures.iter().enumerate() {
                if let Some(stated) = &measure.attributes.time {
                    time = stated.clone();
                }
                for voice in &measure.voices {
                    let whole = voice
                        .events
                        .iter()
                        .all(|event| event.duration() == Duration::Measure);
                    let length = voice.length(&time);
                    if !whole && length != time.measure_length() {
                        wrong.push((index, length, time.measure_length()));
                    }
                }
            }
        }
        wrong
    };
    assert!(wrong(&document).is_empty());
    let mut seed = 5_u64;
    let mut next = move |bound: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % bound.max(1)
    };
    // What `lint` calls a bar of the wrong length, which allows the short bar
    // before a repeat sign that a part of the score may be divided into.
    let faults = |document: &Document| -> Vec<String> {
        let mut seen = document.score.clone();
        for staff in seen.parts.iter_mut().flat_map(|part| &mut part.staves) {
            for measure in &mut staff.measures {
                measure.hidden_in_source = false;
                measure.multiple_rest = None;
            }
        }
        otofu_text::check::check(&seen)
            .iter()
            .filter(|finding| matches!(finding.code, "bar-long" | "bar-short"))
            .map(ToString::to_string)
            .collect()
    };
    // Inserted and deleted, divided again, copied.
    let mut done = [0; 3];
    for round in 0..60 {
        let count = count(&document);
        let first = next(count);
        let last = (first + next(4)).min(count - 1);
        let span = match first == last {
            true => format!("#{}", first + 1),
            false => format!("#{}-#{}", first + 1, last + 1),
        };
        let kind = round % 3;
        let script = match kind {
            0 => {
                let added = 1 + next(3);
                let gone = match added {
                    1 => format!("#{}", first + 2),
                    _ => format!("#{}-#{}", first + 2, first + 1 + added),
                };
                format!("insert {added} after #{}\ndelete {gone}\n", first + 1)
            }
            1 => {
                let metre = ["2/4", "3/4", "3/8"][next(3)];
                // Some runs of bars, and often the whole score or its end.
                match next(3) {
                    0 => format!("rebar {span} {metre}\n"),
                    1 => format!("rebar #{}-#{count} {metre}\n", first + 1),
                    _ => format!("rebar #1-#{count} {metre}\n"),
                }
            }
            _ => {
                let to = next(count + 1) + 1;
                match next(2) {
                    0 => format!("copy {span} to #{to}\n"),
                    _ => format!("copy {span} P.1 to #{to} Cl\n"),
                }
            }
        };
        let Ok(outcome) = tried(&document, &script) else {
            continue;
        };
        done[kind] += 1;
        let mut after = edited(&document, &script).document;
        assert!(outcome.document.score == after.score, "{script}");
        assert!(faults(&after).is_empty(), "{script}{:?}", faults(&after));
        if kind == 1 {
            let back = format!("rebar #1-#{} 4/4\n", after.score.measure_count());
            if tried(&after, &back).is_ok() {
                after = edited(&after, &back).document;
                assert!(
                    faults(&after).is_empty(),
                    "{script}{back}{:?}",
                    faults(&after)
                );
            }
        }
        if kind == 0 {
            assert!(wrong(&after).is_empty(), "{script}{:?}", wrong(&after));
        }
        // A score that has grown long is started over.
        if after.score.measure_count() <= 40 {
            document = after;
        }
    }
    assert!(
        done[0] > 15 && done[1] > 8 && done[2] > 8,
        "{done:?} of 20 each"
    );
}

/// A piece with a pickup and a last bar that makes it up.
fn upbeat() -> Document {
    built(
        "part P1 \"Piano\" clefs=treble,bass\nbar 0 short key=F time=4/4 tempo=\"Andante\"\n\
         P1.1: C5/8 E5\nP1.2: r/4\nbar 1\nP1.1: F5/1\nP1.2: C3/1\n\
         bar 2 short\nP1.1: C5/2.\nP1.2: C3/2.\n",
    )
}

/// What `lint` says of the lengths of the bars.
fn lengths(document: &Document) -> Vec<String> {
    otofu_text::check(&document.score)
        .iter()
        .filter(|finding| matches!(finding.code, "bar-long" | "bar-short"))
        .map(ToString::to_string)
        .collect()
}

fn filled(outcome: &Outcome) -> usize {
    outcome
        .notes
        .iter()
        .filter(|note| note.code == "filled")
        .count()
}

fn numbers(document: &Document) -> Vec<u32> {
    document.score.parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| measure.number)
        .collect()
}

#[test]
fn bars_put_before_a_pickup_fill_it_with_rests() {
    font_or_skip!();
    let outcome = edited(&upbeat(), "insert 2 before 0\n");
    let after = &outcome.document;
    assert_eq!(lengths(after), Vec::<String>::new());
    assert_eq!(numbers(after), [1, 2, 3, 4, 5]);
    // The tempo stays at the head of its bar, before the rests.
    assert_eq!(head(after, 2), "bar 3 tempo=\"Andante\"");
    assert_eq!(lines(after, 2), ["P1.1: r/2 r/4 C5/8 E5", "P1.2: r/bar"]);
    // The pickup, and the count of the bars.
    assert_eq!(filled(&outcome), 2, "{:?}", outcome.notes);
    assert!(otofu_document::lint(&after.score).is_empty());

    // A script that writes the bar itself has nothing filled in for it.
    let outcome = edited(
        &upbeat(),
        "insert 1 before 0\nbar 1\nP1.1: C5/2. C5/8 E5\nP1.2: C3/1\n",
    );
    assert_eq!(numbers(&outcome.document), [1, 2, 3, 4]);
    assert_eq!(filled(&outcome), 1, "{:?}", outcome.notes);
    assert_eq!(
        lines(&outcome.document, 1),
        ["P1.1: C5/2. C5/8 E5", "P1.2: C3/1"]
    );

    // A new pickup before the old one, which it keeps the count of.
    let outcome = edited(
        &upbeat(),
        "insert 1 before 0\nbar 0 short\nP1.1: G4/4\nP1.2: r/4\n",
    );
    assert_eq!(numbers(&outcome.document), [0, 1, 2, 3]);
    assert_eq!(lengths(&outcome.document), Vec::<String>::new());
}

#[test]
fn bars_after_a_short_last_bar_fill_it_with_rests() {
    font_or_skip!();
    for script in ["bar 3\nP1.1: C5/1\n", "insert 1 after 2\n", "copy 1 to 3\n"] {
        let outcome = edited(&upbeat(), script);
        let after = &outcome.document;
        assert_eq!(lengths(after), Vec::<String>::new(), "{script}");
        assert_eq!(
            lines(after, 2),
            ["P1.1: C5/2. r/4", "P1.2: C3/2. r/4"],
            "{script}"
        );
        assert_eq!(filled(&outcome), 1, "{script}: {:?}", outcome.notes);
        assert_eq!(numbers(after), [0, 1, 2, 3], "{script}");
    }
    // A sign at the barline goes on standing there.
    let piece = built("part P\nbar 1 time=3/4\nP: C4/2.\nbar 2 short sign=fine\nP: C4/2\n");
    let after = edited(&piece, "insert 1 after 2\n").document;
    assert_eq!(head(&after, 1), "bar 2 sign@4=fine");
}

/// Three quarters, with a bar that is short only for the double bar before it.
fn parted() -> Document {
    built(
        "part P1 \"Piano\" clefs=treble,bass\nbar 1 time=3/4\nP1.1: C5/2.\nP1.2: C3/2.\n\
         bar 2 line=double\nP1.1: C5/2.\nP1.2: C3/2.\nbar 3 short\nP1.1: E5/2\nP1.2: E3/2\n\
         bar 4\nP1.1: C5/2.\nP1.2: C3/2.\n",
    )
}

#[test]
fn a_bar_an_edit_would_leave_short_is_refused_with_what_to_do() {
    font_or_skip!();
    let piece = parted();
    let full = "P1.1: E5/2.\nP1.2: E3/2.\n";
    // Each script, the bar it names, what it says to do, and that done.
    let cases = [
        (
            "insert 1 before 3\n",
            4,
            "insert after bar 3 instead",
            "insert 1 after 3\n".to_string(),
        ),
        (
            "insert 1 before 3\n",
            4,
            "write bar 4 in full on every staff after the insert",
            format!("insert 1 before 3\nbar 4\n{full}"),
        ),
        (
            "delete 2\n",
            2,
            "delete bar 3 too",
            "delete 2-3\n".to_string(),
        ),
        (
            "delete 2\n",
            2,
            "write bar 2 in full on every staff",
            format!("delete 2\nbar 2\n{full}"),
        ),
        (
            "bar 2 line=regular\n",
            3,
            "write bar 3 in full on every staff",
            format!("bar 2 line=regular\nbar 3\n{full}"),
        ),
    ];
    for (script, bar, remedy, instead) in cases {
        let findings = refused(&piece, script);
        assert_eq!(findings.len(), 1, "{script}{}", said(&findings));
        assert_eq!(
            (findings[0].code, findings[0].bar, findings[0].line),
            ("bar-short", Some(bar), Some(1)),
            "{}",
            said(&findings)
        );
        assert!(findings[0].message.contains(remedy), "{}", said(&findings));
        let after = edited(&piece, &instead).document;
        assert_eq!(lengths(&after), Vec::<String>::new(), "{instead}");
    }
}

#[test]
fn a_bar_that_was_wrong_already_stops_no_edit() {
    font_or_skip!();
    // Short in the middle, as a file may come.
    let piece = built(
        "part P\nbar 1 time=4/4\nP: C4/1\nbar 2 short\nP: C4/2\nbar 3\nP: D4/1\nbar 4\nP: C4/1\n",
    );
    let wrong = lengths(&piece).len();
    assert_eq!(wrong, 1);
    for script in [
        "bar 3\nP: E4/1\n",
        "bar 2\nP: E4/2\n",
        "insert 1 after 3\n",
        "delete 4\n",
        "transpose all +M2 with-key\n",
        "part Vc \"Cello\" clefs=bass\n",
        "part B before=P\nbar 1\nB: C4/1\n",
    ] {
        edited(&piece, script);
    }

    // Two parts that are two hands: one stops where the other takes over, which
    // `lint` passes over until there is a third.
    let mut hands = built(
        "part R\npart L clefs=bass\nbar 1\nR: C5/1\nL: C3/1\nbar 2\nR: C5/2 s/2\nL: s/2 C3/2\n\
         bar 3\nR: C5/1\nL: C3/1\n",
    );
    hands.score.parts[0].staves[0].measures[1].voices[0]
        .events
        .pop();
    assert_eq!(lengths(&hands), Vec::<String>::new());
    let outcome = edited(&hands, "part Vc \"Cello\" clefs=bass\n");
    // What `lint` says of the bar from now on is said.
    let told: Vec<(&str, Option<u32>)> = outcome
        .notes
        .iter()
        .map(|note| (note.code, note.bar))
        .collect();
    assert_eq!(told, [("bar-short", Some(2))], "{:?}", outcome.notes);

    // What the script calls short it has as it wishes.
    let after = edited(&piece, "bar 3 short\nP: D4/2\n");
    assert_eq!(filled(&after), 0);
}

#[test]
fn a_sign_at_the_end_of_a_bar_of_very_short_notes_is_put_there() {
    font_or_skip!();
    let before = built("part P\nbar 1 time=2/4\nP: C4/4 D4/8 E4/16 F4/32 G4/64 A4\n");
    let after = edited(&before, "bar 1 sign=fine\n").document;
    assert_eq!(
        head(&after, 0),
        "bar 1 key=C time=2/4 line=final sign@3=fine"
    );
    // What `show` writes of it changes nothing.
    let again = edited(&after, "bar 1 sign@3=fine\n");
    assert!(again.changed.is_empty(), "{:?}", again.changed);
}

/// Two parts, one of them on two staves, so that a break has to reach three.
const BROKEN: &str = "part V \"Violin\"\npart P1 \"Piano\" clefs=treble,bass\n\
                      bar 1\nbar 2 break=system\nbar 3\nbar 4 break=page\nbar 5\n";

/// The score's break of the bar at `index`, with the staff size beside it, on
/// each staff.
fn breaks(document: &Document, index: usize) -> Vec<(Option<Break>, Option<u16>)> {
    measures(document, index)
        .map(|measure| (measure.system_break, measure.staff_size))
        .collect()
}

#[test]
fn breaks_are_read_back_as_shown() {
    let built = built(BROKEN);
    let score = &built.score;
    assert_eq!(breaks(&built, 1), [(Some(Break::System), None); 3]);
    assert_eq!(breaks(&built, 3), [(Some(Break::Page), None); 3]);
    assert_eq!(breaks(&built, 2), [(None, None); 3]);

    let text = show(score, 0..score.measure_count(), &[]);
    let heads: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("bar "))
        .collect();
    assert_eq!(
        heads,
        [
            "bar 1 key=C time=4/4",
            "bar 2 break=system",
            "bar 3",
            "bar 4 break=page",
            "bar 5 line=final",
        ]
    );
    let again = self::built(&text);
    for index in 0..5 {
        assert_eq!(breaks(&again, index), breaks(&built, index), "{index}");
    }
}

#[test]
fn an_edit_puts_on_switches_and_takes_off_a_break_on_every_staff() {
    font_or_skip!();
    let before = built(BROKEN);
    let after = edited(&before, "bar 3 break=system\n").document;
    assert_eq!(breaks(&after, 2), [(Some(Break::System), None); 3]);
    assert_eq!(head(&after, 2), "bar 3 break=system");

    let after = edited(&after, "bar 3 break=page\n").document;
    assert_eq!(breaks(&after, 2), [(Some(Break::Page), None); 3]);

    let after = edited(&after, "bar 3 break=none\nbar 2 break=none\n").document;
    assert_eq!(breaks(&after, 1), [(None, None); 3]);
    assert_eq!(breaks(&after, 2), [(None, None); 3]);
    assert_eq!(breaks(&after, 3), [(Some(Break::Page), None); 3]);

    // A bar the script adds takes one as any other.
    let after = edited(&before, "bar 6 break=system\n").document;
    assert_eq!(breaks(&after, 5), [(Some(Break::System), None); 3]);
}

#[test]
fn a_staff_size_counts_as_a_page_break_and_goes_with_it() {
    font_or_skip!();
    // As an import has it, and a size with no mark beside it.
    for mark in [Some(Break::Page), None] {
        let mut before = built(BROKEN);
        for staff in before
            .score
            .parts
            .iter_mut()
            .flat_map(|part| &mut part.staves)
        {
            staff.measures[2].system_break = mark;
            staff.measures[2].staff_size = Some(9259);
        }
        assert_eq!(head(&before, 2), "bar 3 break=page");

        let after = edited(&before, "bar 3 break=page\n").document;
        assert_eq!(breaks(&after, 2), [(mark, Some(9259)); 3]);
        let after = edited(&before, "bar 3 break=system\n").document;
        assert_eq!(breaks(&after, 2), [(Some(Break::System), None); 3]);
        let after = edited(&before, "bar 3 break=none\n").document;
        assert_eq!(breaks(&after, 2), [(None, None); 3]);
    }
}

#[test]
fn the_first_bar_takes_no_break() {
    for kind in ["system", "page"] {
        let text = format!("part V\nbar 1 break={kind}\n");
        let findings = from_text(&text).expect_err("not refused");
        assert!(
            findings[0]
                .message
                .contains("always starts on the first bar"),
            "{}",
            said(&findings)
        );
    }
    let document = built("part V\nbar 1 break=none\n");
    assert_eq!(breaks(&document, 0), [(None, None)]);
    // After a pickup, bar 1 is the second.
    let pickup = built("part V\nbar 0 short\nV: C4/4\nbar 1 break=system\n");
    assert_eq!(breaks(&pickup, 1), [(Some(Break::System), None)]);

    font_or_skip!();
    let findings = refused(&document, "bar 1 break=system\n");
    assert!(
        findings[0]
            .message
            .contains("always starts on the first bar"),
        "{}",
        said(&findings)
    );
    let outcome = edited(&document, "bar 1 break=none\n");
    assert!(outcome.changed.is_empty());
}

#[test]
fn an_unknown_break_is_answered_with_the_choices() {
    let findings = from_text("part V\nbar 1\nbar 2 break=never\n").expect_err("not refused");
    assert!(
        findings[0]
            .message
            .contains("break= is system, page or none, not \"never\""),
        "{}",
        said(&findings)
    );
}

#[test]
fn kept_bars_and_the_breaks_of_parts_are_named_and_stay() {
    font_or_skip!();
    let mut before = built(BROKEN);
    for staff in before
        .score
        .parts
        .iter_mut()
        .flat_map(|part| &mut part.staves)
    {
        staff.measures[2].system_break = Some(Break::Never);
    }
    for staff in &mut before.score.parts[1].staves {
        staff.measures[2].part_break = Some(Break::Page);
    }
    assert_eq!(head(&before, 2), "bar 3");
    let (_, under) = bar(&before, 2);
    assert!(
        under.contains(&"% the bar also has: a kept system, a part's own break".to_string()),
        "{under:?}"
    );

    let layout = |document: &Document| -> Vec<(Option<Break>, Option<Break>)> {
        measures(document, 2)
            .map(|measure| (measure.system_break, measure.part_break))
            .collect()
    };
    let held = layout(&before);
    for script in ["bar 3 line=double\n", "bar 3 break=none\n"] {
        let after = edited(&before, script).document;
        assert_eq!(layout(&after), held, "{script}");
    }
    // A break of the score's takes the place of the kept bar, not of a part's.
    let after = edited(&before, "bar 3 break=system\n").document;
    assert_eq!(
        layout(&after),
        [
            (Some(Break::System), None),
            (Some(Break::System), Some(Break::Page)),
            (Some(Break::System), Some(Break::Page)),
        ]
    );
}
