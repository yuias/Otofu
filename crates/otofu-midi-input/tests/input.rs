//! Listening to keyboards, against a backend that has none.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use nod_midi_io::{
    Error, MidiBackend, MidiInput, MidiInputCallback, MidiSourceId, MidiSourceInfo, OpenInputError,
    midi1_to_ump,
};
use otofu_midi_input::{Heard, Input};
use otofu_session::KeyEvent;

#[derive(Default)]
struct State {
    sources: Vec<&'static str>,
    /// Sources that are listed but gone by the time they are opened.
    gone: Vec<&'static str>,
    looks: usize,
    opened: Vec<Vec<String>>,
    callback: Option<Box<dyn MidiInputCallback>>,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<State>>);

impl Fake {
    fn plug(&self, sources: &[&'static str]) {
        self.0.lock().unwrap().sources = sources.to_vec();
    }

    /// Sends one message as a driver does, if anything is open.
    fn send(&self, bytes: &[u8]) {
        let word = match midi1_to_ump(0, bytes) {
            Some(word) => word,
            // A system message, such as clock.
            None => 0x1000_0000 | u32::from(bytes[0]) << 16,
        };
        if let Some(callback) = &mut self.0.lock().unwrap().callback {
            callback.receive(0, &[word]);
        }
    }

    fn open(&self) -> bool {
        self.0.lock().unwrap().callback.is_some()
    }

    fn openings(&self) -> usize {
        self.0.lock().unwrap().opened.len()
    }

    fn looks(&self) -> usize {
        self.0.lock().unwrap().looks
    }
}

impl MidiBackend for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn sources(&self) -> Result<Vec<MidiSourceInfo>, Error> {
        let mut state = self.0.lock().unwrap();
        state.looks += 1;
        Ok(state
            .sources
            .iter()
            .map(|&name| MidiSourceInfo {
                id: MidiSourceId(name.into()),
                name: name.into(),
            })
            .collect())
    }

    fn open_input(
        &self,
        sources: &[MidiSourceId],
        callback: Box<dyn MidiInputCallback>,
    ) -> Result<Box<dyn MidiInput>, OpenInputError> {
        let mut state = self.0.lock().unwrap();
        let gone = |id: &&MidiSourceId| state.gone.contains(&id.0.as_str());
        if let Some(id) = sources.iter().find(gone) {
            return Err(OpenInputError {
                error: Error::SourceNotFound(id.clone()),
                callback,
            });
        }
        assert!(state.callback.is_none(), "only one input at a time");
        state
            .opened
            .push(sources.iter().map(|id| id.0.clone()).collect());
        state.callback = Some(callback);
        Ok(Box::new(Opened(self.clone())))
    }
}

/// Closes when dropped, as the backends' own do.
struct Opened(Fake);

impl MidiInput for Opened {
    fn set_sources(&mut self, _: &[MidiSourceId]) -> Result<(), Error> {
        unreachable!("inputs are reopened instead")
    }

    fn close(&mut self) -> Result<(), Error> {
        self.0.0.lock().unwrap().callback = None;
        Ok(())
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn input(fake: &Fake) -> (Input, Arc<AtomicUsize>) {
    let woken = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&woken);
    let wake = Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    (Input::new(Box::new(fake.clone()), wake), woken)
}

const DOWN: Heard = Heard::Key(KeyEvent::Down(60));
const UP: Heard = Heard::Key(KeyEvent::Up(60));

#[test]
fn keys_arrive_in_order_from_the_drivers_thread_and_wake() {
    let fake = Fake::default();
    fake.plug(&["a", "b"]);
    let (mut input, woken) = input(&fake);
    input.listen(true, 0.0);
    assert!(input.connected());

    let driver = fake.clone();
    std::thread::spawn(move || {
        driver.send(&[0x90, 60, 64]);
        driver.send(&[0xF8]);
        driver.send(&[0x80, 60, 0]);
    })
    .join()
    .unwrap();

    assert_eq!(input.heard(), [DOWN, UP]);
    assert_eq!(input.heard(), []);
    assert_eq!(woken.load(Ordering::SeqCst), 2, "clock does not wake");
    assert_eq!(fake.0.lock().unwrap().opened, [["a", "b"]]);
}

#[test]
fn switching_off_and_dropping_close() {
    let fake = Fake::default();
    fake.plug(&["a"]);
    let (mut input, _) = input(&fake);

    assert_eq!(input.listen(true, 0.0), Some(1.0));
    assert!(fake.open());
    assert_eq!(input.listen(false, 0.1), None);
    assert!(!fake.open() && !input.connected());

    input.listen(true, 0.2);
    assert!(fake.open(), "switching on looks at once");
    drop(input);
    assert!(!fake.open());
}

#[test]
fn no_source_opens_nothing() {
    let fake = Fake::default();
    let (mut input, _) = input(&fake);

    assert_eq!(input.listen(true, 0.0), Some(1.0));

    assert!(!input.connected());
    assert_eq!(fake.openings(), 0);
}

#[test]
fn plugging_in_a_source_is_heard_after_a_look() {
    let fake = Fake::default();
    let (mut input, _) = input(&fake);
    input.listen(true, 0.0);

    fake.plug(&["a"]);
    assert_eq!(input.listen(true, 0.75), Some(0.25));
    assert!(!input.connected(), "no look is due yet");
    assert_eq!(input.listen(true, 1.0), Some(1.0));
    fake.send(&[0x90, 60, 64]);

    assert_eq!(input.heard(), [DOWN]);
}

#[test]
fn plugging_out_a_source_is_said_after_its_last_key() {
    let fake = Fake::default();
    fake.plug(&["a", "b"]);
    let (mut input, _) = input(&fake);
    input.listen(true, 0.0);

    fake.send(&[0x90, 60, 64]);
    fake.plug(&["b"]);
    input.listen(true, 1.0);
    fake.send(&[0x80, 60, 0]);
    assert_eq!(input.heard(), [DOWN, Heard::SourcesChanged, UP]);
    assert!(input.connected());

    fake.plug(&[]);
    input.listen(true, 2.0);
    assert_eq!(input.heard(), [Heard::SourcesChanged]);
    assert!(!fake.open() && !input.connected());
}

#[test]
fn plugging_nothing_reopens_nothing() {
    let fake = Fake::default();
    fake.plug(&["a", "b"]);
    let (mut input, _) = input(&fake);
    input.listen(true, 0.0);

    // The order a backend lists them in says nothing.
    fake.plug(&["b", "a"]);
    input.listen(true, 1.0);

    assert_eq!((fake.looks(), fake.openings()), (2, 1));
    assert_eq!(input.heard(), []);
}

#[test]
fn plugging_out_before_opening_is_tried_again() {
    let fake = Fake::default();
    fake.plug(&["a"]);
    fake.0.lock().unwrap().gone = vec!["a"];
    let (mut input, _) = input(&fake);
    input.listen(true, 0.0);
    assert!(!input.connected());

    fake.0.lock().unwrap().gone.clear();
    input.listen(true, 1.0);

    assert!(input.connected());
}

#[test]
fn plugging_is_not_looked_for_while_off() {
    let fake = Fake::default();
    fake.plug(&["a"]);
    let (mut input, _) = input(&fake);

    input.listen(false, 0.0);
    input.listen(false, 5.0);

    assert_eq!(fake.looks(), 0);
}
