//! What goes inside `<notations>`.

use otofu_model::{Placement, TupletBracket, TupletNumber, TupletStyle};

use super::Xml;

/// The brackets a tuplet opens or closes on this note. `style` is only
/// written with a start, as the reader reads it only there.
pub(super) fn tuplet(xml: &mut Xml, start: bool, stop: bool, style: &TupletStyle) {
    if !start && !stop {
        return;
    }
    let TupletStyle {
        number,
        bracket,
        placement,
    } = style;
    xml.open("notations", &[]);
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
        match placement {
            None => {}
            Some(Placement::Above) => attributes.push(("placement", "above")),
            Some(Placement::Below) => attributes.push(("placement", "below")),
        }
        xml.empty("tuplet", &attributes);
    }
    if stop {
        xml.empty("tuplet", &[("type", "stop")]);
    }
    xml.close("notations");
}
