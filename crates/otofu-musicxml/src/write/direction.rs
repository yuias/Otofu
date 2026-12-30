//! `<direction>` and `<harmony>`.

use otofu_model::{
    Degree, DegreeKind, Direction, DirectionAlign, DirectionKind, Enclosure, Hairpin, Harmony,
    HarmonyNote, LineEnd, Placement, score::is_dynamic_name,
};

use super::notations::{End, Mark};
use super::{Xml, ticks};
use crate::convert::chord_kind_musicxml_name;

/// One direction, or one chord name, in front of the note it hangs on. `staff`
/// is the one its event's voice belongs to, and `offset` is where it falls
/// from the cursor, in ticks.
pub(super) fn write(xml: &mut Xml, direction: &Direction, staff: usize, voice: u8, offset: i64) {
    let Direction {
        kind,
        placement,
        source_height,
        offset: _,
        shift,
        align,
    } = direction;
    let placement: &[(&str, &str)] = match placement {
        None => &[],
        Some(Placement::Above) => &[("placement", "above")],
        Some(Placement::Below) => &[("placement", "below")],
    };
    if let DirectionKind::Harmony(harmony) = kind {
        // The reader takes only the placement of a chord name, so the
        // position and the alignment are not written.
        return self::harmony(xml, harmony, placement, staff, offset);
    }

    // The reader takes the height from these kinds and line brackets, the
    // alignment from these kinds alone, and the sideways shift from
    // `relative-x` on all of them.
    let height = source_height.map(|height| height.to_string());
    let shift = (*shift != 0).then(|| shift.to_string());
    let align = align.map(|align| match align {
        DirectionAlign::Left => "left",
        DirectionAlign::Center => "center",
        DirectionAlign::Right => "right",
    });
    let position = |styled: bool| -> Vec<(&str, &str)> {
        let mut attributes = Vec::new();
        if let Some(height) = height.as_deref().filter(|_| styled) {
            attributes.push(("default-y", height));
        }
        if let Some(shift) = shift.as_deref() {
            attributes.push(("relative-x", shift));
        }
        if let Some(align) = align.filter(|_| styled) {
            attributes.push(("halign", align));
        }
        attributes
    };

    xml.open("direction", placement);
    xml.open("direction-type", &[]);
    match kind {
        DirectionKind::Dynamic(text) => {
            xml.open("dynamics", &position(true));
            // Text with no element of its own goes in `<other-dynamics>`, and
            // both read back as the same text.
            if is_dynamic_name(text) {
                xml.empty(text, &[]);
            } else {
                xml.text("other-dynamics", &[], text);
            }
            xml.close("dynamics");
        }
        DirectionKind::Words {
            text,
            italic,
            bold,
            size,
        } => {
            let mut attributes = position(true);
            // The shortest decimal reads back to the same hundredths.
            let size = size.map(|size| (f64::from(size) / 100.0).to_string());
            if let Some(size) = size.as_deref() {
                attributes.push(("font-size", size));
            }
            if *italic {
                attributes.push(("font-style", "italic"));
            }
            if *bold {
                attributes.push(("font-weight", "bold"));
            }
            xml.text("words", &attributes, text);
        }
        DirectionKind::HairpinStart { number, shape } => {
            let number = number.to_string();
            let mut attributes = vec![
                (
                    "type",
                    match shape {
                        Hairpin::Crescendo => "crescendo",
                        Hairpin::Diminuendo => "diminuendo",
                    },
                ),
                ("number", number.as_str()),
            ];
            attributes.extend(position(false));
            xml.empty("wedge", &attributes);
        }
        DirectionKind::HairpinStop { number } => {
            let number = number.to_string();
            let mut attributes = vec![("type", "stop"), ("number", number.as_str())];
            attributes.extend(position(false));
            xml.empty("wedge", &attributes);
        }
        DirectionKind::DashesStart { number } | DirectionKind::DashesStop { number } => {
            let starts = matches!(kind, DirectionKind::DashesStart { .. });
            let number = number.to_string();
            let mut attributes = vec![
                ("type", if starts { "start" } else { "stop" }),
                ("number", number.as_str()),
            ];
            attributes.extend(position(false));
            xml.empty("dashes", &attributes);
        }
        DirectionKind::BracketStart { number, end, .. }
        | DirectionKind::BracketStop { number, end } => {
            let starts = matches!(kind, DirectionKind::BracketStart { .. });
            let number = number.to_string();
            let mut attributes = vec![
                ("type", if starts { "start" } else { "stop" }),
                ("number", number.as_str()),
                (
                    "line-end",
                    match end {
                        LineEnd::None => "none",
                        LineEnd::Up => "up",
                        LineEnd::Down => "down",
                    },
                ),
            ];
            if matches!(kind, DirectionKind::BracketStart { dashed: true, .. }) {
                attributes.push(("line-type", "dashed"));
            }
            attributes.extend(position(true));
            xml.empty("bracket", &attributes);
        }
        DirectionKind::PedalDown { line } => {
            let mut attributes = vec![
                ("type", "start"),
                ("line", if *line { "yes" } else { "no" }),
            ];
            attributes.extend(position(false));
            xml.empty("pedal", &attributes);
        }
        DirectionKind::PedalUp | DirectionKind::PedalChange => {
            let mut attributes = vec![(
                "type",
                if matches!(kind, DirectionKind::PedalUp) {
                    "stop"
                } else {
                    "change"
                },
            )];
            attributes.extend(position(false));
            xml.empty("pedal", &attributes);
        }
        DirectionKind::Segno => xml.empty("segno", &position(true)),
        DirectionKind::Coda => xml.empty("coda", &position(true)),
        DirectionKind::Metronome {
            beat,
            dots,
            per_minute,
            parentheses,
        } => {
            let mut attributes = position(true);
            if *parentheses {
                attributes.push(("parentheses", "yes"));
            }
            xml.open("metronome", &attributes);
            xml.text("beat-unit", &[], beat.as_str());
            for _ in 0..*dots {
                xml.empty("beat-unit-dot", &[]);
            }
            xml.text("per-minute", &[], per_minute);
            xml.close("metronome");
        }
        DirectionKind::Rehearsal { text, enclosure } => {
            let mut attributes = position(true);
            attributes.push((
                "enclosure",
                match enclosure {
                    Enclosure::None => "none",
                    Enclosure::Rectangle => "square",
                    Enclosure::Circle => "circle",
                },
            ));
            xml.text("rehearsal", &attributes, text);
        }
        DirectionKind::Harmony(_) => unreachable!("a chord name is written above"),
    }
    xml.close("direction-type");
    // The reader takes an absent offset as zero.
    if offset != 0 {
        xml.text("offset", &[], &offset.to_string());
    }
    // Hairpins of two voices can share a number, and one that belongs to the
    // end of the bar is written after the later voices.
    if matches!(
        kind,
        DirectionKind::HairpinStart { .. } | DirectionKind::HairpinStop { .. }
    ) {
        xml.text("voice", &[], &voice.to_string());
    }
    xml.text("staff", &[], &(staff + 1).to_string());
    xml.close("direction");
}

fn harmony(
    xml: &mut Xml,
    harmony: &Harmony,
    placement: &[(&str, &str)],
    staff: usize,
    offset: i64,
) {
    let Harmony {
        root,
        kind,
        text,
        bass,
        degrees,
    } = harmony;
    xml.open("harmony", placement);
    harmony_note(xml, "root", "root-step", "root-alter", root);
    // `Some("")` prints nothing after the root, which an absent `text` does
    // not, so the attribute is written whenever it is held.
    let attributes: Vec<(&str, &str)> = text.iter().map(|text| ("text", text.as_str())).collect();
    xml.text("kind", &attributes, chord_kind_musicxml_name(*kind));
    if let Some(bass) = bass {
        harmony_note(xml, "bass", "bass-step", "bass-alter", bass);
    }
    for degree in degrees {
        let Degree {
            value,
            alter,
            kind,
            printed,
        } = degree;
        xml.open(
            "degree",
            if *printed {
                &[]
            } else {
                &[("print-object", "no")]
            },
        );
        xml.text("degree-value", &[], &value.to_string());
        xml.text("degree-alter", &[], &alter.to_string());
        xml.text(
            "degree-type",
            &[],
            match kind {
                DegreeKind::Add => "add",
                DegreeKind::Alter => "alter",
                DegreeKind::Subtract => "subtract",
            },
        );
        xml.close("degree");
    }
    if offset != 0 {
        xml.text("offset", &[], &offset.to_string());
    }
    xml.text("staff", &[], &(staff + 1).to_string());
    xml.close("harmony");
}

fn harmony_note(xml: &mut Xml, tag: &str, step_tag: &str, alter_tag: &str, note: &HarmonyNote) {
    let HarmonyNote { step, alter } = note;
    xml.open(tag, &[]);
    xml.text(step_tag, &[], step.as_str());
    if *alter != 0 {
        xml.text(alter_tag, &[], &alter.to_string());
    }
    xml.close(tag);
}

/// The `<octave-shift>` starts or stops that fall on one chord. `staff` is the
/// one the chord's voice belongs to, which is where the reader looks for the
/// line, whatever staff the heads are drawn on.
pub(super) fn octave_lines(
    xml: &mut Xml,
    ends: &[End],
    staff: usize,
    voice: u8,
    divisions: i64,
    starting: bool,
) {
    for end in ends.iter().filter(|end| end.starts == starting) {
        let Mark::OctaveLine {
            number,
            octaves,
            stop_offset,
        } = end.mark
        else {
            continue;
        };
        // A positive count draws the notes below where they sound, which is
        // the staff line moving down.
        let kind = match (starting, octaves > 0) {
            (false, _) => "stop",
            (true, true) => "down",
            (true, false) => "up",
        };
        let size = match octaves.unsigned_abs() {
            2 => "15",
            3 => "22",
            _ => "8",
        };
        xml.open("direction", &[]);
        xml.open("direction-type", &[]);
        xml.empty(
            "octave-shift",
            &[
                ("type", kind),
                ("size", size),
                ("number", &number.to_string()),
            ],
        );
        xml.close("direction-type");
        if !starting {
            let offset = ticks(stop_offset, divisions);
            if offset != 0 {
                xml.text("offset", &[], &offset.to_string());
            }
            // Tells the reader which of several chords sounding at the line's
            // last moment it ends on: the one this follows.
            xml.text("voice", &[], &voice.to_string());
        }
        xml.text("staff", &[], &(staff + 1).to_string());
        xml.close("direction");
    }
}
