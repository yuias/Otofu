//! The instrument that comes with macOS: Apple's DLSMusicDevice, one unit per
//! `SEATS_PER_UNIT` seats.

use nod_audio_coreaudio::CoreAudioBackend;
use nod_engine::{Block, BlockMut, EngineConfig, Event, EventKind, ProcessContext};
use nod_plugin::PluginInstance;
use nod_plugin_au::{APPLE, AuInstance, ComponentId};
use otofu_playback::{Key, PartSound};

use crate::sequence::place;
use crate::{Instruments, Loaded, Output, PlayError};

const DLS_MUSIC_DEVICE: ComponentId = ComponentId {
    kind: *b"aumu",
    subtype: *b"dls ",
    manufacturer: APPLE,
};

/// Half of the way up in the unit's bend range, which is two semitones unless
/// it is told otherwise.
const QUARTER_TONE_UP: u32 = 0xA000_0000;

/// The system's default output device and the built-in instrument.
pub fn system() -> Output {
    Output {
        backend: Box::new(CoreAudioBackend::new()),
        instruments: Box::new(Dls),
    }
}

/// One DLSMusicDevice per unit. The unit is made, used and dropped on the
/// thread that calls `load`: `AuInstance` cannot leave it.
struct Dls;

impl Instruments for Dls {
    fn load(&mut self, seats: &[PartSound], config: &EngineConfig) -> Result<Loaded, PlayError> {
        load(&DLS_MUSIC_DEVICE, seats, config)
    }
}

fn load(id: &ComponentId, seats: &[PartSound], config: &EngineConfig) -> Result<Loaded, PlayError> {
    let instrument = |error: nod_plugin::Error| PlayError::Instrument(error.to_string());
    let mut instance = AuInstance::new(id).map_err(instrument)?;
    let mut node = instance.activate(config).map_err(instrument)?;

    // A note carries neither its program nor its tuning, and `Locate` does not
    // send earlier events again, so both go in before the node enters the
    // graph. The unit keeps them unless told controller 121, which nothing here
    // sends. A unit's slots are the same whichever unit it is, so `place` is
    // asked for slots, not for the seats' numbers.
    let setup: Vec<Event> = seats
        .iter()
        .enumerate()
        .flat_map(|(slot, sound)| {
            let channel = place(slot, Key::Pitch(0)).1;
            let program = EventKind::ProgramChange {
                channel,
                program: sound.program,
            };
            let tuning = sound.raised.then_some(EventKind::PitchBend {
                channel,
                value: QUARTER_TONE_UP,
            });
            std::iter::once(program).chain(tuning)
        })
        .map(|kind| Event { offset: 0, kind })
        .collect();
    // The unit applies them when it renders, so one block is rendered and
    // dropped. It is as long as the unit was prepared for, and has no note.
    let frames = config.max_frames;
    let silence = vec![0.0; frames * config.channels];
    let mut discarded = vec![0.0; frames * config.channels];
    node.process(
        &ProcessContext::new(config.sample_rate as f32, frames, &setup),
        &Block::new(&silence, config.channels, frames),
        &mut BlockMut::new(&mut discarded, config.channels, frames),
    );

    Ok(Loaded {
        node,
        instance: Some(Box::new(instance) as Box<dyn PluginInstance>),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(channels: usize, max_frames: usize) -> EngineConfig {
        EngineConfig {
            sample_rate: 48_000,
            channels,
            max_frames,
        }
    }

    #[test]
    fn a_missing_component_is_an_instrument_error_with_nods_message() {
        let id = ComponentId {
            kind: *b"aumu",
            subtype: *b"none",
            manufacturer: APPLE,
        };
        let Err(PlayError::Instrument(message)) = load(&id, &[], &config(2, 512)) else {
            panic!("expected an instrument error");
        };
        assert_eq!(message, "plugin class not found: aumu:none:appl");
    }

    #[test]
    fn a_failed_activation_is_an_instrument_error_with_nods_message() {
        // More frames than the unit takes in one block, refused before any
        // buffer is made.
        let Err(PlayError::Instrument(message)) = load(&DLS_MUSIC_DEVICE, &[], &config(2, 1 << 40))
        else {
            panic!("expected an instrument error");
        };
        assert_eq!(
            message,
            "unsupported by this plugin or host: 1099511627776 frames per block"
        );
    }
}
