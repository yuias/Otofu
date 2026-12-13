//! Marks on entries: Finale draws an articulation as one character of a font,
//! so what a mark is depends on both the font and the code point.

use std::collections::HashMap;

use otofu_model::{
    Arpeggio, Articulation, Beats, BreathShape, CaesuraShape, ChordKind, Direction, DirectionKind,
    Enclosure, Event, Fermata, FermataShape, Fingering, Harmony, HarmonyNote, Key, Ornament,
    OrnamentKind, Placement, Score, Step, Tremolo,
};

use crate::enigma::Enigma;
use crate::entries::EntryMap;
use crate::score::StaffMap;
use crate::text::{self, Chunk};

/// What a glyph stands for.
#[derive(Clone, Copy)]
enum Symbol {
    /// Marks pushed in this order; a combined glyph holds more than one.
    Articulations(&'static [Articulation]),
    Fermata(FermataShape),
    /// A single-chord tremolo with this many strokes.
    Tremolo(u8),
    Ornament(OrnamentKind),
    /// A wavy segment that Finale copies up the chord, so only a definition
    /// with `copyMode` is the arpeggio; the same glyph alone is a loose
    /// segment.
    Arpeggio,
    /// A digit of a text font; the character is the finger.
    Fingering,
}

const MAESTRO: &str = "Maestro";
const ENGRAVER_FONT_SET: &str = "EngraverFontSet";
const BROADWAY_COPYIST: &str = "BroadwayCopyist";
const JAZZ: &str = "Jazz";
const ARIAL: &str = "Arial";

/// Fonts whose code points are SMuFL's, which Finale 26 and later writes. No
/// local file uses them, so the rows below are taken from the SMuFL glyph
/// names and are unverified.
pub(crate) const SMUFL_FONTS: &[&str] = &[
    "FinaleMaestro",
    "FinaleBroadway",
    "FinaleJazz",
    "FinaleAsh",
    "FinaleLegacy",
    "Bravura",
];

use Articulation::{Accent, Marcato, Staccatissimo, Staccato, Tenuto};

const BREATH_MARK: Articulation = Articulation::BreathMark(BreathShape::Comma);
const CAESURA: Articulation = Articulation::Caesura(CaesuraShape::Normal);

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
    // SMuFL: breathMarkComma, caesura, stringsUpBow, stringsDownBow, tremolo3,
    // ornamentTrill and ornamentTurn. The Maestro arpeggio segment has no
    // SMuFL form here.
    (
        SMUFL_FONTS,
        &[0xE4CE],
        Symbol::Articulations(&[BREATH_MARK]),
    ),
    (SMUFL_FONTS, &[0xE4D1], Symbol::Articulations(&[CAESURA])),
    (
        SMUFL_FONTS,
        &[0xE612],
        Symbol::Articulations(&[Articulation::UpBow]),
    ),
    (
        SMUFL_FONTS,
        &[0xE610],
        Symbol::Articulations(&[Articulation::DownBow]),
    ),
    (SMUFL_FONTS, &[0xE222], Symbol::Tremolo(3)),
    (
        SMUFL_FONTS,
        &[0xE566],
        Symbol::Ornament(OrnamentKind::Trill),
    ),
    (SMUFL_FONTS, &[0xE567], Symbol::Ornament(OrnamentKind::Turn)),
    // Legacy Maestro, and Engraver Font Set for the caesura.
    (&[MAESTRO], &[44], Symbol::Articulations(&[BREATH_MARK])),
    (
        &[MAESTRO, ENGRAVER_FONT_SET],
        &[34],
        Symbol::Articulations(&[CAESURA]),
    ),
    (
        &[MAESTRO],
        &[178],
        Symbol::Articulations(&[Articulation::UpBow]),
    ),
    (
        &[MAESTRO],
        &[179],
        Symbol::Articulations(&[Articulation::DownBow]),
    ),
    (&[MAESTRO], &[190], Symbol::Tremolo(3)),
    (&[MAESTRO], &[217], Symbol::Ornament(OrnamentKind::Trill)),
    (&[MAESTRO], &[84], Symbol::Ornament(OrnamentKind::Turn)),
    (&[MAESTRO], &[103], Symbol::Arpeggio),
    // Finale writes a finger as the digit's character in a text font.
    (&[ARIAL], &[49, 50, 51, 52, 53], Symbol::Fingering),
];

/// What a pedal mark in a music font says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PedalGlyph {
    /// The pedal going down: Ped.
    Ped,
    /// The pedal coming up.
    Release,
}

/// Pedal marks of the legacy fonts, by (font with spaces removed, char). Both
/// are seen in the corpus, as articulations and as the texts of pedal lines.
const PEDAL_GLYPHS: &[(&str, char, PedalGlyph)] = &[
    // smufl-mapping `keyboardPedalPed`.
    (MAESTRO, '\u{A1}', PedalGlyph::Ped),
    // smufl-mapping `keyboardPedalUp`.
    (MAESTRO, '*', PedalGlyph::Release),
];

/// The pedal mark a character of a music font is, if any. The SMuFL rows are
/// unverified, like the other SMuFL rows.
pub(crate) fn pedal_glyph(font: &str, ch: char) -> Option<PedalGlyph> {
    if SMUFL_FONTS.contains(&font) {
        return match ch {
            '\u{E650}' => Some(PedalGlyph::Ped),     // keyboardPedalPed
            '\u{E655}' => Some(PedalGlyph::Release), // keyboardPedalUp
            _ => None,
        };
    }
    PEDAL_GLYPHS
        .iter()
        .find(|(name, glyph, _)| *name == font && *glyph == ch)
        .map(|row| row.2)
}

/// The pedal mark a text consists of: one visible character, in a music font.
pub(crate) fn pedal_text(chunks: &[Chunk]) -> Option<PedalGlyph> {
    let mut visible = chunks
        .iter()
        .flat_map(|chunk| chunk.text.chars().map(move |ch| (chunk, ch)))
        .filter(|(_, ch)| !ch.is_whitespace());
    let (chunk, ch) = visible.next()?;
    if visible.next().is_some() || !chunk.is_music() {
        return None;
    }
    pedal_glyph(&chunk.font, ch)
}

/// Puts each entry's articulations, fermata, tremolo, ornament, arpeggio,
/// fingering and pedal mark on its event. A mark is dropped when its definition, its font or
/// its glyph is unknown, when it is hidden, or when its entry became no event
/// of its own (a grace). A rest takes a fermata and a pedal mark, which is a
/// direction, and nothing else. A chord
/// keeps the first tremolo, ornament, arpeggio and fermata by stacking order,
/// and a note the first fingering.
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
        // A pedal mark is a direction, so a rest holds it as a chord does.
        if let Some(glyph) = char::from_u32(code).and_then(|ch| pedal_glyph(&font, ch)) {
            score.parts[addr.part].staves[addr.staff].measures[addr.measure].voices[addr.voice]
                .events[addr.event]
                .directions_mut()
                .push(Direction {
                    kind: match glyph {
                        PedalGlyph::Ped => DirectionKind::PedalDown { line: false },
                        PedalGlyph::Release => DirectionKind::PedalUp,
                    },
                    placement: None,
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                });
            continue;
        }
        let Some(symbol) = GLYPHS
            .iter()
            .find(|(fonts, codes, _)| fonts.contains(&font.as_str()) && codes.contains(&code))
            .map(|row| row.2)
        else {
            continue;
        };

        // The engraver draws a mark above unless the source says below.
        let placement =
            (def.text_of("autoVertMode") == Some("belowEntry")).then_some(Placement::Below);
        let events = &mut score.parts[addr.part].staves[addr.staff].measures[addr.measure].voices
            [addr.voice]
            .events;
        match (&mut events[addr.event], symbol) {
            (Event::Chord(chord), Symbol::Articulations(marks)) => {
                chord.articulations.extend_from_slice(marks);
            }
            (Event::Chord(chord), Symbol::Fermata(shape)) => {
                chord.fermata.get_or_insert(Fermata { shape, placement });
            }
            (Event::Chord(chord), Symbol::Tremolo(strokes)) => {
                chord.tremolo.get_or_insert(Tremolo::single(strokes));
            }
            (Event::Chord(chord), Symbol::Ornament(kind)) => {
                chord.ornament.get_or_insert(Ornament {
                    placement,
                    ..Ornament::new(kind)
                });
            }
            (Event::Chord(chord), Symbol::Arpeggio) if def.flag("copyMode") => {
                chord
                    .arpeggio
                    .get_or_insert(Arpeggio::Rolled { direction: None });
            }
            // The finger goes on the top note, where Finale draws it.
            (Event::Chord(chord), Symbol::Fingering) => {
                if let Some(note) = chord.notes.last_mut()
                    && let Some(digit) = char::from_u32(code)
                {
                    note.fingering.get_or_insert(Fingering {
                        text: digit.to_string(),
                        placement,
                    });
                }
            }
            (Event::Rest(rest), Symbol::Fermata(shape)) => {
                rest.fermata.get_or_insert(Fermata { shape, placement });
            }
            (Event::Chord(_), Symbol::Arpeggio) | (Event::Rest(_), _) => {}
        }
    }
}

/// A model event's address: an [`EntryAddr`](crate::entries::EntryAddr) without
/// the note ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EventAt {
    pub(crate) part: usize,
    pub(crate) staff: usize,
    pub(crate) measure: usize,
    pub(crate) voice: usize,
    pub(crate) event: usize,
}

/// The event a measure-anchored item hangs on, and its offset from that
/// event's onset. `staff` is a Finale staff number; `layer` is 1 to 4, or
/// `None` for any layer; `measure` is a model index and `edu` the position in
/// the measure. `None` when the staff or the measure is not in the score.
///
/// The item lands on the event with the largest onset at or before `edu`. Every
/// event counts, hidden ones too, because Finale matches an item to an entry by
/// position alone. A position before every onset lands on the first event.
pub(crate) fn anchor(
    score: &Score,
    staff_map: &StaffMap,
    staff: i32,
    measure: usize,
    layer: Option<u8>,
    edu: i64,
) -> Option<(EventAt, Beats)> {
    let addr = staff_map.staves.get(&staff)?;
    let measures = &score.parts[addr.part].staves[addr.staff].measures;
    let this = measures.get(measure)?;
    // A metre is stated only where it changes.
    let time = measures[..=measure]
        .iter()
        .rev()
        .find_map(|measure| measure.attributes.time.as_ref())?;
    // Voices run in ascending number, so the first is the lowest.
    let voice = layer
        .and_then(|layer| this.voices.iter().position(|voice| voice.number == layer))
        .or_else(|| this.voices.iter().position(|voice| voice.number == 1))
        .or_else(|| (!this.voices.is_empty()).then_some(0))?;
    let events = &this.voices[voice].events;
    events.first()?;

    let target = Beats::new(edu, 4096);
    let mut onset = Beats::from_integer(0);
    let mut landed = (0, onset);
    for (index, event) in events.iter().enumerate() {
        if onset > target {
            break;
        }
        landed = (index, onset);
        onset += event.whole_notes(time);
    }
    let at = EventAt {
        part: addr.part,
        staff: addr.staff,
        measure,
        voice,
        event: landed.0,
    };
    Some((at, target - landed.1))
}

/// What a music font's character reads as in a dynamic: its letters, or none
/// for a space. `None` for a character no dynamic uses.
fn dynamic_letters(font: &str, ch: char) -> Option<&'static str> {
    if SMUFL_FONTS.contains(&font) {
        // SMuFL's dynamics glyphs, which are named for the letters they draw.
        return Some(match ch as u32 {
            0xE520 => "p",
            0xE521 => "m",
            0xE522 => "f",
            0xE523 => "r",
            0xE524 => "s",
            0xE525 => "z",
            0xE526 => "n",
            0xE527 => "pppppp",
            0xE528 => "ppppp",
            0xE529 => "pppp",
            0xE52A => "ppp",
            0xE52B => "pp",
            0xE52C => "mp",
            0xE52D => "mf",
            0xE52E => "pf",
            0xE52F => "ff",
            0xE530 => "fff",
            0xE531 => "ffff",
            0xE532 => "fffff",
            0xE533 => "ffffff",
            0xE534 => "fp",
            0xE535 => "fz",
            0xE536 => "sf",
            0xE537 => "sfp",
            0xE538 => "sfpp",
            0xE539 => "sfz",
            0xE53A => "sfzp",
            0xE53B => "sffz",
            0xE53C => "rf",
            0xE53D => "rfz",
            0x20 => "",
            _ => return None,
        });
    }
    if ![MAESTRO, BROADWAY_COPYIST, ENGRAVER_FONT_SET].contains(&font) {
        return None;
    }
    // The three legacy fonts put the dynamics on the same code points.
    Some(match ch as u32 {
        184 => "ppp",
        185 => "pp",
        112 => "p",
        80 => "mp",
        70 => "mf",
        102 => "f",
        196 => "ff",
        236 => "fff",
        235 => "ffff",
        83 => "sf",
        141 => "sfz",
        32 => "",
        _ => return None,
    })
}

/// The dynamic a text spells, with any words of the text font before or after
/// it ("subito p"), and whether the text holds nothing else. `None` when no
/// character decodes.
fn dynamic(chunks: &[Chunk]) -> Option<(String, bool)> {
    let mut out = String::new();
    // Whether `out` ends in letters, which the next letters continue.
    let mut in_letters = false;
    let mut decoded = false;
    let mut only_glyphs = true;
    for chunk in chunks {
        if chunk.is_music() {
            for ch in chunk.text.chars() {
                match dynamic_letters(&chunk.font, ch) {
                    Some("") => {}
                    Some(letters) => {
                        if !in_letters && !out.is_empty() {
                            out.push(' ');
                        }
                        out.push_str(letters);
                        in_letters = true;
                        decoded = true;
                    }
                    None => only_glyphs = false,
                }
            }
        } else if !chunk.text.trim().is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(chunk.text.trim());
            in_letters = false;
            only_glyphs = false;
        }
    }
    decoded.then_some((out, only_glyphs))
}

/// Text-font characters that Finale draws as a frame round a rehearsal mark
/// (smufl-mapping `enclosureClosed`), by font with spaces removed.
const FRAME_CHARACTERS: &[(&str, char)] =
    &[("FinaleCopyistText", '~'), ("BroadwayCopyistText", '~')];

/// What the `n`th (from 1) auto-sequenced rehearsal mark of a definition
/// prints, or `None` for a style that is not sequenced. `measure` is the
/// measure's number, which `measNum` prints. Past Z the letter repeats (AA,
/// BB, ...); Finale's own rule there is unverified.
fn rehearsal_value(style: &str, n: u32, measure: i32) -> Option<String> {
    match style {
        "letters" => {
            let letter = char::from(b'A' + ((n - 1) % 26) as u8);
            Some(letter.to_string().repeat((n - 1) as usize / 26 + 1))
        }
        "numbers" => Some(n.to_string()),
        "measNum" => Some(measure.to_string()),
        _ => None,
    }
}

/// The text each auto-sequenced rehearsal mark prints, by (definition,
/// measure). A definition counts once per measure, so staff-list copies share
/// a value; a hidden mark takes its number and a part-only one does not.
/// musxdom documents neither rule and no local file tells them apart.
fn rehearsal_values(enigma: &Enigma) -> HashMap<(i32, i32), String> {
    let mut count: HashMap<i32, u32> = HashMap::new();
    let mut values = HashMap::new();
    for (&(measure, _), assign) in enigma.others_of("measExprAssign") {
        if assign.text_of("showStaffList") == Some("partOnly") {
            continue;
        }
        let Some(id) = assign.small("textExprID") else {
            continue;
        };
        let Some(style) = enigma
            .other("textExprDef", id, 0)
            .and_then(|def| def.text_of("rehearsalMarkStyle"))
        else {
            continue;
        };
        if values.contains_key(&(id, measure)) {
            continue;
        }
        let n = count.entry(id).or_insert(0);
        *n += 1;
        if let Some(value) = rehearsal_value(style, *n, measure) {
            values.insert((id, measure), value);
        }
    }
    values
}

/// Puts each text expression on the event of its staff and measure that
/// Finale would attach it to. An expression is dropped when any record on the
/// way to its text is missing, when it is hidden or for a part only, when it
/// hangs on a grace, when no event can take it, and when its text is empty.
pub(crate) fn expressions(
    enigma: &Enigma,
    staff_map: &StaffMap,
    scale: Option<f64>,
    score: &mut Score,
) {
    // The score's first and last staves, which a staff number of -1 and -2
    // name.
    let listed: Vec<i32> = enigma
        .others_of("instUsed")
        .filter(|((cmper, _), _)| *cmper == 0)
        .filter_map(|(_, record)| record.small("inst"))
        .filter(|staff| staff_map.staves.contains_key(staff))
        .collect();

    let rehearsal_values = rehearsal_values(enigma);

    for (&(cmper, _), assign) in enigma.others_of("measExprAssign") {
        if assign.flag("hidden")
            || assign.text_of("showStaffList") == Some("partOnly")
            || assign
                .small("graceNoteIndex")
                .is_some_and(|index| index > 0)
        {
            continue;
        }
        let Some(staff) = (match assign.small("staffAssign") {
            Some(-1) => listed.first().copied(),
            Some(-2) => listed.last().copied(),
            staff => staff,
        }) else {
            continue;
        };
        let Some((def_id, def)) = assign
            .small("textExprID")
            .and_then(|id| enigma.other("textExprDef", id, 0).map(|def| (id, def)))
        else {
            continue;
        };
        // The text expression's number is not its key but the `textID` of the
        // text block the key names.
        let Some(raw) = def
            .small("textIDKey")
            .and_then(|key| enigma.other("textBlock", key, 0))
            .and_then(|block| block.small("textID"))
            .and_then(|id| enigma.text("expression", id))
        else {
            continue;
        };
        let category = def
            .small("categoryID")
            .and_then(|id| enigma.other("markingsCategory", id, 0));
        let kind = category.and_then(|category| category.text_of("categoryType"));

        // `^rehearsal()` is replaced before the text is split into runs, so
        // the value takes the style of the run it sits in.
        let replaced;
        let raw = if kind == Some("rehearsalMarks") {
            let value = rehearsal_values
                .get(&(def_id, cmper))
                .map_or("", String::as_str);
            replaced = raw.replace("^rehearsal()", value);
            replaced.as_str()
        } else {
            raw
        };
        let runs = text::chunks(raw, enigma);
        let (words, metronome) = match kind {
            Some("rehearsalMarks") => {
                let mut framed = false;
                let mut text = String::new();
                for chunk in runs.iter().filter(|chunk| !chunk.is_music()) {
                    for ch in chunk.text.chars() {
                        if FRAME_CHARACTERS.contains(&(chunk.font.as_str(), ch)) {
                            framed = true;
                        } else {
                            text.push(ch);
                        }
                    }
                }
                let text = text::line_breaks_as_spaces(&text).trim().to_owned();
                // The definition's own enclosure record wins over a frame
                // character. `sides` is musxdom's `Shape`; shapes the model
                // does not draw read as a rectangle.
                let enclosure = match def
                    .flag("newEnclosure")
                    .then(|| enigma.other("textExpressionEnclosure", def_id, 0))
                    .flatten()
                {
                    Some(record) => match record.small("sides") {
                        Some(2) => Enclosure::Circle,
                        Some(sides) if sides == 1 || sides >= 3 => Enclosure::Rectangle,
                        _ => Enclosure::None,
                    },
                    None if framed => Enclosure::Rectangle,
                    None => Enclosure::None,
                };
                (
                    (!text.is_empty()).then_some(DirectionKind::Rehearsal { text, enclosure }),
                    None,
                )
            }
            Some("dynamics") => (
                dynamic(&runs)
                    .map(|(letters, _)| DirectionKind::Dynamic(letters))
                    .or_else(|| text::words(&runs, scale)),
                None,
            ),
            // A caesura glyph, or letters in a music font, with no category
            // to say which.
            Some("misc") => (
                dynamic(&runs)
                    .filter(|(_, only_glyphs)| *only_glyphs)
                    .map(|(letters, _)| DirectionKind::Dynamic(letters))
                    .or_else(|| text::words(&runs, scale)),
                None,
            ),
            Some("tempoMarks" | "tempoAlts") => text::tempo(&runs, scale),
            _ => (text::words(&runs, scale), None),
        };
        if words.is_none() && metronome.is_none() {
            continue;
        }

        let side = if def.flag("useCategoryPos") {
            category.and_then(|category| category.text_of("vertAlign"))
        } else {
            def.text_of("vertMeasExprAlign")
        };
        let placement = match side {
            Some(side) if side.starts_with("above") => Some(Placement::Above),
            Some(side) if side.starts_with("below") => Some(Placement::Below),
            _ => None,
        };

        let layer = assign
            .small("layer")
            .and_then(|layer| u8::try_from(layer).ok())
            .filter(|layer| *layer > 0);
        let Some((at, offset)) = usize::try_from(cmper - 1).ok().and_then(|measure| {
            let edu = i64::from(assign.small("horzEduOff").unwrap_or(0));
            anchor(score, staff_map, staff, measure, layer, edu)
        }) else {
            continue;
        };
        // The metronome comes after the words it belongs to; the engraver sets
        // it there whatever the order.
        let directions = score.parts[at.part].staves[at.staff].measures[at.measure].voices
            [at.voice]
            .events[at.event]
            .directions_mut();
        for kind in words.into_iter().chain(metronome) {
            directions.push(Direction {
                kind,
                placement,
                source_height: None,
                offset,
                shift: 0,
                align: None,
            });
        }
    }
}

/// Chord quality by the text of its suffix, and whether the quality's own
/// spelling is kept as `Harmony::text`. Finale's chord suffixes are free text,
/// so the quality is read from how the suffix is spelled; text that no row
/// names is `Other` and keeps its spelling.
const CHORD_SUFFIXES: &[(&[&str], ChordKind, bool)] = &[
    (&["7"], ChordKind::Dominant, false),
    (&["6"], ChordKind::MajorSixth, false),
    (&["9"], ChordKind::DominantNinth, false),
    (&["13"], ChordKind::Dominant13th, false),
    (&["m", "min", "mi"], ChordKind::Minor, true),
    (
        &["min7", "mi7", "m7", "-7", "\u{2013}7"],
        ChordKind::MinorSeventh,
        true,
    ),
    (&["maj7", "ma7"], ChordKind::MajorSeventh, true),
    (&["dim"], ChordKind::Diminished, true),
    (&["dim7"], ChordKind::DiminishedSeventh, true),
    (
        &["min7(b5)", "mi7(b5)", "m7(b5)"],
        ChordKind::HalfDiminished,
        true,
    ),
    (&["+7"], ChordKind::AugmentedSeventh, true),
    (&["min6"], ChordKind::MinorSixth, true),
    (&["min9", "m9"], ChordKind::MinorNinth, true),
    (&["min11"], ChordKind::Minor11th, true),
    (&["maj9"], ChordKind::MajorNinth, true),
    (&["sus4", "sus"], ChordKind::SuspendedFourth, true),
    (&["5"], ChordKind::Power, true),
];

/// Puts each chord symbol on the event of its staff and measure that Finale
/// would attach it to. The root and bass are scale degrees of the staff's
/// written key, spelled the way a note's pitch is. A symbol is dropped when no
/// event can take it or when the suffix it names has no record.
pub(crate) fn harmonies(enigma: &Enigma, staff_map: &StaffMap, score: &mut Score) {
    for (&(staff, measure, _), assign) in enigma.details_of("chordAssign") {
        let Some((at, offset)) = usize::try_from(measure - 1).ok().and_then(|measure| {
            let edu = i64::from(assign.small("horzEdu").unwrap_or(0));
            anchor(score, staff_map, staff, measure, None, edu)
        }) else {
            continue;
        };
        let spelling = staff_map.staves[&staff].spelling[at.measure];
        let key = Key::Fifths(spelling.fifths);
        let note = |degree: &str, alter: &str| {
            let step =
                Step::from_diatonic_index(spelling.tonic + assign.small(degree).unwrap_or(0));
            HarmonyNote {
                step,
                alter: (assign.small(alter).unwrap_or(0) + i32::from(key.alteration(step))) as i8,
            }
        };

        // One element per symbol: a number, or a character of its font. A music
        // font's character is a glyph, not part of the name.
        let mut suffix = String::new();
        if let Some(id) = assign.small("suffix").filter(|id| *id != 0) {
            let mut elements = enigma
                .others_of("chordSuffix")
                .filter(|((cmper, _), _)| *cmper == id)
                .peekable();
            if elements.peek().is_none() {
                continue;
            }
            for (_, element) in elements {
                let Some(code) = element.small("suffix") else {
                    continue;
                };
                let font = enigma
                    .other("fontName", element.small("fontID").unwrap_or(0), 0)
                    .and_then(|record| record.text_of("name"))
                    .map(|name| name.split_whitespace().collect::<String>())
                    .unwrap_or_default();
                if text::is_music_font(&font) {
                    continue;
                }
                suffix.push_str(match element.text_of("prefix") {
                    Some("minus") => "-",
                    Some("plus") => "+",
                    Some("sharp") => "#",
                    Some("flat") => "b",
                    _ => "",
                });
                if element.flag("isNumber") {
                    suffix.push_str(&code.to_string());
                } else if code == 209 {
                    // The chord text font's flat sign, as `m7(b5)` spells it.
                    suffix.push('b');
                } else if let Some(ch) = u32::try_from(code).ok().and_then(char::from_u32) {
                    suffix.push(ch);
                }
            }
        }

        let (kind, text) = if suffix.is_empty() {
            (ChordKind::Major, None)
        } else {
            match CHORD_SUFFIXES
                .iter()
                .find(|(spellings, _, _)| spellings.contains(&suffix.as_str()))
            {
                Some(&(_, kind, keep)) => (kind, keep.then_some(suffix)),
                None => (ChordKind::Other, Some(suffix)),
            }
        };
        let harmony = Harmony {
            root: note("rootScaleNum", "rootAlter"),
            kind,
            text,
            bass: assign
                .flag("showAltBass")
                .then(|| note("bassScaleNum", "bassAlter")),
            degrees: Vec::new(),
        };
        score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].events
            [at.event]
            .directions_mut()
            .push(Direction {
                kind: DirectionKind::Harmony(harmony),
                placement: None,
                source_height: None,
                offset,
                shift: 0,
                align: None,
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_rehearsal_letters_run_past_z_by_repeating() {
        let letters = |n| rehearsal_value("letters", n, 1).unwrap();
        assert_eq!(letters(1), "A");
        assert_eq!(letters(26), "Z");
        assert_eq!(letters(27), "AA");
        assert_eq!(letters(52), "ZZ");
        assert_eq!(letters(53), "AAA");
    }

    #[test]
    fn marks_rehearsal_numbers_and_measure_numbers() {
        assert_eq!(rehearsal_value("numbers", 3, 40).as_deref(), Some("3"));
        assert_eq!(rehearsal_value("measNum", 3, 40).as_deref(), Some("40"));
        assert_eq!(rehearsal_value("other", 3, 40), None);
    }
}
