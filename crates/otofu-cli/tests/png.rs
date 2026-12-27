//! `render` writes PNG: whole pages, or the systems that hold chosen bars.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A part of whole notes, `count` bars long, that starts a new system at the
/// bars in `systems` and a new page at those in `pages`.
fn part(id: &str, count: u32, systems: &[u32], pages: &[u32]) -> String {
    let mut body = format!("<part id=\"{id}\">");
    for number in 1..=count {
        let print = if pages.contains(&number) {
            "<print new-page=\"yes\"/>"
        } else if systems.contains(&number) {
            "<print new-system=\"yes\"/>"
        } else {
            ""
        };
        let attributes = match number {
            1 => "<attributes><divisions>1</divisions></attributes>",
            _ => "",
        };
        body.push_str(&format!(
            "<measure number=\"{number}\">{print}{attributes}<note><pitch><step>C</step>\
             <octave>5</octave></pitch><duration>4</duration><type>whole</type></note></measure>"
        ));
    }
    body + "</part>"
}

/// A directory of its own for a test, holding the score it renders.
fn score(name: &str, parts: &[(&str, String)]) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("otofu-png-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the directory must be made");
    let list: String = parts
        .iter()
        .map(|(id, _)| format!("<score-part id=\"{id}\"><part-name>Flute</part-name></score-part>"))
        .collect();
    let body: String = parts.iter().map(|(_, body)| body.as_str()).collect();
    let input = dir.join("score.musicxml");
    std::fs::write(
        &input,
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><score-partwise version=\"4.0\">\
             <work><work-title>Pictures</work-title></work>\
             <part-list>{list}</part-list>{body}</score-partwise>"
        ),
    )
    .expect("the score must be written");
    (dir, input)
}

fn render(input: &Path, output: &Path, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_otofu"))
        .arg("render")
        .arg(input)
        .arg("-o")
        .arg(output)
        .args(flags)
        .output()
        .expect("the binary must run")
}

fn rendered(input: &Path, output: &Path, flags: &[&str]) -> Output {
    let out = render(input, output, flags);
    assert!(
        out.status.success(),
        "render {flags:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// The width and height the header of a PNG file states.
fn size(path: &Path) -> (u32, u32) {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "{}", path.display());
    let number = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (number(16), number(20))
}

fn have_assets() -> bool {
    let found = otofu_font::assets_dir().is_some();
    if !found {
        eprintln!("skipping: no font assets; run scripts/fetch-assets.sh");
    }
    found
}

#[test]
fn png_has_the_width_asked_for() {
    if !have_assets() {
        return;
    }
    let (dir, input) = score("width", &[("P1", part("P1", 1, &[], &[]))]);
    let narrow = dir.join("narrow.png");
    let default = dir.join("default.png");
    let out = rendered(&input, &narrow, &["--width", "400"]);
    rendered(&input, &default, &[]);

    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("{}: bar 1", narrow.display())
    );
    let (width, height) = size(&narrow);
    assert_eq!(width, 400);
    // The whole page, which stands upright.
    assert!(height > width, "{width} by {height}");
    assert_eq!(size(&default).0, 1568);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn png_of_bars_is_lower_than_its_page() {
    if !have_assets() {
        return;
    }
    let (dir, input) = score("bars", &[("P1", part("P1", 12, &[5, 9], &[]))]);
    let cut = |bars: &str| {
        let path = dir.join(format!("bars-{bars}.png"));
        rendered(&input, &path, &["--width", "400", "--bars", bars]);
        (size(&path), std::fs::read(path).unwrap())
    };
    let page = dir.join("page.png");
    rendered(&input, &page, &["--width", "400"]);

    let (one_system, pixels) = cut("5-8");
    assert_eq!(one_system.0, size(&page).0);
    assert!(one_system.1 < size(&page).1 / 2, "{one_system:?}");
    // Whole systems: any bar of one gives it, and its neighbour another.
    assert_eq!(cut("6").1, pixels);
    assert_ne!(cut("4").1, pixels);
    let (two_systems, _) = cut("8-9");
    assert!(two_systems.1 > one_system.1, "{two_systems:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A part on its own gathers its rests, so the bar asked for has no measure of
/// its own on the page.
#[test]
fn png_of_a_bar_inside_a_gathered_rest() {
    if !have_assets() {
        return;
    }
    let resting = part("P2", 8, &[], &[]).replace(
        "<pitch><step>C</step><octave>5</octave></pitch>",
        "<rest measure=\"yes\"/>",
    );
    let (dir, input) = score(
        "gathered",
        &[("P1", part("P1", 8, &[], &[])), ("P2", resting)],
    );
    let cut = dir.join("cut.png");
    rendered(
        &input,
        &cut,
        &["--width", "400", "--part", "P2", "--bars", "6"],
    );
    assert_eq!(size(&cut).0, 400);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn png_of_bars_over_two_pages_is_two_files() {
    if !have_assets() {
        return;
    }
    let (dir, input) = score("pages", &[("P1", part("P1", 12, &[], &[5, 9]))]);
    let output = dir.join("cut.png");
    let out = rendered(&input, &output, &["--width", "400", "--bars", "8-9"]);

    // Named by the page they are cut from.
    let files = [dir.join("cut-2.png"), dir.join("cut-3.png")];
    let printed: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    // The bars are those of the whole systems.
    assert_eq!(
        printed,
        [
            format!("{}: bars 5 to 8", files[0].display()),
            format!("{}: bars 9 to 12", files[1].display()),
        ]
    );
    for path in &files {
        assert_eq!(size(path).0, 400);
    }
    assert!(!output.exists() && !dir.join("cut-1.png").exists());

    let bare = dir.join("bare");
    rendered(
        &input,
        &bare,
        &["--format", "png", "--width", "400", "--bars", "8-9"],
    );
    assert_eq!(size(&dir.join("bare-2.png")).0, 400);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn png_page_out_of_range_is_refused() {
    if !have_assets() {
        return;
    }
    let (dir, input) = score("page", &[("P1", part("P1", 8, &[], &[5]))]);
    let output = dir.join("page.png");

    let out = render(&input, &output, &["--page", "3"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("there is no page 3; the score has 2 page(s)"),
        "{stderr}"
    );
    assert!(!output.exists());

    // One page asked for is written under the name given.
    let all = dir.join("all.png");
    rendered(&input, &all, &["--width", "400"]);
    rendered(&input, &output, &["--width", "400", "--page", "2"]);
    assert_eq!(
        std::fs::read(&output).unwrap(),
        std::fs::read(dir.join("all-2.png")).unwrap()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn png_of_a_bar_that_is_not_there_is_refused() {
    if !have_assets() {
        return;
    }
    let (dir, input) = score("unknown", &[("P1", part("P1", 2, &[], &[]))]);
    let output = dir.join("cut.png");
    let out = render(&input, &output, &["--bars", "40"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        "error bar-unknown: there is no bar 40; the last is 2"
    );
    assert!(!output.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn pdf_refuses_bars() {
    if !have_assets() {
        return;
    }
    let (dir, input) = score("refused", &[("P1", part("P1", 2, &[], &[]))]);
    for (name, flag, value) in [
        ("x.pdf", "--bars", "1"),
        ("x.svg", "--width", "400"),
        ("x.pdf", "--page", "1"),
    ] {
        let output = dir.join(name);
        let out = render(&input, &output, &[flag, value]);
        assert!(!out.status.success(), "{name} took {flag}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(&format!("{flag} is for PNG output only")),
            "{stderr}"
        );
        assert!(!output.exists());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn png_without_a_text_font_says_words_are_missing() {
    let Some(assets) = otofu_font::assets_dir() else {
        eprintln!("skipping: no font assets; run scripts/fetch-assets.sh");
        return;
    };
    let (dir, input) = score("textless", &[("P1", part("P1", 2, &[], &[]))]);
    let music_only = dir.join("fonts");
    std::fs::create_dir(&music_only).unwrap();
    for file in ["Bravura.otf", "bravura_metadata.json", "glyphnames.json"] {
        std::fs::copy(assets.join(file), music_only.join(file)).unwrap();
    }
    let output = dir.join("page.png");
    let out = rendered(
        &input,
        &output,
        &["--width", "400", "--assets", music_only.to_str().unwrap()],
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no text font found"), "{stderr}");
    assert_eq!(size(&output).0, 400);
    let _ = std::fs::remove_dir_all(dir);
}
