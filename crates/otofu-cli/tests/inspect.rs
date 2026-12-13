//! `inspect --widths` reports Otofu's own widths, measure by measure and
//! system by system, for comparison against another program's.

use std::process::Command;

/// Needs the music font assets, since `--widths` engraves the score to
/// measure it; skipped rather than failed where they are not fetched, the
/// same as the engrave crate's own font-backed tests.
#[test]
fn widths_prints_one_line_per_measure() {
    if otofu_font::assets_dir().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }

    let output = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "inspect",
            "../otofu-musicxml/tests/fixtures/octave_shift.musicxml",
            "--widths",
        ])
        .output()
        .expect("the binary must run");
    assert!(
        output.status.success(),
        "inspect --widths failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let text = String::from_utf8(output.stdout).expect("stdout must be utf8");
    let measure_lines = text
        .lines()
        .filter(|line| line.starts_with("measure "))
        .count();
    assert_eq!(
        measure_lines, 8,
        "expected one `measure` line per measure of the fixture:\n{text}"
    );
    assert!(
        text.lines().any(|line| line.starts_with("system")),
        "expected at least one `system` line:\n{text}"
    );
}

/// Needs the music font assets, since `--overlaps` engraves the score.
#[test]
fn overlaps_prints_a_summary_line() {
    if otofu_font::assets_dir().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }

    let output = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "inspect",
            "../otofu-musicxml/tests/fixtures/octave_shift.musicxml",
            "--overlaps",
        ])
        .output()
        .expect("the binary must run");
    assert!(
        output.status.success(),
        "inspect --overlaps failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let text = String::from_utf8(output.stdout).expect("stdout must be utf8");
    let summaries = text
        .lines()
        .filter(|line| line.starts_with("summary\trow "))
        .count();
    assert_eq!(summaries, 1, "expected one `summary` line:\n{text}");
}

/// Needs the music font assets, since `--overlaps` engraves the score.
#[test]
fn overlaps_finds_no_row_overlap_in_the_direction_fixture() {
    if otofu_font::assets_dir().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }

    let output = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "inspect",
            "../otofu-musicxml/tests/fixtures/direction_overlaps.musicxml",
            "--overlaps",
        ])
        .output()
        .expect("the binary must run");
    assert!(
        output.status.success(),
        "inspect --overlaps failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let text = String::from_utf8(output.stdout).expect("stdout must be utf8");
    assert!(
        text.lines()
            .any(|line| line.starts_with("summary\trow 0\tbeyond 0")),
        "expected no row or beyond finding:\n{text}"
    );
}

/// Needs the music font assets, since `--overlaps` engraves the score.
#[test]
fn overlaps_finds_nothing_in_the_remaining_overlaps_fixture() {
    if otofu_font::assets_dir().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }

    let output = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "inspect",
            "../otofu-musicxml/tests/fixtures/remaining_overlaps.musicxml",
            "--overlaps",
        ])
        .output()
        .expect("the binary must run");
    assert!(
        output.status.success(),
        "inspect --overlaps failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let text = String::from_utf8(output.stdout).expect("stdout must be utf8");
    assert_eq!(
        text.trim_end(),
        "summary\trow 0\tbeyond 0\tother 0",
        "expected no finding at all:\n{text}"
    );
}

/// Needs the music font assets, since `--overlaps` engraves the score.
#[test]
fn overlaps_finds_nothing_where_sign_pedals_stand_over_an_octave_line() {
    if otofu_font::assets_dir().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }

    let output = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "inspect",
            "../otofu-musicxml/tests/fixtures/octave_line_over_sign_pedals.musicxml",
            "--overlaps",
        ])
        .output()
        .expect("the binary must run");
    assert!(
        output.status.success(),
        "inspect --overlaps failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let text = String::from_utf8(output.stdout).expect("stdout must be utf8");
    assert_eq!(
        text.trim_end(),
        "summary\trow 0\tbeyond 0\tother 0",
        "expected no finding at all:\n{text}"
    );
}
