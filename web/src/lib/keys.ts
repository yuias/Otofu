import { m } from '../paraglide/messages.js';

/// Key signatures by how many sharps they carry, flats counting negative.
/// Named by the major key, which is what a person picking one has in mind.
/// Shared by the New Score dialog's key select and the Import MIDI File
/// Options dialog's Set Key Signature select.
export const KEYS: [number, () => string][] = [
  [-7, m.key_flats_7],
  [-6, m.key_flats_6],
  [-5, m.key_flats_5],
  [-4, m.key_flats_4],
  [-3, m.key_flats_3],
  [-2, m.key_flats_2],
  [-1, m.key_flats_1],
  [0, m.key_none],
  [1, m.key_sharps_1],
  [2, m.key_sharps_2],
  [3, m.key_sharps_3],
  [4, m.key_sharps_4],
  [5, m.key_sharps_5],
  [6, m.key_sharps_6],
  [7, m.key_sharps_7],
];
