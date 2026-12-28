/// The setting for the language that the names of instruments are put into a
/// score in. The lists of instruments stay in the interface's language.
import { m } from '../paraglide/messages.js';
import { getLocale } from '../paraglide/runtime.js';
import type { NameLanguage } from './commands';

/// `Interface` follows the language of the interface as that changes.
export type NamesChoice = 'Interface' | NameLanguage;

/// The choices with what they are called, a language by its own name.
export const NAMES: [NamesChoice, () => string][] = [
  ['Interface', m.names_interface],
  ['English', () => 'English'],
  ['Japanese', () => '日本語'],
  ['Italian', () => 'Italiano'],
];

const STORED = 'otofu.names';

export function recallNames(): NamesChoice {
  try {
    const kept = localStorage.getItem(STORED);
    if (NAMES.some(([choice]) => choice === kept)) return kept as NamesChoice;
  } catch {
    // Storage blocked: fall through to the default.
  }
  return 'Interface';
}

export function keepNames(choice: NamesChoice) {
  try {
    localStorage.setItem(STORED, choice);
  } catch {
    // Nothing to do: the choice holds until the page is reloaded.
  }
}

export function nameLanguage(choice: NamesChoice): NameLanguage {
  if (choice !== 'Interface') return choice;
  return getLocale() === 'ja' ? 'Japanese' : 'English';
}
