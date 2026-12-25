import { m } from '../paraglide/messages.js';
import { fraction, type Duration, type NoteheadShape, type NoteValue, type StemDirection } from './commands';

type Message = (inputs?: Record<string, unknown>) => string;

// The engine names roles, values and stems by their Rust variants, which is
// what the message keys are built from. A name the messages lack falls back to
// the variant itself rather than to nothing.
function lookup(key: string, fallback: string): string {
  const message = (m as unknown as Record<string, Message | undefined>)[key];
  return message ? message() : fallback;
}

/// What a mark role is called, as the status line says it.
export function roleName(role: string): string {
  return lookup(`role_${role}`, role);
}

export function valueName(value: NoteValue): string {
  return lookup(`value_${value}`, value);
}

/// The rest of a value a palette button gives; no other can be entered.
export function restName(value: NoteValue): string {
  return lookup(`rest_${value}`, value);
}

export function stemName(stem: StemDirection): string {
  return lookup(`stem_${stem}`, stem);
}

export function headName(head: NoteheadShape): string {
  return lookup(`head_${head}`, head);
}

/// A duration as a reader would say it.
export function durationName(duration: Duration): string {
  if (duration === 'Measure') return m.duration_measure();
  if ('Exact' in duration) return m.duration_exact({ fraction: fraction(duration.Exact) });
  const value = valueName(duration.Written.value);
  // Only an import writes more than two, said as a count of marks.
  const dots = duration.Written.dots ?? 0;
  if (dots === 0) return value;
  if (dots === 1) return m.value_dotted({ value });
  return dots === 2 ? m.value_double_dotted({ value }) : `${value}${'.'.repeat(dots)}`;
}
