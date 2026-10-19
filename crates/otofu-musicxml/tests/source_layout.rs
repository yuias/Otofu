//! Tests for the page size, margins and staff space the importer reads from
//! `<defaults>`.

use otofu_musicxml::{SourceLayout, parse_score, parse_score_with_layout};

/// A minimal score-partwise document with one part-list, one part and one
/// note, with `<defaults>` set to `defaults` (or omitted, when empty).
fn score_with_defaults(defaults: &str) -> String {
    format!(
        r#"<score-partwise version="4.0">
  {defaults}
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>1</divisions></attributes>
    <note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration></note>
  </measure></part>
</score-partwise>"#
    )
}

fn scaling(millimeters: &str, tenths: &str) -> String {
    format!("<scaling><millimeters>{millimeters}</millimeters><tenths>{tenths}</tenths></scaling>")
}

fn page_layout(height: &str, width: &str, margins: &str) -> String {
    format!(
        "<page-layout><page-height>{height}</page-height><page-width>{width}</page-width>{margins}</page-layout>"
    )
}

fn margins(kind: Option<&str>, left: &str, right: &str, top: &str, bottom: &str) -> String {
    let attribute = kind
        .map(|kind| format!(r#" type="{kind}""#))
        .unwrap_or_default();
    format!(
        "<page-margins{attribute}><left-margin>{left}</left-margin><right-margin>{right}</right-margin>\
         <top-margin>{top}</top-margin><bottom-margin>{bottom}</bottom-margin></page-margins>"
    )
}

fn layout_of(xml: &str) -> SourceLayout {
    parse_score_with_layout(xml)
        .expect("the fixture should be readable")
        .layout
}

#[test]
fn defaults_letter_page() {
    let defaults = format!(
        "<defaults>{}{}</defaults>",
        scaling("6.35", "40"),
        page_layout(
            "1760",
            "1360",
            &margins(Some("both"), "80", "80", "80", "80")
        )
    );
    let layout = layout_of(&score_with_defaults(&defaults));

    let staff_space_mm = layout.staff_space_mm.expect("a staff space in range");
    assert!((staff_space_mm - 1.5875).abs() < 0.001);

    let page = layout.page.expect("a valid page");
    assert!((page.width_mm - 215.9).abs() < 0.01);
    assert!((page.height_mm - 279.4).abs() < 0.01);

    let margins = layout.margins.expect("valid, unanimous margins");
    for value in [margins.left, margins.right, margins.top, margins.bottom] {
        assert!((value - 12.7).abs() < 0.01);
    }
}

#[test]
fn no_defaults_is_empty() {
    let layout = layout_of(&score_with_defaults(""));
    assert_eq!(layout, SourceLayout::default());
}

#[test]
fn odd_margins_when_no_both() {
    let defaults = format!(
        "<defaults>{}{}</defaults>",
        scaling("6.35", "40"),
        page_layout(
            "1760",
            "1360",
            &format!(
                "{}{}",
                margins(Some("even"), "100", "100", "100", "100"),
                margins(Some("odd"), "80", "80", "80", "80")
            )
        )
    );
    let layout = layout_of(&score_with_defaults(&defaults));

    let margins = layout.margins.expect("the odd margins should be read");
    for value in [margins.left, margins.right, margins.top, margins.bottom] {
        assert!(
            (value - 12.7).abs() < 0.01,
            "expected the odd margins, got {value}"
        );
    }
}

#[test]
fn bad_scaling_drops_everything() {
    let defaults = format!(
        "<defaults>{}{}</defaults>",
        scaling("6.35", "0"),
        page_layout(
            "1760",
            "1360",
            &margins(Some("both"), "80", "80", "80", "80")
        )
    );
    let layout = layout_of(&score_with_defaults(&defaults));
    assert_eq!(layout, SourceLayout::default());
}

#[test]
fn margins_wider_than_page_dropped() {
    let defaults = format!(
        "<defaults>{}{}</defaults>",
        scaling("6.35", "40"),
        page_layout(
            "1760",
            "1360",
            &margins(Some("both"), "700", "700", "80", "80")
        )
    );
    let layout = layout_of(&score_with_defaults(&defaults));
    assert!(layout.page.is_some(), "the page itself is still usable");
    assert_eq!(layout.margins, None);
}

#[test]
fn staff_space_out_of_range_dropped() {
    // millimeters == tenths gives a 10 mm staff space, outside the accepted
    // range, but the page is unaffected by the staff space check.
    let defaults = format!(
        "<defaults>{}{}</defaults>",
        scaling("40", "40"),
        page_layout(
            "1760",
            "1360",
            &margins(Some("both"), "80", "80", "80", "80")
        )
    );
    let layout = layout_of(&score_with_defaults(&defaults));
    assert_eq!(layout.staff_space_mm, None);
    assert!(
        layout.page.is_some(),
        "the page is read independently of the staff space"
    );
}

#[test]
fn a_new_system_mark_sets_system_breaks() {
    let xml = "<score-partwise>\
        <part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part></part-list>\
        <part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure><measure number=\"2\">\
        <print new-system=\"yes\"/>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let layout = layout_of(xml);
    assert!(layout.system_breaks);
}

#[test]
fn no_new_system_mark_leaves_system_breaks_false() {
    let xml = "<score-partwise>\
        <part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part></part-list>\
        <part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure><measure number=\"2\">\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let layout = layout_of(xml);
    assert!(!layout.system_breaks);
}

#[test]
fn with_layout_score_matches() {
    let defaults = format!(
        "<defaults>{}{}</defaults>",
        scaling("6.35", "40"),
        page_layout(
            "1760",
            "1360",
            &margins(Some("both"), "80", "80", "80", "80")
        )
    );
    let xml = score_with_defaults(&defaults);
    let imported = parse_score_with_layout(&xml).expect("the fixture should be readable");
    let plain = parse_score(&xml).expect("the fixture should be readable");
    assert_eq!(format!("{:?}", imported.score), format!("{plain:?}"));
}

#[test]
fn the_lyric_size_is_read_in_points_without_a_scale() {
    let layout = layout_of(&score_with_defaults(
        r#"<defaults><lyric-font font-family="Times New Roman" font-size="10.25"/></defaults>"#,
    ));
    assert_eq!(layout.lyric_size_pt, Some(10.25));
    assert_eq!(layout.staff_space_mm, None);
}

#[test]
fn a_keyword_lyric_size_is_left_unset() {
    let layout = layout_of(&score_with_defaults(
        r#"<defaults><lyric-font font-size="medium"/></defaults>"#,
    ));
    assert_eq!(layout.lyric_size_pt, None);
}
