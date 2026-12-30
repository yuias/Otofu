<script lang="ts">
  import { Dialog, Select } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { TimeSignature, TimeSymbol } from '../lib/commands';
  import { readGroups } from '../lib/engine';
  import { focusPage } from '../lib/focus';
  import Icon from './Icon.svelte';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    time,
    onapply,
  }: {
    open?: boolean;
    /// The metre in force where the change begins.
    time: TimeSignature | null;
    onapply: (time: TimeSignature) => void;
  } = $props();

  /// A beat is a note value, so no other number can be chosen.
  const UNITS = [1, 2, 4, 8, 16, 32, 64];

  /// As typed: one number or groups such as `3+2`.
  let beats = $state('4');
  let unit = $state('4');
  /// Kept while the metre is one that no sign stands for.
  let abbreviate = $state(false);
  /// No metre at all, which leaves the other choices unused.
  let free = $state(false);

  // The engine reads the beats, so that they are read here as everywhere. Only
  // asked while open, which is after the engine has loaded.
  const groups = $derived.by(() => {
    const read = open ? readGroups(beats) : undefined;
    return read && Array.from(read);
  });
  // Neither sign stands for beats in groups.
  const only = $derived(groups?.length === 1 ? groups[0] : null);
  const sign: TimeSymbol = $derived(
    only === 4 && unit === '4' ? 'Common' : only === 2 && unit === '2' ? 'Cut' : 'Numeric',
  );

  // Read again every time the dialog opens, so an edit cancelled once never
  // lingers into the next opening.
  $effect(() => {
    if (!open || !time) return;
    // Free time has no numbers to start from.
    const measured = time === 'Free' ? { groups: [4], beat_type: 4, symbol: 'Numeric' } : time.Measured;
    beats = measured.groups.join('+');
    unit = `${measured.beat_type}`;
    abbreviate = measured.symbol !== 'Numeric';
    free = time === 'Free';
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    // Taken before closing, after which nothing is read.
    const read = groups;
    let time: TimeSignature = 'Free';
    if (!free) {
      if (!read) return;
      const symbol = abbreviate ? sign : 'Numeric';
      time = { Measured: { groups: read, beat_type: Number(unit), symbol } };
    }
    open = false;
    onapply(time);
  }

  // The Enter that confirms an input method's candidate would submit too.
  function guardComposing(event: KeyboardEvent) {
    if (event.key === 'Enter' && (event.isComposing || event.keyCode === 229)) event.preventDefault();
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <!-- The Escape that gives up an input method's candidate keeps the dialog. -->
    <Dialog.Content
      class="sheet-dialog"
      onCloseAutoFocus={focusPage}
      onEscapeKeydown={(event) => {
        if (event.isComposing) event.preventDefault();
      }}
    >
      <form onsubmit={submit}>
        <Dialog.Title class="title">{m.time_title()}</Dialog.Title>

        <div class="section">
          <!-- Selected, so that a number typed on opening replaces it. -->
          <input
            type="text"
            aria-label={m.new_beats()}
            autocomplete="off"
            disabled={free}
            bind:value={beats}
            onkeydown={guardComposing}
            onfocus={(event) => event.currentTarget.select()}
          />
          <span class="over">/</span>
          <Select.Root type="single" bind:value={unit} disabled={free}>
            <Select.Trigger class="select" aria-label={m.new_unit()}>
              {unit}<Icon name="down" size={16} />
            </Select.Trigger>
            <Select.Portal>
              <Select.Content class="menu listbox" sideOffset={6}>
                <Select.Viewport>
                  {#each UNITS as value (value)}
                    <Select.Item value={`${value}`} label={`${value}`} class="menu-item">
                      {value}
                    </Select.Item>
                  {/each}
                </Select.Viewport>
              </Select.Content>
            </Select.Portal>
          </Select.Root>
          <label class="choice" class:off={free || sign === 'Numeric'}>
            <input
              type="checkbox"
              disabled={free || sign === 'Numeric'}
              bind:checked={() => abbreviate && sign !== 'Numeric', (on) => (abbreviate = on)}
            />
            {m.time_abbreviate()}
          </label>
          <label class="choice">
            <input type="checkbox" bind:checked={free} />
            {m.time_free()}
          </label>
        </div>

        <div class="actions">
          <Dialog.Close type="button" class="button quiet">{m.time_cancel()}</Dialog.Close>
          <!-- Off while the beats cannot be read, which also keeps Enter from
               submitting. -->
          <button type="submit" class="button primary" disabled={!free && !groups}>
            {m.time_ok()}
            <Keys keys={['↵']} />
          </button>
        </div>
      </form>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* .scrim, .sheet-dialog and the .actions/.button rules live in app.css,
     shared with every sheet dialog; .select and .listbox come from
     NewScoreDialog. */
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
  }

  /* Two equal halves, as the pair stands in New Score. */
  .section {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-5) 14px;
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .choice {
    display: flex;
    grid-column: 1 / -1;
    align-items: center;
    gap: var(--space-3);
    cursor: pointer;
  }

  .choice.off {
    color: var(--muted);
    cursor: default;
  }

  .over {
    color: var(--muted);
  }

  input[type='text']:disabled,
  .section :global(.select:disabled) {
    opacity: 0.45;
    cursor: default;
  }

  .primary:disabled {
    opacity: 0.45;
    cursor: default;
  }

  input[type='text'] {
    width: 100%;
    min-width: 0;
    height: 32px;
    box-sizing: border-box;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--field);
    color: var(--text);
    font: inherit;
    font-size: var(--text-lg);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }
</style>
