//! The lyric family a MusicXML file names is looked up in the asset directory
//! and, where it is there, the lyrics are measured in it.

use std::path::PathBuf;
use std::process::{Command, Output};

use otofu_font::TextFont;

/// A bar of eighth notes, each under a syllable far wider than the note, so
/// that the lyrics rather than the notes decide how wide the bar is.
fn score(defaults: &str) -> String {
    let notes: String = ["Wandering", "Wonderful", "Shimmering", "Whispering"]
        .iter()
        .cycle()
        .take(8)
        .map(|syllable| {
            format!(
                "<note><pitch><step>C</step><octave>5</octave></pitch><duration>1</duration>\
                 <voice>1</voice><type>eighth</type>\
                 <lyric number=\"1\"><syllabic>single</syllabic><text>{syllable}</text></lyric>\
                 </note>"
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <work><work-title>Lyric font</work-title></work>
  {defaults}
  <part-list><score-part id="P1"><part-name>Voice</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes>
        <divisions>2</divisions>
        <time><beats>4</beats><beat-type>4</beat-type></time>
        <clef><sign>G</sign><line>2</line></clef>
      </attributes>
      {notes}
    </measure>
  </part>
</score-partwise>
"#
    )
}

fn write_score(name: &str, defaults: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "otofu-lyric-font-{}-{name}.musicxml",
        std::process::id()
    ));
    std::fs::write(&path, score(defaults)).expect("the score must be written");
    path
}

fn widths(path: &PathBuf, extra: &[&str]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .arg("inspect")
        .arg(path)
        .arg("--widths")
        .args(extra)
        .output()
        .expect("the binary must run");
    assert!(
        output.status.success(),
        "inspect --widths failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn inspect_widths_measures_lyrics_in_a_held_lyric_family() {
    let Some(assets) = otofu_font::assets_dir() else {
        eprintln!("skipping: no font assets; run scripts/fetch-assets.sh");
        return;
    };
    let Ok(grotesk) = TextFont::load(&assets.join("OverusedGrotesk-Roman.otf")) else {
        eprintln!("skipping: no Overused Grotesk in the assets");
        return;
    };
    let grotesk = grotesk.family().to_owned();

    let plain = write_score("plain", "");
    let held = write_score(
        "held",
        &format!(r#"<defaults><lyric-font font-family="{grotesk}"/></defaults>"#),
    );
    let absent = write_score(
        "absent",
        r#"<defaults><lyric-font font-family="No Such Family"/></defaults>"#,
    );

    let baseline = widths(&plain, &[]);
    let missing = widths(&absent, &[]);
    assert_eq!(missing.stdout, baseline.stdout);
    assert!(
        missing.stderr.is_empty(),
        "a missing lyric family must be skipped silently: {}",
        String::from_utf8_lossy(&missing.stderr)
    );

    let measured = widths(&held, &[]);
    assert_ne!(
        measured.stdout, baseline.stdout,
        "the lyrics should be measured in {grotesk}"
    );

    let ignored = widths(&held, &["--no-source-layout"]);
    assert_eq!(ignored.stdout, baseline.stdout);

    for path in [plain, held, absent] {
        let _ = std::fs::remove_file(path);
    }
}
