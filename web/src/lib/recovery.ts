// Recovery copies of unsaved work, kept in the origin private file system. Each
// tab owns one slot, `recovery/<slot>/`, holding `copy.otofu` and `name`, and
// marks it live with a Web Lock for as long as the tab exists. A slot whose
// lock is free belongs to a tab that is gone, so its copy can be offered back.

/// Seconds of quiet after an edit before the copy is written, and the longest
/// an edit waits while edits keep coming. The desktop app uses the same.
export const QUIET_MS = 2000;
export const LONGEST_MS = 30000;

const ROOT = 'recovery';
const COPY = 'copy.otofu';
const NAME = 'name';
const UNTITLED = 'untitled.otofu';

const lockName = (slot: string) => `otofu.recovery.${slot}`;

/// This tab's place for its copy, held under a Web Lock for the tab's life.
export type Slot = {
  write(bytes: Uint8Array, name: string): Promise<void>;
  /// Removes the copy, if any. The slot stays this tab's.
  clear(): Promise<void>;
};

/// A copy whose tab is gone, locked by this tab while it is offered.
export type Orphan = {
  name: string;
  bytes: Uint8Array;
  /// Removes the copy and releases the lock.
  discard(): Promise<void>;
  /// Releases the lock and keeps the copy for a later start.
  release(): void;
};

/// The directory all slots live in, or nothing where this browser lacks OPFS
/// writes or Web Locks, or refuses storage (private windows throw). This is the
/// one place storage being unavailable is checked.
async function recoveryDir(): Promise<FileSystemDirectoryHandle | null> {
  if (
    !navigator.storage?.getDirectory ||
    !navigator.locks ||
    !('createWritable' in FileSystemFileHandle.prototype)
  ) {
    return null;
  }
  try {
    const root = await navigator.storage.getDirectory();
    return await root.getDirectoryHandle(ROOT, { create: true });
  } catch {
    return null;
  }
}

/// Writes `data` to `name` in `dir`. The file changes only when the stream
/// closes, so a tab that dies mid-write leaves the old copy whole.
async function put(dir: FileSystemDirectoryHandle, name: string, data: Uint8Array) {
  const handle = await dir.getFileHandle(name, { create: true });
  const stream = await handle.createWritable();
  await stream.write(data.slice());
  await stream.close();
}

/// Claims a new slot, or nothing where this browser lacks OPFS writes or Web
/// Locks, or refuses storage (a private window).
export async function claimSlot(): Promise<Slot | null> {
  const recovery = await recoveryDir();
  if (!recovery) return null;
  const id = crypto.randomUUID();
  // Never released: the lock lasts until the tab goes. Resolved once granted,
  // so no other tab can see the slot as free after this returns.
  await new Promise<void>((granted) => {
    void navigator.locks.request(lockName(id), () => {
      granted();
      return new Promise<never>(() => {});
    });
  });
  return {
    async write(bytes, name) {
      const dir = await recovery.getDirectoryHandle(id, { create: true });
      // The copy goes last: a slot with one always has a name.
      await put(dir, NAME, new TextEncoder().encode(name));
      await put(dir, COPY, bytes);
    },
    async clear() {
      try {
        await recovery.removeEntry(id, { recursive: true });
      } catch (error) {
        // A tab that never wrote has no directory to remove.
        if (!(error instanceof DOMException && error.name === 'NotFoundError')) throw error;
      }
    },
  };
}

/// The newest copy no open tab holds, or nothing. A slot without a copy (or
/// with an empty one) whose lock is free is removed on the way.
export async function nextOrphan(): Promise<Orphan | null> {
  const recovery = await recoveryDir();
  if (!recovery) return null;

  const slots: { id: string; dir: FileSystemDirectoryHandle; modified: number }[] = [];
  for await (const [id, entry] of recovery.entries()) {
    if (entry.kind !== 'directory') continue;
    const dir = entry as FileSystemDirectoryHandle;
    // `put` creates the file before writing it, so a 0-byte copy is a write
    // that never finished, not a copy.
    const modified = await dir
      .getFileHandle(COPY)
      .then((file) => file.getFile())
      .then((file) => (file.size > 0 ? file.lastModified : -1))
      .catch(() => -1);
    slots.push({ id, dir, modified });
  }
  slots.sort((a, b) => b.modified - a.modified);

  for (const { id, dir, modified } of slots) {
    // A null lock means a live tab holds the slot.
    const release = await new Promise<(() => void) | null>((resolve) => {
      void navigator.locks.request(lockName(id), { ifAvailable: true }, (lock) => {
        if (!lock) {
          resolve(null);
          return;
        }
        return new Promise<void>((done) => resolve(done));
      });
    });
    if (!release) continue;

    if (modified < 0) {
      try {
        await recovery.removeEntry(id, { recursive: true });
      } finally {
        release();
      }
      continue;
    }

    const bytes = new Uint8Array(await (await (await dir.getFileHandle(COPY)).getFile()).arrayBuffer());
    const name = await dir
      .getFileHandle(NAME)
      .then((file) => file.getFile())
      .then((file) => file.text())
      .catch(() => '');
    return {
      name: name || UNTITLED,
      bytes,
      async discard() {
        try {
          await recovery.removeEntry(id, { recursive: true });
        } finally {
          release();
        }
      },
      release,
    };
  }
  return null;
}

/// Writes a slot's copy on the schedule. `take` answers the bytes and name to
/// keep, or nothing when the document has no unsaved changes.
export class Autosave {
  private slot: Slot;
  private take: () => { bytes: Uint8Array; name: string } | null;
  // Writes and clears run one after another: two streams on one file must not
  // interleave, and a clear started before a write must finish before it.
  private chain: Promise<void> = Promise.resolve();
  private quiet: ReturnType<typeof setTimeout> | undefined;
  private cap: ReturnType<typeof setTimeout> | undefined;

  constructor(slot: Slot, take: () => { bytes: Uint8Array; name: string } | null) {
    this.slot = slot;
    this.take = take;
  }

  /// After a change to the document: writes once edits pause for QUIET_MS, or
  /// LONGEST_MS after the oldest unwritten change.
  edited() {
    clearTimeout(this.quiet);
    this.quiet = setTimeout(() => void this.flush(), QUIET_MS);
    this.cap ??= setTimeout(() => void this.flush(), LONGEST_MS);
  }

  /// Writes now if `take` answers something; drops any waiting timer. Answers
  /// whether a copy was written: false when there was nothing to keep or the
  /// write failed.
  flush(): Promise<boolean> {
    this.stop();
    return this.run(async () => {
      const kept = this.take();
      if (!kept) return false;
      await this.slot.write(kept.bytes, kept.name);
      return true;
    }, false);
  }

  /// The document was saved or replaced: drops any waiting timer and removes
  /// the copy.
  async clear(): Promise<void> {
    this.stop();
    await this.run(() => this.slot.clear(), undefined);
  }

  private stop() {
    clearTimeout(this.quiet);
    clearTimeout(this.cap);
    this.quiet = this.cap = undefined;
  }

  /// Runs `task` after the earlier ones; a failure is logged and answers
  /// `failed`, so the chain goes on.
  private run<T>(task: () => Promise<T>, failed: T): Promise<T> {
    const result = this.chain.then(task).catch((error) => {
      console.warn('recovery copy failed', error);
      return failed;
    });
    this.chain = result.then(() => {});
    return result;
  }
}
