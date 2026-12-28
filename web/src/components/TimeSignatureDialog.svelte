<script lang="ts">
  import { Dialog, Select } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { BarChange, TimeSignature, TimeSymbol } from '../lib/commands';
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
    onapply: (change: BarChange) => void;
  } = $props();

  /// A beat is a note value, so no other number can be chosen.
  const UNITS = [1, 2, 4, 8, 16, 32, 64];

  let beats = $state(4);
  let unit = $state('4');
  /// Kept while the metre is one that no sign stands for.
  let abbreviate = $state(false);

  const count = $derived(
    Number.isFinite(beats) ? Math.min(32, Math.max(1, Math.round(beats))) : 1,
  );
  const sign: TimeSymbol = $derived(
    count === 4 && unit === '4' ? 'Common' : count === 2 && unit === '2' ? 'Cut' : 'Numeric',
  );

  // Read again every time the dialog opens, so an edit cancelled once never
  // lingers into the next opening.
  $effect(() => {
    if (!open || !time) return;
    // Free time has no numbers to start from.
    const measured = time === 'Free' ? { groups: [4], beat_type: 4, symbol: 'Numeric' } : time.Measured;
    beats = measured.groups.reduce((sum, group) => sum + group, 0);
    unit = `${measured.beat_type}`;
    abbreviate = measured.symbol !== 'Numeric';
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    open = false;
    onapply({
      Time: { beats: count, unit: Number(unit), symbol: abbreviate ? sign : 'Numeric' },
    });
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <!-- Without `novalidate` the browser keeps a number out of range from
           being submitted, where it is to be clamped. -->
      <form onsubmit={submit} novalidate>
        <Dialog.Title class="title">{m.time_title()}</Dialog.Title>

        <div class="section">
          <!-- Selected, so that a number typed on opening replaces it. -->
          <input
            type="number"
            min="1"
            max="32"
            aria-label={m.new_beats()}
            bind:value={beats}
            onfocus={(event) => event.currentTarget.select()}
          />
          <span class="over">/</span>
          <Select.Root type="single" bind:value={unit}>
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
          <label class="abbreviate" class:off={sign === 'Numeric'}>
            <input
              type="checkbox"
              disabled={sign === 'Numeric'}
              bind:checked={() => abbreviate && sign !== 'Numeric', (on) => (abbreviate = on)}
            />
            {m.time_abbreviate()}
          </label>
        </div>

        <div class="actions">
          <Dialog.Close type="button" class="button quiet">{m.time_cancel()}</Dialog.Close>
          <button type="submit" class="button primary">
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

  .abbreviate {
    display: flex;
    grid-column: 1 / -1;
    align-items: center;
    gap: var(--space-3);
    cursor: pointer;
  }

  .abbreviate.off {
    color: var(--muted);
    cursor: default;
  }

  .over {
    color: var(--muted);
  }

  input[type='number'] {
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
