<script lang="ts">
  import { Dialog, RadioGroup, Select, ToggleGroup } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { NewDocument } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import Icon from './Icon.svelte';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    oncreate,
  }: {
    open?: boolean;
    oncreate: (settings: NewDocument) => void;
  } = $props();

  /// The papers worth offering, in millimetres upright.
  const PAPERS: Record<string, [number, number]> = {
    A4: [210, 297],
    A5: [148, 210],
    'JIS B4': [257, 364],
    'JIS B5': [182, 257],
    Letter: [215.9, 279.4],
  };

  /// Key signatures by how many sharps they carry, flats counting negative.
  /// Named by the major key, which is what a person picking one has in mind.
  const KEYS: [number, () => string][] = [
    [-7, m.key_flats_7],
    [-6, m.key_flats_6],
    [-5, m.key_flats_5],
    [-4, m.key_flats_4],
    [-3, m.key_flats_3],
    [-2, m.key_flats_2],
    [-1, m.key_flats_1],
    [0, m.key_none],
    [1, m.key_sharps_1],
    [2, m.key_sharps_2],
    [3, m.key_sharps_3],
    [4, m.key_sharps_4],
    [5, m.key_sharps_5],
    [6, m.key_sharps_6],
    [7, m.key_sharps_7],
  ];

  const INSTRUMENTS: [NewDocument['instrument'], () => string, number][] = [
    ['Piano', m.instrument_piano, 2],
    ['Treble', m.instrument_treble, 1],
    ['Bass', m.instrument_bass, 1],
  ];

  // Held apart from the settings the engine takes so that cancelling leaves
  // nothing behind, and so that the two halves of a time signature can be
  // edited one at a time.
  let wanted = $state({
    instrument: 'Piano' as NewDocument['instrument'],
    fifths: '0',
    beats: 4,
    unit: 4,
    measures: 8,
    paper: 'A4',
    orientation: 'portrait',
  });

  const keyName = $derived(KEYS.find(([fifths]) => `${fifths}` === wanted.fifths)?.[1]() ?? '');

  function clamp(number: number, least: number, most: number): number {
    return Number.isFinite(number) ? Math.min(most, Math.max(least, Math.round(number))) : least;
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const [width, height] = PAPERS[wanted.paper] ?? PAPERS.A4;
    const landscape = wanted.orientation === 'landscape';
    open = false;
    oncreate({
      instrument: wanted.instrument,
      fifths: Number(wanted.fifths),
      time: [clamp(wanted.beats, 1, 32), clamp(wanted.unit, 1, 64)],
      measures: clamp(wanted.measures, 1, 999),
      page: landscape ? { width_mm: height, height_mm: width } : { width_mm: width, height_mm: height },
    });
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <form onsubmit={submit}>
        <div class="heading">
          <Dialog.Title class="title">{m.new_title()}</Dialog.Title>
          <Dialog.Description class="description">{m.new_description()}</Dialog.Description>
        </div>

        <RadioGroup.Root
          class="instruments"
          bind:value={
            () => wanted.instrument, (chosen) => (wanted.instrument = chosen as NewDocument['instrument'])
          }
          aria-label={m.new_staves()}
        >
          {#each INSTRUMENTS as [instrument, name, staves] (instrument)}
            <RadioGroup.Item value={instrument} class="instrument">
              <svg width="56" height="34" viewBox="0 0 56 34" aria-hidden="true">
                {#each Array.from({ length: staves }, (_, i) => i) as staff (staff)}
                  {#each [0, 1, 2, 3, 4] as line (line)}
                    {@const y = (staves === 2 ? 3 : 10) + staff * 18 + line * 3}
                    <line x1="6" x2="54" y1={y} y2={y} stroke="currentColor" stroke-width="0.8" />
                  {/each}
                {/each}
                {#if staves === 2}
                  <path d="M4 3c-3 6 1 9-2 14 3 5-1 8 2 14" stroke="currentColor" stroke-width="1.2" fill="none" />
                {/if}
              </svg>
              <span>{name()}</span>
            </RadioGroup.Item>
          {/each}
        </RadioGroup.Root>

        <div class="fields">
          <div class="field">
            <span class="label" id="new-key">{m.new_key()}</span>
            <Select.Root type="single" bind:value={wanted.fifths}>
              <Select.Trigger class="select" aria-labelledby="new-key">
                {keyName}<Icon name="down" size={16} />
              </Select.Trigger>
              <Select.Portal>
                <Select.Content class="menu listbox" sideOffset={6}>
                  <Select.Viewport>
                    {#each KEYS as [fifths, name] (fifths)}
                      <Select.Item value={`${fifths}`} label={name()} class="menu-item">
                        {name()}
                      </Select.Item>
                    {/each}
                  </Select.Viewport>
                </Select.Content>
              </Select.Portal>
            </Select.Root>
          </div>

          <div class="field">
            <span class="label">{m.new_time()}</span>
            <div class="inline">
              <input
                type="number"
                min="1"
                max="32"
                aria-label={m.new_beats()}
                bind:value={wanted.beats}
              />
              <span class="over">/</span>
              <input
                type="number"
                min="1"
                max="64"
                aria-label={m.new_unit()}
                bind:value={wanted.unit}
              />
            </div>
          </div>

          <label class="field">
            <span class="label">{m.new_measures()}</span>
            <input type="number" min="1" max="999" bind:value={wanted.measures} />
          </label>

          <div class="field">
            <span class="label" id="new-paper">{m.new_paper()}</span>
            <div class="inline">
              <Select.Root type="single" bind:value={wanted.paper}>
                <Select.Trigger class="select" aria-labelledby="new-paper">
                  {wanted.paper}<Icon name="down" size={16} />
                </Select.Trigger>
                <Select.Portal>
                  <Select.Content class="menu listbox" sideOffset={6}>
                    <Select.Viewport>
                      {#each Object.keys(PAPERS) as paper (paper)}
                        <Select.Item value={paper} label={paper} class="menu-item">{paper}</Select.Item>
                      {/each}
                    </Select.Viewport>
                  </Select.Content>
                </Select.Portal>
              </Select.Root>
              <ToggleGroup.Root
                type="single"
                class="orientation"
                value={wanted.orientation}
                onValueChange={(chosen: string) => {
                  if (chosen) wanted.orientation = chosen;
                }}
              >
                <ToggleGroup.Item value="portrait" class="turn" aria-label={m.new_portrait()}>
                  <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                    <rect x="6" y="3.5" width="8" height="13" rx="1" />
                  </svg>
                </ToggleGroup.Item>
                <ToggleGroup.Item value="landscape" class="turn" aria-label={m.new_landscape()}>
                  <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                    <rect x="3.5" y="6" width="13" height="8" rx="1" />
                  </svg>
                </ToggleGroup.Item>
              </ToggleGroup.Root>
            </div>
          </div>
        </div>

        <div class="actions">
          <Dialog.Close type="button" class="button quiet">{m.new_cancel()}</Dialog.Close>
          <button type="submit" class="button primary">
            {m.new_create()}
            <Keys keys={['↵']} />
          </button>
        </div>
      </form>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* Portalled to the body, so every rule reaches its element through :global. */
  :global(.scrim) {
    position: fixed;
    inset: 0;
    z-index: 40;
    background: var(--scrim);
    backdrop-filter: blur(3px);
  }

  :global(.sheet-dialog) {
    position: fixed;
    left: 50%;
    top: 50%;
    z-index: 41;
    transform: translate(-50%, -50%);
    width: min(520px, calc(100vw - 32px));
    box-sizing: border-box;
    padding: var(--space-7);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-2xl);
    box-shadow: var(--pop-shadow);
    color: var(--text);
  }

  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
  }

  .heading {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-2) var(--space-6);
  }

  :global(.sheet-dialog .title) {
    margin: 0;
    font-size: var(--text-xl);
    font-weight: 600;
  }

  :global(.sheet-dialog .description) {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--muted);
  }

  :global(.instruments) {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--space-4);
  }

  :global(.instrument) {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-5) var(--space-4) 10px;
    border: none;
    border-radius: var(--radius-xl);
    background: var(--well);
    color: var(--muted);
    font-size: var(--text-sm);
    cursor: pointer;
  }

  :global(.instrument[data-state='checked']) {
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1.5px var(--accent);
    color: var(--text);
    font-weight: 500;
  }

  .fields {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--space-4);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-5) 14px;
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .label {
    font-size: 11px;
    color: var(--muted);
  }

  .inline {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }

  .over {
    color: var(--muted);
  }

  input[type='number'],
  :global(.sheet-dialog .select) {
    height: 32px;
    box-sizing: border-box;
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--field);
    color: var(--text);
    font: inherit;
    font-size: var(--text-lg);
    font-weight: 500;
  }

  input[type='number'] {
    width: 100%;
    min-width: 0;
    padding: 0 10px;
    font-variant-numeric: tabular-nums;
  }

  :global(.sheet-dialog .select) {
    flex-grow: 1;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    padding: 0 var(--space-4) 0 10px;
    cursor: pointer;
    text-align: left;
  }

  :global(.listbox) {
    z-index: 50;
    max-height: 280px;
    min-width: var(--bits-select-anchor-width);
    overflow-y: auto;
  }

  :global(.listbox .menu-item[data-selected]) {
    color: var(--accent-strong);
    font-weight: 500;
  }

  :global(.orientation) {
    display: flex;
    gap: var(--space-1);
  }

  :global(.turn) {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    border: none;
    border-radius: var(--radius-lg);
    background: none;
    color: var(--muted);
    cursor: pointer;
  }

  :global(.turn[data-state='on']) {
    background: var(--accent-soft);
    color: var(--accent-strong);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-4);
  }

  :global(.sheet-dialog .button) {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    height: 38px;
    padding: 0 18px;
    border: none;
    border-radius: var(--radius-xl);
    font-weight: 600;
    cursor: pointer;
  }

  :global(.sheet-dialog .quiet) {
    background: none;
    color: var(--muted);
    font-weight: 400;
  }

  :global(.sheet-dialog .quiet:hover) {
    background: var(--item-hover);
  }

  .primary {
    background: var(--accent);
    color: var(--on-accent);
  }

  .primary :global(kbd) {
    background: transparent;
    border-color: color-mix(in oklch, var(--on-accent) 35%, transparent);
    color: var(--on-accent);
  }

  @media (max-width: 480px) {
    .fields {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
