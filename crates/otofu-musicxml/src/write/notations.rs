//! What goes inside `<notations>`.

use otofu_model::{
    Arpeggio, Articulation, BreathShape, CaesuraShape, Chord, Fermata, FermataShape, Fingering,
    Note, Ornament, OrnamentKind, Placement, Rest, RollDirection, Tremolo, TupletBracket,
    TupletNumber, TupletStyle,
};

use super::{Xml, accidental_name};

fn placement_name(placement: Placement) -> &'static str {
    match placement {
        Placement::Above => "above",
        Placement::Below => "below",
    }
}

/// The marks of one head of a chord. The reader takes the chord's marks from
/// its first head, so those are written there alone; an arpeggio is a mark on
/// each note that takes part in it, and a fingering belongs to its own note.
/// `tremolo_stop` is the stroke count of the chord that opened a two-chord
/// tremolo, when this chord closes it.
pub(super) fn chord(
    xml: &mut Xml,
    chord: &Chord,
    note: &Note,
    head: usize,
    tremolo_stop: Option<u8>,
) {
    let first = head == 0;
    let tremolo = match (tremolo_stop, chord.tremolo) {
        (Some(strokes), _) => Some(("stop", strokes)),
        (
            None,
            Some(Tremolo {
                strokes,
                alternates_with_next,
            }),
        ) => {
            let kind = if alternates_with_next {
                "start"
            } else {
                "single"
            };
            Some((kind, strokes))
        }
        (None, None) => None,
    };
    let marked = chord.tuplet_start
        || chord.tuplet_stop
        || !chord.articulations.is_empty()
        || chord.fermata.is_some()
        || chord.ornament.is_some()
        || tremolo.is_some();
    if !(first && marked) && chord.arpeggio.is_none() && note.fingering.is_none() {
        return;
    }
    xml.open("notations", &[]);
    if first {
        tuplet(
            xml,
            chord.tuplet_start,
            chord.tuplet_stop,
            &chord.tuplet_style,
        );
        articulations(xml, &chord.articulations);
        if let Some(fermata) = &chord.fermata {
            self::fermata(xml, fermata);
        }
        if chord.ornament.is_some() || tremolo.is_some() {
            xml.open("ornaments", &[]);
            if let Some(ornament) = &chord.ornament {
                self::ornament(xml, ornament);
            }
            if let Some((kind, strokes)) = tremolo {
                // The schema wants the count, and the reader takes a missing
                // one as three, so it is always written, the stop included.
                xml.text("tremolo", &[("type", kind)], &strokes.to_string());
            }
            xml.close("ornaments");
        }
    }
    if let Some(arpeggio) = chord.arpeggio {
        let heads = chord.notes.len();
        match arpeggio {
            Arpeggio::Rolled { direction } => {
                let attributes: &[(&str, &str)] = match direction {
                    None => &[],
                    Some(RollDirection::Up) => &[("direction", "up")],
                    Some(RollDirection::Down) => &[("direction", "down")],
                };
                xml.empty("arpeggiate", attributes);
            }
            // The schema asks which end of the bracket the note sits at.
            Arpeggio::Together => {
                let end = if head > 0 && head + 1 == heads {
                    "top"
                } else {
                    "bottom"
                };
                xml.empty("non-arpeggiate", &[("type", end)]);
            }
        }
    }
    fingering(xml, note);
    xml.close("notations");
}

/// A rest carries a fermata and the end of a tuplet, and nothing else.
pub(super) fn rest(xml: &mut Xml, rest: &Rest) {
    if !(rest.tuplet_start || rest.tuplet_stop || rest.fermata.is_some()) {
        return;
    }
    xml.open("notations", &[]);
    tuplet(xml, rest.tuplet_start, rest.tuplet_stop, &rest.tuplet_style);
    if let Some(fermata) = &rest.fermata {
        self::fermata(xml, fermata);
    }
    xml.close("notations");
}

/// A grace note carries its finger, as any note does.
pub(super) fn grace(xml: &mut Xml, note: &Note) {
    if note.fingering.is_none() {
        return;
    }
    xml.open("notations", &[]);
    fingering(xml, note);
    xml.close("notations");
}

/// The brackets a tuplet opens or closes on this note. `style` is only
/// written with a start, as the reader reads it only there.
fn tuplet(xml: &mut Xml, start: bool, stop: bool, style: &TupletStyle) {
    let TupletStyle {
        number,
        bracket,
        placement,
    } = style;
    if start {
        let mut attributes = vec![("type", "start")];
        match number {
            TupletNumber::Actual => {}
            TupletNumber::Hidden => attributes.push(("show-number", "none")),
        }
        match bracket {
            TupletBracket::Auto => {}
            TupletBracket::Shown => attributes.push(("bracket", "yes")),
            TupletBracket::Hidden => attributes.push(("bracket", "no")),
        }
        if let Some(placement) = placement {
            attributes.push(("placement", placement_name(*placement)));
        }
        xml.empty("tuplet", &attributes);
    }
    if stop {
        xml.empty("tuplet", &[("type", "stop")]);
    }
}

/// The reader lists the marks in the order of their groups, and a bowing is a
/// `<technical>` where the rest are `<articulations>`. So each run of one sort
/// is a group of its own, and the order the model holds comes back.
fn articulations(xml: &mut Xml, marks: &[Articulation]) {
    for run in marks.chunk_by(|a, b| a.is_bowing() == b.is_bowing()) {
        let group = if run[0].is_bowing() {
            "technical"
        } else {
            "articulations"
        };
        xml.open(group, &[]);
        for mark in run {
            match mark {
                Articulation::Staccato => xml.empty("staccato", &[]),
                Articulation::Staccatissimo => xml.empty("staccatissimo", &[]),
                Articulation::Accent => xml.empty("accent", &[]),
                Articulation::Marcato => xml.empty("strong-accent", &[]),
                Articulation::Tenuto => xml.empty("tenuto", &[]),
                Articulation::BreathMark(shape) => xml.text(
                    "breath-mark",
                    &[],
                    match shape {
                        BreathShape::Comma => "comma",
                        BreathShape::Tick => "tick",
                        BreathShape::UpBow => "upbow",
                        BreathShape::Salzedo => "salzedo",
                    },
                ),
                Articulation::Caesura(shape) => xml.text(
                    "caesura",
                    &[],
                    match shape {
                        CaesuraShape::Normal => "normal",
                        CaesuraShape::Thick => "thick",
                        CaesuraShape::Short => "short",
                        CaesuraShape::Curved => "curved",
                        CaesuraShape::Single => "single",
                    },
                ),
                Articulation::UpBow => xml.empty("up-bow", &[]),
                Articulation::DownBow => xml.empty("down-bow", &[]),
            }
        }
        xml.close(group);
    }
}

/// With no placement the reader reads the fermata as upright, so `None` is
/// written so.
fn fermata(xml: &mut Xml, fermata: &Fermata) {
    let Fermata { shape, placement } = fermata;
    let kind = match placement {
        Some(Placement::Below) => "inverted",
        Some(Placement::Above) | None => "upright",
    };
    let shape = match shape {
        FermataShape::Normal => "normal",
        FermataShape::Short => "angled",
        FermataShape::Long => "square",
        FermataShape::VeryShort => "double-angled",
        FermataShape::VeryLong => "double-square",
    };
    xml.text("fermata", &[("type", kind)], shape);
}

/// An ornament with the accidental marks that go with it. The reader gives a
/// mark to the ornament it directly follows, and puts it above or below by its
/// placement, so each is written with one.
fn ornament(xml: &mut Xml, ornament: &Ornament) {
    let Ornament {
        kind,
        placement,
        accidental_above,
        accidental_below,
    } = ornament;
    let (name, slashed) = match kind {
        OrnamentKind::Trill => ("trill-mark", false),
        OrnamentKind::Mordent => ("mordent", false),
        OrnamentKind::InvertedMordent => ("inverted-mordent", false),
        OrnamentKind::Turn => ("turn", false),
        OrnamentKind::InvertedTurn => ("inverted-turn", false),
        OrnamentKind::DelayedTurn => ("delayed-turn", false),
        OrnamentKind::DelayedInvertedTurn => ("delayed-inverted-turn", false),
        OrnamentKind::SlashedTurn => ("turn", true),
    };
    let mut attributes = Vec::new();
    if let Some(placement) = placement {
        attributes.push(("placement", placement_name(*placement)));
    }
    if slashed {
        attributes.push(("slash", "yes"));
    }
    xml.empty(name, &attributes);
    for (accidental, side) in [(accidental_above, "above"), (accidental_below, "below")] {
        if let Some(accidental) = accidental {
            xml.text(
                "accidental-mark",
                &[("placement", side)],
                accidental_name(*accidental),
            );
        }
    }
}

fn fingering(xml: &mut Xml, note: &Note) {
    let Some(Fingering { text, placement }) = &note.fingering else {
        return;
    };
    let attributes: &[(&str, &str)] = match placement {
        None => &[],
        Some(Placement::Above) => &[("placement", "above")],
        Some(Placement::Below) => &[("placement", "below")],
    };
    xml.open("technical", &[]);
    xml.text("fingering", attributes, text);
    xml.close("technical");
}
