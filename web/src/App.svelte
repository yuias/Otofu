<script lang="ts">
  import PageView from './components/PageView.svelte';
  import { open, type Otofu } from './lib/engine';
  import { key, type FontSpec, type Hit, type Page } from './lib/drawlist';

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
      selected = new Set();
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
      selected = new Set();
      status = 'nothing there';
      return;
    }
    const hit: Hit = JSON.parse(answer);
    const source = key(hit.source);
    // Every piece of ink drawn for that one thing carries the same source, so
    // one rule colours all of them and nothing is drawn again.
    selected = source ? new Set([source]) : new Set();
    status = hit.role;
  }
</script>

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
  <span class="status">{status}</span>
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

  main {
    display: flex;
    justify-content: center;
    padding: 1.5rem;
  }
</style>
