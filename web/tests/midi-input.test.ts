import { test } from 'node:test';
import assert from 'node:assert/strict';
import { allowed, listen, offered } from '../src/lib/midi-input.ts';

type Port = {
  id: string;
  state: 'connected' | 'disconnected';
  onmidimessage: ((event: { data: Uint8Array }) => void) | null;
  close: () => Promise<void>;
};

function port(id: string): Port {
  return { id, state: 'connected', onmidimessage: null, close: async () => {} };
}

/// A browser with these inputs, which refuses access where `refuse`.
function browser({ ports = [] as Port[], refuse = false, permission = 'granted' } = {}) {
  const access = {
    inputs: new Map(ports.map((each) => [each.id, each])),
    onstatechange: null as (() => void) | null,
  };
  const asked: unknown[] = [];
  const nav = {
    requestMIDIAccess: async (options: unknown) => {
      asked.push(options);
      if (refuse) throw new DOMException('refused', 'SecurityError');
      return access;
    },
    permissions: { query: async () => ({ state: permission }) },
  } as unknown as Navigator;
  return { nav, access, asked };
}

function heard() {
  const messages: number[][] = [];
  const counts: number[] = [];
  return {
    messages,
    counts,
    on: {
      message: (bytes: Uint8Array) => messages.push([...bytes]),
      sources: (count: number) => counts.push(count),
    },
  };
}

test('a browser without Web MIDI offers none', () => {
  assert.equal(offered({} as Navigator), false);
  assert.equal(offered(browser().nav), true);
});

test('permission counts only where the browser says it was given', async () => {
  assert.equal(await allowed(browser().nav), true);
  assert.equal(await allowed(browser({ permission: 'prompt' }).nav), false);
  assert.equal(await allowed(browser({ permission: 'denied' }).nav), false);
  const unable = {
    permissions: {
      query: async () => {
        throw new TypeError('no such permission');
      },
    },
  } as unknown as Navigator;
  assert.equal(await allowed(unable), false);
  assert.equal(await allowed({} as Navigator), false);
});

test('every input is heard, without asking for SysEx', async () => {
  const [a, b] = [port('a'), port('b')];
  const { nav, asked } = browser({ ports: [a, b] });
  const got = heard();
  await listen(nav, got.on);
  assert.deepEqual(asked, [{ sysex: false }]);
  assert.deepEqual(got.counts, [2]);
  a.onmidimessage?.({ data: new Uint8Array([0x90, 60, 64]) });
  b.onmidimessage?.({ data: new Uint8Array([0x80, 62, 0]) });
  assert.deepEqual(got.messages, [
    [0x90, 60, 64],
    [0x80, 62, 0],
  ]);
});

test('inputs plugged in and out are followed', async () => {
  const a = port('a');
  const { nav, access } = browser({ ports: [a] });
  const got = heard();
  await listen(nav, got.on);

  // A port opening changes state without changing what is connected.
  access.onstatechange?.();
  assert.deepEqual(got.counts, [1]);

  const b = port('b');
  access.inputs.set(b.id, b);
  access.onstatechange?.();
  assert.deepEqual(got.counts, [1, 2]);
  b.onmidimessage?.({ data: new Uint8Array([0x90, 64, 64]) });
  assert.deepEqual(got.messages, [[0x90, 64, 64]]);

  a.state = 'disconnected';
  access.onstatechange?.();
  assert.deepEqual(got.counts, [1, 2, 1]);
});

test('closing ends the messages and releases the ports', async () => {
  const a = port('a');
  let released = 0;
  a.close = async () => {
    released += 1;
  };
  const { nav, access } = browser({ ports: [a] });
  const got = heard();
  const input = await listen(nav, got.on);
  const queued = a.onmidimessage;
  input.close();
  queued?.({ data: new Uint8Array([0x90, 60, 64]) });
  assert.equal(a.onmidimessage, null);
  assert.equal(access.onstatechange, null);
  assert.equal(released, 1);
  assert.deepEqual(got.messages, []);
});

test('a refusal rejects', async () => {
  const got = heard();
  await assert.rejects(listen(browser({ refuse: true }).nav, got.on), { name: 'SecurityError' });
  assert.deepEqual(got.counts, []);
});
