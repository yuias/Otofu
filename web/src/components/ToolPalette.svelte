<script lang="ts">
  import { Toolbar } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import { ENTERABLE, keysFor, type Enterable } from '../lib/shortcuts';
  import { valueName } from '../lib/labels';
  import type { Accidental, EntryMode, NoteValue } from '../lib/commands';
  import Icon from './Icon.svelte';
  import Tip from './Tip.svelte';

  let {
    entering,
    lengths,
    value,
    next,
    voice,
    entryMode,
    rests,
    gracing,
    canAccidental,
    canDot,
    onmode,
    onlengths,
    onvalue,
    onvoice,
    onentrymode,
    onrests,
    ongracing,
    onaccidental,
    ondot,
  }: {
    entering: boolean;
    /// Whether the lengths mode is on.
    lengths: boolean;
    /// The value marked: what goes in next, or in the lengths mode the current
    /// note's, none where no one value writes it.
    value: NoteValue | null;
    /// What goes in next, which stands for the values when folded with none of
    /// them marked.
    next: Enterable;
    /// The voice a new note joins, or nothing for the bar's own.
    voice: number | null;
    /// What a click does to the music it lands on.
    entryMode: EntryMode;
    /// Whether a click enters a rest.
    rests: boolean;
    /// Whether a click enters a grace note.
    gracing: boolean;
    /// Whether a note is selected to take an accidental.
    canAccidental: boolean;
    /// Whether a chord or a rest is selected to take a dot.
    canDot: boolean;
    onmode: (entering: boolean) => void;
    onlengths: () => void;
    onvalue: (value: Enterable) => void;
    onvoice: (voice: number | null) => void;
    onentrymode: (mode: EntryMode) => void;
    onrests: (rests: boolean) => void;
    ongracing: (gracing: boolean) => void;
    onaccidental: (accidental: Accidental) => void;
    ondot: () => void;
  } = $props();

  const STORED = 'otofu.palette';
  /// `dock` holds the palette against a side of the workspace, where it stays
  /// as the window is resized; `x` means nothing while it is set.
  type Placement = { x: number; y: number; collapsed: boolean; dock?: 'left' | 'right' | null };

  // Where the palette stands and whether it is folded is a convenience of this
  // browser, so it is kept there and a failure to read it costs nothing.
  function recall(): Placement {
    try {
      const kept = JSON.parse(localStorage.getItem(STORED) ?? 'null');
      if (kept && typeof kept.x === 'number' && typeof kept.y === 'number') return kept;
    } catch {
      // Storage blocked or unreadable: start where the palette starts.
    }
    return { x: 14, y: 14, collapsed: false };
  }

  let placement: Placement = $state(recall());

  function keep() {
    try {
      localStorage.setItem(STORED, JSON.stringify(placement));
    } catch {
      // Nothing to do: the palette still works, it just forgets.
    }
  }

  let root: HTMLElement | null = $state(null);

  /// The furthest the palette can stand from the workspace's top left and still
  /// be whole. Shown positions are clamped to it rather than `placement`
  /// changed, so a window shrunk and grown again gives the palette back where
  /// it was.
  let room = $state({ x: Infinity, y: Infinity });
  $effect(() => {
    const parent = root?.offsetParent as HTMLElement | null;
    if (!root || !parent) return;
    const palette = root;
    const measure = () => {
      room = {
        x: Math.max(0, parent.clientWidth - palette.offsetWidth),
        y: Math.max(0, parent.clientHeight - palette.offsetHeight),
      };
    };
    const observer = new ResizeObserver(measure);
    observer.observe(parent);
    observer.observe(palette);
    return () => observer.disconnect();
  });
  const shownX = $derived(Math.max(0, Math.min(placement.x, room.x)));
  const shownY = $derived(Math.max(0, Math.min(placement.y, room.y)));
  /// `was` is the side the palette was docked to, given back if the press on
  /// the grip turns out not to move it.
  let dragging: { dx: number; dy: number; moved: boolean; was: Placement['dock'] } | null = null;

  /// How near a side a dropped palette has to be to dock against it, in pixels.
  const SNAP = 24;

  function grab(event: PointerEvent) {
    const parent = root?.offsetParent as HTMLElement | null;
    if (event.button !== 0 || !root || !parent) return;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    // Measured rather than read off `x`, which a palette docked right has not
    // kept up to date.
    placement.x = root.getBoundingClientRect().left - parent.getBoundingClientRect().left;
    const was = placement.dock;
    placement.dock = null;
    dragging = { dx: event.clientX - placement.x, dy: event.clientY - placement.y, moved: false, was };
  }

  function drag(event: PointerEvent) {
    const parent = root?.offsetParent as HTMLElement | null;
    if (!dragging || !root || !parent) return;
    // Kept inside the workspace, so a palette dragged too far is never lost.
    const maxX = parent.clientWidth - root.offsetWidth;
    const maxY = parent.clientHeight - root.offsetHeight;
    dragging.moved = true;
    placement.x = Math.max(0, Math.min(maxX, event.clientX - dragging.dx));
    placement.y = Math.max(0, Math.min(maxY, event.clientY - dragging.dy));
  }

  function drop() {
    const parent = root?.offsetParent as HTMLElement | null;
    if (!dragging || !root || !parent) return;
    const { moved, was } = dragging;
    dragging = null;
    if (!moved) {
      placement.dock = was;
    } else if (placement.x <= SNAP) {
      placement.dock = 'left';
    } else if (placement.x >= parent.clientWidth - root.offsetWidth - SNAP) {
      placement.dock = 'right';
    }
    keep();
  }

  function fold() {
    placement.collapsed = !placement.collapsed;
    keep();
  }

  const folded = $derived(ENTERABLE.find((each) => each === value) ?? next);

  const VOICES = [1, 2, 3, 4];

  const ENTRY_MODES = [
    ['Insert', 'insert', m.entry_insert()],
    ['Overwrite', 'overwrite', m.entry_overwrite()],
  ] as const;

  const ACCIDENTAL = { sharp: 'Sharp', flat: 'Flat', natural: 'Natural' } as const;
  const SIGNS = [
    ['sharp', m.tool_sharp(), keysFor('sharp')],
    ['flat', m.tool_flat(), keysFor('flat')],
    ['natural', m.tool_natural(), keysFor('natural')],
    ['dot', m.tool_dot(), keysFor('dot')],
  ] as const;
</script>

{#snippet tool(mode: 'select' | 'enter' | 'lengths', label: string)}
  <Tip {label} keys={keysFor(mode)} side="right">
    {#snippet trigger(props)}
      <Toolbar.GroupItem {...props} value={mode} class="tool" aria-label={label}>
        <Icon name={mode} />
      </Toolbar.GroupItem>
    {/snippet}
  </Tip>
{/snippet}
<!-- A pointer press on a control does not take focus, so after a click the
     keys still go to the score. Keyboard users reach the palette with Tab. -->
<div
  bind:this={root}
  class="palette"
  data-dock={placement.dock ?? undefined}
  style:left={placement.dock === 'left' ? '0' : placement.dock === 'right' ? undefined : `${shownX}px`}
  style:right={placement.dock === 'right' ? '0' : undefined}
  style:top="{shownY}px"
  role="presentation"
  onmousedown={(event) => {
    // Blur what has focus first: preventing the default leaves focus where it
    // is, and the text editor commits only on losing it.
    (document.activeElement as HTMLElement | null)?.blur();
    event.preventDefault();
  }}
>
  <div class="head">
    <Tip label={m.palette_move()} side="right">
      {#snippet trigger(props)}
        <span
          {...props}
          class="grip"
          role="presentation"
          onpointerdown={grab}
          onpointermove={drag}
          onpointerup={drop}
          onpointercancel={drop}
        >
          <Icon name="grip" size={14} />
        </span>
      {/snippet}
    </Tip>
    <Tip label={placement.collapsed ? m.palette_expand() : m.palette_collapse()} side="right">
      {#snippet trigger(props)}
        <button
          {...props}
          class="fold"
          aria-label={placement.collapsed ? m.palette_expand() : m.palette_collapse()}
          aria-expanded={!placement.collapsed}
          onclick={fold}
        >
          <Icon name={placement.collapsed ? 'unfold' : 'fold'} size={12} />
        </button>
      {/snippet}
    </Tip>
  </div>

  <Toolbar.Root class="tools" orientation="vertical" aria-label={m.palette()}>
    <Toolbar.Group
      type="single"
      class="group"
      bind:value={
        () => (entering ? 'enter' : lengths ? 'lengths' : 'select'),
        (chosen: string) => {
          // A single group turns a press on its pressed item into no value; bound
          // through the mode, that press reads back as the mode still in force.
          if (chosen === 'lengths') onlengths();
          else if (chosen) onmode(chosen === 'enter');
        }
      }
    >
      {#if !placement.collapsed || (!entering && !lengths)}
        {@render tool('select', m.tool_select())}
      {/if}
      <!-- Entering and the lengths mode share a row, as the rest and grace
           switches do. Folded, only the one that is on shows. -->
      {#if !placement.collapsed || entering || lengths}
        <div class="modes">
          {#if !placement.collapsed || entering}
            {@render tool('enter', m.tool_enter())}
          {/if}
          {#if !placement.collapsed || lengths}
            {@render tool('lengths', m.tool_lengths())}
          {/if}
        </div>
      {/if}
    </Toolbar.Group>

    {#if !placement.collapsed}
      <!-- Two cells like the tools, stacked. Only entering has a click to enter
           with. -->
      <Toolbar.Group
        type="single"
        class="entry-modes"
        disabled={!entering}
        bind:value={
          () => entryMode,
          (chosen: string) => {
            // Bound through the mode itself, so a press on the cell that is on,
            // which a single group turns into no value, reads back as that mode
            // instead of leaving both cells off.
            if (chosen) onentrymode(chosen as EntryMode);
          }
        }
      >
        {#each ENTRY_MODES as [mode, icon, label] (mode)}
          <Tip {label} keys={entering ? keysFor('entryMode') : []} side="right">
            {#snippet trigger(props)}
              <Toolbar.GroupItem {...props} value={mode} class="tool entry-mode" aria-label={label}>
                <Icon name={icon} />
              </Toolbar.GroupItem>
            {/snippet}
          </Tip>
        {/each}
      </Toolbar.Group>
      <div class="separator"></div>
    {/if}

    <Toolbar.Group
      type="single"
      class="group"
      bind:value={
        () => value ?? '',
        (chosen: string) => {
          // In the lengths mode the value that is on is a digit like the others,
          // which goes on to the next note.
          const pressed = chosen || (lengths && value);
          if (pressed) onvalue(pressed as Enterable);
        }
      }
    >
      {#each ENTERABLE as each (each)}
        {#if !placement.collapsed || each === folded}
          <Tip label={valueName(each)} keys={keysFor(`value:${each}`)} side="right">
            {#snippet trigger(props)}
              <Toolbar.GroupItem {...props} value={each} class="value" aria-label={valueName(each)}>
                <Icon name={each} size={20} />
              </Toolbar.GroupItem>
            {/snippet}
          </Tip>
        {/if}
      {/each}
    </Toolbar.Group>

    <!-- Switches beside the values rather than among them: a rest and a grace
         note have a value too. Folded, only the one that is on shows, so that
         what a click enters is not hidden. The key named for each does without
         the switch, which nothing else on screen says. -->
    {#if !placement.collapsed || rests || gracing}
      <div class="switches">
        {#each [['rest', m.tool_rest(), rests, keysFor('enterRest'), onrests], ['grace', m.tool_grace(), gracing, keysFor('grace'), ongracing]] as const as [icon, label, on, keys, set] (icon)}
          {#if !placement.collapsed || on}
            <Tip {label} keys={entering ? keys : []} side="right">
              {#snippet trigger(props)}
                <Toolbar.Button
                  {...props}
                  class="switch"
                  aria-label={label}
                  aria-pressed={on}
                  disabled={!entering}
                  onclick={() => set(!on)}
                >
                  <Icon name={icon} />
                </Toolbar.Button>
              {/snippet}
            </Tip>
          {/if}
        {/each}
      </div>
    {/if}

    {#if !placement.collapsed}
      <div class="separator"></div>
      <!-- Actions on what is selected, as their keys are, rather than a state
           the next entered note takes: while entering, the note just put in is
           what is selected, so a press still reaches it. -->
      <div class="signs">
        {#each SIGNS as [sign, label, keys] (sign)}
          <Tip {label} {keys} side="right">
            {#snippet trigger(props)}
              <Toolbar.Button
                {...props}
                class="sign"
                aria-label={label}
                disabled={sign === 'dot' ? !canDot : !canAccidental}
                onclick={() => (sign === 'dot' ? ondot() : onaccidental(ACCIDENTAL[sign]))}
              >
                <Icon name={sign} size={16} />
              </Toolbar.Button>
            {/snippet}
          </Tip>
        {/each}
      </div>

      <div class="separator"></div>
      <span class="label" class:dim={!entering}>{m.voice()}</span>
      <Toolbar.Group
        type="single"
        class="group voices"
        disabled={!entering}
        bind:value={
          () => (voice === null ? 'auto' : `${voice}`),
          (chosen: string) => {
            if (chosen) onvoice(chosen === 'auto' ? null : Number(chosen));
          }
        }
      >
        <Tip label={m.voice_auto_hint()} side="right">
          {#snippet trigger(props)}
            <Toolbar.GroupItem {...props} value="auto" class="voice">{m.voice_auto()}</Toolbar.GroupItem>
          {/snippet}
        </Tip>
        {#each VOICES as number (number)}
          <Toolbar.GroupItem
            value={`${number}`}
            class="voice"
            aria-label={m.voice_number({ number })}
          >
            {number}
          </Toolbar.GroupItem>
        {/each}
      </Toolbar.Group>
    {/if}
  </Toolbar.Root>
</div>

<style>
  .palette {
    position: absolute;
    z-index: 3;
    width: 50px;
    padding: 5px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    border-radius: var(--radius-xl);
    background: var(--glass);
    backdrop-filter: blur(14px);
    border: 1px solid var(--border);
    box-shadow: var(--pop-shadow);
  }

  /* Docked, the palette meets the side flush, so that side loses its corners
     and its edge. */
  .palette[data-dock='left'] {
    border-left: none;
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
  }

  .palette[data-dock='right'] {
    border-right: none;
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 16px;
    padding: 0 2px 0 3px;
  }

  .grip {
    display: flex;
    color: var(--faint);
    cursor: grab;
    touch-action: none;
  }

  .grip:active {
    cursor: grabbing;
  }

  .fold {
    display: flex;
    padding: 2px;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--muted);
    cursor: pointer;
  }

  .fold:hover {
    background: var(--item-hover);
  }

  .palette :global(.tools),
  .palette :global(.entry-modes),
  .palette :global(.group) {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .palette :global(.voices) {
    gap: 1px;
  }

  .palette :global(:is(.tool, .value, .switch, .voice)) {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 100%;
    border: none;
    border-radius: var(--radius-lg);
    background: none;
    color: var(--text);
    cursor: pointer;
    transition: background-color var(--motion-fast) var(--easing);
  }

  .palette :global(:is(.tool, .value, .switch, .voice):hover:enabled) {
    background: var(--item-hover);
  }

  .palette :global(.tool) {
    height: var(--tool-size);
  }

  .modes {
    display: flex;
    gap: 2px;
  }

  /* Half the palette each, or all of it alone. */
  .modes :global(.tool) {
    flex: 1;
    min-width: 0;
    padding: 0;
    border-radius: var(--radius-sm);
  }

  .modes :global(.tool:only-child) {
    border-radius: var(--radius-lg);
  }

  .palette :global(.tool[data-state='on']) {
    background: var(--accent);
    color: var(--on-accent);
  }

  .palette :global(:is(.value, .switch)) {
    height: 31px;
  }

  .switches {
    display: flex;
    gap: 2px;
  }

  /* Half the palette each, as two signs are, or all of it alone. */
  .palette :global(.switch) {
    flex: 1;
    min-width: 0;
    padding: 0;
    border-radius: var(--radius-md);
  }

  .palette :global(:is(.value[data-state='on'], .switch[aria-pressed='true'])) {
    background: var(--accent-soft);
    color: var(--accent-strong);
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }

  .palette :global(.voice) {
    height: 26px;
    border-radius: var(--radius-md);
    font-size: var(--text-sm);
    color: var(--muted);
  }

  .palette :global(.voice[data-state='on']) {
    background: var(--item-hover);
    color: var(--text);
    font-weight: 500;
  }

  .palette :global(:is(.switch, .voice, .sign, .entry-mode):disabled) {
    opacity: 0.45;
    cursor: default;
  }

  .palette :global(.entry-modes) {
    /* The tool above fills to its edge, so the pair is held clear of it. */
    margin-top: var(--space-1);
  }

  .signs {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 2px;
  }

  .palette :global(.sign) {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 28px;
    padding: 0;
    border: none;
    border-radius: var(--radius-md);
    background: none;
    color: var(--text);
    cursor: pointer;
    transition: background-color var(--motion-fast) var(--easing);
  }

  .palette :global(.sign:hover:enabled) {
    background: var(--item-hover);
  }

  .palette :global(.sign:active:enabled) {
    background: var(--accent-soft);
    color: var(--accent-strong);
  }

  .separator {
    height: 1px;
    margin: var(--space-2) 3px;
    background: var(--border);
  }

  .label {
    padding: var(--space-1) 0;
    text-align: center;
    font-size: var(--text-xs);
    color: var(--muted);
  }

  .label.dim {
    opacity: 0.45;
  }
</style>
