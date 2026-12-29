<script lang="ts" module>
  /// The papers worth offering, in millimetres upright. The Page Layout panel
  /// offers the same list.
  export const PAPERS: Record<string, [number, number]> = {
    A4: [210, 297],
    A5: [148, 210],
    'JIS B4': [257, 364],
    'JIS B5': [182, 257],
    Letter: [215.9, 279.4],
  };
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { Dialog, Select, ToggleGroup } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import { getLocale } from '../paraglide/runtime.js';
  import type { Instrument, NewDocument, TimeSymbol } from '../lib/commands';
  import { ensembles, instrumentTable, placed } from '../lib/engine';
  import { focusPage } from '../lib/focus';
  import { KEYS } from '../lib/keys';
  import { NAMES, nameLanguage, type NamesChoice } from '../lib/names';
  import Icon from './Icon.svelte';
  import InstrumentList from './InstrumentList.svelte';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    names,
    oncreate,
  }: {
    open?: boolean;
    /// The setting for the language of names, which the dialog opens with.
    names: NamesChoice;
    /// `names` is the choice made here, for a score that was asked for only.
    oncreate: (settings: NewDocument, names: NamesChoice) => void;
  } = $props();

  const id = $props.id();
  const locale = getLocale() === 'ja' ? 1 : 0;
  const ENSEMBLES = ensembles();
  const STAVES: Instrument[] = ['TrebleStaff', 'BassStaff'];
  /// The rows of the list: an index into `ENSEMBLES`, or one of `STAVES`.
  const CHOICES: string[] = [...ENSEMBLES.map((_, at) => `${at}`), ...STAVES];
  /// Picking the instruments one by one, which stands apart from the list.
  const CHOOSE = 'choose';

  // What the dialog holds stays as it was left. It is apart from the settings
  // the engine takes so that the two halves of a time signature can be edited
  // one at a time.
  let wanted = $state({
    fifths: '0',
    beats: 4,
    unit: 4,
    /// Kept while the metre is one that no sign stands for.
    abbreviate: false,
    measures: 8,
    paper: 'A4',
    orientation: 'portrait',
  });
  let choice = $state('0');
  /// The parts from the top: those of `choice`, or those picked.
  let instruments: Instrument[] = $state.raw(ENSEMBLES[0].instruments);
  /// The picked instrument that Up, Down and Delete act on.
  let marked = $state(0);
  /// The language of names is the setting's again at every opening, so that
  /// one chosen and cancelled is forgotten.
  let language: NamesChoice = $state('Interface');
  $effect.pre(() => {
    if (open) language = untrack(() => names);
  });

  let form: HTMLFormElement | undefined = $state();
  let choices: HTMLElement | undefined = $state();
  let search: InstrumentList | undefined = $state();
  let picked: HTMLElement | undefined = $state();

  const picking = $derived(choice === CHOOSE);
  const beats = $derived(clamp(wanted.beats, 1, 32));
  const unit = $derived(clamp(wanted.unit, 1, 64));
  const sign: TimeSymbol = $derived(
    beats === 4 && unit === 4 ? 'Common' : beats === 2 && unit === 2 ? 'Cut' : 'Numeric',
  );
  const keyName = $derived(KEYS.find(([fifths]) => `${fifths}` === wanted.fifths)?.[1]() ?? '');
  const languageName = $derived(NAMES.find(([each]) => each === language)?.[1]() ?? '');

  function instrumentName(instrument: Instrument): string {
    return instrumentTable().find((row) => row.instrument === instrument)!.names[locale];
  }

  function choose(value: string) {
    choice = value;
    // Picking starts from what was chosen before it.
    if (value !== CHOOSE) {
      instruments = ENSEMBLES[Number(value)]?.instruments ?? [value as Instrument];
    }
    marked = 0;
  }

  function reveal() {
    void tick().then(() => {
      document.getElementById(`${id}-${marked}`)?.scrollIntoView({ block: 'nearest' });
    });
  }

  /// Puts one more where the order of a score has it, else last.
  function add(instrument: Instrument) {
    const at = placed(instruments, instrument) ?? instruments.length;
    instruments = [...instruments.slice(0, at), instrument, ...instruments.slice(at)];
    marked = at;
    reveal();
  }

  function remove(at: number) {
    if (at >= instruments.length) return;
    instruments = instruments.filter((_, each) => each !== at);
    if (at < marked || marked === instruments.length) marked = Math.max(0, marked - 1);
    reveal();
  }

  function move(by: -1 | 1) {
    const to = marked + by;
    if (to < 0 || to >= instruments.length) return;
    const next = [...instruments];
    [next[marked], next[to]] = [next[to], next[marked]];
    instruments = next;
    marked = to;
    reveal();
  }

  function revealChoice() {
    void tick().then(() => {
      document.getElementById(`${id}-choice-${choice}`)?.scrollIntoView({ block: 'nearest' });
    });
  }

  /// Enter on one of the two lists, which creates.
  function enter(event: KeyboardEvent) {
    event.preventDefault();
    // Held from the menu that opened the dialog, it must not answer it too.
    if (!event.repeat) form?.requestSubmit();
  }

  function choicesKey(event: KeyboardEvent) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (event.key === 'Enter') return enter(event);
    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
    event.preventDefault();
    const down = event.key === 'ArrowDown';
    const at = CHOICES.indexOf(choice);
    // From what was picked, in at the end the arrow comes from.
    const next = at < 0 ? (down ? 0 : CHOICES.length - 1) : at + (down ? 1 : -1);
    choose(CHOICES[Math.max(0, Math.min(CHOICES.length - 1, next))]);
    revealChoice();
  }

  function pickedKey(event: KeyboardEvent) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (event.key === 'Enter') return enter(event);
    if (!picking) return;
    if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      const by = event.key === 'ArrowUp' ? -1 : 1;
      marked = Math.max(0, Math.min(instruments.length - 1, marked + by));
      reveal();
    } else if (event.key === 'Delete' || event.key === 'Backspace') {
      remove(marked);
    } else {
      return;
    }
    event.preventDefault();
  }

  function clamp(number: number, least: number, most: number): number {
    return Number.isFinite(number) ? Math.min(most, Math.max(least, Math.round(number))) : least;
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    // `requestSubmit` does not ask whether Create is off.
    if (instruments.length === 0) return;
    const [width, height] = PAPERS[wanted.paper] ?? PAPERS.A4;
    const landscape = wanted.orientation === 'landscape';
    open = false;
    oncreate(
      {
        instruments,
        names: nameLanguage(language),
        fifths: Number(wanted.fifths),
        time: [beats, unit],
        symbol: wanted.abbreviate ? sign : 'Numeric',
        measures: clamp(wanted.measures, 1, 999),
        page: landscape
          ? { width_mm: height, height_mm: width }
          : { width_mm: width, height_mm: height },
      },
      language,
    );
  }
</script>

{#snippet choiceRow(value: string, label: string)}
  <!-- The keys are the list's, which has the focus. -->
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    id="{id}-choice-{value}"
    class="choice"
    role="radio"
    tabindex="-1"
    aria-checked={choice === value}
    onmousedown={(event) => event.preventDefault()}
    onclick={() => {
      choose(value);
      choices?.focus();
    }}
  >
    {label}
  </div>
{/snippet}

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content
      class="sheet-dialog new-score"
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        // On what was picked, the arrows of the choices would replace it.
        (picking ? picked : choices)?.focus();
        if (!picking) revealChoice();
      }}
      onCloseAutoFocus={focusPage}
      onEscapeKeydown={(event) => {
        // The input method's, which gives up a candidate with it.
        if (event.isComposing || event.keyCode === 229) event.preventDefault();
      }}
    >
      <form bind:this={form} onsubmit={submit}>
        <div class="heading">
          <Dialog.Title class="title">{m.new_title()}</Dialog.Title>
          <Dialog.Description class="description">{m.new_description()}</Dialog.Description>
        </div>

        <div class="lists" class:picking style:--choices={CHOICES.length}>
          <div class="box choices">
            <div
              bind:this={choices}
              class="scroll"
              role="radiogroup"
              tabindex="0"
              aria-label={m.new_ensemble()}
              aria-activedescendant={picking ? undefined : `${id}-choice-${choice}`}
              onkeydown={choicesKey}
            >
              {#each ENSEMBLES as ensemble, at (at)}
                {@render choiceRow(`${at}`, ensemble.names[locale])}
              {/each}
              {#each STAVES as staff (staff)}
                {@render choiceRow(staff, instrumentName(staff))}
              {/each}
            </div>
            <!-- Below the scrolled rows, so that it is always seen, and out of
                 reach of the arrows, so that it starts from the row they chose. -->
            <div class="menu-separator"></div>
            <button
              type="button"
              class="choice"
              aria-pressed={picking}
              onclick={() => {
                choose(CHOOSE);
                // Once the search is there to take the focus.
                void tick().then(() => search?.focus());
              }}
            >
              {m.new_choose()}
            </button>
          </div>

          {#if picking}
            <div class="box">
              <InstrumentList bind:this={search} autofocus={false} onchoose={add} />
            </div>
          {/if}

          <div class="box">
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <div
              bind:this={picked}
              class="scroll"
              role={picking ? 'listbox' : 'list'}
              tabindex={picking ? 0 : -1}
              aria-label={m.parts_panel()}
              aria-activedescendant={picking && instruments.length > 0
                ? `${id}-${marked}`
                : undefined}
              onkeydown={pickedKey}
            >
              {#each instruments as instrument, at (at)}
                {@const name = instrumentName(instrument)}
                <!-- The keys are the list's, which has the focus. -->
                <!-- svelte-ignore a11y_click_events_have_key_events -->
                <div
                  id="{id}-{at}"
                  class="picked"
                  class:marked={picking && at === marked}
                  role={picking ? 'option' : 'listitem'}
                  aria-selected={picking ? at === marked : undefined}
                  onclick={() => {
                    if (!picking) return;
                    marked = at;
                    picked?.focus();
                  }}
                >
                  <span title={name}>{name}</span>
                  {#if picking}
                    <!-- Not a stop for Tab: Delete removes the marked row. -->
                    <button
                      type="button"
                      class="remove"
                      tabindex="-1"
                      aria-label={m.parts_remove({ part: name })}
                      title={m.parts_remove({ part: name })}
                      onclick={(event) => {
                        event.stopPropagation();
                        remove(at);
                        picked?.focus();
                      }}
                    >
                      <Icon name="close" size={14} />
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
            {#if picking}
              <div class="steps">
                <!-- Not off at the ends: the button would lose the focus there. -->
                {#each [[-1, 'up', m.parts_up()], [1, 'down', m.parts_down()]] as const as [by, icon, label] (by)}
                  <button
                    type="button"
                    class="step"
                    aria-label={label}
                    title={label}
                    disabled={instruments.length < 2}
                    onclick={() => move(by)}
                  >
                    <Icon name={icon} />
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        </div>

        <div class="rows">
          <div class="fields">
            <div class="field">
              <span class="label" id="new-key">{m.new_key()}</span>
              <Select.Root type="single" bind:value={wanted.fifths}>
                <Select.Trigger type="button" class="select" aria-labelledby="new-key">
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
              <div class="inline time">
                <div class="inline numbers">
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
                <button
                  type="button"
                  class="sign"
                  aria-label={m.time_abbreviate()}
                  title={m.time_abbreviate()}
                  aria-pressed={wanted.abbreviate && sign !== 'Numeric'}
                  disabled={sign === 'Numeric'}
                  onclick={() => (wanted.abbreviate = !wanted.abbreviate)}
                >
                  {sign === 'Cut' ? '¢' : 'C'}
                </button>
              </div>
            </div>

            <label class="field">
              <span class="label">{m.new_measures()}</span>
              <input type="number" min="1" max="999" bind:value={wanted.measures} />
            </label>
          </div>

          <div class="fields halves">
            <div class="field">
              <span class="label" id="new-paper">{m.new_paper()}</span>
              <div class="inline">
                <Select.Root type="single" bind:value={wanted.paper}>
                  <Select.Trigger type="button" class="select" aria-labelledby="new-paper">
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

            <div class="field">
              <span class="label" id="new-names">{m.names_language()}</span>
              <div class="inline">
                <Select.Root
                  type="single"
                  bind:value={() => language, (chosen) => (language = chosen as NamesChoice)}
                >
                  <Select.Trigger type="button" class="select" aria-labelledby="new-names">
                    {languageName}<Icon name="down" size={16} />
                  </Select.Trigger>
                  <Select.Portal>
                    <Select.Content class="menu listbox" sideOffset={6}>
                      <Select.Viewport>
                        {#each NAMES as [each, label] (each)}
                          <Select.Item value={each} label={label()} class="menu-item">
                            {label()}
                          </Select.Item>
                        {/each}
                      </Select.Viewport>
                    </Select.Content>
                  </Select.Portal>
                </Select.Root>
              </div>
            </div>
          </div>
        </div>

        <div class="actions">
          <Dialog.Close type="button" class="button quiet">{m.new_cancel()}</Dialog.Close>
          <button type="submit" class="button primary" disabled={instruments.length === 0}>
            {m.new_create()}
            <Keys keys={['↵']} />
          </button>
        </div>
      </form>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* .scrim, .sheet-dialog and the .actions/.button rules below live in
     app.css: every sheet dialog shares them, and they are portalled to the
     body anyway, out of reach of this component's scoped styles. */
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

  :global(.sheet-dialog.new-score) {
    width: min(720px, calc(100vw - 32px));
    max-height: calc(100dvh - 16px);
    overflow-y: auto;
  }

  /* The lists are as tall as the window leaves them beside the rest, up to
     all the choices. Short of that, the height goes by whole rows of 30px and a
     part of one, so that a cut row shows that the list scrolls: 72px is what the
     box of the choices holds besides them, and 21px of the cut row. */
  .lists {
    display: grid;
    grid-template-columns: 200px minmax(0, 1fr);
    grid-auto-rows: clamp(
      140px,
      round(down, 100dvh - 416px, 30px) + 72px,
      var(--choices) * 30px + 67px
    );
    gap: var(--space-4);
  }

  .lists.picking {
    grid-template-columns: 200px minmax(0, 1fr) minmax(0, 1fr);
  }

  .box {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: var(--space-3);
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  /* Fades the row the foot of a list cuts off, so that more is seen to follow.
     At the end of the list it has room of its own and covers nothing. */
  .scroll::after {
    content: '';
    display: block;
    position: sticky;
    bottom: 0;
    height: 16px;
    background: linear-gradient(transparent, var(--well));
    pointer-events: none;
  }

  .choice,
  .picked {
    scroll-margin-bottom: 16px;
  }

  /* A list with the focus marks its box: a ring of its own would be cut off. */
  .scroll:focus-visible {
    outline: none;
  }

  .box:has(> .scroll:focus-visible) {
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }

  .choice,
  .picked {
    display: flex;
    flex: none;
    align-items: center;
    width: 100%;
    height: 30px;
    box-sizing: border-box;
    padding: 0 10px;
    border: none;
    border-radius: 9px;
    background: none;
    text-align: left;
    cursor: pointer;
  }

  .choice:hover {
    background: var(--item-hover);
  }

  .choice[aria-checked='true'],
  .choice[aria-pressed='true'],
  .picked.marked {
    background: var(--accent-soft);
  }

  button.choice:focus-visible {
    outline-offset: -2px;
  }

  .picked[role='listitem'] {
    cursor: default;
  }

  .picked span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .remove,
  .step {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: center;
    padding: 0;
    border: none;
    border-radius: var(--radius-md);
    background: none;
    cursor: pointer;
  }

  .remove {
    width: 24px;
    height: 24px;
    margin-right: -6px;
  }

  .step {
    width: var(--control-height);
    height: var(--control-height);
  }

  .remove:hover,
  .step:hover:enabled {
    background: var(--item-hover);
  }

  .step:disabled {
    color: var(--faint);
    cursor: default;
  }

  .steps {
    display: flex;
    flex: none;
    gap: var(--space-2);
    padding-top: var(--space-2);
  }

  .rows {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .fields {
    display: grid;
    grid-template-columns: minmax(0, 40fr) minmax(0, 36fr) minmax(0, 24fr);
    gap: var(--space-4);
  }

  .fields.halves {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  .primary:disabled {
    opacity: 0.45;
    cursor: default;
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

  /* Where the box is too narrow for both, as on a phone, the sign goes under
     the numbers. */
  .time {
    flex-wrap: wrap;
  }

  .numbers {
    flex: 1 1 112px;
    min-width: 0;
  }

  /* Where the button wraps, the row grows, and the key's select must not. */
  .field > :global(.select) {
    flex-grow: 0;
  }

  :global(.turn),
  .sign {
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

  :global(.turn[data-state='on']),
  .sign[aria-pressed='true'] {
    background: var(--accent-soft);
    color: var(--accent-strong);
  }

  .sign {
    flex: none;
    padding: 0;
    font-size: var(--text-lg);
    font-weight: 600;
  }

  .sign:disabled {
    color: var(--faint);
    cursor: default;
  }

  /* No room for three lists side by side: the choices go above the two that
     picking works between. */
  @media (max-width: 599px) {
    .lists {
      /* Wide enough for the longest of the choices on one line. */
      grid-template-columns: 176px minmax(0, 1fr);
    }

    .lists.picking {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      grid-template-rows: 140px 220px;
    }

    .lists.picking .choices {
      grid-column: 1 / -1;
    }

    .fields {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }

    .fields.halves {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
