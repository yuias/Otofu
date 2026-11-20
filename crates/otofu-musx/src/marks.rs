//! Marks on entries: Finale draws an articulation as one character of a font,
//! so what a mark is depends on both the font and the code point.

use otofu_model::{Articulation, Event, Fermata, FermataShape, Placement, Score};

use crate::enigma::Enigma;
use crate::entries::EntryMap;

/// What a glyph stands for.
#[derive(Clone, Copy)]
enum Symbol {
    /// Marks pushed in this order; a combined glyph holds more than one.
    Articulations(&'static [Articulation]),
    Fermata(FermataShape),
}

const MAESTRO: &str = "Maestro";
const ENGRAVER_FONT_SET: &str = "EngraverFontSet";
const BROADWAY_COPYIST: &str = "BroadwayCopyist";
const JAZZ: &str = "Jazz";

/// Fonts whose code points are SMuFL's, which Finale 26 and later writes. No
/// local file uses them, so the rows below are taken from the SMuFL glyph
/// names and are unverified.
const SMUFL_FONTS: &[&str] = &[
    "FinaleMaestro",
    "FinaleBroadway",
    "FinaleJazz",
    "FinaleAsh",
    "FinaleLegacy",
    "Bravura",
];

use Articulation::{Accent, Marcato, Staccatissimo, Staccato, Tenuto};

/// (fonts, code points, symbol). A symbol has one code point per side of the
/// note and either can be a definition's main character. The legacy rows are
/// the (font, code point) pairs seen in Finale files; a pair not here is not
/// a mark Otofu knows.
const GLYPHS: &[(&[&str], &[u32], Symbol)] = &[
    (
        &[MAESTRO, ENGRAVER_FONT_SET, BROADWAY_COPYIST],
        &[46],
        Symbol::Articulations(&[Staccato]),
    ),
    (
        &[MAESTRO, BROADWAY_COPYIST],
        &[45],
        Symbol::Articulations(&[Tenuto]),
    ),
    (
        &[MAESTRO, ENGRAVER_FONT_SET, BROADWAY_COPYIST],
        &[62],
        Symbol::Articulations(&[Accent]),
    ),
    (
        &[MAESTRO, ENGRAVER_FONT_SET, BROADWAY_COPYIST],
        &[94, 118],
        Symbol::Articulations(&[Marcato]),
    ),
    // The dot and the wedge form of the staccatissimo.
    (
        &[MAESTRO],
        &[174, 39, 171, 216],
        Symbol::Articulations(&[Staccatissimo]),
    ),
    (
        &[MAESTRO, ENGRAVER_FONT_SET],
        &[249, 223],
        Symbol::Articulations(&[Accent, Staccato]),
    ),
    (
        &[BROADWAY_COPYIST],
        &[138, 137],
        Symbol::Articulations(&[Tenuto, Accent]),
    ),
    (
        &[MAESTRO, ENGRAVER_FONT_SET, BROADWAY_COPYIST, JAZZ],
        &[85, 117],
        Symbol::Fermata(FermataShape::Normal),
    ),
    // SMuFL: articStaccatoAbove/Below, articTenutoAbove/Below, articAccentAbove/Below,
    // articMarcatoAbove/Below, articStaccatissimoAbove/Below,
    // articStaccatissimoWedgeAbove/Below, and the combined articulations.
    (
        SMUFL_FONTS,
        &[0xE4A2, 0xE4A3],
        Symbol::Articulations(&[Staccato]),
    ),
    (
        SMUFL_FONTS,
        &[0xE4A4, 0xE4A5],
        Symbol::Articulations(&[Tenuto]),
    ),
    (
        SMUFL_FONTS,
        &[0xE4A0, 0xE4A1],
        Symbol::Articulations(&[Accent]),
    ),
    (
        SMUFL_FONTS,
        &[0xE4AC, 0xE4AD],
        Symbol::Articulations(&[Marcato]),
    ),
    (
        SMUFL_FONTS,
        &[0xE4A6, 0xE4A7, 0xE4A8, 0xE4A9],
        Symbol::Articulations(&[Staccatissimo]),
    ),
    (
        SMUFL_FONTS,
        &[0xE4B0, 0xE4B1],
        Symbol::Articulations(&[Accent, Staccato]),
    ),
    (
        SMUFL_FONTS,
        &[0xE4B4, 0xE4B5],
        Symbol::Articulations(&[Tenuto, Accent]),
    ),
    (
        SMUFL_FONTS,
        &[0xE4B2, 0xE4B3],
        Symbol::Articulations(&[Tenuto, Staccato]),
    ),
    (
        SMUFL_FONTS,
        &[0xE4AE, 0xE4AF],
        Symbol::Articulations(&[Marcato, Staccato]),
    ),
    // SMuFL fermatas: fermataAbove/Below, fermataShortAbove/Below,
    // fermataLongAbove/Below, fermataVeryShortAbove/Below, fermataVeryLongAbove/Below.
    (
        SMUFL_FONTS,
        &[0xE4C0, 0xE4C1],
        Symbol::Fermata(FermataShape::Normal),
    ),
    (
        SMUFL_FONTS,
        &[0xE4C4, 0xE4C5],
        Symbol::Fermata(FermataShape::Short),
    ),
    (
        SMUFL_FONTS,
        &[0xE4C6, 0xE4C7],
        Symbol::Fermata(FermataShape::Long),
    ),
    (
        SMUFL_FONTS,
        &[0xE4C2, 0xE4C3],
        Symbol::Fermata(FermataShape::VeryShort),
    ),
    (
        SMUFL_FONTS,
        &[0xE4C8, 0xE4C9],
        Symbol::Fermata(FermataShape::VeryLong),
    ),
];

/// Puts each entry's articulations and fermata on its event. A mark is
/// dropped when its definition, its font or its glyph is unknown, when it is
/// hidden, or when its entry became no event of its own (a grace). A rest
/// takes a fermata and nothing else.
pub(crate) fn articulations(enigma: &Enigma, entry_map: &EntryMap, score: &mut Score) {
    // `details_of` runs in key order, which is the stacking order of the marks
    // on one entry.
    for (&(entry, _, _), assign) in enigma.details_of("articAssign") {
        let Some(addr) = entry_map.entries.get(&entry) else {
            continue;
        };
        // The model has no hidden articulation.
        if assign.flag("hide") {
            continue;
        }
        let Some(def) = assign
            .small("articDef")
            .and_then(|cmper| enigma.other("articDef", cmper, 0))
        else {
            continue;
        };
        // A glyph drawn as a shape has no code point to look up.
        if def.flag("mainIsShape") {
            continue;
        }
        // An absent font is id 0, the document's default music font.
        let Some(font) = enigma
            .other("fontName", def.small("fontMain").unwrap_or(0), 0)
            .and_then(|record| record.text_of("name"))
        else {
            continue;
        };
        let font: String = font.split_whitespace().collect();
        let Some(code) = def
            .small("charMain")
            .and_then(|code| u32::try_from(code).ok())
        else {
            continue;
        };
        let Some(symbol) = GLYPHS
            .iter()
            .find(|(fonts, codes, _)| fonts.contains(&font.as_str()) && codes.contains(&code))
            .map(|row| row.2)
        else {
            continue;
        };

        // The engraver draws a fermata above unless the source says below.
        let fermata = |shape| Fermata {
            shape,
            placement: (def.text_of("autoVertMode") == Some("belowEntry"))
                .then_some(Placement::Below),
        };
        let events = &mut score.parts[addr.part].staves[addr.staff].measures[addr.measure].voices
            [addr.voice]
            .events;
        match (&mut events[addr.event], symbol) {
            (Event::Chord(chord), Symbol::Articulations(marks)) => {
                chord.articulations.extend_from_slice(marks);
            }
            (Event::Chord(chord), Symbol::Fermata(shape)) => {
                chord.fermata.get_or_insert(fermata(shape));
            }
            (Event::Rest(rest), Symbol::Fermata(shape)) => {
                rest.fermata.get_or_insert(fermata(shape));
            }
            (Event::Rest(_), Symbol::Articulations(_)) => {}
        }
    }
}
