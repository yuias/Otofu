/// The setting for the signs quarter tones are written with in a score that
/// does not say: one that prints neither form, or both.
import { m } from '../paraglide/messages.js';

/// As the engine's `setQuarterForm` reads it.
export type QuarterForm = 'Stein' | 'Arrows';

/// The choices with what they are called and the signs each writes, from the
/// lowest up, as SMuFL code points of the music font. Each stands where it
/// leaves 0.9 of a staff space to the ink before it.
export const QUARTER_FORMS: [QuarterForm, () => string, [string, number][]][] = [
  ['Stein', m.prefs_quarter_form_stein, [['\uE281', 0], ['\uE280', 2.8], ['\uE282', 4.6], ['\uE283', 6.2]]],
  ['Arrows', m.prefs_quarter_form_arrows, [['\uE271', 0.2], ['\uE273', 2], ['\uE272', 4], ['\uE274', 5.8]]],
];

const STORED = 'otofu.quarterForm';

export function recallQuarterForm(): QuarterForm {
  try {
    const kept = localStorage.getItem(STORED);
    if (QUARTER_FORMS.some(([choice]) => choice === kept)) return kept as QuarterForm;
  } catch {
    // Storage blocked: fall through to the default.
  }
  return 'Stein';
}

export function keepQuarterForm(choice: QuarterForm) {
  try {
    localStorage.setItem(STORED, choice);
  } catch {
    // Nothing to do: the choice holds until the page is reloaded.
  }
}
