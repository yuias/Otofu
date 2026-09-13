import type { NoteValue } from './commands';

/// The values a key or a palette button enters, in the order they are offered.
export const ENTERABLE = ['Whole', 'Half', 'Quarter', 'Eighth', 'Sixteenth', 'ThirtySecond'] as const;
export type Enterable = (typeof ENTERABLE)[number];

export type Action =
  | 'undo'
  | 'redo'
  | 'save'
  | 'up'
  | 'down'
  | 'sharp'
  | 'flat'
  | 'natural'
  | 'clear'
  | 'head'
  | 'stem'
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
  up: [{ code: 'ArrowUp' }],
  down: [{ code: 'ArrowDown' }],
  sharp: [{ code: 'KeyS' }],
  flat: [{ code: 'KeyF' }],
  natural: [{ code: 'KeyN' }],
  clear: [{ code: 'Backspace' }, { code: 'Delete' }],
  head: [{ code: 'KeyH' }],
  stem: [{ code: 'KeyT' }],
  dot: [{ code: 'Period' }, { code: 'NumpadDecimal' }],
  select: [{ code: 'Escape' }],
  enter: [{ code: 'KeyE' }],
  // A musician names a value by what it divides a whole note into, so the key
  // is that number. Sixteen and thirty-two need two digits and a keystroke is
  // one, so the last digit stands for each.
  'value:Whole': [{ code: 'Digit1' }, { code: 'Numpad1' }],
  'value:Half': [{ code: 'Digit2' }, { code: 'Numpad2' }],
  'value:Quarter': [{ code: 'Digit4' }, { code: 'Numpad4' }],
  'value:Eighth': [{ code: 'Digit8' }, { code: 'Numpad8' }],
  'value:Sixteenth': [{ code: 'Digit6' }, { code: 'Numpad6' }],
  'value:ThirtySecond': [{ code: 'Digit3' }, { code: 'Numpad3' }],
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
  Period: '.',
  Backspace: '⌫',
  Escape: 'Esc',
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
