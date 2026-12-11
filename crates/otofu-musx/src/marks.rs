//! Marks on entries: Finale draws an articulation as one character of a font,
//! so what a mark is depends on both the font and the code point.

use otofu_model::{
    Arpeggio, Articulation, Beats, BreathShape, CaesuraShape, ChordKind, Direction, DirectionKind,
    Event, Fermata, FermataShape, Fingering, Harmony, HarmonyNote, Key, Ornament, OrnamentKind,
    Placement, Score, Step, Tremolo,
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

/// Puts each entry's articulations, fermata, tremolo, ornament, arpeggio and
/// fingering on its event. A mark is dropped when its definition, its font or
/// its glyph is unknown, when it is hidden, or when its entry became no event
/// of its own (a grace). A rest takes a fermata and nothing else. A chord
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

/// Puts each text expression on the event of its staff and measure that
/// Finale would attach it to. An expression is dropped when any record on the
/// way to its text is missing, when it is hidden or for a part only, when it
/// hangs on a grace, when no event can take it, when its text is empty, and
/// when it is a rehearsal mark, which is not read from Finale for now.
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
        let Some(def) = assign
            .small("textExprID")
            .and_then(|id| enigma.other("textExprDef", id, 0))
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

        let runs = text::chunks(raw, enigma);
        let kind = match kind {
            Some("rehearsalMarks") => continue,
            Some("dynamics") => dynamic(&runs)
                .map(|(letters, _)| DirectionKind::Dynamic(letters))
                .or_else(|| text::words(&runs, false, scale)),
            // A caesura glyph, or letters in a music font, with no category
            // to say which.
            Some("misc") => dynamic(&runs)
                .filter(|(_, only_glyphs)| *only_glyphs)
                .map(|(letters, _)| DirectionKind::Dynamic(letters))
                .or_else(|| text::words(&runs, false, scale)),
            Some("tempoMarks" | "tempoAlts") => text::words(&runs, true, scale),
            _ => text::words(&runs, false, scale),
        };
        let Some(kind) = kind else {
            continue;
        };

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
        score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].events
            [at.event]
            .directions_mut()
            .push(Direction {
                kind,
                placement,
                source_height: None,
                offset,
                shift: 0,
                align: None,
            });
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
