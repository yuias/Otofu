<script lang="ts">
  import { Dialog, RadioGroup, Select } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { MidiImportChoice, StaffMapping } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import { KEYS } from '../lib/keys';
  import {
    keepMidiImport,
    recallMidiImport,
    toChoice,
    type StoredLayout,
    type StoredMidiImport,
  } from '../lib/midi';
  import Icon from './Icon.svelte';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    /// The rows the Track/Channel Mapping dialog currently holds for the
    /// pending file. Held by the caller, not here, so they survive this
    /// dialog closing and reopening while that one keeps its edits.
    mapping,
    onimport,
    onquant,
    onmapping,
  }: {
    open?: boolean;
    mapping: StaffMapping[];
    onimport: (choice: MidiImportChoice) => void;
    /// Opens the Quantization Settings dialog on top of this one.
    onquant: () => void;
    /// Opens the Track/Channel Mapping dialog on top of this one.
    onmapping: () => void;
  } = $props();

  let wanted = $state<StoredMidiImport>(recallMidiImport());

  // Read again every time the dialog opens, the same as FileInfoDialog's own
  // effect: the last choice saved from an earlier import should still be
  // there next time, including one saved this same session.
  $effect(() => {
    if (open) wanted = recallMidiImport();
  });

  const keyName = $derived(KEYS.find(([fifths]) => `${fifths}` === wanted.fifths)?.[1]() ?? '');

  function clamp(number: number, least: number, most: number): number {
    return Number.isFinite(number) ? Math.min(most, Math.max(least, Math.round(number))) : least;
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const clamped: StoredMidiImport = {
      ...wanted,
      beats: clamp(wanted.beats, 1, 32),
      unit: clamp(wanted.unit, 1, 64),
    };
    open = false;
    keepMidiImport(clamped);
    onimport(toChoice(clamped, mapping));
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <form onsubmit={submit}>
        <Dialog.Title class="title">{m.midi_title()}</Dialog.Title>

        <RadioGroup.Root
          class="option-list"
          aria-label={m.midi_title()}
          bind:value={() => wanted.layout, (chosen) => (wanted.layout = chosen as StoredLayout)}
        >
          <RadioGroup.Item value="TracksBecomeStaves" class="option">
            {#snippet children({ checked })}
              <span>{m.midi_layout_tracks()}</span>
              {#if checked}<Icon name="check" size={14} />{/if}
            {/snippet}
          </RadioGroup.Item>
          <RadioGroup.Item value="ChannelsBecomeStaves" class="option">
            {#snippet children({ checked })}
              <span>{m.midi_layout_channels()}</span>
              {#if checked}<Icon name="check" size={14} />{/if}
            {/snippet}
          </RadioGroup.Item>
          <RadioGroup.Item value="SetTrackToStaffList" class="option">
            {#snippet children({ checked })}
              <span>{m.midi_layout_list()}</span>
              {#if checked}<Icon name="check" size={14} />{/if}
            {/snippet}
          </RadioGroup.Item>
        </RadioGroup.Root>

        <button
          type="button"
          class="button quiet"
          disabled={wanted.layout !== 'SetTrackToStaffList'}
          onclick={onmapping}
        >
          {m.midi_layout_select()}
        </button>

        <div class="section">
          <span class="label">{m.midi_key()}</span>
          <RadioGroup.Root
            class="inline-radio"
            bind:value={
              () => wanted.keyChoice, (chosen) => (wanted.keyChoice = chosen as 'file' | 'infer' | 'set')
            }
          >
            <label class="radio">
              <RadioGroup.Item value="file" />
              {m.midi_use_file()}
            </label>
            <label class="radio">
              <RadioGroup.Item value="infer" />
              {m.midi_key_infer()}
            </label>
            <label class="radio">
              <RadioGroup.Item value="set" />
              {m.midi_key_set()}
            </label>
          </RadioGroup.Root>
          <Select.Root type="single" bind:value={wanted.fifths} disabled={wanted.keyChoice !== 'set'}>
            <Select.Trigger class="select" aria-label={m.midi_key_set()}>
              {keyName}<Icon name="down" size={16} />
            </Select.Trigger>
            <Select.Portal>
              <Select.Content class="menu listbox" sideOffset={6}>
                <Select.Viewport>
                  {#each KEYS as [fifths, name] (fifths)}
                    <Select.Item value={`${fifths}`} label={name()} class="menu-item">{name()}</Select.Item>
                  {/each}
                </Select.Viewport>
              </Select.Content>
            </Select.Portal>
          </Select.Root>
        </div>

        <div class="section">
          <span class="label">{m.midi_time()}</span>
          <RadioGroup.Root
            class="inline-radio"
            bind:value={() => wanted.timeChoice, (chosen) => (wanted.timeChoice = chosen as 'file' | 'set')}
          >
            <label class="radio">
              <RadioGroup.Item value="file" />
              {m.midi_use_file()}
            </label>
            <label class="radio">
              <RadioGroup.Item value="set" />
              {m.midi_time_set()}
            </label>
          </RadioGroup.Root>
          <div class="inline">
            <input
              type="number"
              min="1"
              max="32"
              aria-label={m.new_beats()}
              disabled={wanted.timeChoice !== 'set'}
              bind:value={wanted.beats}
            />
            <span class="over">/</span>
            <input
              type="number"
              min="1"
              max="64"
              aria-label={m.new_unit()}
              disabled={wanted.timeChoice !== 'set'}
              bind:value={wanted.unit}
            />
          </div>
        </div>

        <div class="section">
          <label class="checkbox-row">
            <input type="checkbox" bind:checked={wanted.percussion} />
            {m.midi_percussion()}
          </label>
          <label class="channels">
            <span class="label">{m.midi_percussion_channels()}</span>
            <input type="text" disabled={!wanted.percussion} bind:value={wanted.percussionChannels} />
          </label>
        </div>

        <div class="section">
          <label class="checkbox-row">
            <input type="checkbox" bind:checked={wanted.skipDialog} />
            {m.midi_skip_dialog()}
          </label>
        </div>

        <div class="actions">
          <button type="button" class="button quiet" onclick={onquant}>
            {m.midi_quant_button()}
          </button>
          <span class="spacer"></span>
          <Dialog.Close type="button" class="button quiet">{m.info_cancel()}</Dialog.Close>
          <button type="submit" class="button primary">
            {m.info_ok()}
            <Keys keys={['↵']} />
          </button>
        </div>
      </form>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* .scrim, .sheet-dialog and the .actions/.button rules live in app.css,
     shared with every sheet dialog. */
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
  }

  .section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-5) 14px;
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .label {
    font-size: 11px;
    color: var(--muted);
  }

  :global(.inline-radio) {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3) var(--space-5);
  }

  .radio,
  .checkbox-row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    cursor: pointer;
  }

  .channels {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }

  .radio :global([role='radio']) {
    width: 16px;
    height: 16px;
    box-sizing: border-box;
    border: 1.5px solid var(--border);
    border-radius: 50%;
    background: var(--field);
    padding: 0;
    cursor: pointer;
  }

  .radio :global([role='radio'][data-state='checked']) {
    border-color: var(--accent);
    background: radial-gradient(circle, var(--accent) 0 40%, transparent 44%) var(--field);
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
  input[type='text'],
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

  input[type='number'],
  input[type='text'] {
    width: 100%;
    min-width: 0;
    padding: 0 10px;
  }

  input[type='number'] {
    font-variant-numeric: tabular-nums;
  }

  input[type='number']:disabled,
  input[type='text']:disabled,
  :global(.sheet-dialog .select[data-disabled]) {
    color: var(--faint);
    cursor: default;
  }

  :global(.sheet-dialog .select) {
    width: 100%;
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

  :global(.option-list) {
    display: flex;
    gap: var(--space-2);
  }

  :global(.option) {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 38px;
    padding: 0 14px;
    border: none;
    border-radius: var(--radius-lg);
    background: var(--well);
    color: var(--muted);
    cursor: pointer;
  }

  :global(.option[data-state='checked']) {
    background: var(--accent-soft);
    color: var(--accent-strong);
    font-weight: 500;
  }

  .actions {
    align-items: center;
  }

  .spacer {
    flex: 1;
  }
</style>
