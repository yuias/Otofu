//! What `otofu save` writes has to be a document the engine will open.

use std::process::Command;

use otofu_drawlist::PageSize;
use otofu_engrave::SystemBreaks;
use otofu_model::DirectionKind;

/// `Document::from_json` refuses a score it cannot trust — an id missing or
/// used twice, a curve ending on nothing — so what this asks is whether the
/// import path produces a score that passes that check.
#[test]
fn a_saved_import_opens_again() {
    let out = std::env::temp_dir().join("otofu-save-roundtrip.otofu");
    let status = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "save",
            "../otofu-musicxml/tests/fixtures/single_voice.musicxml",
        ])
        .arg("-o")
        .arg(&out)
        .status()
        .expect("the binary must run");
    assert!(status.success(), "save refused the fixture");

    let json =
        otofu_document::Document::file_text(&std::fs::read(&out).expect("save wrote nothing"))
            .expect("a document file");
    let document = otofu_document::Document::from_json(&json).expect("the document must open");
    assert!(document.score.measure_count() > 0);
    let _ = std::fs::remove_file(&out);
}

/// A `<defaults>` as a Finale export of a Letter-size score writes it: a
/// 6.35 mm staff, half-inch margins and its system distance.
const LETTER_DEFAULTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <defaults>
    <scaling><millimeters>6.35</millimeters><tenths>40</tenths></scaling>
    <page-layout>
      <page-height>1760</page-height>
      <page-width>1360</page-width>
      <page-margins type="both">
        <left-margin>80</left-margin>
        <right-margin>80</right-margin>
        <top-margin>80</top-margin>
        <bottom-margin>80</bottom-margin>
      </page-margins>
    </page-layout>
    <system-layout><system-distance>110</system-distance></system-layout>
  </defaults>
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>1</divisions></attributes>
    <note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration></note>
  </measure></part>
</score-partwise>"#;

/// A saved document should carry the source file's page and staff size and its
/// system distance, since that is the whole point of importing them: they end
/// up in the settings a saved score keeps, not just in one render.
#[test]
fn a_saved_import_keeps_the_source_layout() {
    let input = std::env::temp_dir().join("otofu-save-source-layout.musicxml");
    std::fs::write(&input, LETTER_DEFAULTS).expect("failed to write the fixture");
    let out = std::env::temp_dir().join("otofu-save-source-layout.otofu");

    let status = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .arg("save")
        .arg(&input)
        .arg("-o")
        .arg(&out)
        .status()
        .expect("the binary must run");
    assert!(status.success(), "save refused the fixture");

    let json =
        otofu_document::Document::file_text(&std::fs::read(&out).expect("save wrote nothing"))
            .expect("a document file");
    let document = otofu_document::Document::from_json(&json).expect("the document must open");
    assert_eq!(document.options.page.size, PageSize::LETTER);
    assert!((document.options.staff.space_mm - 1.5875).abs() < 0.0001);
    assert!((document.options.system.gap - 11.0).abs() < 0.0001);

    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&out);
}

/// A flag on a document changes the setting it names and no other, so saving
/// a document with `--paper` keeps the settings it was saved with.
#[test]
fn a_flag_on_a_document_changes_only_its_field() {
    const FIXTURE: &str = "../otofu-musicxml/tests/fixtures/single_voice.musicxml";
    let dir = std::env::temp_dir();
    let save = |input: &str, output: &std::path::Path, flags: &[&str]| {
        let status = Command::new(env!("CARGO_BIN_EXE_otofu"))
            .args(["save", input, "-o"])
            .arg(output)
            .args(flags)
            .status()
            .expect("the binary must run");
        assert!(status.success(), "save refused {input}");
    };
    let (d1, d2) = (
        dir.join("otofu-save-d1.otofu"),
        dir.join("otofu-save-d2.otofu"),
    );
    let (a5, a5_only) = (
        dir.join("otofu-save-a5.otofu"),
        dir.join("otofu-save-a5-only.otofu"),
    );
    let flags = [
        "--equal-measures",
        "--justify-last",
        "--clearance",
        "all-staves",
        "--no-shrink",
    ];
    let with_paper = [&flags[..], &["--paper", "a5"]].concat();
    save(FIXTURE, &d1, &flags);
    save(d1.to_str().unwrap(), &d2, &["--paper", "a5"]);
    save(FIXTURE, &a5, &with_paper);
    save(FIXTURE, &a5_only, &["--paper", "a5"]);

    let read = |path| std::fs::read(path).expect("save wrote nothing");
    assert_eq!(read(&d2), read(&a5));
    assert_ne!(read(&d2), read(&a5_only));
    for path in [d1, d2, a5, a5_only] {
        let _ = std::fs::remove_file(path);
    }
}

/// A words size lives in the score, not in the layout options, so
/// `--no-source-layout` has to drop it from the score itself.
#[test]
fn no_source_layout_drops_the_words_size() {
    const FIXTURE: &str = "../otofu-musicxml/tests/fixtures/words_size.musicxml";
    let sizes = |flags: &[&str], name: &str| {
        let out = std::env::temp_dir().join(name);
        let status = Command::new(env!("CARGO_BIN_EXE_otofu"))
            .args(["save", FIXTURE, "-o"])
            .arg(&out)
            .args(flags)
            .status()
            .expect("the binary must run");
        assert!(status.success(), "save refused the fixture");
        let json =
            otofu_document::Document::file_text(&std::fs::read(&out).expect("save wrote nothing"))
                .expect("a document file");
        let document = otofu_document::Document::from_json(&json).expect("the document must open");
        let _ = std::fs::remove_file(&out);
        document
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .flat_map(|event| event.directions())
            .filter_map(|direction| match direction.kind {
                DirectionKind::Words { size, .. } => Some(size),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let kept = sizes(&[], "otofu-save-words-size.otofu");
    assert_eq!(kept.first(), Some(&Some(975)));
    assert!(kept.iter().any(Option::is_some));

    let dropped = sizes(&["--no-source-layout"], "otofu-save-words-size-off.otofu");
    assert_eq!(dropped.len(), kept.len());
    assert!(dropped.iter().all(Option::is_none));
}

/// A page's staff size lives in the score, so `--no-source-layout` has to
/// clear it from the score itself.
#[test]
fn no_source_layout_drops_the_page_staff_sizes() {
    const FIXTURE: &str = "../otofu-musicxml/tests/fixtures/page_staff_sizes.musicxml";
    let sizes = |flags: &[&str], name: &str| {
        let out = std::env::temp_dir().join(name);
        let status = Command::new(env!("CARGO_BIN_EXE_otofu"))
            .args(["save", FIXTURE, "-o"])
            .arg(&out)
            .args(flags)
            .status()
            .expect("the binary must run");
        assert!(status.success(), "save refused the fixture");
        let json =
            otofu_document::Document::file_text(&std::fs::read(&out).expect("save wrote nothing"))
                .expect("a document file");
        let document = otofu_document::Document::from_json(&json).expect("the document must open");
        let _ = std::fs::remove_file(&out);
        document
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .map(|staff| {
                staff
                    .measures
                    .iter()
                    .map(|measure| measure.staff_size)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };

    let kept = sizes(&[], "otofu-save-page-staff-size.otofu");
    assert!(!kept.is_empty());
    for staff in &kept {
        assert_eq!(staff[1], Some(9259));
    }

    let dropped = sizes(
        &["--no-source-layout"],
        "otofu-save-page-staff-size-off.otofu",
    );
    assert_eq!(dropped.len(), kept.len());
    assert!(dropped.iter().flatten().all(Option::is_none));
}

#[test]
fn save_and_fix_write_only_an_otofu_name() {
    const FIXTURE: &str = "../otofu-musicxml/tests/fixtures/single_voice.musicxml";
    let dir = std::env::temp_dir().join(format!("otofu-save-name-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let run = |args: &[&std::ffi::OsStr]| {
        Command::new(env!("CARGO_BIN_EXE_otofu"))
            .args(args)
            .output()
            .expect("the binary must run")
    };
    let saved = dir.join("score.otofu");
    let out = run(&[
        "save".as_ref(),
        FIXTURE.as_ref(),
        "-o".as_ref(),
        saved.as_os_str(),
    ]);
    assert!(out.status.success(), "{out:?}");
    for (command, input, name) in [
        ("save", std::path::Path::new(FIXTURE), "score.pdf"),
        ("fix", saved.as_path(), "fixed.musicxml"),
    ] {
        let path = dir.join(name);
        let out = run(&[
            command.as_ref(),
            input.as_os_str(),
            "-o".as_ref(),
            path.as_os_str(),
        ]);
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{command}: {said}");
        assert!(said.contains(".otofu"), "{said}");
        assert!(!path.exists(), "{command}");
    }
    std::fs::remove_dir_all(dir).ok();
}

/// A saved document never holds `Own`, so the flags that ask for it take the
/// marks off the score instead, from a source file and from a document alike.
#[test]
fn save_takes_off_the_breaks_it_is_told_to_ignore() {
    const FIXTURE: &str = "../otofu-musicxml/tests/fixtures/page_staff_sizes.musicxml";
    let dir = std::env::temp_dir().join(format!("otofu-save-breaks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let save = |input: &std::ffi::OsStr, flags: &[&str], name: &str| {
        let out = dir.join(name);
        let status = Command::new(env!("CARGO_BIN_EXE_otofu"))
            .arg("save")
            .arg(input)
            .arg("-o")
            .arg(&out)
            .args(flags)
            .status()
            .expect("the binary must run");
        assert!(status.success(), "save refused {flags:?}");
        let json =
            otofu_document::Document::file_text(&std::fs::read(&out).expect("save wrote nothing"))
                .expect("a document file");
        otofu_document::Document::from_json(&json).expect("the document must open")
    };
    let measures = |document: &otofu_document::Document| {
        document
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .map(|measure| (measure.system_break, measure.staff_size))
            .collect::<Vec<_>>()
    };
    let assert_unmarked = |document: otofu_document::Document| {
        assert!(measures(&document).iter().all(|m| *m == (None, None)));
        assert_eq!(document.options.system.breaks, SystemBreaks::Written);
        assert_eq!(document.options.page.source_pages, None);
    };

    let kept = save(FIXTURE.as_ref(), &[], "kept.otofu");
    assert!(measures(&kept).iter().any(|m| m.0.is_some()));
    assert_eq!(kept.options.page.source_pages, Some(4));

    for (flags, name) in [
        (&["--system-breaks", "own"][..], "own.otofu"),
        (&["--no-source-layout"][..], "no-source.otofu"),
    ] {
        assert_unmarked(save(FIXTURE.as_ref(), flags, name));
    }
    let document = dir.join("kept.otofu");
    assert_unmarked(save(
        document.as_os_str(),
        &["--system-breaks", "own"],
        "from-document.otofu",
    ));
    // On a document, `--no-source-layout` changes nothing.
    let untouched = save(
        document.as_os_str(),
        &["--no-source-layout"],
        "untouched.otofu",
    );
    assert_eq!(measures(&untouched), measures(&kept));
    let _ = std::fs::remove_dir_all(&dir);
}
