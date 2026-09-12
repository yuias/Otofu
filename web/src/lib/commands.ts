// Building the commands the engine takes, and reading what it answers.
//
// A command crosses externally tagged, which is what serde does when nothing
// says otherwise: `{"SetAccidental":{"note":42,"accidental":"Flat"}}`. That is
// a contract, and a test in `otofu-session` says so in those words.

export type Accidental = 'DoubleFlat' | 'Flat' | 'Natural' | 'Sharp' | 'DoubleSharp';

export type Step = 'C' | 'D' | 'E' | 'F' | 'G' | 'A' | 'B';

/// A written pitch. The alteration is in quarter-tones, so a sharp is 2.
export type Pitch = { step: Step; alter_quarters: number; octave: number };

/// What a note is, and so where it goes on a staff. A drum has no pitch and is
/// written as a position read against a treble clef, or as nothing at all.
export type NotePlacement =
  | { Pitched: Pitch }
  | { Unpitched: { display: [Step, number] | null } };

/// A length in whole notes, exact: the numerator and the denominator, since a
/// third of a bar is not a number that survives a round trip.
export type Beats = [number, number];

/// Every written value the model knows. Only a few of them are worth a key.
export const VALUES = [
  'Maxima',
  'Longa',
  'Breve',
  'Whole',
  'Half',
  'Quarter',
  'Eighth',
  'Sixteenth',
  'ThirtySecond',
  'SixtyFourth',
  'HundredTwentyEighth',
  'TwoHundredFiftySixth',
] as const;
export type NoteValue = (typeof VALUES)[number];

/// How long an event lasts. A whole-measure rest and a captured performance
/// both have a length and no written value, which is why this is not simply a
/// value and some dots.
export type Duration =
  | { Written: { value: NoteValue; dots?: number; tuplet?: unknown } }
  | 'Measure'
  | { Exact: Beats };

export const STEMS = ['Automatic', 'Up', 'Down', 'None'] as const;
export type StemDirection = (typeof STEMS)[number];

export const HEADS = [
  'Normal',
  'X',
  'CircleX',
  'Diamond',
  'Triangle',
  'Cross',
  'Slash',
  'Square',
] as const;
export type NoteheadShape = (typeof HEADS)[number];

/// One chord of one note, which is what entering a note builds. Everything the
/// model defaults is left out.
export type Event = { Chord: { duration: Duration; notes: [{ placement: NotePlacement }] } };

/// Where in the music a point fell, with nothing drawn there. Only the fields
/// this front end passes straight back are spelled out.
export type Spot = { part: number; staff: number; measure: number; position: number };

/// Which voice of which measure an event belongs to.
export type VoiceRef = { measure: number; number: number };

export type Command =
  | { SetAccidental: { note: number; accidental: Accidental | null } }
  | { SetPlacement: { note: number; placement: NotePlacement } }
  | { SetNotehead: { note: number; head: NoteheadShape } }
  | { SetStem: { chord: number; stem: StemDirection } }
  | { SetDuration: { event: number; duration: Duration } }
  | { SetGraceValue: { grace: number; value: NoteValue } }
  | { RemoveEvent: { id: number } }
  | { InsertEvent: { voice: VoiceRef; after: number | null; event: Event } };

/// What putting an event in at a spot takes, as `Otofu.entry` answers: where
/// it lands, and the batch that puts it there. The commands go straight back
/// to `apply` unread — entering into silence rewrites the rests around the new
/// note, which is several commands and one thing the user did.
export type Entry = { onset: Beats; commands: Command[] };

/// What a new document is made of, as `blankDocument` asks for it. The page is
/// in millimetres, turned the way it is to be read.
export type NewDocument = {
  instrument: 'Piano' | 'Treble' | 'Bass';
  fifths: number;
  time: [number, number];
  measures: number;
  page: { width_mm: number; height_mm: number };
};

/// What an edit did: how many pages there now are, which of them to draw
/// again, and what the edit brought into being — the engine mints those ids,
/// so an insertion is the only way to learn them.
export type Changed = { pages: number; redraw: number[]; added: number[] };

/// What an id turned out to be, as `Otofu.read` answers. The engine answers
/// nothing at all for a kind it has no reading for, so this needs no variant
/// standing for one.
export type Reading =
  | {
      Note: {
        /// The chord it is one of, and nothing for a grace note.
        chord: number | null;
        /// The group of ornaments it is one of, and nothing for an ordinary
        /// note. Exactly one of this and `chord` is answered.
        grace: number | null;
        placement: NotePlacement;
        accidental: Accidental | null;
        head: NoteheadShape;
      };
    }
  | { Chord: { duration: Duration; stem: StemDirection } }
  | { Grace: { value: NoteValue; slash: boolean } };

export function isNote(reading: Reading): reading is Extract<Reading, { Note: unknown }> {
  return 'Note' in reading;
}

export function isChord(reading: Reading): reading is Extract<Reading, { Chord: unknown }> {
  return 'Chord' in reading;
}

export function isGrace(reading: Reading): reading is Extract<Reading, { Grace: unknown }> {
  return 'Grace' in reading;
}

/// The accidental a keystroke asks for, or `undefined` where it asks for none
/// of them. Null is an answer: it is the note going back to what the key says.
export function accidentalFor(key: string): Accidental | null | undefined {
  switch (key) {
    case 's':
      return 'Sharp';
    case 'f':
      return 'Flat';
    case 'n':
      return 'Natural';
    case 'Backspace':
    case 'Delete':
      return null;
    default:
      return undefined;
  }
}

/// How many lines and spaces a keystroke moves a note, upwards for a positive
/// number, or zero where it moves it nowhere.
export function stepsFor(key: string): number {
  switch (key) {
    case 'ArrowUp':
      return 1;
    case 'ArrowDown':
      return -1;
    default:
      return 0;
  }
}

const ALTERATIONS: Record<number, string> = {
  [-4]: '𝄫',
  [-2]: '♭',
  0: '',
  2: '♯',
  4: '𝄪',
};

/// A placement as a reader would say it: C♯5, or where a drum sits.
export function spelled(placement: NotePlacement): string {
  if ('Pitched' in placement) {
    const { step, alter_quarters, octave } = placement.Pitched;
    // A microtone has no sign in this list, so it is said as a number of
    // semitones rather than drawn wrongly.
    const semitones = alter_quarters / 2;
    const alteration =
      ALTERATIONS[alter_quarters] ?? `${semitones > 0 ? '+' : ''}${semitones}`;
    return `${step}${alteration}${octave}`;
  }
  const display = placement.Unpitched.display;
  return display ? `unpitched, on ${display[0]}${display[1]}` : 'unpitched';
}

/// A length as a reader would write it: 3/4, or 1 where it is a whole note.
export function fraction([numerator, denominator]: Beats): string {
  return denominator === 1 ? `${numerator}` : `${numerator}/${denominator}`;
}

/// The next entry of a list, wrapping round; the first where the current one
/// is not in it at all.
export function after<T>(list: readonly T[], current: T): T {
  return list[(list.indexOf(current) + 1) % list.length];
}

/// The value a digit asks for, read as the denominator a musician would say:
/// 4 is a quarter. Only the four worth a key of their own.
// A musician names a value by the note it divides a whole into, so the key is
// the denominator. Sixteen needs two digits and a keystroke is one, so the
// last of them stands for it.
const BY_DENOMINATOR: Record<string, NoteValue> = {
  1: 'Whole',
  2: 'Half',
  4: 'Quarter',
  8: 'Eighth',
  6: 'Sixteenth',
  3: 'ThirtySecond',
};

export function valueFor(key: string): NoteValue | undefined {
  return BY_DENOMINATOR[key];
}

/// A duration as a reader would say it.
export function named(duration: Duration): string {
  if (duration === 'Measure') return 'a whole measure';
  if ('Exact' in duration) return `${fraction(duration.Exact)} of a whole note`;
  const dots = '.'.repeat(duration.Written.dots ?? 0);
  return `${duration.Written.value.toLowerCase()}${dots}`;
}
