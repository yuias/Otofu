//! `--part` engraves one part of a score on its own.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use otofu_document::{Document, part_options};

/// A flute that plays whole notes in four bars, and a cello that rests all
/// four.
const TWO_PARTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <part-list>
    <score-part id="P1"><part-name>Flute</part-name></score-part>
    <score-part id="P2"><part-name>Cello</part-name></score-part>
  </part-list>
  <part id="P1">
    <measure number="1">
      <attributes>
        <divisions>1</divisions>
        <time><beats>4</beats><beat-type>4</beat-type></time>
        <clef><sign>G</sign><line>2</line></clef>
      </attributes>
      <note><pitch><step>C</step><octave>5</octave></pitch><duration>4</duration><type>whole</type></note>
    </measure>
    <measure number="2">
      <note><pitch><step>D</step><octave>5</octave></pitch><duration>4</duration><type>whole</type></note>
    </measure>
    <measure number="3">
      <note><pitch><step>E</step><octave>5</octave></pitch><duration>4</duration><type>whole</type></note>
    </measure>
    <measure number="4">
      <note><pitch><step>F</step><octave>5</octave></pitch><duration>4</duration><type>whole</type></note>
    </measure>
  </part>
  <part id="P2">
    <measure number="1">
      <attributes>
        <divisions>1</divisions>
        <time><beats>4</beats><beat-type>4</beat-type></time>
        <clef><sign>F</sign><line>4</line></clef>
      </attributes>
      <note><rest measure="yes"/><duration>4</duration></note>
    </measure>
    <measure number="2"><note><rest measure="yes"/><duration>4</duration></note></measure>
    <measure number="3"><note><rest measure="yes"/><duration>4</duration></note></measure>
    <measure number="4"><note><rest measure="yes"/><duration>4</duration></note></measure>
  </part>
</score-partwise>"#;

fn has_assets() -> bool {
    if otofu_font::assets_dir().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return false;
    }
    true
}

/// A path of this test's own, so that tests running side by side never write
/// the same file.
fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("otofu-parts-{name}"))
}

fn two_parts(name: &str) -> PathBuf {
    let path = scratch(&format!("{name}.musicxml"));
    std::fs::write(&path, TWO_PARTS).expect("the scratch file must be writable");
    path
}

fn otofu(args: &[&str], input: &Path, rest: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args(args)
        .arg(input)
        .args(rest)
        .output()
        .expect("the binary must run")
}

fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "the command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).expect("stdout must be utf8")
}

fn count(text: &str, prefix: &str) -> usize {
    text.lines().filter(|line| line.starts_with(prefix)).count()
}

#[test]
fn a_part_on_its_own_gathers_its_silent_bars() {
    if !has_assets() {
        return;
    }
    let input = two_parts("gathers");

    let whole = stdout(&otofu(&["inspect"], &input, &["--widths"]));
    let flute = stdout(&otofu(&["inspect"], &input, &["--widths", "--part", "P1"]));
    let cello = stdout(&otofu(&["inspect"], &input, &["--widths", "--part", "P2"]));
    let _ = std::fs::remove_file(&input);

    assert_eq!(count(&whole, "measure "), 4, "{whole}");
    assert_eq!(count(&flute, "measure "), 4, "{flute}");
    assert_eq!(count(&cello, "measure "), 1, "{cello}");
}

#[test]
fn an_unknown_part_is_refused_with_the_parts_there_are() {
    if !has_assets() {
        return;
    }
    let input = two_parts("unknown");
    let out = scratch("unknown.svg");

    let output = otofu(
        &["render"],
        &input,
        &["--part", "P9", "-o", out.to_str().unwrap()],
    );
    let _ = std::fs::remove_file(&input);

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("P1") && stderr.contains("P2"), "{stderr}");
}

#[test]
fn a_part_renders() {
    if !has_assets() {
        return;
    }
    let input = two_parts("renders");
    let out = scratch("renders.svg");

    let output = otofu(
        &["render"],
        &input,
        &["--part", "P2", "-o", out.to_str().unwrap()],
    );
    let _ = std::fs::remove_file(&input);

    assert!(
        output.status.success(),
        "render failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(out.exists(), "render wrote nothing");
    let _ = std::fs::remove_file(&out);
}

/// The first `system` line's `available` width, which a landscape page makes
/// larger.
fn first_available(report: &str) -> f32 {
    let line = report
        .lines()
        .find(|line| line.starts_with("system"))
        .expect("a system line");
    let mut words = line.split_whitespace();
    words
        .by_ref()
        .find(|word| *word == "available")
        .expect("an available width");
    words.next().unwrap().parse().unwrap()
}

#[test]
fn a_part_s_saved_settings_are_used() {
    if !has_assets() {
        return;
    }
    let imported = otofu_formats::reader("musicxml")
        .expect("this build reads MusicXML")
        .read(TWO_PARTS.as_bytes())
        .expect("the score must import");
    let mut document = Document::imported(imported);
    let cello = document.score.parts[1].id;
    let plain = scratch("saved-plain.otofu");
    let tailored = scratch("saved-landscape.otofu");
    std::fs::write(&plain, document.to_file()).unwrap();

    let mut layout = part_options(&document.options, &document.part_layouts, cello);
    layout.page.size = layout.page.size.landscape();
    document.part_layouts.push(layout);
    std::fs::write(&tailored, document.to_file()).unwrap();

    let without = stdout(&otofu(&["inspect"], &plain, &["--widths", "--part", "P2"]));
    let with = stdout(&otofu(
        &["inspect"],
        &tailored,
        &["--widths", "--part", "P2"],
    ));
    let _ = std::fs::remove_file(&plain);
    let _ = std::fs::remove_file(&tailored);

    assert!(
        first_available(&with) > first_available(&without),
        "without:\n{without}\nwith:\n{with}"
    );
}

#[test]
fn shared_marks_are_rendered_in_a_part() {
    if !has_assets() {
        return;
    }
    let tempo = r#"</attributes>
      <direction><direction-type><words font-weight="bold">Allegro</words></direction-type></direction>"#;
    let letter = r#"<measure number="3">
      <direction><direction-type><rehearsal>A</rehearsal></direction-type></direction>"#;
    let marked = |part: &str| {
        part.replacen("</attributes>", tempo, 1)
            .replacen(r#"<measure number="3">"#, letter, 1)
    };
    let (flute, cello) = TWO_PARTS.split_at(TWO_PARTS.find(r#"<part id="P2">"#).unwrap());
    let render = |name: &str, score: &str| {
        let input = scratch(&format!("{name}.musicxml"));
        std::fs::write(&input, score).expect("the scratch file must be writable");
        let out = scratch(&format!("{name}.svg"));
        let widths = stdout(&otofu(&["inspect"], &input, &["--widths", "--part", "P2"]));
        stdout(&otofu(
            &["render"],
            &input,
            &["--part", "P2", "-o", out.to_str().unwrap()],
        ));
        let svg = std::fs::read_to_string(&out).expect("render wrote the page");
        let _ = std::fs::remove_file(&input);
        let _ = std::fs::remove_file(&out);
        (widths, svg)
    };

    let (widths, shared) = render("shared", &format!("{}{cello}", marked(flute)));
    let (_, own) = render("shared-own", &format!("{flute}{}", marked(cello)));
    let (_, bare) = render("shared-bare", TWO_PARTS);

    // The letter ends the first gathered rest.
    assert_eq!(count(&widths, "measure "), 2, "{widths}");
    assert!(
        shared == own,
        "the part draws another part's marks as its own"
    );
    assert!(shared != bare, "the marks are not drawn");
}
