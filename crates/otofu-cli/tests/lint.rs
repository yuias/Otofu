//! `lint` reports what is wrong with the music of any readable file, beside
//! the structure of a saved document.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use otofu_document::Document;
use otofu_model::Event;

/// Four bars of four-four for a flute, the second with an F sharp that has no
/// `<accidental>` and the third half a beat short. The first states a sign: a
/// file that states none has them all written as it is read.
const FAULTY: [&str; 4] = [
    "<note><pitch><step>C</step><octave>5</octave></pitch><duration>8</duration><type>whole</type><accidental>natural</accidental></note>",
    "<note><pitch><step>F</step><alter>1</alter><octave>4</octave></pitch><duration>2</duration><type>quarter</type></note>\
     <note><pitch><step>G</step><octave>4</octave></pitch><duration>2</duration><type>quarter</type></note>\
     <note><pitch><step>A</step><octave>4</octave></pitch><duration>4</duration><type>half</type></note>",
    "<note><pitch><step>C</step><octave>5</octave></pitch><duration>4</duration><type>half</type></note>\
     <note><pitch><step>D</step><octave>5</octave></pitch><duration>2</duration><type>quarter</type></note>\
     <note><pitch><step>E</step><octave>5</octave></pitch><duration>1</duration><type>eighth</type></note>",
    "<note><pitch><step>C</step><octave>5</octave></pitch><duration>8</duration><type>whole</type></note>",
];

const WHOLE_REST: &str = "<note><rest measure=\"yes\"/><duration>8</duration></note>";

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("otofu-lint-{}-{name}", std::process::id()))
}

/// Writes a MusicXML file holding one part for each list of bars.
fn musicxml(name: &str, parts: &[&[&str]]) -> PathBuf {
    let mut list = String::new();
    let mut body = String::new();
    for (index, bars) in parts.iter().enumerate() {
        let id = format!("P{}", index + 1);
        list.push_str(&format!(
            "<score-part id=\"{id}\"><part-name>Flute</part-name></score-part>"
        ));
        body.push_str(&format!("<part id=\"{id}\">"));
        for (number, notes) in bars.iter().enumerate() {
            let attributes = match number {
                0 => {
                    "<attributes><divisions>2</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>"
                }
                _ => "",
            };
            body.push_str(&format!(
                "<measure number=\"{}\">{attributes}{notes}</measure>",
                number + 1
            ));
        }
        body.push_str("</part>");
    }
    let path = scratch(name);
    std::fs::write(
        &path,
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <score-partwise version=\"4.0\"><part-list>{list}</part-list>{body}</score-partwise>"
        ),
    )
    .expect("failed to write the input");
    path
}

fn otofu(args: &[&str], paths: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args(args)
        .args(paths)
        .output()
        .expect("the binary must run")
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).expect("the output must be utf8")
}

/// The faulty music as a saved document.
fn saved(name: &str) -> PathBuf {
    let input = musicxml(&format!("{name}.musicxml"), &[&FAULTY]);
    let document = scratch(&format!("{name}.otofu"));
    let out = otofu(&["save"], &[&input, Path::new("-o"), &document]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let _ = std::fs::remove_file(input);
    document
}

#[test]
fn lint_reads_musicxml() {
    let input = musicxml("reads.musicxml", &[&FAULTY]);
    let out = otofu(&["lint"], &[&input]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stdout),
        "error sign-missing: bar 2 P1.1, beat 1: F#4 is printed without a sharp, so it reads as \
         F4: write F4 if that is meant, or F#4= to print the sharp\n\
         error bar-short: bar 3 P1.1: 3 1/2 beats written, 4 needed; 1/2 beat is missing from \
         beat 4.5\n"
    );
    assert!(
        text(&out.stderr).ends_with(".musicxml: 2 errors, 0 hints\n"),
        "{}",
        text(&out.stderr)
    );
    let _ = std::fs::remove_file(input);
}

#[test]
fn lint_names_structure_and_music() {
    let path = saved("structure");
    let bytes = std::fs::read(&path).unwrap();
    let mut document = Document::read(&Document::file_text(&bytes).unwrap())
        .unwrap()
        .document;
    // The last bar's note is given the id of the first bar's.
    let measures = &mut document.score.parts[0].staves[0].measures;
    let taken = measures[0].voices[0].events[0].id();
    let Event::Chord(chord) = &mut measures[3].voices[0].events[0] else {
        panic!("the last bar holds a note");
    };
    chord.id = taken;
    std::fs::write(&path, document.to_file()).unwrap();

    let out = otofu(&["lint"], &[&path]);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout
            .lines()
            .any(|line| line.starts_with("error structure: bar 4 P1.1: shares id ")),
        "{stdout}"
    );
    assert!(stdout.contains("error bar-short: bar 3 P1.1:"), "{stdout}");
    assert!(
        text(&out.stderr).contains("otofu fix"),
        "{}",
        text(&out.stderr)
    );
    let _ = std::fs::remove_file(path);
}

/// Needs the music font assets, since `--overlaps` engraves the score.
#[test]
fn lint_overlaps_names_bars() {
    if otofu_font::assets_dir().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }
    // Two line brackets that cross.
    let input = Path::new("../otofu-musicxml/tests/fixtures/line_brackets_slanted.musicxml");

    let without = otofu(&["lint"], &[input]);
    assert!(!text(&without.stdout).contains("overlap"));

    let out = otofu(&["lint", "--overlaps"], &[input]);
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        stdout
            .lines()
            .any(|line| line.starts_with("hint overlap: bar 1 P1.1: ")),
        "{stdout}"
    );
}

#[test]
fn lint_json_is_one_object_a_line() {
    let input = musicxml("json.musicxml", &[&FAULTY]);
    let out = otofu(&["lint", "--json"], &[&input]);
    assert_eq!(out.status.code(), Some(1));
    let objects: Vec<serde_json::Value> = text(&out.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("each line must be JSON"))
        .collect();
    assert_eq!(objects.len(), 2);
    assert_eq!(
        objects[0],
        serde_json::json!({
            "severity": "error",
            "code": "sign-missing",
            "bar": 2,
            "position": 2,
            "part": "P1",
            "staff": 1,
            "voice": 1,
            "beat": "1",
            "message": "F#4 is printed without a sharp, so it reads as F4: write F4 if that is \
                        meant, or F#4= to print the sharp",
        })
    );
    // What does not apply is absent rather than null.
    assert_eq!(objects[1]["code"], "bar-short");
    assert!(objects[1].get("voice").is_none());
    assert!(objects[1].get("line").is_none());

    // Nothing to report is no lines at all.
    let sound = musicxml("json-sound.musicxml", &[&[FAULTY[0]]]);
    let out = otofu(&["lint", "--json"], &[&sound]);
    assert!(out.status.success());
    assert_eq!(text(&out.stdout), "");
    let _ = std::fs::remove_file(input);
    let _ = std::fs::remove_file(sound);
}

#[test]
fn lint_hints_do_not_fail() {
    let input = musicxml("hints.musicxml", &[&[FAULTY[0]], &[WHOLE_REST]]);
    let out = otofu(&["lint"], &[&input]);
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{stdout}{}", text(&out.stderr));
    assert!(
        stdout.starts_with("hint empty-part: P2: the part has nothing but rests\n"),
        "{stdout}"
    );
    assert!(stdout.ends_with(": 1 hint\n"), "{stdout}");

    let sound = musicxml("hints-sound.musicxml", &[&[FAULTY[0]]]);
    let out = otofu(&["lint"], &[&sound]);
    assert!(out.status.success());
    assert!(text(&out.stdout).ends_with(": nothing wrong\n"));
    let _ = std::fs::remove_file(input);
    let _ = std::fs::remove_file(sound);
}

/// As under `head`, which closes the pipe before all is written.
#[test]
fn lint_and_show_outlive_a_reader_that_stops() {
    // Enough bars with a finding each to fill the pipe.
    let bars = vec![FAULTY[2]; 4000];
    let input = musicxml("pipe.musicxml", &[&bars]);
    for args in [
        &["lint"][..],
        &["lint", "--json"],
        &["show", "--bars", "all"],
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_otofu"))
            .args(args)
            .arg(&input)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary must run");
        drop(child.stdout.take());
        let out = child.wait_with_output().expect("the binary must end");
        let stderr = text(&out.stderr);
        assert!(!stderr.contains("panicked"), "{args:?}: {stderr}");
        assert!(
            matches!(out.status.code(), Some(0 | 1)),
            "{args:?}: {stderr}"
        );
    }
    let _ = std::fs::remove_file(input);
}

/// Needs the music font assets, since it renders.
#[test]
fn lint_of_music_does_not_stop_opening() {
    if otofu_font::assets_dir().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }
    let path = saved("opening");
    let out = otofu(&["lint"], &[&path]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    assert!(text(&out.stdout).contains("error bar-short: bar 3 P1.1:"));

    let pdf = scratch("opening.pdf");
    let out = otofu(&["render"], &[&path, Path::new("-o"), &pdf]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(pdf);
}

#[test]
fn fix_closes_a_tuplet_that_ends_plainly() {
    let triplet = |start: &str| {
        format!(
            "<note><pitch><step>C</step><octave>5</octave></pitch><duration>2</duration><type>eighth</type>\
             <time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>{start}</note>"
        )
    };
    let group = |count: usize| {
        let first = triplet("<notations><tuplet type=\"start\"/></notations>");
        first + &triplet("").repeat(count - 1)
    };
    let divisions = "<attributes><divisions>6</divisions></attributes>";
    let half = "<note><pitch><step>C</step><octave>5</octave></pitch><duration>12</duration><type>half</type></note>";
    let quarter = "<note><pitch><step>C</step><octave>5</octave></pitch><duration>6</duration><type>quarter</type></note>";
    let plain = format!("{divisions}{}{half}{quarter}", group(3));
    // Six eighths may be one group or two.
    let unclear = format!("{}{half}", group(6));
    let input = musicxml("tuplet.musicxml", &[&[&plain, &unclear]]);
    let path = scratch("tuplet.otofu");
    let out = otofu(&["save"], &[&input, Path::new("-o"), &path]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let out = otofu(&["lint"], &[&path]);
    assert_eq!(text(&out.stdout).matches("tuplet-open").count(), 2);

    let out = otofu(&["fix", "--in-place"], &[&path]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout)
            .starts_with("bar 1 P1.1, beat 1: the open tuplet now stops after 3 notes\n"),
        "{}",
        text(&out.stdout)
    );
    let out = otofu(&["lint"], &[&path]);
    let stdout = text(&out.stdout);
    assert_eq!(stdout.matches("tuplet-open").count(), 1, "{stdout}");
    assert!(stdout.contains("error tuplet-open: bar 2 "), "{stdout}");
    let _ = std::fs::remove_file(input);
    let _ = std::fs::remove_file(path);
}

#[test]
fn lint_names_a_tie_between_two_pitches() {
    let note = |step: char, tie: &str| {
        format!(
            "<note><pitch><step>{step}</step><octave>5</octave></pitch><duration>4</duration>\
             <type>half</type><notations><tied type=\"{tie}\"/></notations></note>"
        )
    };
    let bar = note('F', "start") + &note('G', "stop");
    let input = musicxml("tie.musicxml", &[&[&bar]]);
    let out = otofu(&["lint"], &[&input]);
    assert_eq!(
        text(&out.stdout),
        "error tie-pitch: bar 1 P1.1, beat 1: a tie joins F5 to G5\n"
    );
    let _ = std::fs::remove_file(input);
}

#[test]
fn fix_with_nothing_to_do_says_what_it_leaves() {
    let path = saved("nothing");
    let other = scratch("nothing-fixed.otofu");
    let name = path.display();
    let errors = "; the errors `otofu lint` finds are not for `fix` to put right";

    let out = otofu(&["fix", "--in-place"], &[&path]);
    assert_eq!(
        text(&out.stdout),
        format!("{name}: nothing to put right{errors}\n")
    );
    let out = otofu(&["fix"], &[&path, Path::new("-o"), &other]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        format!("{name}: nothing to put right{errors}; no file written\n")
    );
    assert!(!other.exists());

    let input = musicxml("nothing-sound.musicxml", &[&[FAULTY[0]]]);
    let sound = scratch("nothing-sound.otofu");
    let out = otofu(&["save"], &[&input, Path::new("-o"), &sound]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let out = otofu(&["fix"], &[&sound, Path::new("-o"), &other]);
    assert_eq!(
        text(&out.stdout),
        format!(
            "{}: nothing to put right; no file written\n",
            sound.display()
        )
    );
    for path in [path, input, sound] {
        let _ = std::fs::remove_file(path);
    }
}
