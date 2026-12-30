//! The rules about the files a document comes from and goes to.

use std::{fs, path::PathBuf};

use otofu_app::{
    assets::Fonts,
    doc::{Doc, Opening},
};
use otofu_document::{Document, Origin, Sound, VERSION};
use otofu_engrave::{engrave, to_drawlist};
use otofu_font::{DEFAULT_TEXT_FAMILIES, FontLibrary, SmuflFont, choose_text_faces, text_fonts_in};
use otofu_model::Command;
use otofu_render_pdf::{Colours, PdfOptions};
use otofu_session::{NewDocument, View};

/// A directory of its own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("otofu-app-doc-{}-{test}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fonts() -> Option<Fonts> {
    let fonts = Fonts::load().ok();
    if fonts.is_none() {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
    }
    fonts
}

#[cfg(feature = "musicxml")]
fn single_voice() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/single_voice.musicxml")
}

#[cfg(feature = "musicxml")]
fn text_runs() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/text_runs.musicxml")
}

fn ready(opening: Opening) -> Doc {
    match opening {
        Opening::Ready(doc) => doc,
        Opening::Midi { .. } => panic!("expected a document, got a MIDI file waiting for options"),
    }
}

/// A saved document of a blank score, as JSON with its version replaced.
fn saved_as_version(version: u32) -> String {
    let mut value: serde_json::Value =
        serde_json::from_str(&NewDocument::default().document().to_json()).unwrap();
    value["version"] = version.into();
    value.to_string()
}

/// An edit that is always accepted: the score's info set to what it is.
fn an_edit(doc: &Doc) -> Vec<Command> {
    vec![Command::SetInfo {
        info: doc.session().score().info.clone(),
    }]
}

#[test]
fn opens_a_saved_document() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("opens");
    let path = dir.path("song.otofu");
    fs::write(&path, NewDocument::default().document().to_json()).unwrap();

    let doc = ready(Doc::open_path(&path, &fonts).unwrap());
    assert_eq!(doc.name(), "song.otofu");
    assert_eq!(doc.origin(), Origin::Current);
    assert_eq!(doc.save_target(), Some(path.as_path()));
    assert!(!doc.unsaved());
    assert_eq!(
        doc.session().score(),
        &NewDocument::default().document().score
    );

    let json = dir.path("song.json");
    fs::write(&json, NewDocument::default().document().to_json()).unwrap();
    assert!(Doc::open_path(&json, &fonts).is_ok());

    assert!(Doc::open_path(&dir.path("missing.otofu"), &fonts).is_err());
    fs::write(dir.path("odd.xyz"), "x").unwrap();
    let error = Doc::open_path(&dir.path("odd.xyz"), &fonts).err().unwrap();
    assert!(error.to_string().contains(".xyz"), "{error}");
}

#[cfg(feature = "musicxml")]
#[test]
fn imports_musicxml_through_the_registry() {
    let Some(fonts) = fonts() else { return };
    let path = single_voice();

    let doc = ready(Doc::open_path(&path, &fonts).unwrap());
    assert!(doc.session().score().measure_count() > 0);
    assert!(doc.session().draw(0).is_some());
    assert_eq!(doc.name(), "single_voice.musicxml");
}

#[cfg(feature = "midi")]
#[test]
fn a_midi_file_waits_for_its_options() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("midi");
    // One format-0 track holding a middle C of one quarter note.
    let bytes: [u8; 35] = [
        0x4d, 0x54, 0x68, 0x64, 0, 0, 0, 6, 0, 0, 0, 1, 0x01, 0xe0, 0x4d, 0x54, 0x72, 0x6b, 0, 0,
        0, 13, 0x00, 0x90, 0x3c, 0x40, 0x83, 0x60, 0x80, 0x3c, 0x40, 0x00, 0xff, 0x2f, 0x00,
    ];
    let path = dir.path("tune.mid");
    fs::write(&path, bytes).unwrap();

    let Opening::Midi { bytes: held, name } = Doc::open_path(&path, &fonts).unwrap() else {
        panic!("a MIDI file must not open before its options are chosen");
    };
    assert_eq!(name, "tune.mid");
    assert_eq!(held, bytes);

    let doc = Doc::import_midi(&held, &name, &Default::default(), &fonts).unwrap();
    assert_eq!(doc.save_target(), None);
    assert_eq!(doc.suggested_name(), "tune.otofu");
}

#[test]
fn save_writes_where_it_was_opened() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("save");
    let path = dir.path("song.otofu");
    fs::write(&path, NewDocument::default().document().to_json()).unwrap();

    let mut doc = ready(Doc::open_path(&path, &fonts).unwrap());
    let target = doc.save_target().unwrap().to_owned();
    doc.save_to(&target).unwrap();

    let written =
        Document::from_json(&Document::file_text(&fs::read(&path).unwrap()).unwrap()).unwrap();
    assert_eq!(written, doc.session().document());

    // Save As moves the target.
    let copy = dir.path("copy.otofu");
    doc.save_to(&copy).unwrap();
    assert_eq!(doc.save_target(), Some(copy.as_path()));
    assert_eq!(doc.name(), "copy.otofu");
}

#[cfg(feature = "musicxml")]
#[test]
fn an_import_has_no_save_target_and_suggests_otofu() {
    let Some(fonts) = fonts() else { return };
    let path = single_voice();

    let doc = ready(Doc::open_path(&path, &fonts).unwrap());
    assert_eq!(doc.save_target(), None);
    assert_eq!(doc.suggested_name(), "single_voice.otofu");

    let blank = Doc::new_blank(&NewDocument::default(), &fonts);
    assert_eq!(blank.save_target(), None);
    assert_eq!(blank.suggested_name(), "untitled.otofu");
}

#[test]
fn an_edit_marks_it_unsaved_and_a_save_clears_it() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("unsaved");
    let mut doc = Doc::new_blank(&NewDocument::default(), &fonts);
    assert!(!doc.unsaved());

    let edit = an_edit(&doc);
    doc.session_mut().apply(edit).unwrap();
    assert!(doc.unsaved());

    doc.save_to(&dir.path("a.otofu")).unwrap();
    assert!(!doc.unsaved());

    doc.session_mut().undo().unwrap();
    assert!(doc.unsaved());
    doc.save_to(&dir.path("a.otofu")).unwrap();
    doc.session_mut().redo().unwrap();
    assert!(doc.unsaved());
}

#[test]
fn a_newer_file_reports_its_origin() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("newer");
    let path = dir.path("future.otofu");
    fs::write(&path, saved_as_version(VERSION + 1)).unwrap();

    let doc = ready(Doc::open_path(&path, &fonts).unwrap());
    assert_eq!(
        doc.origin(),
        Origin::Newer {
            version: VERSION + 1
        }
    );
    assert!(!doc.needs_older_confirmation());
}

#[test]
fn sounds_mark_it_unsaved_only_when_they_change_and_are_saved_with_it() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("sounds");
    let mut doc = Doc::new_blank(&NewDocument::default(), &fonts);
    let part = doc.session().score().parts[0].id;
    let mut sound = Sound::new(part);
    sound.program = Some(40);
    sound.gain_db = -3.0;

    // The default is what the part has already.
    assert!(!doc.set_sound(Sound::new(part)));
    assert!(!doc.unsaved());
    assert!(doc.set_sound(sound));
    assert!(doc.unsaved());

    let path = dir.path("a.otofu");
    doc.save_to(&path).unwrap();
    assert!(!doc.unsaved());
    assert!(!doc.set_sound(sound));
    assert!(!doc.unsaved());

    // Going back to the saved sound after a change is still a change, as it is
    // for an edit that is undone.
    assert!(doc.set_sound(Sound::new(part)));
    assert!(doc.set_sound(sound));
    assert!(doc.unsaved());
    // An undo has no sound to take back, and cannot make it look saved.
    assert!(doc.session_mut().undo().is_none());
    assert!(doc.unsaved());

    // The file and the recovery copy hold what was chosen.
    let reopened = ready(Doc::open_path(&path, &fonts).unwrap());
    assert_eq!(reopened.session().sounds(), vec![sound]);
    assert!(!reopened.unsaved());
    let copy = doc.session().document().to_file();
    let recovered = Doc::recovered(&copy, "a.otofu", &fonts).unwrap();
    assert_eq!(recovered.session().sounds(), vec![sound]);
}

#[test]
#[ignore = "no format version comes before 1; remove this when VERSION is raised to 2"]
fn an_older_file_asks_before_its_first_save() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("older");
    let path = dir.path("past.otofu");
    fs::write(&path, saved_as_version(VERSION - 1)).unwrap();

    let mut doc = ready(Doc::open_path(&path, &fonts).unwrap());
    assert_eq!(
        doc.origin(),
        Origin::Older {
            version: VERSION - 1
        }
    );
    assert!(doc.needs_older_confirmation());

    doc.save_to(&path).unwrap();
    assert!(!doc.needs_older_confirmation());
}

/// The file the command line writes for the same score, built from the same
/// pieces `otofu render` uses when given no print flags.
#[cfg(feature = "musicxml")]
#[test]
fn pdf_export_matches_the_command_line_pipeline() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("pdf");
    let doc = ready(Doc::open_path(&text_runs(), &fonts).unwrap());
    let written = dir.path("out.pdf");
    doc.write_pdf(&written, PdfOptions::default()).unwrap();

    let assets = otofu_font::assets_dir().unwrap();
    let bravura = SmuflFont::load_bravura(&assets).unwrap();
    let options = doc.session().options();
    let (faces, _missing) = choose_text_faces(
        text_fonts_in(&assets),
        &DEFAULT_TEXT_FAMILIES,
        options.lyrics.family.as_deref(),
    );
    let mut library = FontLibrary::new();
    for face in faces {
        library.insert_text(face);
    }
    let layout = engrave(doc.session().score(), &bravura, &library, options);
    let drawing = to_drawlist(&layout, &bravura);
    library.insert(bravura);
    let expected = otofu_render_pdf::render(&drawing, &library).unwrap();

    let bytes = fs::read(&written).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes == expected, "the export differs from the CLI's PDF");
}

/// A part's export is the part's own engraving, as `otofu render --part` makes
/// it, and is named after the part.
#[cfg(feature = "musicxml")]
#[test]
fn part_pdf_export_matches_the_command_line_pipeline() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("part-pdf");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/clarinet.musicxml");
    let mut doc = ready(Doc::open_path(&path, &fonts).unwrap());
    assert_eq!(doc.export_name("pdf"), "clarinet.pdf");
    let cello = doc.session().part_views()[1].id;
    assert!(doc.show_view(View::Part(cello)).is_some());
    let written = dir.path("out.pdf");
    doc.write_pdf(&written, PdfOptions::default()).unwrap();

    let assets = otofu_font::assets_dir().unwrap();
    let bravura = SmuflFont::load_bravura(&assets).unwrap();
    let options = otofu_document::part_options(doc.session().options(), &[], cello);
    let (faces, _missing) = choose_text_faces(
        text_fonts_in(&assets),
        &DEFAULT_TEXT_FAMILIES,
        options.lyrics.family.as_deref(),
    );
    let mut library = FontLibrary::new();
    for face in faces {
        library.insert_text(face);
    }
    let layout = engrave(doc.session().score(), &bravura, &library, &options);
    let drawing = to_drawlist(&layout, &bravura);
    library.insert(bravura);
    let expected = otofu_render_pdf::render(&drawing, &library).unwrap();

    let bytes = fs::read(&written).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(
        bytes == expected,
        "the part's export differs from the CLI's PDF"
    );
    assert_eq!(doc.export_name("pdf"), "clarinet - Cello.pdf");
}

/// Print options reach the file: it is what `render_with` makes of the same
/// drawing, and not the default export.
#[cfg(feature = "musicxml")]
#[test]
fn pdf_export_with_print_options() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("pdf-print");
    let doc = ready(Doc::open_path(&text_runs(), &fonts).unwrap());
    let options = PdfOptions {
        colours: Colours::ForScreen,
        bleed_mm: 3.0,
        crop_marks: true,
    };
    let printed = dir.path("printed.pdf");
    let plain = dir.path("plain.pdf");
    doc.write_pdf(&printed, options).unwrap();
    doc.write_pdf(&plain, PdfOptions::default()).unwrap();

    let expected =
        otofu_render_pdf::render_with(doc.session().drawing(), doc.text_fonts(), options).unwrap();
    let printed = fs::read(&printed).unwrap();
    assert!(printed == expected, "the export differs from render_with");
    assert!(
        printed != fs::read(&plain).unwrap(),
        "the print options changed nothing"
    );
}

/// Print takes the bytes the export writes, from the same call.
#[cfg(feature = "musicxml")]
#[test]
fn print_and_export_take_the_same_pdf() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("print-export");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/clarinet.musicxml");
    let doc = ready(Doc::open_path(&path, &fonts).unwrap());
    let options = PdfOptions {
        crop_marks: true,
        bleed_mm: 3.0,
        ..Default::default()
    };
    let written = dir.path("out.pdf");
    doc.write_pdf(&written, options).unwrap();

    let bytes = fs::read(&written).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(
        bytes == doc.pdf(options).unwrap(),
        "print and export differ"
    );
}

/// A copy read back is the edited document, unsaved and without a file.
#[cfg(feature = "musicxml")]
#[test]
fn a_recovered_document_is_unsaved_and_has_no_file() {
    let Some(fonts) = fonts() else { return };
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/clarinet.musicxml");
    let mut doc = ready(Doc::open_path(&path, &fonts).unwrap());
    let commands = an_edit(&doc);
    doc.session_mut().apply(commands).unwrap();
    let bytes = doc.session().document().to_file();

    let recovered = Doc::recovered(&bytes, "Sonata.otofu", &fonts).unwrap();
    assert!(recovered.unsaved());
    assert_eq!(recovered.name(), "Sonata.otofu");
    assert!(recovered.save_target().is_none());
    assert_eq!(recovered.origin(), Origin::Current);
    assert!(recovered.session().document() == doc.session().document());

    assert!(Doc::recovered(b"not a document", "Sonata.otofu", &fonts).is_err());
}

#[cfg(feature = "musicxml")]
#[test]
fn export_writes_musicxml_plain_or_compressed_by_the_extension() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("export");
    let doc = ready(Doc::open_path(&single_voice(), &fonts).unwrap());

    let plain = dir.path("a.musicxml");
    doc.write_export(&plain).unwrap();
    assert!(fs::read(&plain).unwrap().starts_with(b"<?xml"));

    // An .mxl is a zip archive, which starts with its local header.
    let compressed = dir.path("a.mxl");
    doc.write_export(&compressed).unwrap();
    assert!(fs::read(&compressed).unwrap().starts_with(b"PK\x03\x04"));

    for path in [plain, compressed] {
        let back = ready(Doc::open_path(&path, &fonts).unwrap());
        assert_eq!(
            back.session().score().parts.len(),
            doc.session().score().parts.len()
        );
    }
    assert!(doc.write_export(&dir.path("a.txt")).is_err());
}
