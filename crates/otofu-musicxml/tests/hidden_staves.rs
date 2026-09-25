//! Tests for the `<staff-details print-object>` marker a notation program
//! writes to say a staff shows no notation in a measure, read into
//! `Measure::hidden_in_source`.

use otofu_musicxml::parse_score;

/// One `<measure>` with `staves` whole rests (one per staff, voice 1).
/// `extra_attributes` is spliced into the measure's own `<attributes>`, in
/// addition to `<divisions>`/`<staves>` on the first measure (`is_first`).
fn measure(number: u32, staves: usize, is_first: bool, extra_attributes: &str) -> String {
    let mut attributes_inner = String::new();
    if is_first {
        attributes_inner.push_str("<divisions>1</divisions>");
        if staves > 1 {
            attributes_inner.push_str(&format!("<staves>{staves}</staves>"));
        }
    }
    attributes_inner.push_str(extra_attributes);
    let attributes = if attributes_inner.is_empty() {
        String::new()
    } else {
        format!("<attributes>{attributes_inner}</attributes>")
    };
    let rests: String = (1..=staves)
        .map(|staff| {
            format!(
                "<note><rest/><duration>4</duration><voice>1</voice><staff>{staff}</staff></note>"
            )
        })
        .collect();
    format!(r#"<measure number="{number}">{attributes}{rests}</measure>"#)
}

fn score_with_measures(measures: &[String]) -> String {
    format!(
        r#"<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Part</part-name></score-part></part-list>
  <part id="P1">{}</part>
</score-partwise>"#,
        measures.concat()
    )
}

fn hidden_flags(xml: &str, staff: usize) -> Vec<bool> {
    let score = parse_score(xml).expect("the fixture should be readable");
    score.parts[0].staves[staff]
        .measures
        .iter()
        .map(|measure| measure.hidden_in_source)
        .collect()
}

#[test]
fn no_marker_is_never_hidden() {
    let measures: Vec<String> = (1..=3).map(|n| measure(n, 1, n == 1, "")).collect();
    let xml = score_with_measures(&measures);
    assert_eq!(hidden_flags(&xml, 0), vec![false, false, false]);
}

#[test]
fn no_then_yes_toggles_across_measures() {
    let measures = vec![
        measure(1, 1, true, ""),
        measure(2, 1, false, r#"<staff-details print-object="no"/>"#),
        measure(3, 1, false, ""),
        measure(4, 1, false, r#"<staff-details print-object="yes"/>"#),
    ];
    let xml = score_with_measures(&measures);
    assert_eq!(
        hidden_flags(&xml, 0),
        vec![false, true, true, false],
        "hidden from the marker's measure onward, until the next marker clears it"
    );
}

#[test]
fn numbered_marker_hides_only_that_staff() {
    let measures = vec![measure(
        1,
        2,
        true,
        r#"<staff-details number="2" print-object="no"/>"#,
    )];
    let xml = score_with_measures(&measures);
    assert_eq!(hidden_flags(&xml, 0), vec![false], "staff 1 unaffected");
    assert_eq!(hidden_flags(&xml, 1), vec![true], "staff 2 hidden");
}

#[test]
fn unnumbered_marker_hides_every_staff_of_the_part() {
    let measures = vec![measure(1, 2, true, r#"<staff-details print-object="no"/>"#)];
    let xml = score_with_measures(&measures);
    assert_eq!(hidden_flags(&xml, 0), vec![true]);
    assert_eq!(hidden_flags(&xml, 1), vec![true]);
}

#[test]
fn staff_details_without_print_object_sets_nothing() {
    let measures = vec![
        measure(1, 1, true, ""),
        measure(
            2,
            1,
            false,
            "<staff-details><staff-lines>5</staff-lines></staff-details>",
        ),
    ];
    let xml = score_with_measures(&measures);
    assert_eq!(hidden_flags(&xml, 0), vec![false, false]);
}
