<script lang="ts">
  import {
    cap,
    colour,
    key,
    pathData,
    SMUFL_EM,
    type FontSpec,
    type Page,
  } from '../lib/drawlist';

  let {
    page,
    fonts,
    family,
    capHeight,
    selected = new Set<string>(),
    hovered = undefined,
    muted = undefined,
    zoom = 4,
    onpick,
    onsweep,
    onhover,
    onopen,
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
    /// A source not to draw at all, which is the text being typed over: the
    /// editor stands where it was, and two copies of a title would show.
    muted?: string;
    zoom?: number;
    onpick?: (x: number, y: number, additive: boolean) => void;
    onsweep?: (box: Box, additive: boolean) => void;
    onhover?: (x: number, y: number) => void;
    /// A double-click, which is what opens a piece of text for typing.
    onopen?: (x: number, y: number) => void;
  } = $props();

  type Box = { left: number; top: number; right: number; bottom: number };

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

  function at(event: PointerEvent): { x: number; y: number } {
    const target = event.currentTarget as SVGSVGElement;
    const rect = target.getBoundingClientRect();
    return {
      x: ((event.clientX - rect.left) / rect.width) * width,
      y: ((event.clientY - rect.top) / rect.height) * height,
    };
  }

  function down(event: PointerEvent) {
    if (event.button !== 0) return;
    (event.currentTarget as SVGSVGElement).setPointerCapture(event.pointerId);
    from = at(event);
    swept = false;
    box = null;
  }

  function moved(event: PointerEvent) {
    const point = at(event);
    if (!from) {
      onhover?.(point.x, point.y);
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

  // A sweep and a click are one gesture told apart by how far it went, so both
  // end here rather than one of them in a `click` that would fire after this.
  function up(event: PointerEvent) {
    const point = at(event);
    if (from && swept && box) {
      onsweep?.(box, event.shiftKey);
    } else if (from) {
      onpick?.(point.x, point.y, event.shiftKey);
    }
    from = null;
    swept = false;
    box = null;
  }

  function left() {
    if (!from) onhover?.(-1, -1);
  }

  function opened(event: MouseEvent) {
    const box = (event.currentTarget as SVGSVGElement).getBoundingClientRect();
    onopen?.((event.clientX - box.left) / zoom, (event.clientY - box.top) / zoom);
  }
</script>

<svg
  viewBox="0 0 {width} {height}"
  width={width * zoom}
  height={height * zoom}
  onpointerdown={down}
  onpointermove={moved}
  onpointerup={up}
  onpointerleave={left}
  ondblclick={opened}
  role="presentation"
>
  <rect class="paper" width={width} height={height} />
  {#each page.items as item (item)}
    {@const source = key(item.source)}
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
      />
    {:else if 'Glyph' in item.draw}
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
      >{item.draw.Glyph.codepoint}</text>
    {:else if 'Text' in item.draw}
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
        font-size={item.draw.Text.size / capHeight}
        font-style={fonts[item.draw.Text.font]?.style.italic ? 'italic' : 'normal'}
        font-weight={fonts[item.draw.Text.font]?.style.bold ? 'bold' : 'normal'}
        text-anchor={anchor[item.draw.Text.align]}
      >{item.draw.Text.content}</text>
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
        stroke-linecap={item.draw.Path.paint === 'Fill'
          ? undefined
          : cap(item.draw.Path.paint.Stroke.cap)}
      />
    {/if}
  {/each}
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

  .marquee {
    fill: color-mix(in oklch, var(--selected) 8%, transparent);
    stroke: var(--selected);
  }
</style>
