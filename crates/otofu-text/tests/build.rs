//! A score built from the text form, and the errors of a script.

use std::path::Path;

use otofu_model::{
    Accidental, Articulation, Barline, Clef, Event, Instrument, Key, Part, Score, SpannerKind,
    Transpose,
};
use otofu_text::{Finding, from_text, show};

/// The score of a script that is sound, down to what a document is opened
/// with.
fn built(text: &str) -> Score {
    let score = from_text(text).unwrap_or_else(|findings| {
        let said: Vec<String> = findings.iter().map(ToString::to_string).collect();
        panic!("{}\n{text}", said.join("\n"))
    });
    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}\n{text}");
    score
}

fn refused(text: &str) -> Vec<Finding> {
    from_text(text).expect_err(text)
}

fn said(text: &str) -> Vec<String> {
    refused(text).iter().map(ToString::to_string).collect()
}

fn shown(score: &Score) -> String {
    show(score, 0..score.measure_count(), &[])
}

/// A script that `show` gives back as it is.
fn round_trips(text: &str) {
    assert_eq!(shown(&built(text)), text);
}

/// The printed signs of the first staff, bar by bar.
fn signs(score: &Score) -> Vec<Vec<Option<Accidental>>> {
    score.parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| {
            measure.voices[0]
                .events
                .iter()
                .filter_map(|event| match event {
                    Event::Chord(chord) => Some(chord.notes[0].accidental),
                    Event::Rest(_) => None,
                })
                .collect()
        })
        .collect()
}

const MINUET: &str = r#"title "Minuet in G"
composer "Christian Petzold"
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
fn build_the_minuet_and_show_it_again() {
    let score = built(MINUET);
    assert_eq!(score.measure_count(), 8);
    let expected = MINUET
        .replace("key=G ", "key=1# ")
        .replace("bar 8\n", "bar 8 line=final\n");
    assert_eq!(shown(&score), expected);
    // A program that wraps lines or writes them with tabs means the same.
    let windows = MINUET.replace('\n', "\r\n").replace(": ", ":\t");
    assert_eq!(built(&windows), score);
    assert!(otofu_text::check(&score).is_empty());
}

#[test]
fn build_reports_every_error_at_once() {
    let text = "part P1 clefs=treble\n\
                bar 1 key=G time=3/4\n\
                P1: D5/4 H4 D5\n\
                bar 2\n\
                P1: D5/4 D5\n\
                bar 3\n\
                P2: D5/2.\n\
                bar 4\n\
                P1: D5 D5 D5\n\
                bar 5 colour=red\n\
                P1: D5/4~ E5 D5(\n";
    let findings = refused(text);
    let found: Vec<(&str, Option<usize>)> = findings
        .iter()
        .map(|finding| (finding.code, finding.line))
        .collect();
    assert_eq!(
        found,
        [
            ("unknown-token", Some(3)),
            ("bar-short", Some(5)),
            ("part-unknown", Some(7)),
            ("no-value", Some(9)),
            ("bad-item", Some(10)),
            ("tie-pitch", Some(11)),
            ("slur-open", Some(11)),
        ],
        "{findings:#?}"
    );
    assert_eq!(
        findings[0].to_string(),
        "error unknown-token: bar 1 P1 (line 3), beat 2: \"H4\" is not a note; there is no H, \
         B is meant: B4"
    );
}

#[test]
fn build_short_bar_names_bar_voice_and_beat() {
    let mut text = String::from("part P1 clefs=treble,bass\n");
    for bar in 1..5 {
        let time = if bar == 1 { " time=3/4" } else { "" };
        text.push_str(&format!("bar {bar}{time}\n"));
    }
    text.push_str("bar 5\nP1.1: C5/4 D5/8 B4 A4\nP1.2: C3/2.\n");
    assert_eq!(
        said(&text),
        [
            "error bar-short: bar 5 P1.1 (line 7): 2 1/2 beats written, 3 needed; 1/2 beat is \
             missing from beat 3.5"
        ]
    );
    let long = text.replace("C3/2.", "C3/1");
    assert!(
        said(&long)[1].starts_with("error bar-long: bar 5 P1.2 (line 8): 4 beats written, 3"),
        "{:?}",
        said(&long)
    );
    // A second voice has to fill the bar too.
    let second = text.replace("B4 A4\n", "B4 A4 G4\nP1.1v2: C4/4\n");
    assert_eq!(
        said(&second),
        [
            "error voice-short: bar 5 P1.1v2 (line 8): 1 beat written, 3 needed; 2 beats are \
             missing from beat 2; fill the voice with s"
        ]
    );
    built(&second.replace("P1.1v2: C4/4", "P1.1v2: C4/4 s s"));
}

#[test]
fn build_pickup_needs_short() {
    let text = "part P1 clefs=treble,bass\n\
                bar 0 time=3/4\n\
                P1.1: G4/4\n\
                bar 1\n\
                P1.1: C5/2.\n";
    assert_eq!(
        said(text),
        [
            "error bar-short: bar 0 P1.1 (line 3): 1 beat written, 3 needed; 2 beats are missing \
             from beat 2; a pickup is written bar 0 short"
        ]
    );
    let score = built(&text.replace("bar 0", "bar 0 short"));
    assert_eq!(
        shown(&score),
        "part P1 clefs=treble,bass\n\
         bar 0 short key=C time=3/4\n\
         P1.1: G4/4\n\
         P1.2: r/4\n\
         bar 1 line=final\n\
         P1.1: C5/2.\n\
         P1.2: r/bar\n"
    );
    // The staves of a short bar last alike.
    let uneven = text
        .replace("bar 0", "bar 0 short")
        .replace("P1.1: G4/4", "P1.1: G4/4\nP1.2: C3/8");
    assert!(
        said(&uneven)[0].contains("P1.2 (line 4): 1/2 beat written, 1 needed"),
        "{:?}",
        said(&uneven)
    );
}

#[test]
fn build_prints_signs_the_key_does_not_give() {
    use Accidental::{Flat, Natural, Sharp};
    let score = built(
        "part P1\n\
         bar 1 key=G\n\
         P1: F#4/4 F4 F4 F#4\n\
         bar 2\n\
         P1: F4/4 F#4 G4= Cb5?\n\
         bar 3\n\
         P1: f#4/4 bb4 F#4?~ F#4\n",
    );
    assert_eq!(
        signs(&score),
        [
            vec![None, Some(Natural), None, Some(Sharp)],
            vec![Some(Natural), Some(Sharp), Some(Natural), Some(Flat)],
            vec![None, Some(Flat), Some(Sharp), None],
        ]
    );
    let Event::Chord(bracketed) = &score.parts[0].staves[0].measures[1].voices[0].events[3] else {
        panic!("a note");
    };
    assert!(bracketed.notes[0].accidental_parentheses);
    assert!(
        shown(&score).contains("P1: F4/4 F#4 G4= Cb5?\n"),
        "{}",
        shown(&score)
    );
}

#[test]
fn build_several_parts_in_a_bracket() {
    let text = "title \"Trio\"\n\
                part V1 \"Violin\" clefs=treble short=\"Vn.\"\n\
                part Va \"Viola\" clefs=alto\n\
                part Vc \"Cello\" clefs=bass\n\
                group bracket V1-Vc \"Strings\"\n\
                bar 1 key=2b time=3/4 tempo=\"Allegro\" metronome=4:120 rehearsal=\"A\"\n\
                V1: D5/2.\n\
                Va: F4/2.\n\
                Vc: Bb2/2.\n\
                bar 2 time=2/4 line=final\n\
                V1: C5/2\n\
                Va: Eb4/2\n\
                Vc: C3/2\n";
    round_trips(text);
    let score = built(text);
    let group = &score.groups[0];
    assert_eq!((group.first, group.end, group.barline), (0, 3, true));
    // Ids with dashes, and a part that ends like a voice number.
    let dashed = text.replace("V1", "vln-1").replace("Va", "av2");
    round_trips(&dashed);
}

#[test]
fn build_a_transposing_part() {
    let text = "part Cl \"Clarinet in Bb\" clefs=treble sounds=-M2\n\
                part Hn \"Horn in F\" clefs=treble sounds=-P5\n\
                part Ts \"Tenor Sax\" clefs=treble sounds=-M9\n\
                part Cb \"Bass\" clefs=bass sounds=-P8\n\
                bar 1 key=C time=4/4 line=final\n\
                Cl: D5/1\n\
                Hn: G4/1\n\
                Ts: D5/1\n\
                Cb: C3/1\n";
    round_trips(text);
    let score = built(text);
    let key = |part: usize| {
        score.parts[part].staves[0].measures[0]
            .attributes
            .key
            .clone()
    };
    assert_eq!(key(0), Some(Key::Fifths(2)));
    assert_eq!(key(1), Some(Key::Fifths(1)));
    assert_eq!(key(3), Some(Key::Fifths(0)));
    assert_eq!(
        score.parts[2].transpose,
        Some(Transpose {
            chromatic: -2,
            diatonic: -1,
            octave_change: -1
        })
    );
}

/// What one line of a script reaches to on others.
#[test]
fn build_joins_reach_over_barlines() {
    let text = "part S \"Voice\" clefs=treble\n\
                part P \"Piano\" clefs=treble,bass\n\
                bar 1 key=C time=4/4 repeat=start sign=segno\n\
                S: C5/4(!p D5) E5~ E5/8 F5\n\
                S lyrics: Twin- kle star _\n\
                S lyrics2: Ah _ _ _\n\
                P.1: grace{D5/32 E5} C5/4 3{C5/8 D5 E5} [C4 E4 G4]/2~!arpeggio!finger=1,2,3\n\
                P.1v2: s/2 r\n\
                P.2: C3/4!cresc!ped D3 E3!ped-change F3!cresc-end=after!ped-end=after\n\
                P.2 chords: C@1 N.C.@2.5 G7/B@3\n\
                bar 2 ending=1\n\
                S: G5/1!fermata\n\
                S lyrics: bright,\n\
                S lyrics2: _\n\
                P.1: [C4 E4 G4]/2 C6/4!8va D6!8va-end\n\
                P.2: clef=treble C4/4!dim C4!dim-end!sfz clef=bass C3/2!tremolo=3!staff=1\n\
                bar 3 repeat=end times=3 ending=1 sign@5=dc-fine\n\
                S: r/1\n\
                P.1: C5/8!text\"dolce\"!tech\"pizz.\"!staccato!accent!trill D5 slash{E5/8} F5 r \
                [G4~ B4]/4 G4\n\
                P.2: C3/1!ped!ped-end\n\
                bar 4 ending=2 line=final\n\
                S: C5/1\n\
                P.1: C5/1\n\
                P.2: C3/1\n";
    round_trips(text);
    let score = built(text);
    let ties = score.parts[1]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Tie)
        .count();
    assert_eq!(ties, 4, "three of the chord and one within brackets");
    assert_eq!(
        score.parts[0].staves[0].measures[2].right_barline,
        Barline::RepeatEnd
    );
    assert!(
        otofu_text::check(&score).is_empty(),
        "{:?}",
        otofu_text::check(&score)
    );
}

/// The slur of a grace note to its note is drawn by itself, and a script may
/// write it all the same.
#[test]
fn build_takes_the_slur_of_a_grace_note() {
    let score = built("part P1\nbar 1\nP1: grace{D5/8(} C5/1)\n");
    assert!(score.parts[0].spanners.is_empty());
    assert!(shown(&score).contains("P1: grace{D5/8} C5/1\n"));
    let across = said("part P1\nbar 1\nP1: grace{D5/8(} C5/2 E5)\n");
    assert!(across[0].contains("on a full note"), "{across:?}");
}

/// A bar of free time is as long as what is written in it.
#[test]
fn build_free_time_takes_beats_past_four() {
    built(
        "part P1\n\
         part P2\n\
         bar 1 time=free rehearsal@6=\"A\"\n\
         P1: C4/4 D4 E4 F4 G4 A4\n\
         P1 chords: C@5\n",
    );
}

/// Ids that are numbers, and a string that holds what starts a comment and
/// what ends a line.
#[test]
fn build_reads_ids_and_strings_that_look_like_something_else() {
    round_trips(
        "part 1 \"50 % wet\nPiano\" clefs=treble,bass\n\
         bar 1 key=C time=4/4 line=final\n\
         1.1: C5/1\n\
         1.2: C3/1\n",
    );
}

/// Notes held one after another into a chord.
#[test]
fn build_ties_into_a_chord() {
    round_trips(
        "part P1 clefs=treble\n\
         bar 1 key=C time=4/4 line=final\n\
         P1: C4/4~ E4~ [C4 E4]/2\n",
    );
}

#[test]
fn build_explains_the_usual_mistakes() {
    let line = |line: &str| format!("part P1 clefs=treble\nbar 1 key=G\n{line}\nbar 2\nP1: C5/1\n");
    for (mistake, code, help) in [
        ("P1: B-4/1", "unknown-token", "a flat is written b: Bb4"),
        ("P1: C/1", "unknown-token", "needs an octave"),
        (
            "P1: C48 D4 E4 F4",
            "unknown-token",
            "a value goes after a slash: C4/8",
        ),
        ("P1: C4/3 D4", "unknown-token", "triplets are 3{ }"),
        ("P1: [C4/1 E4/1]", "unknown-token", "[C4 E4]/2"),
        ("P1: [C4 E4]", "no-value", "the first note of a line"),
        ("P1: C4/1 !f", "unknown-token", "no space between"),
        ("P1: (C4/2 D4)", "unknown-token", "after the first note"),
        ("P1: C4/1\\f", "unknown-token", "no backslashes"),
        ("P1: C4/2 | D4", "unknown-token", "there is no |"),
        ("P1: C4/1!stacc", "bad-mark", "!staccato"),
        ("P1: C4/1!crescendo", "bad-mark", "!cresc-end"),
        ("P1: r/1!staccato", "bad-mark", "a rest takes no"),
        ("P1: F#4/2~ F4", "tie-pitch", "F#4~ is followed by F4"),
        ("P1: C4/2 C4~", "tie-pitch", "C4~ is followed by C5"),
        ("P1: C4/2~ r", "tie-open", "followed by a rest"),
        ("P1: C4/2( D4", "slur-open", "never closed"),
        ("P1: C4/2 D4)", "slur-open", "closes no slur"),
        ("P1: C4/2!cresc D4", "line-open", "!cresc-end"),
        ("P1: C4/2 D4!ped-end", "line-open", "no !ped before"),
        ("P1: 3{C4/8 D4} E4/2.", "tuplet-count", "equal parts"),
        (
            "P1: C4/1\nP1 lyrics: one two",
            "lyrics-count",
            "2 syllables for 1 note:",
        ),
        ("P1: C4/1\nP1 lyrics: _", "lyrics-held", "there is none"),
        ("P1: C4/1\nP1 chords: H7@1", "chord-name", "no chord name"),
        ("P1: C4/1\nP1 chords: C", "chord-name", "C@1"),
        ("P1: C4/1\nP1 chords: C@5", "beat-range", "past the bar"),
        ("P1: C4/1\nP1: D4/1", "voice-repeated", "second voice (v2)"),
        ("P1.2: C4/1", "staff-unknown", "write P1.1"),
        ("C4/1", "unknown-line", "starts with its staff"),
        ("```", "unknown-line", "Markdown fence"),
        ("P1 v2: C4/1", "unknown-line", "with no space: P1v2:"),
        (
            "P1: C4/1 // the tonic",
            "unknown-token",
            "a comment starts with %",
        ),
        (
            "P1: C4/1 # the tonic",
            "unknown-token",
            "a comment starts with %",
        ),
        ("P1: \"C4/1", "string-open", "never closed"),
        ("P1: x/1", "unwritable", "cannot write"),
        ("insert 2 after 1", "unknown-line", "does not do"),
    ] {
        let findings = refused(&line(mistake));
        let finding = &findings[0];
        assert!(
            finding.code == code && finding.message.contains(help),
            "{mistake}: {finding}"
        );
        assert!(finding.line.is_some(), "{mistake}: {finding}");
    }

    for (script, code, help) in [
        ("bar 1\n", "no-part", "name the parts"),
        ("part P1\n", "bar-order", "bar 1"),
        ("part P1\nP1: C4/1\n", "bar-order", "write bar 1 before"),
        ("part P1\nbar 2\n", "bar-order", "count from 1"),
        ("part P1\nbar 1\nbar 3\n", "bar-order", "bar 2 comes next"),
        ("part P1 clefs=violin\nbar 1\n", "bad-item", "treble"),
        ("part P1 sounds=Bb\nbar 1\n", "bad-item", "-M2"),
        ("part P1\nbar 1 key=H\n", "bad-item", "key="),
        ("part P1\nbar 1 time=3/5\nP1: C4/1\n", "bad-item", "time="),
        (
            "part P1\nbar 1 tempo@9=\"x\"\n",
            "beat-range",
            "past the bar",
        ),
        ("part P1\ntitle: \"x\"\nbar 1\n", "unknown-line", "no colon"),
    ] {
        let findings = refused(script);
        assert!(
            findings.len() == 1 && findings[0].code == code && findings[0].message.contains(help),
            "{script}: {findings:?}"
        );
    }

    // What is far from the form is still refused, and nothing more.
    for garbled in [
        "part P1\nbar 1 key=\u{266f}\nbar 4294967295\nbar 1\n",
        &format!("part P1\nbar 1\nP1: {}C4/8\n", "3{".repeat(100_000)),
        "part P1\nbar 1\nP1: [ { ! !text\" \u{3000}\u{1d122}/ grace{ 3{\n",
    ] {
        assert!(!refused(garbled).is_empty());
    }

    // A comment after a line, a file that opens with a byte order mark.
    built("\u{feff}part P1 % the flute\nbar 1\nP1: C4/1 % held\n");
}

/// Each change of instrument of a score: its part and bar, what it states, and
/// the key and clef each staff has from there.
fn switched(score: &Score) -> Vec<String> {
    let mut all = Vec::new();
    for (at, part) in score.parts.iter().enumerate() {
        for (bars, switch) in part.stretches().into_iter().skip(1) {
            let read: Vec<(Option<Key>, Option<Clef>)> = part
                .staves
                .iter()
                .map(|staff| {
                    let until = &staff.measures[..=bars.start];
                    let mut held = until.iter().rev();
                    let key = held.find_map(|measure| measure.attributes.key.clone());
                    let mut held = until.iter().rev();
                    let clef = held.find_map(|measure| measure.attributes.clef);
                    (key, clef)
                })
                .collect();
            all.push(format!("part {at} bar {}: {switch:?} {read:?}", bars.start));
        }
    }
    all
}

#[test]
fn switch_line_round_trips_to_and_from_drums() {
    let text = r#"part P1 "Flute" clefs=treble
part P2 "Timpani" clefs=bass instrument="Timpani"
part P3 "Piano" clefs=treble,bass
bar 1 key=1# time=4/4
P1: G4/1
P2: G2/1
P3.1: G4/1
P3.2: G2/1
bar 2
P2 instrument: "Drum Set"
P2: sn/4 sn sn sn
P3 instrument: "Percussion"
P3.1: sn/1
P3.2: clef=percussion sn/1
P1: G4/1
bar 3 key=2#
P1: A4/1
P2: sn/1
P3.1: sn/1
P3.2: sn/1
bar 4
P2 instrument: "Timpani"
P3 instrument: "Piano"
P1: A4/1
P2: A2/1
P3.1: A4/1
P3.2: clef=bass A2/1
"#;
    let score = built(text);
    let drums = [false, true, true, false];
    for (part, staff) in [(1, 0), (2, 0), (2, 1)] {
        let held = &score.parts[part].staves[staff];
        assert_eq!(held.drum_bars(), drums, "part {part} staff {staff}");
        // An open key that is not printed, and the key again after it: the
        // one chosen under the drums.
        let keys: Vec<_> = held
            .measures
            .iter()
            .map(|measure| {
                let attributes = &measure.attributes;
                (attributes.key.clone(), attributes.key_hidden)
            })
            .collect();
        let written = |fifths| (Some(Key::Fifths(fifths)), false);
        let open = (Some(Key::Fifths(0)), true);
        assert_eq!(keys, [written(1), open, (None, false), written(2)]);
    }
    let again = built(&shown(&score));
    assert_eq!(shown(&again), shown(&score));
    assert_eq!(again, score);
}

#[test]
fn switch_line_states_the_key_after_drums_even_where_it_is_open() {
    let score = built(
        "part P1 \"Flute\" clefs=treble\nbar 1 key=2# time=4/4\nbar 2\n\
         P1 instrument: \"Drum Set\"\nbar 3 key=C\nbar 4\nP1 instrument: \"Flute\"\n",
    );
    let measures = &score.parts[0].staves[0].measures;
    assert_eq!(measures[3].attributes.key, Some(Key::Fifths(0)));
    assert!(!measures[3].attributes.key_hidden);
}

#[test]
fn switch_line_round_trips() {
    let text = r#"part P1 "Flute" clefs=treble short="Fl."
part P2 "Clarinet in Bb" clefs=treble short="Cl." sounds=-M2
bar 1 key=1# time=4/4
P1: G4/1
P2: A4/1
bar 2
P1 instrument: "Piccolo"
P1: G5/1
P2 instrument: "Clarinet in A"
P2: Bb4/1
bar 3
P1 instrument: "Piccolo" short="Picc. 2"
P1: A5/1
P2 instrument: "Clarinet in A" sounds=-M2
P2: A4/1
bar 4 key=2#
P1 instrument: "Alto Flute" short=""
P1: A4/1
P2 instrument: sounds=-M3
P2: F#4/1
bar 5
P1 instrument: "Oboe" short=own
P1: A4/1
P2: F#4/1
bar 6
P1 instrument: "Flute" short="F."
P1: A4/1
P2 instrument: "Clarinet in Bb"
P2: E4/1
bar 7 line=final
P1 instrument: "Flute" short=own
P1: A4/1
P2 instrument: sounds=+P1 short="C"
P2: D4/1
"#;
    let score = built(text);
    assert_eq!(shown(&score), text);

    let (flute, clarinet) = (&score.parts[0], &score.parts[1]);
    // Stored as an editor's change stores it, so that a way back names it.
    assert_eq!(flute.instrument, Some(Instrument::Flute));
    assert_eq!(clarinet.instrument, Some(Instrument::ClarinetBFlat));
    let stated = |part: &Part, bar: usize| {
        let measure = &part.staves[0].measures[bar];
        let switch = measure.attributes.switch.clone().expect("a change");
        (switch.instrument, switch.short)
    };
    let piccolo = Some(Instrument::Piccolo);
    assert_eq!(stated(flute, 1), (piccolo, Some("Picc.".to_string())));
    assert_eq!(stated(flute, 3).1, Some(String::new()));
    assert_eq!(stated(flute, 4), (Some(Instrument::Oboe), None));
    assert_eq!(stated(flute, 5).1, Some("F.".to_string()));
    assert_eq!(stated(flute, 6), (Some(Instrument::Flute), None));
    assert_eq!(stated(clarinet, 3), (None, None));
    // The key is the concert one, which each instrument writes its own way.
    let keys = |part: &Part| -> Vec<Option<Key>> {
        let measures = &part.staves[0].measures;
        measures
            .iter()
            .map(|measure| measure.attributes.key.clone())
            .collect()
    };
    let fifths = |held: [Option<i8>; 7]| held.map(|held| held.map(Key::Fifths)).to_vec();
    assert_eq!(
        keys(flute),
        fifths([Some(1), None, None, Some(1), Some(2), None, None])
    );
    assert_eq!(
        keys(clarinet),
        fifths([Some(3), Some(-2), Some(3), Some(6), None, Some(4), Some(2)])
    );
}

/// Left out of the round trip, each because of what its text cannot say again.
const NOT_BUILT: [(&str, &str); 10] = [
    (
        "cross_staff_beam",
        "a staff holds two of the four beats of its bar",
    ),
    (
        "cross_staff_chord",
        "a staff holds two of the four beats of its bar",
    ),
    ("custom_key", "a custom key, which the form cannot write"),
    (
        "fermatas",
        "a voice holds a whole rest and a bar rest in one bar",
    ),
    ("mid_measure_clef", "a bar is a beat over its metre"),
    ("octave_shift", "a voice stops a beat early"),
    ("part_groups", "parts without a staff"),
    ("part_name_display", "parts of one bar beside a part of two"),
    ("percussion", "drum notes, written x/"),
    (
        "quarter_tone_key",
        "a custom key, which the form cannot write",
    ),
];

#[test]
fn every_fixture_shows_builds_and_shows_the_same() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../otofu-musicxml/tests/fixtures");
    let (mut count, mut changed) = (0, 0);
    let mut wrong = Vec::new();
    for entry in std::fs::read_dir(&fixtures).expect("the fixtures are there") {
        let path = entry.expect("a readable entry").path();
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .expect("a name");
        let bytes = std::fs::read(&path).expect("a readable fixture");
        let text = String::from_utf8_lossy(&bytes);
        let score = otofu_musicxml::parse_score(&text).expect("the fixture reads");
        // What the form cannot say is named in comments, and not built.
        let first: String = shown(&score)
            .lines()
            .filter(|line| !line.starts_with('%'))
            .map(|line| format!("{line}\n"))
            .collect();
        let again = from_text(&first).map(|mut built| {
            // A staff with nothing in a bar has no line, and rests once built.
            for (part, held) in built.parts.iter_mut().enumerate() {
                for (staff, held) in held.staves.iter_mut().enumerate() {
                    for (bar, measure) in held.measures.iter_mut().enumerate() {
                        let there = score.parts[part].staves[staff].measures.get(bar);
                        if there.is_none_or(|there| {
                            there.voices.iter().all(|voice| voice.events.is_empty())
                        }) {
                            measure.voices.clear();
                        }
                    }
                }
            }
            shown(&built)
        });
        count += 1;
        // A change of instrument that `show` could only name in a comment would
        // be missing from both texts alike.
        if let Ok(built) = from_text(&first) {
            let left_out = NOT_BUILT.iter().any(|(left, _)| *left == name);
            if !left_out && switched(&built) != switched(&score) {
                let (was, is) = (switched(&score), switched(&built));
                wrong.push(format!("{name}: {was:#?}\nbecame {is:#?}"));
            }
        }
        changed += usize::from(!switched(&score).is_empty());
        let same = again.as_ref().is_ok_and(|again| *again == first);
        let left_out = NOT_BUILT.iter().any(|(left, _)| *left == name);
        if same == left_out {
            wrong.push(format!("{name}, left out: {left_out}\n{first}\n{again:#?}"));
        }
    }
    assert!(count > 50, "{count} fixtures");
    assert!(changed > 0, "no fixture changes its instrument");
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

#[test]
fn a_sign_beside_very_short_notes_stays_where_it_is() {
    let bar = "P: C4/4 D4/8 E4/16 F4/32 G4/64 A4\n";
    // At the end of the bar, a hair after the last note, on that note, and on
    // the one before it, a hair earlier.
    for (sign, shown_as) in [
        ("sign=fine", "sign@3=fine"),
        ("sign@3=fine", "sign@3=fine"),
        ("sign@2.9375=to-coda", "sign@2.9375=to-coda"),
        ("sign@2.875=to-coda", "sign@2.875=to-coda"),
    ] {
        let score = built(&format!("part P\nbar 1 time=2/4 {sign}\n{bar}"));
        let text = shown(&score);
        assert!(text.contains(shown_as), "{sign}: {text}");
        assert_eq!(shown(&built(&text)), text, "{sign}");
    }
}

/// The notes of one voice of a bar, graces first, as quarters above the
/// natural and the sign printed.
fn quarters(score: &Score, part: usize, bar: usize, voice: usize) -> Vec<(i8, Option<Accidental>)> {
    score.parts[part].staves[0].measures[bar].voices[voice]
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
        .map(|note| {
            let pitch = note.pitch().expect("a pitched note");
            (pitch.alter_quarters, note.accidental)
        })
        .collect()
}

#[test]
fn quarter_token_round_trips() {
    use Accidental::{Flat, QuarterFlat, QuarterSharp, ThreeQuarterFlat, ThreeQuarterSharp};
    let script = r#"part P1 "Flute" clefs=treble
part P2 "Clarinet in Bb" clefs=treble sounds=-M2
bar 1 key=C time=4/4
P1: Cq#5/4 Dtq#5 Eqb5 Ftqb5
P2: Fq#5/2 slash{Gqb5/8} [Aqb4 Cq#5]~
bar 2
P1: Cq#5/4 Cq#5 C5 Cq#5
P1v2: Aqb4/2 Aqb4
P2: [Aqb4 Cq#5]/1
bar 3 line=final
P1: Btqb4/1
P2 instrument: "Alto Saxophone"
P2: Gtq#4/1
"#;
    round_trips(script);
    let score = built(script);
    assert_eq!(
        quarters(&score, 0, 0, 0),
        [
            (1, Some(QuarterSharp)),
            (3, Some(ThreeQuarterSharp)),
            (-1, Some(QuarterFlat)),
            (-3, Some(ThreeQuarterFlat)),
        ]
    );
    // What the bar says already takes none, whatever its token.
    assert_eq!(
        quarters(&score, 0, 1, 0),
        [
            (1, Some(QuarterSharp)),
            (1, None),
            (0, Some(Accidental::Natural)),
            (1, Some(QuarterSharp)),
        ]
    );
    assert_eq!(
        quarters(&score, 0, 1, 1),
        [(-1, Some(QuarterFlat)), (-1, None)]
    );
    // Nor does a note a tie leads to.
    assert_eq!(quarters(&score, 1, 1, 0), [(-1, None), (1, None)]);
    assert_eq!(
        quarters(&score, 0, 2, 0),
        [(-3, Some(ThreeQuarterFlat))],
        "{Flat:?} is not three quarters"
    );
}

#[test]
fn quarter_token_of_an_arrow_prints_it() {
    use Accidental::{FlatDown, FlatUp, NaturalDown, NaturalUp, SharpDown, SharpUp};
    let script = "part P1 \"Flute\" clefs=treble\nbar 1 key=C time=4/4 line=regular\n\
                  P1: Cn^5/4 Dnv5 E#^5 F#v5\nbar 2 line=final\nP1: Gb^4/2 Abv4\n";
    let score = built(script);
    assert_eq!(
        quarters(&score, 0, 0, 0),
        [
            (1, Some(NaturalUp)),
            (-1, Some(NaturalDown)),
            (3, Some(SharpUp)),
            (1, Some(SharpDown)),
        ]
    );
    assert_eq!(
        quarters(&score, 0, 1, 0),
        [(-1, Some(FlatUp)), (-3, Some(FlatDown))]
    );
    let bars: Vec<String> = shown(&score).lines().skip(1).map(str::to_string).collect();
    assert_eq!(
        bars,
        [
            "bar 1 key=C time=4/4",
            "P1: Cn^5/4 Dnv5 E#^5 F#v5",
            "bar 2 line=final",
            "P1: Gb^4/2 Abv4",
        ]
    );
}

#[test]
fn quarter_token_round_trips_in_a_score_that_mixes_the_forms() {
    use Accidental::{NaturalDown, NaturalUp, QuarterSharp, SharpDown};
    // The second bar mixes them on one pitch: each sign stays as named where
    // it is printed.
    let script = "part P1 \"Flute\" clefs=treble\nbar 1 key=C time=4/4\n\
                  P1: Cq#5/4 Dn^5 Env5 Cq#5\nbar 2 line=final\n\
                  P1: F#v5/4 F5 Fn^5 Fq#5\n";
    round_trips(script);
    let score = built(script);
    assert_eq!(
        quarters(&score, 0, 0, 0),
        [
            (1, Some(QuarterSharp)),
            (1, Some(NaturalUp)),
            (-1, Some(NaturalDown)),
            (1, None),
        ]
    );
    assert_eq!(
        quarters(&score, 0, 1, 0),
        [
            (1, Some(SharpDown)),
            (0, Some(Accidental::Natural)),
            (1, Some(NaturalUp)),
            (1, None),
        ]
    );
}

#[test]
fn quarter_token_takes_a_reminder() {
    let script = "part P1 \"Flute\" clefs=treble\nbar 1 key=C time=4/4\n\
                  P1: Cn^5/4 Cn^5= Cn^5? grace{Dbv5/8} [Cn^5= Dbv5?]\n\
                  bar 2 line=final\nP1: C5=/2 Cn^5?/4 C5\n";
    round_trips(script);
    let score = built(script);
    let printed: Vec<(Option<Accidental>, bool)> = score.parts[0].staves[0].measures[0].voices[0]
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
        .collect();
    let up = Some(Accidental::NaturalUp);
    let down = Some(Accidental::FlatDown);
    assert_eq!(
        printed,
        [
            (up, false),
            (up, false),
            (up, true),
            (down, false),
            (up, false),
            (down, true),
        ]
    );
}

/// The letters of the tokens are also those of part ids, voices, marks and
/// drums.
#[test]
fn quarter_token_is_not_taken_for_anything_else() {
    let script = "part Db clefs=treble\npart D clefs=percussion\nbar 1 time=4/4\n\
                  Db: bbv4/4!accent Ebb4!up-bow Ebv4( Bb^4)\nDbv2: Dbv3/2 Dbb3\n\
                  D: bd/4 bell bd/2\n";
    let score = built(script);
    let alters = |voice: usize| -> Vec<i8> {
        quarters(&score, 0, 0, voice)
            .iter()
            .map(|&(alter, _)| alter)
            .collect()
    };
    assert_eq!(alters(0), [-3, -4, -3, -1]);
    assert_eq!(alters(1), [-3, -4]);
    assert!(shown(&score).contains("\nD: bd/4 bell bd/2"));
}

/// The marks of each chord and rest of a voice, bar after bar.
fn marks(score: &Score, part: usize, staff: usize, voice: usize) -> Vec<Vec<Articulation>> {
    score.parts[part].staves[staff]
        .measures
        .iter()
        .filter_map(|measure| measure.voices.get(voice))
        .flat_map(|voice| &voice.events)
        .map(|event| match event {
            Event::Chord(chord) => chord.articulations.clone(),
            Event::Rest(_) => Vec::new(),
        })
        .collect()
}

#[test]
fn slide_names_build_and_show_the_same() {
    use Articulation as A;
    use otofu_model::SlideLength::{Long, Medium, Short};
    // Stems up and down, a chord, both ends of one note, a breath after a
    // fall, two voices and a note tied over the barline with a mark at each
    // end.
    round_trips(
        "part Tp clefs=treble\n\
         bar 1 key=C time=4/4\n\
         Tp: C5/4!scoop!falloff C4!plop!doit [C4 E4 G4]!scoop!accent D5~!scoop\n\
         Tpv2: A3/2!doit-medium B3!falloff-medium\n\
         bar 2 line=final\n\
         Tp: D5/4!falloff!breath G4!doit-long!caesura G4!falloff-long G4!doit\n\
         Tpv2: B3/1\n",
    );
    let score = built(
        "part P\nbar 1 time=4/4\n\
         P: C5/4!scoop!plop D5!doit!doit-medium!doit-long \
         E5!falloff!falloff-medium!falloff-long F5\n",
    );
    assert_eq!(
        marks(&score, 0, 0, 0),
        [
            vec![A::Scoop, A::Plop],
            vec![A::Doit(Short), A::Doit(Medium), A::Doit(Long)],
            vec![A::Falloff(Short), A::Falloff(Medium), A::Falloff(Long)],
            vec![],
        ]
    );
}

#[test]
fn playing_marks_build_and_show_the_same() {
    use Articulation as A;
    // Stems up and down, a chord, several marks on a note in an order that is
    // not the table's, two voices, a part that transposes, a drum staff and a
    // note tied over the barline.
    round_trips(
        "part Vn clefs=treble\n\
         part Hn clefs=treble sounds=-P5\n\
         part D clefs=percussion\n\
         bar 1 key=C time=4/4\n\
         Vn: C4/4!harmonic C5!open-string [C4 E4 G4]!thumb-position C6!snap-pizzicato\n\
         Vnv2: A3/2!fingernails!down-bow B3~!stress!unstress\n\
         Hn: C5/4!stopped!accent D5!half-muted E5!open F5~!open!harmonic!staccato\n\
         D: hh/4!stopped hh!half-muted hh!open sn!double-tongue\n\
         bar 2 line=final\n\
         Vn: G4/4!triple-tongue G4!spiccato G4!soft-accent!tenuto G4!up-bow!harmonic\n\
         Vnv2: B3/1\n\
         Hn: F5/1!stopped\n\
         D: sn/1\n",
    );
    let score = built(
        "part P\nbar 1 time=4/4\n\
         P: C5/4!harmonic!open-string!thumb-position D5!snap-pizzicato!fingernails!stopped \
         E5!half-muted!open!double-tongue F5!triple-tongue!spiccato!soft-accent!stress!unstress\n",
    );
    assert_eq!(
        marks(&score, 0, 0, 0),
        [
            vec![A::Harmonic, A::OpenString, A::ThumbPosition],
            vec![A::SnapPizzicato, A::Fingernails, A::Stopped],
            vec![A::HalfStopped, A::Open, A::DoubleTongue],
            vec![
                A::TripleTongue,
                A::Spiccato,
                A::SoftAccent,
                A::Stress,
                A::Unstress
            ],
        ]
    );
}
