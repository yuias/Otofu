<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { m } from '../paraglide/messages.js';
  import { getLocale } from '../paraglide/runtime.js';
  import { instrumentTable, searchInstruments, type InstrumentRow } from '../lib/engine';
  import type { Instrument } from '../lib/commands';

  let {
    menu = false,
    forBars = false,
    current = null,
    autofocus = true,
    onchoose,
  }: {
    /// Whether this is a menu, where one click chooses. Else it stays open for
    /// the next, and takes a double click or Enter.
    menu?: boolean;
    /// Whether only what bars of a part can be given to is listed.
    forBars?: boolean;
    /// The instrument a menu opens on.
    current?: Instrument | null;
    /// Whether the search field takes the focus as the list is shown.
    autofocus?: boolean;
    onchoose: (instrument: Instrument) => void;
  } = $props();

  const id = $props.id();
  const locale = getLocale() === 'ja' ? 1 : 0;
  const language = getLocale() === 'ja' ? 'Japanese' : 'English';

  let text = $state('');
  let marked: Instrument | null = $state(untrack(() => current));
  let search: HTMLInputElement;

  /// Drums, and the plain staves, which are only a choice of a new one. The
  /// engine refuses these for bars, and the table it hands over does not say
  /// which they are.
  const NOT_FOR_BARS: Instrument[] = ['Percussion', 'DrumSet', 'TrebleStaff', 'BassStaff'];

  const found = $derived(
    new Set(
      searchInstruments(text, language).found.filter(
        (instrument) => !forBars || !NOT_FOR_BARS.includes(instrument),
      ),
    ),
  );
  /// The families with something found, each with those of its instruments.
  const families = $derived.by(() => {
    const groups: { name: string; rows: InstrumentRow[] }[] = [];
    for (const row of instrumentTable()) {
      if (!found.has(row.instrument)) continue;
      const name = row.family[locale];
      if (groups.at(-1)?.name !== name) groups.push({ name, rows: [] });
      groups.at(-1)!.rows.push(row);
    }
    return groups;
  });

  export function focus() {
    search.focus({ preventScroll: true });
    search.select();
  }

  function show(instrument: Instrument | null) {
    if (instrument) document.getElementById(`${id}-${instrument}`)?.scrollIntoView({ block: 'nearest' });
  }

  onMount(() => {
    if (autofocus) focus();
    show(marked);
  });

  function typed() {
    const { best } = searchInstruments(text, language);
    // The best of all may be one this list leaves out.
    marked =
      best && !found.has(best)
        ? (families[0]?.rows[0].instrument ?? null)
        : (best ?? (menu ? current : null));
    // Once the list shows what the text finds.
    requestAnimationFrame(() => show(marked));
  }

  function choose(instrument: Instrument) {
    onchoose(instrument);
    // What is typed next takes the place of the text.
    if (!menu) focus();
  }

  function key(event: KeyboardEvent) {
    // The input method's: Enter accepts a candidate with a keydown too, and the
    // arrows move among them.
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      // A key held down must not add one instrument after another.
      if (!event.repeat && marked && found.has(marked)) choose(marked);
      return;
    }
    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
    event.preventDefault();
    const shown = families.flatMap((family) => family.rows.map((row) => row.instrument));
    const down = event.key === 'ArrowDown';
    const at = marked ? shown.indexOf(marked) : -1;
    const next = at < 0 ? (down ? 0 : shown.length - 1) : at + (down ? 1 : -1);
    marked = shown[Math.max(0, Math.min(shown.length - 1, next))] ?? null;
    show(marked);
  }
</script>

<div class="instrument-search">
  <input
    bind:this={search}
    bind:value={text}
    type="text"
    role="combobox"
    aria-expanded="true"
    aria-controls="{id}-list"
    aria-activedescendant={marked && found.has(marked) ? `${id}-${marked}` : undefined}
    aria-label={m.parts_search()}
    placeholder={m.parts_search()}
    spellcheck="false"
    autocomplete="off"
    oninput={typed}
    onkeydown={key}
  />
  <!-- Out of the Tab order, which a scrolling box would otherwise join. -->
  <div class="list" id="{id}-list" role="listbox" tabindex="-1" aria-label={m.parts_panel()}>
    {#each families as family, at (family.name)}
      <div role="group" aria-labelledby="{id}-family-{at}">
        <div class="menu-heading" id="{id}-family-{at}">{family.name}</div>
        {#each family.rows as row (row.instrument)}
          <!-- The focus stays in the field, which has the keys. -->
          <button
            type="button"
            role="option"
            tabindex="-1"
            id="{id}-{row.instrument}"
            class="instrument-option"
            aria-selected={marked === row.instrument}
            onmousedown={(event) => event.preventDefault()}
            onclick={() => (menu ? choose(row.instrument) : (marked = row.instrument))}
            ondblclick={() => {
              if (!menu) choose(row.instrument);
            }}
          >
            {row.names[locale]}
          </button>
        {/each}
      </div>
    {/each}
  </div>
</div>

<style>
  .instrument-search {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    height: 100%;
    min-height: 0;
  }

  input {
    flex: none;
    min-width: 0;
    height: 32px;
    box-sizing: border-box;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--field);
    color: var(--text);
    font: inherit;
  }

  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  /* Kept off the top edge by the family's heading when scrolled to. */
  .instrument-option {
    display: block;
    width: 100%;
    height: 28px;
    scroll-margin-top: 24px;
    padding: 0 10px 0 18px;
    border: none;
    border-radius: 9px;
    background: none;
    text-align: left;
    cursor: pointer;
  }

  .instrument-option:hover {
    background: var(--item-hover);
  }

  .instrument-option[aria-selected='true'] {
    background: var(--accent-soft);
  }
</style>
