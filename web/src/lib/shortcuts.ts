import type { NoteValue } from './commands';

/// The values a key or a palette button enters, in the order they are offered.
export const ENTERABLE = ['Whole', 'Half', 'Quarter', 'Eighth', 'Sixteenth', 'ThirtySecond'] as const;
export type Enterable = (typeof ENTERABLE)[number];

export type Action =
  | 'undo'
  | 'redo'
  | 'save'
  | 'fileInfo'
  | 'up'
  | 'down'
  | 'octaveUp'
  | 'octaveDown'
  | 'next'
  | 'previous'
  | 'nextMeasure'
  | 'previousMeasure'
  | 'navUp'
  | 'navDown'
  | 'sharp'
  | 'flat'
  | 'natural'
  | 'deselect'
  | 'delete'
  | 'rest'
  | 'head'
  | 'stem'
  | 'stemAuto'
  | 'dot'
  | 'select'
  | 'enter'
  | `value:${Enterable}`;

/// One way of pressing an action. `primary` is Ctrl, or Command on a Mac.
type Binding = { code: string; primary?: boolean; shift?: boolean };

// Matched on `event.code`, the physical key, rather than `event.key`: with a
// Japanese input method switched on, a letter arrives as `key: "Process"` and
// would never match, while its code is still `KeyS`.
const BINDINGS: Record<Action, Binding[]> = {
  undo: [{ code: 'KeyZ', primary: true }],
  redo: [{ code: 'KeyZ', primary: true, shift: true }, { code: 'KeyY', primary: true }],
  save: [{ code: 'KeyS', primary: true }],
  // Finale's ScoreManager › File Info shortcut, kept for the same dialog here.
  fileInfo: [{ code: 'KeyK', primary: true }],
  up: [{ code: 'ArrowUp' }],
  down: [{ code: 'ArrowDown' }],
  octaveUp: [{ code: 'ArrowUp', shift: true }],
  octaveDown: [{ code: 'ArrowDown', shift: true }],
  // Finale-style entry navigation: left and right step to the next or
  // previous entry, Ctrl to the next or previous measure, and Ctrl+up/down
  // crosses to the staff above or below.
  next: [{ code: 'ArrowRight' }],
  previous: [{ code: 'ArrowLeft' }],
  nextMeasure: [{ code: 'ArrowRight', primary: true }],
  previousMeasure: [{ code: 'ArrowLeft', primary: true }],
  navUp: [{ code: 'ArrowUp', primary: true }],
  navDown: [{ code: 'ArrowDown', primary: true }],
  // Finale's Simple Entry keys, matched by position: on a JIS keyboard the
  // sharp is the key printed ^, which is where a US keyboard has =.
  sharp: [{ code: 'Equal' }],
  flat: [{ code: 'Minus' }],
  natural: [{ code: 'KeyN' }],
  deselect: [{ code: 'Backspace' }],
  // Finale's Simple Entry offers both keys for the same gesture, since a
  // laptop keyboard without a Delete key still has Backspace.
  delete: [{ code: 'Delete' }, { code: 'Backspace', shift: true }],
  // Finale's Simple Entry key for swapping a note and a rest in place.
  rest: [{ code: 'KeyR' }],
  // Finale reserves H for hiding a notehead, not yet implemented; left
  // unbound rather than pointed at the wrong action.
  head: [],
  stem: [{ code: 'KeyL' }],
  stemAuto: [{ code: 'KeyL', shift: true }],
  dot: [{ code: 'Period' }, { code: 'NumpadDecimal' }],
  select: [{ code: 'Escape' }],
  enter: [{ code: 'KeyE' }],
  // A musician names a value by what it divides a whole note into, so the
  // number row's key is that number; sixteen and thirty-two need two digits
  // and a keystroke is one, so the last digit stands for each. The numpad
  // instead follows Finale's own layout, counting down from 7 for a whole
  // note to 2 for a thirty-second.
  'value:Whole': [{ code: 'Digit1' }, { code: 'Numpad7' }],
  'value:Half': [{ code: 'Digit2' }, { code: 'Numpad6' }],
  'value:Quarter': [{ code: 'Digit4' }, { code: 'Numpad5' }],
  'value:Eighth': [{ code: 'Digit8' }, { code: 'Numpad4' }],
  'value:Sixteenth': [{ code: 'Digit6' }, { code: 'Numpad3' }],
  'value:ThirtySecond': [{ code: 'Digit3' }, { code: 'Numpad2' }],
};

const MAC = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

/// The action a keystroke asks for, or nothing.
export function actionFor(event: KeyboardEvent): Action | undefined {
  const primary = MAC ? event.metaKey : event.ctrlKey;
  for (const [action, bindings] of Object.entries(BINDINGS) as [Action, Binding[]][]) {
    for (const binding of bindings) {
      if (
        binding.code === event.code &&
        !!binding.primary === primary &&
        !!binding.shift === event.shiftKey &&
        !event.altKey
      ) {
        return action;
      }
    }
  }
  return undefined;
}

/// The value an action enters or sets, or nothing where it is about something
/// else.
export function valueOf(action: Action): NoteValue | undefined {
  return action.startsWith('value:') ? (action.slice(6) as Enterable) : undefined;
}

const LABELS: Record<string, string> = {
  ArrowUp: '↑',
  ArrowDown: '↓',
  ArrowRight: '→',
  ArrowLeft: '←',
  Period: '.',
  Backspace: '⌫',
  Delete: '⌦',
  Escape: 'Esc',
  Equal: '=',
  Minus: '-',
};

function label(code: string): string {
  if (LABELS[code]) return LABELS[code];
  const letter = /^(?:Key|Digit)(.)$/.exec(code);
  return letter ? letter[1] : code;
}

/// The keys of an action's first binding, one label a key, as a reader presses
/// them.
export function keysFor(action: Action): string[] {
  const binding = BINDINGS[action][0];
  const keys: string[] = [];
  if (binding.primary) keys.push(MAC ? '⌘' : 'Ctrl');
  if (binding.shift) keys.push('Shift');
  keys.push(label(binding.code));
  return keys;
}
