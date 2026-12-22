// MIDI keyboards as the browser reaches them, through Web MIDI. Nothing here
// knows what a key does. No imports and only types that can be stripped, so
// that Node runs its test as it is.

const STORED = 'otofu.midiKeyboard';

/// Every input being listened to, until closed.
export interface MidiInput {
  close(): void;
}

export function offered(nav: Navigator): boolean {
  return typeof nav.requestMIDIAccess === 'function';
}

/// Whether permission was already given; a browser that cannot say counts as
/// no.
export async function allowed(nav: Navigator): Promise<boolean> {
  try {
    return (await nav.permissions.query({ name: 'midi' })).state === 'granted';
  } catch {
    return false;
  }
}

/// Asks for access (no SysEx), listens to every input, follows plugging.
/// Rejects where refused.
export async function listen(
  nav: Navigator,
  on: {
    message: (bytes: Uint8Array) => void;
    /// How many inputs are connected: at once, then whenever they change.
    sources: (count: number) => void;
  },
): Promise<MidiInput> {
  const access = await nav.requestMIDIAccess({ sysex: false });
  let closed = false;
  let known: string | undefined;

  function heard(event: MIDIMessageEvent) {
    // A message already queued can arrive after `close`.
    if (!closed && event.data) on.message(event.data);
  }

  function follow() {
    const inputs = [...access.inputs.values()].filter((input) => input.state === 'connected');
    // Setting the handler is what opens a port.
    for (const input of inputs) input.onmidimessage = heard;
    // A port opening changes the state too, so the ids are compared.
    const ids = JSON.stringify(inputs.map((input) => input.id).sort());
    if (ids === known) return;
    known = ids;
    on.sources(inputs.length);
  }

  access.onstatechange = follow;
  follow();

  return {
    close() {
      closed = true;
      access.onstatechange = null;
      for (const input of access.inputs.values()) {
        input.onmidimessage = null;
        // An open port can keep other programs from the device.
        void input.close();
      }
    },
  };
}

/// Whether the menu item was left on. A reading that fails counts as off.
export function recallWanted(): boolean {
  try {
    return localStorage.getItem(STORED) === 'on';
  } catch {
    return false;
  }
}

export function keepWanted(on: boolean) {
  try {
    localStorage.setItem(STORED, on ? 'on' : 'off');
  } catch {
    // Storage blocked: the choice holds until the page is reloaded.
  }
}
