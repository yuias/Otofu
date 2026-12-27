//! What a script with a slip in it is told.

use otofu_model::Score;
use otofu_text::from_text;

fn built(text: &str) -> Score {
    from_text(text).unwrap_or_else(|findings| panic!("{findings:#?}\n{text}"))
}

fn said(text: &str) -> Vec<String> {
    let findings = from_text(text).expect_err(text);
    findings.iter().map(ToString::to_string).collect()
}

#[test]
fn a_tempo_of_a_number_alone_is_refused() {
    for (written, rate) in [("120", "120"), ("4=96", "96")] {
        let said = said(&format!("part P1\nbar 1 tempo={written}\nP1: C4/1\n"));
        assert_eq!(
            said,
            [format!(
                "error bad-item: bar 1 (line 2): tempo= is words, as tempo=\"Allegro\"; \
                 {rate} a minute is metronome=4:{rate}"
            )]
        );
    }
    // Words in quotes are what was meant, whatever they are.
    built("part P1\nbar 1 tempo=\"120\"\nP1: C4/1\n");
    built("part P1\nbar 1 tempo=Andante\nP1: C4/1\n");
}

#[test]
fn curly_quotes_are_refused_where_a_string_opens() {
    for (script, right) in [
        ("bar 1 tempo=“Con moto”\nP1: C4/1\n", "tempo=\"Con moto\""),
        ("bar 1 rehearsal=“A”\nP1: C4/1\n", "rehearsal=\"A\""),
        (
            "bar 1\nP1: C4/1!text“molto dolce”\n",
            "!text\"molto dolce\"",
        ),
        ("title “Rain”\nbar 1\nP1: C4/1\n", "title \"Rain\""),
        (
            "part Vc “Solo Cello” clefs=bass\nbar 1\nP1: C4/1\n",
            "part Vc \"Solo Cello\"",
        ),
        ("part Vc short=“Vc.”\nbar 1\nP1: C4/1\n", "short=\"Vc.\""),
        (
            "part Q\ngroup bracket P1-Q “Both”\nbar 1\nP1: C4/1\n",
            "\"Both\"",
        ),
    ] {
        let said = said(&format!("part P1\n{script}"));
        assert_eq!(said.len(), 1, "{script}{said:?}");
        assert!(
            said[0].contains("curly quotes") && said[0].ends_with(right),
            "{said:?}"
        );
    }
    // Within straight quotes, and in lyrics, they are letters like any other.
    built("title \"The “Rain”\"\npart P1\nbar 1\nP1: C4/1\nP1 lyrics: “Oh”\n");
}

#[test]
fn a_part_named_none_in_quotes_is_not_taken_for_none() {
    assert_eq!(
        said("part P1 \"none\"\nbar 1\nP1: C4/1\n"),
        ["error bad-item: line 1: to take a part out, write part P1 none, without quotes"]
    );
    // `show` writes the clefs after a name, so its own line is still read.
    built("part P1 \"none\" clefs=treble\nbar 1\nP1: C4/1\n");
}
