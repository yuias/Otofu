<script lang="ts">
  import Icon, { type IconName } from './Icon.svelte';
  import type { BreakSign } from '../lib/commands';
  import {
    cap,
    colour,
    key,
    musicPieces,
    pathData,
    SMUFL_EM,
    type DrawItem,
    type FontSpec,
    type Item,
    type Page,
    type Rest,
  } from '../lib/drawlist';
  import { untrack } from 'svelte';

  let {
    page,
    fonts,
    family,
    capHeight,
    selected = new Set<string>(),
    hovered = undefined,
    hoveredBar = undefined,
    pickedBars = [],
    breaks = [],
    caret = null,
    endStop = null,
    resizing = false,
    muted = undefined,
    zoom = 4,
    dragged = new Set<number>(),
    dragSteps = 0,
    onpick,
    onsweep,
    onhover,
    preview = [],
    onrest,
    onopen,
    oncontext,
    ongrab,
    ondrag,
    ondrop,
    onabort,
  }: {
    page: Page;
    fonts: FontSpec[];
    /// What written text is set in, as a CSS font-family list.
    family: string;
    /// Cap height of the face the engraver measured against, as a fraction of
    /// one em. A text item's size is a cap height, so this is what turns it
    /// into a font size.
    capHeight: number;
    /// Which sources are drawn as selected, by `key`.
    selected?: Set<string>;
    /// The one source drawn as under the pointer.
    hovered?: string;
    /// The bar under the pointer, and the selected bars: their own segments of
    /// the staff lines are drawn over the lines, which run the whole system.
    hoveredBar?: BarBox;
    pickedBars?: BarBox[];
    /// The signs of the page's breaks and kept systems.
    breaks?: BreakSign[];
    /// Where a MIDI keyboard's next note goes, on this page.
    caret?: { x: number; top: number; bottom: number } | null;
    /// Where a dragged end of a line would stop, on this page.
    endStop?: { x: number; top: number; bottom: number } | null;
    /// Whether the pointer is over, or has hold of, an end of a line.
    resizing?: boolean;
    /// A source not to draw at all, which is the text being typed over: the
    /// editor stands where it was, and two copies of a title would show.
    muted?: string;
    zoom?: number;
    /// The notes or rests a drag is moving, by id rather than by `key`: a notehead and
    /// its accidental are separate sources that share only the id. Empty
    /// outside a drag.
    dragged?: Set<number>;
    /// The live pitch-step offset a drag preview is drawn at.
    dragSteps?: number;
    onpick?: (x: number, y: number, additive: boolean, alternate: boolean) => void;
    onsweep?: (box: Box, additive: boolean) => void;
    onhover?: (x: number, y: number) => void;
    /// What a click would enter where the mouse rests, drawn faint.
    preview?: DrawItem[];
    /// Where a mouse or pen rests over the page with no button down, and the
    /// modifiers held, told again when a scroll or a zoom moves the page under
    /// it; null once it rests nowhere.
    onrest?: (rest: Rest | null) => void;
    /// A double-click, which is what opens a piece of text for typing.
    onopen?: (x: number, y: number) => void;
    /// A right-click, fired before the context menu's own items are worked
    /// out: what it does with the point is App's to decide, and has to be
    /// done before bits-ui opens the menu, not after.
    oncontext?: (x: number, y: number) => void;
    /// Asked on a press without Shift, before a marquee could start: true
    /// means the point hit a note or an end of a line, using the same slack a
    /// pick uses, and turns the gesture into a drag candidate instead.
    ongrab?: (x: number, y: number) => boolean;
    /// Fired on every pointer move once a drag has passed `SLIP`, with the
    /// step offset the pointer's vertical travel now stands for and the point
    /// the pointer is at.
    ondrag?: (steps: number, x: number, y: number) => void;
    /// Fired once, on release, when a drag passed `SLIP`.
    ondrop?: (steps: number, x: number, y: number) => void;
    /// Fired when a drag in progress is cut short: pointerleave or
    /// pointercancel. A click or marquee that never became a drag has
    /// nothing to abort.
    onabort?: () => void;
  } = $props();

  type Box = { left: number; top: number; right: number; bottom: number };
  /// A bar's box and the thickness of its staff lines.
  type BarBox = Box & { line: number };

  // The page is laid out in staff spaces, so the viewBox is the page measured
  // in them and the zoom is how many screen pixels one of them takes.
  const width = $derived(page.size.width_mm / page.staff_space_mm);
  const height = $derived(page.size.height_mm / page.staff_space_mm);

  // Every shape takes its ink from `color`, whichever of fill and stroke it
  // happens to use, so marking one selected is a class and nothing else: no
  // geometry is worked out again and no element is replaced.
  function picked(source: string | undefined): boolean {
    return source !== undefined && selected.has(source);
  }

  const anchor = { Start: 'start', Center: 'middle', End: 'end' } as const;

  const SIGNS: Record<BreakSign['kind'], IconName> = {
    System: 'system-break',
    Page: 'page-break',
    Kept: 'kept',
  };

  // The drawing list names a text font as the generic `serif`, which the two
  // native backends resolve against the faces they hold. In a browser that
  // word would reach the DOM and be answered by whatever the reader's system
  // supplies, which is not the face the widths were measured from.
  function face(index: number): string {
    const font = fonts[index];
    if (!font) return family;
    return font.kind === 'Text' ? family : font.family;
  }

  /// How far the pointer must travel before a click becomes a sweep, in screen
  /// pixels. A hand holding a mouse still is never quite still.
  const SLIP = 4;

  let box: Box | null = $state(null);
  let from: { x: number; y: number } | null = null;
  let swept = false;
  // Whether the press that is down landed on something to drag, and whether it
  // has since gone past `SLIP`: a drag is told apart from a marquee at the
  // press, not at the release, so a note never grows a box under the pointer.
  let grabbed = false;
  let dragging = false;
  let svg: SVGSVGElement;
  // Where on the screen a drag's pointer was last seen.
  let last = { clientX: 0, clientY: 0 };

  function at(event: { clientX: number; clientY: number }): { x: number; y: number } {
    const rect = svg.getBoundingClientRect();
    return {
      x: ((event.clientX - rect.left) / rect.width) * width,
      y: ((event.clientY - rect.top) / rect.height) * height,
    };
  }

  // Where on the screen a mouse rests over the page, and what was held then.
  let resting: { clientX: number; clientY: number; shift: boolean; alt: boolean } | null = null;

  function rest(event: PointerEvent) {
    const { clientX, clientY, shiftKey: shift, altKey: alt } = event;
    resting =
      event.pointerType === 'touch' || event.buttons ? null : { clientX, clientY, shift, alt };
    tellRest();
  }

  function tellRest() {
    if (!resting) {
      onrest?.(null);
      return;
    }
    const { shift, alt } = resting;
    onrest?.({ ...at(resting), shift, alt });
  }

  // A modifier changes what a click would enter with the mouse where it is.
  function modified(event: KeyboardEvent) {
    if (!resting || (resting.shift === event.shiftKey && resting.alt === event.altKey)) return;
    resting = { ...resting, shift: event.shiftKey, alt: event.altKey };
    tellRest();
  }

  // Once the sheet has its new size.
  $effect(() => {
    void zoom;
    void width;
    void height;
    untrack(tellRest);
  });

  function down(event: PointerEvent) {
    resting = null;
    tellRest();
    if (event.button !== 0) return;
    (event.currentTarget as SVGSVGElement).setPointerCapture(event.pointerId);
    from = at(event);
    swept = false;
    box = null;
    grabbed = !event.shiftKey && (ongrab?.(from.x, from.y) ?? false);
    dragging = false;
  }

  /// The pitch-step offset a drag's current vertical travel stands for. A
  /// staff position is half a page unit, and the sign flips because the page
  /// grows downward while a staff position grows upward.
  function steps(point: { x: number; y: number }): number {
    return Math.round(-(point.y - (from?.y ?? point.y)) / 0.5);
  }

  function moved(event: PointerEvent) {
    const point = at(event);
    rest(event);
    if (!from) {
      onhover?.(point.x, point.y);
      return;
    }
    if (grabbed) {
      if (!dragging) {
        if (Math.hypot(point.x - from.x, point.y - from.y) * zoom < SLIP) return;
        dragging = true;
      }
      last = { clientX: event.clientX, clientY: event.clientY };
      ondrag?.(steps(point), point.x, point.y);
      return;
    }
    if (!swept && Math.hypot(point.x - from.x, point.y - from.y) * zoom < SLIP) return;
    swept = true;
    box = {
      left: Math.min(from.x, point.x),
      top: Math.min(from.y, point.y),
      right: Math.max(from.x, point.x),
      bottom: Math.max(from.y, point.y),
    };
  }

  // A scroll under a drag moves the page and the pointer sends nothing, so
  // what a drop would do is shown again for where the pointer still is.
  function scrolled() {
    tellRest();
    if (!dragging) return;
    const point = at(last);
    ondrag?.(steps(point), point.x, point.y);
  }

  // A sweep and a click are one gesture told apart by how far it went, so both
  // end here rather than one of them in a `click` that would fire after this.
  function up(event: PointerEvent) {
    const point = at(event);
    if (dragging) {
      ondrop?.(steps(point), point.x, point.y);
    } else if (from && swept && box) {
      onsweep?.(box, event.shiftKey);
    } else if (from) {
      onpick?.(point.x, point.y, event.shiftKey, event.altKey);
    }
    from = null;
    swept = false;
    box = null;
    grabbed = false;
    dragging = false;
    rest(event);
  }

  // A cancel always clears the local gesture state, so a stray marquee box
  // does not linger with no more events left to close it; only a drag has
  // anything for App to unwind, since a marquee sends nothing until `up`.
  function cancelled() {
    resting = null;
    tellRest();
    if (dragging) onabort?.();
    from = null;
    swept = false;
    box = null;
    grabbed = false;
    dragging = false;
  }

  function left() {
    resting = null;
    tellRest();
    if (!from) {
      onhover?.(-1, -1);
      return;
    }
    if (dragging) cancelled();
  }

  function opened(event: MouseEvent) {
    const box = (event.currentTarget as SVGSVGElement).getBoundingClientRect();
    onopen?.((event.clientX - box.left) / zoom, (event.clientY - box.top) / zoom);
  }

  // Left undecided here whether the point becomes the selection: `oncontext`
  // runs while the event is still bubbling toward the `ContextMenu.Trigger`
  // that wraps this element, which is what opens the menu and only does so
  // once this handler returns — so the selection App makes of the point is
  // settled before the menu's items are worked out, not after.
  function context(event: MouseEvent) {
    const box = (event.currentTarget as SVGSVGElement).getBoundingClientRect();
    oncontext?.((event.clientX - box.left) / zoom, (event.clientY - box.top) / zoom);
  }
</script>

<svelte:window
  onscrollcapture={scrolled}
  onkeydowncapture={modified}
  onkeyupcapture={modified}
/>

<svg
  bind:this={svg}
  class:resizing
  class:signed={breaks.length > 0}
  viewBox="0 0 {width} {height}"
  width={width * zoom}
  height={height * zoom}
  onpointerdown={down}
  onpointermove={moved}
  onpointerup={up}
  onpointerleave={left}
  onpointercancel={cancelled}
  ondblclick={opened}
  oncontextmenu={context}
  role="presentation"
>
  <rect class="paper" width={width} height={height} />
  {#each page.items as item (item)}
    {@render ink(item)}
  {/each}
  {#if preview.length > 0}
    <!-- Over the page and no part of it: nothing picks it, and a screen reader
         is not told of it. -->
    <g class="preview" aria-hidden="true">
      {#each preview as draw, n (n)}
        {@render ink({ source: null, draw })}
      {/each}
    </g>
  {/if}
  {#if hoveredBar}
    {@render barLines(hoveredBar, 'under')}
  {/if}
  {#each pickedBars as bar (bar)}
    <rect
      class="bar"
      x={bar.left}
      y={bar.top}
      width={bar.right - bar.left}
      height={bar.bottom - bar.top}
    />
    {@render barLines(bar, 'picked')}
  {/each}
  {#if breaks.length > 0}
    <g class="signs" aria-hidden="true">
      {#each breaks as sign, n (n)}
        <!-- A system with two signs has them side by side. -->
        {@const before = breaks
          .slice(0, n)
          .filter(({ at }) => at.x === sign.at.x && at.y === sign.at.y).length}
        <!-- Screen pixels from here on, so a sign has one size at any zoom:
             a box of 12 two off the staff's end, level with its middle, as the
             desktop app draws it. -->
        <g
          transform="translate({sign.at.x} {sign.at.y + 2}) scale({1 / zoom}) translate({2 +
            before * 12} -6)"
        >
          <Icon name={SIGNS[sign.kind]} size={12} />
        </g>
      {/each}
    </g>
  {/if}
  {#if caret}
    <!-- Two screen pixels wide at any zoom. -->
    <line
      class="caret"
      x1={caret.x}
      y1={caret.top}
      x2={caret.x}
      y2={caret.bottom}
      stroke-width={2 / zoom}
    />
  {/if}
  {#if endStop}
    <line
      class="end-stop"
      x1={endStop.x}
      y1={endStop.top}
      x2={endStop.x}
      y2={endStop.bottom}
      stroke-width={2 / zoom}
    />
  {/if}
  {#if box}
    <rect
      class="marquee"
      x={box.left}
      y={box.top}
      width={box.right - box.left}
      height={box.bottom - box.top}
      stroke-width={1 / zoom}
    />
  {/if}
</svg>

{#snippet ink(item: Item)}
  {@const source = key(item.source)}
  <!-- A drag never touches the engine, so the lifted notehead and
       accidental are a transform laid over ink that is otherwise unchanged;
       the chord's stem, ledger lines and beam keep their own source and do
       not move with it. -->
  {@const lift =
    item.source !== null && dragged.has(item.source.id)
      ? `translate(0 ${-dragSteps * 0.5})`
      : undefined}
  {#if 'Line' in item.draw}
    <!-- Straight strokes are not antialiased: a staff line under one device
         pixel wide greys out instead of staying a line. -->
    <line
      data-source={source}
      class:picked={picked(source)}
      class:under={source !== undefined && source === hovered}
      x1={item.draw.Line.from.x}
      y1={item.draw.Line.from.y}
      x2={item.draw.Line.to.x}
      y2={item.draw.Line.to.y}
      color={colour(item.draw.Line.ink)}
      stroke="currentColor"
      stroke-width={item.draw.Line.thickness}
      stroke-linecap={cap(item.draw.Line.cap)}
      shape-rendering="crispEdges"
      transform={lift}
    />
  {:else if 'Glyph' in item.draw}
    <!-- A turn is counter-clockwise on the page, which SVG's y-down rotate
         spells as a negative angle about the glyph's own origin. -->
    {@const turn = item.draw.Glyph.rotation % 4
      ? `rotate(${-90 * (item.draw.Glyph.rotation % 4)} ${item.draw.Glyph.origin.x} ${item.draw.Glyph.origin.y})`
      : undefined}
    <text
      data-source={source}
      class:picked={picked(source)}
      class:under={source !== undefined && source === hovered}
      x={item.draw.Glyph.origin.x}
      y={item.draw.Glyph.origin.y}
      color={colour(item.draw.Glyph.ink)}
      fill="currentColor"
      font-family={face(item.draw.Glyph.font)}
      font-size={SMUFL_EM * item.draw.Glyph.scale}
      transform={[lift, turn].filter(Boolean).join(' ') || undefined}
    >{item.draw.Glyph.codepoint}</text>
  {:else if 'Text' in item.draw}
    {@const pieces = musicPieces(item.draw.Text.content)}
    {@const em = item.draw.Text.size / capHeight}
    <text
      data-source={source}
      class:picked={picked(source)}
      class:under={source !== undefined && source === hovered}
      class:muted={source !== undefined && source === muted}
      x={item.draw.Text.origin.x}
      y={item.draw.Text.origin.y}
      color={colour(item.draw.Text.ink)}
      fill="currentColor"
      font-family={face(item.draw.Text.font)}
      font-size={em}
      font-style={fonts[item.draw.Text.font]?.style.italic ? 'italic' : 'normal'}
      font-weight={fonts[item.draw.Text.font]?.style.bold ? 'bold' : 'normal'}
      text-anchor={anchor[item.draw.Text.align]}
      xml:space="preserve"
      transform={lift}
    >{#if pieces}{#each pieces as piece, at (at)}<tspan
          dy={((pieces[at - 1]?.raise ?? 0) - piece.raise) * em}
          font-style={piece.music ? 'normal' : undefined}
          font-weight={piece.music ? 'normal' : undefined}>{piece.text}</tspan
        >{/each}{:else}{item.draw.Text.content}{/if}</text>
  {:else if 'Path' in item.draw}
    <path
      data-source={source}
      class:picked={picked(source)}
      class:under={source !== undefined && source === hovered}
      d={pathData(item.draw.Path.path.commands)}
      color={colour(item.draw.Path.ink)}
      fill={item.draw.Path.paint === 'Fill' ? 'currentColor' : 'none'}
      stroke={item.draw.Path.paint === 'Fill' ? 'none' : 'currentColor'}
      stroke-width={item.draw.Path.paint === 'Fill'
        ? undefined
        : item.draw.Path.paint.Stroke.width}
      transform={lift}
      stroke-linecap={item.draw.Path.paint === 'Fill'
        ? undefined
        : cap(item.draw.Path.paint.Stroke.cap)}
    />
  {/if}
{/snippet}

{#snippet barLines(bar: BarBox, kind: string)}
  {#each [0, 1, 2, 3, 4] as line (line)}
    <line
      class={['bar-line', kind]}
      x1={bar.left}
      y1={bar.top + line}
      x2={bar.right}
      y2={bar.top + line}
      stroke="currentColor"
      stroke-width={bar.line}
      shape-rendering="crispEdges"
    />
  {/each}
{/snippet}

<style>
  svg {
    display: block;
    box-shadow: var(--page-shadow);
    /* A sweep across the page would otherwise select the glyphs as text. */
    user-select: none;
    touch-action: none;
  }

  /* A presentation attribute cannot read a custom property; a rule can. */
  .paper {
    fill: var(--paper);
  }

  /* Selection wins over hover, so it is written after it. */
  .under {
    color: var(--hovered);
  }

  /* The text being typed over: the editor stands exactly where it was. */
  .muted {
    visibility: hidden;
  }

  .picked {
    color: var(--selected);
  }

  /* Drawn again on every click, so a press that landed on them would lose its
     element before the release, and the browser would drop the double-click. */
  .bar,
  .bar-line,
  .caret,
  .end-stop,
  .signs {
    pointer-events: none;
  }

  /* A narrow margin does not hold the signs at a small zoom: they go past the
     paper's edge rather than over the music. */
  .signed {
    overflow: visible;
  }

  /* The light theme's accent in both themes: the paper is light in both, and
     the dark theme's accent is too faint on it for a thin line. */
  .signs {
    color: oklch(0.56 0.12 190);
  }

  .preview {
    opacity: 0.4;
    pointer-events: none;
  }

  /* Under a menu or a dialog, or while a field is typed in, a click does not
     enter anything. */
  :global(body:has([role='dialog'], [role='alertdialog'], [role='menu'], input[type='text']:focus, input:not([type]):focus, textarea:focus)) .preview {
    display: none;
  }

  /* The signs are for the editor, not for the sheet. */
  @media print {
    .signs,
    .preview {
      display: none;
    }
  }

  .caret,
  .end-stop {
    stroke: var(--selected);
  }

  .resizing {
    cursor: ew-resize;
  }

  .bar {
    fill: color-mix(in oklch, var(--selected) 12%, transparent);
  }

  .marquee {
    fill: color-mix(in oklch, var(--selected) 8%, transparent);
    stroke: var(--selected);
  }
</style>
