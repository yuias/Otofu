//! `new --from` writes a document from a script, and `guide` says how one is
//! written.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn otofu(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args(args)
        .output()
        .expect("otofu runs")
}

/// A path of this test run's own.
fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("otofu-new-{}-{name}", std::process::id()))
}

fn new_from_stdin(script: &str, out: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args(["new", "-o", out, "--from", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("otofu runs");
    std::io::Write::write_all(&mut child.stdin.take().expect("piped"), script.as_bytes())
        .expect("the script is read");
    child.wait_with_output().expect("otofu ends")
}

#[test]
fn guide_examples_all_build() {
    let guide = otofu(&["guide"]);
    assert!(guide.status.success());
    let guide = String::from_utf8(guide.stdout).expect("text");

    // Every block says what it is, so that no script goes unbuilt.
    let mut blocks = guide.split("```");
    blocks.next();
    let mut scripts = Vec::new();
    let mut outputs = Vec::new();
    while let Some(block) = blocks.next() {
        let (kind, body) = block.split_once('\n').expect("a block has lines");
        match kind {
            "otofu" => scripts.push(body),
            "text" => outputs.push(body),
            // Carried out by the tests of `edit`.
            "edit" | "edit-song" => {}
            other => panic!("a block of the kind {other:?}"),
        }
        blocks.next();
    }
    assert!(scripts.len() >= 3, "{} scripts", scripts.len());

    // The error shown is one the program gives, and what it advises builds.
    let wrong = format!(
        "part P1 clefs=treble,bass\nbar 1 time=3/4\nbar 2\nbar 3\nbar 4\n{}bar 5\n\
         P1.1: C5/4 D5/8 B4 A4\n",
        "%\n".repeat(7)
    );
    let unwritten = scratch("shown.otofu");
    let error = new_from_stdin(&wrong, unwritten.to_str().expect("a printable path")).stderr;
    let error = String::from_utf8(error).expect("text");
    assert_eq!(outputs.len(), 1);
    assert!(error.starts_with(outputs[0]), "{error}");
    assert!(guide.contains("the last is written `A4/4`"));
    let put_right = wrong.replace("B4 A4\n", "B4 A4/4\n");

    let path = scratch("guide.otofu");
    let file = path.to_str().expect("a printable path");
    for script in scripts.into_iter().chain([put_right.as_str()]) {
        let output = new_from_stdin(script, file);
        assert!(
            output.status.success(),
            "{}\n{script}",
            String::from_utf8_lossy(&output.stderr)
        );
        // Sound enough to open, and nothing `lint` would name.
        let lint = otofu(&["lint", file]);
        let said = String::from_utf8_lossy(&lint.stdout);
        assert!(said.ends_with("nothing wrong\n"), "{said}\n{script}");
    }
    std::fs::remove_file(path).ok();
}

#[test]
fn new_from_a_wrong_script_writes_nothing() {
    let path = scratch("wrong.otofu");
    let file = path.to_str().expect("a printable path");
    // As an editor on Windows writes it.
    let script = "part P1\r\nbar 1 key=G time=3/4\r\nP1: D5/4 H4 G4\r\nbar 2\r\nP1: D5/4 D5\r\n";
    let output = new_from_stdin(script, file);
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(
        error.contains("bar 1 P1 (line 3), beat 2: \"H4\" is not a note")
            && error.contains("\n  P1: D5/4 H4 G4\n")
            && error.contains("bar 2 P1.1 (line 5): 2 beats written, 3 needed")
            && error.contains("2 error(s), nothing written"),
        "{error}"
    );
    assert!(!path.exists());

    let many = format!("part P1\nbar 1\n{}", "bar 1\nP2: C4/1\n".repeat(30));
    let error = String::from_utf8(new_from_stdin(&many, file).stderr).expect("text");
    assert_eq!(error.matches("error part-unknown").count(), 20, "{error}");
    assert!(error.contains("... and 10 more\n"), "{error}");
    assert!(!path.exists());
}

#[test]
fn new_from_a_file_takes_no_flags_of_an_empty_score() {
    let script = scratch("script.txt");
    let path = scratch("file.otofu");
    let (from, file) = (
        script.to_str().expect("a printable path"),
        path.to_str().expect("a printable path"),
    );
    std::fs::write(&script, "part P1\nbar 1\nP1: C4/1\n").expect("a script");
    for flag in [
        ["--instrument", "bass"],
        ["--fifths", "1"],
        ["--time", "3/4"],
        ["--measures", "2"],
    ] {
        let output = otofu(&["new", "-o", file, "--from", from, flag[0], flag[1]]);
        assert_eq!(output.status.code(), Some(2), "{flag:?}");
    }
    let output = otofu(&["new", "-o", file, "--from", from]);
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).ends_with("(1 measures)\n"));
    std::fs::remove_file(script).ok();
    std::fs::remove_file(path).ok();
}

#[test]
fn new_writes_only_an_otofu_name() {
    let script = scratch("name.txt");
    std::fs::write(&script, "part P1\nbar 1\nP1: C4/1\n").expect("a script");
    let from = script.to_str().expect("a printable path");
    for name in ["out.pdf", "out.musicxml", "out"] {
        let path = scratch(name);
        let file = path.to_str().expect("a printable path");
        for args in [
            vec!["new", "-o", file, "--from", from],
            vec!["new", "-o", file],
        ] {
            let output = otofu(&args);
            let said = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(1), "{args:?}: {said}");
            assert!(said.contains(".otofu"), "{said}");
            assert!(!path.exists(), "{args:?}");
        }
    }
    std::fs::remove_file(script).ok();
}

#[test]
fn new_says_the_cause_first() {
    let path = scratch("cause.otofu");
    let file = path.to_str().expect("a printable path");
    // A tie that the missing bar leaves open, on a line above what is wrong.
    let script = "part P1\nbar 1\nP1: C4/1~\nbar 3\nP1: D4/1\n";
    let error = String::from_utf8(new_from_stdin(script, file).stderr).expect("text");
    assert!(error.starts_with("error bar-order: line 4: "), "{error}");
    let script = "part P1\nbar 1\nP1: C4/1~\nQ: C4/1\n";
    let error = String::from_utf8(new_from_stdin(script, file).stderr).expect("text");
    assert!(error.starts_with("error part-unknown: line 4: "), "{error}");
}

#[test]
fn every_listed_instrument_can_be_written() {
    let listed = otofu(&["instruments"]);
    assert!(listed.status.success());
    let listed = String::from_utf8(listed.stdout).expect("text");
    let items: Vec<&str> = listed
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("instrument="))
        .filter_map(|line| line.strip_prefix('"')?.split_once('"'))
        .map(|(name, _)| name)
        .collect();
    assert!(items.contains(&"Clarinet in Bb"), "{listed}");
    let mut script: String = items
        .iter()
        .enumerate()
        .map(|(at, name)| format!("part P{at} instrument=\"{name}\"\n"))
        .collect();
    script.push_str("bar 1\n");
    let path = scratch("listed.otofu");
    let output = new_from_stdin(&script, path.to_str().expect("a printable path"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::remove_file(path).ok();
}
