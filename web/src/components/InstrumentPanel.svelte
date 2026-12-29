<script lang="ts">
  import { tick } from 'svelte';
  import { Popover } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import { getLocale } from '../paraglide/runtime.js';
  import { instrumentName } from '../lib/engine';
  import type { Instrument, PartEdit, PartRow } from '../lib/commands';
  import Icon from './Icon.svelte';
  import InstrumentList from './InstrumentList.svelte';
  import Tip from './Tip.svelte';

  let {
    rows,
    selected,
    onedit,
    onrename,
    onselect,
    onclose,
  }: {
    /// Every part, in score order.
    rows: PartRow[];
    /// The id of the row that Add, Up and Down act on.
    selected: number | null;
    onedit: (edit: PartEdit) => void;
    /// One of a part's two names, `short` for the short one.
    onrename: (part: number, short: boolean, text: string) => void;
    onselect: (part: number) => void;
    onclose: () => void;
  } = $props();

  const locale = getLocale() === 'ja' ? 1 : 0;
  /// How far a press on a grip moves before it is a drag, in pixels.
  const SLIP = 4;
  /// How near an end of the list a drag scrolls it, in pixels.
  const EDGE = 28;

  let panel: HTMLElement;
  let list: HTMLElement;
  let addButton: HTMLButtonElement;
  let adding = $state(false);
  /// The row whose list of instruments is open: a part, or the measure of one
  /// of its changes.
  let changing: number | null = $state(null);
  /// A press on a grip: the part, where the press was, and where the line that
  /// shows the drop stands, between the rows `gap - 1` and `gap`. Beside the
  /// panel there is nowhere to drop it, and `gap` is nothing.
  let drag: { part: number; from: number; moved: boolean; gap: number | null; line: number } | null =
    $state(null);
  let pointer = { x: 0, y: 0 };

  const chosen = $derived(rows.findIndex((row) => row.id === selected));

  function label(row: PartRow, at: number): string {
    return row.label || m.view_part_unnamed({ number: at + 1 });
  }

  function move(at: number, by: -1 | 1) {
    const to = at + by;
    if (at < 0 || to < 0 || to >= rows.length) return;
    onedit({ Move: { part: rows[at].id, to } });
  }

  function add(instrument: Instrument) {
    onedit({ Add: { instrument, below: selected } });
  }

  /// Where a drop at the pointer would put the part.
  function aim() {
    if (!drag) return;
    const across = list.getBoundingClientRect();
    if (pointer.x < across.left || pointer.x > across.right) {
      drag.gap = null;
      return;
    }
    const items = [...list.querySelectorAll<HTMLElement>('li[data-part]')];
    const gap = items.filter((item) => {
      const box = item.getBoundingClientRect();
      return pointer.y > box.top + box.height / 2;
    }).length;
    const last = items[items.length - 1];
    drag.gap = gap;
    const edge = gap < items.length ? items[gap].offsetTop : last.offsetTop + last.offsetHeight;
    // Whole above the first row, where the list cuts off what stands higher.
    drag.line = Math.max(1, edge);
  }

  function grab(event: PointerEvent, part: number) {
    if (event.button !== 0) return;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    pointer = { x: event.clientX, y: event.clientY };
    drag = { part, from: event.clientY, moved: false, gap: null, line: 0 };
  }

  function dragged(event: PointerEvent) {
    if (!drag) return;
    pointer = { x: event.clientX, y: event.clientY };
    if (!drag.moved && Math.abs(pointer.y - drag.from) < SLIP) return;
    drag.moved = true;
    aim();
  }

  function drop() {
    const held = drag;
    drag = null;
    if (!held?.moved || held.gap === null) return;
    const at = rows.findIndex((row) => row.id === held.part);
    // The place it has once it is out of where it stood.
    const to = held.gap > at ? held.gap - 1 : held.gap;
    if (at >= 0 && to !== at) onedit({ Move: { part: held.part, to } });
  }

  // A drag to a row out of sight, which the pointer alone does not scroll to.
  $effect(() => {
    if (!drag?.moved) return;
    let frame = requestAnimationFrame(function step() {
      const box = list.getBoundingClientRect();
      const by = pointer.y < box.top + EDGE ? -8 : pointer.y > box.bottom - EDGE ? 8 : 0;
      if (by && drag?.gap !== null) {
        list.scrollTop += by;
        aim();
      }
      frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  });

  async function gripKey(event: KeyboardEvent, at: number) {
    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    const grip = event.currentTarget as HTMLElement;
    move(at, event.key === 'ArrowUp' ? -1 : 1);
    // A row that changed places loses the focus, and the next press would go
    // to the page.
    await tick();
    grip.focus();
  }

  // A name entered as it reads is entered all the same, which prints one the
  // file hides. The field reports no change then: Enter, or leaving a field
  // that was typed in, says it.
  function enterSame(field: HTMLInputElement, part: number, short: boolean) {
    delete field.dataset.typed;
    if (field.value === field.dataset.shown) onrename(part, short, field.value);
  }

  function key(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    if (drag) {
      drag = null;
      return;
    }
    // Nothing typed into a name is applied by leaving it this way.
    const field = event.target as HTMLInputElement;
    if (field.dataset.shown !== undefined) {
      field.value = field.dataset.shown;
      delete field.dataset.typed;
    }
    if (adding) {
      adding = false;
      addButton.focus();
    } else {
      onclose();
    }
  }

  // A row can go while its list is open, as by Undo from the list. Forgotten,
  // or the list would open again with the row that a Redo brings back.
  $effect(() => {
    if (changing === null) return;
    const there = rows.some(
      (row) => row.id === changing || row.switches.some((change) => change.measure === changing),
    );
    if (!there) changing = null;
  });

  // A control that goes, or is switched off, takes the focus with it, and the
  // next key would go to the page.
  let held = false;
  $effect.pre(() => {
    void rows;
    // A row's list is portalled out of the panel.
    held = !!document.activeElement?.closest('[data-parts]');
  });
  $effect(() => {
    void rows;
    if (!held) return;
    void tick().then(() => {
      const focused = document.activeElement;
      if (focused === document.body || (focused as HTMLButtonElement | null)?.disabled) {
        panel?.focus({ preventScroll: true });
      }
    });
  });

  /// The part that a press on one of its changes is about to select. Its row
  /// is not scrolled to then: what was pressed would move from under the
  /// pointer.
  let pressedChange: number | null = null;

  /// A press or the focus anywhere in a part's rows.
  function touch(event: Event, part: number) {
    if (part !== selected && (event.target as Element).closest('.change')) pressedChange = part;
    onselect(part);
  }

  // The part just added, moved or picked on the page may be out of sight. Only
  // then: the rows stay where they were scrolled to for any other change.
  $effect(() => {
    const id = selected;
    if (chosen < 0) return;
    const pressed = pressedChange === id;
    pressedChange = null;
    if (pressed) return;
    void tick().then(() => {
      list?.querySelector(`li[data-part="${id}"] .row`)?.scrollIntoView({ block: 'nearest' });
    });
  });
</script>

<!-- The instrument of the row `key`, a part or one of its changes. -->
{#snippet instrumentSelect(
  key: number,
  current: Instrument | null,
  named: string,
  forBars: boolean,
  onchoose: (instrument: Instrument) => void,
)}
  <Popover.Root bind:open={() => changing === key, (open) => (changing = open ? key : null)}>
    <Popover.Trigger class="part-instrument" aria-label={m.parts_instrument({ part: named })}>
      <span>{current ? instrumentName(current, locale) : m.parts_none()}</span>
      <Icon name="down" size={14} />
    </Popover.Trigger>
    <Popover.Portal>
      <Popover.Content
        class="menu instrument-menu"
        align="end"
        sideOffset={6}
        data-parts
        onEscapeKeydown={(event) => {
          // The Escape that gives up a word of an input method is its own.
          if (event.isComposing || event.keyCode === 229) event.preventDefault();
        }}
      >
        <InstrumentList
          menu
          {forBars}
          {current}
          onchoose={(instrument) => {
            changing = null;
            onchoose(instrument);
          }}
        />
      </Popover.Content>
    </Popover.Portal>
  </Popover.Root>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside
  bind:this={panel}
  class="parts"
  data-parts
  tabindex="-1"
  aria-label={m.parts_panel()}
  onkeydown={key}
>
  <h2>{m.parts_panel()}</h2>

  <ul bind:this={list} class="rows" class:above={adding} onscroll={aim}>
    {#each rows as row, at (row.id)}
      {@const named = label(row, at)}
      <li
        data-part={row.id}
        class:selected={row.id === selected}
        class:dragged={drag?.moved && drag.part === row.id}
        aria-current={row.id === selected ? 'true' : undefined}
        onpointerdown={(event) => touch(event, row.id)}
        onfocusin={(event) => touch(event, row.id)}
      >
        <div class="row">
          <button
            type="button"
            class="grip"
            aria-label={named}
            onpointerdown={(event) => grab(event, row.id)}
            onpointermove={dragged}
            onpointerup={drop}
            onpointercancel={() => (drag = null)}
            onkeydown={(event) => gripKey(event, at)}
          >
            <Icon name="grip" size={14} />
          </button>
          {#each [false, true] as short (short)}
            {@const text = (short ? row.short : row.name) ?? ''}
            <input
              type="text"
              class:short
              value={text}
              title={text}
              data-shown={text}
              aria-label={short ? m.parts_short({ part: named }) : m.parts_name({ part: named })}
              spellcheck="false"
              autocomplete="off"
              oninput={(event) => (event.currentTarget.dataset.typed = '')}
              onchange={(event) => {
                delete event.currentTarget.dataset.typed;
                onrename(row.id, short, event.currentTarget.value);
              }}
              onkeydown={(event) => {
                if (event.key !== 'Enter' || event.isComposing || event.keyCode === 229) return;
                if (!event.repeat) enterSame(event.currentTarget, row.id, short);
              }}
              onblur={(event) => {
                const field = event.currentTarget;
                if (field.dataset.typed !== undefined) enterSame(field, row.id, short);
              }}
            />
          {/each}
          {@render instrumentSelect(row.id, row.instrument, named, false, (instrument) =>
            onedit({ Change: { part: row.id, instrument } }),
          )}
          <button
            type="button"
            class="remove"
            aria-label={m.parts_remove({ part: named })}
            disabled={rows.length === 1}
            onclick={() => onedit({ Remove: { part: row.id } })}
          >
            <Icon name="close" size={14} />
          </button>
        </div>
        {#each row.switches as change (change.measure)}
          {@const from = m.parts_from({ number: change.number })}
          {@const changed = `${named}, ${from}`}
          <!-- No grip and no names: a change goes where its part goes. -->
          <div class="change" data-measure={change.measure}>
            <span class="from">{from}</span>
            {@render instrumentSelect(change.measure, change.instrument, changed, true, (instrument) =>
              onedit({ PlaySwitch: { part: row.id, measure: change.measure, instrument } }),
            )}
            <button
              type="button"
              class="remove"
              aria-label={m.parts_remove({ part: changed })}
              onclick={() => onedit({ DropSwitch: { part: row.id, measure: change.measure } })}
            >
              <Icon name="close" size={14} />
            </button>
          </div>
        {/each}
      </li>
    {/each}
    {#if drag?.moved && drag.gap !== null}
      <li class="line" aria-hidden="true" style:top="{drag.line}px"></li>
    {/if}
  </ul>

  {#if adding}
    <div class="adding">
      <InstrumentList onchoose={add} />
    </div>
  {/if}

  <footer>
    <button
      bind:this={addButton}
      type="button"
      class="add"
      aria-expanded={adding}
      onclick={() => (adding = !adding)}
    >
      <Icon name="plus" size={16} />
      {m.parts_add()}
    </button>
    {#each [[-1, 'up', m.parts_up()], [1, 'down', m.parts_down()]] as const as [by, icon, name] (by)}
      <Tip label={name} side="top">
        {#snippet trigger(props)}
          <button
            {...props}
            type="button"
            class="step"
            aria-label={name}
            disabled={chosen < 0 || chosen + by < 0 || chosen + by >= rows.length}
            onclick={() => move(chosen, by)}
          >
            <Icon name={icon} />
          </button>
        {/snippet}
      </Tip>
    {/each}
  </footer>

  <!-- At the head, but after the rest so that Tab comes to the rows first. -->
  <div class="corner">
    <Tip label={m.parts_close()} side="left">
      {#snippet trigger(props)}
        <button
          {...props}
          type="button"
          class="step close"
          aria-label={m.parts_close()}
          onclick={onclose}
        >
          <Icon name="close" />
        </button>
      {/snippet}
    </Tip>
  </div>
</aside>

<style>
  /* The close button is placed within it. */
  .parts {
    position: relative;
    grid-area: 2 / 2;
    display: flex;
    flex-direction: column;
    width: 400px;
    min-height: 0;
    gap: var(--space-3);
    padding: 10px;
    box-sizing: border-box;
    background: var(--surface);
    border-left: 1px solid var(--border);
    outline: none;
  }

  /* A narrow window has no room for the page beside it. Fixed to the window,
     which the top bar can be wider than. */
  @media not all and (min-width: 720px) {
    .parts {
      position: fixed;
      z-index: 10;
      top: var(--bar-height);
      right: 0;
      bottom: var(--status-height);
      width: min(400px, 100%);
      box-shadow: var(--pop-shadow);
    }
  }

  /* Centred on the heading's line, in the panel's padding. */
  .corner {
    position: absolute;
    top: 7px;
    right: 10px;
  }

  h2 {
    flex: none;
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 600;
  }

  /* The line of a drop is placed within it. It runs on into the panel's
     padding, where a scrollbar drawn over it does not cover the crosses. */
  .rows {
    position: relative;
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-1);
    min-height: 0;
    overflow-y: auto;
    margin: 0 -10px 0 0;
    padding: 0 10px 0 0;
    list-style: none;
  }

  /* With the list open the rows keep what they need, up to under half. */
  .rows.above {
    flex: 0 1 auto;
    min-height: 34px;
    max-height: 45%;
  }

  li[data-part] {
    display: flex;
    flex: none;
    flex-direction: column;
    gap: var(--space-1);
  }

  .row,
  .change {
    display: grid;
    grid-template-columns: 18px minmax(0, 38fr) minmax(0, 18fr) minmax(0, 44fr) 30px;
    align-items: center;
    gap: var(--space-3);
    height: 34px;
    border-radius: var(--radius-lg);
  }

  /* Under the two names, in line with the text of the first. */
  .from {
    grid-column: 2 / 4;
    overflow: hidden;
    padding-left: var(--space-4);
    color: var(--muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  li.selected .row {
    background: var(--accent-soft);
  }

  li.dragged .row {
    background: var(--item-hover);
  }

  .line {
    position: absolute;
    left: 0;
    right: 10px;
    height: 2px;
    margin-top: -1px;
    border-radius: 1px;
    background: var(--accent);
    pointer-events: none;
  }

  input,
  li :global(.part-instrument) {
    min-width: 0;
    height: 28px;
    box-sizing: border-box;
    padding: 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--field);
    color: var(--text);
    font: inherit;
    text-overflow: ellipsis;
  }

  li :global(.part-instrument) {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    cursor: pointer;
  }

  li :global(.part-instrument span) {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .grip,
  .remove,
  .step {
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    border: none;
    border-radius: var(--radius-md);
    background: none;
    cursor: pointer;
  }

  .grip {
    height: 28px;
    color: var(--muted);
    cursor: grab;
    touch-action: none;
  }

  .remove {
    height: var(--control-height);
  }

  .step {
    width: var(--control-height);
    height: var(--control-height);
  }

  .remove:hover:enabled,
  .step:hover:enabled {
    background: var(--item-hover);
  }

  .remove:disabled,
  .step:disabled {
    color: var(--faint);
    cursor: default;
  }

  .adding {
    flex: 1;
    min-height: 0;
  }

  footer {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--space-3);
  }

  .add {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    height: 32px;
    padding: 0 var(--space-5) 0 var(--space-4);
    border: none;
    border-radius: var(--radius-md);
    background: var(--well);
    cursor: pointer;
  }

  .add:hover {
    background: var(--item-hover);
  }

  .add[aria-expanded='true'] {
    background: var(--accent-soft);
  }

  /* The list of a row, portalled out of the panel. */
  :global(.instrument-menu) {
    width: 260px;
    height: min(360px, var(--bits-popover-content-available-height));
    overflow: hidden;
  }
</style>
