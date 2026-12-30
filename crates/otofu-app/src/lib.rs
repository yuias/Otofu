//! Otofu's desktop score editor.

pub mod actions;
pub mod assets;
pub mod bar;
pub mod dialogs {
    pub mod ending;
    pub mod file_info;
    pub mod instrument;
    pub mod key;
    pub mod layout;
    #[cfg(feature = "midi")]
    pub mod midi_import;
    pub mod new_score;
    pub mod notice;
    pub mod pdf_export;
    pub mod preferences;
    #[cfg(feature = "midi")]
    pub mod quantisation;
    pub mod tempo;
    pub mod text;
    pub mod time_signature;
    #[cfg(feature = "midi")]
    pub mod track_mapping;
    pub mod tuplet;
}
pub mod doc;
pub mod editor;
pub mod i18n;
pub mod icons;
pub mod instrument_list;
pub mod instruments;
pub mod menu;
#[cfg(any(target_os = "macos", windows))]
pub mod menu_native;
#[cfg(feature = "midi")]
pub mod midi;
pub mod page;
pub mod palette;
pub mod playback;
pub mod prefs;
pub mod print;
#[cfg(target_os = "macos")]
mod quit;
pub mod recovery;
pub mod scene;
pub mod sounds;
pub mod status;
pub mod style;
pub mod typing;
pub mod ui_font;

use actions::Action;
use assets::Fonts;
use dialogs::{
    ending, file_info, instrument, key, layout, new_score,
    notice::{self, Answer, Notice},
    pdf_export, preferences, tempo, text, time_signature, tuplet,
};
use doc::{Doc, Opening};
use editor::{Editor, Effect, Leave};
use eframe::egui;
use i18n::{Msg, tr, trf};
use menu::MenuModel;
use otofu_audio::Output;
use otofu_midi_input::{Heard, Input};
use otofu_session::{BarChange, MarkChange, PartEdit};
use page::PageView;
use playback::Playback;
use prefs::Prefs;
use recovery::{Orphan, Poll, Recovery, Schedule};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Whether Command, not Ctrl, is the primary modifier.
const MAC: bool = cfg!(target_os = "macos");
/// Whether a native menu bar takes the accelerators of its items before egui
/// sees them.
const NATIVE_MENU: bool = cfg!(any(target_os = "macos", windows));

/// What the window is asking about, over the page. While it is shown, keys and
/// menu items do nothing.
#[derive(Debug)]
enum Ask {
    /// The file just opened came from a newer Otofu.
    Newer,
    /// Saving would overwrite a file of an older version.
    Older {
        as_new: bool,
        then: Option<Leave>,
    },
    /// Another program changed the file a save was about to write.
    Changed {
        then: Option<Leave>,
    },
    /// The document has edits that `Leave` would lose.
    Unsaved(Leave),
    /// A copy of unsaved edits was left by an Otofu that did not close. It
    /// stays locked by this process while it is offered.
    Recover(Orphan),
    Failed(String),
}

/// A dialog of the window's own, over the page. Like a notice it takes the
/// whole window while it is shown.
enum Form {
    NewScore,
    FileInfo(Box<file_info::Wanted>),
    Layout(Box<layout::Wanted>),
    /// The page menu's Time Signature…, for the bars held.
    TimeSignature(time_signature::Wanted),
    /// The page menu's Change Instrument…, for the bars held.
    Instrument(instrument::Wanted),
    /// The page menu's Tuplet…, for what was selected when it opened.
    Tuplet(tuplet::Wanted),
    /// The page menu's Ending Numbers…, for the bars held when it opened.
    Ending(ending::Wanted),
    /// The page menu's Key › Custom…, for the bars held when it opened.
    Key(key::Wanted),
    /// The page menu's Text… or Dynamic › Other…, or a double-click on a
    /// dynamic, for what was selected when it opened.
    Text(text::Wanted),
    /// The page menu's Tempo Mark…, or a double-click on a metronome mark.
    Tempo(tempo::Wanted),
    Preferences(preferences::Wanted),
    /// File › Export › PDF…: the options of the job, before the save panel.
    PdfExport(pdf_export::Wanted),
    /// A MIDI file waits for the choices of its import options.
    #[cfg(feature = "midi")]
    MidiImport(Box<dialogs::midi_import::Wanted>),
    /// MIDI › Quantization Settings….
    #[cfg(feature = "midi")]
    Quantisation(Box<dialogs::quantisation::Wanted>),
}

/// Work that waits for the end of the frame's `ui`: file dialogs block until
/// they are closed, and nothing may be half-drawn while one is open.
#[derive(Debug)]
enum Job {
    Leave(Leave),
    /// `then` is what the save was the way to, if anything.
    Save {
        as_new: bool,
        then: Option<Leave>,
    },
    ExportPdf,
    ExportMusicXml,
    Print,
}

/// Asks where to save the document, given the name to suggest.
type SavePanel = Box<dyn FnMut(&str) -> Option<PathBuf>>;

/// The editor window.
pub struct App {
    /// What every document opens with.
    pub fonts: Fonts,
    pub prefs: Prefs,
    pub editor: Editor,
    pub page: PageView,
    pub palette: palette::ToolPalette,
    ask: Option<Ask>,
    form: Option<Form>,
    /// What the New Score dialog was left holding, which it opens with again.
    new_score: new_score::Wanted,
    job: Option<Job>,
    /// Set when the user has chosen to close with unsaved edits, so that the
    /// close request that follows is let through.
    closing: bool,
    /// Where unsaved edits are kept in case the app goes down. Attached by
    /// `main`, so a test's `App` keeps none.
    recovery: Option<Recovery>,
    /// Attached by `main` where there is a sound device to play through, so a
    /// test's `App` has none and the window shows no Play button.
    playback: Option<Playback>,
    /// MIDI keyboards, attached by `main` where the platform has them.
    keyboards: Option<Input>,
    /// Whether the window had the focus in the last frame.
    had_focus: bool,
    /// The panel of instruments and volumes, which has the bar's button.
    sounds: sounds::Panel,
    /// The panel of instruments at the right of the page.
    instruments: instruments::Panel,
    schedule: Schedule,
    /// Copies left behind, newest last, offered one at a time.
    orphans: Vec<Orphan>,
    /// The title last sent to the window.
    title: String,
    /// [`system_save_panel`], unless a test has put its own.
    save_panel: SavePanel,
    /// Whether a menu was open when the last frame ended. egui forgets its open
    /// popups when a pass begins, so the keys cannot ask at the start of one.
    popup_open: bool,
    /// Set by the page menu's Paste, which asks the window for the clipboard.
    /// The text comes back as an event in a later frame, perhaps before
    /// `popup_open` has noticed that the menu closed.
    paste_requested: bool,
    /// Select All reached a text field: the next frame hands it the key.
    select_field: bool,
    /// Attached once the window exists, so a test's `App` has none.
    #[cfg(any(target_os = "macos", windows))]
    menu: Option<menu_native::NativeMenu>,
    /// The language the native menu's labels are in. Native items hold their
    /// text, so a change of language has to be sent to them.
    #[cfg(any(target_os = "macos", windows))]
    menu_locale: i18n::Locale,
}

impl App {
    pub fn new(fonts: Fonts, prefs: Prefs) -> Self {
        let mut editor = Editor::new(Doc::startup(prefs.names.language(), &fonts));
        editor
            .doc_mut()
            .set_quarter_form(prefs.quarter_signs.form());
        let schedule = Schedule::new(editor.doc().session().revision());
        Self {
            fonts,
            prefs,
            editor,
            page: PageView::default(),
            palette: palette::ToolPalette::default(),
            ask: None,
            form: None,
            new_score: new_score::Wanted::default(),
            job: None,
            closing: false,
            recovery: None,
            playback: None,
            keyboards: None,
            had_focus: false,
            sounds: sounds::Panel::default(),
            instruments: instruments::Panel::default(),
            schedule,
            orphans: Vec::new(),
            title: String::new(),
            save_panel: Box::new(system_save_panel),
            popup_open: false,
            paste_requested: false,
            select_field: false,
            #[cfg(any(target_os = "macos", windows))]
            menu: None,
            #[cfg(any(target_os = "macos", windows))]
            menu_locale: i18n::Locale::current(),
        }
    }

    /// Puts `panel` where the system's save panel is asked for, which a test
    /// cannot answer.
    pub fn set_save_panel(&mut self, panel: impl FnMut(&str) -> Option<PathBuf> + 'static) {
        self.save_panel = Box::new(panel);
    }

    pub fn menu_model(&self) -> MenuModel {
        MenuModel::new(&self.editor, self.prefs.paper, otofu_formats::all(), MAC)
    }

    /// Puts the menu bar on the window. Menus belong to the main thread, so
    /// this is called from the creation closure.
    pub fn attach_menu(&mut self, cc: &eframe::CreationContext<'_>) {
        #[cfg(any(target_os = "macos", windows))]
        {
            self.menu_locale = i18n::Locale::current();
            self.menu = Some(menu_native::NativeMenu::new(
                &cc.egui_ctx,
                cc,
                &self.menu_model(),
            ));
        }
        #[cfg(target_os = "macos")]
        quit::attach(&cc.egui_ctx);
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = cc;
    }

    /// Plays through `output`, which opens its device at the first Play.
    pub fn attach_playback(&mut self, output: Output) {
        self.playback = Some(Playback::new(output));
    }

    /// Takes notes from `input`, whose keyboards are open only while entering
    /// and in the lengths mode.
    pub fn attach_midi_input(&mut self, input: Input) {
        self.keyboards = Some(input);
    }

    /// Opens or closes the keyboards with the entry and lengths modes, and
    /// gives the editor what was played since the last frame. A press counts only where
    /// `accept`.
    fn hear_keyboards(&mut self, ctx: &egui::Context, accept: bool) {
        let Some(keyboards) = &mut self.keyboards else {
            return;
        };
        let now = ctx.input(|input| input.time);
        let wanted = self.editor.entering() || self.editor.setting_lengths();
        if let Some(seconds) = keyboards.listen(wanted, now) {
            ctx.request_repaint_after(Duration::from_secs_f64(seconds));
        }
        // Everything is taken in every frame, so that no press waits to be
        // entered later.
        for heard in keyboards.heard() {
            match heard {
                Heard::Key(event) => {
                    if self.editor.key(event, accept) {
                        self.page.invalidate();
                        ctx.request_repaint();
                    }
                }
                Heard::SourcesChanged => self.editor.release_keys(),
            }
        }
    }

    /// Whether a score is playing. `None` without an output, where there is
    /// nothing to play with.
    pub fn playing(&self) -> Option<bool> {
        self.playback.as_ref().map(Playback::playing)
    }

    /// The speed of playback in percent. Only where there is an output.
    pub fn speed(&self) -> Option<u32> {
        self.playback.as_ref().map(Playback::speed)
    }

    /// Sounds what the gestures since the last call entered, clicked or moved,
    /// where the setting is on and there is an output to sound it. True when
    /// it asked for a sound, which the player has to be called back to end.
    fn sound_heard(&mut self, ctx: &egui::Context) -> bool {
        let heard = self.editor.take_heard();
        let Some(playback) = &mut self.playback else {
            return false;
        };
        if heard.is_empty() || !self.prefs.sound_notes {
            return false;
        }
        let now = ctx.input(|input| input.time);
        playback.audition(self.editor.doc().session(), &heard, now);
        true
    }

    /// Draws the sounds panel and applies what was changed in it. A change of
    /// instrument or volume is the document's and marks it unsaved; mute and
    /// solo are the player's and last until another document is opened.
    fn show_sounds(&mut self, ctx: &egui::Context) {
        let Some(playback) = &mut self.playback else {
            return;
        };
        let was_open = self.sounds.is_open();
        let changes = self.sounds.show(ctx, self.editor.doc(), playback);
        for change in &changes {
            match *change {
                sounds::Change::Program(part, program) => {
                    let doc = self.editor.doc_mut();
                    let sound = otofu_document::Sound {
                        program,
                        ..doc.session().sound(part)
                    };
                    doc.set_sound(sound);
                }
                sounds::Change::Gain(part, gain_db) => {
                    let doc = self.editor.doc_mut();
                    let sound = otofu_document::Sound {
                        gain_db,
                        ..doc.session().sound(part)
                    };
                    doc.set_sound(sound);
                }
                sounds::Change::Mute(part, on) => playback.set_muted(part, on),
                sounds::Change::Solo(part, on) => playback.set_soloed(part, on),
            }
        }
        // The next frame sets the music up with the new sounds, or draws the
        // window without the panel.
        if !changes.is_empty() || was_open != self.sounds.is_open() {
            ctx.request_repaint();
        }
    }

    /// With the keys the panel of instruments', only Space, Undo, Redo and
    /// Save go on to the score, and in a text field only those that are not
    /// its own.
    fn keep_to_panel(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let typing = ctx.text_edit_focused();
        // A name half typed has an Undo of its own.
        let undo = !self.instruments.holds_typed_name(&self.editor);
        actions.retain(|action| match action {
            Action::Save => true,
            Action::Undo | Action::Redo => undo,
            Action::Play | Action::PlayFromStart => !typing,
            _ => false,
        });
        let passed = actions
            .iter()
            .any(|action| matches!(action, Action::Undo | Action::Redo));
        ctx.input_mut(|input| {
            input.events.retain(|event| match event {
                // egui would also click the focused button with Space.
                egui::Event::Key {
                    key: egui::Key::Space,
                    ..
                } => typing,
                // What goes to the score is not the field's to undo too.
                egui::Event::Key {
                    key: egui::Key::Z | egui::Key::Y,
                    modifiers,
                    ..
                } => !(passed && modifiers.command),
                _ => true,
            });
        });
    }

    /// The line the page draws, where there is one.
    pub fn line(&self) -> Option<playback::Line> {
        self.playback.as_ref()?.line(self.editor.doc().session())
    }

    /// Keeps recovery copies in `dir` and offers the ones left there by an
    /// Otofu that did not close. Without a slot of its own the app keeps no
    /// copies and offers none.
    pub fn attach_recovery(&mut self, dir: &Path) {
        match Recovery::claim(dir) {
            Ok(recovery) => {
                self.recovery = Some(recovery);
                self.orphans = recovery::orphans(dir);
                // Newest last, so that `pop` takes it.
                self.orphans.reverse();
                self.schedule = Schedule::new(self.editor.doc().session().revision());
            }
            Err(error) => eprintln!(
                "otofu-app: no recovery copies in {}: {error}",
                dir.display()
            ),
        }
    }

    /// Opens the file at `path` in place of the document held, and says so if
    /// it came from a newer Otofu. A MIDI file is imported at once if the
    /// options dialog was turned off, as File › Open does.
    pub fn open_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.open(path, false)
    }

    /// MIDI › Import MIDI File…: the options dialog is shown whatever it was
    /// set to for File › Open, so that it can be turned back on.
    pub fn import_midi_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.open(path, true)
    }

    #[cfg_attr(not(feature = "midi"), allow(unused_variables))]
    fn open(&mut self, path: &std::path::Path, ask: bool) -> Result<(), String> {
        let doc = match Doc::open_path(path, &self.fonts).map_err(|error| error.to_string())? {
            Opening::Ready(doc) => doc,
            #[cfg(feature = "midi")]
            Opening::Midi { bytes, name } => {
                if ask || !self.prefs.midi_import.skip_dialog {
                    self.form = Some(Form::MidiImport(Box::new(
                        dialogs::midi_import::Wanted::new(&self.prefs.midi_import, bytes, name),
                    )));
                    return Ok(());
                }
                let options = midi::to_options(
                    &self.prefs.midi_import,
                    &[],
                    self.prefs.quantisation.as_ref(),
                );
                Doc::import_midi(&bytes, &name, &options, &self.fonts)
                    .map_err(|error| error.to_string())?
            }
            #[cfg(not(feature = "midi"))]
            Opening::Midi { .. } => unreachable!("no format reads MIDI without the feature"),
        };
        self.install(doc);
        Ok(())
    }

    /// Replaces the document held, saying so if it came from a newer Otofu.
    fn install(&mut self, doc: Doc) {
        if matches!(doc.origin(), otofu_document::Origin::Newer { .. }) {
            self.ask = Some(Ask::Newer);
        }
        self.close_playback();
        self.editor = Editor::new(doc);
        self.hand_quarter_form();
        self.page.invalidate();
    }

    /// Tells the document held which quarter-tone signs are preferred.
    fn hand_quarter_form(&mut self) {
        let form = self.prefs.quarter_signs.form();
        self.editor.doc_mut().set_quarter_form(form);
    }

    /// Stops the sound and closes the device. The performance belongs to the
    /// document, and a new one may have the same revision as the old, and the
    /// same ids for its parts.
    fn close_playback(&mut self) {
        if let Some(playback) = &mut self.playback {
            playback.close();
        }
        self.sounds.close();
        self.instruments.forget();
    }

    /// Whether the panel of instruments is open.
    pub fn instruments_open(&self) -> bool {
        self.instruments.is_open()
    }

    /// Whether a notice or prompt is over the page.
    pub fn asking(&self) -> bool {
        self.ask.is_some()
    }

    /// Whether a dialog of the window's own is over the page.
    pub fn dialog_open(&self) -> bool {
        self.form.is_some()
    }

    fn open_or_say(&mut self, path: &std::path::Path, ask: bool) {
        if let Err(message) = self.open(path, ask) {
            self.ask = Some(Ask::Failed(format!("{}: {message}", path.display())));
        }
    }

    /// Replaces the document with the one in `orphan`'s copy. The copy is
    /// removed only once this process holds one of its own; if reading or
    /// opening fails it stays on disk to be offered at the next start.
    fn restore(&mut self, orphan: Orphan) {
        // Restore ends the offers for this start, whatever happens.
        self.orphans.clear();
        let recovered = orphan
            .bytes()
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                Doc::recovered(&bytes, orphan.name(), &self.fonts)
                    .map_err(|error| error.to_string())
            });
        let doc = match recovered {
            Ok(doc) => doc,
            Err(error) => {
                self.ask = Some(Ask::Failed(format!("{}: {error}", orphan.name())));
                return;
            }
        };
        self.install(doc);
        self.schedule = Schedule::new(self.editor.doc().session().revision());
        if self.write_copy()
            && let Err(error) = orphan.discard()
        {
            eprintln!("otofu-app: could not remove the recovered copy: {error}");
        }
    }

    /// Writes this slot's copy of the document now. Whether it was written;
    /// a failure is only reported on stderr, and the next edit tries again.
    fn write_copy(&mut self) -> bool {
        let Some(recovery) = &mut self.recovery else {
            return false;
        };
        let doc = self.editor.doc();
        let written = recovery.write(&doc.session().document().to_file(), doc.name());
        self.schedule.wrote();
        if let Err(error) = &written {
            eprintln!("otofu-app: could not write the recovery copy: {error}");
        }
        written.is_ok()
    }

    /// Writes the document, to a file picked first when `as_new` or when it
    /// has none, and then goes on to `then`. Declining the picker keeps
    /// everything as it was. Its own file is asked about first where another
    /// program has changed it, unless `replace` says that was answered.
    fn write(&mut self, ctx: &egui::Context, as_new: bool, replace: bool, then: Option<Leave>) {
        let own = self.editor.doc().save_target().filter(|_| !as_new);
        let (target, written) = match own.map(Path::to_owned) {
            Some(path) => {
                let doc = self.editor.doc_mut();
                let written = if replace {
                    doc.save_to(&path).map(|()| true)
                } else {
                    doc.save_if_unchanged(&path)
                };
                (path, written)
            }
            None => {
                let picked = (self.save_panel)(&self.editor.doc().suggested_name());
                let Some(path) = picked else { return };
                // The panel has asked about a file that is there.
                let path = with_extension(path, "otofu");
                let written = self.editor.doc_mut().save_to(&path).map(|()| true);
                (path, written)
            }
        };
        match written {
            Ok(true) => {
                self.editor.saved();
                if let Some(leave) = then {
                    self.run(ctx, Job::Leave(leave));
                }
            }
            Ok(false) => self.ask = Some(Ask::Changed { then }),
            Err(error) => {
                self.ask = Some(Ask::Failed(format!("{}: {error}", target.display())));
            }
        }
    }

    fn run(&mut self, ctx: &egui::Context, job: Job) {
        match job {
            Job::Leave(Leave::Close) => {
                self.closing = true;
                // Only Don't Save gets here with unsaved edits, and the user
                // has just said to drop them.
                if let Some(recovery) = &mut self.recovery
                    && let Err(error) = recovery.clear()
                {
                    eprintln!("otofu-app: could not remove the recovery copy: {error}");
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Job::Leave(Leave::New) => {
                self.new_score.open(self.prefs.names);
                self.form = Some(Form::NewScore);
            }
            Job::Leave(Leave::Open) => {
                let formats = otofu_formats::all();
                let documents = ["otofu", "json"];
                let readable: Vec<&str> = documents
                    .into_iter()
                    .chain(
                        formats
                            .iter()
                            .flat_map(|format| format.reads().iter().copied()),
                    )
                    .collect();
                let mut dialog = rfd::FileDialog::new()
                    .add_filter(tr(Msg::AppFilterReadable), &readable)
                    .add_filter(tr(Msg::AppFilterDocument), &documents);
                for format in formats {
                    dialog = dialog.add_filter(format.name(), format.reads());
                }
                if let Some(path) = dialog.pick_file() {
                    self.open_or_say(&path, false);
                }
            }
            Job::Leave(leave @ (Leave::Import | Leave::ImportMidi)) => {
                let midi = leave == Leave::ImportMidi;
                let id = if midi { "midi" } else { "musicxml" };
                let mut dialog = rfd::FileDialog::new();
                for format in otofu_formats::all()
                    .iter()
                    .filter(|format| format.id() == id)
                {
                    dialog = dialog.add_filter(format.name(), format.reads());
                }
                if let Some(path) = dialog.pick_file() {
                    self.open_or_say(&path, midi);
                }
            }
            Job::Save { as_new, then } => {
                if self.editor.doc().needs_older_confirmation() {
                    self.ask = Some(Ask::Older { as_new, then });
                } else {
                    self.write(ctx, as_new, false, then);
                }
            }
            Job::ExportPdf => {
                let doc = self.editor.doc();
                let picked = rfd::FileDialog::new()
                    .add_filter("PDF", &["pdf"])
                    .set_file_name(doc.export_name("pdf"))
                    .save_file();
                let Some(path) = picked else { return };
                let path = with_extension(path, "pdf");
                if let Err(error) = doc.write_pdf(&path, self.prefs.pdf.options()) {
                    self.ask = Some(Ask::Failed(format!("{}: {error}", path.display())));
                }
            }
            Job::ExportMusicXml => {
                let doc = self.editor.doc();
                let picked = rfd::FileDialog::new()
                    .add_filter("MusicXML", &["musicxml"])
                    .add_filter(tr(Msg::AppFilterMxl), &["mxl"])
                    .set_file_name(doc.export_name("musicxml"))
                    .save_file();
                let Some(path) = picked else { return };
                let compressed = path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("mxl"));
                let path = if compressed {
                    path
                } else {
                    with_extension(path, "musicxml")
                };
                match doc.write_export(&path) {
                    Ok(()) => self.editor.exported(&path),
                    Err(error) => {
                        self.ask = Some(Ask::Failed(format!("{}: {error}", path.display())));
                    }
                }
            }
            Job::Print => {
                let doc = self.editor.doc();
                let printed = doc
                    .pdf(self.prefs.pdf.options())
                    .and_then(|pdf| print::print(&pdf, &doc.export_name("pdf")));
                if let Err(error) = printed {
                    self.ask = Some(Ask::Failed(error.to_string()));
                }
            }
        }
    }

    /// The one path every action takes into the editor, whether it came from a
    /// key, a menu or a button.
    pub fn perform(&mut self, ctx: &egui::Context, action: Action) {
        // The menu bar takes the key before egui sees it, so a field being
        // typed in is handed it in the next pass over the input, with its text
        // left uncommitted.
        if action == Action::SelectAll && ctx.text_edit_focused() {
            self.select_field = true;
            ctx.request_repaint();
            return;
        }
        // A menu item or accelerator can arrive while a title is being typed
        // over. The text is the document's by then, so Save writes it and Undo
        // takes it back as one step. Escape is the field's own: egui drops the
        // focus on it before this runs, and the field abandons the edit.
        if action != Action::Select {
            self.instruments
                .commit(&mut self.editor, self.prefs.names.language());
            self.editor.commit_text();
            if self.editor.take_redraw() {
                self.page.invalidate();
                ctx.request_repaint();
            }
        }
        if action == Action::Instruments {
            self.instruments.toggle();
            ctx.request_repaint();
            return;
        }
        #[cfg(feature = "midi")]
        if action == Action::Quantisation {
            self.form = Some(Form::Quantisation(Box::new(
                dialogs::quantisation::Wanted::new(self.prefs.quantisation.as_ref()),
            )));
            ctx.request_repaint();
            return;
        }
        if action == Action::Preferences {
            self.form = Some(Form::Preferences(preferences::Wanted::new(
                &self.prefs,
                &self.fonts.music(),
            )));
            ctx.request_repaint();
            return;
        }
        if action == Action::Print {
            self.job = Some(Job::Print);
            ctx.request_repaint();
            return;
        }
        if matches!(action, Action::Play | Action::PlayFromStart) {
            if let Some(playback) = &mut self.playback {
                let now = ctx.input(|input| input.time);
                let session = self.editor.doc().session();
                let selected = self.editor.selected_to_play();
                if let Err(error) =
                    playback.toggle(session, selected, action == Action::PlayFromStart, now)
                {
                    self.ask = Some(Ask::Failed(trf(
                        Msg::AppPlayFailed,
                        &[("reason", &error.to_string())],
                    )));
                }
                ctx.request_repaint();
            }
            return;
        }
        if let Action::Speed(percent) = action {
            if let Some(playback) = &mut self.playback {
                playback.set_speed(percent);
                // The next frame sets the music up again.
                ctx.request_repaint();
            }
            return;
        }
        match action {
            // Nothing goes to the clipboard where there are no bars to copy,
            // and Cut deletes only what it copied: Windows also sends a cut
            // for Shift+Delete.
            Action::Copy | Action::Cut => {
                if let Some(text) = self.editor.copied() {
                    ctx.copy_text(text);
                    if action == Action::Cut {
                        self.perform(ctx, Action::Delete);
                    }
                }
                return;
            }
            // The text comes back as `Event::Paste`.
            Action::Paste => {
                if self.editor.holds_bars() {
                    self.paste_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                return;
            }
            _ => {}
        }
        match self.editor.perform(action) {
            Effect::None => {}
            Effect::Redraw => {
                self.page.invalidate();
                ctx.request_repaint();
            }
            Effect::Paper(paper) => self.prefs.paper = paper,
            Effect::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Effect::FileInfo => {
                let info = self.editor.doc().session().info();
                self.form = Some(Form::FileInfo(Box::new(file_info::Wanted::new(info))));
                ctx.request_repaint();
            }
            Effect::Layout => {
                let session = self.editor.doc().session();
                let label = self.editor.doc().view_label(session.view());
                self.form = Some(Form::Layout(Box::new(layout::Wanted::new(
                    session.view_options(),
                    label,
                ))));
                ctx.request_repaint();
            }
            Effect::TimeSignature => {
                if let Some(marks) = self.editor.bar_marks() {
                    self.form = Some(Form::TimeSignature(time_signature::Wanted::new(
                        &marks.time,
                    )));
                    ctx.request_repaint();
                }
            }
            Effect::ChangeInstrument => {
                if let Some((bars, current)) = self.editor.instrument_asked() {
                    self.form = Some(Form::Instrument(instrument::Wanted::new(bars, current)));
                    ctx.request_repaint();
                }
            }
            Effect::EndingNumbers => {
                if let Some((range, numbers)) = self.editor.ending_asked() {
                    self.form = Some(Form::Ending(ending::Wanted::new(range, &numbers)));
                    ctx.request_repaint();
                }
            }
            Effect::CustomKey => {
                if let Some((range, signs)) = self.editor.key_asked() {
                    self.form = Some(Form::Key(key::Wanted::new(range, signs)));
                    ctx.request_repaint();
                }
            }
            Effect::Tuplet => {
                if let Some((ids, entering, had)) = self.editor.tuplet_asked() {
                    self.form = Some(Form::Tuplet(tuplet::Wanted::new(ids, entering, had)));
                    ctx.request_repaint();
                }
            }
            Effect::Text(kind) => {
                if let Some((sources, mut held)) = self.editor.text_asked() {
                    held.kind = kind.unwrap_or(held.kind);
                    self.form = Some(Form::Text(text::Wanted::new(sources, held)));
                    ctx.request_repaint();
                }
            }
            Effect::Tempo => {
                if let Some((sources, held)) = self.editor.tempo_asked() {
                    self.form = Some(Form::Tempo(tempo::Wanted::new(sources, held)));
                    ctx.request_repaint();
                }
            }
            Effect::Leave(leave) => self.job = Some(Job::Leave(leave)),
            Effect::Unsaved(leave) => self.ask = Some(Ask::Unsaved(leave)),
            Effect::Save { as_new } => self.job = Some(Job::Save { as_new, then: None }),
            Effect::ExportMusicXml => self.job = Some(Job::ExportMusicXml),
            Effect::ExportPdf => {
                self.form = Some(Form::PdfExport(pdf_export::Wanted::new(&self.prefs.pdf)));
                ctx.request_repaint();
            }
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Every way of closing the window arrives here, including Quit, which
        // sends the request itself.
        if ctx.input(|input| input.viewport().close_requested()) {
            // A name still in its field is an edit to ask about too.
            self.instruments
                .commit(&mut self.editor, self.prefs.names.language());
            if !self.closing && self.editor.doc().unsaved() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.ask.get_or_insert(Ask::Unsaved(Leave::Close));
            } else {
                self.close_playback();
                // Dropped, which closes it, so that nothing later in this
                // frame opens it again.
                self.keyboards = None;
            }
        }
        #[cfg(target_os = "macos")]
        quit::set_free_to_quit(self.closing || !self.editor.doc().unsaved());
        let asking = self.asking() || self.dialog_open();
        #[cfg(any(target_os = "macos", windows))]
        if let Some(menu) = &mut self.menu {
            // Drained even while asking, so that clicks made before the prompt
            // do not run after it.
            for action in menu.events() {
                // Select All is a text field's too, a dialog's included.
                if !asking || action == Action::SelectAll && ctx.text_edit_focused() {
                    self.perform(ctx, action);
                }
            }
        }
        // A text field being typed in keeps its keys.
        // A menu that is open takes the keys, as in the web: Escape closes it
        // and an arrow does not move the note under it.
        let free = !asking && !ctx.egui_wants_keyboard_input();
        let in_panel = !asking && self.instruments.focused();
        if (free || in_panel) && !self.popup_open {
            let mut actions = ctx.input(|input| actions::pressed(&input.events, MAC, NATIVE_MENU));
            if in_panel {
                self.keep_to_panel(ctx, &mut actions);
            }
            // The sounds panel is no menu: Space plays while it is open, but
            // Escape and the arrows are for the panel, not the score behind it.
            if self.sounds.is_open() {
                actions.retain(|action| matches!(action, Action::Play | Action::PlayFromStart));
            }
            for action in actions {
                // Enter is struck too easily while entering to set a break
                // there; the page menu's items still do.
                if self.editor.entering()
                    && matches!(
                        action,
                        Action::Bars(BarChange::SystemBreak | BarChange::PageBreak)
                    )
                {
                    continue;
                }
                self.perform(ctx, action);
            }
        }
        if std::mem::take(&mut self.select_field) {
            ctx.input_mut(|input| {
                input.events.push(egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: Some(egui::Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                });
            });
        }
        // A paste the menu asked for is let through although the menu was
        // open when it was asked.
        let requested = std::mem::take(&mut self.paste_requested);
        if free && !in_panel && (requested || !self.popup_open) {
            let texts: Vec<String> = ctx.input(|input| {
                input
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::Paste(text) => Some(text.clone()),
                        _ => None,
                    })
                    .collect()
            });
            for text in texts {
                if self.editor.paste(&text) == Effect::Redraw {
                    self.page.invalidate();
                    ctx.request_repaint();
                }
            }
        }
        // After the actions, so that a key goes where they left the caret. Only
        // with the focus in the last frame too: keys struck while another
        // program was in front arrive together with its return.
        let focused = ctx.input(|input| input.focused);
        let had_focus = std::mem::replace(&mut self.had_focus, focused);
        self.hear_keyboards(ctx, free && focused && had_focus);
        // After the actions, so that an edit made by one of them reaches the
        // music in the same frame. A note they entered or moved sounds before
        // the player is asked when it next needs a frame.
        self.sound_heard(ctx);
        if let Some(playback) = &mut self.playback {
            let now = ctx.input(|input| input.time);
            let update = playback.update(self.editor.doc().session(), now);
            if let Some(error) = update.failed {
                self.ask.get_or_insert(Ask::Failed(trf(
                    Msg::AppPlayFailed,
                    &[("reason", &error.to_string())],
                )));
                ctx.request_repaint();
            }
            if let Some(seconds) = update.repaint_after {
                ctx.request_repaint_after(Duration::from_secs_f64(seconds));
            }
            // The line moves a little every frame.
            if playback.playing() {
                ctx.request_repaint();
            }
        }
        // After every way an action can arrive, so that an item turned off by
        // this frame's edit does not swallow its key in the next one.
        #[cfg(any(target_os = "macos", windows))]
        {
            let model = self.menu_model();
            if let Some(menu) = &mut self.menu {
                if self.menu_locale != i18n::Locale::current() {
                    menu.relabel(&model);
                    self.menu_locale = i18n::Locale::current();
                }
                menu.sync(&model);
            }
        }
        if self.ask.is_none()
            && self.form.is_none()
            && let Some(orphan) = self.orphans.pop()
        {
            self.ask = Some(Ask::Recover(orphan));
        }
        // Not once the user has chosen to close: a write still due must not
        // bring back a copy that Don't Save has just removed.
        if self.recovery.is_some() && !self.closing {
            let doc = self.editor.doc();
            let revision = doc.session().revision();
            if !doc.unsaved() {
                if let Some(recovery) = &mut self.recovery
                    && recovery.holds_copy()
                    && let Err(error) = recovery.clear()
                {
                    eprintln!("otofu-app: could not remove the recovery copy: {error}");
                }
                self.schedule = Schedule::new(revision);
            } else {
                match self.schedule.poll(revision, ctx.input(|input| input.time)) {
                    Poll::Idle => {}
                    Poll::Write => {
                        self.write_copy();
                    }
                    Poll::Wait(seconds) => {
                        ctx.request_repaint_after(Duration::from_secs_f64(seconds));
                    }
                }
            }
        }
        let title = self.editor.title();
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.prefs.save(storage);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let silenced = self
            .playback
            .as_ref()
            .is_some_and(|playback| playback.silenced(self.editor.doc().session().score()));
        if let Some(action) = bar::show(
            ui,
            &self.editor,
            self.playing(),
            self.speed().unwrap_or(100),
            &mut self.sounds,
            silenced,
        ) {
            let ctx = ui.ctx().clone();
            self.perform(&ctx, action);
        }
        let hints = self.editor.hints(MAC);
        status::show(ui, &self.editor.status(), &hints);
        // Before the page, which takes the room the panel leaves.
        let takes_escape =
            self.ask.is_none() && self.form.is_none() && !self.popup_open && !self.sounds.is_open();
        let names = self.prefs.names.language();
        self.instruments
            .show(ui, &mut self.editor, takes_escape, names);
        if self.editor.take_redraw() {
            self.page.invalidate();
            ui.ctx().request_repaint();
        }
        let work = style::palette_of(ui).work;
        let paper = self.prefs.paper;
        // After the bar, whose page buttons are the user's turns, and before
        // the page, which draws what this settles.
        if let Some(playback) = &mut self.playback {
            playback.follow(&mut self.editor, self.page.scrolled());
        }
        let line = self
            .playback
            .as_ref()
            .and_then(|playback| playback.line(self.editor.doc().session()));
        // Not only with a MIDI keyboard: the computer's keys act at the caret
        // too, so it has to be seen.
        let caret = self.editor.caret_line();
        let shown = egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(work))
            .show(ui, |ui| {
                self.page
                    .show(ui, &mut self.editor, paper, line.as_ref(), caret.as_ref())
            });
        let workspace = shown.response.rect;
        if let Some(action) = shown.inner {
            let ctx = ui.ctx().clone();
            self.perform(&ctx, action);
        }
        // A double-click on a metronome mark or a dynamic asks for its dialog.
        if let Some(action) = self.editor.take_double_clicked() {
            let ctx = ui.ctx().clone();
            self.perform(&ctx, action);
        }
        // A click that entered a note edited the page after it was drawn.
        if self.editor.take_redraw() {
            self.page.invalidate();
            ui.ctx().request_repaint();
        }
        let asked = self.palette.show(
            ui.ctx(),
            workspace,
            &mut self.editor,
            &mut self.prefs.palette,
            MAC,
        );
        if let Some(action) = asked {
            let ctx = ui.ctx().clone();
            self.perform(&ctx, action);
        }
        // What the page's clicks and drags did. The player is asked at the
        // next frame when it needs another, which is when the note must end.
        if self.sound_heard(ui.ctx()) {
            ui.ctx().request_repaint();
        }
        self.show_sounds(ui.ctx());

        let ctx = ui.ctx().clone();
        // Drawn before the notices, so that a close request while a dialog is
        // open puts its prompt on top.
        let closed = match &mut self.form {
            None => false,
            Some(Form::NewScore) => match new_score::show(&ctx, &mut self.new_score) {
                None => false,
                Some(new_score::Outcome::Cancel) => true,
                Some(new_score::Outcome::Create(settings)) => {
                    // Unsaved edits were asked about before the dialog opened,
                    // and nothing could be edited behind it since.
                    self.close_playback();
                    // Only now: what Cancel leaves is no choice made.
                    self.prefs.names = self.new_score.names;
                    self.editor = Editor::new(Doc::new_blank(&settings, &self.fonts));
                    self.page.invalidate();
                    true
                }
            },
            Some(Form::FileInfo(wanted)) => match file_info::show(&ctx, wanted) {
                None => false,
                Some(file_info::Outcome::Close) => true,
                Some(file_info::Outcome::Apply(info)) => {
                    self.editor.set_info(info);
                    if self.editor.take_redraw() {
                        self.page.invalidate();
                    }
                    true
                }
            },
            Some(Form::Layout(wanted)) => match layout::show(&ctx, wanted) {
                None => false,
                Some(layout::Outcome::Cancel) => true,
                Some(layout::Outcome::Apply(options)) => {
                    self.editor.set_options(options);
                    if self.editor.take_redraw() {
                        self.page.invalidate();
                    }
                    true
                }
            },
            // The dialog takes the whole window, so the bars held are still
            // the ones it was opened on.
            Some(Form::TimeSignature(wanted)) => match time_signature::show(&ctx, wanted) {
                None => false,
                Some(time_signature::Outcome::Cancel) => true,
                Some(time_signature::Outcome::Apply(time)) => {
                    self.editor.change_metre(&time);
                    if self.editor.take_redraw() {
                        self.page.invalidate();
                    }
                    true
                }
            },
            Some(Form::Instrument(wanted)) => match instrument::show(&ctx, wanted) {
                None => false,
                Some(instrument::Outcome::Cancel) => true,
                Some(instrument::Outcome::Choose(instrument)) => {
                    let edit = PartEdit::PlayBars {
                        bars: wanted.bars,
                        instrument,
                    };
                    self.editor.edit_parts(&edit, self.prefs.names.language());
                    if self.editor.take_redraw() {
                        self.page.invalidate();
                    }
                    true
                }
            },
            Some(Form::Tuplet(wanted)) => match tuplet::show(&ctx, wanted) {
                None => false,
                Some(tuplet::Outcome::Cancel) => true,
                Some(tuplet::Outcome::Apply(ratio)) => {
                    if wanted.had.is_some() {
                        self.editor.change_tuplet(&wanted.ids, ratio);
                    } else {
                        self.editor.make_tuplet(&wanted.ids, ratio, wanted.entering);
                    }
                    if self.editor.take_redraw() {
                        self.page.invalidate();
                    }
                    true
                }
            },
            Some(Form::Ending(wanted)) => match ending::show(&ctx, wanted) {
                None => false,
                Some(ending::Outcome::Cancel) => true,
                Some(ending::Outcome::Apply(numbers)) => {
                    self.editor.number_ending(&wanted.range, &numbers);
                    if self.editor.take_redraw() {
                        self.page.invalidate();
                    }
                    true
                }
            },
            Some(Form::Key(wanted)) => match key::show(&ctx, wanted) {
                None => false,
                Some(key::Outcome::Cancel) => true,
                Some(key::Outcome::Apply(key)) => {
                    self.editor.change_key(&wanted.range, &key);
                    if self.editor.take_redraw() {
                        self.page.invalidate();
                    }
                    true
                }
            },
            Some(Form::Text(wanted)) => match text::show(&ctx, wanted) {
                None => false,
                Some(text::Outcome::Cancel) => true,
                Some(text::Outcome::Apply(change)) => {
                    self.editor
                        .set_mark(&wanted.sources, &MarkChange::Text(change));
                    if self.editor.take_redraw() {
                        self.page.invalidate();
                    }
                    true
                }
            },
            Some(Form::Tempo(wanted)) => match tempo::show(&ctx, wanted) {
                None => false,
                Some(tempo::Outcome::Cancel) => true,
                Some(tempo::Outcome::Apply(change)) => {
                    self.editor
                        .set_mark(&wanted.sources, &MarkChange::Tempo(change));
                    if self.editor.take_redraw() {
                        self.page.invalidate();
                    }
                    true
                }
            },
            Some(Form::Preferences(wanted)) => preferences::show(&ctx, wanted, &mut self.prefs),
            Some(Form::PdfExport(wanted)) => match pdf_export::show(&ctx, wanted) {
                None => false,
                Some(pdf_export::Outcome::Cancel) => true,
                Some(pdf_export::Outcome::Export(chosen)) => {
                    self.prefs.pdf = chosen;
                    self.job = Some(Job::ExportPdf);
                    true
                }
            },
            #[cfg(feature = "midi")]
            Some(Form::MidiImport(wanted)) => {
                match dialogs::midi_import::show(&ctx, wanted, &mut self.prefs.quantisation) {
                    None => false,
                    Some(dialogs::midi_import::Outcome::Cancel) => true,
                    Some(dialogs::midi_import::Outcome::Import(stored)) => {
                        let bytes = std::mem::take(&mut wanted.bytes);
                        let name = std::mem::take(&mut wanted.name);
                        let mapping = std::mem::take(&mut wanted.mapping);
                        let options =
                            midi::to_options(&stored, &mapping, self.prefs.quantisation.as_ref());
                        self.prefs.midi_import = stored;
                        match Doc::import_midi(&bytes, &name, &options, &self.fonts) {
                            Ok(doc) => self.install(doc),
                            Err(error) => self.ask = Some(Ask::Failed(format!("{name}: {error}"))),
                        }
                        true
                    }
                }
            }
            #[cfg(feature = "midi")]
            Some(Form::Quantisation(wanted)) => match dialogs::quantisation::show(&ctx, wanted) {
                None => false,
                Some(dialogs::quantisation::Outcome::Cancel) => true,
                Some(dialogs::quantisation::Outcome::Apply(settings)) => {
                    self.prefs.quantisation = Some(settings);
                    true
                }
            },
        };
        if closed {
            self.form = None;
            ctx.request_repaint();
        }
        // After the dialogs, where the preference changes and a new score is
        // made.
        self.hand_quarter_form();
        // After the dialogs, where the setting and the window's language
        // change.
        let names = self.prefs.names.language();
        if self.editor.doc_mut().follow_names(names, &self.fonts) {
            self.page.invalidate();
            ctx.request_repaint();
        }
        let name = self.editor.doc().name();
        let answer = self.ask.as_ref().and_then(|ask| {
            let notice = match ask {
                Ask::Newer => Notice::Newer,
                Ask::Older { .. } => Notice::Older,
                Ask::Changed { .. } => Notice::Changed { name },
                Ask::Unsaved(_) => Notice::Unsaved { name },
                Ask::Recover(orphan) => Notice::Recover {
                    name: orphan.name(),
                },
                Ask::Failed(message) => Notice::Failed(message),
            };
            notice::show(&ctx, notice)
        });
        if let Some(answer) = answer {
            match (self.ask.take(), answer) {
                (Some(Ask::Older { as_new, then }), Answer::Save) => {
                    self.write(&ctx, as_new, false, then);
                }
                (Some(Ask::Changed { then }), Answer::Replace) => {
                    self.write(&ctx, false, true, then);
                }
                // Not through `Job::Save`, which would ask about an older
                // format again.
                (Some(Ask::Changed { then }), Answer::SaveAs) => {
                    self.write(&ctx, true, false, then);
                }
                (Some(Ask::Unsaved(leave)), Answer::Save) => {
                    self.job = Some(Job::Save {
                        as_new: false,
                        then: Some(leave),
                    });
                }
                (Some(Ask::Unsaved(leave)), Answer::DontSave) => {
                    self.job = Some(Job::Leave(leave));
                }
                (Some(Ask::Recover(orphan)), Answer::Restore) => self.restore(orphan),
                (Some(Ask::Recover(orphan)), Answer::Discard) => {
                    if let Err(error) = orphan.discard() {
                        eprintln!("otofu-app: could not remove the recovery copy: {error}");
                    }
                }
                // Later: the copy stays for the next start.
                (Some(Ask::Recover(_)), _) => self.orphans.clear(),
                _ => {}
            }
        }
        let job = self.job.take();
        // A prompt, or the removal of one, that this frame made is drawn in
        // the next; egui would otherwise wait for the next input.
        if answer.is_some() || job.is_some() {
            ctx.request_repaint();
            // A file panel holds up the frames, and the focus may be back
            // before the next one: keys played at the panel must not count.
            self.had_focus = false;
        }
        if let Some(job) = job {
            self.run(&ctx, job);
        }
        self.popup_open = ctx.any_popup_open();
    }
}

fn system_save_panel(suggested: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter(tr(Msg::AppFilterDocument), &["otofu"])
        .set_file_name(suggested)
        .save_file()
}

/// `path` ending in `.extension`, which a save panel that does not add it
/// (GTK's) leaves to the caller. Without it a saved document would not open
/// again as one, since opening goes by the extension.
fn with_extension(path: PathBuf, extension: &str) -> PathBuf {
    let has = path
        .extension()
        .is_some_and(|held| held.eq_ignore_ascii_case(extension));
    if has {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(extension);
    name.into()
}

#[cfg(test)]
mod tests {
    use super::{PathBuf, with_extension};

    #[test]
    fn a_saved_name_gets_its_extension_once() {
        let given = |name: &str| with_extension(PathBuf::from(name), "otofu");
        assert_eq!(given("dir/Score"), PathBuf::from("dir/Score.otofu"));
        assert_eq!(given("dir/Score.otofu"), PathBuf::from("dir/Score.otofu"));
        assert_eq!(given("dir/Score.OTOFU"), PathBuf::from("dir/Score.OTOFU"));
        assert_eq!(given("dir/Op. 2"), PathBuf::from("dir/Op. 2.otofu"));
    }
}
