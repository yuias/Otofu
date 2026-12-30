//! `lint`, `fix` and `export` read a document of any format version and say so when the
//! version is not this build's.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use otofu_document::{Document, Origin, VERSION};

fn otofu(args: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args(args)
        .output()
        .expect("the binary must run")
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("otofu-versions-{name}.otofu"))
}

#[test]
fn lint_warns_about_a_newer_document() {
    let saved = scratch("newer-saved");
    let newer = scratch("newer");
    let out = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "save",
            "../otofu-musicxml/tests/fixtures/single_voice.musicxml",
        ])
        .arg("-o")
        .arg(&saved)
        .output()
        .expect("the binary must run");
    assert!(out.status.success(), "save refused the fixture");

    let mut value: serde_json::Value =
        serde_json::from_str(&Document::file_text(&std::fs::read(&saved).unwrap()).unwrap())
            .unwrap();
    value["version"] = (VERSION + 1).into();
    std::fs::write(&newer, value.to_string()).unwrap();

    let out = otofu(&[Path::new("lint"), &newer]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("newer than this build's"),
        "no warning in stderr: {stderr}"
    );
    let _ = std::fs::remove_file(&saved);
    let _ = std::fs::remove_file(&newer);
}

#[test]
fn export_warns_about_a_newer_document() {
    let saved = scratch("export-saved");
    let newer = scratch("export-newer");
    let exported = std::env::temp_dir().join("otofu-versions-export.musicxml");
    let out = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "save",
            "../otofu-musicxml/tests/fixtures/single_voice.musicxml",
        ])
        .arg("-o")
        .arg(&saved)
        .output()
        .expect("the binary must run");
    assert!(out.status.success(), "save refused the fixture");

    let mut value: serde_json::Value =
        serde_json::from_str(&Document::file_text(&std::fs::read(&saved).unwrap()).unwrap())
            .unwrap();
    value["version"] = (VERSION + 1).into();
    std::fs::write(&newer, value.to_string()).unwrap();

    let out = otofu(&[Path::new("export"), &newer, Path::new("-o"), &exported]);
    assert!(out.status.success(), "export refused a newer document");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("newer than this build's"),
        "no warning in stderr: {stderr}"
    );
    let _ = std::fs::remove_file(&saved);
    let _ = std::fs::remove_file(&newer);
    let _ = std::fs::remove_file(&exported);
}

#[test]
#[ignore = "no format version comes before 1; remove this when VERSION is raised to 2"]
fn fix_warns_when_it_writes_a_migrated_document() {
    let input = scratch("older");
    let output = scratch("older-fixed");
    let out = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "save",
            "../otofu-musicxml/tests/fixtures/single_voice.musicxml",
        ])
        .arg("-o")
        .arg(&input)
        .output()
        .expect("the binary must run");
    assert!(out.status.success(), "save refused the fixture");

    let mut value: serde_json::Value =
        serde_json::from_str(&Document::file_text(&std::fs::read(&input).unwrap()).unwrap())
            .unwrap();
    value["version"] = (VERSION - 1).into();
    // Without its id the score has something for `fix` to put right, which is
    // what makes it write the file at all.
    value["score"]["info"].as_object_mut().unwrap().remove("id");
    std::fs::write(&input, value.to_string()).unwrap();

    let out = otofu(&[Path::new("fix"), &input, Path::new("-o"), &output]);
    assert!(out.status.success(), "fix failed: {out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("older versions of Otofu"),
        "no warning in stderr: {stderr}"
    );

    let opened = Document::open(&Document::file_text(&std::fs::read(&output).unwrap()).unwrap())
        .expect("the written file must open");
    assert_eq!(opened.origin, Origin::Current);
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&output);
}
