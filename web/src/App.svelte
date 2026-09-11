<script lang="ts">
  import PageView from './components/PageView.svelte';
  import { open, type Otofu } from './lib/engine';
  import { key, type FontSpec, type Hit, type Page } from './lib/drawlist';
  import {
    accidentalFor,
    isNote,
    type Changed,
    type Command,
    type Located,
  } from './lib/commands';

  let engine: Otofu | null = $state(null);
  let fonts: FontSpec[] = $state([]);
  let family = $state('serif');
  let capHeight = $state(0.7);
  let page: Page | null = $state(null);
  let index = $state(0);
  let pages = $state(0);
  let zoom = $state(4);
  // A selection is view state, so it lives here rather than in the engine.
  let selected: Set<string> = $state(new Set());
  // What the selection is, which the engine is asked rather than worked out
  // from the role: a click on an accidental and a click on the notehead both
  // name the note, and only the engine knows that.
  let located: Located | null = $state(null);
  let note: number | null = $state(null);
  let undoable = $state(false);
  let redoable = $state(false);
  let status = $state('Open a document written by `otofu save`.');

  async function pick(event: Event) {
    const file = (event.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    status = `Opening ${file.name}…`;
    try {
      const opened = await open(await file.text());
      engine = opened.engine;
      family = opened.family;
      capHeight = opened.capHeight;
      fonts = JSON.parse(engine.fonts());
      pages = engine.pageCount();
      clearSelection();
      show(0);
      status = `${file.name}, ${pages} page${pages === 1 ? '' : 's'}`;
    } catch (error) {
      engine = null;
      page = null;
      status = `${error}`;
    }
  }

  function show(wanted: number) {
    if (!engine || wanted < 0 || wanted >= pages) return;
    const drawn = engine.draw(wanted);
    if (!drawn) return;
    index = wanted;
    page = JSON.parse(drawn);
  }

  // A click goes to the engine rather than to whatever the DOM has on top: a
  // slur drawn over a note would otherwise answer for the note. The boxes the
  // engine keeps are ink, so the padding is added here, where the zoom is
  // known: three screen pixels, whatever the page is drawn at.
  function pickAt(x: number, y: number) {
    if (!engine) return;
    const answer = engine.hit(index, x, y, 3 / zoom);
    if (!answer) {
      clearSelection();
      status = 'nothing there';
      return;
    }
    const hit: Hit = JSON.parse(answer);
    const source = key(hit.source);
    // Every piece of ink drawn for that one thing carries the same source, so
    // one class colours all of them and nothing is drawn again.
    selected = source ? new Set([source]) : new Set();
    const where = engine.locate(hit.source.id);
    located = where ? JSON.parse(where) : null;
    note = isNote(located) ? hit.source.id : null;
    status = hit.role;
  }

  function clearSelection() {
    selected = new Set();
    located = null;
    note = null;
  }

  /// Sends a batch and draws again only what it says differs.
  function edit(commands: Command[]) {
    if (!engine) return;
    try {
      settle(JSON.parse(engine.apply(JSON.stringify(commands))));
    } catch (error) {
      status = `${error}`;
    }
  }

  function settle(changed: Changed) {
    pages = changed.pages;
    if (index >= pages) {
      index = pages - 1;
    }
    if (changed.redraw.includes(index)) {
      show(index);
    }
    undoable = engine?.canUndo() ?? false;
    redoable = engine?.canRedo() ?? false;
  }

  function undo() {
    const changed = engine?.undo();
    if (changed) settle(JSON.parse(changed));
  }

  function redo() {
    const changed = engine?.redo();
    if (changed) settle(JSON.parse(changed));
  }

  function typed(event: KeyboardEvent) {
    if (!engine) return;
    const undoing = (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z';
    if (undoing) {
      event.preventDefault();
      if (event.shiftKey) redo();
      else undo();
      return;
    }
    if (note === null) return;
    const accidental = accidentalFor(event.key);
    if (accidental === undefined) return;
    event.preventDefault();
    edit([{ SetAccidental: { note, accidental } }]);
  }
</script>

<svelte:window onkeydown={typed} />

<header>
  <input type="file" accept=".otofu,.json" onchange={pick} />
  {#if pages > 1}
    <button onclick={() => show(index - 1)} disabled={index === 0}>‹</button>
    <span>{index + 1} / {pages}</span>
    <button onclick={() => show(index + 1)} disabled={index + 1 === pages}>›</button>
  {/if}
  <label>
    zoom
    <input type="range" min="1" max="12" step="0.5" bind:value={zoom} />
  </label>
  <button onclick={undo} disabled={!undoable}>undo</button>
  <button onclick={redo} disabled={!redoable}>redo</button>
  <span class="status">{status}</span>
  {#if note !== null}
    <span class="hint">s, f, n set an accidental; backspace clears it</span>
  {/if}
</header>

<main>
  {#if page}
    <PageView {page} {fonts} {family} {capHeight} {selected} {zoom} onpick={pickAt} />
  {/if}
</main>

<style>
  header {
    display: flex;
    gap: 0.75rem;
    align-items: center;
    padding: 0.6rem 1rem;
    border-bottom: 1px solid #ddd;
    position: sticky;
    top: 0;
    background: #fff;
  }

  .status {
    color: #666;
  }

  .hint {
    color: #999;
    margin-left: auto;
  }

  main {
    display: flex;
    justify-content: center;
    padding: 1.5rem;
  }
</style>
