//! Plays keys on a virtual MIDI keyboard, for trying an editor without one.

const USAGE: &str = "\
Usage: virtual_keyboard [--wait SECONDS] [--stay SECONDS] [KEYS]...

Makes a virtual MIDI keyboard, waits, plays KEYS one after another, stays and
exits, which takes the keyboard away. KEYS are MIDI note numbers: 60 is one key,
60+64+67 are held together, and 60_ is never let go.

  --wait SECONDS   from making the keyboard to the first key (default 3)
  --stay SECONDS   from the last key to exiting (default 1)";

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{thread::sleep, time::Duration};

    let (mut wait, mut stay, mut played) = (3.0, 1.0, Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--wait" => wait = args.next().ok_or(USAGE)?.parse()?,
            "--stay" => stay = args.next().ok_or(USAGE)?.parse()?,
            keys => {
                let held = keys.ends_with('_');
                let chord = keys
                    .trim_end_matches('_')
                    .split('+')
                    .map(str::parse)
                    .collect::<Result<Vec<u8>, _>>()?;
                played.push((chord, held));
            }
        }
    }

    let backend = nod_midi_coremidi::CoreMidiBackend::new()?;
    let source = backend.virtual_source("Otofu virtual keyboard")?;
    let send = |status: u8, key: u8, velocity: u8| -> Result<(), Box<dyn std::error::Error>> {
        let word = nod_midi_io::midi1_to_ump(0, &[status, key, velocity]).ok_or(USAGE)?;
        Ok(source.send(0, &[word])?)
    };
    sleep(Duration::try_from_secs_f64(wait)?);
    for (chord, held) in played {
        for &key in &chord {
            send(0x90, key, 64)?;
            sleep(Duration::from_millis(30));
        }
        sleep(Duration::from_millis(150));
        if !held {
            for &key in &chord {
                send(0x80, key, 0)?;
            }
        }
        sleep(Duration::from_millis(120));
    }
    sleep(Duration::try_from_secs_f64(stay)?);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("{USAGE}\n\nOnly macOS has virtual MIDI keyboards here.");
}
