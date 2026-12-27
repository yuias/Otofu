//! `show` prints a readable score as text, a few bars at a time.

use std::process::{Command, Output};

fn otofu(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args(args)
        .output()
        .expect("otofu runs")
}

#[test]
fn show_stops_after_32_bars_and_says_so() {
    let path = std::env::temp_dir().join(format!("otofu-show-{}.otofu", std::process::id()));
    let file = path.to_str().expect("a printable path");
    assert!(
        otofu(&["new", "-o", file, "--measures", "40"])
            .status
            .success()
    );

    let text = |args: &[&str]| {
        let output = otofu(&[&["show", file], args].concat());
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).expect("text")
    };
    let first = text(&[]);
    assert!(first.contains("\nbar 32\n"), "{first}");
    assert!(!first.contains("\nbar 33"), "{first}");
    assert!(
        first.ends_with("% bars 1-32 of 40; go on with --bars 33-\n"),
        "{first}"
    );

    let rest = text(&["--bars", "33-"]);
    assert!(
        rest.contains("% in force: key=C time=4/4 P1.1=treble P1.2=bass\nbar 33\n"),
        "{rest}"
    );
    assert!(rest.contains("\nbar 40 line=final\n"), "{rest}");
    assert!(!rest.contains("go on"), "{rest}");
    assert!(!text(&["--bars", "all"]).contains("go on"));

    let unknown = otofu(&["show", file, "--part", "P9"]);
    let error = String::from_utf8_lossy(&unknown.stderr);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(error.contains("there is no part P9"), "{error}");

    std::fs::remove_file(path).ok();
}
