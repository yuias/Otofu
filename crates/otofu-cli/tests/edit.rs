//! `edit` changes a saved document by a script, all of it or nothing.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

use otofu_document::{Document, Sound};
use otofu_engrave::{EngraveOptions, HideEmptyStaves, Parts};

const PIECE: &str = "part P1 clefs=treble,bass
bar 1 key=G time=3/4
P1.1: D5/4 G4/8 A4 B4 C5
P1.2: [G3 B3 D4]/2 A3/4
bar 2
P1.1: D5/4 G4 G4
P1.2: B3/2.
";

fn command(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_otofu"));
    command.args(args);
    command
}

fn otofu(args: &[&str]) -> Output {
    command(args).output().expect("otofu runs")
}

fn piped(args: &[&str]) -> Child {
    command(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("otofu runs")
}

fn with_stdin(args: &[&str], input: &str) -> Output {
    let mut child = piped(args);
    child
        .stdin
        .take()
        .expect("piped")
        .write_all(input.as_bytes())
        .expect("the script is read");
    child.wait_with_output().expect("otofu ends")
}

/// A directory of a test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("otofu-edit-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the directory must be made");
    dir
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a printable path")
}

fn made(dir: &Path, script: &str) -> PathBuf {
    let path = dir.join("piece.otofu");
    let output = with_stdin(&["new", "-o", text(&path), "--from", "-"], script);
    assert!(output.status.success(), "{output:?}");
    path
}

fn said(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("text")
}

fn done(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    said(&output.stdout)
}

fn shown(path: &Path, bars: &str) -> String {
    done(&otofu(&["show", text(path), "--bars", bars]))
}

fn bytes(path: &Path) -> Vec<u8> {
    std::fs::read(path).expect("the file is there")
}

fn held(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("the directory is there")
        .map(|entry| {
            let entry = entry.expect("an entry");
            entry.file_name().to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn edit_from_stdin_a_file_and_the_command_line() {
    let dir = scratch("sources");
    let path = made(&dir, PIECE);
    let file = text(&path);

    let output = with_stdin(&["edit", file, "-"], "bar 2\nP1.2: C3/2.\n");
    assert_eq!(done(&output), format!("{file}: bar 2 changed\n"));
    assert!(shown(&path, "2").contains("\nP1.2: C3/2.\n"));

    let script = dir.join("script.txt");
    std::fs::write(&script, "bar 1\nP1.2: D3/2.\nbar 2\nP1.2: E3/2.\n").expect("written");
    let output = otofu(&["edit", file, text(&script)]);
    assert_eq!(done(&output), format!("{file}: bars 1-2 changed\n"));
    assert!(shown(&path, "all").contains("\nP1.2: D3/2.\n"));

    let output = otofu(&["edit", file, "-e", "bar 1", "-e", "P1.2: G2/2."]);
    assert_eq!(done(&output), format!("{file}: bar 1 changed\n"));
    assert!(shown(&path, "1").contains("\nP1.2: G2/2.\n"));

    let elsewhere = dir.join("elsewhere.otofu");
    let out = text(&elsewhere);
    let before = bytes(&path);
    let same = otofu(&["edit", file, "-o", out, "-e", "bar 1", "-e", "P1.2: G2/2."]);
    assert_eq!(
        done(&same),
        format!("{file}: nothing changed, nothing written\nbar 1: as it was\n")
    );
    assert!(!elsewhere.exists());
    let other = otofu(&["edit", file, "-o", out, "-e", "bar 1", "-e", "P1.2: A2/2."]);
    assert_eq!(done(&other), format!("{out}: bar 1 changed\n"));
    assert_eq!(bytes(&path), before);
    assert!(shown(&elsewhere, "1").contains("\nP1.2: A2/2.\n"));

    for wrong in [&["edit", file][..], &["edit", file, "-", "-e", "bar 1"]] {
        assert_eq!(otofu(wrong).status.code(), Some(2), "{wrong:?}");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let mode = |mode| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
        mode(0o640).expect("the mode is set");
        std::fs::remove_file(&script).expect("removed");
        std::fs::remove_file(&elsewhere).expect("removed");
        let link = dir.join("link.otofu");
        symlink("piece.otofu", &link).expect("a link");

        done(&otofu(&[
            "edit",
            text(&link),
            "-e",
            "bar 2",
            "-e",
            "P1.2: F3/2.",
        ]));
        assert!(link.symlink_metadata().expect("there").is_symlink());
        assert!(shown(&path, "2").contains("\nP1.2: F3/2.\n"));
        let permissions = path.metadata().expect("there").permissions();
        assert_eq!(permissions.mode() & 0o777, 0o640);
        assert_eq!(held(&dir), ["link.otofu", "piece.otofu"]);

        mode(0o440).expect("the mode is set");
        let before = bytes(&path);
        let output = otofu(&["edit", file, "-e", "bar 2", "-e", "P1.2: G3/2."]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(said(&output.stderr).contains("is read-only"));
        assert_eq!(bytes(&path), before);
    }

    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_bar_sent_as_it_was_is_named_once() {
    let dir = scratch("as-it-was");
    let path = made(&dir, PIECE);
    let file = text(&path);
    let kept = "P1.1: D5/4 G4/8 A4 B4 C5";
    let script = [
        "-e",
        "bar 1",
        "-e",
        kept,
        "-e",
        "bar 2",
        "-e",
        "P1.2: C3/2.",
    ];
    let out = otofu(&[&["edit", file, "--dry-run"][..], &script].concat());
    assert!(
        done(&out).starts_with(&format!(
            "{file}: bar 2 would change; dry run, nothing written\nbar 1: as it was\n"
        )),
        "{out:?}"
    );
    // JSON objects alone go to stdout.
    let out = otofu(&[&["edit", file, "--json"][..], &script].concat());
    assert_eq!(done(&out), "");
    assert_eq!(
        said(&out.stderr),
        format!("{file}: bar 2 changed\nbar 1: as it was\n")
    );
}

#[test]
fn a_refused_edit_leaves_the_file() {
    let dir = scratch("refused");
    let path = made(&dir, PIECE);
    let file = text(&path);
    let before = bytes(&path);

    // The first line is sound, and goes in no more than the second.
    let script = "bar 1\nP1.2: C3/2.\nbar 2\nP1.2: C3/2 D3/8\n";
    let output = with_stdin(&["edit", file, "-"], script);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(said(&output.stdout), "");
    let error = said(&output.stderr);
    assert!(
        error.starts_with("error bar-short: bar 2 P1.2 (line 4): 2 1/2 beats written, 3 needed"),
        "{error}"
    );
    assert!(error.contains("\n  P1.2: C3/2 D3/8\n"), "{error}");
    assert!(error.contains("1 error(s), nothing written"), "{error}");
    assert_eq!(bytes(&path), before);

    let json = with_stdin(&["edit", file, "-", "--json"], script);
    assert_eq!(json.status.code(), Some(1), "{json:?}");
    let lines = said(&json.stdout);
    assert_eq!(lines.lines().count(), 1, "{lines}");
    let finding: serde_json::Value = serde_json::from_str(&lines).expect("an object");
    assert_eq!(finding["code"], "bar-short");
    assert_eq!(finding["line"], 4);

    let many: String = (0..25).map(|_| "nonsense\n").collect();
    let output = with_stdin(&["edit", file, "-"], &many);
    let error = said(&output.stderr);
    assert_eq!(error.matches("error unknown-line").count(), 20, "{error}");
    assert!(error.contains("... and 5 more"), "{error}");

    assert_eq!(bytes(&path), before);
    assert_eq!(held(&dir), ["piece.otofu"]);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn dry_run_writes_nothing() {
    let dir = scratch("dry");
    let path = made(&dir, PIECE);
    let file = text(&path);
    let before = bytes(&path);

    let edit = ["-e", "bar 2", "-e", "P1.2: C3/2."];
    let output = otofu(&[&["edit", file, "--dry-run"][..], &edit].concat());
    let printed = done(&output);
    assert_eq!(
        printed,
        format!(
            "{file}: bar 2 would change; dry run, nothing written\n\
             % in force: key=1# time=3/4 P1.1=treble P1.2=bass\n\
             bar 2 line=final\nP1.1: D5/4 G4 G4\nP1.2: C3/2.\n"
        )
    );

    let elsewhere = dir.join("elsewhere.otofu");
    let output = otofu(
        &[
            &["edit", file, "--dry-run", "-o", text(&elsewhere)][..],
            &edit,
        ]
        .concat(),
    );
    done(&output);
    assert_eq!(bytes(&path), before);
    assert_eq!(held(&dir), ["piece.otofu"]);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_file_changed_meanwhile_is_not_overwritten() {
    let dir = scratch("meanwhile");
    let path = made(&dir, PIECE);
    let file = text(&path);
    let other = dir.join("other.otofu");
    done(&otofu(&["new", "-o", text(&other)]));
    let other = bytes(&other);

    let mut child = piped(&["edit", file, "-"]);
    let mut stdin = child.stdin.take().expect("piped");
    // Far more than a pipe holds, so that writing it returns only once the
    // script is being read, which is after the document was.
    let filler = format!("% {}\n", "-".repeat(1000)).repeat(2000);
    stdin
        .write_all(filler.as_bytes())
        .expect("the script is read");
    std::fs::write(&path, &other).expect("written");
    stdin
        .write_all(b"bar 2\nP1.2: C3/2.\n")
        .expect("the script is read");
    drop(stdin);

    let output = child.wait_with_output().expect("otofu ends");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = said(&output.stderr);
    assert!(
        error.contains("changed by another program while this ran"),
        "{error}"
    );
    assert_eq!(said(&output.stdout), "");
    assert_eq!(bytes(&path), other);
    assert_eq!(held(&dir), ["other.otofu", "piece.otofu"]);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn edit_keeps_options_and_sounds() {
    let dir = scratch("kept");
    let path = dir.join("piece.otofu");
    let score = otofu_text::from_text(PIECE).expect("sound");
    let part = score.parts[0].id;
    let mut options = EngraveOptions::default();
    options.staff.space_mm += 0.25;
    // Both are set otherwise while the edit is carried out.
    options.rests.consolidate = true;
    options.system.hide_empty = HideEmptyStaves::Always;
    let mut layout = options.for_part(part);
    layout.parts = Parts::Only(vec![part]);
    layout.staff.space_mm += 0.5;
    let mut document = Document::new(score, options);
    document.part_layouts.push(layout);
    document.sounds.push(Sound {
        program: Some(73),
        gain_db: -6.0,
        ..Sound::new(part)
    });
    std::fs::write(&path, document.to_file()).expect("written");

    done(&otofu(&[
        "edit",
        text(&path),
        "-e",
        "bar 2",
        "-e",
        "P1.2: C3/2.",
    ]));
    let json = Document::file_text(&bytes(&path)).expect("a document");
    let edited = Document::open(&json).expect("it opens").document;
    assert_eq!(edited.options, document.options);
    assert_eq!(edited.part_layouts, document.part_layouts);
    assert_eq!(edited.sounds, document.sounds);
    assert_ne!(edited.score, document.score);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn edit_refuses_musicxml() {
    let dir = scratch("musicxml");
    let path = made(&dir, PIECE);
    let exported = dir.join("piece.musicxml");
    done(&otofu(&["export", text(&path), "-o", text(&exported)]));
    let (before, document) = (bytes(&exported), bytes(&path));

    let output = otofu(&["edit", text(&exported), "-e", "bar 2", "-e", "P1.2: C3/2."]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = said(&output.stderr);
    let advice = format!("`otofu save {} -o {}`", text(&exported), text(&path));
    assert!(error.contains(&advice), "{error}");
    assert_eq!(bytes(&exported), before);

    let output = otofu(&[
        "edit",
        text(&path),
        "-o",
        text(&exported),
        "-e",
        "bar 2",
        "-e",
        "P1.2: C3/2.",
    ]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(said(&output.stderr).contains("otofu export"));
    assert_eq!(bytes(&exported), before);
    assert_eq!(bytes(&path), document);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn an_edit_is_told_its_cause_first() {
    let dir = scratch("cause");
    let path = made(&dir, PIECE);
    let before = bytes(&path);
    let refused = |script: &str| {
        let output = with_stdin(&["edit", text(&path), "-"], script);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        said(&output.stderr)
    };

    // A bar line left out is one error, not one for each line below it.
    let error = refused("bar 1\nP1.1: C5/2.\nP1.2: C3/2.\nP1.1: D5/2.\nP1.2: D3/2.\n");
    assert!(
        error.starts_with("error voice-repeated: bar 1 P1.1 (line 4): ")
            && error.contains("is the line `bar 2` missing")
            && error.contains("1 error(s)"),
        "{error}"
    );
    let error = refused("bar 1\nP1.1: C5/2.\nP1.1: C5/2.\nbar 2\nP1.2: D3/2.\n");
    assert!(
        error.contains("is a bar line missing above this one? If not, it is sent twice"),
        "{error}"
    );
    // What a word that is no verb would have done to the bars is not known.
    let error = refused("add 1 after 2\nbar 3\nP1.1: C5/2.\n");
    assert!(
        error.starts_with("error bad-verb: line 1: there is no add:")
            && error.contains("1 error(s)"),
        "{error}"
    );
    // The unknown part stands before the tie that is wrong above it.
    let error = refused("bar 1\nP1.1: C5/2.~\nbar 2\nQ: C5/2.\n");
    assert!(
        error.starts_with("error part-unknown: line 4: ") && error.contains("tie-pitch"),
        "{error}"
    );
    assert_eq!(bytes(&path), before);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_guides_edits_are_carried_out() {
    let dir = scratch("guide");
    let guide = done(&otofu(&["guide"]));
    let blocks = |kind: &str| -> Vec<String> {
        guide
            .split(&format!("```{kind}\n"))
            .skip(1)
            .filter_map(|block| block.split("```").next())
            .map(str::to_string)
            .collect()
    };
    // `edit` blocks change the guide's first piece, `edit-song` its second.
    let pieces = blocks("otofu");
    let (edits, song) = (blocks("edit"), blocks("edit-song"));
    assert!(edits.len() >= 3 && !song.is_empty());
    let edits = edits.iter().map(|script| (&pieces[0], script));
    for (piece, script) in edits.chain(song.iter().map(|script| (&pieces[1], script))) {
        let path = made(&dir, piece);
        let output = with_stdin(&["edit", text(&path), "-"], script);
        let said = done(&output);
        assert!(said.contains(" changed\n"), "{said}\n{script}");
        let lint = done(&otofu(&["lint", text(&path)]));
        assert!(lint.ends_with("nothing wrong\n"), "{lint}\n{script}");
    }
    std::fs::remove_dir_all(dir).ok();
}
