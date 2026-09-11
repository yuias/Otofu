// Building the commands the engine takes, and reading what it answers.
//
// A command crosses externally tagged, which is what serde does when nothing
// says otherwise: `{"SetAccidental":{"note":42,"accidental":"Flat"}}`. That is
// a contract, and a test in `otofu-session` says so in those words.

export type Accidental = 'DoubleFlat' | 'Flat' | 'Natural' | 'Sharp' | 'DoubleSharp';

export type Command = { SetAccidental: { note: number; accidental: Accidental | null } };

/// What an edit did to the pages: how many there now are, and which differ.
export type Changed = { pages: number; redraw: number[] };

/// Where an id sits in the score, as `Otofu.locate` answers. Only the shapes
/// this front end acts on are spelled out; the rest are named and passed over.
export type Located = { Note: { event: unknown; note: number } } | Record<string, unknown>;

export function isNote(located: Located | null): boolean {
  return located !== null && 'Note' in located;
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
