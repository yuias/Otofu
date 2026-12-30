import type { NoteValue } from './commands';
import table from '../../shortcuts.json';

/// The values a key or a palette button enters, in the order they are offered.
export const ENTERABLE = ['Whole', 'Half', 'Quarter', 'Eighth', 'Sixteenth', 'ThirtySecond'] as const;
export type Enterable = (typeof ENTERABLE)[number];

export type Action =
  | 'undo'
  | 'redo'
  | 'save'
  | 'print'
  | 'fileInfo'
  | 'up'
  | 'down'
  | 'pitchUp'
  | 'pitchDown'
  | 'octaveUp'
  | 'octaveDown'
  | 'next'
  | 'previous'
  | 'nextMeasure'
  | 'previousMeasure'
  | 'navUp'
  | 'navDown'
  | 'systemBreak'
  | 'pageBreak'
  | 'sharp'
  | 'flat'
  | 'natural'
  | 'quarterSharp'
  | 'quarterFlat'
  | 'threeQuarterSharp'
  | 'threeQuarterFlat'
  | 'deselect'
  | 'delete'
  | 'insertBars'
  | 'removeBars'
  | 'cut'
  | 'copy'
  | 'paste'
  | 'selectAll'
  | 'rest'
  | 'hide'
  | 'restAuto'
  | 'head'
  | 'stem'
  | 'stemAuto'
  | 'staffUp'
  | 'staffDown'
  | 'beam'
  | 'beamAuto'
  | 'flatBeam'
  | 'dot'
  | 'enterRest'
  | 'tuplet'
  | 'tupletOther'
  | 'tie'
  | 'slur'
  | 'grace'
  | 'crescendo'
  | 'diminuendo'
  | 'text'
  | 'tempo'
  | 'lyrics'
  | 'chordNames'
  | 'select'
  | 'enter'
  | 'lengths'
  | 'entryMode'
  | `value:${Enterable}`;

/// One way of pressing an action. `primary` is Ctrl, or Command on a Mac.
type Binding = { code: string; primary?: boolean; shift?: boolean; alt?: boolean };

// The table is shared with the desktop app. Entries only that app can have,
// such as New and Quit, are not actions here.
const BINDINGS = Object.fromEntries(
  Object.entries(table as Record<string, { native?: boolean; bindings: Binding[] }>)
    .filter(([, entry]) => !entry.native)
    .map(([action, entry]) => [action, entry.bindings]),
) as Record<Action, Binding[]>;

const MAC = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

/// The label of the Alt key as a reader sees it on their keyboard.
export const ALTERNATE_KEY = MAC ? '⌥' : 'Alt';

/// The action a keystroke asks for, or nothing. Matched on `event.code`, the
/// physical key, because with a Japanese input method switched on a letter
/// arrives as `key: "Process"`.
///
/// A held key gives no value, which would run down the melody in the lengths
/// mode, no dot, tie, beam, hiding or break, which it would make and take off in turn,
/// not the default rest position, and not the lengths mode. The Enter that answered a dialog is also still down once
/// the dialog has gone.
export function actionFor(event: KeyboardEvent): Action | undefined {
  const primary = MAC ? event.metaKey : event.ctrlKey;
  for (const [action, bindings] of Object.entries(BINDINGS) as [Action, Binding[]][]) {
    for (const binding of bindings) {
      if (
        binding.code === event.code &&
        !!binding.primary === primary &&
        !!binding.shift === event.shiftKey &&
        !!binding.alt === event.altKey
      ) {
        const once =
          action.startsWith('value:') ||
          action === 'dot' ||
          action === 'tie' ||
          action === 'beam' ||
          action === 'flatBeam' ||
          action === 'hide' ||
          action === 'restAuto' ||
          action === 'lengths' ||
          action === 'systemBreak' ||
          action === 'pageBreak';
        if (once && event.repeat) return undefined;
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
  Comma: ',',
  Period: '.',
  Slash: '/',
  Backslash: '\\',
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
  if (binding.alt) keys.push(ALTERNATE_KEY);
  keys.push(label(binding.code));
  return keys;
}
