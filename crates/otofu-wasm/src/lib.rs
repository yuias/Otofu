//! Otofu's engine as it is reached from JavaScript.
//!
//! A shell over [`otofu_session`], and deliberately nothing more: every method
//! reads JSON, calls the session, and writes JSON back. What the JSON looks
//! like is pinned by tests in that crate, which run on the host and need no
//! browser.
//!
//! # Why JSON and not `serde-wasm-bindgen`
//!
//! An id is a `u64`, and `serde-wasm-bindgen` hands JavaScript a `BigInt` for
//! one. Every id a click gives back would then have to be converted before it
//! could be sent anywhere, in every caller. Through JSON an id is a plain
//! number. A page of drawing is about 140 KB of it on a fifteen-page sonata,
//! against 166 KB for the same page as SVG, so the encoding is not what to
//! optimise first — which is why it is worth staying simple until measured
//! against something that matters.
//!
//! # Fonts
//!
//! The front end fetches the font files and hands the bytes over at startup,
//! so there is no callback into the engine and nothing asynchronous inside it.
//! Text is measured against the faces it hands over, and a document opened
//! with none falls back to [`NominalText`] rather than refusing: a score whose
//! only text is a title still engraves, merely approximately.
//!
//! The browser draws the text itself, in the same files, so it has to be told
//! what they turned out to be. That is [`Otofu::text_fonts`]: the family names
//! to register and the cap height the sizes in the drawing list were measured
//! against.
//!
//! The library also holds the music font, so that a PDF can embed it.

use otofu_document::{Document, Origin, source_layout_of};
use otofu_drawlist::{Point, Rect};
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::{MarkRole, Source};
use otofu_font::{FontLibrary, SmuflFont, TextFont};
use otofu_model::{
    Accidental, Articulation, Clef, Command, Ensemble, Hairpin, Id, Instrument, Key, NameLanguage,
    NoteValue, NoteheadShape, QuarterForm, TimeSignature, TupletRatio, instrument, read_groups,
};
use otofu_session::{
    Aim, BarChange, BarRange, ChordMark, EntryMode, KeyEntry, KeyEvent, LengthKey, LengthStep,
    Lengths, LineGrip, LineKind, LineStop, MarkChange, NewDocument, PartEdit, Pressed, Session,
    TypePlace, View, With, read_ending_numbers,
};
use serde::{
    Serialize,
    de::{DeserializeOwned, IntoDeserializer},
};
use std::sync::Arc;
use wasm_bindgen::prelude::*;

/// A document being edited, held by the engine.
#[wasm_bindgen]
pub struct Otofu {
    session: Session,
    /// The text faces and the music font, shared with the session, which
    /// measures text against them and has no other use for the music font.
    fonts: Arc<FontLibrary>,
    text: Vec<TextFace>,
    /// Which format version the document was read from. It describes the
    /// file, not the edit history, so the session does not hold it.
    origin: Origin,
    /// Where a MIDI keyboard's next note goes, and which of its keys are held.
    keys: KeyEntry,
    /// The mode that gives notes their lengths, once it has been started. Left
    /// standing when the front end leaves the mode, which starts it anew.
    lengths: Option<Lengths>,
}

/// One text face the engine was opened with, as the browser needs it.
///
/// The drawing list names a text font as the generic `serif`, because the two
/// native backends resolve it against the faces they hold. A browser cannot:
/// `serif` there is whatever the reader's system supplies, which is not the
/// face the widths were measured from. So the faces are named.
#[derive(Serialize)]
struct TextFace {
    family: String,
    /// On the usual 100-to-900 scale, which is what a `FontFace` descriptor
    /// wants.
    weight: u16,
    italic: bool,
    /// How tall a capital stands, as a fraction of one em.
    ///
    /// A text item's `size` is a cap height, so this is what turns it into a
    /// font size. Only the first face's is consulted, by this crate and by
    /// both native backends alike: a run is set at the size the first face's
    /// cap height makes the height asked for, whichever face ends up covering
    /// a given character.
    cap_height: f32,
}

impl TextFace {
    fn of(font: &TextFont) -> Self {
        Self {
            family: font.family().to_owned(),
            weight: font.weight(),
            italic: font.is_italic(),
            cap_height: font.cap_height(),
        }
    }
}

#[wasm_bindgen]
impl Otofu {
    /// Opens a saved document with the fonts it will be set in.
    ///
    /// `document` is a saved file's text, as [`document_text`] gives it. The three font arguments are the
    /// bytes of the music font and the text of its two metadata files, fetched
    /// by the front end. `text_fonts` is the faces anything written rather than
    /// engraved is set in, in the order they should be fallen back through; a
    /// file that will not parse is passed over rather than refused, since a
    /// score sets perfectly well without the face that was going to cover one
    /// character of it.
    #[wasm_bindgen(constructor)]
    pub fn new(
        document: &str,
        font: Vec<u8>,
        metadata: &str,
        glyphnames: &str,
        text_fonts: Vec<js_sys::Uint8Array>,
    ) -> Result<Otofu, JsError> {
        let opened = Document::open(document).map_err(refused)?;
        // The session consumes one parsed music font and the library holds the
        // other, because a `SmuflFont` is not `Clone`.
        let parse = |bytes| {
            SmuflFont::from_parts(
                bytes,
                metadata,
                glyphnames,
                "bravura_metadata.json",
                "glyphnames.json",
            )
        };
        let music = parse(font.clone()).map_err(refused)?;
        let in_library = parse(font).map_err(refused)?;

        let mut library = FontLibrary::new();
        for bytes in text_fonts {
            if let Ok(face) = TextFont::from_bytes(bytes.to_vec()) {
                library.insert_text(face);
            }
        }
        let text = library.text().iter().map(TextFace::of).collect();
        library.insert(in_library);
        let fonts = Arc::new(library);
        Ok(Self {
            session: Session::open(opened.document, music, Box::new(fonts.clone())),
            fonts,
            text,
            origin: opened.origin,
            keys: KeyEntry::default(),
            lengths: None,
        })
    }

    /// The text faces the document was opened with, for the browser to
    /// register and to set the written text in.
    #[wasm_bindgen(js_name = textFonts)]
    pub fn text_fonts(&self) -> Result<String, JsError> {
        written(&self.text)
    }

    /// Which version of the format the document was read from:
    /// `"Current"`, `{"Older":{"version":n}}` or `{"Newer":{"version":n}}`.
    pub fn origin(&self) -> Result<String, JsError> {
        written(self.origin)
    }

    /// The document as it would be saved: the bytes of a `.otofu` file.
    pub fn save(&self) -> Vec<u8> {
        self.session.document().to_file()
    }

    /// What the view shown holds, written as a file of `extension`: the whole
    /// score, or the part alone, with the page settings it is laid out with.
    ///
    /// The format is the one in this build that writes `extension`; the editor
    /// only asks for one `formats()` lists.
    pub fn export(&self, extension: &str) -> Result<Vec<u8>, JsError> {
        let format = otofu_formats::writer(extension).ok_or_else(|| {
            JsError::new(&format!(
                "no format in this build writes .{extension} files"
            ))
        })?;
        format
            .write(
                &self.session.shown_score(),
                &source_layout_of(self.session.view_options()),
                extension,
            )
            .map_err(refused)
    }

    /// The view shown as a PDF, as it now stands: the file `otofu render`
    /// writes for the same score, part and settings with the same print
    /// flags. With
    /// `false`, `0.0` and `false` it is the plain print file.
    pub fn pdf(
        &self,
        for_screen: bool,
        bleed_mm: f32,
        crop_marks: bool,
    ) -> Result<Vec<u8>, JsError> {
        let options = otofu_render_pdf::PdfOptions {
            colours: if for_screen {
                otofu_render_pdf::Colours::ForScreen
            } else {
                otofu_render_pdf::Colours::ForPrint
            },
            bleed_mm,
            crop_marks,
        };
        otofu_render_pdf::render_with(self.session.drawing(), &self.fonts, options).map_err(refused)
    }

    #[wasm_bindgen(js_name = pageCount)]
    pub fn page_count(&self) -> usize {
        self.session.page_count()
    }

    /// The drawing operations for one page.
    ///
    /// One page at a time: a fifteen-page score does not send fifteen pages to
    /// draw the one on screen. The items name their fonts by index into
    /// [`Otofu::fonts`], which is asked for once.
    pub fn draw(&self, page: usize) -> Result<Option<String>, JsError> {
        self.session.draw(page).map(written).transpose()
    }

    /// The fonts every page's items refer to by index.
    pub fn fonts(&self) -> Result<String, JsError> {
        written(self.session.fonts())
    }

    /// Applies a batch of commands as one gesture, answering which pages to
    /// draw again.
    ///
    /// `commands` is a JSON array. A refused batch changes nothing, and the
    /// refusal names the id it stumbled on and what was wrong with it, though
    /// not which of the batch it was.
    pub fn apply(&mut self, commands: &str) -> Result<String, JsError> {
        let commands: Vec<Command> = serde_json::from_str(commands).map_err(refused)?;
        let changed = self.session.apply(commands).map_err(refused)?;
        written(&changed)
    }

    /// How many changes the document has had since it was opened, to compare
    /// with the value at the last save. A `u64` would cross as a `bigint`;
    /// `f64` is exact far past any session.
    pub fn revision(&self) -> f64 {
        self.session.revision() as f64
    }

    #[wasm_bindgen(js_name = canUndo)]
    pub fn can_undo(&self) -> bool {
        self.session.can_undo()
    }

    #[wasm_bindgen(js_name = canRedo)]
    pub fn can_redo(&self) -> bool {
        self.session.can_redo()
    }

    /// The parts, in score order, as `[{"id", "name"}]`; `name` is `null` for a
    /// part the source left unnamed.
    #[wasm_bindgen(js_name = partViews)]
    pub fn part_views(&self) -> Result<String, JsError> {
        written(self.session.part_views())
    }

    /// The view shown: `"Score"` or `{"Part": id}`.
    pub fn view(&self) -> Result<String, JsError> {
        written(self.session.view())
    }

    /// Shows a view, answering which pages to draw again, or nothing where the
    /// id names no part. Not an edit.
    #[wasm_bindgen(js_name = setView)]
    pub fn set_view(&mut self, view: &str) -> Result<Option<String>, JsError> {
        let view: View = serde_json::from_str(view).map_err(refused)?;
        self.session
            .set_view(view)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The settings the view shown is engraved with, as `EngraveOptions` JSON.
    pub fn options(&self) -> Result<String, JsError> {
        written(self.session.view_options())
    }

    /// Sets them as one undoable edit, answering which pages to draw again, or
    /// nothing where they are what the view already has.
    #[wasm_bindgen(js_name = setOptions)]
    pub fn set_options(&mut self, options: &str) -> Result<Option<String>, JsError> {
        let options: EngraveOptions = serde_json::from_str(options).map_err(refused)?;
        self.session
            .set_options(options)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Every part, in score order, as `PartRow` JSON.
    #[wasm_bindgen(js_name = partRows)]
    pub fn part_rows(&self) -> Result<String, JsError> {
        written(self.session.part_rows())
    }

    /// Plans one `PartEdit`, given as JSON, and applies it as one undoable
    /// edit. `names` is the language of the names put in, where the score's own
    /// do not tell. Answers `{"Ok": PartsDone}`, `{"Ok": null}` where nothing
    /// would change, or `{"Err": PartRefusal}`.
    #[wasm_bindgen(js_name = editParts)]
    pub fn edit_parts(&mut self, edit: &str, names: &str) -> Result<String, JsError> {
        let edit: PartEdit = serde_json::from_str(edit).map_err(refused)?;
        let names: NameLanguage = read_name(names)?;
        written(self.session.edit_parts(&edit, names))
    }

    /// `range` on the staves with the ids in `staves`, `[from, to]` as
    /// [`Otofu::bars_held`] gave them, wherever they stand now. Answers nothing
    /// where one is gone.
    #[wasm_bindgen(js_name = rangeOn)]
    pub fn range_on(&self, range: &str, staves: &str) -> Result<Option<String>, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        let staves: (Id, Id) = serde_json::from_str(staves).map_err(refused)?;
        self.session
            .range_on(&range, staves)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What a point on a page lands on, in staff spaces from the page's
    /// top-left corner.
    ///
    /// `slack` widens every box by that much on all four sides. It belongs to
    /// the caller because how far a click may miss by depends on the zoom: a
    /// stem is an eighth of a staff space wide and no mouse reaches one
    /// unaided.
    pub fn hit(&self, page: usize, x: f32, y: f32, slack: f32) -> Result<Option<String>, JsError> {
        self.session
            .hit(page, Point::new(x, y), slack)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The bar of a staff a point on a page falls in, which is what a hover
    /// or a click on a staff line names: the staff line itself runs the width
    /// of its system. The answer gives the bar's indices, its printed number,
    /// its box and the staff-line thickness, in staff spaces.
    pub fn bar_at(&self, page: usize, x: f32, y: f32) -> Result<Option<String>, JsError> {
        self.session
            .bar_at(page, Point::new(x, y))
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The bars of a range drawn on `page`, each as [`Otofu::bar_at`] answers
    /// one. `range` is JSON: `{from, to, stack}`, its corners
    /// `{part, staff, measure}` in either order, `stack` for every staff.
    pub fn bars_in(&self, page: usize, range: &str) -> Result<String, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        written(self.session.bars_in(page, &range))
    }

    /// The signs of the breaks and kept systems of `page`, as
    /// `[{"kind", "at": {x, y}}]`; `kind` is `"System"`, `"Page"` or `"Kept"`.
    pub fn breaks_on(&self, page: usize) -> Result<String, JsError> {
        written(self.session.breaks_on(page))
    }

    /// Every bar on every staff of the view shown, as a range. Answers nothing
    /// where it has none.
    pub fn all_bars(&self) -> Result<Option<String>, JsError> {
        self.session.all_bars().as_ref().map(written).transpose()
    }

    /// What a range of bars holds: `{first, last, ids}`, its first and last
    /// printed numbers and the notes and rests in it. Answers nothing where
    /// the pages no longer draw any of it.
    pub fn bars_held(&self, range: &str) -> Result<Option<String>, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        self.session
            .bars_held(&range)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// `range` with its ends on the first and last bar it covers, a gathered
    /// rest counting as every bar it stands for. Answers nothing where the
    /// pages no longer draw any of it.
    #[wasm_bindgen(js_name = barsSpanned)]
    pub fn bars_spanned(&self, range: &str) -> Result<Option<String>, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        self.session
            .bars_spanned(&range)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Adds as many empty bars as `range` holds, before it or after it, on
    /// every staff. Answers `{"Ok": {commands, select}}`, the batch for `apply`
    /// and the range to select once it is applied, or `{"Err": reason}` where
    /// nothing can be done.
    pub fn insert_bars(&self, range: &str, after: bool) -> Result<String, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        written(self.session.insert_bars(&range, after))
    }

    /// Takes the bars of `range` out of the score on every staff. Answers as
    /// [`Otofu::insert_bars`] does.
    pub fn remove_bars(&self, range: &str) -> Result<String, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        written(self.session.remove_bars(&range))
    }

    /// Makes `change`, one of the session's `BarChange`, to the bars of
    /// `range` on every staff. Answers as [`Otofu::insert_bars`] does; no
    /// commands where the bars already are that way.
    pub fn change_bars(&self, range: &str, change: &str) -> Result<String, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        let change: BarChange = serde_json::from_str(change).map_err(refused)?;
        written(self.session.change_bars(&range, change))
    }

    /// Divides the music of the bars of `range` by `time`, a `TimeSignature`,
    /// on every staff. Answers as [`Otofu::insert_bars`] does.
    #[wasm_bindgen(js_name = changeMetre)]
    pub fn change_metre(&self, range: &str, time: &str) -> Result<String, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        let time: TimeSignature = serde_json::from_str(time).map_err(refused)?;
        written(self.session.change_metre(&range, &time))
    }

    /// Puts `key`, a `Key` as JSON, on the bars of `range`
    /// (`Session::change_key`), answering as [`Otofu::change_bars`].
    #[wasm_bindgen(js_name = changeKey)]
    pub fn change_key(&self, range: &str, key: &str) -> Result<String, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        let key: Key = serde_json::from_str(key).map_err(refused)?;
        written(self.session.change_key(&range, &key))
    }

    /// Gives the ending the bars of `range` lie under `numbers`, with the
    /// repeat signs that follow from them. Answers as [`Otofu::insert_bars`]
    /// does.
    #[wasm_bindgen(js_name = numberEnding)]
    pub fn number_ending(&self, range: &str, numbers: &[u8]) -> Result<String, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        written(self.session.number_ending(&range, numbers))
    }

    /// What of that applies to the bars of `range`, for a menu to tick.
    /// Answers nothing where the pages no longer draw any of it, or the staves
    /// differ in length.
    pub fn bar_marks(&self, range: &str) -> Result<Option<String>, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        self.session
            .bar_marks(&range)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The clef in force where the note, chord, grace or rest `id` stands, for
    /// a menu to tick. Answers nothing where none can be chosen there.
    pub fn clef_there(&self, id: f64) -> Result<Option<String>, JsError> {
        self.session
            .clef_there(read_id(id)?)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What holding `clef` from `id` up to the next clef change takes, as one
    /// batch for `apply`. Answers nothing where nothing would change.
    pub fn change_clef_at(&self, id: f64, clef: &str) -> Result<Option<String>, JsError> {
        let clef: Clef = serde_json::from_str(clef).map_err(refused)?;
        self.session
            .change_clef_at(read_id(id)?, clef)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The bars of `range` as text for the clipboard, which another document
    /// can paste. Answers nothing where the pages no longer draw the range.
    pub fn copy_bars(&self, range: &str) -> Result<Option<String>, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        Ok(self.session.copy_bars(&range))
    }

    /// Puts the bars `text` holds over the bars from the first one `range`
    /// covers. Answers as [`Otofu::insert_bars`] does; text that is not a copy
    /// of bars is a refusal, not an error.
    pub fn paste_bars(&self, range: &str, text: &str) -> Result<String, JsError> {
        let range: BarRange = serde_json::from_str(range).map_err(refused)?;
        written(self.session.paste_bars(&range, text))
    }

    /// Where in the music a point on a page falls, with nothing drawn there.
    ///
    /// The other half of a click: [`Otofu::hit`] answers what was landed on,
    /// this answers where the point is. The answer names the two moments the
    /// point fell between and how far across it fell, because a gap widened to
    /// make room for an accidental was not sized by any duration and reading a
    /// beat out of it would be inventing one. Rounding to the duration being
    /// entered is the caller's.
    pub fn spot(&self, page: usize, x: f32, y: f32) -> Result<Option<String>, JsError> {
        self.session
            .spot(page, Point::new(x, y))
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Everything on a page drawn wholly inside a box, which is what a marquee
    /// selects.
    ///
    /// Held whole rather than merely touched: a staff line, a beam and a slur
    /// run the width of a system, so a box that took what it met would take
    /// the staff whatever was dragged over.
    pub fn within(
        &self,
        page: usize,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
    ) -> Result<String, JsError> {
        written(
            self.session
                .within(page, Rect::new(left, top, right, bottom)),
        )
    }

    /// What putting an event in at a spot takes: where it lands, and the batch
    /// that puts it there.
    ///
    /// Into silence the moment is rounded to the grid the entered value sets;
    /// on a note it is rounded to the nearest start of an event, since a voice
    /// keeps no onsets. `mode` is `"Insert"` or `"Overwrite"`. Insert moves the
    /// later events of the voice on by the entered length, across barlines,
    /// until rests absorb it, splitting what straddles a barline into tied
    /// pieces and appending bars when the rests run out. Overwrite writes over
    /// what the event covers, so the bar keeps its length. The commands go
    /// straight back to `apply`, unread and as one batch, and `entered` names
    /// the notes to select afterwards.
    ///
    /// `voice` names which voice of the measure to put it in, or nothing for
    /// the measure's first. Answers nothing where overwrite would overfill the
    /// bar, or where the event does not fit in the tuplet it would go into.
    pub fn entry(
        &self,
        spot: &str,
        voice: Option<u8>,
        event: &str,
        mode: &str,
    ) -> Result<Option<String>, JsError> {
        let spot = serde_json::from_str(spot).map_err(refused)?;
        let event = serde_json::from_str(event).map_err(refused)?;
        let mode: EntryMode = read_name(mode)?;
        self.session
            .entry(spot, voice, event, mode)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What a note put at a spot is written as, under the clef and the key in
    /// force there. A percussion staff answers an unpitched placement.
    #[wasm_bindgen(js_name = placementAt)]
    pub fn placement_at(&self, spot: &str) -> Result<Option<String>, JsError> {
        let spot = serde_json::from_str(spot).map_err(refused)?;
        self.session
            .placement_at(spot)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Where an id sits in the score, for a caller holding one from a click.
    pub fn locate(&self, id: f64) -> Result<Option<String>, JsError> {
        self.session
            .locate(read_id(id)?)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What an id turned out to be, for a panel showing it.
    ///
    /// The companion to [`Otofu::locate`], which answers where a thing sits
    /// and not what it is. Answers nothing for a kind nothing reads yet.
    pub fn read(&self, id: f64) -> Result<Option<String>, JsError> {
        self.session
            .read(read_id(id)?)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The score's title block, as JSON, for a dialog that shows every credit
    /// at once.
    pub fn info(&self) -> Result<String, JsError> {
        written(self.session.info())
    }

    /// What a piece of written text says, for a caller holding the source and
    /// the role a click answered with.
    ///
    /// Both are needed: one id names all six credits of a title block, and an
    /// event numbers each kind of its marks in a list of its own that the
    /// source alone cannot tell apart. Answers nothing for anything drawn from
    /// something other than a string — a measure number, a dynamic — and for a
    /// lyric, which `typeAt` answers for.
    pub fn wording(&self, id: f64, nth: u16, role: &str) -> Result<Option<String>, JsError> {
        Ok(self
            .session
            .wording(read_id(id)?, nth, read_name(role)?)
            .map(str::to_owned))
    }

    /// What setting that text to something else takes, as commands for `apply`.
    ///
    /// Empty text clears a credit or a name, which stops it being drawn at all,
    /// and takes a written direction off.
    #[wasm_bindgen(js_name = rewording)]
    pub fn rewording(
        &self,
        id: f64,
        nth: u16,
        role: &str,
        text: &str,
    ) -> Result<Option<String>, JsError> {
        self.session
            .rewording(read_id(id)?, nth, read_name(role)?, text)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Where typing along the notes starts with `held`, a JSON array of
    /// `{id, nth}`, selected. `line` is `"Lyrics"` or `"ChordNames"`. Answers
    /// a `TypePlace`, or nothing where nothing held takes the line.
    #[wasm_bindgen(js_name = typeStart)]
    pub fn type_start(&self, held: &str, line: &str) -> Result<Option<String>, JsError> {
        let held: Vec<Source> = serde_json::from_str(held).map_err(refused)?;
        self.session
            .type_start(&held, read_name(line)?)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The `TypePlace` of the text a double-click lands on, `source` being
    /// `{id, nth}`.
    #[wasm_bindgen(js_name = typeAt)]
    pub fn type_at(&self, source: &str, role: &str) -> Result<Option<String>, JsError> {
        let source: Source = serde_json::from_str(source).map_err(refused)?;
        self.session
            .type_at(source, read_name(role)?)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// How to draw the field at `at`, a `TypePlace`: a `TypeSpot`, or nothing
    /// where the place is not drawn.
    #[wasm_bindgen(js_name = typeSpot)]
    pub fn type_spot(&self, at: &str) -> Result<Option<String>, JsError> {
        let at: TypePlace = serde_json::from_str(at).map_err(refused)?;
        self.session
            .type_spot(&at)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What the field's `text` at `at` takes, `leave` being one of the
    /// session's `Leave`: `{"Ok": Typed}`, whose commands are for `apply`, or
    /// `{"Err": TypeRefusal}`.
    pub fn typed(&self, at: &str, was: &str, text: &str, leave: &str) -> Result<String, JsError> {
        let at: TypePlace = serde_json::from_str(at).map_err(refused)?;
        written(self.session.typed(&at, was, text, read_name(leave)?))
    }

    /// What deleting a selection takes, as one batch for `apply`.
    ///
    /// `ids` is a JSON array, in whatever mix of chords, rests, notes, grace
    /// notes and grace groups a marquee or a click gathered; one nothing
    /// answers to any more is dropped rather than refused. One batch, so one
    /// undo restores everything the gesture touched — the curves that ended on
    /// what is gone included.
    ///
    /// Answers nothing where the selection resolves to no change: every id
    /// unknown, or the batch would only refill the music back to what it was.
    pub fn deletion(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .deletion(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What Delete takes when the selection holds marks, as one batch for
    /// `apply`, and what to select afterwards.
    ///
    /// `picks` is a JSON array of `[{id, nth}, role]` pairs. Answers nothing
    /// where a pick names a note, rest or other part of one itself, which is
    /// for `deletion`; an answer with no commands means Delete does nothing.
    pub fn erasure(&self, picks: &str) -> Result<Option<String>, JsError> {
        let picks: Vec<(Source, MarkRole)> = serde_json::from_str(picks).map_err(refused)?;
        self.session
            .erasure(&picks)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Whether a hit's `nth` says it is a mark written on a note or chord (a
    /// fingering, an articulation) and not the note's own drawing. The editor
    /// starts a drag only from the latter, so that a mark cannot move a note.
    pub fn attached(&self, nth: u16) -> bool {
        Source::nth(Id::default(), nth).attachment().is_some()
    }

    /// What toggling a selection between notes and rests takes, as one batch
    /// for `apply`.
    ///
    /// `ids` is a JSON array, in whatever mix of chords, rests and notes a
    /// marquee or a click gathered; a note answers for its chord, and
    /// anything else — a grace note or group, an id nothing answers to any
    /// more — is dropped rather than refused. A mixed selection toggles each
    /// event by its own kind, all in one batch.
    ///
    /// Answers nothing where the selection resolves to no change.
    #[wasm_bindgen(js_name = restToggle)]
    pub fn rest_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .rest_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Where a note lands when it is moved `steps` lines and spaces, upwards
    /// for a positive number.
    ///
    /// The answer goes straight back in a `SetPlacement`, unread: spelling the
    /// new position needs the key in force there, which is a fact about the
    /// score rather than about anything the caller holds.
    pub fn stepped(&self, id: f64, steps: i32) -> Result<Option<String>, JsError> {
        self.session
            .stepped(read_id(id)?, steps)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What moving a selection of notes to new pitches takes, as one batch
    /// for `apply`.
    ///
    /// `ids` is a JSON array of note ids; anything that does not resolve to a
    /// note is dropped. Removes first any tie broken by the move — one whose
    /// other end is not also among `ids`, since only then do both ends still
    /// agree in pitch after moving.
    ///
    /// Answers nothing where nothing would change: `steps` is zero, or no id
    /// resolves to a note.
    pub fn moving(&self, ids: &str, steps: i32) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .moving(&ids, steps)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What moving the rests among `ids` by `steps` lines and spaces takes,
    /// upwards for a positive number, as one batch for `apply`.
    ///
    /// Answers nothing where nothing would change, as for a gathered rest.
    #[wasm_bindgen(js_name = restMoving)]
    pub fn rest_moving(&self, ids: &str, steps: i32) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .rest_moving(&ids, steps)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What puts the held rests back where the engraver has them, as one batch
    /// for `apply`; nothing where none of them states a place.
    #[wasm_bindgen(js_name = restAuto)]
    pub fn rest_auto(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .rest_auto(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What hiding every held chord and rest from print takes, as one batch for
    /// `apply`, or showing them again where every one already is hidden.
    ///
    /// Answers nothing where nothing would change.
    #[wasm_bindgen(js_name = hideToggle)]
    pub fn hide_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .hide_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The entry next to `id` in the direction `toward` asks for: `"Next"`,
    /// `"Previous"`, `"NextMeasure"`, `"PreviousMeasure"`, `"Up"` or
    /// `"Down"`. Answers a note id — the highest by staff position of a chord
    /// or a grace — or a rest's own id, never a chord's or a grace group's;
    /// nothing where there is nowhere to go in that direction.
    pub fn adjacent(&self, id: f64, toward: &str) -> Result<Option<String>, JsError> {
        self.session
            .adjacent(read_id(id)?, read_name(toward)?)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What a selection resolves to: `{"notes", "chords", "graces", "rests",
    /// "curves", "lines"}`, each a list of ids, each id once. A note answers for its chord, and a
    /// grace note for its group; an id nothing answers to is dropped.
    ///
    /// What the interface gates its menus, palette and hints on, and what the
    /// gestures below read.
    pub fn held(&self, ids: &str) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        written(self.session.held(&ids))
    }

    /// What setting `accidental` — `"Sharp"`, `"Flat"`, `"Natural"` and so on,
    /// as a bare name — on a selection takes, as one batch for `apply`. It
    /// changes the pitch as well as the sign, and comes off where every held
    /// note already prints it.
    ///
    /// Answers nothing where nothing would change.
    #[wasm_bindgen(js_name = accidentalToggle)]
    pub fn accidental_toggle(
        &self,
        ids: &str,
        accidental: &str,
    ) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let accidental: Accidental = read_name(accidental)?;
        self.session
            .accidental_toggle(&ids, accidental)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The sign a key for an alteration of `quarters` quarter tones gives in
    /// this score, as a bare name such as `"QuarterSharp"`, for
    /// [`Otofu::accidental_toggle`] or [`Otofu::ornament_sign`]. Answers
    /// nothing past a double sharp or flat. Reads every note.
    #[wasm_bindgen(js_name = quarterSign)]
    pub fn quarter_sign(&self, quarters: i8) -> Result<Option<String>, JsError> {
        self.session
            .quarter_sign(quarters)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The signs quarter tones are given in a score that prints neither form,
    /// or both: `"Stein"` or `"Arrows"`. A setting of the editor, so it changes
    /// no score and is no edit.
    #[wasm_bindgen(js_name = setQuarterForm)]
    pub fn set_quarter_form(&mut self, form: &str) {
        self.session.set_quarter_form(quarter_form(form));
    }

    /// What dotting a selection takes, as one batch for `apply`: `dots` dots,
    /// 1 or 2, on every held chord with a written duration, or, where no chord
    /// is held, on every such rest; or none: with 1 where the first of them
    /// has any, with 2 where all have two. Answers `{"Ok": commands}`, empty
    /// where none of them has a written duration, or `{"Err": reason}` where a
    /// measure or a tuplet cannot take the change.
    #[wasm_bindgen(js_name = dotToggle)]
    pub fn dot_toggle(&self, ids: &str, dots: u8) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        written(self.session.dot_toggle(&ids, dots))
    }

    /// What making one tuplet of a selection takes, `actual` notes in the
    /// space of `normal`, as one batch for `apply`. `entering` is the entry
    /// mode (`"Insert"` or `"Overwrite"`) while entering, which says how room
    /// is made, and nothing otherwise. Answers as [`Otofu::dot_toggle`] does,
    /// with `{"Err": "NotATuplet"}` where the selection cannot be one.
    #[wasm_bindgen(js_name = makeTuplet)]
    pub fn make_tuplet(
        &self,
        ids: &str,
        actual: u16,
        normal: u16,
        entering: Option<String>,
    ) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let entering: Option<EntryMode> = entering.as_deref().map(read_name).transpose()?;
        written(
            self.session
                .make_tuplet(&ids, TupletRatio::new(actual, normal), entering),
        )
    }

    /// The ratio of the one tuplet that holds all of a selection, as
    /// `{"actual": …, "normal": …}`; nothing where [`Otofu::change_tuplet`] has
    /// no tuplet to change.
    #[wasm_bindgen(js_name = tupletRatio)]
    pub fn tuplet_ratio(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .tuplet_ratio(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What giving that tuplet another ratio takes, as one batch for `apply`.
    /// Answers as [`Otofu::make_tuplet`] does.
    #[wasm_bindgen(js_name = changeTuplet)]
    pub fn change_tuplet(&self, ids: &str, actual: u16, normal: u16) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        written(
            self.session
                .change_tuplet(&ids, TupletRatio::new(actual, normal)),
        )
    }

    /// What taking off the tuplets that hold a selection takes, as one batch
    /// for `apply`. Answers as [`Otofu::dot_toggle`] does.
    #[wasm_bindgen(js_name = takeTuplet)]
    pub fn take_tuplet(&self, ids: &str) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        written(self.session.take_tuplet(&ids))
    }

    /// What flipping a selection's stems takes, as one batch for `apply`:
    /// every held chord to the direction opposite the first one's, which for
    /// an automatic stem is the one the engraver drew.
    ///
    /// Answers nothing where the first chord has no stem to flip.
    #[wasm_bindgen(js_name = stemFlip)]
    pub fn stem_flip(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .stem_flip(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What setting a selection's stems back to automatic takes, as one batch
    /// for `apply`. Answers nothing where every held chord already is.
    #[wasm_bindgen(js_name = stemAuto)]
    pub fn stem_auto(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .stem_auto(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What drawing the held notes on the staff below their own takes, or on
    /// the one above, as one batch for `apply`. Answers nothing where none can
    /// go.
    #[wasm_bindgen(js_name = crossStaff)]
    pub fn cross_staff(&self, ids: &str, down: bool) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .cross_staff(&ids, down)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Whether [`Otofu::cross_staff`] would move a note.
    #[wasm_bindgen(js_name = crossesStaff)]
    pub fn crosses_staff(&self, ids: &str, down: bool) -> Result<bool, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        Ok(self.session.crosses_staff(&ids, down))
    }

    /// What joining the held notes under one beam takes, or breaking the beam
    /// where they are under one, as one batch for `apply`. Answers nothing
    /// where no beam can go.
    #[wasm_bindgen(js_name = beamToggle)]
    pub fn beam_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .beam_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Whether the secondary beams are broken where the held notes name, as
    /// [`Session::beam_marks`] has it. Answers nothing where no break can go.
    #[wasm_bindgen(js_name = secondaryBeamBroken)]
    pub fn secondary_beam_broken(&self, ids: &str) -> Result<Option<bool>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        Ok(self.session.beam_marks(&ids).secondary)
    }

    /// What breaking the secondary beams before the held notes takes, or
    /// joining them where they are broken, as one batch for `apply`. Answers
    /// nothing where no break can go.
    #[wasm_bindgen(js_name = secondaryBeamToggle)]
    pub fn secondary_beam_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .secondary_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Whether the beams over the held notes are level, as
    /// [`Session::beam_marks`] has it. Answers nothing where no held note is
    /// under a beam.
    #[wasm_bindgen(js_name = flatBeam)]
    pub fn flat_beam(&self, ids: &str) -> Result<Option<bool>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        Ok(self.session.beam_marks(&ids).flat)
    }

    /// What making those beams level takes, or giving them their slopes again
    /// where all are level. Answers nothing where no held note is under a
    /// beam.
    #[wasm_bindgen(js_name = flatBeamToggle)]
    pub fn flat_beam_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .flat_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What giving the held notes' voices back to the metre to beam takes, in
    /// the bars those notes are in. Answers nothing where no beam is written.
    #[wasm_bindgen(js_name = beamAuto)]
    pub fn beam_auto(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .beam_auto(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What turning the held slurs and ties to the side opposite the first
    /// one's takes, as one batch for `apply`.
    ///
    /// Answers nothing where no curve is held.
    #[wasm_bindgen(js_name = curveFlip)]
    pub fn curve_flip(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .curve_flip(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What leaving the sides of the held slurs and ties to the engraver takes,
    /// as one batch for `apply`. Answers nothing where none has a side set.
    #[wasm_bindgen(js_name = curveAuto)]
    pub fn curve_auto(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .curve_auto(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What tying the held notes takes, as one batch for `apply`, or taking the
    /// ties off where every one is there. A note held alone is tied to the next
    /// event, or else to the one before.
    ///
    /// Answers nothing where no held note has a tie or can take one.
    #[wasm_bindgen(js_name = tieToggle)]
    pub fn tie_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .tie_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What slurring the held chords of each voice from first to last takes, as
    /// one batch for `apply`, or taking those slurs off where every one is
    /// there. A chord held alone reaches as a tie does.
    ///
    /// Answers nothing where there are no two chords to slur.
    #[wasm_bindgen(js_name = slurToggle)]
    pub fn slur_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .slur_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What Shift-click takes while entering: the note at a point added to the
    /// chord nearest it in `voice`, answered as `placing` answers, with the new
    /// note alone in `entered`.
    ///
    /// Answers nothing over a rest or an empty bar, and where the chord already
    /// has a note on that line or space.
    pub fn chording(
        &self,
        page: usize,
        x: f32,
        y: f32,
        voice: Option<u8>,
    ) -> Result<Option<String>, JsError> {
        self.session
            .chording(page, Point::new(x, y), voice)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What drawing a hairpin, `"Crescendo"` or `"Diminuendo"`, over what is
    /// picked takes, as one batch for `apply`: one for each part, on its top
    /// held staff, or taking them off where every one is there. Where only
    /// marks are picked, the hairpins among them are turned or taken off.
    ///
    /// `picks` is a JSON array of `{id, nth}`. Answers nothing where nothing
    /// would change.
    #[wasm_bindgen(js_name = hairpinToggle)]
    pub fn hairpin_toggle(&self, picks: &str, shape: &str) -> Result<Option<String>, JsError> {
        let picks: Vec<Source> = serde_json::from_str(picks).map_err(refused)?;
        let shape: Hairpin = read_name(shape)?;
        self.session
            .hairpin_toggle(&picks, shape)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What drawing the line `kind`, a `LineKind` of the session as a bare
    /// name such as `"OctaveUp"`, over what is picked takes, as one batch for
    /// `apply`, or taking it off where it is there. With lines alone picked,
    /// turning them to `kind`.
    ///
    /// `picks` is a JSON array of `{id, nth}`. Answers nothing where nothing
    /// would change.
    #[wasm_bindgen(js_name = lineToggle)]
    pub fn line_toggle(&self, picks: &str, kind: &str) -> Result<Option<String>, JsError> {
        let picks: Vec<Source> = serde_json::from_str(picks).map_err(refused)?;
        let kind: LineKind = read_name(kind)?;
        self.session
            .line_toggle(&picks, kind)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The lines `lineToggle` would take off for `picks`, a JSON array of
    /// `{id, nth}`: what the page menu ticks.
    #[wasm_bindgen(js_name = lineMarks)]
    pub fn line_marks(&self, picks: &str) -> Result<String, JsError> {
        let picks: Vec<Source> = serde_json::from_str(picks).map_err(refused)?;
        written(self.session.line_marks(&picks))
    }

    /// What turning the held solid and dashed lines and brackets to the side
    /// opposite the first one's takes, as one batch for `apply`. `picks` is a
    /// JSON array of `{id, nth}`.
    ///
    /// Answers nothing unless marks alone are picked and some are such lines.
    #[wasm_bindgen(js_name = lineFlip)]
    pub fn line_flip(&self, picks: &str) -> Result<Option<String>, JsError> {
        let picks: Vec<Source> = serde_json::from_str(picks).map_err(refused)?;
        self.session
            .line_flip(&picks)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The end of a line a press at a point of a page takes hold of, with
    /// `slack` as for `hit`: what `lineStop` and `lineMove` take as `grip`.
    #[wasm_bindgen(js_name = lineGrip)]
    pub fn line_grip(
        &self,
        page: usize,
        x: f32,
        y: f32,
        slack: f32,
    ) -> Result<Option<String>, JsError> {
        self.session
            .line_grip(page, Point::new(x, y), slack)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Where the end would go with the pointer at a point of a page, as
    /// `{"measure", "onset", "drawn"}`, `drawn` being what to show as a caret.
    #[wasm_bindgen(js_name = lineStop)]
    pub fn line_stop(
        &self,
        grip: &str,
        page: usize,
        x: f32,
        y: f32,
    ) -> Result<Option<String>, JsError> {
        let grip: LineGrip = serde_json::from_str(grip).map_err(refused)?;
        self.session
            .line_stop(&grip, page, Point::new(x, y))
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What dropping the end at `stop` takes, as `{"commands", "line"}`: one
    /// batch for `apply`, and what names the line afterwards. Answers nothing
    /// where the end would stay where it was.
    #[wasm_bindgen(js_name = lineMove)]
    pub fn line_move(&self, grip: &str, stop: &str) -> Result<Option<String>, JsError> {
        let grip: LineGrip = serde_json::from_str(grip).map_err(refused)?;
        let stop: LineStop = serde_json::from_str(stop).map_err(refused)?;
        self.session
            .line_move(&grip, &stop)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What writing the dynamic `text` over what is picked takes, as one batch
    /// for `apply`: one for each part, on its top held staff, in place of the
    /// one already there. `undefined` takes the dynamics off. Where only marks
    /// are picked, the dynamics among them are changed.
    ///
    /// `picks` is a JSON array of `{id, nth}`. Answers nothing where nothing
    /// would change.
    #[wasm_bindgen(js_name = dynamicSet)]
    pub fn dynamic_set(
        &self,
        picks: &str,
        text: Option<String>,
    ) -> Result<Option<String>, JsError> {
        let picks: Vec<Source> = serde_json::from_str(picks).map_err(refused)?;
        self.session
            .dynamic_set(&picks, text.as_deref())
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What the page menu ticks under Text and Signs for `picks`, a JSON
    /// array of `{id, nth}`. Answers nothing where no chord, rest or mark of
    /// one is held.
    #[wasm_bindgen(js_name = placeMarks)]
    pub fn place_marks(&self, picks: &str) -> Result<Option<String>, JsError> {
        let picks: Vec<Source> = serde_json::from_str(picks).map_err(refused)?;
        self.session
            .place_marks(&picks)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What making `change`, one of the session's `MarkChange`, at `picks`
    /// takes, as one batch for `apply`. A rehearsal mark or repeat sign
    /// already there is taken off.
    ///
    /// `picks` is a JSON array of `{id, nth}`. Answers nothing where nothing
    /// would change.
    #[wasm_bindgen(js_name = markSet)]
    pub fn mark_set(&self, picks: &str, change: &str) -> Result<Option<String>, JsError> {
        let picks: Vec<Source> = serde_json::from_str(picks).map_err(refused)?;
        let change: MarkChange = serde_json::from_str(change).map_err(refused)?;
        self.session
            .mark_set(&picks, &change)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Those of `picks`, a JSON array of `{id, nth}`, that name the same thing
    /// once `commands` are applied. Asked before `apply`, about a batch that
    /// adds or takes off marks.
    #[wasm_bindgen(js_name = stillPicked)]
    pub fn still_picked(&self, picks: &str, commands: &str) -> Result<String, JsError> {
        let picks: Vec<Source> = serde_json::from_str(picks).map_err(refused)?;
        let commands: Vec<Command> = serde_json::from_str(commands).map_err(refused)?;
        written(self.session.still_picked(&picks, &commands))
    }

    /// What putting a breath mark after every held chord takes, as one batch
    /// for `apply`, or taking the breath marks off where every held chord has
    /// one. A comma takes the place of a caesura.
    ///
    /// Answers nothing where nothing would change.
    #[wasm_bindgen(js_name = breathToggle)]
    pub fn breath_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .breath_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What choosing `mark`, an `Articulation` as JSON such as `"Staccato"` or
    /// `{"Falloff":"Short"}`, in the page menu takes, as one batch for
    /// `apply`: putting it on every held chord, or taking it off where every
    /// one has it, a curve beside the head in any length. It takes the place
    /// of a mark it cannot stand with.
    ///
    /// Answers nothing where no chord is held.
    #[wasm_bindgen(js_name = articulationToggle)]
    pub fn articulation_toggle(&self, ids: &str, mark: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let mark: Articulation = serde_json::from_str(mark).map_err(refused)?;
        self.session
            .articulation_menu_toggle(&ids, mark)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What putting `mark`, a `ChordMark` of the session as JSON such as
    /// `{"Tremolo":1}`, on every held chord that can have it takes, as one
    /// batch for `apply`, or taking it off where all have it.
    ///
    /// Answers nothing where nothing would change.
    #[wasm_bindgen(js_name = chordMarkToggle)]
    pub fn chord_mark_toggle(&self, ids: &str, mark: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let mark: ChordMark = serde_json::from_str(mark).map_err(refused)?;
        self.session
            .chord_mark_toggle(&ids, mark)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What making, changing or taking off two-note tremolos of `strokes` on
    /// the held chords takes, as one batch for `apply`.
    ///
    /// Answers nothing where what is held cannot be in such tremolos.
    #[wasm_bindgen(js_name = tremoloPairToggle)]
    pub fn tremolo_pair_toggle(&self, ids: &str, strokes: u8) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .tremolo_pair_toggle(&ids, strokes)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What putting `sign`, as a bare name such as `"Flat"`, over every picked
    /// ornament takes, as one batch for `apply`, or taking it off where all
    /// have it. `picks` is a JSON array of `{id, nth}`.
    ///
    /// Answers nothing where anything but ornaments is picked, or nothing
    /// would change.
    #[wasm_bindgen(js_name = ornamentSign)]
    pub fn ornament_sign(&self, picks: &str, sign: &str) -> Result<Option<String>, JsError> {
        let picks: Vec<Source> = serde_json::from_str(picks).map_err(refused)?;
        let sign: Accidental = read_name(sign)?;
        self.session
            .ornament_sign(&picks, sign)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What putting a fermata over every held chord and rest takes, as one
    /// batch for `apply`, or taking them off where every one has one.
    ///
    /// Answers nothing where neither is held.
    #[wasm_bindgen(js_name = fermataToggle)]
    pub fn fermata_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .fermata_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What making every held chord and rest a cue takes, as one batch for
    /// `apply`, or making them full size where every one already is a cue.
    ///
    /// Answers nothing where nothing would change.
    #[wasm_bindgen(js_name = cueToggle)]
    pub fn cue_toggle(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .cue_toggle(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What giving every held note of a chord the finger `finger` (1 to 5)
    /// takes, as one batch for `apply`, or taking its fingering off for
    /// `undefined`.
    ///
    /// Answers nothing where no held note would change.
    pub fn refingering(&self, ids: &str, finger: Option<u8>) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .refingering(&ids, finger)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What the page menu ticks for a selection: `{"breath", "articulations",
    /// "fermata", "cue", "hidden", "double_dot", "tuplet", "fingering", "dynamic",
    /// "chord_marks", "arpeggio", "grace_slash"}`, `fingering` the first held
    /// note's finger as written and `dynamic` the one a choice would replace,
    /// each `null` where there is none.
    pub fn marked(&self, ids: &str) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        written(self.session.marked(&ids))
    }

    /// What giving every held note the notehead `head`, as a bare name such
    /// as `"X"`, takes, as one batch for `apply`.
    ///
    /// Answers nothing where no held note would change.
    pub fn reheading(&self, ids: &str, head: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let head: NoteheadShape = read_name(head)?;
        self.session
            .reheading(&ids, head)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// What setting a selection's value, as a bare name such as `"Eighth"`,
    /// takes, as one batch for `apply`: a duration on every held chord and a
    /// grace value on every held group of graces. Answers as
    /// [`Otofu::dot_toggle`] does; no commands where nothing held would change.
    pub fn revaluing(&self, ids: &str, value: &str) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let value: NoteValue = read_name(value)?;
        written(self.session.revaluing(&ids, value))
    }

    /// What a click in entry mode takes: a one-note chord of `value`, as a
    /// bare name, entered where the point falls in `mode` (`"Insert"` or
    /// `"Overwrite"`), or with `rest` a rest of that value. The answer is the
    /// same `{"onset", "commands", "entered"}` as [`Otofu::entry`]'s.
    ///
    /// Answers nothing where the point is off every staff or `entry` would
    /// answer nothing there. A note that goes in where a grace note waits takes
    /// it as its grace.
    #[allow(clippy::too_many_arguments)]
    pub fn placing(
        &mut self,
        page: usize,
        x: f32,
        y: f32,
        value: &str,
        voice: Option<u8>,
        mode: &str,
        rest: bool,
    ) -> Result<Option<String>, JsError> {
        let value: NoteValue = read_name(value)?;
        let mode: EntryMode = read_name(mode)?;
        let with = With { value, voice, mode };
        self.keys
            .placing(&mut self.session, page, Point::new(x, y), with, rest)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The ink of what a click in entry mode would enter at a point, as a JSON
    /// array of drawing items with the fonts numbered as `fonts` gives them:
    /// empty where it would enter nothing. `gracing` and `additive`, Shift,
    /// choose as a click does among [`Otofu::placing`], [`Otofu::chording`]
    /// and [`Otofu::gracing`], and the rest is what those take.
    #[allow(clippy::too_many_arguments)]
    pub fn preview(
        &mut self,
        page: usize,
        x: f32,
        y: f32,
        value: &str,
        voice: Option<u8>,
        mode: &str,
        rest: bool,
        gracing: bool,
        additive: bool,
    ) -> Result<String, JsError> {
        let aim = Aim {
            with: With {
                value: read_name(value)?,
                voice,
                mode: read_name(mode)?,
            },
            rest,
            gracing,
            additive,
        };
        written(
            self.keys
                .preview(&mut self.session, page, Point::new(x, y), aim),
        )
    }

    /// Entry mode was switched on with this selection, `page` shown. `ids` is
    /// a JSON array, and `range` the selected bars where those are what is
    /// held.
    #[wasm_bindgen(js_name = keysStart)]
    pub fn keys_start(
        &mut self,
        ids: &str,
        range: Option<String>,
        page: usize,
    ) -> Result<(), JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let range: Option<BarRange> = range
            .map(|range| serde_json::from_str(&range))
            .transpose()
            .map_err(refused)?;
        self.keys.start(&self.session, &ids, range.as_ref(), page);
        Ok(())
    }

    /// Something other than a keyboard entered these notes or rests, so its
    /// next note goes after them. `ids` is a JSON array.
    #[wasm_bindgen(js_name = keysEntered)]
    pub fn keys_entered(&mut self, ids: &str) -> Result<(), JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.keys.entered(&self.session, &ids);
        Ok(())
    }

    /// [`Otofu::keys_entered`] for a rest or a tuplet made of what was
    /// selected, which [`Otofu::keys_dot`] is not to enter again.
    #[wasm_bindgen(js_name = keysRewritten)]
    pub fn keys_rewritten(&mut self, ids: &str) -> Result<(), JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.keys.rewritten(&self.session, &ids);
        Ok(())
    }

    /// A dot while entering, `ids` a JSON array: enters what was entered last
    /// again with a dot, or without, in `mode`. Answers as [`Otofu::key`]
    /// does, `"Ignored"` where the dot is to act on the selection instead.
    #[wasm_bindgen(js_name = keysDot)]
    pub fn keys_dot(&mut self, ids: &str, mode: &str) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let pressed = self
            .keys
            .dot(&mut self.session, &ids, read_name(mode)?)
            .map_err(refused)?;
        written(pressed)
    }

    /// An arrow while entering: what [`Otofu::adjacent`] does, taking the
    /// caret along and starting from it with nothing selected. Answers the id
    /// to select, or nothing to keep the selection.
    #[wasm_bindgen(js_name = keysStep)]
    pub fn keys_step(
        &mut self,
        selected: Option<f64>,
        toward: &str,
        voice: Option<u8>,
    ) -> Result<Option<String>, JsError> {
        let selected = selected.map(read_id).transpose()?;
        self.keys
            .step(&self.session, selected, read_name(toward)?, voice)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Keeps the caret in what is shown, after an edit, an undo or a change of
    /// view.
    #[wasm_bindgen(js_name = keysRefresh)]
    pub fn keys_refresh(&mut self, page: usize) {
        self.keys.refresh(&self.session, page);
    }

    /// Forgets which keys are held, when the release of one may never come.
    #[wasm_bindgen(js_name = keysReleased)]
    pub fn keys_released(&mut self) {
        self.keys.release_all();
    }

    /// Where the next key of `voice` goes, as `{"page", "x", "top",
    /// "bottom"}`; nothing before [`Otofu::keys_start`] or where the staff it
    /// is on is not drawn.
    #[wasm_bindgen(js_name = caretLine)]
    pub fn caret_line(&self, voice: Option<u8>) -> Result<Option<String>, JsError> {
        self.keys
            .caret(&self.session, voice)
            .and_then(|caret| self.session.caret_line(&caret))
            .as_ref()
            .map(written)
            .transpose()
    }

    /// One MIDI message of a keyboard, entered as a click would with `value`,
    /// `voice` and `mode`. A press is acted on only where `accept`; a release
    /// always is. Answers `"Ignored"`, `"Refused"` or `{"Entered": {changed,
    /// entered, onset, heard}}`; an entry is already applied.
    pub fn key(
        &mut self,
        bytes: &[u8],
        accept: bool,
        value: &str,
        voice: Option<u8>,
        mode: &str,
    ) -> Result<String, JsError> {
        let with = With {
            value: read_name(value)?,
            voice,
            mode: read_name(mode)?,
        };
        let pressed = match KeyEvent::from_midi1(bytes) {
            Some(event) => self
                .keys
                .key(&mut self.session, event, accept, with)
                .map_err(refused)?,
            // Clock, pedals and the like.
            None => Pressed::Ignored,
        };
        written(pressed)
    }

    /// A rest of `value` where the next key of `voice` goes. Answers as
    /// [`Otofu::key`] does.
    #[wasm_bindgen(js_name = keysRest)]
    pub fn keys_rest(
        &mut self,
        value: &str,
        voice: Option<u8>,
        mode: &str,
    ) -> Result<String, JsError> {
        let with = With {
            value: read_name(value)?,
            voice,
            mode: read_name(mode)?,
        };
        let pressed = self.keys.rest(&mut self.session, with).map_err(refused)?;
        written(pressed)
    }

    /// What a click with the Grace button on takes: a grace note of `value`
    /// before the note at or right of the point, or with `join` its note added
    /// to the nearest grace note. Answers `{"Ok": {onset, commands, entered}}`,
    /// with `entered` naming the new note alone, `{"Err": "NoNote"}` or
    /// `{"Err": "NoPlace"}`; a point off every staff is the last of these.
    pub fn gracing(
        &self,
        page: usize,
        x: f32,
        y: f32,
        value: &str,
        voice: Option<u8>,
        join: bool,
    ) -> Result<String, JsError> {
        let value: NoteValue = read_name(value)?;
        written(
            self.session
                .gracing(page, Point::new(x, y), value, voice, join),
        )
    }

    /// Undoes the last batch, or redoes with `redo`, `ids` being selected, as
    /// a JSON array. Answers `{changed, gone, select, waiting}`: the ids of the
    /// selection that no longer exist, what to select in place of all of it if
    /// anything, and whether a note waits for the one it leads to. Answers
    /// nothing where there is nothing to do.
    #[wasm_bindgen(js_name = keysHistory)]
    pub fn keys_history(
        &mut self,
        redo: bool,
        ids: &str,
        entering: bool,
    ) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.keys
            .history(&mut self.session, redo, &ids, entering)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Starts the lengths mode as `Lengths::start` describes, `ids` a JSON
    /// array and `range` the held bars. To be called before entry is left,
    /// which is what says where playing began. `false` where there is no note
    /// to start on.
    #[wasm_bindgen(js_name = lengthsStart)]
    pub fn lengths_start(
        &mut self,
        ids: &str,
        range: Option<String>,
        voice: Option<u8>,
        page: usize,
    ) -> Result<bool, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let range: Option<BarRange> = range
            .map(|range| serde_json::from_str(&range))
            .transpose()
            .map_err(refused)?;
        let started = Lengths::start(
            &self.session,
            &mut self.keys,
            &ids,
            range.as_ref(),
            voice,
            page,
        );
        let found = started.is_some();
        if found {
            self.lengths = started;
        }
        Ok(found)
    }

    /// Makes what is selected, `ids` as a JSON array, the current unit of the
    /// lengths mode. `false` where no note or rest is selected.
    #[wasm_bindgen(js_name = lengthsFollow)]
    pub fn lengths_follow(&mut self, ids: &str) -> Result<bool, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        Ok(self
            .lengths
            .as_mut()
            .is_some_and(|lengths| lengths.follow(&self.session, &ids)))
    }

    /// The ids of the current unit of the lengths mode, as a JSON array.
    #[wasm_bindgen(js_name = lengthsCurrent)]
    pub fn lengths_current(&self) -> Result<String, JsError> {
        written(self.lengths.as_ref().map_or(&[][..], Lengths::current))
    }

    /// How long the current unit is written, as a `Duration`.
    #[wasm_bindgen(js_name = lengthsDuration)]
    pub fn lengths_duration(&self) -> Result<Option<String>, JsError> {
        self.lengths
            .as_ref()
            .and_then(|lengths| lengths.duration(&self.session))
            .as_ref()
            .map(written)
            .transpose()
    }

    /// Whether everything in `ids`, a JSON array, is of the current unit, so
    /// that a key of the mode acts on all that is selected.
    #[wasm_bindgen(js_name = lengthsHolds)]
    pub fn lengths_holds(&self, ids: &str) -> Result<bool, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        Ok(self
            .lengths
            .as_ref()
            .is_some_and(|lengths| lengths.holds(&self.session, &ids)))
    }

    /// Acts on one `LengthKey`, given as JSON, with `ids` selected. Answers
    /// `"Ignored"`, `{"Refused": ...}` or `{"Done": {changed, select, heard}}`;
    /// what is done is already applied.
    #[wasm_bindgen(js_name = lengthsAct)]
    pub fn lengths_act(&mut self, ids: &str, key: &str) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let key: LengthKey = serde_json::from_str(key).map_err(refused)?;
        let step = match &mut self.lengths {
            Some(lengths) => lengths.act(&mut self.session, &ids, key).map_err(refused)?,
            None => LengthStep::Ignored,
        };
        written(step)
    }

    /// One MIDI message of a keyboard in the lengths mode, with `ids` selected.
    /// A press is acted on only where `accept`; a release always is. Answers as
    /// [`Otofu::lengths_act`] does.
    #[wasm_bindgen(js_name = lengthsKey)]
    pub fn lengths_key(
        &mut self,
        bytes: &[u8],
        ids: &str,
        accept: bool,
    ) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let step = match (&mut self.lengths, KeyEvent::from_midi1(bytes)) {
            (Some(lengths), Some(event)) => lengths
                .key(&mut self.session, &ids, event, accept)
                .map_err(refused)?,
            // Clock, pedals and the like.
            _ => LengthStep::Ignored,
        };
        written(step)
    }

    /// [`Otofu::keys_history`] in the lengths mode, which brings its own place
    /// back.
    #[wasm_bindgen(js_name = lengthsHistory)]
    pub fn lengths_history(&mut self, redo: bool, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.lengths
            .as_mut()
            .and_then(|lengths| lengths.history(&mut self.session, redo, &ids))
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The start of the current unit, to draw the caret at; as
    /// [`Otofu::caret_line`].
    #[wasm_bindgen(js_name = lengthsCaret)]
    pub fn lengths_caret(&self) -> Result<Option<String>, JsError> {
        self.lengths
            .as_ref()
            .and_then(|lengths| lengths.caret(&self.session))
            .and_then(|caret| self.session.caret_line(&caret))
            .as_ref()
            .map(written)
            .transpose()
    }

    /// A click or another choice of a note, after which a dot means the note
    /// chosen, not the one the last key left.
    #[wasm_bindgen(js_name = lengthsTouched)]
    pub fn lengths_touched(&mut self) {
        if let Some(lengths) = &mut self.lengths {
            lengths.touched();
        }
    }

    /// Forgets which keys are held, when the release of one may never come.
    #[wasm_bindgen(js_name = lengthsReleased)]
    pub fn lengths_released(&mut self) {
        if let Some(lengths) = &mut self.lengths {
            lengths.release_all();
        }
    }

    /// Alt+G: turns the held chords into grace notes, or grace notes back, or
    /// with `entering` has the note just entered wait for the one it leads to.
    /// `ids` is a JSON array. Answers `"Waiting"`, `"Dropped"`, `{"Refused":
    /// "NoNote"}` or `{"Refused": "NoPlace"}`, or `{"Entered": {changed,
    /// entered, onset, heard}}`; an entry is already applied.
    #[wasm_bindgen(js_name = keysGrace)]
    pub fn keys_grace(&mut self, ids: &str, entering: bool) -> Result<String, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        let graced = self
            .keys
            .grace(&mut self.session, &ids, entering)
            .map_err(refused)?;
        written(graced)
    }

    /// Whether a note entered in `voice` takes a waiting note as its grace.
    #[wasm_bindgen(js_name = graceWaits)]
    pub fn grace_waits(&self, voice: Option<u8>) -> bool {
        self.keys.grace_waits(&self.session, voice)
    }

    /// What putting a stroke through the held grace notes, or taking it off
    /// where all have one, takes, as one batch for `apply`. Answers nothing
    /// where no grace note is held.
    #[wasm_bindgen(js_name = graceSlash)]
    pub fn grace_slash(&self, ids: &str) -> Result<Option<String>, JsError> {
        let ids: Vec<Id> = serde_json::from_str(ids).map_err(refused)?;
        self.session
            .grace_slash(&ids)
            .as_ref()
            .map(written)
            .transpose()
    }

    /// The page an id is drawn on and the union of its hit boxes there, as
    /// `{"page", "rect"}`; nothing where nothing drawn answers to it.
    #[wasm_bindgen(js_name = drawnAt)]
    pub fn drawn_at(&self, id: f64) -> Result<Option<String>, JsError> {
        self.session
            .drawn_at(read_id(id)?)
            .map(|(page, rect)| written(DrawnAt { page, rect }))
            .transpose()
    }
}

/// Where [`Otofu::drawn_at`] found an id.
#[derive(Serialize)]
struct DrawnAt {
    page: usize,
    rect: Rect,
}

/// An empty document to start writing music in, as text a save would produce.
///
/// Not a constructor. Making a document and opening one are the same act as
/// far as everything downstream is concerned, so this answers the file and the
/// caller opens it the way it opens a file off disk: one path, one place fonts
/// are handed over.
#[wasm_bindgen(js_name = blankDocument)]
pub fn blank_document(settings: &str) -> Result<String, JsError> {
    let settings: NewDocument = serde_json::from_str(settings).map_err(refused)?;
    Ok(settings.document().to_json())
}

/// A row of the instrument table. The names are in the order of
/// `NameLanguage`, the family's in English and Japanese.
#[derive(Serialize)]
struct TableRow {
    instrument: Instrument,
    family: [&'static str; 2],
    names: [&'static str; 3],
    short: [&'static str; 3],
}

/// Every instrument, in the order of a full score, where those of a family
/// stand together.
#[wasm_bindgen(js_name = instrumentTable)]
pub fn instrument_table() -> Result<String, JsError> {
    let rows: Vec<_> = Instrument::all()
        .iter()
        .map(|row| TableRow {
            instrument: row.instrument,
            family: row.family.names(),
            names: row.names,
            short: row.short,
        })
        .collect();
    written(rows)
}

/// What a search field shows for its text.
#[derive(Serialize)]
struct Found {
    found: Vec<Instrument>,
    best: Option<Instrument>,
}

/// The instruments a search finds, and the one to have chosen already, where
/// `language` is that of the interface.
#[wasm_bindgen(js_name = searchInstruments)]
pub fn search_instruments(text: &str, language: &str) -> Result<String, JsError> {
    written(Found {
        found: Instrument::search(text),
        best: Instrument::best_match(text, read_name(language)?),
    })
}

/// An ensemble a new score can start as, named in English and Japanese.
#[derive(Serialize)]
struct EnsembleRow {
    names: [&'static str; 2],
    instruments: &'static [Instrument],
}

/// Every ensemble offered, the one a new score starts as first.
#[wasm_bindgen]
pub fn ensembles() -> Result<String, JsError> {
    let rows: Vec<_> = Ensemble::all()
        .iter()
        .map(|ensemble| EnsembleRow {
            names: ensemble.names,
            instruments: ensemble.instruments,
        })
        .collect();
    written(rows)
}

/// Where one more instrument goes among those picked for a new score, `held` a
/// JSON array from the top. Answers nothing where their order does not tell.
#[wasm_bindgen]
pub fn placed(held: &str, new: &str) -> Result<Option<usize>, JsError> {
    let held: Vec<Option<Instrument>> = serde_json::from_str(held).map_err(refused)?;
    Ok(instrument::placed(&held, read_name(new)?))
}

/// The ending numbers a typed list such as "1, 2" or "1-3" stands for, or
/// nothing where it cannot be read.
#[wasm_bindgen(js_name = endingNumbers)]
pub fn ending_numbers(text: &str) -> Option<Vec<u8>> {
    read_ending_numbers(text)
}

/// The groups of a numerator typed into the Time Signature dialog, such as
/// `3+2`; nothing where it cannot be read.
/// [`Key::read`], for the Custom Key dialog: the `Key` as JSON.
#[wasm_bindgen(js_name = readKey)]
pub fn typed_key(text: &str) -> Result<Option<String>, JsError> {
    Key::read(text).map(written).transpose()
}

/// [`Key::signs`] of a `Key` as JSON.
#[wasm_bindgen(js_name = keySigns)]
pub fn key_signs(key: &str) -> Result<Option<String>, JsError> {
    let key: Key = serde_json::from_str(key).map_err(refused)?;
    Ok(key.signs())
}

#[wasm_bindgen(js_name = readGroups)]
pub fn numerator_groups(text: &str) -> Option<Vec<u8>> {
    read_groups(text)
}

/// The text of a `.otofu` file's bytes, for the [`Otofu`] constructor.
///
/// A file saved by this build is compressed and one from an older build is
/// plain JSON; this tells them apart so the front end does not have to.
#[wasm_bindgen(js_name = documentText)]
pub fn document_text(bytes: &[u8]) -> Result<String, JsError> {
    Document::file_text(bytes).map_err(refused)
}

/// A format in this build, as the front end lists it.
#[derive(Serialize)]
struct FormatInfo {
    id: &'static str,
    name: &'static str,
    reads: &'static [&'static str],
    writes: &'static [&'static str],
}

/// A text to paste into a lyrics field, its line ends and runs of separators
/// made into single ones.
#[wasm_bindgen(js_name = lyricPaste)]
pub fn lyric_paste(text: &str, replaces_all: bool) -> String {
    otofu_session::lyric_paste(text, replaces_all)
}

/// The session's `chord_name_paste`.
#[wasm_bindgen(js_name = chordNamePaste)]
pub fn chord_name_paste(text: &str, replaces_all: bool) -> String {
    otofu_session::chord_name_paste(text, replaces_all)
}

/// The formats this build reads and writes, as JSON:
/// `[{"id","name","reads":[…],"writes":[…]}]`.
///
/// The front end builds its file pickers and menus from this, so a format
/// turned off at build time disappears from the editor without the front end
/// being built differently.
#[wasm_bindgen]
pub fn formats() -> Result<String, JsError> {
    let formats: Vec<FormatInfo> = otofu_formats::all()
        .iter()
        .map(|format| FormatInfo {
            id: format.id(),
            name: format.name(),
            reads: format.reads(),
            writes: format.writes(),
        })
        .collect();
    written(formats)
}

/// A document read from a file of `extension`, as text a save would produce.
///
/// Not a constructor, for the same reason [`blank_document`] is not one: this
/// answers the file and the caller opens it the way it opens a file off disk.
/// Laid out with [`otofu_engrave::EngraveOptions::default`] folded with the
/// page settings the file declares, the same as `otofu save` uses when nothing
/// on its command line says otherwise.
///
/// The format is the one in this build that reads `extension`; the format
/// itself tells its containers apart from the bytes.
#[wasm_bindgen(js_name = importFile)]
pub fn import_file(bytes: &[u8], extension: &str) -> Result<String, JsError> {
    let format = otofu_formats::reader(extension).ok_or_else(|| {
        JsError::new(&format!("no format in this build reads .{extension} files"))
    })?;
    let imported = format.read(bytes).map_err(refused)?;
    Ok(Document::imported(imported).to_json())
}

/// A document read from a Standard MIDI File, as text a save would produce.
///
/// Not a constructor, for the same reason [`blank_document`] and
/// [`import_file`] are not one. `options` is the JSON an
/// [`otofu_midi::ImportOptions`] deserialises from — the front end's Import
/// MIDI File Options dialog, quantisation settings included.
#[cfg(feature = "midi")]
#[wasm_bindgen(js_name = importMidi)]
pub fn import_midi(bytes: &[u8], options: &str) -> Result<String, JsError> {
    let options: otofu_midi::ImportOptions = serde_json::from_str(options).map_err(refused)?;
    let score = otofu_midi::import(bytes, &options).map_err(refused)?;
    Ok(Document::new(score, otofu_engrave::EngraveOptions::default()).to_json())
}

/// Stands in for [`import_midi`] so that the exported names, and with them the
/// generated bindings, are the same whichever formats are built. The editor
/// hides MIDI when it is absent and never gets here.
#[cfg(not(feature = "midi"))]
#[wasm_bindgen(js_name = importMidi)]
pub fn import_midi(_bytes: &[u8], _options: &str) -> Result<String, JsError> {
    Err(JsError::new("this build does not read MIDI files"))
}

/// What a Standard MIDI File holds, as JSON, for the Track/Channel Mapping
/// dialog to build its rows from.
#[cfg(feature = "midi")]
#[wasm_bindgen(js_name = midiSummary)]
pub fn midi_summary(bytes: &[u8]) -> Result<String, JsError> {
    written(otofu_midi::summary(bytes).map_err(refused)?)
}

/// Stands in for [`midi_summary`], for the reason [`import_midi`]'s stand-in
/// exists.
#[cfg(not(feature = "midi"))]
#[wasm_bindgen(js_name = midiSummary)]
pub fn midi_summary(_bytes: &[u8]) -> Result<String, JsError> {
    Err(JsError::new("this build does not read MIDI files"))
}

/// The rows the Track/Channel Mapping dialog opens with for a file summary
/// (as [`midi_summary`] writes it), as JSON.
#[cfg(feature = "midi")]
#[wasm_bindgen(js_name = defaultMapping)]
pub fn default_mapping(summary: &str) -> Result<String, JsError> {
    let summary: otofu_midi::FileSummary = serde_json::from_str(summary).map_err(refused)?;
    written(otofu_midi::default_mapping(&summary))
}

/// Stands in for [`default_mapping`], for the reason [`import_midi`]'s
/// stand-in exists.
#[cfg(not(feature = "midi"))]
#[wasm_bindgen(js_name = defaultMapping)]
pub fn default_mapping(_summary: &str) -> Result<String, JsError> {
    Err(JsError::new("this build does not read MIDI files"))
}

/// The quantiser's own defaults, for the Quantization Settings dialog to open
/// on before anything has been saved to local storage — kept here rather than
/// duplicated in TypeScript, so the two never drift apart.
#[wasm_bindgen(js_name = quantisationDefaults)]
pub fn quantisation_defaults() -> Result<String, JsError> {
    written(otofu_quantise::Settings::default())
}

/// An id arriving from the front end.
///
/// The model hands ids out and offers no way to build one, which is what keeps
/// an invented id from naming something. One that arrives here came from a
/// click, so it is read back the way a saved file's is rather than through a
/// constructor that would let anything else in.
fn read_id(number: f64) -> Result<Id, JsError> {
    if number < 0.0 || number.fract() != 0.0 {
        return Err(JsError::new(&format!("{number} is not an id")));
    }
    serde_json::from_str(&format!("{}", number as u64)).map_err(refused)
}

/// A name the editor does not know, as storage written by another version may
/// hold, gives the form that is used where nothing was chosen.
fn quarter_form(name: &str) -> QuarterForm {
    match name {
        "Arrows" => QuarterForm::Arrows,
        _ => QuarterForm::default(),
    }
}

/// A bare name arriving from the front end — a mark role, `"Next"`, `"Sharp"`,
/// `"Eighth"` — read as the unit variant of that name.
///
/// It crosses as the name rather than as JSON, since that is what a caller
/// holds after reading one out of a hit or off a key binding.
fn read_name<T: DeserializeOwned>(name: &str) -> Result<T, JsError> {
    T::deserialize(name.into_deserializer())
        .map_err(|error: serde::de::value::Error| refused(error))
}

fn written<T: serde::Serialize>(value: T) -> Result<String, JsError> {
    serde_json::to_string(&value).map_err(refused)
}

fn refused(error: impl std::fmt::Display) -> JsError {
    JsError::new(&error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use otofu_model::SlideLength;
    use otofu_session::{BarAt, Changed, HeldBars, PartRefusal, PartRow, PartsDone, SwitchRow};

    /// `drawnAt`'s answer is read by the front end by these names.
    #[test]
    fn where_an_id_is_drawn_crosses_as_a_page_and_a_box() {
        let drawn = DrawnAt {
            page: 2,
            rect: Rect::new(1.0, 2.5, 3.0, 4.0),
        };
        assert_eq!(
            serde_json::to_string(&drawn).expect("an answer is writable"),
            r#"{"page":2,"rect":{"left":1.0,"top":2.5,"right":3.0,"bottom":4.0}}"#
        );
    }

    /// The page menu sends a mark as JSON, since a name cannot carry the length
    /// of a curve, and its item for a curve takes off any length.
    #[test]
    fn articulation_toggle_takes_a_mark_as_json() {
        let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts");
        let (Ok(font), Ok(metadata), Ok(glyphnames)) = (
            std::fs::read(format!("{fonts}/Bravura.otf")),
            std::fs::read_to_string(format!("{fonts}/bravura_metadata.json")),
            std::fs::read_to_string(format!("{fonts}/glyphnames.json")),
        ) else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let file = br#"<score-partwise><part id="P1"><measure number="1">
            <attributes><divisions>1</divisions></attributes>
            <note><pitch><step>C</step><octave>5</octave></pitch><duration>4</duration>
            <type>whole</type><notations><articulations><falloff line-length="long"/>
            </articulations></notations></note></measure></part></score-partwise>"#;
        let document = import_file(file, "musicxml").expect("the file is read");
        let engine = Otofu::new(&document, font, &metadata, &glyphnames, Vec::new())
            .expect("the document opens");
        let score = engine.session.score();
        let chord = score.parts[0].staves[0].measures[0].voices[0].events[0].ids()[0];
        let marks_after = |mark: &str| {
            let commands = engine
                .articulation_toggle(&written([chord]).expect("an id is writable"), mark)
                .expect("the mark is read")
                .expect("something changes");
            let commands: Vec<Command> = serde_json::from_str(&commands).expect("a batch");
            let [Command::SetArticulations { articulations, .. }] = &commands[..] else {
                panic!("not one chord's marks: {commands:?}");
            };
            articulations.clone()
        };
        let long = Articulation::Falloff(SlideLength::Long);
        assert_eq!(marks_after(r#"{"Falloff":"Short"}"#), []);
        assert_eq!(marks_after(r#""Staccato""#), [Articulation::Staccato, long]);
        assert_eq!(
            marks_after(r#"{"Doit":"Short"}"#),
            [Articulation::Doit(SlideLength::Short)]
        );
    }

    /// The front end names the keys of the lengths mode by these words.
    #[test]
    fn a_length_key_crosses_as_its_name() {
        let read = |json: &str| serde_json::from_str::<LengthKey>(json).ok();
        for (name, key) in [
            ("Dot", LengthKey::Dot),
            ("Tie", LengthKey::Tie),
            ("Tuplet", LengthKey::Tuplet),
            ("Rest", LengthKey::Rest),
            ("Delete", LengthKey::Delete),
            ("Next", LengthKey::Next),
            ("Previous", LengthKey::Previous),
        ] {
            assert_eq!(read(&format!("\"{name}\"")), Some(key));
        }
        assert_eq!(
            read(r#"{"Value":"Eighth"}"#),
            Some(LengthKey::Value(NoteValue::Eighth))
        );
    }

    /// The panel of instruments sends each change of the parts by these names,
    /// and reads the answer by them.
    #[test]
    fn a_part_edit_crosses_by_name() {
        let read = |json: &str| serde_json::from_str::<PartEdit>(json).expect("an edit is read");
        let id = |number: u64| serde_json::from_str::<Id>(&number.to_string()).expect("an id");
        assert_eq!(
            read(r#"{"Add":{"instrument":"Cello","below":null}}"#),
            PartEdit::Add {
                instrument: Instrument::Cello,
                below: None
            }
        );
        assert_eq!(
            read(r#"{"Remove":{"part":5}}"#),
            PartEdit::Remove { part: id(5) }
        );
        assert_eq!(
            read(r#"{"Move":{"part":5,"to":2}}"#),
            PartEdit::Move { part: id(5), to: 2 }
        );
        assert_eq!(
            read(r#"{"Change":{"part":5,"instrument":"ClarinetBFlat"}}"#),
            PartEdit::Change {
                part: id(5),
                instrument: Instrument::ClarinetBFlat
            }
        );
        assert_eq!(
            read(r#"{"Rename":{"part":5,"name":"Solo","short":null}}"#),
            PartEdit::Rename {
                part: id(5),
                name: Some("Solo".to_owned()),
                short: None
            }
        );

        assert_eq!(
            read(r#"{"Print":{"part":5,"short":true}}"#),
            PartEdit::Print {
                part: id(5),
                short: true
            }
        );

        let answer = |done: Result<Option<PartsDone>, PartRefusal>| written(done).ok();
        let done = PartsDone {
            changed: Changed {
                pages: 1,
                redraw: vec![0],
                added: vec![],
                parts: true,
            },
            part: Some(id(5)),
            octaves: -2,
            instrument: None,
            parted: false,
            homeless: vec![3],
        };
        assert_eq!(
            answer(Ok(Some(done))).as_deref(),
            Some(
                r#"{"Ok":{"changed":{"pages":1,"redraw":[0],"added":[],"parts":true},"part":5,"octaves":-2,"instrument":null,"parted":false,"homeless":[3]}}"#
            )
        );
        assert_eq!(answer(Ok(None)).as_deref(), Some(r#"{"Ok":null}"#));
        for (refusal, name) in [
            (PartRefusal::LastPart, "LastPart"),
            (PartRefusal::Drums, "Drums"),
            (PartRefusal::Gone, "Gone"),
        ] {
            assert_eq!(answer(Err(refusal)), Some(format!(r#"{{"Err":"{name}"}}"#)));
        }

        let row = PartRow {
            id: id(5),
            label: "Cello".to_owned(),
            name: Some("Cello".to_owned()),
            short: None,
            instrument: Some(Instrument::Cello),
            switches: vec![],
        };
        assert_eq!(
            written(row).ok().as_deref(),
            Some(
                r#"{"id":5,"label":"Cello","name":"Cello","short":null,"instrument":"Cello","switches":[]}"#
            )
        );
        let held = HeldBars {
            first: 1,
            last: 2,
            ids: vec![],
            staves: (id(3), id(9)),
        };
        assert_eq!(
            written(held).ok().as_deref(),
            Some(r#"{"first":1,"last":2,"ids":[],"staves":[3,9]}"#)
        );

        assert!(
            search_instruments("bass", "English")
                .ok()
                .is_some_and(|found| found.ends_with(r#""best":"Bass"}"#))
        );
        assert!(instrument_table().ok().is_some_and(|table| table.contains(
            r#"{"instrument":"Cello","family":["Strings","弦楽器"],"names":["Cello","チェロ","Violoncello"]"#
        )));
        assert!(ensembles().ok().is_some_and(|all| {
            all.starts_with(r#"[{"names":["Piano","ピアノ"],"instruments":["Piano"]}"#)
        }));
        assert_eq!(
            placed(r#"["Violin","Cello"]"#, "Viola").ok().flatten(),
            Some(1)
        );
    }

    /// The page menu and the rows of changes send these edits, and the panel
    /// reads the changes and the message of the octaves by these names.
    #[test]
    fn a_switch_crosses_by_name() {
        let read = |json: &str| serde_json::from_str::<PartEdit>(json).expect("an edit is read");
        let id = |number: u64| serde_json::from_str::<Id>(&number.to_string()).expect("an id");
        let bar = |measure| BarAt {
            part: 0,
            staff: 0,
            measure,
        };
        assert_eq!(
            read(
                r#"{"PlayBars":{"bars":{"from":{"part":0,"staff":0,"measure":1},"to":{"part":0,"staff":0,"measure":2},"stack":false},"instrument":"ClarinetBFlat"}}"#
            ),
            PartEdit::PlayBars {
                bars: BarRange {
                    from: bar(1),
                    to: bar(2),
                    stack: false
                },
                instrument: Instrument::ClarinetBFlat
            }
        );
        assert_eq!(
            read(r#"{"PlaySwitch":{"part":5,"measure":9,"instrument":"AltoSax"}}"#),
            PartEdit::PlaySwitch {
                part: id(5),
                measure: id(9),
                instrument: Instrument::AltoSax
            }
        );
        assert_eq!(
            read(r#"{"DropSwitch":{"part":5,"measure":9}}"#),
            PartEdit::DropSwitch {
                part: id(5),
                measure: id(9)
            }
        );

        let row = PartRow {
            id: id(5),
            label: "Flute".to_owned(),
            name: None,
            short: None,
            instrument: Some(Instrument::Flute),
            switches: vec![SwitchRow {
                measure: id(9),
                number: 2,
                instrument: Some(Instrument::Piccolo),
            }],
        };
        assert_eq!(
            written(row).ok().as_deref(),
            Some(
                r#"{"id":5,"label":"Flute","name":null,"short":null,"instrument":"Flute","switches":[{"measure":9,"number":2,"instrument":"Piccolo"}]}"#
            )
        );
        let done = PartsDone {
            changed: Changed {
                pages: 1,
                redraw: vec![],
                added: vec![],
                parts: true,
            },
            part: Some(id(5)),
            octaves: 1,
            instrument: Some(Instrument::Piccolo),
            parted: false,
            homeless: vec![],
        };
        assert!(
            written(done)
                .ok()
                .is_some_and(|done| done.contains(r#""octaves":1,"instrument":"Piccolo""#))
        );
    }

    /// The keys and the page menu name the signs by these words, both ways,
    /// and the setting of the form by its own.
    #[test]
    fn quarter_sign_crosses_by_name() {
        for (name, sign) in [
            ("QuarterSharp", Accidental::QuarterSharp),
            ("ThreeQuarterSharp", Accidental::ThreeQuarterSharp),
            ("QuarterFlat", Accidental::QuarterFlat),
            ("ThreeQuarterFlat", Accidental::ThreeQuarterFlat),
            ("NaturalUp", Accidental::NaturalUp),
            ("NaturalDown", Accidental::NaturalDown),
            ("SharpUp", Accidental::SharpUp),
            ("SharpDown", Accidental::SharpDown),
            ("FlatUp", Accidental::FlatUp),
            ("FlatDown", Accidental::FlatDown),
        ] {
            let quoted = format!("\"{name}\"");
            assert_eq!(written(sign).ok().as_deref(), Some(quoted.as_str()));
            assert_eq!(read_name::<Accidental>(name).ok(), Some(sign));
        }
        assert_eq!(quarter_form("Stein"), QuarterForm::Stein);
        assert_eq!(quarter_form("Arrows"), QuarterForm::Arrows);
        assert_eq!(quarter_form("arrows"), QuarterForm::Stein);
    }

    /// The front end names the mode by these words, which `read_name` reads.
    /// Read through serde directly, since a refusal builds a `JsError`, which
    /// only exists on wasm.
    #[test]
    fn an_entry_mode_crosses_as_its_name() {
        let read = |name: &str| {
            <EntryMode as serde::Deserialize>::deserialize(name.into_deserializer())
                .map_err(|error: serde::de::value::Error| error.to_string())
        };
        assert_eq!(read("Insert"), Ok(EntryMode::Insert));
        assert_eq!(read("Overwrite"), Ok(EntryMode::Overwrite));
        assert!(
            read("insert").is_err(),
            "a name the engine does not use is refused"
        );
    }
}
