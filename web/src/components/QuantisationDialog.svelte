<script lang="ts">
  import { Dialog, RadioGroup, Select } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { Beats, GraceNotes, NoteValue, QuantiseSettings, Rhythm } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import { valueName } from '../lib/labels';
  import Icon from './Icon.svelte';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    settings,
    onsettings,
    /// Whether this dialog can be opened over the Import MIDI File Options
    /// dialog — its Quant Settings button. That dialog must keep the
    /// keyboard trap while this one is on top of it, so its own
    /// `onCloseAutoFocus` is skipped here and left to bits-ui's own layer
    /// stack to hand focus back to whatever opened this dialog.
    nested = false,
  }: {
    open?: boolean;
    /// The settings the dialog opens with. Read fresh from the caller each
    /// time, the same as `FileInfoDialog`'s `info`, so a cancelled edit never
    /// lingers into the next opening.
    settings: QuantiseSettings;
    onsettings: (settings: QuantiseSettings) => void;
    nested?: boolean;
  } = $props();

  const SMALLEST_VALUES: NoteValue[] = ['Quarter', 'Eighth', 'Sixteenth', 'ThirtySecond'];

  /// Remove Notes Smaller Than's own choices, in whole notes — Finale's own
  /// EDU list narrowed to what stage 1 can already snap notes onto. "Off" is
  /// zero: nothing shorter than a length no note has is ever dropped, since
  /// [`otofu_quantise::settings::Settings::remove_notes_smaller_than`] only
  /// ever compares with `>=`.
  const REMOVE_CHOICES: [string, Beats][] = [
    ['HundredTwentyEighth', [1, 128]],
    ['SixtyFourth', [1, 64]],
    ['ThirtySecond', [1, 32]],
    ['off', [0, 1]],
  ];

  type Wanted = Omit<QuantiseSettings, 'remove_notes_smaller_than'> & { removeChoice: string };

  function removeChoiceOf(beats: Beats): string {
    // Cross-multiplied rather than compared as fractions, since a saved
    // settings file need not reduce `[2, 256]` to `[1, 128]` for this to
    // still recognise it.
    return REMOVE_CHOICES.find(([, [n, d]]) => n * beats[1] === beats[0] * d)?.[0] ?? 'off';
  }

  function toWanted(settings: QuantiseSettings): Wanted {
    const { remove_notes_smaller_than, ...rest } = settings;
    return { ...rest, removeChoice: removeChoiceOf(remove_notes_smaller_than) };
  }

  // A literal rather than `toWanted(settings)`: reading a prop directly in a
  // `$state` initialiser only ever captures its first value, which the
  // effect below overwrites anyway the moment the dialog opens — the same
  // reasoning `FileInfoDialog` follows for its own `wanted`.
  let wanted = $state<Wanted>({
    smallest_note_value: 'Sixteenth',
    rhythm: 'MixRhythms',
    minimize_number_of_rests: true,
    soften_syncopations: false,
    allow_dotted_rests_in_simple_meters: false,
    allow_dotted_rests_in_compound_meters: true,
    include_voice_two: false,
    grace_notes: 'ConvertToRealNotes',
    sensitivity_level: 'Sixteenth',
    removeChoice: 'SixtyFourth',
  });

  // Read again every time the dialog opens rather than once at mount: the
  // settings may have changed — saved from the other place this dialog opens
  // from — since it last closed.
  $effect(() => {
    if (open) wanted = toWanted(settings);
  });

  const smallestName = $derived(valueName(wanted.smallest_note_value));
  const removeName = $derived(
    wanted.removeChoice === 'off' ? m.quant_remove_off() : valueName(wanted.removeChoice as NoteValue),
  );
  const sensitivityName = $derived(valueName(wanted.sensitivity_level));

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const remove_notes_smaller_than =
      REMOVE_CHOICES.find(([choice]) => choice === wanted.removeChoice)?.[1] ?? ([0, 1] as Beats);
    open = false;
    const { removeChoice: _removeChoice, ...rest } = wanted;
    onsettings({ ...rest, remove_notes_smaller_than });
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content
      class="sheet-dialog"
      onCloseAutoFocus={(event) => {
        if (!nested) focusPage(event);
      }}
    >
      <form onsubmit={submit}>
        <Dialog.Title class="title">{m.quant_title()}</Dialog.Title>

        <div class="fields">
          <div class="field">
            <span class="label" id="quant-smallest">{m.quant_smallest()}</span>
            <Select.Root type="single" bind:value={wanted.smallest_note_value}>
              <Select.Trigger class="select" aria-labelledby="quant-smallest">
                {smallestName}<Icon name="down" size={16} />
              </Select.Trigger>
              <Select.Portal>
                <Select.Content class="menu listbox" sideOffset={6}>
                  <Select.Viewport>
                    {#each SMALLEST_VALUES as value (value)}
                      <Select.Item value={value} label={valueName(value)} class="menu-item">
                        {valueName(value)}
                      </Select.Item>
                    {/each}
                  </Select.Viewport>
                </Select.Content>
              </Select.Portal>
            </Select.Root>
          </div>

          <div class="field">
            <span class="label" id="quant-remove">{m.quant_remove()}</span>
            <Select.Root type="single" bind:value={wanted.removeChoice}>
              <Select.Trigger class="select" aria-labelledby="quant-remove">
                {removeName}<Icon name="down" size={16} />
              </Select.Trigger>
              <Select.Portal>
                <Select.Content class="menu listbox" sideOffset={6}>
                  <Select.Viewport>
                    {#each REMOVE_CHOICES as [choice] (choice)}
                      {@const label = choice === 'off' ? m.quant_remove_off() : valueName(choice as NoteValue)}
                      <Select.Item value={choice} {label} class="menu-item">{label}</Select.Item>
                    {/each}
                  </Select.Viewport>
                </Select.Content>
              </Select.Portal>
            </Select.Root>
          </div>

          <div class="field">
            <span class="label" id="quant-sensitivity">{m.quant_sensitivity()}</span>
            <Select.Root type="single" bind:value={wanted.sensitivity_level}>
              <Select.Trigger class="select" aria-labelledby="quant-sensitivity">
                {sensitivityName}<Icon name="down" size={16} />
              </Select.Trigger>
              <Select.Portal>
                <Select.Content class="menu listbox" sideOffset={6}>
                  <Select.Viewport>
                    {#each SMALLEST_VALUES as value (value)}
                      <Select.Item value={value} label={valueName(value)} class="menu-item">
                        {valueName(value)}
                      </Select.Item>
                    {/each}
                  </Select.Viewport>
                </Select.Content>
              </Select.Portal>
            </Select.Root>
          </div>

          <RadioGroup.Root
            class="option-list"
            bind:value={() => wanted.rhythm, (chosen) => (wanted.rhythm = chosen as Rhythm)}
          >
            <RadioGroup.Item value="NoTuplets" class="option">
              {#snippet children({ checked })}
                <span>{m.quant_no_tuplets()}</span>
                {#if checked}<Icon name="check" size={14} />{/if}
              {/snippet}
            </RadioGroup.Item>
            <RadioGroup.Item value="MixRhythms" class="option">
              {#snippet children({ checked })}
                <span>{m.quant_mix_rhythms()}</span>
                {#if checked}<Icon name="check" size={14} />{/if}
              {/snippet}
            </RadioGroup.Item>
            <RadioGroup.Item value="SpaceNotesEvenlyInBeat" class="option">
              {#snippet children({ checked })}
                <span>{m.quant_space_evenly()}</span>
                {#if checked}<Icon name="check" size={14} />{/if}
              {/snippet}
            </RadioGroup.Item>
          </RadioGroup.Root>

          <RadioGroup.Root
            class="option-list"
            bind:value={() => wanted.grace_notes, (chosen) => (wanted.grace_notes = chosen as GraceNotes)}
          >
            <RadioGroup.Item value="Allow" class="option">
              {#snippet children({ checked })}
                <span>{m.quant_grace_allow()}</span>
                {#if checked}<Icon name="check" size={14} />{/if}
              {/snippet}
            </RadioGroup.Item>
            <RadioGroup.Item value="Remove" class="option">
              {#snippet children({ checked })}
                <span>{m.quant_grace_remove()}</span>
                {#if checked}<Icon name="check" size={14} />{/if}
              {/snippet}
            </RadioGroup.Item>
            <RadioGroup.Item value="ConvertToRealNotes" class="option">
              {#snippet children({ checked })}
                <span>{m.quant_grace_convert()}</span>
                {#if checked}<Icon name="check" size={14} />{/if}
              {/snippet}
            </RadioGroup.Item>
          </RadioGroup.Root>

          <div class="checkboxes">
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={wanted.minimize_number_of_rests} />
              {m.quant_minimize_rests()}
            </label>
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={wanted.include_voice_two} />
              {m.quant_voice_two()}
            </label>
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={wanted.soften_syncopations} />
              {m.quant_soften()}
            </label>
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={wanted.allow_dotted_rests_in_simple_meters} />
              {m.quant_dotted_simple()}
            </label>
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={wanted.allow_dotted_rests_in_compound_meters} />
              {m.quant_dotted_compound()}
            </label>
          </div>
        </div>

        <div class="actions">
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

  :global(.sheet-dialog .select) {
    height: 32px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    padding: 0 var(--space-4) 0 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--field);
    color: var(--text);
    font: inherit;
    font-size: var(--text-lg);
    font-weight: 500;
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

  .checkboxes {
    grid-column: 1 / -1;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-4) 14px;
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .checkbox-row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    cursor: pointer;
  }

  :global(.option-list) {
    grid-column: 1 / -1;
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

  @media (max-width: 480px) {
    .fields {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
