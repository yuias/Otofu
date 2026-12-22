//! Listening through the real Core MIDI.

#![cfg(target_os = "macos")]

use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

use nod_midi_coremidi::CoreMidiBackend;
use nod_midi_io::midi1_to_ump;
use otofu_midi_input::{Heard, Input, system};
use otofu_session::KeyEvent;

#[test]
#[ignore = "needs Core MIDI, and nobody playing a connected keyboard"]
fn a_key_of_a_virtual_source_is_heard() {
    let keyboard = CoreMidiBackend::new().unwrap();
    let source = keyboard.virtual_source("Otofu test keyboard").unwrap();
    let (woken, wakes) = mpsc::channel();
    let wake = Arc::new(move || {
        let _ = woken.send(());
    });
    let mut input = Input::new(system().expect("Core MIDI"), wake);
    input.listen(true, 0.0);
    assert!(input.connected());

    for bytes in [[0x90, 60, 64], [0x90, 60, 0]] {
        source.send(0, &[midi1_to_ump(0, &bytes).unwrap()]).unwrap();
        wakes
            .recv_timeout(Duration::from_secs(5))
            .expect("the key should wake");
    }

    assert_eq!(
        input.heard(),
        [Heard::Key(KeyEvent::Down(60)), Heard::Key(KeyEvent::Up(60))]
    );
}
