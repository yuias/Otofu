// Where the Import MIDI File Options and Quantization Settings dialogs keep
// what a user last chose — per browser, not in the document, the same as
// `paper.ts` keeps the page colour and for the same reason: Finale's own
// dialogs remember app-wide too.

import type {
  Clef,
  ClefChoice,
  KeyChoice,
  MidiImportChoice,
  QuantiseSettings,
  StaffLayout,
  StaffMapping,
  Transpose,
} from './commands';

export { defaultMapping } from './engine';

const IMPORT_STORED = 'otofu.midiImport';
const QUANT_STORED = 'otofu.quantisation';

/// Set Track-to-Staff List is named here, not by the rows themselves: the
/// mapping rows depend on the file and are not stored, so the stored form
/// only remembers which radio was chosen.
export type StoredLayout = 'TracksBecomeStaves' | 'ChannelsBecomeStaves' | 'SetTrackToStaffList';

/// The Import MIDI File Options dialog's own fields, held apart from
/// `MidiImportOptions` so a key or time signature typed in survives toggling
/// back to "Use the File's" rather than being thrown away.
///
/// `fifths` is a string, the way the New Score dialog holds it too: it is
/// bound straight to a `Select`, which speaks in strings.
///
/// `skipDialog` also decides File › Open's own behaviour for a `.mid` file
/// (`App.svelte`'s `choose`); the MIDI menu's Import MIDI File… ignores it,
/// so the dialog stays reachable to turn it back off.
export type StoredMidiImport = {
  layout: StoredLayout;
  keyChoice: 'file' | 'infer' | 'set';
  fifths: string;
  timeChoice: 'file' | 'set';
  beats: number;
  unit: number;
  /// Create Percussion Staves.
  percussion: boolean;
  /// 1-based, comma-separated as typed; `toChoice` parses it.
  percussionChannels: string;
  /// Don't show this during File Open.
  skipDialog: boolean;
};

const DEFAULT_MIDI_IMPORT: StoredMidiImport = {
  layout: 'TracksBecomeStaves',
  keyChoice: 'file',
  fifths: '0',
  timeChoice: 'file',
  beats: 4,
  unit: 4,
  percussion: false,
  percussionChannels: '10',
  skipDialog: false,
};

/// The import options this browser was last shown, or the default. A reading
/// that fails costs nothing but the choice.
export function recallMidiImport(): StoredMidiImport {
  try {
    const kept = localStorage.getItem(IMPORT_STORED);
    if (kept) return { ...DEFAULT_MIDI_IMPORT, ...JSON.parse(kept) };
  } catch {
    // Storage blocked: fall through to the default.
  }
  return DEFAULT_MIDI_IMPORT;
}

/// Remembers the import options chosen, for next time the dialog opens.
export function keepMidiImport(chosen: StoredMidiImport) {
  try {
    localStorage.setItem(IMPORT_STORED, JSON.stringify(chosen));
  } catch {
    // Nothing to do: the choice holds until the page is reloaded.
  }
}

/// The quantisation settings this browser was last shown, or nothing where
/// none were ever saved — the caller falls back to the engine's own
/// defaults, asked for through `quantisationDefaults` rather than duplicated
/// here.
export function recallQuantisation(): QuantiseSettings | null {
  try {
    const kept = localStorage.getItem(QUANT_STORED);
    if (kept) return JSON.parse(kept) as QuantiseSettings;
  } catch {
    // Storage blocked: fall through to nothing saved.
  }
  return null;
}

/// Remembers the quantisation settings chosen, for next time either dialog
/// opens and for the next MIDI file imported.
export function keepQuantisation(settings: QuantiseSettings) {
  try {
    localStorage.setItem(QUANT_STORED, JSON.stringify(settings));
  } catch {
    // Nothing to do: the choice holds until the page is reloaded.
  }
}

/// A 1-based, comma-separated channel list as typed, to the 0-based numbers
/// `PercussionOptions.channels` takes. Anything outside `1..=16` (a MIDI file
/// has sixteen channels) is dropped rather than refused.
function parseChannels(typed: string): number[] {
  return typed
    .split(',')
    .map((part) => Number(part.trim()))
    .filter((channel) => Number.isInteger(channel) && channel >= 1 && channel <= 16)
    .map((channel) => channel - 1);
}

/// The transposition presets the Track/Channel Mapping dialog offers, by
/// name; `null` is None.
export const TRANSPOSITIONS: Record<string, Transpose | null> = {
  none: null,
  bflat: { chromatic: -2, diatonic: -1, octave_change: 0 },
  a: { chromatic: -3, diatonic: -2, octave_change: 0 },
  eflat: { chromatic: -9, diatonic: -5, octave_change: 0 },
  f: { chromatic: -7, diatonic: -4, octave_change: 0 },
  octave_up: { chromatic: 0, diatonic: 0, octave_change: 1 },
  octave_down: { chromatic: 0, diatonic: 0, octave_change: -1 },
};

/// The clefs a staff of pitched notes can be given, by name.
export const PITCHED_CLEFS = {
  treble: { shape: 'G', line: 2, octave_change: 0 },
  bass: { shape: 'F', line: 4, octave_change: 0 },
  alto: { shape: 'C', line: 3, octave_change: 0 },
  tenor: { shape: 'C', line: 4, octave_change: 0 },
  treble_8vb: { shape: 'G', line: 2, octave_change: -1 },
  bass_8vb: { shape: 'F', line: 4, octave_change: -1 },
} satisfies Record<string, Clef>;

/// The name of one of [`PITCHED_CLEFS`], or null for any other clef.
export function clefKey(clef: Clef | null): keyof typeof PITCHED_CLEFS | null {
  const same = (each: Clef) =>
    each.shape === clef?.shape && each.line === clef.line && each.octave_change === clef.octave_change;
  const names = Object.keys(PITCHED_CLEFS) as (keyof typeof PITCHED_CLEFS)[];
  return names.find((name) => same(PITCHED_CLEFS[name])) ?? null;
}

/// The clef presets the Track/Channel Mapping dialog offers, by name.
export const CLEFS: Record<string, ClefChoice> = {
  auto: 'ByRegister',
  ...Object.fromEntries(Object.entries(PITCHED_CLEFS).map(([name, clef]) => [name, { Clef: clef }])),
  percussion: { Clef: { shape: 'Percussion', line: 3, octave_change: 0 } },
};

/// The options `importMidi` takes for a stored choice. `mapping` is the rows
/// the Track/Channel Mapping dialog holds for the pending file; the list
/// layout with no rows falls back to Tracks Become Staves.
export function toChoice(stored: StoredMidiImport, mapping: StaffMapping[]): MidiImportChoice {
  const key: KeyChoice =
    stored.keyChoice === 'set'
      ? { Set: { Fifths: Number(stored.fifths) } }
      : stored.keyChoice === 'infer'
        ? 'InferFromTheFile'
        : 'UseTheFiles';
  const layout: StaffLayout =
    stored.layout === 'SetTrackToStaffList' && mapping.length > 0
      ? { SetTrackToStaffList: mapping }
      : stored.layout === 'ChannelsBecomeStaves'
        ? 'ChannelsBecomeStaves'
        : 'TracksBecomeStaves';
  return {
    layout,
    key,
    time:
      stored.timeChoice === 'set'
        ? { Set: { Measured: { groups: [stored.beats], beat_type: stored.unit } } }
        : 'UseTheFiles',
    percussion: {
      create: stored.percussion,
      channels: parseChannels(stored.percussionChannels),
    },
  };
}
