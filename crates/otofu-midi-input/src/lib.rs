//! Listens to the MIDI keyboards connected to the computer.
//!
//! What a key enters is `otofu-session`'s to say. This crate only finds the
//! keyboards and hands over their keys, and [`system`] is the one place that
//! names a platform.

use std::sync::{Arc, mpsc};

use nod_midi_io::{MidiBackend, MidiInput, MidiInputCallback, MidiSourceId};
use otofu_session::KeyEvent;

/// How often to look for keyboards plugged in or out, in seconds. A backend
/// does not say when its sources change.
const LOOK_EVERY: f64 = 1.0;

/// How long a look may hold up the window. Windows can take seconds over the
/// first list; a later look then finds it.
#[cfg(windows)]
const LOOK_WAIT: std::time::Duration = std::time::Duration::from_millis(30);

/// The platform's MIDI, or `None` where there is no backend. Made on the main
/// thread, whose run loop is what keeps Core MIDI's list of sources current.
pub fn system() -> Option<Box<dyn MidiBackend>> {
    #[cfg(target_os = "macos")]
    match nod_midi_coremidi::CoreMidiBackend::new() {
        Ok(backend) => return Some(Box::new(backend)),
        Err(error) => eprintln!("otofu: no MIDI input: {error}"),
    }
    #[cfg(windows)]
    return Some(Box::new(nod_midi_winmm::WinMmBackend::new(Some(LOOK_WAIT))));
    #[cfg(not(windows))]
    None
}

/// What happened at the keyboards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Key(KeyEvent),
    /// A keyboard came or went. The release of a key held at the time may
    /// never arrive.
    SourcesChanged,
}

/// Runs on the driver's thread, so it only hands over.
struct Relay {
    sender: mpsc::Sender<Heard>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl MidiInputCallback for Relay {
    fn receive(&mut self, _host_ns: u64, ump: &[u32]) {
        // Many keyboards send clock or active sensing all the time, which must
        // not wake the window.
        if let Some(event) = KeyEvent::from_ump(ump)
            && self.sender.send(Heard::Key(event)).is_ok()
        {
            (self.wake)();
        }
    }
}

/// Every connected keyboard, listened to as one.
pub struct Input {
    backend: Box<dyn MidiBackend>,
    wake: Arc<dyn Fn() + Send + Sync>,
    sender: mpsc::Sender<Heard>,
    receiver: mpsc::Receiver<Heard>,
    /// `None` where nothing is connected, or it could not be opened.
    open: Option<Box<dyn MidiInput>>,
    /// The sources `open` listens to, in order of id.
    sources: Vec<MidiSourceId>,
    /// When the next look is due, while on.
    look: Option<f64>,
    /// The last failure written to stderr: a look that keeps failing says so
    /// once.
    reported: Option<String>,
}

impl Input {
    /// `wake` is called from the driver's thread after each key.
    pub fn new(backend: Box<dyn MidiBackend>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            backend,
            wake,
            sender,
            receiver,
            open: None,
            sources: Vec::new(),
            look: None,
            reported: None,
        }
    }

    /// Opens or closes the keyboards, and looks for ones plugged in or out
    /// when a look is due. `now` is in seconds. Answers after how many seconds
    /// to call again, while on.
    pub fn listen(&mut self, on: bool, now: f64) -> Option<f64> {
        if !on {
            self.look = None;
            self.close();
            return None;
        }
        let due = match self.look {
            Some(due) if now < due => due,
            _ => {
                self.follow_sources();
                now + LOOK_EVERY
            }
        };
        self.look = Some(due);
        Some(due - now)
    }

    /// What has been heard since the last call, in order.
    pub fn heard(&mut self) -> Vec<Heard> {
        self.receiver.try_iter().collect()
    }

    /// Whether any keyboard is being listened to.
    pub fn connected(&self) -> bool {
        self.open.is_some()
    }

    fn follow_sources(&mut self) {
        let mut found: Vec<MidiSourceId> = match self.backend.sources() {
            Ok(sources) => sources.into_iter().map(|source| source.id).collect(),
            Err(error) => {
                self.report(error.to_string());
                Vec::new()
            }
        };
        found.sort_by(|a, b| a.0.cmp(&b.0));
        if found == self.sources {
            return;
        }
        // Reopened rather than given the new sources, which can fail halfway
        // and leave some connected.
        if self.open.is_some() {
            self.close();
            // Behind the last key of the input just closed.
            let _ = self.sender.send(Heard::SourcesChanged);
        }
        if found.is_empty() {
            return;
        }
        let relay = Relay {
            sender: self.sender.clone(),
            wake: Arc::clone(&self.wake),
        };
        match self.backend.open_input(&found, Box::new(relay)) {
            Ok(input) => {
                self.open = Some(input);
                self.sources = found;
                self.reported = None;
            }
            // Tried again at the next look, since `sources` stays empty.
            Err(refused) => self.report(refused.error.to_string()),
        }
    }

    fn close(&mut self) {
        self.sources.clear();
        if let Some(mut open) = self.open.take()
            && let Err(error) = open.close()
        {
            self.report(error.to_string());
        }
    }

    fn report(&mut self, error: String) {
        if self.reported.as_ref() != Some(&error) {
            eprintln!("otofu: MIDI input: {error}");
            self.reported = Some(error);
        }
    }
}
