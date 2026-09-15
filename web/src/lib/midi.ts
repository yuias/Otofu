// Where the Import MIDI File Options and Quantization Settings dialogs keep
// what a user last chose — per browser, not in the document, the same as
// `paper.ts` keeps the page colour and for the same reason: Finale's own
// dialogs remember app-wide too.

import type { QuantiseSettings, StaffLayout } from './commands';

const IMPORT_STORED = 'otofu.midiImport';
const QUANT_STORED = 'otofu.quantisation';

/// The Import MIDI File Options dialog's own fields, held apart from
/// `MidiImportOptions` so a key or time signature typed in survives toggling
/// back to "Use the File's" rather than being thrown away.
///
/// `fifths` is a string, the way the New Score dialog holds it too: it is
/// bound straight to a `Select`, which speaks in strings.
export type StoredMidiImport = {
  layout: StaffLayout;
  keyChoice: 'file' | 'set';
  fifths: string;
  timeChoice: 'file' | 'set';
  beats: number;
  unit: number;
};

const DEFAULT_MIDI_IMPORT: StoredMidiImport = {
  layout: 'TracksBecomeStaves',
  keyChoice: 'file',
  fifths: '0',
  timeChoice: 'file',
  beats: 4,
  unit: 4,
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
