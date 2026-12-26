<script lang="ts">
  import { Dialog, Select } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { NoteValue, TempoText } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import { durationName } from '../lib/labels';
  import Icon from './Icon.svelte';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    held,
    onapply,
  }: {
    open?: boolean;
    /// The tempo the dialog opens with.
    held: TempoText | null;
    onapply: (tempo: TempoText) => void;
  } = $props();

  /// The note values offered, each as `Value:dots`.
  const BEATS = [
    'Whole:0',
    'Half:1',
    'Half:0',
    'Quarter:1',
    'Quarter:0',
    'Eighth:1',
    'Eighth:0',
    'Sixteenth:0',
  ];

  let text = $state('');
  let beat = $state('Quarter:0');
  let rate = $state('');
  let parentheses = $state(false);

  // The value the dialog opened with stays on offer where the list lacks it.
  const beats = $derived.by(() => {
    const opened = held && `${held.beat}:${held.dots}`;
    return opened && !BEATS.includes(opened) ? [opened, ...BEATS] : BEATS;
  });

  function split(key: string): { value: NoteValue; dots: number } {
    const [value, dots] = key.split(':');
    return { value: value as NoteValue, dots: Number(dots) };
  }

  function name(key: string): string {
    return durationName({ Written: split(key) });
  }

  // Read again every time the dialog opens, so an edit cancelled once never
  // lingers into the next opening.
  $effect(() => {
    if (!open || !held) return;
    text = held.text;
    beat = `${held.beat}:${held.dots}`;
    rate = held.per_minute;
    parentheses = held.parentheses;
  });

  // An emptied half is sent too: it removes that half.
  function submit(event: SubmitEvent) {
    event.preventDefault();
    open = false;
    const { value, dots } = split(beat);
    onapply({ text, beat: value, dots, per_minute: rate, parentheses });
  }

  // The Enter that confirms an input method's candidate would submit too.
  function guardComposing(event: KeyboardEvent) {
    if (event.key === 'Enter' && event.isComposing) event.preventDefault();
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <form onsubmit={submit}>
        <Dialog.Title class="title">{m.tempo_title()}</Dialog.Title>

        <div class="section">
          <!-- Selected, so that typing replaces the words there. -->
          <input
            type="text"
            aria-label={m.text_title()}
            bind:value={text}
            onkeydown={guardComposing}
            onfocus={(event) => event.currentTarget.select()}
          />
          <div class="mark">
            <Select.Root type="single" bind:value={beat}>
              <Select.Trigger class="select" aria-label={m.tempo_beat()}>
                {name(beat)}<Icon name="down" size={16} />
              </Select.Trigger>
              <Select.Portal>
                <Select.Content class="menu listbox" sideOffset={6}>
                  <Select.Viewport>
                    {#each beats as value (value)}
                      <Select.Item {value} label={name(value)} class="menu-item">
                        {name(value)}
                      </Select.Item>
                    {/each}
                  </Select.Viewport>
                </Select.Content>
              </Select.Portal>
            </Select.Root>
            <span class="equals">=</span>
            <input
              type="text"
              aria-label={m.tempo_rate()}
              bind:value={rate}
              onkeydown={guardComposing}
            />
          </div>
          <label class="checkbox-row">
            <input type="checkbox" bind:checked={parentheses} />
            {m.tempo_parentheses()}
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

  .section {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    padding: var(--space-5) 14px;
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .mark {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: center;
    gap: var(--space-3);
  }

  .equals {
    color: var(--muted);
  }

  .checkbox-row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    cursor: pointer;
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
