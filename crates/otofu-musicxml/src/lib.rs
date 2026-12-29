//! MusicXML import and export for Otofu.
//!
//! Reads MusicXML 4.x `score-partwise` and `score-timewise` documents into [`otofu_model::Score`].
//! The reader keeps what a user could edit — pitches, written durations,
//! voices, clefs, keys, metres, barlines and the beaming as written — and drops
//! the layout a MusicXML file carries, such as positions, stem lengths and
//! spacing, because the engraver recomputes all of those. The page size,
//! margins, staff size, lyric size and family, line widths and grace-note
//! size a file's `<defaults>` declares, and the
//! distances it sets its staves and systems apart by, are the exception: the
//! `*_with_layout` functions return them beside the score, as
//! [`otofu_format::SourceLayout`], for a caller to fold into its own layout settings.
//! The staff sizes a file restates where a page opens go into the score's
//! measures instead (`Measure::staff_size`), as ratios to the first measure's.
//!
//! [`write_score`] and [`write_mxl`] write a score back as MusicXML 4.0
//! `score-partwise`, plain or in a compressed `.mxl` container. Reading the
//! output gives the same score, and the output validates against the 4.0
//! schema. It writes the page settings it is given, and the breaks the score
//! itself holds. It leaves out playback data (`<sound>` only names the
//! instrument a part changes to), engraved positions, the breaks an engraver
//! chose and the cue-note size. `docs/formats.md` in the repository lists
//! these, and the model states that no MusicXML maps back to.
//!
//! ```
//! # fn main() -> Result<(), otofu_musicxml::MusicXmlError> {
//! let xml = r#"<score-partwise version="4.0">
//!   <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
//!   <part id="P1"><measure number="1">
//!     <attributes><divisions>1</divisions></attributes>
//!     <note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration></note>
//!   </measure></part>
//! </score-partwise>"#;
//! let score = otofu_musicxml::parse_score(xml)?;
//! assert_eq!(score.parts[0].name.as_deref(), Some("Piano"));
//! # Ok(())
//! # }
//! ```
//!
//! # What the reader does not do yet
//!
//! * Onsets are not reconstructed. `<backup>` and `<forward>` move a cursor,
//!   and whatever they skip is held open with rests that are not printed, so a
//!   voice entering mid-measure keeps its offset. What the model does not have
//!   is an onset a voice could simply state, so an edit that lengthens one
//!   event has to mend the padding around it.
//! * A `<notehead>` naming a shape outside the eight the engraver draws — a
//!   back-slashed head, an arrowhead, a cluster — is written as an ordinary
//!   head rather than dropping the note.
//! * A metre given as several `<beats>`/`<beat-type>` pairs — `3/4 + 2/8` —
//!   states two metres at once and cannot be spelled; the first pair is read
//!   and the rest ignored. An additive numerator, `3+2/8`, is read in full.
//! * A file whose durations were captured from a performance, not notated, is
//!   not quantised as a MIDI import is. Where a note has no `<type>`, its ends
//!   are only moved to the nearest sixteenth, or down to a sixty-fourth beside a
//!   shorter note, which keeps the bars full but can leave many short rests and
//!   ties.
//! * A chord whose heads are split across two staves — a voicing that crosses
//!   a piano's hands — is read as one chord per staff rather than as a single
//!   chord with a stem on each staff; the model has no notion of a chord that
//!   spans staves. A head that cannot share the voice its source named at
//!   that moment, because that voice already holds something else there,
//!   goes into another voice of the same staff instead. An own note written
//!   at the same moment as a crossed head becomes a second voice rather than
//!   joining it.
//! * A beam written across the two staves is read into the voice of the
//!   staff its first member is written on, its crossed notes marked to be
//!   drawn on the other. Only the notes move: a crossed note's ties, slurs
//!   and directions stay anchored on the staff whose voice holds it. A rest
//!   inside such a group stays on its own written staff unless it carries a
//!   `<beam>` itself; then it is read into the group's voice and drawn on
//!   that voice's staff, since a rest is never shifted.
//! * Where, in a bar, notes would land late behind another voice of the same
//!   number on their staff, the notes of that number between two `<backup>`s
//!   are one voice, and the voices take staves from the top down in the order
//!   written; a note on another staff than its voice's is marked to be drawn
//!   there. This is how a crossing with no beam written over it is read. With
//!   no such collision every note stays on the staff it names.
//!
//! Anything else the reader does not understand is skipped rather than
//! rejected, so unknown or future elements do not fail an import. Malformed XML
//! and documents that cannot be interpreted at all are errors.

mod convert;
mod error;
mod layout;
mod lengths;
mod mxl;
mod spanner;
mod tree;
mod write;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use otofu_format::{Format, FormatError, Imported, SourceLayout};
use otofu_model::{
    Accidental, BarStaff, Id, Key, NotePlacement, Pitch, QuarterForm, Score, SpannerKind, Step,
    TimeSignature, read_bar_through,
};

pub use error::MusicXmlError;

/// MusicXML as a [`Format`] a front end can find through a registry.
pub struct MusicXml;

/// The one [`MusicXml`] a registry holds.
pub static FORMAT: MusicXml = MusicXml;

impl Format for MusicXml {
    fn id(&self) -> &'static str {
        "musicxml"
    }

    fn name(&self) -> &'static str {
        "MusicXML"
    }

    fn reads(&self) -> &'static [&'static str] {
        &["musicxml", "xml", "mxl"]
    }

    fn writes(&self) -> &'static [&'static str] {
        &["musicxml", "mxl"]
    }

    fn read(&self, bytes: &[u8]) -> Result<Imported, FormatError> {
        Ok(parse_bytes_with_layout(bytes)?)
    }

    fn write(
        &self,
        score: &Score,
        layout: &SourceLayout,
        extension: &str,
    ) -> Result<Vec<u8>, FormatError> {
        match extension.to_ascii_lowercase().as_str() {
            "musicxml" => Ok(write_score(score, layout).into_bytes()),
            "mxl" => Ok(write_mxl(score, layout)),
            _ => Err(format!("MusicXML cannot write .{extension} files").into()),
        }
    }
}

/// The score as a MusicXML 4.0 `score-partwise` document.
///
/// `layout` gives the `<defaults>`, and a `SourceLayout::default()` writes none.
pub fn write_score(score: &Score, layout: &SourceLayout) -> String {
    write::score(score, layout)
}

/// The same document in a compressed `.mxl` container.
pub fn write_mxl(score: &Score, layout: &SourceLayout) -> Vec<u8> {
    write::mxl(score, layout)
}

/// Reads a MusicXML document held in memory.
///
/// # Errors
///
/// Returns an error if the XML is malformed, if the document is neither a
/// `score-partwise` nor a `score-timewise` score, if it contains a duration that cannot be
/// interpreted, or if a note gives no length at all.
pub fn parse_score(xml: &str) -> Result<Score, MusicXmlError> {
    Ok(parse_score_with_layout(xml)?.score)
}

/// Reads a MusicXML document held in memory, together with the page size,
/// margins and staff space its `<defaults>` declares, and whether any
/// measure carries a system or page break of its own.
///
/// # Errors
///
/// Returns an error if the XML is malformed, if the document is neither a
/// `score-partwise` nor a `score-timewise` score, if it contains a duration that cannot be
/// interpreted, or if a note gives no length at all.
pub fn parse_score_with_layout(xml: &str) -> Result<Imported, MusicXmlError> {
    // A byte order mark survives a UTF-8 decode and would otherwise be read as
    // character data in front of the root element.
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let root = tree::parse_document(xml)?.into_partwise();
    let (mut score, curves, keys) = convert::score_from_root(&root)?;
    let mut source_layout = layout::read_source_layout(&root);
    source_layout.system_breaks = layout::has_system_breaks(&score);
    source_layout.states_pages = source_layout.system_breaks && !written_by_otofu(&root);
    layout::read_page_sizes(&root, &mut score, source_layout.staff_scale.unwrap_or(1.0));
    // Before the curves are joined, not after: an end names what it connects
    // by id, and nothing carries one until the score adopts it. Nothing
    // outside the model should ever see an unassigned id, and `gather` assigns
    // again for the spanners it builds.
    score.assign_ids();
    spanner::gather(&mut score, curves);
    // An export of Otofu's states what each note is and what it prints, and
    // must read back as it was written. Needs the ties.
    pitch_by_sign(&mut score, &keys, written_by_otofu(&root));
    // Ties and slurs are paired first, so that only their outer ends move.
    lengths::write_out(&mut score);
    // Some programs write alterations and leave the signs to whatever reads
    // the file. Where even one is stated, the file has made its own choice, as
    // an export of Otofu's has, which must read back as it was written. Needs
    // the ties, since a note tied to takes none.
    if !states_an_accidental(&root) && !written_by_otofu(&root) {
        score.read_signs(QuarterForm::default(), |note, sign| note.accidental = sign);
    }
    Ok(Imported {
        score,
        layout: source_layout,
    })
}

/// Some programs print a quarter-tone sign over an `<alter>` that is missing or
/// in whole semitones, which cannot have meant it. The sign then says the pitch:
/// of its own note, and of the notes tied to that one or unsigned after it on
/// its line of the bar that state what it states, since they print nothing and
/// so read as it. In a key, over a `<key-alter>` of that kind (`keys`), it says
/// the pitch of the unsigned notes on its step, in every octave, that state what
/// the key states and have no sign before them on their line of the bar. An
/// `<alter>` of a quarter tone is kept, whatever the sign, and the five signs of
/// whole semitones are never read this way.
///
/// With `as_written` no pitch changes, but the marks `read_pitched_note` left
/// are still taken off.
fn pitch_by_sign(score: &mut Score, keys: &[convert::OverruledKeys], as_written: bool) {
    // The walk asks for each staff's key, for a value not looked at here:
    // `keys` has what a key can add.
    let key = Key::default();
    for (part, keys) in score.parts.iter_mut().zip(keys) {
        let tied: HashMap<Id, Id> = part
            .spanners
            .iter()
            .filter(|spanner| spanner.kind == SpannerKind::Tie)
            .map(|tie| (tie.to, tie.from))
            .collect();
        // For each note a sign has named: the pitch the file stated for it and
        // the alteration it took instead.
        let mut taken: HashMap<Id, (Pitch, i8)> = HashMap::new();
        let mut times = vec![TimeSignature::new(4, 4); part.staves.len()];
        // Of the key in force on each staff.
        let mut overruled: Vec<&[(Step, i8, i8)]> = vec![&[]; part.staves.len()];
        let bars = part.staves.iter().map(|staff| staff.measures.len()).max();
        for index in 0..bars.unwrap_or(0) {
            for (at, (staff, time)) in part.staves.iter().zip(&mut times).enumerate() {
                let Some(measure) = staff.measures.get(index) else {
                    continue;
                };
                if let Some(stated) = &measure.attributes.time {
                    *time = stated.clone();
                }
                if measure.attributes.key.is_some() {
                    overruled[at] = keys.get(&(index, at)).map_or(&[], Vec::as_slice);
                }
            }
            let mut bar: Vec<BarStaff> = part
                .staves
                .iter_mut()
                .zip(&times)
                .enumerate()
                .filter_map(|(staff, (held, time))| {
                    let measure = held.measures.get_mut(index)?;
                    Some(BarStaff {
                        staff,
                        measure,
                        key: &key,
                        time,
                    })
                })
                .collect();
            // The lines of this bar on which only a sign has said the pitch.
            let mut named: HashMap<(usize, Step, i8), (Pitch, i8)> = HashMap::new();
            // Those with a sign of any kind, which holds there over the key.
            let mut signed: HashSet<(usize, Step, i8)> = HashSet::new();
            read_bar_through(&mut bar, &HashSet::new(), |note, staff, _| {
                let Some(pitch) = note.pitch() else { return };
                let line = (staff, pitch.step, pitch.octave);
                // See `read_pitched_note`.
                let unread =
                    note.accidental.is_none() && std::mem::take(&mut note.accidental_parentheses);
                if as_written {
                    return;
                }
                let sign = note.accidental.map(Accidental::quarters);
                if sign.is_some() || unread {
                    signed.insert(line);
                }
                // The ten signs of quarter tones are those of an odd count, as
                // is an `<alter>` that states one.
                let source = match sign {
                    Some(sign) if sign % 2 != 0 && pitch.alter_quarters % 2 == 0 => {
                        named.insert(line, (pitch, sign));
                        Some((pitch, sign))
                    }
                    // A tied note reads as the one it comes from, not as its bar
                    // or its key.
                    None if !unread => match tied.get(&note.id) {
                        Some(from) => taken.get(from).copied(),
                        None => named.get(&line).copied().or_else(|| {
                            let &(_, stated, sign) = overruled[staff]
                                .iter()
                                .find(|&&(step, ..)| step == pitch.step)
                                .filter(|_| !signed.contains(&line))?;
                            Some((Pitch::altered(pitch.step, stated, pitch.octave), sign))
                        }),
                    },
                    _ => {
                        named.remove(&line);
                        None
                    }
                };
                if let Some((stated, alter_quarters)) = source
                    && stated == pitch
                {
                    note.placement = NotePlacement::Pitched(Pitch {
                        alter_quarters,
                        ..pitch
                    });
                    taken.insert(note.id, (stated, alter_quarters));
                }
            });
        }
    }
}

/// Whether any note under `element` has a printed accidental of its own.
fn states_an_accidental(element: &tree::Element) -> bool {
    element.name == "accidental" || element.children.iter().any(states_an_accidental)
}

fn written_by_otofu(root: &tree::Element) -> bool {
    root.child("identification")
        .and_then(|identification| identification.child("encoding"))
        .and_then(|encoding| encoding.child_text("software"))
        == Some(write::SOFTWARE)
}

/// Reads a MusicXML document held as a compressed `.mxl` container.
///
/// Takes the score `META-INF/container.xml` names in its first `<rootfile>`;
/// where the container is missing or names none, the first `.musicxml` or
/// `.xml` entry outside `META-INF/` is read instead.
///
/// # Errors
///
/// Returns an error if the bytes are not a readable zip archive, if no entry
/// in it can be identified as the score, if that entry is neither UTF-8 nor
/// UTF-16 text, or for any reason [`parse_score`] does.
pub fn parse_mxl(bytes: &[u8]) -> Result<Score, MusicXmlError> {
    Ok(parse_mxl_with_layout(bytes)?.score)
}

/// Reads a MusicXML document held as a compressed `.mxl` container, together
/// with the page size, margins and staff space its `<defaults>` declares. See
/// [`parse_mxl`] for how the score entry is located.
///
/// # Errors
///
/// Returns an error if the bytes are not a readable zip archive, if no entry
/// in it can be identified as the score, if that entry is neither UTF-8 nor
/// UTF-16 text, or for any reason [`parse_score_with_layout`] does.
pub fn parse_mxl_with_layout(bytes: &[u8]) -> Result<Imported, MusicXmlError> {
    let xml = mxl::score_text(bytes)?;
    parse_score_with_layout(&xml)
}

/// Reads a MusicXML document held in memory as the bytes of a file: a
/// compressed `.mxl` container, recognised by the zip signature, or plain
/// MusicXML text in UTF-8 or UTF-16 with a byte order mark.
///
/// # Errors
///
/// Returns an error if plain text is neither UTF-8 nor UTF-16, or for any
/// reason [`parse_score`] or [`parse_mxl`] does.
pub fn parse_bytes(bytes: &[u8]) -> Result<Score, MusicXmlError> {
    Ok(parse_bytes_with_layout(bytes)?.score)
}

/// Reads a MusicXML document held in memory as the bytes of a file, together
/// with the page size, margins and staff space its `<defaults>` declares. See
/// [`parse_bytes`] for how the format is recognised.
///
/// # Errors
///
/// Returns an error if plain text is neither UTF-8 nor UTF-16, or for any
/// reason [`parse_score_with_layout`] or [`parse_mxl_with_layout`] does.
pub fn parse_bytes_with_layout(bytes: &[u8]) -> Result<Imported, MusicXmlError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return parse_mxl_with_layout(bytes);
    }
    let xml = mxl::decode_text(bytes).ok_or(MusicXmlError::Encoding)?;
    parse_score_with_layout(&xml)
}

/// Reads a MusicXML document from a `.musicxml`, `.xml` or `.mxl` file,
/// dispatching on the extension; anything else is read as uncompressed text.
///
/// # Errors
///
/// Returns an error if the file cannot be read, if plain text is neither
/// UTF-8 nor UTF-16, or for any reason [`parse_score`] or [`parse_mxl`] does.
pub fn read_file(path: &Path) -> Result<Score, MusicXmlError> {
    Ok(read_file_with_layout(path)?.score)
}

/// Reads a MusicXML document from a `.musicxml`, `.xml` or `.mxl` file,
/// together with the page size, margins and staff space its `<defaults>`
/// declares. See [`read_file`] for how the format is recognised.
///
/// # Errors
///
/// Returns an error if the file cannot be read, if plain text is neither
/// UTF-8 nor UTF-16, or for any reason [`parse_score_with_layout`] or
/// [`parse_mxl_with_layout`] does.
pub fn read_file_with_layout(path: &Path) -> Result<Imported, MusicXmlError> {
    let is_mxl = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mxl"));
    let bytes = std::fs::read(path)?;
    if is_mxl {
        return parse_mxl_with_layout(&bytes);
    }
    let xml = mxl::decode_text(&bytes).ok_or(MusicXmlError::Encoding)?;
    parse_score_with_layout(&xml)
}
