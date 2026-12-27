//! Drum notes: the names that stand for pitches on a percussion staff.

use otofu_document::Document;
use otofu_font::SmuflFont;
use otofu_model::{Event, Note, NotePlacement, NoteheadShape, Pitch, Score, Step};
use otofu_text::{Finding, check, drums, edit_text, from_text, show};

macro_rules! font_or_skip {
    () => {
        if otofu_font::assets_dir().is_none() {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        }
    };
}

const HEADER: &str = "part D \"Drums\" clefs=percussion\n";

fn said(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

fn built(text: &str) -> Score {
    let score = from_text(text).unwrap_or_else(|findings| panic!("{}\n{text}", said(&findings)));
    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}\n{text}");
    score
}

fn refused(text: &str) -> Vec<Finding> {
    from_text(text).expect_err(text)
}

fn shown(score: &Score) -> String {
    show(score, 0..score.measure_count(), &[])
}

/// The lines under the bar lines.
fn music(score: &Score) -> Vec<String> {
    shown(score)
        .lines()
        .filter(|line| line.starts_with("D"))
        .map(str::to_string)
        .collect()
}

fn document(score: Score) -> Document {
    Document::new(score, Default::default())
}

fn edited(document: &Document, script: &str) -> Result<Document, Vec<Finding>> {
    let assets = otofu_font::assets_dir().expect("assets");
    let font = SmuflFont::load_bravura(&assets).expect("assets are there but unreadable");
    edit_text(document.clone(), script, font).map(|outcome| outcome.document)
}

fn notes(score: &mut Score) -> Vec<&mut Note> {
    score.parts[0].staves[0]
        .measures
        .iter_mut()
        .flat_map(|measure| &mut measure.voices)
        .flat_map(|voice| &mut voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(&mut chord.notes),
            Event::Rest(_) => None,
        })
        .flatten()
        .collect()
}

/// The drum keys the score plays, in the order they sound.
fn played(score: &Score) -> Vec<u8> {
    let order: Vec<usize> = (0..score.measure_count()).collect();
    otofu_playback::perform(score, &order)
        .notes
        .iter()
        .map(|note| match note.key {
            otofu_playback::Key::Drum(key) => key,
            otofu_playback::Key::Pitch(key) => panic!("a pitch {key} is played"),
        })
        .collect()
}

#[test]
fn drums_build_and_show_the_same() {
    let text = "part D \"Drums\" clefs=percussion\n\
                bar 1 key=C time=4/4\n\
                D: [bd hh]/8 hh [sn hh] hh [bd hh] bd [sn hh] hh-open!accent\n\
                bar 2\n\
                D: tom-high/8 tom-high tom-mid tom-mid tom-low tom-low tom-floor tom-floor\n\
                bar 3\n\
                D: [bd crash]/4 [stick ride] [clap bell] [cowbell splash]\n\
                Dv2: hh-pedal/4 china tambourine s\n\
                bar 4 line=final\n\
                D: grace{sn/8} sn/4 slash{sn/8} sn sn!tremolo=3 sn~\n\
                bar 5\n\
                D: sn/4 r [stick sn clap] r\n";
    let score = built(text);
    assert_eq!(music(&score), music_of(text));
    assert!(
        check::check(&score).is_empty(),
        "{}",
        said(&check::check(&score))
    );

    // Every name plays the drum it says, and only one spelling is printed.
    for (name, key) in drums::NAMES {
        let score = built(&format!("{HEADER}bar 1\nD: {name}/1\n"));
        assert_eq!(played(&score), [key], "{name}");
        assert_eq!(music(&score), [format!("D: {name}/1")]);
    }
    let score = built(&format!(
        "{HEADER}bar 1\nD: Kick/4 snare hihat [hihat-open hihat-pedal]\n"
    ));
    assert_eq!(music(&score), ["D: bd/4 sn hh [hh-pedal hh-open]"]);
    assert_eq!(played(&score).len(), 5);

    font_or_skip!();
    let held = document(score_of(text));
    let same = edited(&held, &shown(&held.score)).unwrap_or_else(|f| panic!("{}", said(&f)));
    assert_eq!(same.to_file(), held.to_file());

    // One drum changed leaves the others as they are.
    let changed = edited(
        &held,
        "bar 1\nD: [bd hh]/8 hh [sn hh] hh [bd hh] bd [clap hh] hh-open!accent\n",
    )
    .unwrap_or_else(|f| panic!("{}", said(&f)));
    assert_eq!(
        music(&changed.score)[0],
        "D: [bd hh]/8 hh [sn hh] hh [bd hh] bd [clap hh] hh-open!accent"
    );
    let before = &held.score.parts[0].staves[0].measures[0].voices[0].events;
    let after = &changed.score.parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(before[..6], after[..6]);
}

/// `score`, with the ids a document has.
fn score_of(text: &str) -> Score {
    let mut score = built(text);
    score.assign_ids();
    score
}

fn music_of(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| line.starts_with('D'))
        .map(str::to_string)
        .collect()
}

#[test]
fn drum_names_on_a_pitched_staff_are_refused() {
    let piano = "part P \"Piano\" clefs=treble\nbar 1\nP: C5/1\n";
    let drums = format!("{HEADER}bar 1\nD: sn/1\n");
    for (script, needed) in [
        (piano.replace("C5", "sn"), "sn is a drum"),
        (piano.replace("C5/1", "[C5 bd]/1"), "bd is a drum"),
        (piano.replace("C5/1", "grace{sn/8} C5/1"), "sn is a drum"),
        (drums.replace("sn/1", "C5/1"), "C5 is a pitch"),
    ] {
        let findings = refused(&script);
        assert_eq!(findings[0].code, "drum-staff", "{}", said(&findings));
        assert!(findings[0].message.contains(needed), "{}", said(&findings));
    }
    for sign in ["?", "="] {
        let findings = refused(&drums.replace("sn", &format!("sn{sign}")));
        assert!(
            findings[0].message.contains("drum has none"),
            "{}",
            said(&findings)
        );
    }

    // The clef in force counts: one that opens a line, or changes within it.
    built("part P \"P\" clefs=treble\nbar 1\nP: clef=percussion sn/1\nbar 2\nP: bd/1\n");
    built("part P \"P\" clefs=treble\nbar 1\nP: C5/2 clef=percussion sn\nbar 2\nP: bd/1\n");

    font_or_skip!();
    let held = document(score_of(piano));
    let findings = edited(&held, "bar 1\nP: sn/1\n").expect_err("a drum on a piano");
    assert_eq!(findings[0].code, "drum-staff", "{}", said(&findings));
    let held = document(score_of(&drums));
    let findings = edited(&held, "bar 1\nD: C5/1\n").expect_err("a pitch on drums");
    assert_eq!(findings[0].code, "drum-staff", "{}", said(&findings));
    // A new drum staff takes its names, in a bar added by the same script.
    edited(&held, "bar 2\nD: bd/1\n").unwrap_or_else(|f| panic!("{}", said(&f)));

    // A file may have pitches on a percussion staff, which stay writable.
    let mut score = score_of(&drums);
    notes(&mut score)[0].placement = NotePlacement::Pitched(Pitch::new(Step::C, 0, 5));
    notes(&mut score)[0].head = NoteheadShape::Normal;
    assert_eq!(music(&score), ["D: C5/1"]);
    let held = document(score);
    let changed = edited(&held, "bar 1\nD: E5/1\n").unwrap_or_else(|f| panic!("{}", said(&f)));
    assert_eq!(music(&changed.score), ["D: E5/1"]);
}

#[test]
fn an_unknown_drum_is_named() {
    let mut score = score_of(&format!(
        "{HEADER}bar 1\nD: sn/8 sn sn sn sn sn sn sn\nbar 2\nD: sn/1\n"
    ));
    let at = |sound, step, octave, head: NoteheadShape| {
        (
            NotePlacement::Unpitched {
                display: Some((step, octave)),
                sound,
            },
            head,
        )
    };
    let normal = NoteheadShape::Normal;
    let written = [
        // A drum without a name.
        at(Some(35), Step::F, 4, normal),
        // A named one at another place, and with another head.
        at(Some(42), Step::B, 4, NoteheadShape::X),
        at(Some(38), Step::C, 5, NoteheadShape::X),
        // No sound, at the place of stick and of clap.
        at(None, Step::C, 5, NoteheadShape::X),
        // No sound, where no name is written.
        at(None, Step::E, 4, normal),
        // No sound, where one name is written.
        at(None, Step::C, 5, normal),
        // The same, but the part's first note there plays another drum.
        at(None, Step::F, 4, normal),
        at(None, Step::G, 5, NoteheadShape::X),
    ];
    for (note, (placement, head)) in notes(&mut score).into_iter().zip(written) {
        note.placement = placement;
        note.head = head;
    }
    let text = shown(&score);
    assert!(
        text.contains("D: x/8 x/8 x/8 x/8 x/8 sn x/8 hh\n"),
        "{text}"
    );
    assert!(text.contains("% D also has: drum notes\n"), "{text}");
    assert_eq!(played(&score)[5..8], [38, 35, 42]);

    // A word that names no drum, with the ones that do.
    for word in ["tom1", "cymbal", "[bd shaker]"] {
        let findings = refused(&format!("{HEADER}bar 1\nD: {word}/1\n"));
        assert_eq!(findings[0].code, "unknown-token", "{}", said(&findings));
        assert!(
            findings[0].message.contains("tom-high"),
            "{}",
            said(&findings)
        );
    }

    font_or_skip!();
    let held = document(score);
    let same = edited(&held, &text).unwrap_or_else(|f| panic!("{}", said(&f)));
    assert_eq!(same.to_file(), held.to_file());
    // What has no name stays where it is written x.
    let changed = edited(&held, "bar 1\nD: x/8 x/8 x/8 x/8 x/8 sn x/8 crash\n")
        .unwrap_or_else(|f| panic!("{}", said(&f)));
    let events = |document: &Document| {
        document.score.parts[0].staves[0].measures[0].voices[0].events[..7].to_vec()
    };
    assert_eq!(events(&held), events(&changed));
}

#[test]
fn a_drum_is_tied_over_the_barline() {
    let text = format!("{HEADER}bar 1\nD: sn/1~\nbar 2\nD: sn/1\n");
    let score = built(&text);
    assert_eq!(music(&score), ["D: sn/1~", "D: sn/1"]);
    assert_eq!(played(&score), [38]);
    let findings = refused(&text.replace("bar 2\nD: sn", "bar 2\nD: hh"));
    assert_eq!(findings[0].code, "tie-pitch", "{}", said(&findings));
    assert!(findings[0].message.contains("sn~"), "{}", said(&findings));

    font_or_skip!();
    let held = document(score_of(&text));
    let changed = edited(&held, "bar 2\nD: sn/2 bd\n").unwrap_or_else(|f| panic!("{}", said(&f)));
    assert_eq!(music(&changed.score), ["D: sn/1~", "D: sn/2 bd"]);
    assert!(check::check(&changed.score).is_empty());

    // A file may state no sound, which a note written anew does: the tie from
    // the old note to the new one still holds one drum.
    let mut score = score_of(&text);
    for note in notes(&mut score) {
        if let NotePlacement::Unpitched { sound, .. } = &mut note.placement {
            *sound = None;
        }
    }
    let changed =
        edited(&document(score), "bar 2\nD: sn/2 bd\n").unwrap_or_else(|f| panic!("{}", said(&f)));
    let findings = check::check(&changed.score);
    assert!(findings.is_empty(), "{}", said(&findings));
}
