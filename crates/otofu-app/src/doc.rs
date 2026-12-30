//! The document a window holds, and the rules about the files it comes from
//! and goes to.

use std::{
    ffi::OsStr,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use otofu_document::{Document, DocumentError, Origin, Sound};
use otofu_drawlist::{DrawItem, Point};
use otofu_engrave::EngraveOptions;
use otofu_font::FontLibrary;
use otofu_model::{Command, EditError, Id, NameLanguage, QuarterForm};
use otofu_session::{
    Aim, Changed, Entry, EntryMode, Graced, History, KeyEntry, KeyEvent, LengthKey, LengthStep,
    Lengths, NewDocument, PartEdit, PartRefusal, PartRow, PartsDone, Pressed, Session, View, With,
};

use crate::{
    assets::Fonts,
    i18n::{Msg, tr, trf},
};

/// What opening a file produced.
// A document is moved once per open, so a box would only add a hop for callers.
#[allow(clippy::large_enum_variant)]
pub enum Opening {
    Ready(Doc),
    /// A MIDI file waits for the choices of the import dialog.
    Midi {
        bytes: Vec<u8>,
        name: String,
    },
}

/// Why a file could not be opened.
#[derive(Debug)]
pub enum OpenError {
    Read {
        path: PathBuf,
        source: io::Error,
    },
    Document(DocumentError),
    /// The format's own error.
    Format {
        format: &'static str,
        source: otofu_formats::FormatError,
    },
    /// No format in this build reads the extension.
    Unsupported {
        extension: String,
    },
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "could not read {}: {source}", path.display()),
            Self::Document(error) => error.fmt(f),
            Self::Format { format, source } => {
                write!(f, "could not read the {format} file: {source}")
            }
            Self::Unsupported { extension } => {
                write!(f, "no format in this build reads .{extension} files")
            }
        }
    }
}

impl std::error::Error for OpenError {}

impl From<DocumentError> for OpenError {
    fn from(error: DocumentError) -> Self {
        Self::Document(error)
    }
}

/// An open document: the session that edits it, the fonts it is set in, and
/// where it came from.
pub struct Doc {
    session: Session,
    text: Arc<FontLibrary>,
    origin: Origin,
    file: Option<OnDisk>,
    name: String,
    unsaved: bool,
    /// The language of the names in the score the app starts with, which
    /// [`Doc::follow_names`] keeps with the setting; `None` for any other.
    started: Option<NameLanguage>,
    /// The application's choice of quarter-tone signs, which the session is
    /// given; kept here for a score that is made again.
    quarter_form: QuarterForm,
}

/// The file a document is saved to, and what it held when this app last read
/// or wrote it, which tells a change made by another program.
struct OnDisk {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Doc {
    fn start(
        document: Document,
        origin: Origin,
        file: Option<OnDisk>,
        name: String,
        fonts: &Fonts,
    ) -> Doc {
        let text = fonts.library_for(document.options.lyrics.family.as_deref());
        Doc {
            session: Session::open(document, fonts.music(), Box::new(text.clone())),
            text,
            origin,
            file,
            name,
            unsaved: false,
            started: None,
            quarter_form: QuarterForm::default(),
        }
    }

    /// `.otofu` or `.json` through `Document::open`; any other extension through
    /// `otofu_formats::reader` and `Document::imported`; MIDI waits for options.
    pub fn open_path(path: &Path, fonts: &Fonts) -> Result<Opening, OpenError> {
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let extension = path
            .extension()
            .and_then(OsStr::to_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let read = |source| OpenError::Read {
            path: path.to_owned(),
            source,
        };

        if matches!(extension.as_str(), "otofu" | "json") {
            let bytes = fs::read(path).map_err(read)?;
            let opened = Document::open(&Document::file_text(&bytes)?)?;
            let file = OnDisk {
                path: path.to_owned(),
                bytes,
            };
            let doc = Doc::start(opened.document, opened.origin, Some(file), name, fonts);
            return Ok(Opening::Ready(doc));
        }

        let format =
            otofu_formats::reader(&extension).ok_or(OpenError::Unsupported { extension })?;
        let bytes = fs::read(path).map_err(read)?;
        if format.id() == "midi" {
            return Ok(Opening::Midi { bytes, name });
        }
        let imported = format.read(&bytes).map_err(|source| OpenError::Format {
            format: format.name(),
            source,
        })?;
        let doc = Doc::start(
            Document::imported(imported),
            Origin::Current,
            None,
            name,
            fonts,
        );
        Ok(Opening::Ready(doc))
    }

    /// Imports MIDI bytes that `open_path` held back, with the dialog's
    /// choices.
    #[cfg(feature = "midi")]
    pub fn import_midi(
        bytes: &[u8],
        name: &str,
        options: &otofu_midi::ImportOptions,
        fonts: &Fonts,
    ) -> Result<Doc, OpenError> {
        let score = otofu_midi::import(bytes, options).map_err(|error| OpenError::Format {
            format: "MIDI",
            source: error.into(),
        })?;
        let document = Document::new(score, Default::default());
        Ok(Doc::start(
            document,
            Origin::Current,
            None,
            name.to_owned(),
            fonts,
        ))
    }

    /// A document restored from a recovery copy: unsaved, named `name`, with no
    /// file, so the first save asks where to write.
    pub fn recovered(bytes: &[u8], name: &str, fonts: &Fonts) -> Result<Doc, OpenError> {
        let opened = Document::open(&Document::file_text(bytes)?)?;
        let mut doc = Doc::start(opened.document, opened.origin, None, name.to_owned(), fonts);
        doc.unsaved = true;
        Ok(doc)
    }

    pub fn new_blank(settings: &NewDocument, fonts: &Fonts) -> Doc {
        Doc::start(
            settings.document(),
            Origin::Current,
            None,
            "untitled.otofu".to_owned(),
            fonts,
        )
    }

    /// The score a window starts with, its names in `names`.
    pub fn startup(names: NameLanguage, fonts: &Fonts) -> Doc {
        let settings = NewDocument {
            names,
            ..NewDocument::default()
        };
        let mut doc = Doc::new_blank(&settings, fonts);
        doc.started = Some(names);
        doc
    }

    /// Makes the score the app started with again, its names in `names`, while
    /// nothing has been done to it, and says whether it did. With one part the
    /// name is not printed, yet what is added later follows it. The same ids
    /// come out, so what the window holds by id stays good.
    pub fn follow_names(&mut self, names: NameLanguage, fonts: &Fonts) -> bool {
        let untouched = !self.unsaved
            && self.file.is_none()
            && !self.session.can_undo()
            && !self.session.can_redo();
        if !untouched || self.started.is_none_or(|held| held == names) {
            return false;
        }
        let (view, form) = (self.session.view(), self.quarter_form);
        *self = Doc::startup(names, fonts);
        self.session.set_view(view);
        self.set_quarter_form(form);
        true
    }

    /// Gives the session the preference. Not through [`Doc::session_mut`]: no
    /// score changes, so there is nothing to save.
    pub fn set_quarter_form(&mut self, preferred: QuarterForm) {
        self.quarter_form = preferred;
        self.session.set_quarter_form(preferred);
    }

    pub fn preferred_quarter_form(&self) -> QuarterForm {
        self.quarter_form
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Applies `commands` as one edit; unsaved only if the score took them.
    pub fn apply(&mut self, commands: Vec<Command>) -> Result<Changed, EditError> {
        let changed = self.session.apply(commands)?;
        self.unsaved = true;
        Ok(changed)
    }

    /// For edits from outside the editor; taking it sets the unsaved flag.
    pub fn session_mut(&mut self) -> &mut Session {
        self.unsaved = true;
        &mut self.session
    }

    /// Gives a keyboard's key to `keys`. Not through [`Doc::session_mut`]:
    /// most key events edit nothing, and must leave the document saved.
    pub fn key(
        &mut self,
        keys: &mut KeyEntry,
        event: KeyEvent,
        accept: bool,
        with: With,
    ) -> Result<Pressed, EditError> {
        let pressed = keys.key(&mut self.session, event, accept, with)?;
        self.unsaved |= matches!(pressed, Pressed::Entered(_));
        Ok(pressed)
    }

    /// Has `keys` enter a rest; like [`Doc::key`], unsaved only if it did.
    pub fn rest(&mut self, keys: &mut KeyEntry, with: With) -> Result<Pressed, EditError> {
        let pressed = keys.rest(&mut self.session, with)?;
        self.unsaved |= matches!(pressed, Pressed::Entered(_));
        Ok(pressed)
    }

    /// A dot while entering; like [`Doc::key`], unsaved only if the entry
    /// was made again.
    pub fn dot(
        &mut self,
        keys: &mut KeyEntry,
        ids: &[Id],
        mode: EntryMode,
    ) -> Result<Pressed, EditError> {
        let pressed = keys.dot(&mut self.session, ids, mode)?;
        self.unsaved |= matches!(pressed, Pressed::Entered(_));
        Ok(pressed)
    }

    /// Undoes or redoes; like [`Doc::key`], unsaved only if it did.
    pub fn history(
        &mut self,
        keys: &mut KeyEntry,
        redo: bool,
        ids: &[Id],
        entering: bool,
    ) -> Option<History> {
        let history = keys.history(&mut self.session, redo, ids, entering);
        self.unsaved |= history.is_some();
        history
    }

    /// Gives the lengths mode one of its keys; like [`Doc::key`], unsaved only
    /// if it edited.
    pub fn length(
        &mut self,
        lengths: &mut Lengths,
        ids: &[Id],
        key: LengthKey,
    ) -> Result<LengthStep, EditError> {
        let step = lengths.act(&mut self.session, ids, key)?;
        self.note(&step);
        Ok(step)
    }

    /// Gives the lengths mode a key of a keyboard; like [`Doc::length`].
    pub fn length_played(
        &mut self,
        lengths: &mut Lengths,
        ids: &[Id],
        event: KeyEvent,
        accept: bool,
    ) -> Result<LengthStep, EditError> {
        let step = lengths.key(&mut self.session, ids, event, accept)?;
        self.note(&step);
        Ok(step)
    }

    /// [`Doc::history`] in the lengths mode, which brings its own place back.
    pub fn length_history(
        &mut self,
        lengths: &mut Lengths,
        redo: bool,
        ids: &[Id],
    ) -> Option<History> {
        let history = lengths.history(&mut self.session, redo, ids);
        self.unsaved |= history.is_some();
        history
    }

    fn note(&mut self, step: &LengthStep) {
        self.unsaved |= matches!(
            step,
            LengthStep::Done {
                changed: Some(_),
                ..
            }
        );
    }

    /// Alt+G on `ids`; like [`Doc::key`], unsaved only if something was
    /// applied.
    pub fn grace(
        &mut self,
        keys: &mut KeyEntry,
        ids: &[Id],
        entering: bool,
    ) -> Result<Graced, EditError> {
        let graced = keys.grace(&mut self.session, ids, entering)?;
        self.unsaved |= matches!(graced, Graced::Entered(_));
        Ok(graced)
    }

    /// What a click enters, joined to a waiting grace note. Asking edits
    /// nothing, so the unsaved flag stays.
    pub fn placing(
        &mut self,
        keys: &KeyEntry,
        page: usize,
        point: Point,
        with: With,
        rest: bool,
    ) -> Option<Entry> {
        keys.placing(&mut self.session, page, point, with, rest)
    }

    /// The ink of what a click would enter. Asking edits nothing.
    pub fn preview(
        &mut self,
        keys: &KeyEntry,
        page: usize,
        point: Point,
        aim: Aim,
    ) -> Vec<DrawItem> {
        keys.preview(&mut self.session, page, point, aim)
    }

    /// Shows the score or one part. Not an edit, so the unsaved flag stays as
    /// it was; `None` where `view` names no part of the score.
    pub fn show_view(&mut self, view: View) -> Option<Changed> {
        self.session.set_view(view)
    }

    /// Sets the shown view's page layout as one undoable edit. The document is
    /// unsaved only when something changed; `None` where nothing did.
    pub fn set_options(&mut self, options: EngraveOptions) -> Option<Changed> {
        let changed = self.session.set_options(options)?;
        self.unsaved = true;
        Some(changed)
    }

    /// One change of the parts as one undoable edit; unsaved only if something
    /// changed, so a refused or empty one leaves the document as it was.
    pub fn edit_parts(
        &mut self,
        edit: &PartEdit,
        names: NameLanguage,
    ) -> Result<Option<PartsDone>, PartRefusal> {
        let done = self.session.edit_parts(edit, names)?;
        self.unsaved |= done.is_some();
        Ok(done)
    }

    /// Sets a part's sound, which is not an edit and not undoable. The
    /// document is unsaved only when something changed.
    pub fn set_sound(&mut self, sound: Sound) -> bool {
        let changed = self.session.set_sound(sound);
        self.unsaved |= changed;
        changed
    }

    /// What the picker calls `view`: the full score, the part's name, or its
    /// number in the score for a part the source left unnamed.
    pub fn view_label(&self, view: View) -> String {
        let View::Part(id) = view else {
            return tr(Msg::ViewScore).to_owned();
        };
        let parts = self.session.part_views();
        let at = parts
            .iter()
            .position(|part| part.id == id)
            .expect("a view names a part of the score");
        parts[at]
            .name
            .clone()
            .unwrap_or_else(|| trf(Msg::ViewPartUnnamed, &[("number", &(at + 1).to_string())]))
    }

    /// What the panel of instruments and the status line call the part `row`,
    /// which stands at `at`: its number where it has no name, as the view's
    /// picker does.
    pub fn part_label(row: &PartRow, at: usize) -> String {
        match row.label.is_empty() {
            true => trf(Msg::ViewPartUnnamed, &[("number", &(at + 1).to_string())]),
            false => row.label.clone(),
        }
    }

    /// The fonts the session was opened with, for painting its pages: the text
    /// faces, and Bravura for a backend that looks the music font up.
    pub fn text_fonts(&self) -> &Arc<FontLibrary> {
        &self.text
    }

    /// Which version of the format the file was, until the first save writes
    /// this build's.
    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// The file's name for the title and the status bar.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the document differs from what was last opened or saved.
    pub fn unsaved(&self) -> bool {
        self.unsaved
    }

    /// Whether the first save would overwrite a file of an older version.
    pub fn needs_older_confirmation(&self) -> bool {
        matches!(self.origin, Origin::Older { .. })
    }

    /// None for a new or imported document: Save then acts as Save As.
    pub fn save_target(&self) -> Option<&Path> {
        self.file.as_ref().map(|file| file.path.as_path())
    }

    /// Writes the file, sets the path, and clears the unsaved flag.
    pub fn save_to(&mut self, path: &Path) -> io::Result<()> {
        let bytes = self.session.document().to_file();
        self.write(path, bytes)
    }

    /// [`Doc::save_to`], unless `path` is the document's own file and another
    /// program has changed it: then nothing is written and `false` comes back.
    /// A file that is gone is written.
    pub fn save_if_unchanged(&mut self, path: &Path) -> io::Result<bool> {
        // Built before the file is read, so that only the write itself comes
        // after the check.
        let bytes = self.session.document().to_file();
        if let Some(file) = &self.file
            && file.path == path
        {
            // The contents, since a program can leave the size and the time as
            // they were, and can change the time without the contents.
            match fs::read(path) {
                Ok(held) if held != file.bytes => return Ok(false),
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        self.write(path, bytes)?;
        Ok(true)
    }

    fn write(&mut self, path: &Path, bytes: Vec<u8>) -> io::Result<()> {
        fs::write(path, &bytes)?;
        self.file = Some(OnDisk {
            path: path.to_owned(),
            bytes,
        });
        self.name = path.file_name().map_or_else(
            || self.name.clone(),
            |name| name.to_string_lossy().into_owned(),
        );
        // The file on disk now is this build's version.
        self.origin = Origin::Current;
        self.unsaved = false;
        Ok(())
    }

    /// The view shown as it now stands, unsaved edits included, as the PDF
    /// `otofu render` writes for the same score, part, settings and print
    /// flags. Export writes these bytes and Print prints them.
    pub fn pdf(
        &self,
        options: otofu_render_pdf::PdfOptions,
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        Ok(otofu_render_pdf::render_with(
            self.session.drawing(),
            &self.text,
            options,
        )?)
    }

    /// [`Doc::pdf`], written to `path`.
    pub fn write_pdf(
        &self,
        path: &Path,
        options: otofu_render_pdf::PdfOptions,
    ) -> Result<(), Box<dyn std::error::Error>> {
        fs::write(path, self.pdf(options)?)?;
        Ok(())
    }

    /// The view shown as it now stands, written by the format that writes
    /// `path`'s extension: what the web's Export writes for the same view.
    pub fn write_export(&self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let extension = path.extension().and_then(OsStr::to_str).unwrap_or_default();
        let format = otofu_formats::writer(extension)
            .ok_or_else(|| format!("no format in this build writes .{extension} files"))?;
        let bytes = format
            .write(
                &self.session.shown_score(),
                &otofu_document::source_layout_of(self.session.view_options()),
                extension,
            )
            .map_err(|error| error as Box<dyn std::error::Error>)?;
        fs::write(path, bytes)?;
        Ok(())
    }

    /// "<base>.otofu"
    pub fn suggested_name(&self) -> String {
        format!("{}.otofu", self.base_name())
    }

    /// The name an export of the shown view suggests: "<base>.<extension>" for
    /// the full score, "<base> - <part name>.<extension>" for a part. The
    /// part's name is the picker's label, so the file matches what is on
    /// screen.
    pub fn export_name(&self, extension: &str) -> String {
        let base = self.base_name();
        match self.session.view() {
            View::Score => format!("{base}.{extension}"),
            part => format!("{base} - {}.{extension}", file_safe(&self.view_label(part))),
        }
    }

    fn base_name(&self) -> String {
        Path::new(&self.name).file_stem().map_or_else(
            || self.name.clone(),
            |stem| stem.to_string_lossy().into_owned(),
        )
    }
}

/// `label` with every character a file name cannot hold on some platform
/// replaced by `_`.
fn file_safe(label: &str) -> String {
    label
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::file_safe;

    #[test]
    fn an_export_name_has_no_path_characters() {
        assert_eq!(file_safe("Flutes 1/2: \"a\""), "Flutes 1_2_ _a_");
        assert_eq!(file_safe("a\\b*c?d<e>f|g\th\u{7f}"), "a_b_c_d_e_f_g_h_");
        assert_eq!(file_safe("Flute"), "Flute");
    }
}
