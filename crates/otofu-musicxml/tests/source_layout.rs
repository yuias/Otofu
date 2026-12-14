//! Tests for the page size, margins, staff space and lyric size the importer
//! reads from `<defaults>`, and the staff and system distances it reads from
//! there and from each system's `<print>`.

use otofu_format::{SourceDistances, SourceLayout, SourceLineWidths, SourceMeasureNumbers};
use otofu_musicxml::{parse_score, parse_score_with_layout};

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

/// A letter page at 6.35 mm per 40 tenths, with `pairs` as its page margins.
fn layout_with_page_margins(pairs: &[String]) -> SourceLayout {
    let defaults = format!(
        "<defaults>{}{}</defaults>",
        scaling("6.35", "40"),
        page_layout("1760", "1360", &pairs.concat())
    );
    layout_of(&score_with_defaults(&defaults))
}

#[test]
fn mirrored_margins_are_read() {
    let layout = layout_with_page_margins(&[
        margins(Some("even"), "141", "115", "80", "80"),
        margins(Some("odd"), "177", "79", "80", "80"),
    ]);

    let mm = |tenths: f32| tenths * 6.35 / 40.0;
    let odd = layout.margins.expect("the odd margins stay the margins");
    assert!((odd.left - mm(177.0)).abs() < 0.01);
    assert!((odd.right - mm(79.0)).abs() < 0.01);
    let even = layout.even_margins.expect("the even margins are mirrored");
    assert!((even.left - mm(141.0)).abs() < 0.01);
    assert!((even.right - mm(115.0)).abs() < 0.01);
    assert!((even.top - odd.top).abs() < 0.01);
    assert!((even.bottom - odd.bottom).abs() < 0.01);
}

#[test]
fn mirrored_margins_of_another_line_width_are_dropped() {
    // Even pages whose left and right margins sum to more than the odd ones'
    // set their lines at another width, which one line width cannot follow.
    let wider_sum = layout_with_page_margins(&[
        margins(Some("even"), "141", "130", "80", "80"),
        margins(Some("odd"), "177", "79", "80", "80"),
    ]);
    assert!(wider_sum.margins.is_some());
    assert_eq!(wider_sum.even_margins, None);

    // So do ones with another top margin.
    let other_top = layout_with_page_margins(&[
        margins(Some("even"), "141", "115", "100", "80"),
        margins(Some("odd"), "177", "79", "80", "80"),
    ]);
    assert_eq!(other_top.even_margins, None);
}

#[test]
fn both_side_margins_have_no_mirrored_margins() {
    let layout = layout_with_page_margins(&[
        margins(Some("both"), "80", "80", "80", "80"),
        margins(Some("even"), "141", "115", "80", "80"),
        margins(Some("odd"), "177", "79", "80", "80"),
    ]);
    assert!(layout.margins.is_some());
    assert_eq!(layout.even_margins, None);

    // Odd pages alone mirror nothing either.
    let odd_only = layout_with_page_margins(&[margins(Some("odd"), "177", "79", "80", "80")]);
    assert_eq!(odd_only.even_margins, None);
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

fn lyric_family_of(font_family: &str) -> Option<String> {
    layout_of(&score_with_defaults(&format!(
        r#"<defaults><lyric-font font-family="{font_family}"/></defaults>"#
    )))
    .lyric_family
}

#[test]
fn the_lyric_font_family_is_read() {
    assert_eq!(
        lyric_family_of("Times New Roman").as_deref(),
        Some("Times New Roman")
    );
    // Read without a `<scaling>`, like the size.
    let layout = layout_of(&score_with_defaults(
        r#"<defaults><lyric-font font-family="Times New Roman" font-size="10"/></defaults>"#,
    ));
    assert_eq!(layout.lyric_family.as_deref(), Some("Times New Roman"));
    assert_eq!(layout.staff_space_mm, None);
}

#[test]
fn the_first_specific_family_of_a_list_is_read() {
    assert_eq!(
        lyric_family_of("'Book Antiqua', serif").as_deref(),
        Some("Book Antiqua")
    );
    assert_eq!(
        lyric_family_of("serif, Times New Roman").as_deref(),
        Some("Times New Roman")
    );
    assert_eq!(
        lyric_family_of("&quot;Book Antiqua&quot; , Palatino").as_deref(),
        Some("Book Antiqua")
    );
}

#[test]
fn a_generic_or_missing_lyric_family_is_left_unset() {
    assert_eq!(lyric_family_of("serif"), None);
    assert_eq!(lyric_family_of("Serif, SANS-SERIF"), None);
    assert_eq!(lyric_family_of(""), None);
    let no_attribute = layout_of(&score_with_defaults(
        r#"<defaults><lyric-font font-size="10"/></defaults>"#,
    ));
    assert_eq!(no_attribute.lyric_family, None);
}

/// A two-part score, the second part a grand staff, with `<defaults>` set to
/// `defaults` and each system's opening `<print>` (one per entry of
/// `prints`, in both parts) holding the given inner XML. The first part's
/// `<print>` gets `first`, the second part's `second`.
fn two_parts_with_prints(defaults: &str, prints: &[(&str, &str)]) -> String {
    let measures = |part: usize| {
        prints
            .iter()
            .enumerate()
            .map(|(index, print)| {
                let inner = if part == 0 { print.0 } else { print.1 };
                let attributes = if index == 0 {
                    let staves = if part == 1 { "<staves>2</staves>" } else { "" };
                    format!("<attributes><divisions>1</divisions>{staves}</attributes>")
                } else {
                    String::new()
                };
                format!(
                    r#"<measure number="{}"><print new-system="yes">{inner}</print>{attributes}
    <note><rest/><duration>4</duration></note></measure>"#,
                    index + 1
                )
            })
            .collect::<String>()
    };
    format!(
        r#"<score-partwise version="4.0">
  {defaults}
  <part-list>
    <score-part id="P1"><part-name>Voice</part-name></score-part>
    <score-part id="P2"><part-name>Piano</part-name></score-part>
  </part-list>
  <part id="P1">{}</part>
  <part id="P2">{}</part>
</score-partwise>"#,
        measures(0),
        measures(1)
    )
}

fn system_distance(tenths: u32) -> String {
    format!("<system-layout><system-distance>{tenths}</system-distance></system-layout>")
}

fn staff_distance(number: u32, tenths: u32) -> String {
    format!(
        r#"<staff-layout number="{number}"><staff-distance>{tenths}</staff-distance></staff-layout>"#
    )
}

#[test]
fn distances_are_the_median_of_the_systems_prints() {
    let prints: Vec<(String, String)> = [(100, 48, 65), (90, 48, 65), (100, 70, 80)]
        .into_iter()
        .map(|(system, staff, part)| {
            (
                system_distance(system),
                format!("{}{}", staff_distance(1, part), staff_distance(2, staff)),
            )
        })
        .collect();
    let prints: Vec<(&str, &str)> = prints
        .iter()
        .map(|(first, second)| (first.as_str(), second.as_str()))
        .collect();
    let layout = layout_of(&two_parts_with_prints("", &prints));
    assert_eq!(
        layout.distances,
        SourceDistances {
            system: Some(10.0),
            staff: Some(4.8),
            part: Some(6.5),
            top_system: None,
        }
    );
}

#[test]
fn a_system_distance_any_part_states_is_counted_once() {
    // Only the second part restates the system distance, as some exporters
    // write it; the first part's print says nothing about it.
    let second = system_distance(159);
    let layout = layout_of(&two_parts_with_prints("", &[("", &second)]));
    assert_eq!(layout.distances.system, Some(15.9));
}

#[test]
fn defaults_stand_in_where_no_print_gives_a_distance() {
    let defaults = "<defaults>        <system-layout><system-distance>127</system-distance></system-layout>        <staff-layout><staff-distance>80</staff-distance></staff-layout>        </defaults>";
    let layout = layout_of(&two_parts_with_prints(defaults, &[("", "")]));
    assert_eq!(
        layout.distances,
        SourceDistances {
            system: Some(12.7),
            staff: Some(8.0),
            part: Some(8.0),
            top_system: None,
        }
    );
    // Read without a `<scaling>`: distances are in tenths of a staff space
    // already, so nothing else in the record is needed to use them.
    assert_eq!(layout.staff_space_mm, None);
}

/// One part of three measures, each opening with the `<print>` attributes and
/// inner XML given.
fn score_with_prints(defaults: &str, prints: [(&str, &str); 3]) -> String {
    let measures: String = prints
        .iter()
        .enumerate()
        .map(|(index, (attributes, inner))| {
            let setup = if index == 0 {
                "<attributes><divisions>1</divisions></attributes>"
            } else {
                ""
            };
            format!(
                r#"<measure number="{}"><print {attributes}>{inner}</print>{setup}
    <note><rest/><duration>4</duration></note></measure>"#,
                index + 1
            )
        })
        .collect();
    format!(
        r#"<score-partwise version="4.0">
  {defaults}
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1">{measures}</part>
</score-partwise>"#
    )
}

fn top_system_distance(tenths: &str) -> String {
    format!("<system-layout><top-system-distance>{tenths}</top-system-distance></system-layout>")
}

#[test]
fn a_later_pages_top_system_distance_is_read_but_not_the_first_prints() {
    // The first measure's print is the distance under page one's title.
    let xml = score_with_prints(
        "",
        [
            ("", &top_system_distance("240")),
            ("new-system=\"yes\"", &top_system_distance("90")),
            ("new-page=\"yes\"", &top_system_distance("70.00")),
        ],
    );
    assert_eq!(layout_of(&xml).distances.top_system, Some(7.0));
}

#[test]
fn the_defaults_top_system_distance_wins_over_a_later_pages() {
    let defaults = format!("<defaults>{}</defaults>", top_system_distance("55"));
    let xml = score_with_prints(
        &defaults,
        [
            ("", ""),
            ("", ""),
            ("new-page=\"yes\"", &top_system_distance("70")),
        ],
    );
    assert_eq!(layout_of(&xml).distances.top_system, Some(5.5));
}

#[test]
fn an_unusable_top_system_distance_is_left_unset() {
    let xml = score_with_prints(
        "",
        [
            ("", ""),
            ("", ""),
            ("new-page=\"yes\"", &top_system_distance("-3")),
        ],
    );
    assert_eq!(layout_of(&xml).distances.top_system, None);
}

#[test]
fn an_unusable_distance_is_left_unset() {
    let defaults = "<defaults>        <system-layout><system-distance>-40</system-distance></system-layout>        <staff-layout><staff-distance>wide</staff-distance></staff-layout>        </defaults>";
    let layout = layout_of(&two_parts_with_prints(defaults, &[("", "")]));
    assert_eq!(layout.distances, SourceDistances::default());
}

fn system_margins(left_tenths: u32) -> String {
    format!(
        "<system-layout><system-margins><left-margin>{left_tenths}</left-margin>         <right-margin>0</right-margin></system-margins></system-layout>"
    )
}

#[test]
fn the_first_system_margin_is_read_from_the_first_measure() {
    let defaults = format!("<defaults>{}</defaults>", system_margins(0));
    let second = system_margins(120);
    let layout = layout_of(&two_parts_with_prints(&defaults, &[("", &second)]));
    assert_eq!(layout.first_system_indent, Some(12.0));
}

#[test]
fn the_first_system_margin_falls_back_to_the_defaults() {
    let defaults = format!("<defaults>{}</defaults>", system_margins(30));
    let layout = layout_of(&two_parts_with_prints(&defaults, &[("", "")]));
    assert_eq!(layout.first_system_indent, Some(3.0));
}

#[test]
fn a_later_measures_margin_is_not_the_first_systems() {
    let defaults = format!("<defaults>{}</defaults>", system_margins(30));
    let later = system_margins(150);
    let layout = layout_of(&two_parts_with_prints(
        &defaults,
        &[("", ""), (&later, &later)],
    ));
    assert_eq!(layout.first_system_indent, Some(3.0));
}

#[test]
fn no_system_margins_leave_the_first_indent_unset() {
    let layout = layout_of(&two_parts_with_prints("", &[("", "")]));
    assert_eq!(layout.first_system_indent, None);
    let layout = layout_of(&score_with_defaults(&format!(
        "<defaults>{}</defaults>",
        scaling("6.35", "40")
    )));
    assert_eq!(layout.first_system_indent, None);
}

#[test]
fn the_first_system_margin_needs_no_scale() {
    let layout = layout_of(&score_with_defaults(&format!(
        "<defaults>{}</defaults>",
        system_margins(0)
    )));
    assert_eq!(layout.first_system_indent, Some(0.0));
    assert_eq!(layout.staff_space_mm, None);
}

/// A one-part score whose single measure holds one note per entry of
/// `notes`, each carrying the given `<lyric>` elements verbatim.
fn score_with_lyrics(defaults: &str, notes: &[&[&str]]) -> String {
    let notes: String = notes
        .iter()
        .map(|lyrics| {
            format!(
                "<note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration>{}</note>",
                lyrics.concat()
            )
        })
        .collect();
    format!(
        r#"<score-partwise version="4.0">
  {defaults}
  <part-list><score-part id="P1"><part-name>Voice</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>1</divisions></attributes>
    {notes}
  </measure></part>
</score-partwise>"#
    )
}

fn lyric(number: Option<u8>, default_y: Option<i32>) -> String {
    let number = number
        .map(|number| format!(r#" number="{number}""#))
        .unwrap_or_default();
    let default_y = default_y
        .map(|y| format!(r#" default-y="{y}""#))
        .unwrap_or_default();
    format!("<lyric{number}{default_y}><syllabic>single</syllabic><text>la</text></lyric>")
}

#[test]
fn verse_baselines_are_the_median_default_y_of_each_verse() {
    let first = |y| lyric(Some(1), Some(y));
    let notes: Vec<Vec<String>> = vec![
        vec![
            first(-82),
            lyric(Some(2), Some(-104)),
            lyric(Some(3), Some(-127)),
        ],
        vec![first(-82)],
        vec![first(-60)],
        vec![first(-82)],
        vec![first(-82)],
    ];
    let notes: Vec<Vec<&str>> = notes
        .iter()
        .map(|lyrics| lyrics.iter().map(String::as_str).collect())
        .collect();
    let notes: Vec<&[&str]> = notes.iter().map(Vec::as_slice).collect();
    let layout = layout_of(&score_with_lyrics("", &notes));
    assert_eq!(layout.lyric_baselines, vec![8.2, 10.4, 12.7]);
    assert_eq!(layout.lyric_verse_gap, Some(2.25));
}

#[test]
fn each_verse_keeps_its_own_baseline_in_any_order_of_depth() {
    // Verse 3, sung in another passage, set on verse 1's row.
    let notes = [
        lyric(Some(1), Some(-94)),
        lyric(Some(2), Some(-117)),
        lyric(Some(3), Some(-88)),
    ];
    let notes: Vec<&str> = notes.iter().map(String::as_str).collect();
    let layout = layout_of(&score_with_lyrics("", &[&notes]));
    assert_eq!(layout.lyric_baselines, vec![9.4, 11.7, 8.8]);
    // The stated verses give no usable step to a verse past them.
    assert_eq!(layout.lyric_verse_gap, None);
}

#[test]
fn a_single_verse_sets_no_verse_gap() {
    let one = lyric(Some(1), Some(-97));
    let layout = layout_of(&score_with_lyrics("", &[&[&one]]));
    assert_eq!(layout.lyric_baselines, vec![9.7]);
    assert_eq!(layout.lyric_verse_gap, None);
}

#[test]
fn lyrics_without_default_y_set_nothing() {
    let bare = lyric(Some(1), None);
    let layout = layout_of(&score_with_lyrics("", &[&[&bare]]));
    assert!(layout.lyric_baselines.is_empty());
    assert_eq!(layout.lyric_verse_gap, None);
}

#[test]
fn a_lyric_above_the_staff_is_ignored() {
    let above = lyric(Some(1), Some(25));
    let layout = layout_of(&score_with_lyrics("", &[&[&above]]));
    assert!(layout.lyric_baselines.is_empty());
    assert_eq!(layout.lyric_verse_gap, None);
}

#[test]
fn an_unnumbered_lyric_counts_by_its_position() {
    let first = lyric(None, Some(-80));
    let second = lyric(None, Some(-105));
    let layout = layout_of(&score_with_lyrics("", &[&[&first, &second]]));
    assert_eq!(layout.lyric_baselines, vec![8.0, 10.5]);
    assert_eq!(layout.lyric_verse_gap, Some(2.5));
}

#[test]
fn a_verse_gap_needs_consecutive_verses_from_the_first() {
    // Verse 3 is stated but verse 2 is not, so only verse 1 counts.
    let first = lyric(Some(1), Some(-80));
    let third = lyric(Some(3), Some(-130));
    let layout = layout_of(&score_with_lyrics("", &[&[&first, &third]]));
    assert_eq!(layout.lyric_baselines, vec![8.0]);
    assert_eq!(layout.lyric_verse_gap, None);
}

#[test]
fn verse_baselines_need_no_scale() {
    let first = lyric(Some(1), Some(-80));
    let second = lyric(Some(2), Some(-100));
    let layout = layout_of(&score_with_lyrics("", &[&[&first, &second]]));
    assert_eq!(layout.lyric_baselines, vec![8.0, 10.0]);
    assert_eq!(layout.lyric_verse_gap, Some(2.0));
    assert_eq!(layout.staff_space_mm, None);

    // Also past a `<defaults>` whose scaling is unusable.
    let defaults = format!("<defaults>{}</defaults>", scaling("6.35", "0"));
    let layout = layout_of(&score_with_lyrics(&defaults, &[&[&first, &second]]));
    assert_eq!(layout.lyric_baselines, vec![8.0, 10.0]);
    assert_eq!(layout.lyric_verse_gap, Some(2.0));
}

fn line_width(kind: &str, tenths: &str) -> String {
    format!(r#"<line-width type="{kind}">{tenths}</line-width>"#)
}

fn appearance(widths: &[String]) -> String {
    format!("<appearance>{}</appearance>", widths.concat())
}

fn stated_widths() -> Vec<String> {
    vec![
        line_width("staff", "0.8333"),
        line_width("stem", "1.25"),
        line_width("leger", "1.25"),
        line_width("light barline", "2.0833"),
        line_width("wedge", "0.957"),
        line_width("ending", "0.7682"),
        line_width("dashes", "0.5"),
        line_width("octave shift", "0.6"),
        line_width("pedal", "0.7"),
        line_width("beam", "5"),
        line_width("heavy barline", "5"),
    ]
}

fn assert_stated_widths(lines: SourceLineWidths) {
    let near = |value: Option<f32>, expected: f32| {
        let value = value.expect("the width should be read");
        assert!((value - expected).abs() < 1e-4, "{value} != {expected}");
    };
    near(lines.staff_line, 0.08333);
    near(lines.stem, 0.125);
    near(lines.leger_line, 0.125);
    near(lines.thin_barline, 0.20833);
    near(lines.hairpin, 0.0957);
    near(lines.smart_line, 0.07682);
    near(lines.dashes, 0.05);
    near(lines.octave_line, 0.06);
    near(lines.pedal, 0.07);
}

#[test]
fn line_widths_are_read_in_staff_spaces() {
    let defaults = format!(
        "<defaults>{}{}</defaults>",
        scaling("6.35", "40"),
        appearance(&stated_widths())
    );
    assert_stated_widths(layout_of(&score_with_defaults(&defaults)).lines);
}

#[test]
fn line_widths_need_no_scale() {
    let appearance = appearance(&stated_widths());
    let no_scaling = format!("<defaults>{appearance}</defaults>");
    assert_stated_widths(layout_of(&score_with_defaults(&no_scaling)).lines);

    let no_page = format!("<defaults>{}{appearance}</defaults>", scaling("6.35", "40"));
    assert_stated_widths(layout_of(&score_with_defaults(&no_page)).lines);

    let bad_scaling = format!("<defaults>{}{appearance}</defaults>", scaling("6.35", "0"));
    assert_stated_widths(layout_of(&score_with_defaults(&bad_scaling)).lines);
}

#[test]
fn unusable_line_widths_are_left_unset() {
    let defaults = format!(
        "<defaults>{}</defaults>",
        appearance(&[
            line_width("staff", "0"),
            line_width("stem", "-1"),
            line_width("leger", "abc"),
            line_width("light barline", "20"),
            line_width("wedge", "0.957"),
            // The first entry of a type wins, even where it is unusable.
            line_width("ending", "0.8"),
            line_width("ending", "0.9"),
            line_width("dashes", "abc"),
            line_width("dashes", "0.9"),
        ])
    );
    let lines = layout_of(&score_with_defaults(&defaults)).lines;
    assert_eq!(
        lines,
        SourceLineWidths {
            hairpin: Some(0.0957),
            smart_line: Some(0.08),
            ..SourceLineWidths::default()
        }
    );
}

#[test]
fn a_file_without_appearance_has_no_line_widths() {
    let defaults = format!("<defaults>{}</defaults>", scaling("6.35", "40"));
    let lines = layout_of(&score_with_defaults(&defaults)).lines;
    assert_eq!(lines, SourceLineWidths::default());
    assert_eq!(
        layout_of(&score_with_defaults("")).lines,
        SourceLineWidths::default()
    );
}

fn grace_size_of(defaults: &str) -> Option<f32> {
    layout_of(&score_with_defaults(defaults)).grace_size
}

fn note_size(kind: &str, percent: &str) -> String {
    format!(r#"<note-size type="{kind}">{percent}</note-size>"#)
}

#[test]
fn the_grace_size_is_read_as_a_fraction() {
    let defaults = format!(
        "<defaults>{}</defaults>",
        appearance(&[note_size("cue", "50"), note_size("grace", "66")])
    );
    let size = grace_size_of(&defaults).expect("the size should be read");
    assert!((size - 0.66).abs() < 1e-6, "{size}");

    let full = format!(
        "<defaults>{}</defaults>",
        appearance(&[note_size("grace", "100")])
    );
    assert_eq!(grace_size_of(&full), Some(1.0));
}

#[test]
fn the_grace_size_needs_no_scale() {
    let appearance = appearance(&[note_size("grace", "60")]);
    let no_scaling = format!("<defaults>{appearance}</defaults>");
    assert_eq!(grace_size_of(&no_scaling), Some(0.6));

    let bad_scaling = format!("<defaults>{}{appearance}</defaults>", scaling("6.35", "0"));
    assert_eq!(grace_size_of(&bad_scaling), Some(0.6));
}

#[test]
fn an_unusable_grace_size_is_left_unset() {
    for percent in ["0", "-60", "abc", "", "150", "inf"] {
        let defaults = format!(
            "<defaults>{}</defaults>",
            appearance(&[note_size("grace", percent)])
        );
        assert_eq!(grace_size_of(&defaults), None, "{percent:?}");
    }

    // The first entry wins, even where it is unusable.
    let first_wins = format!(
        "<defaults>{}</defaults>",
        appearance(&[note_size("grace", "abc"), note_size("grace", "66")])
    );
    assert_eq!(grace_size_of(&first_wins), None);
}

#[test]
fn a_file_without_a_grace_size_has_none() {
    let cue_only = format!(
        "<defaults>{}</defaults>",
        appearance(&[note_size("cue", "60")])
    );
    assert_eq!(grace_size_of(&cue_only), None);
    let no_appearance = format!("<defaults>{}</defaults>", scaling("6.35", "40"));
    assert_eq!(grace_size_of(&no_appearance), None);
    assert_eq!(grace_size_of(""), None);
}

/// A two-part score whose first part has one staff and whose second has two,
/// each part's first measure carrying `details` (inside its `<attributes>`),
/// and a second measure carrying `later` for the first part.
fn score_with_staff_details(first: &str, second: &str, later: &str) -> String {
    format!(
        r#"<score-partwise version="4.0">
  <part-list>
    <score-part id="P1"><part-name>Voice</part-name></score-part>
    <score-part id="P2"><part-name>Piano</part-name></score-part>
  </part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>1</divisions>{first}</attributes>
      <note><rest/><duration>4</duration></note>
    </measure>
    <measure number="2">
      <attributes>{later}</attributes>
      <note><rest/><duration>4</duration></note>
    </measure>
  </part>
  <part id="P2">
    <measure number="1">
      <attributes><divisions>1</divisions><staves>2</staves>{second}</attributes>
      <note><rest/><duration>4</duration></note>
    </measure>
  </part>
</score-partwise>"#
    )
}

fn staff_details(number: Option<u32>, size: &str, scaling: Option<&str>) -> String {
    let number = number
        .map(|number| format!(r#" number="{number}""#))
        .unwrap_or_default();
    let scaling = scaling
        .map(|scaling| format!(r#" scaling="{scaling}""#))
        .unwrap_or_default();
    format!("<staff-details{number}><staff-size{scaling}>{size}</staff-size></staff-details>")
}

#[test]
fn the_staff_scale_is_read_when_every_staff_agrees() {
    let one = staff_details(None, "108", Some("108"));
    let two = format!(
        "{}{}",
        staff_details(Some(1), "108", Some("108")),
        staff_details(Some(2), "108", Some("108"))
    );
    let layout = layout_of(&score_with_staff_details(&one, &two, ""));
    assert_eq!(layout.staff_scale, Some(1.08));
}

#[test]
fn the_staff_scale_is_unset_when_staves_differ() {
    // The second staff of the second part states no size, which is 100.
    let one = staff_details(Some(1), "108", Some("108"));
    let two = staff_details(Some(1), "108", Some("108"));
    let layout = layout_of(&score_with_staff_details(&one, &two, ""));
    assert_eq!(layout.staff_scale, None);

    let all_sizes = format!(
        "{}{}",
        staff_details(Some(1), "108", None),
        staff_details(Some(2), "100", None)
    );
    let layout = layout_of(&score_with_staff_details(&one, &all_sizes, ""));
    assert_eq!(layout.staff_scale, None);
}

#[test]
fn the_staff_scale_ignores_a_different_notation_scaling() {
    let one = staff_details(None, "150", Some("100"));
    let two = format!(
        "{}{}",
        staff_details(Some(1), "150", Some("100")),
        staff_details(Some(2), "150", Some("100"))
    );
    let layout = layout_of(&score_with_staff_details(&one, &two, ""));
    assert_eq!(layout.staff_scale, None);
}

#[test]
fn the_staff_scale_ignores_later_sizes() {
    let one = staff_details(None, "108", Some("108"));
    let two = format!(
        "{}{}",
        staff_details(Some(1), "108", Some("108")),
        staff_details(Some(2), "108", Some("108"))
    );
    let later = staff_details(None, "100", Some("100"));
    let layout = layout_of(&score_with_staff_details(&one, &two, &later));
    assert_eq!(layout.staff_scale, Some(1.08));
}

#[test]
fn the_staff_scale_of_the_plain_size_is_unset() {
    let one = staff_details(None, "100", Some("100"));
    let two = format!(
        "{}{}",
        staff_details(Some(1), "100", None),
        staff_details(Some(2), "100", None)
    );
    let layout = layout_of(&score_with_staff_details(&one, &two, ""));
    assert_eq!(layout.staff_scale, None);
}

/// A two-part score of two measures each, the second opening a page. The
/// first part has one staff and the second two; `first` and `second` are the
/// `<staff-details>` each part states in its first measure, and `later` the
/// ones both state in the second.
fn score_with_page_sizes(first: &str, second: &str, later: &str) -> String {
    format!(
        r#"<score-partwise version="4.0">
  <part-list>
    <score-part id="P1"><part-name>Voice</part-name></score-part>
    <score-part id="P2"><part-name>Piano</part-name></score-part>
  </part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>1</divisions>{first}</attributes>
      <note><rest/><duration>4</duration></note>
    </measure>
    <measure number="2">
      <print new-page="yes"/>
      <attributes>{later}</attributes>
      <note><rest/><duration>4</duration></note>
    </measure>
  </part>
  <part id="P2">
    <measure number="1">
      <attributes><divisions>1</divisions><staves>2</staves>{second}</attributes>
      <note><rest/><duration>4</duration></note>
    </measure>
    <measure number="2">
      <print new-page="yes"/>
      <attributes>{later}</attributes>
      <note><rest/><duration>4</duration></note>
    </measure>
  </part>
</score-partwise>"#
    )
}

/// Every staff's page staff size, per measure: `[part][staff][measure]`.
fn page_staff_sizes(score: &otofu_model::Score) -> Vec<Vec<Vec<Option<u16>>>> {
    score
        .parts
        .iter()
        .map(|part| {
            part.staves
                .iter()
                .map(|staff| staff.measures.iter().map(|m| m.staff_size).collect())
                .collect()
        })
        .collect()
}

#[test]
fn page_staff_sizes_are_read_against_the_first_measure() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/page_staff_sizes.musicxml");
    let xml = std::fs::read_to_string(path).expect("read the fixture");
    let imported = parse_score_with_layout(&xml).expect("the fixture should be readable");
    assert_eq!(imported.layout.staff_scale, Some(1.08));
    let sizes = page_staff_sizes(&imported.score);
    // Three staves: one in the first part, two in the second.
    assert_eq!(sizes.iter().map(Vec::len).sum::<usize>(), 3);
    for staff in sizes.iter().flatten() {
        assert_eq!(
            staff,
            &[None, Some(9259), None, Some(10000), None, Some(9259)]
        );
    }
}

#[test]
fn page_staff_sizes_are_dropped_when_staves_disagree_at_a_page_start() {
    let one = staff_details(None, "108", Some("108"));
    let two = format!(
        "{}{}",
        staff_details(Some(1), "108", Some("108")),
        staff_details(Some(2), "108", Some("108"))
    );
    // Only the first staff is restated, so the second stays at 108 and the
    // staves disagree.
    let later = staff_details(Some(1), "100", Some("100"));
    let imported = parse_score_with_layout(&score_with_page_sizes(&one, &two, &later))
        .expect("the document should be readable");
    for staff in page_staff_sizes(&imported.score).iter().flatten() {
        assert!(staff.iter().all(Option::is_none), "{staff:?}");
    }
}

#[test]
fn a_page_staff_size_outside_the_range_drops_them_all() {
    let one = staff_details(None, "108", Some("108"));
    let two = format!(
        "{}{}",
        staff_details(Some(1), "108", Some("108")),
        staff_details(Some(2), "108", Some("108"))
    );
    let later = staff_details(None, "500", Some("500"));
    let imported = parse_score_with_layout(&score_with_page_sizes(&one, &two, &later))
        .expect("the document should be readable");
    for staff in page_staff_sizes(&imported.score).iter().flatten() {
        assert!(staff.iter().all(Option::is_none), "{staff:?}");
    }
}

/// A two-part score whose parts' first measures carry the given
/// `<print>` contents (`None` for no `<print>`), and whose first part's
/// second measure carries `later`.
fn score_with_numbering(first: Option<&str>, second: Option<&str>, later: &str) -> String {
    let print = |content: Option<&str>| {
        content
            .map(|content| format!("<print>{content}</print>"))
            .unwrap_or_default()
    };
    format!(
        r#"<score-partwise version="4.0">
  <part-list>
    <score-part id="P1"><part-name>Voice</part-name></score-part>
    <score-part id="P2"><part-name>Piano</part-name></score-part>
  </part-list>
  <part id="P1">
    <measure number="1">{}<attributes><divisions>1</divisions></attributes>
      <note><rest/><duration>4</duration></note></measure>
    <measure number="2">{}<note><rest/><duration>4</duration></note></measure>
  </part>
  <part id="P2">
    <measure number="1">{}<attributes><divisions>1</divisions></attributes>
      <note><rest/><duration>4</duration></note></measure>
  </part>
</score-partwise>"#,
        print(first),
        print((!later.is_empty()).then_some(later)),
        print(second)
    )
}

fn numbering(value: &str) -> String {
    format!("<measure-numbering>{value}</measure-numbering>")
}

#[test]
fn measure_numbering_is_read_from_the_first_part() {
    let first = r#"<measure-numbering system="only-top">system</measure-numbering>"#;
    let layout = layout_of(&score_with_numbering(
        Some(first),
        Some(&numbering("none")),
        "",
    ));
    assert_eq!(layout.measure_numbers, Some(SourceMeasureNumbers::System));
}

#[test]
fn measure_numbering_none_is_read() {
    let layout = layout_of(&score_with_numbering(
        Some(&numbering("none")),
        Some(&numbering("system")),
        "",
    ));
    assert_eq!(layout.measure_numbers, Some(SourceMeasureNumbers::None));
}

#[test]
fn measure_numbering_measure_is_read() {
    let layout = layout_of(&score_with_numbering(Some(&numbering("measure")), None, ""));
    assert_eq!(layout.measure_numbers, Some(SourceMeasureNumbers::Measure));
}

#[test]
fn measure_numbering_ignores_later_changes() {
    let layout = layout_of(&score_with_numbering(
        Some(&numbering("measure")),
        None,
        &numbering("none"),
    ));
    assert_eq!(layout.measure_numbers, Some(SourceMeasureNumbers::Measure));
}

#[test]
fn an_unstated_measure_numbering_is_none() {
    let layout = layout_of(&score_with_numbering(None, Some(&numbering("system")), ""));
    assert_eq!(layout.measure_numbers, None);
    let layout = layout_of(&score_with_numbering(Some(&numbering("odd")), None, ""));
    assert_eq!(layout.measure_numbers, None);
}
