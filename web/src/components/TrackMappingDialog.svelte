<script lang="ts">
  import { Dialog, Select } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { ClefChoice, FileSummary, KeyRange, Split, StaffMapping, Transpose } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import { CLEFS, TRANSPOSITIONS, defaultMapping } from '../lib/midi';
  import Icon from './Icon.svelte';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    /// What the pending file holds: the summary list at the top, and what
    /// Reset restores. `null` while the fetch failed or has not answered yet
    /// — the rows below still work, only Reset has nothing to restore to.
    summary,
    /// The rows this dialog opens with, read fresh every time as
    /// `QuantisationDialog` reads its settings.
    rows,
    onrows,
    /// Whether this dialog opens over the Import MIDI File Options dialog's
    /// own Select… button, the same reasoning `QuantisationDialog`'s own
    /// `nested` follows: that dialog keeps the keyboard trap while this one
    /// is on top of it.
    nested = false,
  }: {
    open?: boolean;
    summary: FileSummary | null;
    rows: StaffMapping[];
    onrows: (rows: StaffMapping[]) => void;
    nested?: boolean;
  } = $props();

  /// A row's own fields, held apart from `StaffMapping` while it is being
  /// edited: the track and channel lists are typed as comma-separated text
  /// and only parsed on submit, and the filter's two bounds are separate
  /// fields so either can be left empty. `key` gives each row a stable
  /// identity across add and remove that neither its position nor its
  /// content can, which is what keeps a row's own `Select`s from drifting
  /// onto the wrong row when one above them is removed.
  type EditableRow = {
    key: number;
    tracksText: string;
    channelsText: string;
    name: string;
    low: number | null;
    high: number | null;
    splitKey: string;
    /// Only read when `splitKey === 'fixed'`; at least one, held apart from
    /// `low`/`high` so an empty bound defaults to the full key range rather
    /// than dropping the row's filter.
    fixedRanges: { low: number | null; high: number | null }[];
    /// Only read when `splitKey === 'multiple'`.
    staves: number;
    /// Only read when `splitKey === 'hand'`.
    span: number;
    transposeKey: string;
    clefKey: string;
    percussion: boolean;
  };

  const SPLIT_KEYS = ['none', 'fixed', 'multiple', 'hand'];

  let nextKey = 0;

  function isFixed(split: Split): split is { Fixed: KeyRange[] } {
    return typeof split === 'object' && 'Fixed' in split;
  }

  function isMultiple(split: Split): split is { Multiple: number } {
    return typeof split === 'object' && 'Multiple' in split;
  }

  function isHandWidth(split: Split): split is { HandWidth: { span: number } } {
    return typeof split === 'object' && 'HandWidth' in split;
  }

  /// The preset name a stored value matches, by structural equality — a
  /// transposition or a clef choice is a plain value, not an id naming which
  /// preset it came from. Falls back to the first entry (None / By register)
  /// for a value no preset offers, which a hand-edited document could hold.
  function presetKey<T>(presets: Record<string, T>, value: T): string {
    const found = Object.entries(presets).find(([, preset]) => JSON.stringify(preset) === JSON.stringify(value));
    return found ? found[0] : Object.keys(presets)[0];
  }

  function toEditable(row: StaffMapping): EditableRow {
    const { split } = row;
    return {
      key: nextKey++,
      tracksText: row.tracks.map((index) => index + 1).join(', '),
      channelsText: row.channels.map((channel) => channel + 1).join(', '),
      name: row.name ?? '',
      low: row.filter?.low ?? null,
      high: row.filter?.high ?? null,
      splitKey: split === 'None' ? 'none' : isFixed(split) ? 'fixed' : isMultiple(split) ? 'multiple' : 'hand',
      fixedRanges:
        isFixed(split) && split.Fixed.length > 0
          ? split.Fixed.map((range) => ({ low: range.low, high: range.high }))
          : [{ low: null, high: null }],
      staves: isMultiple(split) ? split.Multiple : 2,
      span: isHandWidth(split) ? split.HandWidth.span : 14,
      transposeKey: presetKey<Transpose | null>(TRANSPOSITIONS, row.transpose),
      clefKey: presetKey<ClefChoice>(CLEFS, row.clef),
      percussion: row.percussion,
    };
  }

  const BLANK_ROW: StaffMapping = {
    tracks: [],
    channels: [],
    filter: null,
    split: 'None',
    name: null,
    transpose: null,
    clef: 'ByRegister',
    percussion: false,
  };

  /// Every track and channel as one grand staff, the hands told apart by
  /// reach rather than by register so a melody dipping below middle C stays
  /// on the top staff. The name is printed on the score, so it is not
  /// translated with the interface.
  const PIANO_ROW: StaffMapping = {
    ...BLANK_ROW,
    split: { HandWidth: { span: 14 } },
    name: 'Piano',
  };

  let wanted = $state<EditableRow[]>([]);

  // Read again every time the dialog opens, the same as the settings dialogs
  // it sits beside: edits from a cancelled opening never linger into the
  // next one.
  $effect(() => {
    if (open) wanted = rows.map(toEditable);
  });

  /// A 1-based, comma-separated list as typed, to 0-based indices. An entry
  /// that is not a positive integer is dropped rather than refused; `max`
  /// bounds a channel list to the sixteen a MIDI file has (tracks are left
  /// unbounded, since a row may name one the summary does not list).
  function parseIndices(typed: string, max = Infinity): number[] {
    return typed
      .split(',')
      .map((part) => Number(part.trim()))
      .filter((n) => Number.isInteger(n) && n >= 1 && n <= max)
      .map((n) => n - 1);
  }

  /// Rounds and bounds a number the way `MidiImportDialog`'s own `clamp`
  /// does, so a stray non-finite value (an emptied number input) falls back
  /// to `least` rather than reaching the engine.
  function clamp(value: number, least: number, most: number): number {
    return Number.isFinite(value) ? Math.min(most, Math.max(least, Math.round(value))) : least;
  }

  /// A `KeyRange` the engine can hold: both bounds inside `0..=127`, low at
  /// or below high (swapped, not refused, when typed the other way round).
  function orderRange(low: number | null, high: number | null): KeyRange {
    const a = clamp(low ?? 0, 0, 127);
    const b = clamp(high ?? 127, 0, 127);
    return { low: Math.min(a, b), high: Math.max(a, b) };
  }

  function toSplit(row: EditableRow): Split {
    switch (row.splitKey) {
      case 'fixed': {
        const ranges = row.fixedRanges.slice(0, 4).map((range) => orderRange(range.low, range.high));
        // Unreachable through the dialog (a row always seeds one range and
        // `removeRange` refuses below one); guards the engine's non-empty
        // rule anyway.
        return { Fixed: ranges.length > 0 ? ranges : [{ low: 0, high: 127 }] };
      }
      case 'multiple':
        return { Multiple: clamp(row.staves, 2, 8) };
      case 'hand':
        return { HandWidth: { span: clamp(row.span, 1, 127) } };
      default:
        return 'None';
    }
  }

  function toRow(row: EditableRow): StaffMapping {
    return {
      tracks: parseIndices(row.tracksText),
      channels: parseIndices(row.channelsText, 16),
      filter: row.low !== null && row.high !== null ? orderRange(row.low, row.high) : null,
      split: toSplit(row),
      name: row.name.trim() === '' ? null : row.name,
      transpose: TRANSPOSITIONS[row.transposeKey] ?? null,
      clef: CLEFS[row.clefKey] ?? 'ByRegister',
      percussion: row.percussion,
    };
  }

  function splitName(key: string): string {
    switch (key) {
      case 'fixed':
        return m.map_split_fixed();
      case 'multiple':
        return m.map_split_multiple();
      case 'hand':
        return m.map_split_hand();
      default:
        return m.map_split_none();
    }
  }

  function transName(key: string): string {
    switch (key) {
      case 'bflat':
        return m.map_trans_bflat();
      case 'a':
        return m.map_trans_a();
      case 'eflat':
        return m.map_trans_eflat();
      case 'f':
        return m.map_trans_f();
      case 'octave_up':
        return m.map_trans_octave_up();
      case 'octave_down':
        return m.map_trans_octave_down();
      default:
        return m.map_trans_none();
    }
  }

  function clefName(key: string): string {
    switch (key) {
      case 'treble':
        return m.map_clef_treble();
      case 'bass':
        return m.map_clef_bass();
      case 'alto':
        return m.map_clef_alto();
      case 'tenor':
        return m.map_clef_tenor();
      case 'treble_8vb':
        return m.map_clef_treble_8vb();
      case 'bass_8vb':
        return m.map_clef_bass_8vb();
      case 'percussion':
        return m.map_clef_percussion();
      default:
        return m.map_clef_auto();
    }
  }

  function addRow() {
    wanted = [...wanted, toEditable(BLANK_ROW)];
  }

  function removeRow(index: number) {
    wanted = wanted.filter((_, i) => i !== index);
  }

  function addRange(row: EditableRow) {
    if (row.fixedRanges.length < 4) row.fixedRanges = [...row.fixedRanges, { low: null, high: null }];
  }

  function removeRange(row: EditableRow, index: number) {
    if (row.fixedRanges.length > 1) row.fixedRanges = row.fixedRanges.filter((_, i) => i !== index);
  }

  function reset() {
    if (summary) wanted = defaultMapping(summary).map(toEditable);
  }

  function usePiano() {
    wanted = [toEditable(PIANO_ROW)];
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    open = false;
    onrows(wanted.map(toRow));
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content
      class="sheet-dialog wide"
      onCloseAutoFocus={(event) => {
        if (!nested) focusPage(event);
      }}
    >
      <form onsubmit={submit}>
        <Dialog.Title class="title">{m.map_title()}</Dialog.Title>

        {#if summary}
          <div class="section summary">
            {#each summary.tracks as track (track.index)}
              <div class="track-line">
                {m.map_track_line({
                  number: track.index + 1,
                  name: track.name ?? m.map_unnamed(),
                  notes: track.notes,
                  low: track.lowest,
                  high: track.highest,
                })}
              </div>
            {/each}
          </div>
        {/if}

        <div class="rows">
          {#each wanted as row, i (row.key)}
            <div class="section row">
              <div class="row-head">
                <span class="row-number">{i + 1}</span>
                <button type="button" class="button quiet" onclick={() => removeRow(i)}>
                  {m.map_remove_row()}
                </button>
              </div>
              <div class="row-fields">
                <label class="field">
                  <span class="label">{m.map_tracks()}</span>
                  <input type="text" bind:value={row.tracksText} />
                </label>
                <label class="field">
                  <span class="label">{m.map_channels()}</span>
                  <input type="text" bind:value={row.channelsText} />
                </label>
                <label class="field">
                  <span class="label">{m.map_name()}</span>
                  <input type="text" bind:value={row.name} />
                </label>
                <div class="field">
                  <span class="label">{m.map_filter()}</span>
                  <div class="filter">
                    <input type="number" min="0" max="127" aria-label={m.map_low()} bind:value={row.low} />
                    <span class="over">–</span>
                    <input type="number" min="0" max="127" aria-label={m.map_high()} bind:value={row.high} />
                  </div>
                </div>
                <div class="field">
                  <span class="label">{m.map_split()}</span>
                  <Select.Root type="single" bind:value={row.splitKey}>
                    <Select.Trigger class="select" aria-label={m.map_split()}>
                      {splitName(row.splitKey)}<Icon name="down" size={16} />
                    </Select.Trigger>
                    <Select.Portal>
                      <Select.Content class="menu listbox" sideOffset={6}>
                        <Select.Viewport>
                          {#each SPLIT_KEYS as key (key)}
                            <Select.Item value={key} label={splitName(key)} class="menu-item">
                              {splitName(key)}
                            </Select.Item>
                          {/each}
                        </Select.Viewport>
                      </Select.Content>
                    </Select.Portal>
                  </Select.Root>
                </div>
                <div class="field">
                  <span class="label">{m.map_trans()}</span>
                  <Select.Root type="single" bind:value={row.transposeKey} disabled={row.percussion}>
                    <Select.Trigger class="select" aria-label={m.map_trans()}>
                      {transName(row.transposeKey)}<Icon name="down" size={16} />
                    </Select.Trigger>
                    <Select.Portal>
                      <Select.Content class="menu listbox" sideOffset={6}>
                        <Select.Viewport>
                          {#each Object.keys(TRANSPOSITIONS) as key (key)}
                            <Select.Item value={key} label={transName(key)} class="menu-item">
                              {transName(key)}
                            </Select.Item>
                          {/each}
                        </Select.Viewport>
                      </Select.Content>
                    </Select.Portal>
                  </Select.Root>
                </div>
                <div class="field">
                  <span class="label">{m.map_clef()}</span>
                  <Select.Root type="single" bind:value={row.clefKey} disabled={row.percussion}>
                    <Select.Trigger class="select" aria-label={m.map_clef()}>
                      {clefName(row.clefKey)}<Icon name="down" size={16} />
                    </Select.Trigger>
                    <Select.Portal>
                      <Select.Content class="menu listbox" sideOffset={6}>
                        <Select.Viewport>
                          {#each Object.keys(CLEFS) as key (key)}
                            <Select.Item value={key} label={clefName(key)} class="menu-item">
                              {clefName(key)}
                            </Select.Item>
                          {/each}
                        </Select.Viewport>
                      </Select.Content>
                    </Select.Portal>
                  </Select.Root>
                </div>
                <label class="checkbox-row">
                  <input type="checkbox" bind:checked={row.percussion} />
                  {m.map_percussion()}
                </label>
              </div>

              {#if row.splitKey === 'fixed'}
                <div class="split-detail">
                  {#each row.fixedRanges as range, ri (ri)}
                    <div class="filter">
                      <input type="number" min="0" max="127" aria-label={m.map_low()} bind:value={range.low} />
                      <span class="over">–</span>
                      <input type="number" min="0" max="127" aria-label={m.map_high()} bind:value={range.high} />
                      <button
                        type="button"
                        class="button quiet"
                        disabled={row.fixedRanges.length <= 1}
                        onclick={() => removeRange(row, ri)}
                      >
                        {m.map_remove_row()}
                      </button>
                    </div>
                  {/each}
                  <button
                    type="button"
                    class="button quiet"
                    disabled={row.fixedRanges.length >= 4}
                    onclick={() => addRange(row)}
                  >
                    {m.map_add_row()}
                  </button>
                </div>
              {:else if row.splitKey === 'multiple'}
                <div class="split-detail">
                  <label class="field narrow">
                    <span class="label">{m.map_staves()}</span>
                    <input type="number" min="2" max="8" bind:value={row.staves} />
                  </label>
                </div>
              {:else if row.splitKey === 'hand'}
                <div class="split-detail">
                  <label class="field narrow">
                    <span class="label">{m.map_span()}</span>
                    <input type="number" min="1" max="127" bind:value={row.span} />
                  </label>
                </div>
              {/if}
            </div>
          {/each}
        </div>

        <div class="actions">
          <button type="button" class="button quiet" onclick={addRow}>{m.map_add_row()}</button>
          <button type="button" class="button quiet" disabled={!summary} onclick={reset}>
            {m.map_reset()}
          </button>
          <button type="button" class="button quiet" onclick={usePiano}>{m.map_piano()}</button>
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
  :global(.sheet-dialog.wide) {
    width: min(760px, calc(100vw - 32px));
  }

  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
  }

  .section {
    padding: var(--space-4) 14px;
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .summary {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    max-height: 120px;
    overflow-y: auto;
    font-size: var(--text-sm);
    color: var(--muted);
  }

  .rows {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    max-height: 46vh;
    overflow-y: auto;
  }

  .row-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: var(--space-3);
  }

  .row-number {
    font-weight: 600;
    color: var(--muted);
  }

  .row-fields {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--space-3);
    align-items: end;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .label {
    font-size: 11px;
    color: var(--muted);
  }

  .split-detail {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }

  .field.narrow {
    max-width: 200px;
  }

  .checkbox-row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    cursor: pointer;
  }

  .filter {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .over {
    color: var(--muted);
  }

  input[type='number'],
  input[type='text'],
  :global(.sheet-dialog.wide .select) {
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

  :global(.sheet-dialog.wide .select) {
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    padding: 0 var(--space-4) 0 10px;
    cursor: pointer;
    text-align: left;
  }

  :global(.sheet-dialog.wide .select[data-disabled]) {
    color: var(--faint);
    cursor: default;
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

  .actions {
    align-items: center;
  }

  .spacer {
    flex: 1;
  }

  @media (max-width: 620px) {
    .row-fields {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
